//! A structure cut off a level, made ready to build from: its walls square
//! to the axes, its middle over 0, 0 and the ground at height 0.

use building_kit::geom::{Transform, Vec2, Vec3, dot, length, sub};
use building_kit::{Face, Material};
use structure_pack::{
    Joint, JointKind, Level, Lid, Matter, Plinth, Proposal, Recipe, Words, matter, plinth, shut,
};

use crate::glow::unlit;
use crate::mass::{Mass, Palette, Skin, level};

/// Directions are counted in this many slots a quarter turn.
const SLOTS: usize = 180;
/// The share of the foot that lies no higher than where the ground is put,
/// unless more than [`HIDDEN`] of the structure's area would be under it.
const UP: f32 = 0.9;
pub const HIDDEN: f32 = 0.5;
/// And the share that lies lower than what is counted as buried.
const DOWN: f32 = 0.1;
/// Where the ground of a cliff may be put, as shares of the foot that lie
/// lower. The first that leaves the plinth no more than [`TALL`] is taken.
const LOWER: [f32; 4] = [0.0, 0.1, 0.25, 0.5];
/// The most a plinth measures, as a share of what stands on it.
const TALL: f32 = 0.5;
/// How far a plinth goes on into the ground.
const INTO: f32 = 0.25;
/// Two structures are the same when no side differs by more than this, in
/// units, nor their area by more than this share.
const SIDE: f32 = 0.05;
const AREA: f32 = 0.002;
/// What the key of a structure with its joints closed off ends with.
const SHUT: &str = "-shut";
/// An edge this little above the ground is on it.
pub const ON_GROUND: f32 = 0.3;

/// A whole structure of the game.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub key: String,
    pub name: String,
    pub recipe: Recipe,
    /// The levels that have it.
    pub levels: Vec<String>,
    pub mass: Mass,
    /// Where the level's own space lies in this one.
    pub moved: Transform,
    /// The way its front faces, level and one long.
    pub front: Vec2,
    /// How far its foot runs below where the ground was put, in units.
    pub buried: f32,
    /// No ground met it, so it was set down on its lowest point.
    pub hangs: bool,
    /// Its foot climbs a cliff: most of it lies lower than where most of its
    /// foot does, so it was set down where the lowest of its foot is, or on a
    /// plinth.
    pub cliff: bool,
    /// How high the walls are that carry its foot down to level ground, at
    /// their highest. 0 for none.
    pub plinth: f32,
    /// Only made to be seen from afar.
    pub backdrop: bool,
    /// How many of its glowing strips are built unlit.
    pub unlit: usize,
    /// Where it was parted from something larger, or a doorway leads out of
    /// it. Each is open until another structure stands against it.
    pub joints: Vec<Joint>,
}

/// The turn that lays the way most of the walls face along an axis.
fn square(faces: &[(Vec3, f32)]) -> [f32; 2] {
    // A direction in the quarter round +x, and which slot it is in.
    let fold = |n: Vec3| -> Option<(usize, Vec2)> {
        let long = (n[0] * n[0] + n[1] * n[1]).sqrt();
        if long < 0.7 {
            return None;
        }
        let mut d = [n[0] / long, n[1] / long];
        while !(d[0] > 0.0 && d[1] > -d[0] && d[1] <= d[0]) {
            d = [-d[1], d[0]];
        }
        let slot = (0.5 * (d[1] / d[0] + 1.0) * SLOTS as f32) as usize;
        Some((slot.min(SLOTS - 1), d))
    };
    let mut slots = vec![(0.0, [0.0; 2]); SLOTS];
    for (n, area) in faces {
        if let Some((slot, d)) = fold(*n) {
            let (all, sum) = &mut slots[slot];
            *all += area;
            *sum = [sum[0] + area * d[0], sum[1] + area * d[1]];
        }
    }
    let widest = (0..SLOTS).max_by(|a, b| slots[*a].0.total_cmp(&slots[*b].0));
    let [x, y] = widest.map_or([1.0, 0.0], |i| slots[i].1);
    let long = (x * x + y * y).sqrt();
    // A hair off square is square: the corners then stay just as they are.
    if long == 0.0 || (y / long).abs() < 1e-4 {
        [1.0, 0.0]
    } else {
        [x / long, -y / long]
    }
}

/// The height a share of the foot's length lies under.
fn under(foot: &[[Vec3; 2]], share: f32) -> Option<f32> {
    let mut parts: Vec<(f32, f32)> = foot
        .iter()
        .map(|[a, b]| (0.5 * (a[2] + b[2]), length(sub(*b, *a))))
        .collect();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let want = share * parts.iter().map(|p| p.1).sum::<f32>();
    let mut before = 0.0;
    let found = parts.iter().find(|(_, long)| {
        before += long;
        before >= want
    });
    found.or(parts.last()).map(|p| p.0)
}

/// Where a building's ground is put.
#[derive(Copy, Clone)]
struct Stands {
    ground: f32,
    buried: f32,
    hangs: bool,
    cliff: bool,
}

impl Stands {
    fn of(mass: &Mass) -> Stands {
        let top = under(&mass.foot, UP);
        let all: Vec<(f32, f32)> = mass.skins.iter().map(Skin::height).collect();
        let is_most_under = |ground: f32| {
            let under = all.iter().filter(|(z, _)| *z < ground).map(|(_, a)| a);
            under.sum::<f32>() > HIDDEN * all.iter().map(|(_, a)| a).sum::<f32>()
        };
        let cliff = top.is_some_and(is_most_under);
        let ground = if cliff {
            under(&mass.foot, LOWER[0])
        } else {
            top
        };
        let ground = ground.unwrap_or(mass.bounds()[0][2]);
        Stands {
            ground,
            buried: 0.0,
            hangs: top.is_none(),
            cliff,
        }
        .at(ground, &mass.foot)
    }

    /// With the ground at another height.
    fn at(self, ground: f32, foot: &[[Vec3; 2]]) -> Stands {
        let low = under(foot, DOWN).unwrap_or(ground);
        Stands {
            ground,
            buried: (ground - low).max(0.0),
            ..self
        }
    }

    /// Where else it could stand, with the walls it would need there.
    /// `None` where it stands as it is, or can't be made to.
    fn on_a_plinth(
        self,
        mass: &Mass,
        mut make: impl FnMut(f32) -> Option<Plinth>,
    ) -> Option<(Stands, Plinth)> {
        let hanging = |to: f32| gaping(&mass.foot, to + ON_GROUND);
        if self.hangs || hanging(self.ground) <= 0.0 {
            return None;
        }
        let shares = if self.cliff { &LOWER[..] } else { &[UP] };
        shares.iter().find_map(|share| {
            let ground = under(&mass.foot, *share)?;
            let made = make(ground - INTO)?;
            let standing = mass.along(crate::mass::Axis::Z, -ground).standing()?.1;
            let is_better = gaping(&made.left, ground + ON_GROUND) < hanging(ground);
            (made.area <= TALL * standing && is_better).then(|| (self.at(ground, &mass.foot), made))
        })
    }
}

/// How much of some edges is above a height.
fn gaping(edges: &[[Vec3; 2]], from: f32) -> f32 {
    let above = edges.iter().filter(|[a, b]| 0.5 * (a[2] + b[2]) > from);
    let long = above.map(|[a, b]| length(sub(*b, *a)));
    // An empty sum is -0.
    long.fold(0.0, |sum, long| sum + long)
}

/// The walls looked for below a structure, by how high they stand. They do
/// not depend on whether its joints are closed off.
type Plinths = Vec<(f32, Option<Plinth>)>;

impl Source {
    /// The structure of a proposal whose cut was made and closed
    /// (`Proposal::settle`). `None` when nothing of it is left.
    pub fn new(
        level: &Level,
        proposal: &Proposal,
        words: &Words,
        palette: &mut Palette,
    ) -> Option<Source> {
        Source::with(level, proposal, words, palette, None, &mut Vec::new())
    }

    /// The structure and, where it has one, the same closed off
    /// ([`Source::shut`]).
    pub fn both(
        level: &Level,
        proposal: &Proposal,
        words: &Words,
        palette: &mut Palette,
    ) -> [Option<Source>; 2] {
        let mut plinths = Plinths::new();
        let open = Source::with(level, proposal, words, palette, None, &mut plinths);
        let shut = Source::shut_on(level, proposal, words, palette, &mut plinths);
        [open, shut]
    }

    /// The same with every doorway and walkway that led on into something
    /// else closed off with the level's own stone, as a structure of its own.
    /// `None` when it had none, when one is wider than a walkway, and when
    /// anything of it would stay open.
    pub fn shut(
        level: &Level,
        proposal: &Proposal,
        words: &Words,
        palette: &mut Palette,
    ) -> Option<Source> {
        Source::shut_on(level, proposal, words, palette, &mut Vec::new())
    }

    fn shut_on(
        level: &Level,
        proposal: &Proposal,
        words: &Words,
        palette: &mut Palette,
        plinths: &mut Plinths,
    ) -> Option<Source> {
        let settled = &proposal.settled;
        let is_narrow = |j: &Joint| matches!(j.kind, JointKind::Doorway | JointKind::Bridge);
        if settled.joints.is_empty()
            || !settled.closed.left.is_empty()
            || !settled.joints.iter().all(is_narrow)
        {
            return None;
        }
        let words_of = words.of(proposal.recipe.kind);
        let lids: Option<Vec<Lid>> = (settled.joints.iter())
            .map(|j| shut(level, &proposal.taken, settled, &words_of, j))
            .collect();
        let mut out = Source::with(level, proposal, words, palette, Some(&lids?[..]), plinths)?;
        if out.mass.gaping()[0] > 0.0 {
            return None;
        }
        out.key += SHUT;
        out.name += ", closed off";
        out.recipe.key.clone_from(&out.key);
        out.recipe.name.clone_from(&out.name);
        Some(out)
    }

    /// Whether its joints are closed off ([`Source::shut`]).
    pub fn is_shut(&self) -> bool {
        self.key.ends_with(SHUT)
    }

    /// The key of the structure it is, joints closed off or not.
    pub fn own_key(&self) -> &str {
        self.key.strip_suffix(SHUT).unwrap_or(&self.key)
    }

    fn with(
        level: &Level,
        proposal: &Proposal,
        words: &Words,
        palette: &mut Palette,
        lids: Option<&[Lid]>,
        plinths: &mut Plinths,
    ) -> Option<Source> {
        let materials: &[Material] = &level.structure.materials;
        let words = &words.of(proposal.recipe.kind);
        let ids: Vec<u16> = materials.iter().map(|m| palette.id(m)).collect();
        let belongs: Vec<bool> = materials
            .iter()
            .map(|m| matter(m, words) != Matter::Ground)
            .collect();
        let settled = &proposal.settled;
        let patches = settled.closed.closed.iter().flat_map(|(_, p)| p);
        let faces = proposal
            .taken
            .faces
            .iter()
            .map(|f| f.face)
            .chain(patches.flat_map(|p| &p.faces).map(|f| f.face))
            .chain(
                lids.into_iter()
                    .flatten()
                    .flat_map(|l| &l.faces)
                    .map(|f| f.face),
            );
        let is_of_it = |f: &Face| belongs.get(usize::from(f.material)) == Some(&true);
        let skin = |face: Face| -> Option<Skin> {
            let object = match face.part {
                building_kit::Part::Object(n) => Some(n),
                building_kit::Part::Room(_) => None,
            };
            let mut skin = Skin {
                corners: face.corners,
                material: ids[usize::from(face.material)],
                object,
            };
            let shows = skin.corners.iter().fold([0.0; 3], |sum: Vec3, c| {
                std::array::from_fn(|k| sum[k] + c.normal[k])
            });
            if dot(skin.normal(), shows) < 0.0 {
                skin.corners.swap(1, 2);
            }
            (length(skin.normal()) > 1e-9).then_some(skin)
        };
        let skins: Vec<Skin> = faces.filter(is_of_it).filter_map(skin).collect();
        if skins.is_empty() {
            return None;
        }
        let objects = skins.iter().filter_map(|s| s.object).max();
        // What was cut open is a hole in a whole building: what no piece
        // closed, the joints, and doorways into rooms left behind.
        let holes = settled
            .closed
            .left
            .iter()
            .flat_map(|(hole, _)| &hole.edges)
            .map(|i| settled.edges[*i as usize].ends);
        let open_joints: &[Joint] = if lids.is_some() { &[] } else { &settled.joints };
        let joints = open_joints.iter().flat_map(|j| j.edges.iter().copied());
        let is_shut = |i: usize| {
            let mut closed = lids.into_iter().flatten().flat_map(|l| &l.edges);
            closed.any(|e| *e as usize == i)
        };
        let doors = settled.edges.iter().enumerate().filter(|(i, e)| {
            let left = match e.across {
                structure_pack::Across::Cut(_) => true,
                structure_pack::Across::Left { matter, .. } => matter.belongs(),
                structure_pack::Across::Open => false,
            };
            left && e.door.is_some() && !is_shut(*i)
        });
        let mut open: Vec<[Vec3; 2]> = Vec::new();
        for e in holes.chain(joints).chain(doors.map(|(_, e)| e.ends)) {
            // A doorway is a joint as well.
            if !open.contains(&e) {
                open.push(e);
            }
        }
        let mut mass = Mass {
            skins,
            open,
            foot: settled.foot.line.clone(),
            objects: objects.map_or(0, |n| n + 1),
        };
        let unlit = unlit(&mut mass, &palette.materials);
        let backdrop = proposal.backdrop.is_some();
        let (s, c) = proposal.recipe.front.to_radians().sin_cos();
        let mut stands = Stands::of(&mass);
        let mut high = 0.0;
        // Ground that came along is taken off it again above, and left no
        // edge that says where.
        let on = (!proposal.recipe.keep_ground).then(|| {
            stands.on_a_plinth(&mass, |to| {
                if let Some((_, had)) = plinths.iter().find(|(at, _)| *at == to) {
                    return had.clone();
                }
                let made = plinth(level, &proposal.taken, settled, words, to);
                plinths.push((to, made.clone()));
                made
            })
        });
        if let Some((at, made)) = on.flatten() {
            stands = at;
            high = made.high - INTO;
            let walls = made.faces.iter().filter_map(|f| skin(f.face));
            // They are the structure's own, whatever they were cut from.
            mass.skins.extend(walls.map(|s| Skin { object: None, ..s }));
            mass.foot
                .retain(|[a, b]| 0.5 * (a[2] + b[2]) <= at.ground + ON_GROUND);
            mass.foot.extend(made.ground);
            mass.foot.extend(made.left);
        }
        let recipe = proposal.recipe.clone();
        let mut out = Source::set(recipe, mass, [c, s], backdrop, stands);
        out.plinth = high;
        out.unlit = unlit;
        out.joints = open_joints.to_vec();
        for joint in &mut out.joints {
            joint.at = out.moved.point(joint.at);
            joint.out = out.moved.vector(joint.out);
            for e in &mut joint.edges {
                *e = e.map(|p| out.moved.point(p));
            }
        }
        Some(out)
    }

    /// Squares a building up and sets it on the ground.
    pub fn of(recipe: Recipe, mass: Mass, front: Vec2, backdrop: bool) -> Source {
        let stands = Stands::of(&mass);
        Source::set(recipe, mass, front, backdrop, stands)
    }

    fn set(recipe: Recipe, mass: Mass, front: Vec2, backdrop: bool, stands: Stands) -> Source {
        let walls: Vec<(Vec3, f32)> = mass
            .skins
            .iter()
            .map(Skin::normal)
            .filter(|n| level(*n) < 0.3)
            .map(|n| (n, length(n)))
            .map(|(n, long)| (n.map(|x| x / long), long))
            .collect();
        let mut moved = Transform {
            turn: square(&walls),
            ..Transform::default()
        };
        let [low, high] = mass.moved(&moved).bounds();
        moved.offset = [
            -0.5 * (low[0] + high[0]),
            -0.5 * (low[1] + high[1]),
            -stands.ground,
        ];
        let way = moved.vector([front[0], front[1], 0.0]);
        Source {
            key: recipe.key.clone(),
            name: recipe.name.clone(),
            levels: vec![recipe.level.clone()],
            recipe,
            buried: stands.buried,
            hangs: stands.hangs,
            cliff: stands.cliff,
            plinth: 0.0,
            mass: mass.moved(&moved),
            moved,
            front: [way[0], way[1]],
            backdrop,
            unlit: 0,
            joints: Vec::new(),
        }
    }

    /// Whether another is the same structure, wherever either was found.
    pub fn is_twin(&self, other: &Source) -> bool {
        if self.mass.skins.len() != other.mass.skins.len() {
            return false;
        }
        let size = |s: &Source| {
            let [low, high] = s.mass.bounds();
            let (x, y) = (high[0] - low[0], high[1] - low[1]);
            [x.min(y), x.max(y), high[2] - low[2]]
        };
        let (own, theirs) = (size(self), size(other));
        let (area, a) = (self.mass.area(), other.mass.area());
        (0..3).all(|k| (own[k] - theirs[k]).abs() <= SIDE) && (area - a).abs() <= AREA * area
    }

    /// Whether some level has both.
    pub fn is_beside(&self, other: &Source) -> bool {
        self.levels.iter().any(|l| other.levels.contains(l))
    }
}

impl Mass {
    /// The length of what is open above the ground: holes, and a foot the
    /// ground does not reach.
    pub fn gaping(&self) -> [f32; 2] {
        [gaping(&self.open, 0.0), gaping(&self.foot, ON_GROUND)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{BAY, hall};
    use crate::mass::Axis;
    use crate::section::sections;
    use building_kit::{Face, Library, Part, Settings, Structure, Style};
    use structure_pack::{Recipes, Volume, take};

    /// The hall sunk half a unit in ground at height 1.5, turned by 3, 4, 5.
    fn level() -> Level {
        on(hall(3), 0.5, 0.0)
    }

    /// How everything lies in the level.
    fn turned() -> Transform {
        Transform {
            turn: [0.8, 0.6],
            offset: [20.0, 10.0, 1.0],
            ..Transform::default()
        }
    }

    /// A building in ground that is `z` high at x 0 and rises `by` for each
    /// unit along x.
    fn on(mut mass: Mass, z: f32, by: f32) -> Level {
        let at = |x: f32, y: f32| [x, y, z + by * x];
        crate::fixtures::quad(
            &mut mass,
            [
                at(-40.0, -40.0),
                at(40.0, -40.0),
                at(40.0, 40.0),
                at(-40.0, 40.0),
            ],
        );
        let count = mass.skins.len();
        let faces = mass.moved(&turned()).skins.into_iter().enumerate();
        Level {
            structure: Structure {
                level: "invented".into(),
                materials: ["stone_wall", "rough_ground"]
                    .map(|n| Material::new(n, false))
                    .to_vec(),
                faces: faces
                    .map(|(i, s)| Face {
                        corners: s.corners,
                        material: u16::from(i + 2 >= count),
                        part: Part::Room(0),
                    })
                    .collect(),
                ..Structure::default()
            },
            ..Level::default()
        }
    }

    fn recipe() -> Recipe {
        let text = r#"
format = 1
[[level]]
name = "invented"
title = "Invented"
style = "forerunner"
[[structure]]
key = "invented-1"
name = "Hall"
level = "invented"
style = "forerunner"
kind = "building"
state = "named"
ground = 1.5
front = 0
cut = [{ prism = [[5, 5], [40, 5], [40, 30], [5, 30]], from = 0, to = 9 }]
"#;
        Recipes::parse(text).unwrap().structures.remove(0)
    }

    #[test]
    fn a_structure_off_a_level_stands_square_on_the_ground() {
        let (level, words) = (level(), Words::default());
        let style = Style::new("invented", "Invented", &["invented"], &[]);
        let structures = std::slice::from_ref(&level.structure);
        let library = Library::read(&style, structures, &Settings::default()).unwrap();
        let recipe = recipe();
        assert!(matches!(recipe.cut[0], Volume::Prism { .. }));
        let mut proposal = Proposal::new(recipe.clone(), take(&level, &recipe, &words));
        proposal.close(&level, &words, &library);
        let mut palette = Palette::default();
        let source = Source::new(&level, &proposal, &words, &mut palette).unwrap();

        let [low, high] = source.mass.bounds();
        assert!((low[2] + 0.5).abs() < 1e-3 && (high[2] - 2.5).abs() < 1e-3);
        let mut sides = [high[0] - low[0], high[1] - low[1]];
        sides.sort_by(f32::total_cmp);
        assert!((sides[0] - 6.3).abs() < 1e-2, "{sides:?}");
        assert!((sides[1] - 3.0 * BAY).abs() < 1e-2, "{sides:?}");
        assert_eq!(source.mass.gaping(), [0.0; 2]);
        assert!(!source.hangs && source.buried < 1e-3);
        assert_eq!(source.mass.skins.len(), hall(3).skins.len());
    }

    /// Six sides of a box from the outside, or of a room from the inside.
    fn sides(m: &mut Mass, [x, y, z]: Vec3, [u, v, w]: Vec3, inside: bool) {
        for mut p in [
            [[x, y, z], [u, y, z], [u, y, w], [x, y, w]],
            [[u, v, z], [x, v, z], [x, v, w], [u, v, w]],
            [[x, v, z], [x, y, z], [x, y, w], [x, v, w]],
            [[u, y, z], [u, v, z], [u, v, w], [u, y, w]],
            [[x, y, w], [u, y, w], [u, v, w], [x, v, w]],
            [[x, v, z], [u, v, z], [u, y, z], [x, y, z]],
        ] {
            if inside {
                p.reverse();
            }
            crate::fixtures::quad(m, p);
        }
    }

    #[test]
    fn a_structure_open_at_a_walkway_is_there_closed_off_as_well() {
        // A corridor off the ground, parted in the middle.
        let mut mass = Mass::default();
        sides(&mut mass, [0.0, 0.0, 5.0], [12.0, 4.0, 9.0], false);
        sides(&mut mass, [1.0, 1.0, 6.0], [11.0, 3.0, 8.0], true);
        let (level, words) = (on(mass, 0.0, 0.0), Words::default());
        let style = Style::new("invented", "Invented", &["invented"], &[]);
        let structures = std::slice::from_ref(&level.structure);
        let library = Library::read(&style, structures, &Settings::default()).unwrap();
        let mut recipe = recipe();
        let half = [[-1.0, -1.0], [5.0, -1.0], [5.0, 6.0], [-1.0, 6.0]];
        recipe.cut = vec![Volume::Prism {
            prism: half
                .map(|[x, y]| turned().point([x, y, 0.0]))
                .map(|p| [p[0], p[1]])
                .to_vec(),
            from: 3.0,
            to: 12.0,
        }];
        let mut proposal = Proposal::new(recipe.clone(), take(&level, &recipe, &words));
        proposal.close(&level, &words, &library);
        let mut palette = Palette::default();
        let open = Source::new(&level, &proposal, &words, &mut palette).unwrap();
        assert!(open.joints.len() == 1 && open.mass.gaping()[0] > 0.0);
        let shut = Source::shut(&level, &proposal, &words, &mut palette).unwrap();
        // What closes off a joint adds no material the level had not.
        let both = Source::both(&level, &proposal, &words, &mut Palette::default());
        assert_eq!(both, [Some(open.clone()), Some(shut.clone())]);
        assert!(shut.joints.is_empty());
        assert_eq!(shut.mass.gaping(), [0.0; 2]);
        assert!(shut.mass.skins.len() > open.mass.skins.len());
        assert_eq!(
            (shut.key.as_str(), shut.own_key(), shut.is_shut()),
            ("invented-1-shut", "invented-1", true)
        );
        assert_eq!((open.own_key(), open.is_shut()), ("invented-1", false));

        // One with nothing open has no other.
        proposal.settled.joints.clear();
        assert_eq!(Source::shut(&level, &proposal, &words, &mut palette), None);
        let [alone, none] = Source::both(&level, &proposal, &words, &mut palette);
        assert!(alone.is_some() && none.is_none());
    }

    #[test]
    fn a_tower_on_a_cliff_stands_on_its_lowest_point() {
        // Its foot runs along the top of the cliff but for a little of it.
        let mut mass = hall(3);
        let long = 3.0 * BAY;
        mass.foot = vec![
            [[0.0, 0.0, 2.8], [long, 0.0, 2.8]],
            [[0.0, 0.0, 0.0], [0.0, 0.5, 0.0]],
        ];
        let tower = crate::fixtures::source("tower-1", mass.clone());
        assert!(tower.cliff && !tower.hangs);
        let [low, high] = tower.mass.bounds();
        assert_eq!((low[2], high[2] - low[2]), (0.0, 3.0));
        // The ground of the cliff does not reach it on level ground.
        assert!(tower.mass.gaping()[1] > 7.0);

        // One with only its base in the ground stays in it.
        mass.foot[0] = [[0.0, 0.0, 0.5], [long, 0.0, 0.5]];
        let hall = crate::fixtures::source("hall-1", mass);
        assert!(!hall.cliff);
        assert!((hall.mass.bounds()[0][2] + 0.5).abs() < 1e-5);
    }

    /// 8 long, 6 deep and 9 high, its walls ending a little in ground that
    /// rises one for one.
    fn on_a_slope() -> Mass {
        let mut m = Mass::default();
        let (x, y, top) = (8.0, 6.0, 9.0);
        let (low, high) = (-0.05, x - 0.05);
        let mut wall = |p: [Vec3; 4]| crate::fixtures::quad(&mut m, p);
        wall([
            [0.0, 0.0, low],
            [x, 0.0, high],
            [x, 0.0, top],
            [0.0, 0.0, top],
        ]);
        wall([[x, y, high], [0.0, y, low], [0.0, y, top], [x, y, top]]);
        wall([
            [0.0, y, low],
            [0.0, 0.0, low],
            [0.0, 0.0, top],
            [0.0, y, top],
        ]);
        wall([[x, 0.0, high], [x, y, high], [x, y, top], [x, 0.0, top]]);
        wall([[0.0, 0.0, top], [x, 0.0, top], [x, y, top], [0.0, y, top]]);
        m
    }

    #[test]
    fn a_hall_off_a_cliff_stands_on_a_plinth_of_its_own_stone() {
        let (level, words) = (on(on_a_slope(), 0.0, 1.0), Words::default());
        let style = Style::new("invented", "Invented", &["invented"], &[]);
        let structures = std::slice::from_ref(&level.structure);
        let library = Library::read(&style, structures, &Settings::default()).unwrap();
        let mut recipe = recipe();
        let Volume::Prism { from, to, .. } = &mut recipe.cut[0] else {
            panic!("the cut is a prism")
        };
        (*from, *to) = (-5.0, 19.0);
        let mut proposal = Proposal::new(recipe.clone(), take(&level, &recipe, &words));
        proposal.close(&level, &words, &library);
        let mut palette = Palette::default();
        let source = Source::new(&level, &proposal, &words, &mut palette).unwrap();

        assert!(source.cliff && source.plinth > 1.0, "{}", source.plinth);
        assert_eq!(source.mass.gaping(), [0.0; 2]);
        let more = source.mass.skins.len() - on_a_slope().skins.len();
        assert!(more > 0);
        let stone = palette.id(&level.structure.materials[0]);
        assert!(source.mass.skins.iter().all(|s| s.material == stone));
    }

    #[test]
    fn a_plinth_is_no_larger_than_what_it_carries() {
        let mut mass = hall(3);
        let long = 3.0 * BAY;
        // Along the top of a cliff, and down to 0 and to 1.
        mass.foot = vec![
            [[0.0, 0.0, 2.8], [long, 0.0, 2.8]],
            [[0.0, 0.0, 0.0], [0.0, 0.2, 0.0]],
            [[0.0, 0.2, 1.0], [0.0, 2.2, 1.0]],
        ];
        let stands = Stands::of(&mass);
        assert!(stands.cliff && stands.ground == 0.0);
        let made = |to: f32| Plinth {
            area: if to < 0.0 { 900.0 } else { 9.0 },
            ..Plinth::default()
        };
        let (at, _) = stands.on_a_plinth(&mass, |to| Some(made(to))).unwrap();
        assert_eq!(at.ground, 1.0);
        // One that closes nothing is no help.
        let idle = |to: f32| Plinth {
            left: mass.foot.clone(),
            ..made(to)
        };
        assert!(stands.on_a_plinth(&mass, |to| Some(idle(to))).is_none());
        assert!(stands.on_a_plinth(&mass, |_| None).is_none());
        mass.foot.truncate(0);
        assert!(
            Stands::of(&mass)
                .on_a_plinth(&mass, |to| Some(made(to)))
                .is_none()
        );
    }

    #[test]
    fn the_same_structure_is_known_wherever_it_was_found() {
        let of = crate::fixtures::source;
        let one = of("hall-1", hall(3));
        let turned = Transform {
            turn: [0.0, 1.0],
            offset: [40.0, 2.0, 7.0],
            ..Transform::default()
        };
        assert!(one.is_twin(&of("hall-2", hall(3).moved(&turned))));
        assert!(!one.is_twin(&of("hall-3", hall(4))));
    }

    #[test]
    fn a_hair_off_square_is_left_as_it_is() {
        let faces = [([0.99999999, 1e-5, 0.0], 4.0), ([0.0, -1.0, 0.0], 1.0)];
        assert_eq!(square(&faces), [1.0, 0.0]);
        assert_eq!(square(&[]), [1.0, 0.0]);
    }

    #[test]
    fn a_source_of_the_fixture_has_its_bays() {
        let source = crate::fixtures::source("hall-1", hall(4));
        let cuts = sections(&source.mass, Axis::X);
        assert!(cuts.len() > 8);
        assert!((source.mass.bounds()[0][0] + 2.0 * BAY).abs() < 1e-4);
    }
}
