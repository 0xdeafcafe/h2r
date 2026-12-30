//! What a rough area on one side is joined to.
//!
//! | The area is on, or near | What it is joined to |
//! |---|---|
//! | an open edge of a floor, as a cut leaves | the whole straight stretch of it |
//! | a floor that ends at a drop | that side's rim |
//! | an open edge with no floor | the opening |
//! | a wall | the wall, level with the other side |
//! | ground with no end near | the ground there |
//!
//! It is the same for an area larger or smaller than the edge: the area says
//! which edge, and never how much of it.

use std::collections::{HashMap, HashSet};

use mesh_edit::math::{Vec3, add, cross, dot, length, normalize, scale, sub};
use serde::Serialize;

use crate::area::{Area, Skin, Touched, corners, facing, nearest_between, nearest_on};
use crate::open::{Edge, FLOOR, Key, Sort, edges, key};
use crate::walk::Player;

/// How far off an edge an area may be and still mean it.
const REACH: f32 = 2.5;
/// The same of an area in the middle of a floor, or on a face that has it.
const FLOOR_END: f32 = 12.0;
/// How straight an edge farther off than [`REACH`] looks at the other side.
const STRAIGHT: f32 = 0.9;
/// How far over an area on a wall the wall's own rim may be and still be
/// meant: the side of a floor, not of a house.
const SLAB: f32 = 1.5;
/// Edges that turn less than 35 degrees from one to the next are one stretch.
const TURN: f32 = 0.82;
/// An edge faces a place when it is turned less than 32 degrees from it.
const AHEAD: f32 = 0.85;
/// How far from a stretch the rest of its opening is taken.
const OPENING: f32 = 8.0;
/// The least height of a way through.
const DOOR: f32 = 0.9;
/// How wide a place on open ground is.
const GROUND: f32 = 3.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// An open edge.
    Edge,
    /// The side of a floor that is whole.
    Rim,
    Wall,
    Ground,
}

/// What one side is joined to, in the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Lip {
    pub kind: Kind,
    /// From one end of it to the other.
    pub line: [Vec3; 2],
    /// Level, and away from the side.
    pub out: Vec3,
    /// A person can stand at it.
    pub is_walkable: bool,
    /// Every edge of the opening it is the foot of, itself among them.
    pub outline: Vec<[Vec3; 2]>,
    /// How high over it the opening is closed.
    pub ceiling: Option<f32>,
}

fn level(v: Vec3) -> Vec3 {
    normalize([v[0], v[1], 0.0])
}

fn middle([a, b]: [Vec3; 2]) -> Vec3 {
    scale(add(a, b), 0.5)
}

/// Edges in runs: those that share an end and are `alike`.
fn runs(all: &[Edge], of: &[usize], alike: impl Fn(&Edge, &Edge) -> bool) -> Vec<Vec<usize>> {
    let mut at: HashMap<Key, Vec<usize>> = HashMap::new();
    for i in of {
        all[*i].ends.iter().for_each(|p| at.entry(key(*p)).or_default().push(*i));
    }
    let mut had = HashSet::new();
    let mut out = Vec::new();
    for first in of {
        if !had.insert(*first) {
            continue;
        }
        let (mut run, mut next) = (Vec::new(), vec![*first]);
        while let Some(i) = next.pop() {
            run.push(i);
            for j in all[i].ends.iter().filter_map(|p| at.get(&key(*p))).flatten() {
                if !had.contains(j) && alike(&all[i], &all[*j]) {
                    had.insert(*j);
                    next.push(*j);
                }
            }
        }
        // The same whatever edge it began at.
        run.sort_unstable();
        out.push(run);
    }
    out
}

/// How far the area is from the nearest of `run`.
fn apart(all: &[Edge], run: &[usize], touched: &Touched) -> f32 {
    let far = |spot: &Vec3| {
        let each = run.iter().map(|i| length(sub(nearest_between(all[*i].ends, *spot), *spot)));
        each.fold(f32::MAX, f32::min)
    };
    touched.spots.iter().map(far).fold(f32::MAX, f32::min)
}

/// A run of edges as a line, and the way out of it.
struct Stretch {
    edges: Vec<usize>,
    line: [Vec3; 2],
    out: Vec3,
}

impl Stretch {
    fn new(all: &[Edge], edges: Vec<usize>) -> Option<Stretch> {
        let out = edges.iter().fold([0.0; 3], |sum, i| {
            let e = &all[*i];
            add(sum, scale(e.out, length(sub(e.ends[1], e.ends[0]))))
        });
        let out = level(out);
        let across = [-out[1], out[0], 0.0];
        let ends = || edges.iter().flat_map(|i| all[*i].ends);
        let by = |p: &Vec3| dot(*p, across);
        let first = ends().min_by(|p, q| by(p).total_cmp(&by(q)))?;
        let last = ends().max_by(|p, q| by(p).total_cmp(&by(q)))?;
        (by(&last) - by(&first) >= 2.0 * Player::USUAL.radius).then_some(Stretch { edges, line: [first, last], out })
    }

    /// It is level with the area, and faces `towards` straight on.
    fn looks_at(&self, towards: Vec3, touched: &Touched) -> bool {
        let at = middle(self.line);
        (at[2] - touched.middle[2]).abs() <= 1.0 && dot(self.out, level(sub(towards, at))) >= STRAIGHT
    }

    /// The least is the one that is meant: near the area, and between it and
    /// what it is to be joined to.
    fn cost(&self, apart: f32, towards: Option<Vec3>) -> f32 {
        let Some(towards) = towards else { return apart };
        let far = length(sub(nearest_between(self.line, towards), towards));
        // Between two sides of one floor, the one that looks across.
        apart + far * (2.0 - dot(self.out, level(sub(towards, middle(self.line)))))
    }
}

/// The part of `run` that faces `towards`: of a round floor, the near side.
/// Of a straight edge it is all of it or nothing.
fn ahead(all: &[Edge], run: &[usize], towards: Vec3) -> Vec<usize> {
    let sum = run.iter().fold([0.0; 3], |sum, i| add(sum, middle(all[*i].ends)));
    let way = level(sub(towards, scale(sum, 1.0 / run.len().max(1) as f32)));
    run.iter().copied().filter(|i| dot(all[*i].out, way) >= AHEAD).collect()
}

/// The stretch of `of` that is meant, if any is near enough.
fn meant(all: &[Edge], of: &[usize], touched: &Touched, towards: Option<Vec3>, near: f32) -> Option<Stretch> {
    let runs = runs(all, of, |a, b| dot(a.out, b.out) >= TURN);
    let stretches = runs.into_iter().filter_map(|run| {
        let apart = apart(all, &run, touched);
        let is_on = run.iter().any(|i| touched.faces.contains(&all[*i].face));
        if apart > near.max(FLOOR_END) {
            return None;
        }
        let facing = towards.and_then(|t| Stretch::new(all, ahead(all, &run, t)));
        let stretch = facing.or_else(|| Stretch::new(all, run))?;
        // Farther off only what the area is on, or the end of the same floor
        // that looks across at the other side.
        if apart > near && !is_on && !(near > 0.0 && towards.is_some_and(|t| stretch.looks_at(t, touched))) {
            return None;
        }
        Some((stretch.cost(apart, towards), stretch))
    });
    let (_, best) = stretches.min_by(|(a, _), (b, _)| a.total_cmp(b))?;
    Some(best)
}

/// Every open edge that goes on from `stretch`, and how high over it the
/// opening is closed.
fn opening(all: &[Edge], stretch: &Stretch) -> (Vec<[Vec3; 2]>, Option<f32>) {
    let open: Vec<usize> = (0..all.len()).filter(|i| all[*i].sort == Sort::Open).collect();
    let near = |e: &Edge| e.ends.iter().all(|p| length(sub(nearest_between(stretch.line, *p), *p)) <= OPENING);
    let joined = runs(all, &open, |_, b| near(b));
    let of = joined.into_iter().find(|run| stretch.edges.iter().any(|i| run.contains(i)));
    let mut edges = stretch.edges.clone();
    edges.extend(of.into_iter().flatten().filter(|i| !stretch.edges.contains(i)));
    let across = [-stretch.out[1], stretch.out[0], 0.0];
    let foot = middle(stretch.line)[2];
    let ends = stretch.line.map(|p| dot(p, across));
    let over = edges.iter().map(|i| all[*i].ends).filter(|[a, b]| {
        let along = sub(*b, *a);
        let at = dot(middle([*a, *b]), across);
        along[2].abs() < 0.5 * length(along) && at > ends[0] && at < ends[1]
    });
    let heights = over.map(|e| middle(e)[2] - foot).filter(|h| *h >= DOOR);
    let ceiling = heights.min_by(f32::total_cmp);
    (edges.iter().map(|i| all[*i].ends).collect(), ceiling)
}

/// What `area` of `skin` is joined to, to go `towards` the other side. None
/// only when the area has no face in it.
pub(crate) fn find(skin: &Skin, area: &Area, towards: Option<Vec3>) -> Option<Lip> {
    let touched = area.touched(skin)?;
    let on = nearest_face(skin, &touched)?;
    let up = facing(&skin.faces[on]);
    let all = edges(&skin.faces, touched.bounds());
    let flat = |e: &Edge| {
        let along = sub(e.ends[1], e.ends[0]);
        along[2].abs() <= FLOOR * length(along)
    };
    let of = |want: &dyn Fn(&Edge) -> bool| (0..all.len()).filter(|i| want(&all[*i])).collect::<Vec<_>>();

    let floors = of(&|e| e.is_floor && flat(e) && e.sort == Sort::Open);
    if let Some(stretch) = meant(&all, &floors, &touched, towards, REACH) {
        let (outline, ceiling) = opening(&all, &stretch);
        return Some(Lip { kind: Kind::Edge, line: stretch.line, out: stretch.out, is_walkable: true, outline, ceiling });
    }
    let at = touched.middle[2];
    // On a wall, only the rim that is the top of it.
    let is_top = |e: &Edge| up[2] >= FLOOR || (e.ends[0][2] >= at - 0.3 && e.ends[0][2] <= at + SLAB);
    let rims = of(&|e| e.is_floor && flat(e) && e.sort == Sort::Rim && is_top(e));
    if let Some(stretch) = meant(&all, &rims, &touched, towards, REACH) {
        let outline = stretch.edges.iter().map(|i| all[*i].ends).collect();
        return Some(Lip { kind: Kind::Rim, line: stretch.line, out: stretch.out, is_walkable: true, outline, ceiling: None });
    }
    // In the middle of a floor: where that floor ends.
    let is_same_floor = |e: &Edge| up[2] >= FLOOR && (middle(e.ends)[2] - at).abs() <= 1.0;
    let ends = of(&|e| e.is_floor && flat(e) && is_same_floor(e));
    if let Some(stretch) = meant(&all, &ends, &touched, towards, FLOOR_END) {
        let is_open = stretch.edges.iter().all(|i| all[*i].sort == Sort::Open);
        let kind = if is_open { Kind::Edge } else { Kind::Rim };
        let (outline, ceiling) = opening(&all, &stretch);
        return Some(Lip { kind, line: stretch.line, out: stretch.out, is_walkable: true, outline, ceiling });
    }
    let others = of(&|e| !e.is_floor && flat(e) && e.sort == Sort::Open);
    if let Some(stretch) = meant(&all, &others, &touched, towards, 0.0).filter(|s| apart(&all, &s.edges, &touched) <= REACH) {
        let (outline, ceiling) = opening(&all, &stretch);
        return Some(Lip { kind: Kind::Edge, line: stretch.line, out: stretch.out, is_walkable: false, outline, ceiling });
    }
    if up[2].abs() < FLOOR {
        return Some(wall(skin, on, &touched, towards));
    }
    Some(ground(up, &touched, towards))
}

/// The touched face the area is most on.
fn nearest_face(skin: &Skin, touched: &Touched) -> Option<usize> {
    let far = |i: &usize| length(sub(nearest_on(corners(&skin.faces[*i]), touched.middle), touched.middle));
    touched.faces.iter().copied().min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// All of the flat wall face `on` is of, level with `towards`.
fn wall(skin: &Skin, on: usize, touched: &Touched, towards: Option<Vec3>) -> Lip {
    let n = facing(&skin.faces[on]);
    let from = corners(&skin.faces[on])[0];
    let same = |i: &usize| {
        let t = corners(&skin.faces[*i]);
        dot(facing(&skin.faces[*i]), n) > 0.996 && t.iter().all(|p| dot(sub(*p, from), n).abs() < 0.05)
    };
    let mut left: Vec<usize> = (0..skin.faces.len()).filter(same).filter(|i| *i != on).collect();
    let mut at: HashSet<Key> = corners(&skin.faces[on]).map(key).into();
    let mut of = vec![on];
    loop {
        let (joined, apart): (Vec<usize>, Vec<usize>) =
            left.into_iter().partition(|i| corners(&skin.faces[*i]).iter().any(|p| at.contains(&key(*p))));
        left = apart;
        if joined.is_empty() {
            break;
        }
        joined.iter().for_each(|i| at.extend(corners(&skin.faces[*i]).map(key)));
        of.extend(joined);
    }
    let out = level(n);
    let across = [-out[1], out[0], 0.0];
    let points = || of.iter().flat_map(|i| corners(&skin.faces[*i]));
    let least = |v: &dyn Fn(Vec3) -> f32| points().map(v).fold(f32::MAX, f32::min);
    let most = |v: &dyn Fn(Vec3) -> f32| points().map(v).fold(f32::MIN, f32::max);
    let (low, high) = (least(&|p| p[2]), most(&|p| p[2]));
    let height = towards.map_or(touched.middle[2], |t| t[2]).clamp(low, high);
    let (one, other) = (least(&|p| dot(p, across)), most(&|p| dot(p, across)));
    // Where the wall is at that height: it can lean.
    let deep = (dot(from, n) - n[2] * height) / dot(n, out);
    let place = |along: f32| add(add(scale(across, along), scale(out, deep)), [0.0, 0.0, height]);
    let line = [place(one), place(other)];
    Lip { kind: Kind::Wall, line, out, is_walkable: false, outline: vec![line], ceiling: None }
}

/// A place on open ground, square to the way across.
fn ground(up: Vec3, touched: &Touched, towards: Option<Vec3>) -> Lip {
    let out = towards.map(|t| level(sub(t, touched.middle))).filter(|d| length(*d) > 0.5);
    let out = out.unwrap_or([1.0, 0.0, 0.0]);
    let half = scale(cross([0.0, 0.0, 1.0], out), 0.5 * GROUND);
    let line = [sub(touched.middle, half), add(touched.middle, half)];
    Lip { kind: Kind::Ground, line, out, is_walkable: up[2] >= FLOOR, outline: vec![line], ceiling: None }
}
