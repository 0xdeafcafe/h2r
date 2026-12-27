//! How a loose thing stood in its own level (docs/apps/studio/level-palettes.md,
//! "How it stands"): how much of it was in the ground there, so that as much
//! of it is wherever it is put down again.
//!
//! The level's ground says it where it goes into the thing. A thing no ground
//! met is sunk by its own shape: a rock to where it is about as wide as it
//! gets, so that a pointed underside is out of sight, and a plant by a little
//! of its stem.

use serde::{Deserialize, Serialize};
use structure_pack::foot::through;

use crate::loose::Subject;

type Vec3 = [f32; 3];
type Tri = [Vec3; 3];

/// Ground faces up by at least this: the sine of how far from upright it is.
const UP: f32 = 0.5;
/// Of the line where ground meets a thing, the share that is under the ground
/// where it is put down. What is above this is one corner against a bank.
const UNDER: f32 = 0.9;
/// Ground that meets a rock above this share of its height is a cliff beside
/// it, and leaves nothing of it to see.
const ROCK_MOST: f32 = 0.8;
/// And above this of a plant's, a cliff that its branches are in.
const PLANT_MOST: f32 = 0.35;
/// By its shape a rock is sunk by at least this share of its height, and by no
/// more than half.
const ROCK_LEAST: f32 = 0.1;
const ROCK_HALF: f32 = 0.5;
/// It is as wide as it gets once its box across is this share of the widest.
const WIDE: f32 = 0.8;
/// By its shape a plant is sunk by this share of its height.
const PLANT_SUNK: f32 = 0.05;
/// How many heights a shape is looked at.
const STEPS: usize = 20;

/// Where a loose thing meets the ground.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Footing {
    /// The height of the ground, where it stands in its level.
    pub ground: f32,
    /// How much of it is above that.
    pub shows: f32,
    /// Its least and most x and y at that height, from the middle of the
    /// whole of it. A tree's is its stem.
    pub across: [[f32; 2]; 2],
    /// The level's ground met it there. If not it is by its own shape.
    pub met: bool,
}

/// What a level's loose things may stand on.
#[derive(Default)]
pub(crate) struct Floors(Vec<Tri>);

impl Floors {
    /// Takes `face`, shown from the side `normal` is on, if it faces up.
    pub(crate) fn add(&mut self, face: Tri, normal: Vec3) {
        let long = normal.iter().map(|n| n * n).sum::<f32>().sqrt();
        if normal[2] > UP * long {
            self.0.push(face);
        }
    }

    /// Those that may meet what is between `low` and `high`.
    fn near(&self, low: Vec3, high: Vec3) -> Vec<Tri> {
        let meets = |t: &&Tri| (0..3).all(|k| reach(t.iter(), k).0 <= high[k] && reach(t.iter(), k).1 >= low[k]);
        self.0.iter().filter(meets).copied().collect()
    }
}

/// How the thing made of `faces` stands on `floors`.
pub(crate) fn footing(faces: &[Tri], subject: Subject, floors: &Floors) -> Footing {
    let bounds = [0, 1, 2].map(|k| reach(faces.iter().flatten(), k));
    let (low, high) = (bounds.map(|b| b.0), bounds.map(|b| b.1));
    let tall = high[2] - low[2];
    let met = met(faces, &floors.near(low, high), low[2] + most(subject) * tall);
    let ground = met.unwrap_or_else(|| low[2] + tall * by_shape(faces, subject, low[2], tall));
    // A thousandth is as fine as a recipe has it.
    let ground = (ground * 1000.0).round() / 1000.0;
    let middle = [0, 1].map(|k| 0.5 * (low[k] + high[k]));
    let at = ground.max(low[2] + 0.01 * tall);
    let [least, far] = across(faces, at).unwrap_or([[low[0], low[1]], [high[0], high[1]]]);
    Footing {
        ground,
        shows: high[2] - ground,
        across: [least, far].map(|p| [p[0] - middle[0], p[1] - middle[1]]),
        met: met.is_some(),
    }
}

fn most(subject: Subject) -> f32 {
    match subject {
        Subject::Rock => ROCK_MOST,
        Subject::Plant => PLANT_MOST,
    }
}

/// The height `ground` comes to round `faces`, of what is under `top`.
fn met(faces: &[Tri], ground: &[Tri], top: f32) -> Option<f32> {
    // The higher end of each stretch: on a slope the ground is up to there.
    let mut line: Vec<(f32, f32)> = Vec::new();
    for face in faces {
        let (low, high) = reach(face.iter(), 2);
        let beside = |floor: &&Tri| {
            let (under, over) = reach(floor.iter(), 2);
            low <= top && under <= high && over >= low
        };
        for floor in ground.iter().filter(beside) {
            let Some([a, b]) = through(*face, *floor) else {
                continue;
            };
            let long = (0..3).map(|k| (b[k] - a[k]).powi(2)).sum::<f32>().sqrt();
            if a[2].max(b[2]) <= top {
                line.push((a[2].max(b[2]), long));
            }
        }
    }
    line.sort_by(|a, b| a.0.total_cmp(&b.0));
    let under = UNDER * line.iter().map(|l| l.1).sum::<f32>();
    let mut before = 0.0;
    let up_to = line.iter().find(|(_, long)| {
        before += long;
        before >= under
    });
    up_to.or(line.last()).map(|l| l.0)
}

/// The share of its height a thing no ground met is sunk by.
fn by_shape(faces: &[Tri], subject: Subject, low: f32, tall: f32) -> f32 {
    if subject == Subject::Plant {
        return PLANT_SUNK;
    }
    let at = |i: usize| i as f32 / STEPS as f32;
    let wide = |share: f32| {
        let [least, far] = across(faces, low + share * tall)?;
        Some((share, (far[0] - least[0]) * (far[1] - least[1])))
    };
    let half: Vec<(f32, f32)> = (1..STEPS).map(at).filter(|s| *s <= ROCK_HALF).filter_map(wide).collect();
    let widest = half.iter().map(|w| w.1).fold(0.0, f32::max);
    let first = half.iter().find(|w| w.1 >= WIDE * widest);
    first.map_or(ROCK_LEAST, |w| w.0.max(ROCK_LEAST))
}

/// The least and most x and y of `faces` at the height `z`.
fn across(faces: &[Tri], z: f32) -> Option<[[f32; 2]; 2]> {
    let mut out: Option<[[f32; 2]; 2]> = None;
    for face in faces {
        for k in 0..3 {
            let (a, b) = (face[k], face[(k + 1) % 3]);
            if (a[2] <= z) == (b[2] <= z) {
                continue;
            }
            let t = (z - a[2]) / (b[2] - a[2]);
            let p = [0, 1].map(|k| a[k] + t * (b[k] - a[k]));
            let [least, far] = out.get_or_insert([p, p]);
            for k in 0..2 {
                least[k] = least[k].min(p[k]);
                far[k] = far[k].max(p[k]);
            }
        }
    }
    out
}

/// The least and most of `points` along the axis `k`.
fn reach<'a>(points: impl Iterator<Item = &'a Vec3>, k: usize) -> (f32, f32) {
    points.fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sides of a box, closed all round.
    fn block(low: Vec3, high: Vec3) -> Vec<Tri> {
        let corner = |i: usize| [0, 1, 2].map(|k| if i >> k & 1 == 1 { high[k] } else { low[k] });
        let quads = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
        let halves = |[a, b, c, d]: [usize; 4]| [[a, b, c], [a, c, d]];
        quads.into_iter().flat_map(halves).map(|t| t.map(corner)).collect()
    }

    /// Ground 20 units across, at `z` in the middle and up by `rise` a unit
    /// along x.
    fn slope(z: f32, rise: f32) -> Floors {
        let at = |x: f32, y: f32| [x, y, z + rise * x];
        let (a, b, c, d) = (at(-10.0, -10.0), at(10.0, -10.0), at(10.0, 10.0), at(-10.0, 10.0));
        let mut out = Floors::default();
        out.add([a, b, c], [-rise, 0.0, 1.0]);
        out.add([a, c, d], [-rise, 0.0, 1.0]);
        out
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 2e-3
    }

    #[test]
    fn what_was_in_the_ground_of_its_level_is_under_the_line() {
        let rock = block([-1.0, -0.5, 0.0], [1.0, 0.5, 2.0]);
        let f = footing(&rock, Subject::Rock, &slope(0.7, 0.0));
        assert!(f.met && near(f.ground, 0.7) && near(f.shows, 1.3), "{f:?}");
        for (is, want) in f.across.as_flattened().iter().zip([-1.0, -0.5, 1.0, 0.5]) {
            assert!(near(*is, want), "{f:?}");
        }
    }

    #[test]
    fn on_a_slope_it_is_the_uphill_side_that_says_it() {
        let rock = block([-1.0, -0.5, 0.0], [1.0, 0.5, 2.0]);
        let f = footing(&rock, Subject::Rock, &slope(0.7, 0.3));
        assert!(f.met && near(f.ground, 1.0), "{f:?}");
    }

    #[test]
    fn a_cliff_beside_it_is_not_what_it_stands_on() {
        // The stem of a tree in the ground, and a bank its top is in.
        let mut floors = slope(0.3, 0.0);
        floors.add([[-9.0, -9.0, 3.0], [9.0, -9.0, 3.0], [0.0, 9.0, 3.0]], [0.0, 0.0, 1.0]);
        let mut tree = block([1.8, -0.2, 0.0], [2.2, 0.2, 4.0]);
        tree.extend(block([-3.0, -3.0, 2.5], [3.0, 3.0, 5.0]));
        let f = footing(&tree, Subject::Plant, &floors);
        assert!(f.met && near(f.ground, 0.3), "{f:?}");
        // It is its stem that meets the ground, not its leaves.
        for (is, want) in f.across.as_flattened().iter().zip([1.8, -0.2, 2.2, 0.2]) {
            assert!(near(*is, want), "{f:?}");
        }
        // Nothing that faces down or along is ground.
        let mut wall = Floors::default();
        wall.add([[-9.0, 0.0, 0.0], [9.0, 0.0, 0.0], [0.0, 0.0, 9.0]], [0.0, 1.0, 0.0]);
        wall.add([[-9.0, -9.0, 0.5], [9.0, -9.0, 0.5], [0.0, 9.0, 0.5]], [0.0, 0.0, -1.0]);
        assert!(!footing(&tree, Subject::Plant, &wall).met);
    }

    #[test]
    fn a_pointed_underside_no_ground_met_is_sunk_to_where_it_is_wide() {
        // Two points, up and down, on a square one unit out.
        let ring = [[1.0, 0.0, 1.0], [0.0, 1.0, 1.0], [-1.0, 0.0, 1.0], [0.0, -1.0, 1.0]];
        let side = |k: usize, end: Vec3| [ring[k], ring[(k + 1) % 4], end];
        let mut rock: Vec<Tri> = (0..4).map(|k| side(k, [0.0; 3])).collect();
        rock.extend((0..4).map(|k| side(k, [0.0, 0.0, 2.0])));
        let f = footing(&rock, Subject::Rock, &Floors::default());
        assert!(!f.met && near(f.ground, 0.9) && near(f.across[1][0], 0.9), "{f:?}");
        // One as wide all the way down is sunk by a little, and so is a plant.
        let post = block([0.0; 3], [1.0, 1.0, 4.0]);
        assert!(near(footing(&post, Subject::Rock, &Floors::default()).ground, 0.4));
        assert!(near(footing(&post, Subject::Plant, &Floors::default()).ground, 0.2));
    }
}
