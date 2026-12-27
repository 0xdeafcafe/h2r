//! A fragment's rim as open edges (docs/tools/building-kit/building-pieces.md,
//! "Measuring edges").
//!
//! The rim is every edge with one of the fragment's faces on it, walked
//! with the fragment on the left. It is split where it turns a corner; a
//! broken or stepped run keeps its shape and stays one edge, and so does
//! the way round a doorway.

use std::collections::BTreeMap;

use crate::cut::{Settings, Soup};
use crate::geom::{
    self, EMPTY, Transform, Vec2, Vec3, add, cross, dot, length, normalize, scale,
    segment_distance, sub,
};
use crate::pieces::PieceId;
use crate::structure::Opening;

/// A doorway's size.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Door {
    pub width: f32,
    pub height: f32,
}

/// What stood across an edge in the level.
#[derive(Clone, Debug, PartialEq)]
pub struct Beyond {
    /// The piece, when it became one (terrain does not). A piece left out
    /// for its style is still named.
    pub piece: Option<PieceId>,
    /// Where that piece stood, in this piece's space.
    pub at: Option<Transform>,
    /// Its material there.
    pub material: String,
    /// Its own `facing` and `normal` there, in this piece's space.
    pub facing: Vec3,
    pub normal: Vec3,
}

/// An open edge of a piece, in the piece's space.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenEdge {
    /// The profile, in order, with the piece on the left seen from the
    /// side it shows.
    pub points: Vec<Vec3>,
    /// Per stretch between two points, the texture coordinates at its two
    /// ends.
    pub uvs: Vec<[Vec2; 2]>,
    /// Along the profile.
    pub length: f32,
    /// Lowest to highest point.
    pub height: f32,
    /// Level with the surface, square to the edge, out of the piece.
    pub facing: Vec3,
    /// The surface's normal along the edge.
    pub normal: Vec3,
    /// Into the piece's materials.
    pub material: u16,
    /// The way round a doorway, jamb, head and jamb.
    pub door: Option<Door>,
    /// What stood across it. `None`: the level left it open.
    pub beyond: Option<Beyond>,
}

impl OpenEdge {
    /// How often the edge turns one way and then back: a broken or stepped
    /// edge does, a straight or curved one does not.
    pub fn zigzags(&self) -> usize {
        let runs: Vec<Vec3> = self
            .points
            .windows(2)
            .map(|p| normalize(sub(p[1], p[0])))
            .collect();
        let turns: Vec<Vec3> = runs
            .windows(2)
            .map(|r| cross(r[0], r[1]))
            .filter(|t| length(*t) > 0.3)
            .collect();
        turns.windows(2).filter(|t| dot(t[0], t[1]) < 0.0).count()
    }
}

/// One stretch of the rim, in level space.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Half {
    from: u32,
    to: u32,
    pub ends: [Vec3; 2],
    pub uv: [Vec2; 2],
    pub normal: Vec3,
    pub facing: Vec3,
    pub length: f32,
    /// The structure's material.
    pub material: u16,
    /// The triangle across it, of another fragment.
    pub beyond: Option<u32>,
    opening: Option<usize>,
}

/// One open edge, in level space.
pub(crate) struct Run {
    pub halves: Vec<Half>,
    pub door: Option<Door>,
}

/// The openings, ready to test points against.
pub(crate) struct Doorways(Vec<Doorway>);

struct Doorway {
    ring: Vec<Vec3>,
    normal: Vec3,
    bounds: [Vec3; 2],
    size: Door,
    reach: f32,
}

impl Doorways {
    pub fn new(openings: &[Opening], s: &Settings) -> Doorways {
        let ready = openings.iter().filter_map(|o| {
            let normal = normalize(mesh_edit::math::newell(&o.points));
            if normal == [0.0; 3] {
                return None;
            }
            let mut bounds = EMPTY;
            for &p in &o.points {
                geom::grow(&mut bounds, p);
            }
            let across = normalize([-normal[1], normal[0], 0.0]);
            let along = o.points.iter().map(|p| dot(*p, across));
            let (low, high) = along.fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), x| {
                (l.min(x), h.max(x))
            });
            let size = Door {
                width: high - low,
                height: geom::extent(&bounds)[2],
            };
            Some(Doorway {
                ring: o.points.clone(),
                normal,
                bounds,
                size,
                reach: s.on_opening,
            })
        });
        Doorways(ready.collect())
    }

    /// The doorway a stretch lies on: both ends on its plane, inside its
    /// polygon or by its rim.
    pub fn of(&self, ends: [Vec3; 2]) -> Option<usize> {
        self.0.iter().position(|d| ends.iter().all(|&p| d.has(p)))
    }

    pub fn height(&self, doorway: usize) -> f32 {
        self.0[doorway].size.height
    }

    /// The middle of a doorway's sill, the way through it, level, and its
    /// size.
    pub fn measure(&self, doorway: usize) -> (Vec3, Vec3, Door) {
        let d = &self.0[doorway];
        let [low, high] = d.bounds;
        let middle = [0.5 * (low[0] + high[0]), 0.5 * (low[1] + high[1]), low[2]];
        (middle, normalize([d.normal[0], d.normal[1], 0.0]), d.size)
    }
}

impl Doorway {
    fn has(&self, p: Vec3) -> bool {
        let near = |a: usize| {
            p[a] >= self.bounds[0][a] - self.reach && p[a] <= self.bounds[1][a] + self.reach
        };
        if !(0..3).all(near) || dot(self.normal, sub(p, self.ring[0])).abs() > self.reach {
            return false;
        }
        let ends = |i: usize| (self.ring[i], self.ring[(i + 1) % self.ring.len()]);
        // Inside a convex ring every side has the point on its left.
        let inside = (0..self.ring.len()).all(|i| {
            let (a, b) = ends(i);
            dot(cross(sub(b, a), sub(p, a)), self.normal) >= 0.0
        });
        inside
            || (0..self.ring.len()).any(|i| segment_distance(ends(i).0, ends(i).1, p) <= self.reach)
    }
}

/// The open edges of the fragment `me`, whose triangles are `members`.
pub(crate) fn runs(
    soup: &Soup,
    owner: &[u32],
    me: u32,
    members: &[u32],
    doorways: &Doorways,
    s: &Settings,
) -> Vec<Run> {
    let mut halves: Vec<Half> = Vec::new();
    for &t in members {
        let tri = &soup.tris[t as usize];
        for k in 0..3 {
            let on = soup.on(tri.edges[k]);
            if on.iter().filter(|&&o| owner[o as usize] == me).count() != 1 {
                continue;
            }
            let (from, to) = (tri.v[k], tri.v[(k + 1) % 3]);
            let ends = [soup.positions[from as usize], soup.positions[to as usize]];
            let along = sub(ends[1], ends[0]);
            let others = || on.iter().copied().filter(move |&o| o != t);
            halves.push(Half {
                from,
                to,
                ends,
                uv: [tri.uv[k], tri.uv[(k + 1) % 3]],
                normal: tri.normal,
                facing: normalize(cross(along, tri.normal)),
                length: length(along),
                material: tri.material,
                beyond: others()
                    .find(|&o| soup.tris[o as usize].part == tri.part)
                    .or_else(|| others().next()),
                opening: doorways.of(ends),
            });
        }
    }
    halves.sort_by_key(|h| (h.from, h.to));
    let mut out = Vec::new();
    for (chain, closed) in chains(&halves) {
        split(chain, closed, doorways, s, &mut out);
    }
    out
}

/// The stretches walked end to end; `true` for a walk that comes back to
/// its start. Walks that cannot come back start first, from their ends.
fn chains(halves: &[Half]) -> Vec<(Vec<Half>, bool)> {
    let mut from: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    let mut spare: BTreeMap<u32, i32> = BTreeMap::new();
    for (i, h) in halves.iter().enumerate() {
        from.entry(h.from).or_default().push(i);
        *spare.entry(h.from).or_insert(0) += 1;
        *spare.entry(h.to).or_insert(0) -= 1;
    }
    let ends = (0..halves.len()).filter(|&i| spare[&halves[i].from] > 0);
    let order: Vec<usize> = ends.chain(0..halves.len()).collect();
    let mut used = vec![false; halves.len()];
    let mut out = Vec::new();
    for i in order {
        if used[i] {
            continue;
        }
        used[i] = true;
        let (start, mut at) = (halves[i].from, halves[i].to);
        let mut chain = vec![halves[i]];
        while at != start {
            let next = from
                .get(&at)
                .and_then(|l| l.iter().copied().find(|&j| !used[j]));
            let Some(j) = next else { break };
            used[j] = true;
            chain.push(halves[j]);
            at = halves[j].to;
        }
        out.push((chain, at == start));
    }
    out
}

/// Splits a walk at its doorways and corners.
fn split(
    mut chain: Vec<Half>,
    closed: bool,
    doorways: &Doorways,
    s: &Settings,
    out: &mut Vec<Run>,
) {
    if closed {
        // Start where a doorway starts, else at the corner lowest in x,
        // then y, then z: a corner of the outline whatever its shape.
        let n = chain.len();
        let change = (0..n).find(|&i| chain[i].opening != chain[(i + n - 1) % n].opening);
        let lowest = |a: &usize, b: &usize| {
            let (a, b) = (chain[*a].ends[0], chain[*b].ends[0]);
            a[0].total_cmp(&b[0])
                .then(a[1].total_cmp(&b[1]))
                .then(a[2].total_cmp(&b[2]))
        };
        let start = change.or_else(|| (0..n).min_by(lowest)).unwrap_or(0);
        chain.rotate_left(start);
    }
    for stretch in chain.chunk_by(|a, b| a.opening == b.opening) {
        let doorway = stretch[0].opening.map(|o| &doorways.0[o]);
        if let Some(d) = doorway {
            let mut bounds = EMPTY;
            for h in stretch {
                geom::grow(&mut bounds, h.ends[0]);
                geom::grow(&mut bounds, h.ends[1]);
            }
            // The jambs and head, not the sill, which is a floor's edge.
            if geom::extent(&bounds)[2] >= 0.6 * d.size.height {
                push(stretch, Some(d.size), s, out);
                continue;
            }
        }
        let mut from = 0;
        for to in corners(stretch, s) {
            push(&stretch[from..to], None, s, out);
            from = to;
        }
        push(&stretch[from..], None, s, out);
    }
}

fn push(halves: &[Half], door: Option<Door>, s: &Settings, out: &mut Vec<Run>) {
    if halves.iter().map(|h| h.length).sum::<f32>() >= s.min_edge {
        out.push(Run {
            halves: halves.to_vec(),
            door,
        });
    }
}

/// Where a walk turns a corner. The walk is first drawn with as few
/// straight lines as stay within `straight` of it (Douglas and Peucker's
/// method); of the points left, the sharpest is a corner, then the
/// sharpest on each side of that, until none turns enough. A closed walk is
/// split at least once, at its farthest point.
fn corners(walk: &[Half], s: &Settings) -> Vec<usize> {
    let n = walk.len();
    let mut points: Vec<Vec3> = walk.iter().map(|h| h.ends[0]).collect();
    points.push(walk[n - 1].ends[1]);
    let mut along = vec![0.0; n + 1];
    for (i, h) in walk.iter().enumerate() {
        along[i + 1] = along[i] + h.length;
    }

    let farthest = |a: usize, b: usize| {
        (a + 1..b)
            .map(|i| (segment_distance(points[a], points[b], points[i]), i))
            .max_by(|x, y| x.0.total_cmp(&y.0).then(y.1.cmp(&x.1)))
    };
    let split = if points[0] == points[n] {
        farthest(0, n).map(|f| f.1)
    } else {
        None
    };
    let whole: Vec<(usize, usize)> = match split {
        Some(i) => vec![(0, i), (i, n)],
        None => vec![(0, n)],
    };
    let mut kept = Vec::new();
    let mut ranges = whole.clone();
    while let Some((a, b)) = ranges.pop() {
        if let Some((_, i)) = farthest(a, b).filter(|f| f.0 > s.straight) {
            kept.push(i);
            ranges.extend([(a, i), (i, b)]);
        }
    }

    // The point `at` along the walk.
    let point = |at: f32| {
        let i = along.partition_point(|&x| x <= at).clamp(1, n) - 1;
        let run = along[i + 1] - along[i];
        let t = if run > 0.0 {
            ((at - along[i]) / run).clamp(0.0, 1.0)
        } else {
            0.0
        };
        add(points[i], scale(sub(points[i + 1], points[i]), t))
    };
    // How much the walk between `a` and `b` turns at `i`, as a cosine.
    let turn = |a: usize, b: usize, i: usize| {
        let (before, after) = (along[i] - along[a], along[b] - along[i]);
        if before.min(after) < s.corner_run {
            return None;
        }
        let from = point(along[i] - before.min(s.corner_look));
        let to = point(along[i] + after.min(s.corner_look));
        let cos = dot(
            normalize(sub(points[i], from)),
            normalize(sub(to, points[i])),
        );
        let enough = if before.min(after) >= s.corner_look {
            s.corner_cos
        } else {
            0.5
        };
        (cos <= enough).then_some(cos)
    };
    let mut out: Vec<usize> = split.into_iter().collect();
    let mut ranges = whole;
    while let Some((a, b)) = ranges.pop() {
        let inside = kept.iter().copied().filter(|&i| a < i && i < b);
        let sharpest = inside
            .filter_map(|i| Some((turn(a, b, i)?, i)))
            .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        if let Some((_, i)) = sharpest {
            out.push(i);
            ranges.extend([(a, i), (i, b)]);
        }
    }
    out.sort_unstable();
    out
}

/// The mean direction of `each`, weighted.
pub(crate) fn mean(each: impl Iterator<Item = (Vec3, f32)>) -> Vec3 {
    normalize(each.fold([0.0; 3], |sum, (v, weight)| add(sum, scale(v, weight))))
}
