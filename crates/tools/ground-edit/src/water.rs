//! The lakes a water level makes: the shore of each separate one, how deep
//! it is and where.
//!
//! The shore is where the level cuts the running game's own triangles, so
//! the water's edge meets the ground that is drawn. Two pools are one lake
//! when water joins them.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::outline::{area, cross, sub};
use crate::sheet::{Ground, units, world};

/// Water with one shore round it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Lake {
    /// The height of its surface, in world units.
    pub level: f32,
    /// The outer shore, counter-clockwise, then each island's, clockwise, in
    /// world units.
    pub shores: Vec<Vec<[f32; 2]>>,
    /// The most water over the ground.
    pub depth: f32,
    /// Where that is.
    pub deepest: [f32; 2],
    /// Square world units of water.
    pub area: f32,
    /// It runs off the edge of the ground, so it is a sea.
    pub open: bool,
}

/// A corner of a shore: a sample (twice over), or where the level crosses
/// the line between two, the lower first.
type Corner = (u32, u32);

#[derive(Default)]
struct Pool {
    next: BTreeMap<Corner, Vec<Corner>>,
    area: f64,
    depth: i32,
    deepest: u32,
    open: bool,
}

impl Ground {
    /// The lakes at the ground's own water level, largest first; none when it
    /// has no water.
    pub fn lakes(&self) -> Vec<Lake> {
        self.water().map_or_else(Vec::new, |level| self.lakes_at(level, 0.0))
    }

    /// The lakes there would be at `level`, largest first, leaving out
    /// puddles smaller than `least` square units.
    pub fn lakes_at(&self, level: f32, least: f32) -> Vec<Lake> {
        let level = units(f64::from(level));
        let wet = |i: u32| self.height_of(i) < level;
        let [w, h] = self.cells();
        // Samples water joins end in one tree.
        let mut parent: Vec<u32> = (0..(self.columns() * self.rows()) as u32).collect();
        self.each_triangle(|t, _| {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                if wet(a) && wet(b) {
                    let (a, b) = (root(&mut parent, a), root(&mut parent, b));
                    // The lower index leads, so a lake's name is its first
                    // sample's.
                    parent[a.max(b) as usize] = a.min(b);
                }
            }
        });
        let mut pools: BTreeMap<u32, Pool> = BTreeMap::new();
        self.each_triangle(|t, sides| {
            let Some(&first) = t.iter().find(|&&i| wet(i)) else { return };
            let pool = pools.entry(root(&mut parent, first)).or_default();
            for i in t.into_iter().filter(|&i| wet(i)) {
                let depth = level - self.height_of(i);
                if depth > pool.depth {
                    (pool.depth, pool.deepest) = (depth, i);
                }
            }
            let cut = |a: u32, b: u32| (a.min(b), a.max(b));
            let mut ring: Vec<Corner> = Vec::with_capacity(4);
            let (mut leaves, mut enters) = (None, None);
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if wet(a) {
                    ring.push((a, a));
                }
                if wet(a) != wet(b) {
                    ring.push(cut(a, b));
                    *(if wet(a) { &mut leaves } else { &mut enters }) = Some(cut(a, b));
                }
                // With no ground past this side, the shore runs along it.
                if let Some([x, y]) = sides[k] {
                    let past = x < 0 || y < 0 || x >= w as i64 || y >= h as i64;
                    if past || self.bare(x as usize, y as usize) {
                        let from = if wet(a) { (a, a) } else { cut(a, b) };
                        let to = if wet(b) { (b, b) } else { cut(a, b) };
                        if wet(a) || wet(b) {
                            pool.next.entry(from).or_default().push(to);
                            pool.open |= past;
                        }
                    }
                }
            }
            if let (Some(from), Some(to)) = (leaves, enters) {
                pool.next.entry(from).or_default().push(to);
            }
            let ring: Vec<[f64; 2]> = ring.into_iter().map(|c| self.corner(c, level)).collect();
            pool.area += area(&ring);
        });
        let mut lakes: Vec<Lake> = pools
            .into_values()
            .filter(|p| p.area > 0.0 && p.area >= f64::from(least))
            .map(|p| {
                let mut shores: Vec<(f64, Vec<[f64; 2]>)> = rings(p.next)
                    .into_iter()
                    .map(|ring| tidy(ring.into_iter().map(|c| self.corner(c, level)).collect()))
                    .map(|s| (area(&s), s))
                    .filter(|s| s.0 != 0.0)
                    .collect();
                shores.sort_by(|a, b| b.0.total_cmp(&a.0));
                Lake {
                    level: world(level),
                    shores: shores.into_iter().map(|s| s.1.into_iter().map(|p| p.map(|v| v as f32)).collect()).collect(),
                    depth: world(p.depth),
                    deepest: self.spot(p.deepest).map(|v| v as f32),
                    area: p.area as f32,
                    open: p.open,
                }
            })
            .collect();
        lakes.sort_by(|a, b| b.area.total_cmp(&a.area));
        lakes
    }

    /// Calls `visit` with each triangle's samples, counter-clockwise, and the
    /// cell past each of its sides; the side two triangles of one cell share
    /// has none.
    fn each_triangle(&self, mut visit: impl FnMut([u32; 3], [Option<[i64; 2]>; 3])) {
        let [w, h] = self.cells();
        for r in 0..h {
            for c in 0..w {
                if self.bare(c, r) {
                    continue;
                }
                let at = |c: usize, r: usize| self.sample_index(c, r) as u32;
                let (sw, se, ne, nw) = (at(c, r), at(c + 1, r), at(c + 1, r + 1), at(c, r + 1));
                let (x, y) = (c as i64, r as i64);
                visit([sw, se, ne], [Some([x, y - 1]), Some([x + 1, y]), None]);
                visit([sw, ne, nw], [None, Some([x, y + 1]), Some([x - 1, y])]);
            }
        }
    }

    fn spot(&self, sample: u32) -> [f64; 2] {
        let i = sample as usize;
        self.place(i % self.columns(), i / self.columns())
    }

    /// The world place of a shore's corner.
    fn corner(&self, (a, b): Corner, level: i32) -> [f64; 2] {
        let (p, q) = (self.spot(a), self.spot(b));
        if a == b {
            return p;
        }
        let (ha, hb) = (self.height_of(a), self.height_of(b));
        let t = f64::from(level - ha) / f64::from(hb - ha);
        [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]
    }
}

impl Lake {
    /// The shores with fewer corners, none of the left out ones further than
    /// `tolerance` from the line that takes their place: what the Water tool
    /// shows to drag.
    pub fn simple(&self, tolerance: f32) -> Vec<Vec<[f32; 2]>> {
        self.shores.iter().map(|s| simplify(s, f64::from(tolerance))).collect()
    }
}

fn root(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        let up = parent[parent[i as usize] as usize];
        parent[i as usize] = up;
        i = up;
    }
    i
}

/// Follows a pool's shore lines round into closed rings.
fn rings(mut next: BTreeMap<Corner, Vec<Corner>>) -> Vec<Vec<Corner>> {
    let mut out = Vec::new();
    while let Some((&start, _)) = next.first_key_value() {
        let mut ring = Vec::new();
        let mut at = start;
        loop {
            // As many lines leave a corner as reach it, so each is followed
            // once and the way round always ends where it began.
            let Some(ways) = next.get_mut(&at) else { break };
            let Some(to) = ways.pop() else { break };
            if ways.is_empty() {
                next.remove(&at);
            }
            ring.push(at);
            at = to;
            if at == start {
                break;
            }
        }
        out.push(ring);
    }
    out
}

/// A ring without its repeated corners and those on a straight run.
fn tidy(ring: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(ring.len());
    let straight = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| cross(sub(b, a), sub(c, b)).abs() < 1e-9;
    for p in ring {
        while out.len() >= 2 && straight(out[out.len() - 2], out[out.len() - 1], p) {
            out.pop();
        }
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    // Where the ring closes.
    while out.len() >= 3 && straight(out[out.len() - 2], out[out.len() - 1], out[0]) {
        out.pop();
    }
    while out.len() >= 3 && straight(out[out.len() - 1], out[0], out[1]) {
        out.remove(0);
    }
    out
}

fn simplify(ring: &[[f32; 2]], tolerance: f64) -> Vec<[f32; 2]> {
    let p: Vec<[f64; 2]> = ring.iter().map(|p| p.map(f64::from)).collect();
    let apart = |a: [f64; 2], b: [f64; 2]| {
        let d = sub(a, b);
        d[0] * d[0] + d[1] * d[1]
    };
    let n = p.len();
    if n < 4 {
        return ring.to_vec();
    }
    // Two ends to hang the rest between: the first corner and the furthest.
    let across = (0..n).max_by(|&a, &b| apart(p[0], p[a]).total_cmp(&apart(p[0], p[b]))).unwrap_or(0);
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[across] = true;
    let mut open = vec![(0, across), (across, n)];
    while let Some((a, b)) = open.pop() {
        let (from, to) = (p[a], p[b % n]);
        let len2 = apart(from, to);
        let off = |q: [f64; 2]| {
            let (ab, aq) = (sub(to, from), sub(q, from));
            let t = if len2 > 0.0 { ((ab[0] * aq[0] + ab[1] * aq[1]) / len2).max(0.0).min(1.0) } else { 0.0 };
            apart(q, [from[0] + ab[0] * t, from[1] + ab[1] * t])
        };
        let worst = (a + 1..b).map(|i| (off(p[i]), i)).max_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((_, i)) = worst.filter(|w| w.0 > tolerance * tolerance) {
            keep[i] = true;
            open.extend([(a, i), (i, b)]);
        }
    }
    ring.iter().zip(keep).filter(|k| k.1).map(|k| *k.0).collect()
}
