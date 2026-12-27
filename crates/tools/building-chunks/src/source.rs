//! A structure cut off a level, made ready to build from: its walls square
//! to the axes, its middle over 0, 0 and the ground at height 0.

use building_kit::Material;
use building_kit::geom::{Transform, Vec2, Vec3, dot, length, sub};
use structure_pack::{Joint, Level, Matter, Proposal, Recipe, Words, matter};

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
/// Two structures are the same when no side differs by more than this, in
/// units, nor their area by more than this share.
const SIDE: f32 = 0.05;
const AREA: f32 = 0.002;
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
    /// foot does, so it was set down on its lowest point.
    pub cliff: bool,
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

impl Source {
    /// The structure of a proposal whose cut was made and closed
    /// (`Proposal::settle`). `None` when nothing of it is left.
    pub fn new(
        level: &Level,
        proposal: &Proposal,
        words: &Words,
        palette: &mut Palette,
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
            .filter(|f| {
                belongs
                    .get(usize::from(f.material))
                    .copied()
                    .unwrap_or(false)
            });
        let mut skins = Vec::new();
        let mut objects = 0;
        for face in faces {
            let object = match face.part {
                building_kit::Part::Object(n) => Some(n),
                building_kit::Part::Room(_) => None,
            };
            objects = objects.max(object.map_or(0, |n| n + 1));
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
            if length(skin.normal()) > 1e-9 {
                skins.push(skin);
            }
        }
        if skins.is_empty() {
            return None;
        }
        // What was cut open is a hole in a whole building: what no piece
        // closed, the joints, and doorways into rooms left behind.
        let holes = settled
            .closed
            .left
            .iter()
            .flat_map(|(hole, _)| &hole.edges)
            .map(|i| settled.edges[*i as usize].ends);
        let joints = settled.joints.iter().flat_map(|j| j.edges.iter().copied());
        let doors = settled.edges.iter().filter(|e| {
            let left = match e.across {
                structure_pack::Across::Cut(_) => true,
                structure_pack::Across::Left { matter, .. } => matter.belongs(),
                structure_pack::Across::Open => false,
            };
            left && e.door.is_some()
        });
        let mut open: Vec<[Vec3; 2]> = Vec::new();
        for e in holes.chain(joints).chain(doors.map(|e| e.ends)) {
            // A doorway is a joint as well.
            if !open.contains(&e) {
                open.push(e);
            }
        }
        let mut mass = Mass {
            skins,
            open,
            foot: settled.foot.line.clone(),
            objects,
        };
        let unlit = unlit(&mut mass, &palette.materials);
        let backdrop = proposal.backdrop.is_some();
        let (s, c) = proposal.recipe.front.to_radians().sin_cos();
        let mut out = Source::of(proposal.recipe.clone(), mass, [c, s], backdrop);
        out.unlit = unlit;
        out.joints = settled.joints.clone();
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
        let top = under(&mass.foot, UP);
        let is_most_under = |ground: f32| {
            let all: Vec<(f32, f32)> = mass.skins.iter().map(Skin::height).collect();
            let under = all.iter().filter(|(z, _)| *z < ground).map(|(_, a)| a);
            under.sum::<f32>() > HIDDEN * all.iter().map(|(_, a)| a).sum::<f32>()
        };
        let cliff = top.is_some_and(is_most_under);
        let ground = top.filter(|_| !cliff).unwrap_or(low[2]);
        moved.offset = [
            -0.5 * (low[0] + high[0]),
            -0.5 * (low[1] + high[1]),
            -ground,
        ];
        let way = moved.vector([front[0], front[1], 0.0]);
        Source {
            key: recipe.key.clone(),
            name: recipe.name.clone(),
            levels: vec![recipe.level.clone()],
            recipe,
            buried: (ground - under(&mass.foot, DOWN).unwrap_or(ground)).max(0.0),
            hangs: top.is_none(),
            cliff,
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
        let above = |list: &[[Vec3; 2]], from: f32| -> f32 {
            list.iter()
                .filter(|[a, b]| 0.5 * (a[2] + b[2]) > from)
                .map(|[a, b]| length(sub(*b, *a)))
                // An empty sum is -0.
                .fold(0.0, |sum, long| sum + long)
        };
        [above(&self.open, 0.0), above(&self.foot, ON_GROUND)]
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
        let turned = Transform {
            turn: [0.8, 0.6],
            offset: [20.0, 10.0, 1.0],
            ..Transform::default()
        };
        let mut mass = hall(3);
        crate::fixtures::quad(
            &mut mass,
            [
                [-40.0, -40.0, 0.5],
                [40.0, -40.0, 0.5],
                [40.0, 40.0, 0.5],
                [-40.0, 40.0, 0.5],
            ],
        );
        let count = mass.skins.len();
        let faces = mass.moved(&turned).skins.into_iter().enumerate();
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
