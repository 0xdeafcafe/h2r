//! Proposals: the parts of a level that hang together and are not terrain,
//! as recipe rows for a person to judge and name.
//!
//! Three looks at a level:
//!
//! - Standing structures. Seen from above, the cells with something built
//!   that rises off what is under it. Cells a small gap apart are one mass.
//!   Each mass is proposed whole, however wide it is, and again in the
//!   parts its narrow places divide it into: walkways, doorways, ramps.
//!   Neighbouring parts made of the same things are proposed together too.
//! - Rooms. `pathfind::interior` groups roofed rooms and cuts them at their
//!   doorways.
//! - Props. Placed objects inside a room that stand close together.
//!
//! What is only a level's backdrop is told apart by `crate::shell` and by
//! where players go.

use std::collections::{BTreeMap, BTreeSet};

use building_kit::{Library, Part};
use mesh_edit::math::{Vec3, add, cross, dot, length, scale, sub};
use pathfind::interior::{self, Chunk, Surface};

use crate::hang::{hanging, stem, together};
use crate::joint::JointKind;
use crate::level::{EMPTY, Level, grow, placement, points};
use crate::matter::{Matter, Words, matter};
use crate::plan::{Grid, clipped, holds, parted, root};
use crate::recipe::{Kind, Leave, LevelRow, Recipe, State, Style, Volume, fine, hundredth};
use crate::settle::{Extent, Settled, settle, settle_moved, snapped};
use crate::shell::backs;
use crate::take::{Taken, take};
use crate::volume::Convex;

/// Lengths in world units, about 3 m each; areas in square units.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub cell: f32,
    /// Something built stands when it rises this far off what is under it.
    pub rise: f32,
    /// Flat built ground at least this wide is paving, not a structure.
    pub paving: f32,
    /// Parts this close are one mass.
    pub gap: f32,
    /// A mass is parted where it is narrower than this.
    pub neck: f32,
    /// A wider mass is parted where it narrows to this share of its parts.
    pub saddle: f32,
    /// A neck at least this long between two parts is a part itself.
    pub bridge: f32,
    /// A yard up to this area, walled all round, is part of its mass.
    pub yard: f32,
    /// A yard's floor is at most this far off the foot of its walls: a
    /// deeper one is a drop between walkways.
    pub drop: f32,
    /// Neighbours with this share of their materials in common are proposed
    /// together.
    pub common: f32,
    /// A mass wider than this that is mostly rooms has them as its parts.
    pub wide: f32,
    /// Nothing smaller each way than this is proposed.
    pub least: f32,
    /// Props closer than this stand together.
    pub near: f32,
    /// Backdrop shows at least this share of backs, where nobody goes.
    pub backs: f32,
    /// Anything this far from where players go is backdrop.
    pub far: f32,
    /// What is mostly further than this from where players go is out of
    /// their reach, and backdrop when it hangs on a structure by a line.
    pub reach: f32,
    /// A structure that covers less than this share of itself all the way
    /// down for `stem` or more ends above that.
    pub thin: f32,
    pub stem: f32,
    /// With this share of what is built, and of where players go, it is its
    /// level.
    pub level: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            cell: 0.25,
            rise: 1.0,
            paving: 8.0,
            gap: 0.5,
            neck: 2.5,
            saddle: 0.7,
            bridge: 2.5,
            yard: 150.0,
            drop: 3.0,
            common: 0.4,
            wide: 48.0,
            least: 2.0,
            near: 0.4,
            backs: 0.25,
            far: 25.0,
            reach: 6.0,
            thin: 0.06,
            stem: 8.0,
            level: 0.6,
        }
    }
}

/// A hole in a mass up to this area is filled whatever is under it.
const WELL: f32 = 4.0;
/// A neck of less area than this is a doorway.
const DOORWAY: f32 = 2.5;
/// A part with this share of its whole is the whole again.
const NEARLY_ALL: f32 = 0.9;
/// Ground this near a structure is looked at for what stands on it.
const ROUND: f32 = 1.0;
/// Loose ends smaller than this each way are only left behind.
const SCRAP: f32 = 4.0;
/// How much of a part must hold together, how many joints it may have, and
/// the length of what may be open besides.
const ONE_BODY: f32 = 0.85;
const JOINTS: usize = 4;
const OPEN: f32 = 1.0;
/// Fewer places than this do not say where players go.
const FEW_PLACES: usize = 8;
/// The first proposal of a structure BSP is this times its number.
const IDS: u32 = 1 << 16;

/// One proposal and what helps to judge it.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub recipe: Recipe,
    pub taken: Taken,
    /// Others just like it in the same structure BSP, by where they stand.
    pub twins: Vec<[f32; 2]>,
    /// Its own number, in all of the level.
    pub id: u32,
    /// The proposal it is a part of.
    pub of: Option<u32>,
    pub backdrop: Option<Backdrop>,
    /// Empty until [`Proposal::settle`].
    pub settled: Settled,
}

/// Why something is only for looking at.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Backdrop {
    /// Nobody goes there and it is a shell: this share of what is seen of
    /// it is the back of a face.
    Shell(f32),
    /// This far from anywhere players go.
    Far(f32),
    /// Nobody can reach it, and next to nothing joins it to a structure.
    Hangs,
}

impl Proposal {
    pub fn new(recipe: Recipe, taken: Taken) -> Proposal {
        Proposal {
            recipe,
            taken,
            twins: Vec::new(),
            id: 0,
            of: None,
            backdrop: None,
            settled: Settled::default(),
        }
    }

    /// Moves its cut to the level's own edges, measures its ground line and
    /// closes its holes with pieces of `library`, the level's own.
    pub fn settle(&mut self, level: &Level, words: &Words, library: &Library) {
        self.settle_to(level, words, library, Extent::Whole);
    }

    /// The same, with only what `extent` asks for worked out.
    pub fn settle_to(&mut self, level: &Level, words: &Words, library: &Library, extent: Extent) {
        (self.recipe, self.taken, self.settled) =
            settle_moved(level, &self.recipe, words, library, extent);
    }

    /// Takes it out as its recipe says, then with its cut on the level's own
    /// edges, and keeps the second where it leaves fewer holes. The ground
    /// line stays where the recipe has it.
    pub fn settle_if_closer(&mut self, level: &Level, words: &Words, library: &Library) {
        self.close(level, words, library);
        if self.settled.closed.left.is_empty() {
            return;
        }
        let recipe = snapped(level, &self.recipe, words);
        if recipe.cut == self.recipe.cut {
            return;
        }
        let (taken, settled) = settle(level, &recipe, words, library);
        if settled.closed.left.len() < self.settled.closed.left.len() {
            (self.recipe, self.taken, self.settled) = (recipe, taken, settled);
        }
    }

    /// Takes it out as its recipe says and closes its holes.
    pub fn close(&mut self, level: &Level, words: &Words, library: &Library) {
        (self.taken, self.settled) = settle(level, &self.recipe, words, library);
    }
}

/// What a structure BSP gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Each after what it is a part of.
    pub proposals: Vec<Proposal>,
    /// Masses and rooms too small to propose.
    pub small: usize,
    /// Area by material, widest first, and what each was taken for.
    pub materials: Vec<(String, Matter, f32)>,
}

/// The level's faces, measured once.
struct Measured {
    matters: Vec<Matter>,
    /// By face: middle and area.
    faces: Vec<(Vec3, f32)>,
    objects: BTreeMap<u32, Object>,
    /// The middle of all that is built.
    middle: [f32; 2],
    /// It is natural rock that is looked for.
    rocks: bool,
}

struct Object {
    faces: Vec<u32>,
    bounds: [Vec3; 2],
    middle: Vec3,
    area: f32,
    /// Mostly built, and so a structure's.
    built: bool,
}

/// A recipe before it is taken out of the level.
struct Draft {
    recipe: Recipe,
    id: u32,
    of: Option<u32>,
    /// How wide it is, the longer way.
    width: f32,
    /// Whether it may be backdrop: it stands on its own, nobody goes there,
    /// and it is not rooms, which are seen from inside.
    unused: bool,
    /// It came off a structure, so it is backdrop.
    hangs: bool,
}

/// Proposes structures. `row` is the level's row of the recipe file.
pub fn find(level: &Level, row: &LevelRow, settings: &Settings) -> Found {
    let measured = Measured::new(level, &row.words());
    let mut found = Found {
        materials: measured.materials(level),
        ..Found::default()
    };
    let look = Look {
        level,
        row,
        settings,
        measured: &measured,
    };
    let chunks = look.chunks();
    let mut drafts = Vec::new();
    look.standing(&chunks, &mut drafts, &mut found);
    let standing = drafts.len();
    look.rooms(&chunks, &mut drafts, &mut found);
    look.props(standing, &mut drafts);
    if !row.rock.is_empty() {
        let rocks = Measured::new(level, &row.words().of(Kind::Rock));
        let look = Look {
            measured: &rocks,
            ..look
        };
        look.standing(&[], &mut drafts, &mut found);
    }
    let mut kin = Kin::default();
    for draft in drafts {
        look.propose(draft, &mut kin, &mut found);
    }
    look.name_the_level(&mut found);
    found
}

/// What became of drafts that are not proposed.
#[derive(Default)]
struct Kin {
    /// Nothing of these is proposed: they are like one that is.
    gone: BTreeSet<u32>,
    /// Those that were nearly all of what they are a part of.
    same: BTreeMap<u32, u32>,
}

impl Measured {
    fn new(level: &Level, words: &Words) -> Measured {
        let matters: Vec<Matter> = level
            .structure
            .materials
            .iter()
            .map(|m| matter(m, words))
            .collect();
        let faces: Vec<(Vec3, f32)> = level
            .structure
            .faces
            .iter()
            .map(|f| {
                let [a, b, c] = points(f);
                (
                    scale(add(add(a, b), c), 1.0 / 3.0),
                    0.5 * length(cross(sub(b, a), sub(c, a))),
                )
            })
            .collect();
        let mut objects: BTreeMap<u32, Object> = BTreeMap::new();
        let mut built: BTreeMap<u32, f32> = BTreeMap::new();
        for (i, f) in level.structure.faces.iter().enumerate() {
            let Some(number) = placement(f) else { continue };
            let object = objects.entry(number).or_insert(Object {
                faces: Vec::new(),
                bounds: EMPTY,
                middle: [0.0; 3],
                area: 0.0,
                built: false,
            });
            object.faces.push(i as u32);
            points(f)
                .into_iter()
                .for_each(|p| grow(&mut object.bounds, p));
            object.area += faces[i].1;
            if matters
                .get(usize::from(f.material))
                .is_some_and(|m| m.belongs())
            {
                *built.entry(number).or_default() += faces[i].1;
            }
        }
        for (number, object) in &mut objects {
            object.middle = scale(add(object.bounds[0], object.bounds[1]), 0.5);
            object.built = built.get(number).is_some_and(|a| *a >= 0.5 * object.area);
        }
        let mut out = Measured {
            matters,
            faces,
            objects,
            middle: [0.0; 2],
            rocks: words.rocks,
        };
        let mut bounds = EMPTY;
        for i in (0..out.faces.len()).filter(|i| out.belongs(level, *i)) {
            grow(&mut bounds, out.faces[i].0);
        }
        if bounds[0][0] <= bounds[1][0] {
            out.middle = [0, 1].map(|k| 0.5 * (bounds[0][k] + bounds[1][k]));
        }
        out
    }

    fn matter(&self, level: &Level, face: usize) -> Matter {
        let material = usize::from(level.structure.faces[face].material);
        self.matters
            .get(material)
            .copied()
            .unwrap_or(Matter::Unseen)
    }

    /// Whether a face is a structure's: an object goes by most of it.
    fn belongs(&self, level: &Level, face: usize) -> bool {
        self.matter(level, face).belongs()
            && placement(&level.structure.faces[face])
                .is_none_or(|number| self.objects.get(&number).is_some_and(|o| o.built))
    }

    fn materials(&self, level: &Level) -> Vec<(String, Matter, f32)> {
        let mut areas = vec![0.0; level.structure.materials.len()];
        for (face, (_, area)) in level.structure.faces.iter().zip(&self.faces) {
            if let Some(sum) = areas.get_mut(usize::from(face.material)) {
                *sum += area;
            }
        }
        let mut out: Vec<(String, Matter, f32)> = level
            .structure
            .materials
            .iter()
            .zip(&self.matters)
            .zip(areas)
            .map(|((m, matter), area)| (m.name.clone(), *matter, area))
            .collect();
        out.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        out
    }
}

#[derive(Copy, Clone)]
struct Look<'a> {
    level: &'a Level,
    row: &'a LevelRow,
    settings: &'a Settings,
    measured: &'a Measured,
}

/// What stands over a cell.
#[derive(Copy, Clone)]
struct Column {
    built: [f32; 2],
    under: f32,
    ground: f32,
    /// Whether something built there can be stood on.
    floor: bool,
}

/// One lot of cells and the faces over them.
struct Mass {
    id: u32,
    cells: Vec<u32>,
    faces: Vec<u32>,
    /// It joins two others.
    neck: bool,
    /// The mass it is a part of.
    of: u32,
    /// What hangs on it and stays behind: a place on each flat side, and the
    /// placed objects.
    flats: Vec<Vec3>,
    without: Vec<u32>,
    /// It goes no lower than this.
    floor: Option<f32>,
}

impl Mass {
    fn joined(masses: &[&Mass]) -> Mass {
        Mass {
            id: masses[0].id,
            cells: masses.iter().flat_map(|m| &m.cells).copied().collect(),
            faces: masses.iter().flat_map(|m| &m.faces).copied().collect(),
            neck: false,
            of: masses[0].of,
            flats: masses[0].flats.clone(),
            without: masses[0].without.clone(),
            floor: masses[0].floor,
        }
    }
}

/// The level from above.
struct Plan {
    grid: Grid,
    columns: Vec<Column>,
    /// By cell: the part it is of, or 0.
    owner: Vec<u32>,
}

impl Look<'_> {
    fn draft(&self, drafts: &mut Vec<Draft>, recipe: Recipe, of: Option<u32>, width: f32) -> u32 {
        let id = self.level.structure.bsp * IDS + drafts.len() as u32;
        drafts.push(Draft {
            recipe,
            id,
            of,
            width,
            unused: false,
            hangs: false,
        });
        id
    }

    /// The structures that stand, whole and in their parts.
    fn standing(&self, chunks: &[Chunk], out: &mut Vec<Draft>, found: &mut Found) {
        let (level, s) = (self.level, self.settings);
        let faces = &level.structure.faces;
        let mine: Vec<bool> = (0..faces.len())
            .map(|i| self.measured.belongs(level, i))
            .collect();
        let mut bounds = EMPTY;
        for (f, _) in faces.iter().zip(&mine).filter(|(_, mine)| **mine) {
            points(f).into_iter().for_each(|p| grow(&mut bounds, p));
        }
        if bounds[0][0] > bounds[1][0] {
            return;
        }
        let grid = Grid::over(&bounds, s.cell, 2.0);
        let columns = self.columns(&grid, &mine);
        let (closed, wholes) = self.masses(&grid, &columns);
        let (parts, necks) = self.parts(&grid, &closed);

        // Each cell's part; a mass with no part is one itself.
        let parted: BTreeSet<u32> = parts
            .iter()
            .zip(&wholes)
            .filter(|(part, _)| **part != 0)
            .map(|(_, whole)| *whole)
            .collect();
        let first_mass = parts.iter().copied().max().unwrap_or(0) + 1;
        let owner: Vec<u32> = parts
            .iter()
            .zip(&wholes)
            .map(|(part, whole)| {
                let alone = *part == 0 && *whole != 0 && !parted.contains(whole);
                if alone { first_mass + whole } else { *part }
            })
            .collect();
        let mut masses: BTreeMap<u32, Mass> = BTreeMap::new();
        for (cell, id) in owner.iter().enumerate().filter(|(_, id)| **id != 0) {
            let mass = masses.entry(*id).or_insert(Mass {
                id: *id,
                cells: Vec::new(),
                faces: Vec::new(),
                neck: necks.contains(id),
                of: wholes[cell],
                flats: Vec::new(),
                without: Vec::new(),
                floor: None,
            });
            mass.cells.push(cell as u32);
        }
        for i in (0..faces.len()).filter(|i| mine[*i]) {
            let id = grid
                .at(self.measured.faces[i].0)
                .map_or(0, |cell| owner[cell]);
            if let Some(mass) = masses.get_mut(&id) {
                mass.faces.push(i as u32);
            }
        }
        let plan = Plan {
            grid,
            columns,
            owner,
        };
        let shed = self.shed(&mut masses);

        let mut groups: BTreeMap<u32, Vec<&Mass>> = BTreeMap::new();
        for mass in masses.values() {
            groups.entry(mass.of).or_default().push(mass);
        }
        for group in groups.values() {
            let whole = Mass::joined(group);
            let Some(recipe) = self.stands(&plan, &whole) else {
                found.small += 1;
                continue;
            };
            let width = self.width(&whole);
            let rooms = self.roofed(&plan.grid, &whole, chunks);
            let top = self.draft(out, recipe, None, width);
            out[top as usize % IDS as usize].unused =
                !self.measured.rocks && !rooms && !self.played(&plan.grid, &whole);
            if group.len() == 1 || self.measured.rocks || (rooms && width > s.wide) {
                continue;
            }
            let lots = self.lots(&plan, group);
            let mut lone: Vec<bool> = vec![true; group.len()];
            let mut part = |mass: &Mass, of: u32, out: &mut Vec<Draft>| -> Option<u32> {
                let Some(recipe) = self.stands(&plan, mass) else {
                    found.small += 1;
                    return None;
                };
                Some(self.draft(out, recipe, Some(of), self.width(mass)))
            };
            for lot in lots {
                let members: Vec<&Mass> = lot.iter().map(|i| group[*i]).collect();
                let Some(of) = part(&Mass::joined(&members), top, &mut *out) else {
                    continue;
                };
                for i in lot {
                    lone[i] = false;
                    part(group[i], of, &mut *out);
                }
            }
            for (mass, _) in group.iter().zip(&lone).filter(|(_, lone)| **lone) {
                part(mass, top, &mut *out);
            }
        }
        for (recipe, width) in shed {
            let id = self.draft(out, recipe, None, width);
            out[id as usize % IDS as usize].hangs = true;
        }
    }

    /// Takes off each standing thing what nobody can reach and a line holds,
    /// and the thin stem it goes on down as. What of that is large is a
    /// recipe of its own, with how wide it is.
    fn shed(&self, masses: &mut BTreeMap<u32, Mass>) -> Vec<(Recipe, f32)> {
        let (level, s) = (self.level, self.settings);
        let mut out = Vec::new();
        if self.measured.rocks || level.played.len() < FEW_PLACES {
            return out;
        }
        let mut wholes: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for mass in masses.values() {
            wholes.entry(mass.of).or_default().push(mass.id);
        }
        for ids in wholes.values() {
            let faces: Vec<u32> = ids
                .iter()
                .flat_map(|id| &masses[id].faces)
                .copied()
                .collect();
            let bounds = self.bounds(&faces);
            let ground: Vec<u32> = (0..level.structure.faces.len())
                .filter(|i| self.measured.matter(level, *i) == Matter::Ground)
                .filter(|i| {
                    let own = self.bounds(&[*i as u32]);
                    (0..3).all(|k| {
                        own[0][k] <= bounds[1][k] + ROUND && own[1][k] >= bounds[0][k] - ROUND
                    })
                })
                .map(|i| i as u32)
                .collect();
            let hangs = hanging(level, &faces, &ground, s.reach);
            let gone: BTreeSet<u32> = hangs.iter().flat_map(|h| &h.faces).copied().collect();
            let flats: Vec<Vec3> = hangs.iter().flat_map(|h| &h.flats).map(place).collect();
            let without: Vec<u32> = hangs.iter().flat_map(|h| &h.objects).copied().collect();
            let kept: Vec<u32> = faces
                .iter()
                .filter(|i| !gone.contains(i))
                .copied()
                .collect();
            let floor = stem(level, &kept, s.thin, s.stem);
            for id in ids {
                if let Some(mass) = masses.get_mut(id) {
                    mass.faces.retain(|i| !gone.contains(i));
                    mass.flats.clone_from(&flats);
                    mass.without.clone_from(&without);
                    mass.floor = floor;
                }
            }

            for h in &hangs {
                let bounds = self.bounds(&h.faces);
                let size: Vec3 = std::array::from_fn(|k| bounds[1][k] - bounds[0][k]);
                if size[0].max(size[1]).max(size[2]) < SCRAP {
                    continue;
                }
                let mut recipe = self.off(&h.faces, h.objects.clone());
                if !h.flats.is_empty() {
                    recipe.cut = vec![Volume::Flats {
                        flats: h.flats.iter().map(place).collect(),
                    }];
                }
                out.push((recipe, size[0].max(size[1])));
            }
            if let Some(floor) = floor {
                let below = |i: &&u32| {
                    let own = self.bounds(&[**i]);
                    own[1][2] <= floor + 0.5
                };
                let stem: Vec<u32> = kept.iter().filter(below).copied().collect();
                let bounds = self.bounds(&stem);
                if stem.is_empty() {
                    continue;
                }
                let [x, y, u, v] = [bounds[0][0], bounds[0][1], bounds[1][0], bounds[1][1]];
                let objects = self.measured.objects.iter();
                let objects = objects.filter(|(_, o)| o.built && o.bounds[1][2] <= floor + 0.5);
                let inside = |o: &Object| {
                    let [a, b, _] = o.middle;
                    a >= x && a <= u && b >= y && b <= v
                };
                let objects = objects.filter(|(_, o)| inside(o)).map(|(n, _)| *n);
                let mut recipe = self.off(&stem, objects.collect());
                let edge = 0.05;
                recipe.cut = vec![Volume::Prism {
                    prism: [
                        [x - edge, y - edge],
                        [u + edge, y - edge],
                        [u + edge, v + edge],
                        [x - edge, v + edge],
                    ]
                    .map(|p| p.map(hundredth))
                    .to_vec(),
                    from: hundredth(bounds[0][2] - edge),
                    to: hundredth(floor),
                }];
                out.push((recipe, (u - x).max(v - y)));
            }
        }
        out
    }

    /// A recipe, without its volume, for what came off a structure.
    fn off(&self, faces: &[u32], objects: Vec<u32>) -> Recipe {
        let bounds = self.bounds(faces);
        let at = [0, 1].map(|k| 0.5 * (bounds[0][k] + bounds[1][k]));
        let front = self.front(faces, at);
        let [long, _] = self.spans(faces, front);
        let kind = if bounds[1][2] - bounds[0][2] > long {
            Kind::Tower
        } else {
            Kind::Wall
        };
        let mut recipe = self.recipe(kind, bounds[0][2], objects);
        recipe.style = self.style(faces);
        recipe.front = front;
        recipe
    }

    /// Calls what is most of a level by the level's name.
    fn name_the_level(&self, found: &mut Found) {
        let played = &self.level.played;
        if played.len() < FEW_PLACES {
            return;
        }
        let alone = |p: &&mut Proposal| {
            p.of.is_none() && p.backdrop.is_none() && p.recipe.kind != Kind::Rock
        };
        let area = |p: &Proposal| p.taken.area * (1 + p.twins.len()) as f32;
        let all: f32 = found
            .proposals
            .iter_mut()
            .filter(alone)
            .map(|p| area(p))
            .sum();
        for p in found.proposals.iter_mut().filter(alone) {
            let [low, high] = p.taken.bounds;
            let on_it = |q: &&Vec3| (0..2).all(|k| q[k] >= low[k] && q[k] <= high[k]);
            let there = played.iter().filter(on_it).count() as f32;
            let share = self.settings.level;
            if p.taken.area >= share * all && there >= share * played.len() as f32 {
                p.recipe.kind = Kind::Level;
            }
        }
    }

    fn columns(&self, grid: &Grid, mine: &[bool]) -> Vec<Column> {
        let none = Column {
            built: [f32::INFINITY, f32::NEG_INFINITY],
            under: f32::INFINITY,
            ground: f32::NEG_INFINITY,
            floor: false,
        };
        let mut out = vec![none; grid.len()];
        for (i, face) in self.level.structure.faces.iter().enumerate() {
            let is = self.measured.matter(self.level, i);
            let ground = matches!(is, Matter::Ground | Matter::Water);
            if !mine[i] && !ground {
                continue;
            }
            let up = face.corners.iter().map(|c| c.normal[2]).sum::<f32>() > 2.1;
            grid.cover(points(face), |cell, low, high| {
                let c = &mut out[cell];
                c.under = c.under.min(low);
                if mine[i] {
                    c.built = [c.built[0].min(low), c.built[1].max(high)];
                    c.floor |= up;
                } else {
                    c.ground = c.ground.max(high);
                }
            });
        }
        out
    }

    /// The cells of what stands, small gaps and yards filled, and the mass
    /// each is of.
    fn masses(&self, grid: &Grid, columns: &[Column]) -> (Vec<bool>, Vec<u32>) {
        let s = self.settings;
        let built = |c: &Column| c.built[0] <= c.built[1];
        let rises = |c: &Column| built(c) && c.built[1] - c.under >= s.rise;
        let flat: Vec<bool> = columns.iter().map(|c| built(c) && !rises(c)).collect();
        let deep: Vec<bool> = grid
            .depth(&flat)
            .iter()
            .map(|d| *d >= 0.5 * s.paving)
            .collect();
        // Half as far again, to reach into square corners.
        let paving = grid.grown(&deep, 0.75 * s.paving);
        let stands: Vec<bool> = columns
            .iter()
            .zip(&flat)
            .zip(&paving)
            .map(|((c, flat), paving)| rises(c) || (*flat && !paving))
            .collect();
        // Grown and drawn in again by half the gap, which closes it.
        let half = 0.5 * s.gap + 0.01;
        let clear: Vec<bool> = grid.grown(&stands, half).iter().map(|m| !m).collect();
        let mut closed: Vec<bool> = grid
            .grown(&clear, half)
            .iter()
            .zip(&stands)
            .map(|(outside, stands)| !outside || *stands)
            .collect();
        grid.fill(&mut closed, |hole| {
            let area = hole.len() as f32 * grid.cell * grid.cell;
            if area <= WELL || area > s.yard {
                return area <= WELL;
            }
            // The foot of its walls, and how much of it has a floor there.
            let walls = hole.iter().flat_map(|c| grid.round(*c as usize));
            let foot = walls
                .filter(|c| stands[*c])
                .map(|c| columns[c].built[0])
                .fold(f32::INFINITY, f32::min);
            let level = |z: f32| (z - foot).abs() <= s.drop;
            let floored = hole.iter().map(|c| &columns[*c as usize]);
            let floored = floored.filter(|c| level(c.ground) || (built(c) && level(c.built[1])));
            2 * floored.count() >= hole.len()
        });
        let (regions, _) = grid.regions(&closed, true);
        (closed, regions)
    }

    /// Each cell's part, and which parts are necks between others.
    fn parts(&self, grid: &Grid, closed: &[bool]) -> (Vec<u32>, BTreeSet<u32>) {
        let s = self.settings;
        let half = 0.5 * s.neck;
        let cells = |area: f32| (area / (grid.cell * grid.cell)) as usize;
        // A doorway parts what is on its two sides.
        let mut open = closed.to_vec();
        for door in &self.level.structure.openings {
            for pair in door.points.windows(2).skip(1) {
                grid.cover([door.points[0], pair[0], pair[1]], |cell, _, _| {
                    open[cell] = false;
                });
            }
        }
        let depth = grid.depth(&open);
        let mut core: Vec<bool> = depth.iter().map(|d| *d >= half).collect();
        // A core of no size is a bulge in something narrow.
        let (regions, count) = grid.regions(&core, true);
        let mut sizes = vec![0usize; count + 1];
        regions.iter().for_each(|r| sizes[*r as usize] += 1);
        core.iter_mut()
            .zip(&regions)
            .for_each(|(c, r)| *c &= sizes[*r as usize] >= cells(1.0));
        let (mut parts, count) = grid.basins(&core, &depth, s.saddle, cells(4.0));

        // What a disc as wide as the neck reaches is a part; the rest is
        // necks and trimmings.
        let body: Vec<bool> = grid
            .grown(&core, half + 0.5 * grid.cell)
            .iter()
            .zip(closed)
            .map(|(a, b)| *a && *b)
            .collect();
        grid.spread(&mut parts, &body);
        let rest: Vec<bool> = closed
            .iter()
            .zip(&parts)
            .map(|(c, p)| *c && *p == 0)
            .collect();
        let (numbers, neck_count) = grid.regions(&rest, true);
        let mut ends = vec![BTreeSet::new(); neck_count + 1];
        let mut sizes = vec![0usize; neck_count + 1];
        let far = [f32::INFINITY, f32::NEG_INFINITY];
        let mut boxes = vec![[far; 2]; neck_count + 1];
        for (cell, neck) in numbers.iter().enumerate().filter(|(_, n)| **n != 0) {
            let neck = *neck as usize;
            for (span, x) in boxes[neck].iter_mut().zip(grid.middle(cell)) {
                *span = [span[0].min(x), span[1].max(x)];
            }
            sizes[neck] += 1;
            ends[neck].extend(grid.round(cell).map(|n| parts[n]).filter(|p| *p != 0));
        }
        let joins = |neck: usize| {
            let [x, y] = boxes[neck];
            ends[neck].len() >= 2
                && sizes[neck] >= cells(DOORWAY)
                && (x[1] - x[0]).hypot(y[1] - y[0]) >= s.bridge
        };
        let mut necks = BTreeSet::new();
        for (part, neck) in parts.iter_mut().zip(&numbers) {
            if *neck != 0 && joins(*neck as usize) {
                *part = count as u32 + neck;
                necks.insert(*part);
            }
        }
        // Trimmings go to the part beside them.
        let trimmings: Vec<bool> = rest
            .iter()
            .zip(&parts)
            .map(|(rest, part)| *rest && *part == 0)
            .collect();
        grid.spread(&mut parts, &trimmings);
        (parts, necks)
    }

    /// The parts of a mass that belong together: neighbours made of the same
    /// things. Never all of it, and never one alone.
    fn lots(&self, plan: &Plan, group: &[&Mass]) -> Vec<Vec<usize>> {
        let index: BTreeMap<u32, usize> =
            group.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
        let made: Vec<BTreeMap<u16, f32>> = group
            .iter()
            .map(|mass| {
                let mut areas: BTreeMap<u16, f32> = BTreeMap::new();
                for i in &mass.faces {
                    let material = self.level.structure.faces[*i as usize].material;
                    *areas.entry(material).or_default() += self.measured.faces[*i as usize].1;
                }
                let all = areas.values().sum::<f32>().max(1e-6);
                areas.values_mut().for_each(|a| *a /= all);
                areas
            })
            .collect();
        let common = |a: usize, b: usize| -> f32 {
            let shared = made[a]
                .iter()
                .filter_map(|(m, x)| Some((x, made[b].get(m)?)));
            shared.map(|(x, y)| x.min(*y)).sum()
        };
        let mut beside: BTreeSet<[usize; 2]> = BTreeSet::new();
        for (i, mass) in group.iter().enumerate() {
            for cell in &mass.cells {
                for n in plan.grid.round(*cell as usize).take(4) {
                    if let Some(j) = index.get(&plan.owner[n]).filter(|j| **j > i) {
                        beside.insert([i, *j]);
                    }
                }
            }
        }
        let mut joined: Vec<usize> = (0..group.len()).collect();
        for [i, j] in beside {
            if common(i, j) >= self.settings.common {
                let (a, b) = (root(&mut joined, i), root(&mut joined, j));
                joined[a.max(b)] = a.min(b);
            }
        }
        let mut lots: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..group.len() {
            lots.entry(root(&mut joined, i)).or_default().push(i);
        }
        let some = |lot: &Vec<usize>| lot.len() > 1 && lot.len() < group.len();
        lots.into_values().filter(some).collect()
    }

    /// Whether most of a mass is roofed rooms.
    fn roofed(&self, grid: &Grid, mass: &Mass, chunks: &[Chunk]) -> bool {
        let under = |cell: &&u32| {
            let [x, y] = grid.middle(**cell as usize);
            let over = |c: &Chunk| {
                let [x0, x1, y0, y1, ..] = c.bounds;
                x >= x0 && x <= x1 && y >= y0 && y <= y1
            };
            chunks.iter().any(over)
        };
        2 * mass.cells.iter().filter(under).count() >= mass.cells.len()
    }

    /// Whether players go anywhere in a mass.
    fn played(&self, grid: &Grid, mass: &Mass) -> bool {
        let bounds = self.bounds(&mass.faces);
        let cells: BTreeSet<u32> = mass.cells.iter().copied().collect();
        self.level.played.iter().any(|p| {
            p[2] >= bounds[0][2] - 1.0
                && p[2] <= bounds[1][2] + 1.0
                && grid
                    .at(*p)
                    .is_some_and(|cell| cells.contains(&(cell as u32)))
        })
    }

    /// How wide a mass is, the longer way.
    fn width(&self, mass: &Mass) -> f32 {
        let b = self.bounds(&mass.faces);
        (b[1][0] - b[0][0]).max(b[1][1] - b[0][1])
    }

    fn bounds(&self, faces: &[u32]) -> [Vec3; 2] {
        let mut out = EMPTY;
        for i in faces {
            let p = points(&self.level.structure.faces[*i as usize]);
            p.into_iter().for_each(|p| grow(&mut out, p));
        }
        out
    }

    /// How long and how wide it is, measured square to `front`.
    fn spans(&self, faces: &[u32], front: f32) -> [f32; 2] {
        let (s, c) = front.to_radians().sin_cos();
        let spans = [[c, s], [-s, c]].map(|way| {
            let corners = faces
                .iter()
                .flat_map(|i| points(&self.level.structure.faces[*i as usize]));
            let along = corners.map(|p| p[0] * way[0] + p[1] * way[1]);
            let (low, high) = along.fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), x| {
                (l.min(x), h.max(x))
            });
            (high - low).max(0.0)
        });
        [spans[0].max(spans[1]), spans[0].min(spans[1])]
    }

    /// The outline of some cells, cut straight across where a neighbour's
    /// cells are inside it.
    fn outline(&self, plan: &Plan, cells: &[u32], front: f32) -> Vec<[f32; 2]> {
        let grid = &plan.grid;
        let mut outline = grid.outline(cells, 8);
        let mine: BTreeSet<u32> = cells.iter().copied().collect();
        let mut others: BTreeMap<u32, Vec<[f32; 2]>> = BTreeMap::new();
        let span = |k: usize| {
            let along = outline.iter().map(|p| (p[k] - grid.low[k]) / grid.cell);
            let (low, high) = along.fold((f32::INFINITY, 0.0f32), |(l, h), x| (l.min(x), h.max(x)));
            low.max(0.0) as usize..(high.ceil() as usize).min(grid.size[k])
        };
        let (columns, rows) = (span(0), span(1));
        for y in rows {
            for x in columns.clone() {
                let cell = y * grid.size[0] + x;
                let at = grid.middle(cell);
                let id = plan.owner[cell];
                if id != 0 && !mine.contains(&(cell as u32)) && holds(&outline, at) {
                    others.entry(id).or_default().push(at);
                }
            }
        }
        let own: Vec<[f32; 2]> = cells.iter().map(|c| grid.middle(*c as usize)).collect();
        let mut others: Vec<Vec<[f32; 2]>> = others.into_values().collect();
        others.sort_by_key(|o| std::cmp::Reverse(o.len()));
        for other in others {
            let inside: Vec<[f32; 2]> = other.into_iter().filter(|p| holds(&outline, *p)).collect();
            if inside.is_empty() {
                continue;
            }
            if let Some((out, far)) = parted(&own, &inside, grid.cell, front.to_radians()) {
                let left = clipped(&outline, out, far);
                if left.len() >= 3 {
                    outline = left;
                }
            }
        }
        outline
    }

    /// What a standing mass is, by its shape.
    fn kind(&self, plan: &Plan, mass: &Mass, front: f32) -> Kind {
        let [long, short] = self.spans(&mass.faces, front);
        let bounds = self.bounds(&mass.faces);
        let high = bounds[1][2] - bounds[0][2];
        // Walked over, with room or nothing under it.
        let over = mass.cells.iter().filter(|c| {
            let c = &plan.columns[**c as usize];
            c.floor && c.built[0] - c.ground > 0.5
        });
        if mass.neck && 2 * over.count() >= mass.cells.len() {
            Kind::Bridge
        } else if long > 2.5 * short
            && high > 0.5 * short
            && (long > 4.0 * short || (short < 3.0 && short < 0.4 * long.max(high)))
        {
            Kind::Wall
        } else if high > 1.4 * long {
            Kind::Tower
        } else if high < 0.15 * long && high < 1.5 {
            Kind::Platform
        } else {
            Kind::Building
        }
    }

    /// A mass as a recipe: an upright prism round its cells, with the
    /// objects that stand on them. `None` when it is too small.
    fn stands(&self, plan: &Plan, mass: &Mass) -> Option<Recipe> {
        let (s, grid) = (self.settings, &plan.grid);
        let bounds = self.bounds(&mass.faces);
        let size: Vec3 = std::array::from_fn(|k| bounds[1][k] - bounds[0][k]);
        let area = mass.cells.len() as f32 * grid.cell * grid.cell;
        if mass.faces.len() < 8
            || size[0].max(size[1]).max(size[2]) < s.least
            || area < s.least * s.least
        {
            return None;
        }
        let mine: BTreeSet<u32> = mass.cells.iter().copied().collect();
        // The ground just outside it; with none, the lowest it reaches.
        let reach = (1.0 / grid.cell).ceil() as usize;
        let mut heights = Vec::new();
        for &cell in mass.cells.iter().filter(|c| {
            grid.round(**c as usize)
                .any(|n| !mine.contains(&(n as u32)))
        }) {
            let (x, y) = (cell as usize % grid.size[0], cell as usize / grid.size[0]);
            for [dx, dy] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                let to = |k: usize, way: isize| k.checked_add_signed(way * reach as isize);
                let (Some(x), Some(y)) = (to(x, dx), to(y, dy)) else {
                    continue;
                };
                let n = y * grid.size[0] + x;
                if x < grid.size[0]
                    && y < grid.size[1]
                    && plan.owner[n] == 0
                    && plan.columns[n].ground.is_finite()
                {
                    heights.push(plan.columns[n].ground);
                }
            }
        }
        heights.sort_by(f32::total_cmp);
        let met = heights.get(heights.len() / 2).copied();

        let placements: Vec<u32> = self
            .measured
            .objects
            .iter()
            .filter(|(number, _)| !mass.without.contains(*number))
            .filter(|(_, o)| {
                o.built
                    && grid
                        .at(o.middle)
                        .is_some_and(|c| mine.contains(&(c as u32)))
            })
            .map(|(number, _)| *number)
            .collect();
        let front = self.front(&mass.faces, middle(&grid.outline(&mass.cells, 8)));
        let kind = if self.measured.rocks {
            Kind::Rock
        } else {
            self.kind(plan, mass, front)
        };
        let mut recipe = self.recipe(kind, met.unwrap_or(bounds[0][2]), placements);
        recipe.style = self.style(&mass.faces);
        recipe.front = front;
        let outline = self.outline(plan, &mass.cells, front);
        recipe.cut = vec![Volume::Prism {
            prism: outline.iter().map(|p| p.map(hundredth)).collect(),
            from: hundredth(mass.floor.unwrap_or(bounds[0][2] - 0.05)),
            to: hundredth(bounds[1][2] + 0.05),
        }];
        if !mass.flats.is_empty() {
            recipe.leave.volumes.push(Volume::Flats {
                flats: mass.flats.clone(),
            });
        }
        Some(recipe)
    }

    /// Roofed rooms, grouped and cut at their doorways.
    fn chunks(&self) -> Vec<Chunk> {
        let level = self.level;
        let bounds: Vec<[f32; 6]> = level.clusters.iter().map(|c| c.bounds).collect();
        // Wound to face the side that shows, as `interior::cut` takes them.
        let surfaces: Vec<Surface> = level
            .structure
            .faces
            .iter()
            .enumerate()
            .filter(|(i, _)| self.measured.belongs(level, *i))
            .map(|(_, f)| {
                let mut ring = points(f).to_vec();
                let shown = f.corners.iter().fold([0.0; 3], |sum, c| add(sum, c.normal));
                if dot(cross(sub(ring[1], ring[0]), sub(ring[2], ring[0])), shown) < 0.0 {
                    ring.reverse();
                }
                Surface {
                    ring,
                    shader: None,
                    flags: 0,
                }
            })
            .collect();
        interior::cut(&bounds, &level.portals, &surfaces)
    }

    /// Roofed rooms, but for those inside a standing structure that is no
    /// wider than a room may be. One in a wider structure is a part of it.
    fn rooms(&self, chunks: &[Chunk], drafts: &mut Vec<Draft>, found: &mut Found) {
        let level = self.level;
        let shapes: Vec<(Vec<Convex>, f32, u32)> = drafts
            .iter()
            .map(|d| {
                let shapes = d.recipe.cut.iter().filter_map(Convex::new).collect();
                (shapes, d.width, d.id)
            })
            .collect();
        for chunk in chunks {
            let [x0, x1, y0, y1, z0, z1] = chunk.bounds;
            let centre = [0.5 * (x0 + x1), 0.5 * (y0 + y1), 0.5 * (z0 + z1)];
            let round: Vec<(f32, u32)> = shapes
                .iter()
                .filter(|(shapes, ..)| shapes.iter().any(|c| c.holds(centre)))
                .map(|(_, width, id)| (*width, *id))
                .collect();
            if round.iter().any(|(width, _)| *width <= self.settings.wide) {
                continue;
            }
            if (x1 - x0).max(y1 - y0) < 2.0 * self.settings.least {
                found.small += 1;
                continue;
            }
            let of = round.iter().min_by(|a, b| a.0.total_cmp(&b.0));
            let rooms: BTreeSet<u32> = chunk.clusters.iter().map(|c| *c as u32).collect();
            let inside = |p: Vec3| {
                chunk
                    .clusters
                    .iter()
                    .any(|c| level.clusters[*c].holds(p, 0.1))
            };
            let placements: Vec<u32> = self
                .measured
                .objects
                .iter()
                .filter(|(_, o)| o.built && inside(o.middle))
                .map(|(number, _)| *number)
                .collect();
            let faces: Vec<u32> = (0..level.structure.faces.len())
                .filter(|i| self.measured.belongs(level, *i))
                .filter(|i| matches!(level.structure.faces[*i].part, Part::Room(r) if rooms.contains(&r)))
                .map(|i| i as u32)
                .collect();
            // Its floor is at its lowest doorway, and its front its widest.
            let floor = chunk
                .sockets
                .iter()
                .map(|s| s.at[2])
                .fold(f32::INFINITY, f32::min);
            let widest = chunk
                .sockets
                .iter()
                .max_by(|a, b| a.width.total_cmp(&b.width));
            let mut recipe = self.recipe(
                Kind::Room,
                if floor.is_finite() { floor } else { z0 },
                placements,
            );
            recipe.style = self.style(&faces);
            recipe.front =
                widest.map_or(0.0, |s| s.normal[1].atan2(s.normal[0]).to_degrees().round());
            recipe.cut = vec![Volume::Rooms {
                rooms: rooms.into_iter().collect(),
            }];
            recipe.note = match chunk.sockets.len() {
                1 => "1 doorway.".into(),
                n => format!("{n} doorways."),
            };
            let width = (x1 - x0).max(y1 - y0);
            self.draft(drafts, recipe, of.map(|(_, id)| *id), width);
        }
    }

    /// Objects that stand together in a room and are less than most of it.
    /// The first `standing` drafts are what stands: a prop in one no wider
    /// than a room may be is that structure's, and one in a wider structure
    /// is a part of it.
    fn props(&self, standing: usize, drafts: &mut Vec<Draft>) {
        let s = self.settings;
        let mut used = BTreeSet::new();
        let mut within: BTreeMap<u32, u32> = BTreeMap::new();
        for d in &drafts[..standing] {
            let objects = d.recipe.placements.iter().flatten().copied();
            if d.width <= s.wide {
                used.extend(objects);
            } else {
                // The last is the closest round it.
                within.extend(objects.map(|number| (number, d.id)));
            }
        }
        let room_of = |p: Vec3| {
            let rooms = self.level.clusters.iter().filter(|c| c.holds(p, 0.0));
            let floor =
                |c: &&crate::Cluster| (c.bounds[1] - c.bounds[0]) * (c.bounds[3] - c.bounds[2]);
            rooms.min_by(|a, b| floor(a).total_cmp(&floor(b)))
        };
        let loose: Vec<(u32, &Object)> = self
            .measured
            .objects
            .iter()
            .filter(|(number, o)| o.built && !used.contains(*number))
            .filter(|(_, o)| room_of(o.middle).is_some_and(|c| !c.sky))
            .map(|(number, o)| (*number, o))
            .collect();
        let close = |a: &[Vec3; 2], b: &[Vec3; 2]| {
            (0..3).all(|k| a[0][k] - b[1][k] <= s.near && b[0][k] - a[1][k] <= s.near)
        };
        let mut group: Vec<usize> = (0..loose.len()).collect();
        for i in 0..loose.len() {
            for j in 0..i {
                if close(&loose[i].1.bounds, &loose[j].1.bounds) {
                    let (a, b) = (root(&mut group, i), root(&mut group, j));
                    group[a.max(b)] = a.min(b);
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..loose.len() {
            groups.entry(root(&mut group, i)).or_default().push(i);
        }
        for members in groups.values() {
            let mut bounds = EMPTY;
            members
                .iter()
                .flat_map(|i| loose[*i].1.bounds)
                .for_each(|p| grow(&mut bounds, p));
            let size: Vec3 = std::array::from_fn(|k| bounds[1][k] - bounds[0][k]);
            let long = size[0].max(size[1]).max(size[2]);
            let faces: Vec<u32> = members
                .iter()
                .flat_map(|i| loose[*i].1.faces.iter().copied())
                .collect();
            let room = room_of(scale(add(bounds[0], bounds[1]), 0.5));
            let most_of_it = room.is_some_and(|c| {
                let c = c.bounds;
                size[0].max(size[1]) > 0.6 * (c[1] - c[0]).max(c[3] - c[2])
            });
            if long < s.least || long > 12.0 || faces.len() < 40 || most_of_it {
                continue;
            }
            let placements: Vec<u32> = members.iter().map(|i| loose[*i].0).collect();
            let count = placements.len();
            let mut recipe = self.recipe(Kind::Props, bounds[0][2], placements);
            recipe.style = self.style(&faces);
            recipe.front = self.front(
                &faces,
                [
                    0.5 * (bounds[0][0] + bounds[1][0]),
                    0.5 * (bounds[0][1] + bounds[1][1]),
                ],
            );
            recipe.note = match count {
                1 => "1 placed object.".into(),
                n => format!("{n} placed objects."),
            };
            let of = within.get(&loose[members[0]].0).copied();
            self.draft(drafts, recipe, of, long);
        }
    }

    fn recipe(&self, kind: Kind, ground: f32, placements: Vec<u32>) -> Recipe {
        Recipe {
            key: String::new(),
            name: String::new(),
            level: self.row.name.clone(),
            bsp: self.level.structure.bsp,
            style: self.row.style,
            kind,
            state: State::Proposed,
            ground: hundredth(ground),
            front: 0.0,
            keep_ground: false,
            placements: Some(placements),
            cut: Vec::new(),
            leave: Leave::default(),
            tags: Vec::new(),
            capped: false,
            close: Vec::new(),
            note: String::new(),
            part_of: None,
        }
    }

    /// Who built it: the folder most of its materials are in, or the
    /// level's own style when those folders name nobody.
    fn style(&self, faces: &[u32]) -> Style {
        let mut areas = [0.0f32; 3];
        let mut all = 0.0;
        for i in faces {
            let i = *i as usize;
            let area = self.measured.faces[i].1;
            all += area;
            let material = usize::from(self.level.structure.faces[i].material);
            let Some(m) = self.level.structure.materials.get(material) else {
                continue;
            };
            let name = m.name.to_ascii_lowercase().replace('/', "\\");
            for (sum, folder) in
                areas
                    .iter_mut()
                    .zip(["\\human\\", "\\covenant\\", "\\forerunner\\"])
            {
                *sum += if name.contains(folder) { area } else { 0.0 };
            }
        }
        let styles = [Style::Human, Style::Covenant, Style::Forerunner];
        styles
            .into_iter()
            .zip(areas)
            .filter(|(_, area)| *area > 0.4 * all)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(self.row.style, |(style, _)| style)
    }

    /// The way it faces: square to most of its walls, on the side towards
    /// the middle of the level.
    fn front(&self, faces: &[u32], at: [f32; 2]) -> f32 {
        // Four times an angle is the same for walls square to each other.
        let (mut c, mut s) = (0.0f32, 0.0f32);
        for i in faces {
            let p = points(&self.level.structure.faces[*i as usize]);
            let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let flat = n[0].hypot(n[1]);
            if flat > n[2].abs() {
                let four = 4.0 * n[1].atan2(n[0]);
                c += flat * four.cos();
                s += flat * four.sin();
            }
        }
        let square = 0.25 * s.atan2(c);
        let towards = [0, 1].map(|k| self.measured.middle[k] - at[k]);
        let faces_middle = |angle: &f32| angle.cos() * towards[0] + angle.sin() * towards[1];
        let front = (0..4)
            .map(|k| square + k as f32 * std::f32::consts::FRAC_PI_2)
            .max_by(|a, b| faces_middle(a).total_cmp(&faces_middle(b)))
            .unwrap_or(square);
        let degrees = front.to_degrees().round();
        // From -179 to 180.
        hundredth(if degrees > 180.0 {
            degrees - 360.0
        } else {
            degrees
        })
    }

    /// Takes it out as the recipe says, and keeps it unless it is just like
    /// one already there or nearly all of what it is a part of.
    fn propose(&self, draft: Draft, kin: &mut Kin, found: &mut Found) {
        let of = draft.of.map(|of| *kin.same.get(&of).unwrap_or(&of));
        if of.is_some_and(|of| kin.gone.contains(&of)) {
            kin.gone.insert(draft.id);
            return;
        }
        let taken = take(self.level, &draft.recipe, &self.row.words());
        if taken.faces.is_empty() {
            found.small += 1;
            kin.gone.insert(draft.id);
            return;
        }
        let whole = found.proposals.iter().find(|p| Some(p.id) == of);
        if let Some(whole) = whole
            && taken.area >= NEARLY_ALL * whole.taken.area
        {
            kin.same.insert(draft.id, whole.id);
            return;
        }
        let at = [0, 1].map(|k| hundredth(0.5 * (taken.bounds[0][k] + taken.bounds[1][k])));
        let kind = draft.recipe.kind;
        let mut same = found.proposals.iter_mut();
        if let Some(twin) = same.find(|p| p.recipe.kind == kind && alike(&p.taken, &taken)) {
            twin.twins.push(at);
            kin.gone.insert(draft.id);
            return;
        }
        let backdrop = match draft.hangs {
            true => Some(Backdrop::Hangs),
            false => draft.unused.then(|| self.backdrop(&taken)).flatten(),
        };
        if backdrop.is_some() {
            // Only whole: its parts are nothing to build with.
            kin.gone.insert(draft.id);
        }
        found.proposals.push(Proposal {
            id: draft.id,
            of,
            backdrop,
            ..Proposal::new(draft.recipe, taken)
        });
    }

    /// Whether something nobody goes in is only for looking at.
    fn backdrop(&self, taken: &Taken) -> Option<Backdrop> {
        let (s, played) = (self.settings, &self.level.played);
        let share = backs(self.level, taken, &self.measured.matters);
        if share >= s.backs {
            return Some(Backdrop::Shell(share));
        }
        if played.len() < FEW_PLACES {
            return None;
        }
        let off = |p: &Vec3| {
            let along = |k: usize| {
                (taken.bounds[0][k] - p[k])
                    .max(p[k] - taken.bounds[1][k])
                    .max(0.0)
            };
            along(0).hypot(along(1))
        };
        let far = played.iter().map(off).fold(f32::INFINITY, f32::min);
        (far > s.far).then_some(Backdrop::Far(far))
    }
}

/// A place as a recipe file has it.
fn place(p: &Vec3) -> Vec3 {
    p.map(fine)
}

/// The middle of an outline's box.
fn middle(outline: &[[f32; 2]]) -> [f32; 2] {
    [0, 1].map(|k| {
        let low = outline.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
        let high = outline
            .iter()
            .map(|p| p[k])
            .fold(f32::NEG_INFINITY, f32::max);
        0.5 * (low + high)
    })
}

/// Whether two structures are the same one built twice, turned any way:
/// nearly the same height, faces, and area of each material.
fn alike(a: &Taken, b: &Taken) -> bool {
    let near = |a: f32, b: f32, share: f32| (a - b).abs() <= share * a.max(b);
    if !near(a.size()[2], b.size()[2], 0.03)
        || !near(a.area, b.area, 0.05)
        || !near(a.faces.len() as f32, b.faces.len() as f32, 0.08)
    {
        return false;
    }
    let mut areas: BTreeMap<u16, f32> = BTreeMap::new();
    for (sign, taken) in [(1.0, a), (-1.0, b)] {
        for f in &taken.faces {
            let p = points(&f.face);
            let area = 0.5 * length(cross(sub(p[1], p[0]), sub(p[2], p[0])));
            *areas.entry(f.face.material).or_default() += sign * area;
        }
    }
    areas.values().map(|d| d.abs()).sum::<f32>() <= 0.1 * a.area.max(b.area)
}

/// Those of `among`, which are parts of one thing or of none, worth a look:
/// the `most` largest, standing structures first, at most half rooms and a
/// sixth props while there are others. In the order they were found.
fn picked(proposals: &[Proposal], among: &[usize], most: usize) -> Vec<usize> {
    if among.len() <= most {
        return among.to_vec();
    }
    let mut order = among.to_vec();
    order.sort_by(|a, b| {
        let area = |i: usize| proposals[i].taken.area;
        area(*b).total_cmp(&area(*a)).then(a.cmp(b))
    });
    let (indoors, outside): (Vec<usize>, Vec<usize>) = order
        .into_iter()
        .partition(|i| matches!(proposals[*i].recipe.kind, Kind::Room | Kind::Props));
    let (rooms, props): (Vec<usize>, Vec<usize>) = indoors
        .into_iter()
        .partition(|i| proposals[*i].recipe.kind == Kind::Room);
    let props = &props[..props.len().min(most / 6)];
    let room = most - props.len();
    let few_rooms = rooms
        .len()
        .min((most / 2).max(room.saturating_sub(outside.len())));
    let few_outside = outside.len().min(room - few_rooms);
    let mut keep = [&outside[..few_outside], &rooms[..few_rooms], props].concat();
    keep.sort_unstable();
    keep
}

/// Keeps the proposals of a level worth a look, over all its structure BSPs:
/// at most `most` that are part of nothing, as many parts of each thing
/// kept, and a third as many of its backdrop. They are put in the order they
/// are numbered in, each followed by its parts, with the backdrop last.
/// Returns what was left out, the largest first, without the parts of
/// anything left out itself.
pub fn choose(proposals: &mut Vec<Proposal>, most: usize) -> Vec<Proposal> {
    let mut parts: BTreeMap<Option<u32>, Vec<usize>> = BTreeMap::new();
    for (i, p) in proposals.iter().enumerate() {
        parts.entry(p.of).or_default().push(i);
    }
    let (backdrop, standing): (Vec<usize>, Vec<usize>) = parts
        .remove(&None)
        .unwrap_or_default()
        .into_iter()
        .partition(|i| proposals[*i].backdrop.is_some());
    // The next is the last.
    let mut next = picked(proposals, &backdrop, most.div_ceil(3));
    next.reverse();
    next.extend(picked(proposals, &standing, most).into_iter().rev());
    let mut keep = Vec::new();
    while let Some(i) = next.pop() {
        keep.push(i);
        let own = parts.get(&Some(proposals[i].id));
        let own = own.map_or(Vec::new(), |own| picked(proposals, own, most));
        next.extend(own.into_iter().rev());
    }
    let mut all: Vec<Option<Proposal>> = proposals.drain(..).map(Some).collect();
    proposals.extend(keep.into_iter().filter_map(|i| all[i].take()));
    let kept: BTreeSet<u32> = proposals.iter().map(|p| p.id).collect();
    let mut left: Vec<Proposal> = all
        .into_iter()
        .flatten()
        .filter(|p| p.of.is_none_or(|of| kept.contains(&of)))
        .collect();
    left.sort_by(|a, b| b.taken.area.total_cmp(&a.taken.area));
    left
}

/// Takes out the parts that do not stand on their own, once they are settled:
/// a part is one body, and open only where another piece can join it, at a
/// doorway, the end of a walkway or between two floors. The good parts of a
/// part taken out are its whole's. Returns those taken out, each with why.
pub fn stand_alone(proposals: &mut Vec<Proposal>) -> Vec<(Proposal, String)> {
    let mut wholes: BTreeMap<u32, Option<u32>> = BTreeMap::new();
    let mut out = Vec::new();
    for mut p in std::mem::take(proposals) {
        // A whole comes before its parts, so what is over it is known.
        while let Some(of) = p.of
            && let Some(over) = wholes.get(&of)
        {
            p.of = *over;
        }
        match p.of.and_then(|_| lacking(&p)) {
            Some(why) => {
                wholes.insert(p.id, p.of);
                out.push((p, why));
            }
            None => proposals.push(p),
        }
    }
    out
}

/// Why a settled part does not stand on its own.
fn lacking(p: &Proposal) -> Option<String> {
    let (closed, joints) = (&p.settled.closed, &p.settled.joints);
    let bays = joints.iter().filter(|j| j.kind == JointKind::Bay).count();
    if bays > 0 {
        return Some("it is cut through the middle of a building".into());
    }
    let open: f32 = closed.left.iter().map(|(hole, _)| hole.length).sum();
    if open > OPEN {
        return Some(match closed.left.len() {
            1 => "1 hole is left open".into(),
            n => format!("{n} holes are left open"),
        });
    }
    if joints.len() > JOINTS {
        return Some(format!("it is open at {} joints", joints.len()));
    }
    let body = together(&p.taken);
    (body < ONE_BODY).then(|| format!("only {:.0}% of it hangs together", 100.0 * body))
}

/// Gives each its key and a name to go by until a person names it: `2-1` is
/// the first part of the second. A whole comes before its parts, as
/// [`choose`] puts them.
pub fn number(proposals: &mut [Proposal], row: &LevelRow) {
    let level = row.name.replace('_', "-");
    let mut marks: BTreeMap<u32, String> = BTreeMap::new();
    let mut counts: BTreeMap<Option<u32>, usize> = BTreeMap::new();
    let mut backdrops = 0;
    for p in proposals.iter_mut() {
        let whole = p.of.and_then(|of| marks.get(&of)).cloned();
        let mark = if p.backdrop.is_some() {
            backdrops += 1;
            format!("backdrop-{backdrops}")
        } else {
            let count = counts.entry(p.of).or_default();
            *count += 1;
            match &whole {
                Some(whole) => format!("{whole}-{count}"),
                None => count.to_string(),
            }
        };
        p.recipe.key = format!("{level}-{mark}");
        p.recipe.name = if p.backdrop.is_some() {
            format!("{} backdrop {backdrops}", row.title)
        } else if p.recipe.kind == Kind::Level {
            format!("Whole {}", row.title)
        } else {
            format!("{} {} {mark}", row.title, p.recipe.kind.key())
        };
        p.recipe.part_of = whole.map(|whole| format!("{level}-{whole}"));
        marks.insert(p.id, mark);
    }
    for p in proposals.iter_mut() {
        let has = match counts.get(&Some(p.id)) {
            None => continue,
            Some(1) => "It has 1 part.".to_string(),
            Some(n) => format!("It has {n} parts."),
        };
        p.recipe.note = [has.as_str(), p.recipe.note.as_str()]
            .join(" ")
            .trim_end()
            .into();
    }
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
