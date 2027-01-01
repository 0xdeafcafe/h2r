//! Moving a cut to where the level has an edge of its own: a corner, a
//! doorway, a change of material.
//!
//! A cut through the middle of a wall leaves a hole that no piece of the
//! level matches. So each side of a proposal's volume that cuts something is
//! tried at the edges that run along it close by, and moved when that leaves
//! less open.

use std::collections::{BTreeMap, BTreeSet};

use mesh_edit::math::{Vec3, add, dot, length, normalize, sub};

use crate::foot::Stood;
use crate::level::{EMPTY, Level, grow, placement, points};
use crate::matter::Words;
use crate::recipe::{Recipe, Volume};
use crate::rim::{Across, OpenEdge, rim_while};
use crate::take::take;
use crate::volume::{Convex, Side};

/// How far a side may move, about 6 m.
const REACH: f32 = 2.0;
/// Edges this close are at one place.
const SAME: f32 = 0.01;
/// The places tried for a side, those with the most edge along them first.
const TRIED: usize = 6;
const ROUNDS: usize = 2;
/// A move must leave less than this much of what was counted before.
const BETTER: f32 = 0.95;
/// Two faces that fold more than this (a cosine, about 35 degrees) meet at
/// a corner.
const FOLD: f32 = 0.82;

/// How much an open edge counts by its length. One through the middle of a
/// face counts whole.
const ON_AN_EDGE: f32 = 0.8;
const ON_A_CORNER: f32 = 0.5;
const ON_A_DOORWAY: f32 = 0.1;

/// The recipe with the sides of its volume on the level's own edges where
/// that leaves less open. A volume of whole rooms stays as it is.
pub fn snap(level: &Level, recipe: &Recipe, words: &Words) -> Recipe {
    let mut best = recipe.clone();
    if !recipe.cut.iter().any(|v| matches!(v, Volume::Prism { .. })) {
        return best;
    }
    let level = near(level, recipe);
    let Some(mut cost) = Cost::below(&level, &best, words, None, f32::INFINITY) else {
        return best;
    };
    let first = cost.area;
    // The sides that no place is better for, as the volume is.
    let mut stay: BTreeSet<Side> = BTreeSet::new();
    for _ in 0..ROUNDS {
        let mut moved = false;
        // The side that cuts the most first.
        let mut sides: Vec<(Side, f32)> = cost.cuts.iter().map(|(s, l)| (*s, *l)).collect();
        sides.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        for (side, _) in sides {
            if stay.contains(&side) {
                continue;
            }
            let better = places(&level, &best, side).into_iter().find_map(|by| {
                let next = shifted(&best, side, by)?;
                let there = Cost::below(&level, &next, words, Some(first), BETTER * cost.all)?;
                Some((next, there))
            });
            if let Some((next, there)) = better {
                (best, cost, moved) = (next, there, true);
                stay.clear();
            } else {
                stay.insert(side);
            }
        }
        if !moved {
            break;
        }
    }
    best
}

/// What a volume leaves open.
#[derive(Clone, Debug, PartialEq)]
struct Cost {
    all: f32,
    area: f32,
    /// The length each side of the volume cuts.
    cuts: BTreeMap<Side, f32>,
}

impl Cost {
    /// `area` is what the first volume took: one that takes much more or
    /// less is another structure. `None` when it takes nothing, or as soon
    /// as it is known to leave `most` or more: nothing is counted that takes
    /// away from what there is already.
    fn below(
        level: &Level,
        recipe: &Recipe,
        words: &Words,
        area: Option<f32>,
        most: f32,
    ) -> Option<Cost> {
        let taken = take(level, recipe, words);
        if taken.faces.is_empty() {
            return None;
        }
        let first = area.filter(|a| *a > 0.0);
        let apart = first.map_or(0.0, |first| (taken.area - first).abs() / first.sqrt());
        let is_below = |all: f32| all + apart < most;
        if !is_below(0.0) {
            return None;
        }
        let stood = Stood::new(level, &taken, words);
        let mut out = Cost {
            all: 0.0,
            area: taken.area,
            cuts: BTreeMap::new(),
        };
        // The edges are found one at a time: most places are given up long
        // before the last.
        rim_while(level, &taken, words, |e| {
            if stood.grounds(recipe, &e) {
                return true;
            }
            out.all += e.length() * counts(level, &taken.faces[e.face as usize].face, &e);
            if let Across::Cut(side) = e.across {
                *out.cuts.entry(side).or_default() += e.length();
            }
            is_below(out.all)
        });
        if !is_below(out.all) {
            return None;
        }
        out.all += apart;
        Some(out)
    }
}

fn counts(level: &Level, face: &building_kit::Face, e: &OpenEdge) -> f32 {
    match e.across {
        Across::Open => 0.0,
        _ if e.door.is_some() => ON_A_DOORWAY,
        Across::Cut(_) => 1.0,
        Across::Left { matter, .. } if !matter.belongs() => 0.0,
        Across::Left { face: other, .. } => {
            let other = &level.structure.faces[other as usize];
            let sum = other.corners.iter().fold([0.0; 3], |n, c| add(n, c.normal));
            let corner = other.material != face.material
                || other.part != face.part
                || dot(normalize(sum), e.normal) < FOLD;
            if corner { ON_A_CORNER } else { ON_AN_EDGE }
        }
    }
}

/// The part of the level a recipe's sides can reach, so each try is quick.
fn near(level: &Level, recipe: &Recipe) -> Level {
    let mut within = EMPTY;
    let shapes = recipe.cut.iter().filter_map(Convex::new);
    shapes
        .flat_map(|c| c.bounds)
        .for_each(|p| grow(&mut within, p));
    let within = [
        within[0].map(|x| x - REACH - 1.0),
        within[1].map(|x| x + REACH + 1.0),
    ];
    let touches = |f: &building_kit::Face| {
        let mut bounds = EMPTY;
        points(f).into_iter().for_each(|p| grow(&mut bounds, p));
        (0..3).all(|k| bounds[0][k] <= within[1][k] && bounds[1][k] >= within[0][k])
    };
    // An object comes whole, so that how much of it is inside stays true.
    let faces = &level.structure.faces;
    let objects: BTreeSet<u32> = faces
        .iter()
        .filter(|f| touches(f))
        .filter_map(placement)
        .collect();
    let keep = |f: &&building_kit::Face| match placement(f) {
        Some(number) => objects.contains(&number),
        None => touches(f),
    };
    Level {
        structure: building_kit::Structure {
            level: level.structure.level.clone(),
            bsp: level.structure.bsp,
            materials: level.structure.materials.clone(),
            faces: faces.iter().filter(keep).copied().collect(),
            openings: level.structure.openings.clone(),
            times: level.structure.times.clone(),
        },
        clusters: level.clusters.clone(),
        ..Level::default()
    }
}

/// How far to move a side to be on edges that run along it: those with the
/// most edge first.
fn places(level: &Level, recipe: &Recipe, side: Side) -> Vec<f32> {
    let volume = recipe.cut.get(usize::from(side.volume));
    let Some(shape) = volume.filter(|_| !side.leave).and_then(Convex::new) else {
        return Vec::new();
    };
    let Some(&(out, far)) = shape.sides.get(usize::from(side.plane)) else {
        return Vec::new();
    };
    let others = |p: Vec3| {
        let mut sides = shape.sides.iter().enumerate();
        sides.all(|(i, (n, far))| i == usize::from(side.plane) || dot(*n, p) <= far + 0.5)
    };
    let mut at: Vec<(f32, f32)> = Vec::new();
    let mut edge = |a: Vec3, b: Vec3| {
        let [s, e] = [a, b].map(|p| dot(out, p) - far);
        let along = (s - e).abs() < SAME && s.abs() <= REACH && s.abs() > 1e-3;
        if along && (others(a) || others(b)) {
            at.push((s, length(sub(b, a))));
        }
    };
    for f in &level.structure.faces {
        if placement(f).is_none() {
            let p = points(f);
            (0..3).for_each(|k| edge(p[k], p[(k + 1) % 3]));
        }
    }
    for o in &level.structure.openings {
        let n = o.points.len();
        (0..n).for_each(|k| edge(o.points[k], o.points[(k + 1) % n]));
    }
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut found: Vec<(f32, f32)> = Vec::new();
    for (s, long) in at {
        match found.last_mut() {
            Some(had) if s - had.0 < SAME => had.1 += long,
            _ => found.push((s, long)),
        }
    }
    found.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.abs().total_cmp(&b.0.abs())));
    found.into_iter().take(TRIED).map(|(s, _)| s).collect()
}

/// The recipe with one side of a prism moved out by `by`.
fn shifted(recipe: &Recipe, side: Side, by: f32) -> Option<Recipe> {
    let mut out = recipe.clone();
    let Volume::Prism { prism, from, to } = out.cut.get_mut(usize::from(side.volume))? else {
        return None;
    };
    let plane = usize::from(side.plane);
    if plane < prism.len() {
        *prism = moved(prism, plane, by)?;
    } else if plane == prism.len() {
        *from -= by;
    } else {
        *to += by;
    }
    (*to - *from > 0.5).then_some(out)
}

/// An outline with the side from corner `side` to the next moved out, the
/// sides beside it longer or shorter. `None` when a side would be gone.
fn moved(prism: &[[f32; 2]], side: usize, by: f32) -> Option<Vec<[f32; 2]>> {
    let n = prism.len();
    let way = |i: usize| {
        let (a, b) = (prism[i % n], prism[(i + 1) % n]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let long = d[0].hypot(d[1]);
        [d[0] / long, d[1] / long]
    };
    let along = way(side);
    let out = [along[1], -along[0]];
    // Each end slides along the side beside it.
    let slid = |corner: usize, on: [f32; 2]| {
        let lean = on[0] * out[0] + on[1] * out[1];
        let p = prism[corner];
        (lean.abs() > 0.2).then(|| [p[0] + on[0] * by / lean, p[1] + on[1] * by / lean])
    };
    let next = (side + 1) % n;
    let mut points = prism.to_vec();
    points[side] = slid(side, way(side + n - 1))?;
    points[next] = slid(next, way(next))?;
    let kept = (0..n).all(|i| {
        let (a, b, d) = (points[i], points[(i + 1) % n], way(i));
        (b[0] - a[0]) * d[0] + (b[1] - a[1]) * d[1] > 0.1
    });
    kept.then_some(points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{STONE, Sketch, recipe};
    use building_kit::{Material, Opening};

    /// Off the ground, so no edge of it is the ground's.
    fn to(x: f32) -> Recipe {
        recipe(vec![Volume::Prism {
            prism: vec![[-1.0, -1.0], [x, -1.0], [x, 5.0], [-1.0, 5.0]],
            from: 4.0,
            to: 9.0,
        }])
    }

    fn wall(s: &mut Sketch, x: [f32; 2], material: u16) {
        let at = |x: f32, z: f32| [x, 0.0, z];
        s.quad(
            [at(x[0], 5.0), at(x[1], 5.0), at(x[1], 8.0), at(x[0], 8.0)],
            material,
        );
    }

    #[test]
    fn a_cut_through_a_wall_moves_to_the_buildings_corner() {
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 5.0], [8.0, 4.0, 8.0], STONE);
        wall(&mut s, [8.0, 20.0], STONE);
        let snapped = snap(&s.level(), &to(9.5), &Words::default());
        assert_eq!(snapped, to(8.0));
    }

    #[test]
    fn a_cut_moves_to_a_change_of_material_or_a_doorway() {
        let mut s = Sketch::new();
        wall(&mut s, [0.0, 4.0], STONE);
        wall(&mut s, [4.0, 12.0], 3);
        let mut level = s.level();
        level
            .structure
            .materials
            .push(Material::new(r"shaders\human\plain_tile", false));
        assert_eq!(snap(&level, &to(5.0), &Words::default()), to(4.0));

        // One wall, with a doorway beside where it is cut.
        let mut s = Sketch::new();
        wall(&mut s, [0.0, 12.0], STONE);
        let mut level = s.level();
        let door = [
            [6.0, -1.0, 5.0],
            [6.0, 1.0, 5.0],
            [6.0, 1.0, 8.0],
            [6.0, -1.0, 8.0],
        ];
        level.structure.openings.push(Opening {
            points: door.to_vec(),
        });
        assert_eq!(snap(&level, &to(5.0), &Words::default()), to(6.0));
    }

    #[test]
    fn a_try_that_leaves_as_much_open_is_given_up() {
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 5.0], [8.0, 4.0, 8.0], STONE);
        wall(&mut s, [8.0, 20.0], STONE);
        let (level, words) = (s.level(), Words::default());
        let of = |x: f32, first, most| Cost::below(&level, &to(x), &words, first, most);
        let whole = of(9.5, None, f32::INFINITY).unwrap();
        // The wall is cut through its middle, three units up.
        assert!((whole.all - 3.0).abs() < 1e-3, "{whole:?}");
        assert_eq!(whole.cuts.len(), 1);
        assert_eq!(of(9.5, None, whole.all), None);
        assert_eq!(of(9.5, None, whole.all + 0.01), Some(whole.clone()));
        // Another structure altogether, however little it leaves open.
        assert_eq!(of(9.5, Some(0.1 * whole.area), whole.all), None);
        // Nothing is there at all.
        assert_eq!(of(-0.5, None, f32::INFINITY), None);
    }

    #[test]
    fn a_volume_that_cuts_nothing_stays() {
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 5.0], [8.0, 4.0, 8.0], STONE);
        let level = s.level();
        assert_eq!(snap(&level, &to(9.5), &Words::default()), to(9.5));
        let rooms = recipe(vec![Volume::Rooms { rooms: vec![0] }]);
        assert_eq!(snap(&level, &rooms, &Words::default()), rooms);
    }

    #[test]
    fn a_side_moves_and_its_corners_follow() {
        let square = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        let wider = [[0.0, 0.0], [6.0, 0.0], [6.0, 4.0], [0.0, 4.0]];
        assert_eq!(moved(&square, 1, 2.0).unwrap(), wider);
        assert_eq!(moved(&square, 1, -4.0), None);
        // A side that leans keeps leaning.
        let leaning = [[0.0, 0.0], [4.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let taller = moved(&leaning, 2, 1.0).unwrap();
        assert_eq!(taller, [[0.0, 0.0], [4.0, 0.0], [1.0, 3.0], [0.0, 3.0]]);
    }
}
