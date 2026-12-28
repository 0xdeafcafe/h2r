//! A block of a building that gives way to the same block of another
//! structure, or of itself further along: a doorway for a stretch of wall,
//! stairs before a floor, wall for a window.
//!
//! Everything in the block is cut out along its six sides, and what the
//! other has there is put in. Nothing fills what is left between them: the
//! edges round the block are measured, and a block they do not meet round is
//! not taken.

use std::collections::BTreeMap;

use building_kit::Corner;
use building_kit::geom::{Transform, Vec2, Vec3, add, cross, dot, length, normalize, scale, sub};
use serde::{Deserialize, Serialize};

use crate::mass::{Axis, Mass, Side, Skin, far, half};
use crate::section::Line;
use crate::step::Seam;

/// A placed object smaller than this each way is not cut: it goes with its
/// middle.
const LOOSE: f32 = 2.0;
/// How near a side of the block an edge it made lies.
const ON: f32 = 1e-3;
/// How far apart two edges that meet round it may lie.
const NEAR: f32 = 0.012;
/// Edges are compared at places this far apart, and a texture this far off
/// the one beside it shows, in repeats.
const STEP: f32 = 0.125;
const JUMP: f32 = 0.04;
/// A shorter edge is a sliver no hole comes of.
const SLIVER: f32 = 0.02;

/// A box, square to the axes.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub low: Vec3,
    pub high: Vec3,
}

impl Block {
    /// Between two corners, whichever way round they are.
    pub fn between(a: Vec3, b: Vec3) -> Block {
        Block {
            low: std::array::from_fn(|k| a[k].min(b[k])),
            high: std::array::from_fn(|k| a[k].max(b[k])),
        }
    }

    pub fn moved(&self, at: &Transform) -> Block {
        Block::between(at.point(self.low), at.point(self.high))
    }

    /// The least block that holds both.
    pub fn with(&self, other: &Block) -> Block {
        Block {
            low: std::array::from_fn(|k| self.low[k].min(other.low[k])),
            high: std::array::from_fn(|k| self.high[k].max(other.high[k])),
        }
    }

    pub fn grown(&self, by: f32) -> Block {
        Block {
            low: self.low.map(|x| x - by),
            high: self.high.map(|x| x + by),
        }
    }

    pub fn meets(&self, other: &Block) -> bool {
        (0..3).all(|k| self.low[k] < other.high[k] && self.high[k] > other.low[k])
    }

    pub fn holds(&self, p: Vec3) -> bool {
        (0..3).all(|k| p[k] >= self.low[k] && p[k] <= self.high[k])
    }

    fn of(points: impl IntoIterator<Item = Vec3>) -> Block {
        let mut out = Block {
            low: [f32::INFINITY; 3],
            high: [f32::NEG_INFINITY; 3],
        };
        for p in points {
            for k in 0..3 {
                out.low[k] = out.low[k].min(p[k]);
                out.high[k] = out.high[k].max(p[k]);
            }
        }
        out
    }

    /// Its six sides: the axis, the place on it, and which end that is.
    fn sides(&self) -> impl Iterator<Item = (Axis, f32, Side)> {
        let own = *self;
        Axis::ALL.into_iter().flat_map(move |axis| {
            let k = axis.index();
            [
                (axis, own.low[k], Side::Low),
                (axis, own.high[k], Side::High),
            ]
        })
    }
}

/// How a block and what is put in it meet.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Rim {
    /// The length of the edges round it that meet no other.
    pub open: f32,
    /// The share of them where the material changes, and where only its
    /// texture jumps.
    pub material: f32,
    pub texture: f32,
}

impl Mass {
    /// The faces and objects that reach into a block, whole.
    pub(crate) fn touching(&self, block: &Block) -> Mass {
        let is_in = |s: &Skin| Block::of(s.points()).meets(block);
        let mut objects: Vec<u32> = self
            .skins
            .iter()
            .filter(|s| is_in(s))
            .filter_map(|s| s.object)
            .collect();
        objects.sort_unstable();
        objects.dedup();
        let has = |s: &&Skin| match s.object {
            Some(o) => objects.binary_search(&o).is_ok(),
            None => is_in(s),
        };
        Mass {
            skins: self.skins.iter().filter(has).copied().collect(),
            objects: self.objects,
            ..Mass::default()
        }
    }

    /// What is outside a block, and what is in it.
    pub fn parted(&self, block: &Block) -> [Mass; 2] {
        let empty = || Mass {
            objects: self.objects,
            ..Mass::default()
        };
        let [mut rest, mut inside] = [empty(), empty()];
        // An object that is not cut, and whether it is in it.
        let mut objects: BTreeMap<u32, Block> = BTreeMap::new();
        for s in &self.skins {
            if let Some(object) = s.object {
                let own = Block::of(s.points());
                objects
                    .entry(object)
                    .and_modify(|all| *all = all.with(&own))
                    .or_insert(own);
            }
        }
        let whole = |object: u32| {
            let own = objects.get(&object)?;
            let is_small = (0..3).all(|k| own.high[k] - own.low[k] < LOOSE);
            is_small.then(|| block.holds(scale(add(own.low, own.high), 0.5)))
        };
        for s in &self.skins {
            if let Some(is_in) = s.object.and_then(whole) {
                if is_in {
                    inside.skins.push(*s);
                } else {
                    rest.skins.push(*s);
                }
                continue;
            }
            if !Block::of(s.points()).meets(&block.grown(ON)) {
                rest.skins.push(*s);
                continue;
            }
            let mut left: Vec<Corner> = s.corners.to_vec();
            let mut pieces: Vec<Vec<Corner>> = Vec::new();
            for (axis, at, side) in block.sides() {
                let k = axis.index();
                // One that lies in a side is on the inside.
                if left.iter().all(|c| (c.position[k] - at).abs() < 1e-6) {
                    continue;
                }
                pieces.push(half(&left, k, at, side));
                left = half(&left, k, at, side.other());
                if left.len() < 3 {
                    break;
                }
            }
            let mut own = Mass::default();
            own.fan(&left, s);
            if own.skins.is_empty() {
                rest.skins.push(*s);
                continue;
            }
            for piece in &pieces {
                rest.fan(piece, s);
            }
            inside.skins.extend(own.skins);
        }
        [rest.open, inside.open] = cut_edges(&self.open, block);
        [rest.foot, inside.foot] = cut_edges(&self.foot, block);
        [rest, inside]
    }
}

/// Edges outside a block, and in it.
fn cut_edges(edges: &[[Vec3; 2]], block: &Block) -> [Vec<[Vec3; 2]>; 2] {
    let [mut rest, mut inside] = [Vec::new(), Vec::new()];
    for &[a, b] in edges {
        let Some([from, to]) = span(a, b, block.low, block.high) else {
            rest.push([a, b]);
            continue;
        };
        let at = |t: f32| add(a, scale(sub(b, a), t));
        if from > 0.0 {
            rest.push([a, at(from)]);
        }
        if to < 1.0 {
            rest.push([at(to), b]);
        }
        inside.push([
            if from > 0.0 { at(from) } else { a },
            if to < 1.0 { at(to) } else { b },
        ]);
    }
    [rest, inside]
}

/// Which part of the way from `a` to `b` is between two corners.
fn span<const N: usize>(
    a: [f32; N],
    b: [f32; N],
    low: [f32; N],
    high: [f32; N],
) -> Option<[f32; 2]> {
    let (mut from, mut to) = (0.0_f32, 1.0_f32);
    for k in 0..N {
        let long = b[k] - a[k];
        if long.abs() < 1e-9 {
            if a[k] < low[k] || a[k] > high[k] {
                return None;
            }
            continue;
        }
        let ends = [(low[k] - a[k]) / long, (high[k] - a[k]) / long];
        from = from.max(ends[0].min(ends[1]));
        to = to.min(ends[0].max(ends[1]));
    }
    (to - from > 1e-6).then_some([from, to])
}

/// The edges of a side of the block, of the faces on one side of it.
fn edges(mass: &Mass, block: &Block, axis: Axis, at: f32, beyond: Side) -> Vec<Line> {
    let k = axis.index();
    let mut low = axis.flat(block.low);
    let high = axis.flat(block.high);
    if axis != Axis::Z {
        // Under the ground nothing shows.
        low[1] = low[1].max(0.0);
    }
    let mut out = Vec::new();
    for s in &mass.skins {
        let off = s.points().map(|p| p[k] - at);
        for i in 0..3 {
            let (next, third) = ((i + 1) % 3, off[(i + 2) % 3]);
            let is_there = match beyond {
                Side::Low => third < -ON,
                Side::High => third > ON,
            };
            if off[i].abs() > ON || off[next].abs() > ON || !is_there {
                continue;
            }
            let (a, b) = (&s.corners[i], &s.corners[next]);
            let (p, q) = (axis.flat(a.position), axis.flat(b.position));
            let Some([from, to]) = span(p, q, low.map(|x| x - ON), high.map(|x| x + ON)) else {
                continue;
            };
            let mix = |a: Vec2, b: Vec2, t: f32| [0, 1].map(|k| a[k] + t * (b[k] - a[k]));
            let normal = axis.flat(normalize(s.normal()));
            let long = (normal[0] * normal[0] + normal[1] * normal[1])
                .sqrt()
                .max(1e-9);
            out.push(Line {
                ends: [from, to].map(|t| mix(p, q, t)),
                normal: normal.map(|x| x / long),
                slant: 0.0,
                material: s.material,
                uv: [from, to].map(|t| mix(a.uv, b.uv, t)),
                loose: false,
            });
        }
    }
    out
}

/// What of `these` lies along none of `those`, and how the rest meets them,
/// as lengths.
fn unmatched(these: &[Line], those: &[Line]) -> (Rim, f32) {
    let (mut out, mut all) = (Rim::default(), 0.0);
    for line in these {
        let long = line.long();
        if long < SLIVER {
            continue;
        }
        all += long;
        let count = (long / STEP).ceil().max(1.0) as usize;
        let share = long / count as f32;
        for i in 0..count {
            let (p, uv) = line.at((i as f32 + 0.5) / count as f32);
            let meets = |l: &&Line| {
                let same = l.normal[0] * line.normal[0] + l.normal[1] * line.normal[1];
                same > -0.5 && far(p, l.ends) <= NEAR
            };
            let found: Vec<&Line> = those.iter().filter(meets).collect();
            let Some(same) = found.iter().find(|l| l.material == line.material) else {
                if found.is_empty() {
                    out.open += share;
                } else {
                    out.material += share;
                }
                continue;
            };
            let [a, b] = same.ends;
            let along = [b[0] - a[0], b[1] - a[1]];
            let of = (p[0] - a[0]) * along[0] + (p[1] - a[1]) * along[1];
            let of = of / (along[0] * along[0] + along[1] * along[1]).max(1e-9);
            let there = same.at(of).1;
            let is_off = (0..2).any(|k| {
                let d = uv[k] - there[k];
                (d - d.round()).abs() > JUMP
            });
            out.texture += if is_off { share } else { 0.0 };
        }
    }
    (out, all)
}

/// How what is left round a block meets what was put in it.
pub(crate) fn rim(rest: &Mass, inside: &Mass, block: &Block) -> Rim {
    let (mut out, mut all) = (Rim::default(), 0.0);
    for (axis, at, side) in block.sides() {
        // Nobody sees the edge that lies on the ground.
        if axis == Axis::Z && at <= 0.0 {
            continue;
        }
        // A face put in that lies in the side is seen from outside it.
        let k = axis.index();
        for s in &inside.skins {
            let p = s.points();
            if p.iter().all(|p| (p[k] - at).abs() <= ON) {
                let long = (0..3).map(|i| length(sub(p[(i + 1) % 3], p[i])));
                out.open += long.fold(0.0, f32::max);
            }
        }
        let round = edges(rest, block, axis, at, side);
        let own = edges(inside, block, axis, at, side.other());
        for (these, those) in [(&round, &own), (&own, &round)] {
            let (found, long) = unmatched(these, those);
            out.open += found.open;
            out.material += found.material;
            out.texture += found.texture;
            all += long;
        }
    }
    out.material /= all.max(1e-6);
    out.texture /= all.max(1e-6);
    out
}

/// Puts what `other` has in a block, once it is moved, in place of what is
/// there.
pub(crate) fn swap(mass: &Mass, other: &Mass, block: &Block, moved: &Transform) -> (Mass, Seam) {
    let [mut out, _] = mass.parted(block);
    let [_, inside] = other.moved(moved).parted(block);
    let seam = Seam {
        axis: Axis::Z,
        at: block.low[2],
        open: rim(&out, &inside, block).open,
        block: Some(*block),
    };
    out.add(inside);
    (out, seam)
}

/// Where a ray first meets a building, how far along, and the way out of the
/// face there.
pub fn hit(mass: &Mass, from: Vec3, way: Vec3) -> Option<(Vec3, Vec3)> {
    hit_of(mass, from, way, |_| true).map(|(_, there, normal)| (there, normal))
}

/// As [`hit`] of the faces `keep` wants, by their place in the mass, and
/// which of them it is.
pub fn hit_of(mass: &Mass, from: Vec3, way: Vec3, keep: impl Fn(usize) -> bool) -> Option<(usize, Vec3, Vec3)> {
    let mut best: Option<(f32, usize)> = None;
    for (i, s) in mass.skins.iter().enumerate().filter(|(i, _)| keep(*i)) {
        let [a, b, c] = s.points();
        let (ab, ac) = (sub(b, a), sub(c, a));
        let p = cross(way, ac);
        let det = dot(ab, p);
        if det.abs() < 1e-9 {
            continue;
        }
        let t = sub(from, a);
        let u = dot(t, p) / det;
        let q = cross(t, ab);
        let v = dot(way, q) / det;
        let far = dot(ac, q) / det;
        if u < 0.0 || v < 0.0 || u + v > 1.0 || far <= 0.0 {
            continue;
        }
        if best.is_none_or(|(had, _)| far < had) {
            best = Some((far, i));
        }
    }
    best.map(|(far, i)| {
        let normal = mass.skins[i].normal();
        let normal = scale(normal, 1.0 / length(normal).max(1e-9));
        (i, add(from, scale(way, far)), normal)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{hall, quad};
    use crate::section::CLOSED;

    fn wall(x: [f32; 2]) -> Block {
        Block {
            low: [x[0], -0.5, -0.02],
            high: [x[1], 0.5, 2.0],
        }
    }

    #[test]
    fn a_block_comes_out_and_nothing_is_lost() {
        let hall = hall(3);
        let block = wall([0.5, 1.5]);
        let [rest, inside] = hall.parted(&block);
        assert!((inside.area() - 2.0).abs() < 1e-3, "{}", inside.area());
        assert!((rest.area() + inside.area() - hall.area()).abs() < 1e-3);
        assert!(
            inside
                .skins
                .iter()
                .flat_map(Skin::points)
                .all(|p| block.grown(1e-4).holds(p))
        );
        let [all, none] = hall.parted(&wall([20.0, 21.0]));
        assert_eq!((all.skins.len(), none.skins.len()), (hall.skins.len(), 0));
    }

    #[test]
    fn wall_for_wall_is_closed_and_a_pilaster_cut_through_is_not() {
        let hall = hall(3);
        let along = |x: f32| Transform {
            offset: [x, 0.0, 0.0],
            ..Transform::default()
        };
        let (same, seam) = swap(&hall, &hall, &wall([0.5, 1.5]), &along(-1.0 - 1.5));
        assert!(seam.open <= CLOSED, "{seam:?}");
        assert!((same.area() - hall.area()).abs() < 1e-3);
        // The block takes half of a pilaster in place of plain wall.
        let (_, seam) = swap(&hall, &hall, &wall([0.5, 1.5]), &along(-1.0));
        assert!(seam.open > 1.0, "{seam:?}");
    }

    #[test]
    fn an_open_edge_is_cut_where_the_block_is() {
        let mut mass = Mass::default();
        mass.open.push([[0.0, 0.0, 1.0], [4.0, 0.0, 1.0]]);
        let [rest, inside] = mass.parted(&wall([1.0, 2.0]));
        assert_eq!(inside.open, [[[1.0, 0.0, 1.0], [2.0, 0.0, 1.0]]]);
        assert_eq!(rest.open.len(), 2);
        // One that is not in it stays just as it is.
        let [rest, inside] = mass.parted(&wall([6.0, 7.0]));
        assert_eq!((rest.open, inside.open.len()), (mass.open, 0));
    }

    #[test]
    fn a_ray_meets_the_nearest_face() {
        let mut m = Mass::default();
        for y in [2.0, 1.0] {
            quad(
                &mut m,
                [[0.0, y, 0.0], [1.0, y, 0.0], [1.0, y, 1.0], [0.0, y, 1.0]],
            );
        }
        let (p, out) = hit(&m, [0.4, -3.0, 0.5], [0.0, 1.0, 0.0]).unwrap();
        assert!((p[1] - 1.0).abs() < 1e-5 && out[1] < -0.99, "{p:?} {out:?}");
        assert_eq!(hit(&m, [0.4, -3.0, 0.5], [0.0, -1.0, 0.0]), None);
    }
}
