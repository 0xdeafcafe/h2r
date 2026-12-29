//! The edges a skin can be joined at: those only one face has, as a cut
//! leaves them, and the rims where a floor ends at a drop.

use std::collections::{HashMap, HashSet};

use building_kit::Face;
use mesh_edit::math::{Vec3, add, dot, length, normalize, scale, sub};

use crate::area::{corners, facing, nearest_on};

/// A face is a floor when it faces up at least this much: 45 degrees.
pub(crate) const FLOOR: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// How far round an area edges are looked for.
const ROUND: f32 = 24.0;
/// Corners this close are one. A build keeps far finer places than this.
const WELD: f32 = 1.0 / 256.0;
/// An edge this near another face lies on it.
const ON: f32 = 0.01;
/// A side of the grid faces are looked up in.
const CELL: f32 = 2.0;
/// How far below a rim what hangs from it reaches at least.
const DROP: f32 = 0.05;

pub(crate) type Key = [i32; 3];

pub(crate) fn key(p: Vec3) -> Key {
    p.map(|v| (v / WELD).round() as i32)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sort {
    /// Only one face has it.
    Open,
    /// A floor ends there and a side goes down from it.
    Rim,
}

#[derive(Clone, Debug)]
pub(crate) struct Edge {
    pub ends: [Vec3; 2],
    /// Level, and away from the face.
    pub out: Vec3,
    pub is_floor: bool,
    pub sort: Sort,
    pub face: usize,
}

/// The faces near a place, by where they are.
struct Near<'a> {
    faces: &'a [Face],
    cells: HashMap<Key, Vec<u32>>,
}

fn cell(p: Vec3) -> Key {
    p.map(|v| (v / CELL).floor() as i32)
}

impl<'a> Near<'a> {
    fn new(faces: &'a [Face], near: &[usize], [min, max]: [Vec3; 2]) -> Near<'a> {
        let mut cells: HashMap<Key, Vec<u32>> = HashMap::new();
        for &i in near {
            let t = corners(&faces[i]);
            let least = |k: usize| t.iter().map(|p| p[k]).fold(f32::MAX, f32::min);
            let most = |k: usize| t.iter().map(|p| p[k]).fold(f32::MIN, f32::max);
            let from = cell(std::array::from_fn(|k| least(k).max(min[k]) - ON));
            let to = cell(std::array::from_fn(|k| most(k).min(max[k]) + ON));
            for x in from[0]..=to[0] {
                for y in from[1]..=to[1] {
                    for z in from[2]..=to[2] {
                        cells.entry([x, y, z]).or_default().push(i as u32);
                    }
                }
            }
        }
        Near { faces, cells }
    }

    /// Another face than `but` that `p` lies on.
    fn on(&self, p: Vec3, but: usize) -> Option<usize> {
        let there = self.cells.get(&cell(p))?;
        let on = |i: &&u32| {
            let i = **i as usize;
            let t = corners(&self.faces[i]);
            i != but && !is_twin(t, corners(&self.faces[but])) && length(sub(nearest_on(t, p), p)) <= ON
        };
        there.iter().find(on).map(|i| *i as usize)
    }
}

/// Whether two faces are the two sides of one.
fn is_twin(a: [Vec3; 3], b: [Vec3; 3]) -> bool {
    let (a, b) = (a.map(key), b.map(key));
    a.iter().all(|p| b.contains(p))
}

/// Level, square to `a`-`b` and away from `third`. A side that hangs straight
/// down from the edge has none, and gives the way it faces.
fn away(a: Vec3, b: Vec3, third: Vec3, faces: Vec3) -> Vec3 {
    let along = normalize(sub(b, a));
    let from = sub(a, third);
    let square = sub(from, scale(along, dot(from, along)));
    let level = normalize([square[0], square[1], 0.0]);
    if level == [0.0; 3] || length([square[0], square[1], 0.0]) < 1e-4 {
        return normalize([faces[0], faces[1], 0.0]);
    }
    level
}

/// Every edge in or near the box `area` that something can be joined at.
pub(crate) fn edges(faces: &[Face], [low, high]: [Vec3; 2]) -> Vec<Edge> {
    let bounds = [low.map(|v| v - ROUND), high.map(|v| v + ROUND)];
    let is_near = |face: &Face| {
        let t = corners(face);
        (0..3).all(|k| {
            t.iter().any(|p| p[k] >= bounds[0][k]) && t.iter().any(|p| p[k] <= bounds[1][k])
        })
    };
    let near: Vec<usize> = (0..faces.len()).filter(|i| is_near(&faces[*i])).collect();
    let mut shared: HashMap<[Key; 2], Vec<usize>> = HashMap::new();
    let pair = |a: Vec3, b: Vec3| {
        let (a, b) = (key(a), key(b));
        if a < b { [a, b] } else { [b, a] }
    };
    for &i in &near {
        let t = corners(&faces[i]);
        for k in 0..3 {
            shared.entry(pair(t[k], t[(k + 1) % 3])).or_default().push(i);
        }
    }
    let there = Near::new(faces, &near, bounds);
    let mut out = Vec::new();
    let mut had = HashSet::new();
    for &i in &near {
        let t = corners(&faces[i]);
        let up = facing(&faces[i]);
        let is_floor = up[2] >= FLOOR;
        for k in 0..3 {
            let (a, b, third) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let pair = pair(a, b);
            if pair[0] == pair[1] {
                continue;
            }
            let others = shared.get(&pair).into_iter().flatten().filter(|j| **j != i && !is_twin(corners(&faces[**j]), t));
            let others: Vec<usize> = others.copied().collect();
            if !is_floor && !others.is_empty() {
                continue;
            }
            let lone = others.is_empty();
            // Faces that meet at no common corner still touch.
            let at = |share: f32| add(a, scale(sub(b, a), share));
            let lies = || [0.5, 0.2, 0.8].map(|share| there.on(at(share), i));
            let others: Vec<usize> = if others.is_empty() { lies().into_iter().flatten().collect() } else { others };
            let out_of = away(a, b, third, up);
            let sort = match others.as_slice() {
                [] => Sort::Open,
                // One of three places on it is on another face: a corner.
                [_] if lone && there.on(at(0.5), i).is_none() => Sort::Open,
                others if is_floor && others.iter().all(|j| hangs(&faces[*j], a, out_of)) => Sort::Rim,
                _ => continue,
            };
            // A face with two sides is there twice.
            if had.insert((pair, is_floor)) {
                out.push(Edge { ends: [a, b], out: out_of, is_floor, sort, face: i });
            }
        }
    }
    out
}

/// Whether `face` goes down from the end of a floor at `at`, seen from
/// outside.
fn hangs(face: &Face, at: Vec3, out: Vec3) -> bool {
    let faces = facing(face);
    let lowest = corners(face).iter().map(|p| p[2]).fold(f32::MAX, f32::min);
    faces[2] < FLOOR && dot(faces, out) > 0.2 && lowest < at[2] - DROP
}
