//! Proposals: the parts of a level that hang together and are not terrain,
//! as recipe rows for a person to judge and name.
//!
//! Three looks at a level:
//!
//! - Standing structures. Seen from above, the cells with something built
//!   that rises off what is under it. Cells a small gap apart are one mass.
//!   A mass is parted at its necks, and a neck between two masses is a
//!   bridge.
//! - Rooms. `pathfind::interior` groups roofed rooms and cuts them at their
//!   doorways.
//! - Props. Placed objects inside a room that stand close together.

use std::collections::{BTreeMap, BTreeSet};

use building_kit::Part;
use mesh_edit::math::{Vec3, add, cross, dot, length, scale, sub};
use pathfind::interior::{self, Surface};

use crate::level::{EMPTY, Level, grow, placement, points};
use crate::matter::{Matter, matter};
use crate::plan::Grid;
use crate::recipe::{Kind, Leave, LevelRow, Recipe, State, Style, Volume, hundredth};
use crate::take::{Taken, take};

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
    /// A neck at least this long between two parts is a bridge.
    pub bridge: f32,
    /// A yard walled all round up to this area is part of its mass.
    pub yard: f32,
    /// A mass up to this wide is proposed whole as well as in parts.
    pub whole: f32,
    /// Nothing smaller each way than this is proposed.
    pub least: f32,
    /// Anything wider is counted and left out.
    pub widest: f32,
    /// Props closer than this stand together.
    pub near: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            cell: 0.25,
            rise: 1.0,
            paving: 8.0,
            gap: 0.5,
            neck: 2.5,
            bridge: 2.5,
            yard: 150.0,
            whole: 48.0,
            least: 2.0,
            widest: 64.0,
            near: 0.4,
        }
    }
}

/// One proposal and what helps to judge it.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub recipe: Recipe,
    pub taken: Taken,
    /// Others just like it in the same structure BSP, by where they stand.
    pub twins: Vec<[f32; 2]>,
}

/// What a structure BSP gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub proposals: Vec<Proposal>,
    /// Masses and rooms too small to propose.
    pub small: usize,
    /// Masses too wide to propose, by width and where they stand.
    pub wide: Vec<(f32, [f32; 2])>,
    /// Area by material, widest first, and what each was taken for.
    pub materials: Vec<(String, Matter, f32)>,
}

/// The level's faces, measured once.
struct Measured {
    matters: Vec<Matter>,
    /// By face: middle and area.
    faces: Vec<(Vec3, f32)>,
    objects: BTreeMap<u32, Object>,
}

struct Object {
    faces: Vec<u32>,
    bounds: [Vec3; 2],
    middle: Vec3,
    area: f32,
    /// Mostly built, and so a structure's.
    built: bool,
}

/// Proposes structures. `row` is the level's row of the recipe file.
pub fn find(level: &Level, row: &LevelRow, settings: &Settings) -> Found {
    let measured = Measured::new(level, row);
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
    let mut recipes = look.standing(&mut found);
    let outside: Vec<Recipe> = recipes.clone();
    recipes.extend(look.rooms(&outside, &mut found));
    recipes.extend(look.props(&outside));
    for recipe in recipes {
        look.propose(recipe, &mut found);
    }
    found
}

impl Measured {
    fn new(level: &Level, row: &LevelRow) -> Measured {
        let words = row.words();
        let matters: Vec<Matter> = level
            .structure
            .materials
            .iter()
            .map(|m| matter(m, &words))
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
        Measured {
            matters,
            faces,
            objects,
        }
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
}

/// The masses' cells and faces.
struct Mass {
    cells: Vec<u32>,
    faces: Vec<u32>,
    bridge: bool,
    /// The mass it is a part of.
    of: u32,
}

impl Look<'_> {
    /// The structures that stand, whole and in their parts.
    fn standing(&self, found: &mut Found) -> Vec<Recipe> {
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
            return Vec::new();
        }
        let grid = Grid::over(&bounds, s.cell, 2.0);
        let columns = self.columns(&grid, &mine);
        let (closed, wholes) = self.masses(&grid, &columns);
        let (parts, bridges) = self.parts(&grid, &closed);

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
                cells: Vec::new(),
                faces: Vec::new(),
                bridge: bridges.contains(id),
                of: wholes[cell],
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

        let mut groups: BTreeMap<u32, Vec<&Mass>> = BTreeMap::new();
        for mass in masses.values() {
            groups.entry(mass.of).or_default().push(mass);
        }
        let mut out = Vec::new();
        for group in groups.values() {
            if group.len() > 1 {
                let whole = Mass {
                    cells: group.iter().flat_map(|m| m.cells.iter().copied()).collect(),
                    faces: group.iter().flat_map(|m| m.faces.iter().copied()).collect(),
                    bridge: false,
                    of: group[0].of,
                };
                if self.width(&whole) <= s.whole {
                    let mut recipe = self.stands(&grid, &columns, &owner, &whole);
                    if let Some(recipe) = &mut recipe {
                        recipe.note = format!("Whole, with {} parts of its own.", group.len());
                    }
                    out.extend(recipe);
                }
            }
            for mass in group {
                let wide = self.width(mass);
                if wide > s.widest {
                    let outline = grid.outline(&mass.cells, 4);
                    found.wide.push((wide, middle(&outline)));
                } else {
                    match self.stands(&grid, &columns, &owner, mass) {
                        Some(recipe) => out.push(recipe),
                        None => found.small += 1,
                    }
                }
            }
        }
        out
    }

    fn columns(&self, grid: &Grid, mine: &[bool]) -> Vec<Column> {
        let none = Column {
            built: [f32::INFINITY, f32::NEG_INFINITY],
            under: f32::INFINITY,
            ground: f32::NEG_INFINITY,
        };
        let mut out = vec![none; grid.len()];
        for (i, face) in self.level.structure.faces.iter().enumerate() {
            let is = self.measured.matter(self.level, i);
            let ground = matches!(is, Matter::Ground | Matter::Water);
            if !mine[i] && !ground {
                continue;
            }
            grid.cover(points(face), |cell, low, high| {
                let c = &mut out[cell];
                c.under = c.under.min(low);
                if mine[i] {
                    c.built = [c.built[0].min(low), c.built[1].max(high)];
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
        grid.fill(&mut closed, s.yard);
        let (regions, _) = grid.regions(&closed, true);
        (closed, regions)
    }

    /// Each cell's part, and which parts are bridges.
    fn parts(&self, grid: &Grid, closed: &[bool]) -> (Vec<u32>, BTreeSet<u32>) {
        let s = self.settings;
        let half = 0.5 * s.neck;
        let mut core: Vec<bool> = grid.depth(closed).iter().map(|d| *d >= half).collect();
        // A core of no size is a bulge in something narrow.
        let (regions, count) = grid.regions(&core, true);
        let mut sizes = vec![0usize; count + 1];
        regions.iter().for_each(|r| sizes[*r as usize] += 1);
        let speck = (1.0 / (grid.cell * grid.cell)) as usize;
        core.iter_mut()
            .zip(&regions)
            .for_each(|(c, r)| *c &= sizes[*r as usize] >= speck);
        let (mut parts, count) = grid.regions(&core, true);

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
        let (necks, neck_count) = grid.regions(&rest, true);
        let mut ends = vec![BTreeSet::new(); neck_count + 1];
        let mut boxes = vec![
            [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY
            ];
            neck_count + 1
        ];
        for (cell, neck) in necks.iter().enumerate().filter(|(_, n)| **n != 0) {
            let [x, y] = grid.middle(cell);
            let b = &mut boxes[*neck as usize];
            *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            ends[*neck as usize].extend(grid.round(cell).map(|n| parts[n]).filter(|p| *p != 0));
        }
        let bridge = |neck: usize| {
            let b = boxes[neck];
            ends[neck].len() >= 2 && (b[2] - b[0]).hypot(b[3] - b[1]) >= s.bridge
        };
        let mut bridges = BTreeSet::new();
        for (part, neck) in parts.iter_mut().zip(&necks) {
            if *neck != 0 && bridge(*neck as usize) {
                *part = count as u32 + neck;
                bridges.insert(*part);
            }
        }
        // Trimmings go to the part beside them.
        let trimmings: Vec<bool> = rest
            .iter()
            .zip(&parts)
            .map(|(rest, part)| *rest && *part == 0)
            .collect();
        grid.spread(&mut parts, &trimmings);
        (parts, bridges)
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

    /// A mass as a recipe: an upright prism round its cells, with the
    /// objects that stand on them. `None` when it is too small.
    fn stands(
        &self,
        grid: &Grid,
        columns: &[Column],
        owner: &[u32],
        mass: &Mass,
    ) -> Option<Recipe> {
        let s = self.settings;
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
                    && owner[n] == 0
                    && columns[n].ground.is_finite()
                {
                    heights.push(columns[n].ground);
                }
            }
        }
        heights.sort_by(f32::total_cmp);
        let met = heights.get(heights.len() / 2).copied();

        let placements: Vec<u32> = self
            .measured
            .objects
            .iter()
            .filter(|(_, o)| {
                o.built
                    && grid
                        .at(o.middle)
                        .is_some_and(|c| mine.contains(&(c as u32)))
            })
            .map(|(number, _)| *number)
            .collect();
        let long = size[0].max(size[1]);
        let short = size[0].min(size[1]);
        let kind = if mass.bridge {
            Kind::Bridge
        } else if size[2] > 1.4 * long {
            Kind::Tower
        } else if long > 4.0 * short && size[2] > 0.5 * short {
            Kind::Wall
        } else if size[2] < 0.15 * long && size[2] < 1.5 {
            Kind::Platform
        } else {
            Kind::Building
        };
        let outline = grid.outline(&mass.cells, 8);
        let mut recipe = self.recipe(kind, met.unwrap_or(bounds[0][2]), placements);
        recipe.style = self.style(&mass.faces);
        recipe.front = self.front(&mass.faces, middle(&outline));
        recipe.cut = vec![Volume::Prism {
            prism: outline.iter().map(|p| p.map(hundredth)).collect(),
            from: hundredth(bounds[0][2] - 0.05),
            to: hundredth(bounds[1][2] + 0.05),
        }];
        if met.is_none() {
            recipe.note = "It met no ground: the ground line is its lowest point.".into();
        }
        Some(recipe)
    }

    /// Roofed rooms, but for those inside a standing structure.
    fn rooms(&self, outside: &[Recipe], found: &mut Found) -> Vec<Recipe> {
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
        let mut out = Vec::new();
        for chunk in interior::cut(&bounds, &level.portals, &surfaces) {
            let [x0, x1, y0, y1, z0, z1] = chunk.bounds;
            let centre = [0.5 * (x0 + x1), 0.5 * (y0 + y1), 0.5 * (z0 + z1)];
            let covered = outside
                .iter()
                .flat_map(|r| &r.cut)
                .filter_map(crate::Convex::new);
            if covered.into_iter().any(|c| c.holds(centre)) {
                continue;
            }
            if (x1 - x0).max(y1 - y0) < 2.0 * self.settings.least {
                found.small += 1;
                continue;
            }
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
            recipe.note = format!("{} doorways.", chunk.sockets.len());
            out.push(recipe);
        }
        out
    }

    /// Objects that stand together in a room and are less than most of it.
    fn props(&self, outside: &[Recipe]) -> Vec<Recipe> {
        let s = self.settings;
        let used: BTreeSet<u32> = outside
            .iter()
            .flat_map(|r| r.placements.iter().flatten().copied())
            .collect();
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
        fn root(group: &mut [usize], mut i: usize) -> usize {
            while group[i] != i {
                group[i] = group[group[i]];
                i = group[i];
            }
            i
        }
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
        let mut out = Vec::new();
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
            recipe.note = format!("{count} placed objects.");
            out.push(recipe);
        }
        out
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
            note: String::new(),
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
        let mut bounds = EMPTY;
        for (i, (middle, _)) in self.measured.faces.iter().enumerate() {
            if self.measured.belongs(self.level, i) {
                grow(&mut bounds, *middle);
            }
        }
        let towards = [0, 1].map(|k| 0.5 * (bounds[0][k] + bounds[1][k]) - at[k]);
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
    /// one already there.
    fn propose(&self, recipe: Recipe, found: &mut Found) {
        let taken = take(self.level, &recipe, &self.row.words());
        if taken.faces.is_empty() {
            found.small += 1;
            return;
        }
        let at = [0, 1].map(|k| hundredth(0.5 * (taken.bounds[0][k] + taken.bounds[1][k])));
        let mut same = found.proposals.iter_mut();
        if let Some(twin) = same.find(|p| p.recipe.kind == recipe.kind && alike(&p.taken, &taken)) {
            twin.twins.push(at);
            return;
        }
        found.proposals.push(Proposal {
            recipe,
            taken,
            twins: Vec::new(),
        });
    }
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

/// The `most` proposals of a level worth a look, over all its structure
/// BSPs: standing structures first, at most half rooms and a sixth props
/// while there are others, by area. Returns how many were left out.
pub fn choose(proposals: &mut Vec<Proposal>, most: usize) -> usize {
    let all = proposals.len();
    let mut order: Vec<usize> = (0..all).collect();
    order.sort_by(|a, b| {
        proposals[*b]
            .taken
            .area
            .total_cmp(&proposals[*a].taken.area)
            .then(a.cmp(b))
    });
    let of = |standing: bool, kind: Kind| -> Vec<usize> {
        let fits = |i: &usize| {
            let k = proposals[*i].recipe.kind;
            if standing {
                !matches!(k, Kind::Room | Kind::Props)
            } else {
                k == kind
            }
        };
        order.iter().copied().filter(fits).collect()
    };
    let (outside, rooms, props) = (
        of(true, Kind::Building),
        of(false, Kind::Room),
        of(false, Kind::Props),
    );
    let props = &props[..props.len().min(most / 6)];
    let room = most - props.len();
    let few_rooms = rooms
        .len()
        .min((most / 2).max(room.saturating_sub(outside.len())));
    let few_outside = outside.len().min(room - few_rooms);
    let mut keep: Vec<usize> = Vec::with_capacity(most);
    keep.extend(&outside[..few_outside]);
    keep.extend(&rooms[..few_rooms]);
    keep.extend(props);
    // In the order they were found: by structure BSP, standing ones first.
    keep.sort_unstable();
    let mut index = 0;
    proposals.retain(|_| {
        index += 1;
        keep.binary_search(&(index - 1)).is_ok()
    });
    all - proposals.len()
}

/// Gives each its key and a name to go by until a person names it.
pub fn number(proposals: &mut [Proposal], row: &LevelRow) {
    let level = row.name.replace('_', "-");
    for (i, p) in proposals.iter_mut().enumerate() {
        p.recipe.key = format!("{level}-{}", i + 1);
        p.recipe.name = format!("{} {} {}", row.title, p.recipe.kind.key(), i + 1);
    }
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
