//! A body of water as triangles, with what a water material needs at each
//! corner.
//!
//! Level water begins as the few triangles that cover it. Each is halved
//! across its longest side until it is small for how near the shore is, with
//! the one on the other side of the cut, so no crack is left. The triangles
//! the ground wholly hides go, and the rest run on a little under the bank:
//! the shore that is seen is the ground's.

use std::collections::HashMap;

use ground_edit::Ground;
use ground_edit::outline::Outline;
use ground_edit::sheet::SIZE;
use serde::Serialize;

use crate::Result;
use crate::lay::{FAR, Laid, Note, Region, Vec2, off_sheet};
use crate::look::Look;
use crate::river::{Course, across, beside, calm};
use crate::{smooth, within};

/// The most triangles a body may be asked for.
pub const MOST_TRIANGLES: usize = 262_144;
/// How long the sides by the shore are, in world units, when there are
/// triangles enough.
const FINEST: f64 = 0.75;
/// How long they are far from it, on the map.
const WIDEST: f64 = 8.0;
/// Texture lengths a world unit, as the game's placed water has.
const UV: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Vertex {
    pub at: [f32; 3],
    /// World units of water under it; below 0 where the ground is above.
    pub depth: f32,
    /// World units to the shore; below 0 on land.
    pub shore: f32,
    /// How much of the look's waves it has: 0 by the shore, 1 in the open.
    pub waves: f32,
    /// How much of the look's foam lies there, 0 to 1.
    pub foam: f32,
    /// World units a second, along x and y.
    pub flow: [f32; 2],
    /// For a river, across it and against its run.
    pub uv: [f32; 2],
}

/// A surface. Its triangles go counter-clockwise seen from above.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Sheet {
    pub vertices: Vec<Vertex>,
    pub triangles: Vec<[u32; 3]>,
}

impl Laid {
    /// The surface it is drawn as, in no more than `most` triangles: with
    /// fewer, its shore is coarser.
    pub fn mesh(&self, ground: &Ground, look: &Look, most: usize) -> Result<Sheet> {
        within("triangles", most as f32, 64.0, MOST_TRIANGLES as f32)?;
        if self.notes == [Note::Dry] {
            return Ok(Sheet::default());
        }
        let place = |p: Vec2, z: f64, flow: Vec2, uv: Vec2| {
            let shore = self.shore(ground, p);
            let depth = ground.at_place(p.map(|v| v as f32)).map_or(self.deep, |g| z - f64::from(g.z));
            let waves = if shore > 0.0 { calm(depth, shore, f64::from(look.waves.height)) } else { 0.0 };
            let width = f64::from(look.foam.width);
            let foam = if width > 0.0 { 1.0 - smooth(shore / width) } else { 0.0 };
            Vertex {
                at: [p[0] as f32, p[1] as f32, z as f32],
                depth: depth as f32,
                shore: shore as f32,
                waves: waves as f32,
                foam: (foam * f64::from(look.foam.amount)) as f32,
                flow: flow.map(|v| v as f32),
                uv: uv.map(|v| v as f32),
            }
        };
        if let Region::River(course) = &self.region {
            return Ok(strip(course, most, place));
        }
        let z = self.z.map_or(0.0, f64::from);
        let (points, triangles) = self.begin(ground);
        // Past the map there is only the horizon to draw.
        let size = |p: Vec2, finest: f64| {
            (0.5 * self.shore(ground, p).abs()).min(WIDEST.max(off_sheet(ground, p))).max(finest)
        };
        let mut finest = FINEST;
        loop {
            let mut net = Net::new(points.clone(), &triangles);
            // Even one that is far too fine stops at a few times too many.
            let whole = net.refine(4 * most + triangles.len(), |p| size(p, finest));
            let kept = if whole { net.kept(|p| self.shore(ground, p)) } else { vec![] };
            // The first triangles are the fewest there can be.
            if (whole && kept.len() <= most) || finest > 1_024.0 {
                return Ok(used(&net.points, &kept, |p| place(p, z, self.flow, p.map(|v| v * UV))));
            }
            finest *= 2.0;
        }
    }

    /// The triangles level water begins as.
    fn begin(&self, ground: &Ground) -> (Vec<Vec2>, Vec<[u32; 3]>) {
        let o = ground.place(0, 0);
        match &self.region {
            Region::Outline(outline) => (outline.0.clone(), ears(outline)),
            Region::All { hi, past, .. } => {
                let lines = |a: usize| {
                    let n = ((hi[a] - o[a]) / SIZE).round() as usize;
                    let mut out: Vec<f64> = (0..=n).map(|k| o[a] + k as f64 * SIZE).collect();
                    if *past > 0.0 {
                        out.insert(0, o[a] - past);
                        out.push(hi[a] + past);
                    }
                    out
                };
                squares(&lines(0), &lines(1))
            }
            _ => {
                let from = ground.place(self.grid.first[0], self.grid.first[1]);
                let lines = |a: usize| {
                    let long = (self.grid.size[a] - 1) as f64 * ground_edit::sheet::CELL;
                    let n = (long / SIZE).ceil().max(1.0);
                    (0..=n as usize).map(|k| from[a] + long * k as f64 / n).collect::<Vec<_>>()
                };
                squares(&lines(0), &lines(1))
            }
        }
    }
}

fn squares(xs: &[f64], ys: &[f64]) -> (Vec<Vec2>, Vec<[u32; 3]>) {
    let w = xs.len();
    let points = ys.iter().flat_map(|&y| xs.iter().map(move |&x| [x, y])).collect();
    let cells = (0..ys.len() - 1).flat_map(|r| (0..w - 1).map(move |c| (r * w + c) as u32));
    let w = w as u32;
    (points, cells.flat_map(|i| [[i, i + 1, i + 1 + w], [i, i + 1 + w, i + w]]).collect())
}

fn cross(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// A counter-clockwise outline cut into triangles, one corner at a time.
fn ears(outline: &Outline) -> Vec<[u32; 3]> {
    let p = &outline.0;
    let mut left: Vec<usize> = (0..p.len()).collect();
    let mut out = Vec::with_capacity(p.len() - 2);
    while left.len() > 3 {
        let n = left.len();
        let ear = |k: &usize| {
            let [i, j, m] = [left[(k + n - 1) % n], left[*k], left[(k + 1) % n]];
            let clear = |&q: &usize| {
                let q = p[q];
                [i, j, m].iter().any(|&c| p[c] == q)
                    || cross(p[i], p[j], q) < 0.0
                    || cross(p[j], p[m], q) < 0.0
                    || cross(p[m], p[i], q) < 0.0
            };
            cross(p[i], p[j], p[m]) > 0.0 && left.iter().all(clear)
        };
        // An outline that does not cross itself always has one; a corner on
        // a straight run is no ear, and goes when nothing else is left.
        let k = (0..n).find(ear).unwrap_or(0);
        let three = [left[(k + n - 1) % n], left[k], left[(k + 1) % n]];
        if cross(p[three[0]], p[three[1]], p[three[2]]) > 0.0 {
            out.push(three.map(|i| i as u32));
        }
        left.remove(k);
    }
    if cross(p[left[0]], p[left[1]], p[left[2]]) > 0.0 {
        out.push([left[0], left[1], left[2]].map(|i| i as u32));
    }
    out
}

/// Triangles that share their corners, and what is on either side of a line.
struct Net {
    points: Vec<Vec2>,
    /// `None` for one that was halved.
    all: Vec<Option<[u32; 3]>>,
    sides: HashMap<(u32, u32), [Option<u32>; 2]>,
}

fn line(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

impl Net {
    fn new(points: Vec<Vec2>, triangles: &[[u32; 3]]) -> Net {
        let mut net = Net { points, all: Vec::new(), sides: HashMap::new() };
        for &t in triangles {
            net.add(t);
        }
        net
    }

    fn add(&mut self, t: [u32; 3]) -> u32 {
        let new = self.all.len() as u32;
        self.all.push(Some(t));
        for k in 0..3 {
            let two = self.sides.entry(line(t[k], t[(k + 1) % 3])).or_default();
            // Every line has two sides, so there is room for it.
            if let Some(free) = two.iter_mut().find(|s| s.is_none()) {
                *free = Some(new);
            }
        }
        new
    }

    fn away2(&self, (a, b): (u32, u32)) -> f64 {
        let (a, b) = (self.points[a as usize], self.points[b as usize]);
        (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
    }

    /// The longest side of a triangle. Of two as long, both triangles beside
    /// a line choose the same way.
    fn longest(&self, t: [u32; 3]) -> (u32, u32) {
        let mut best = line(t[0], t[1]);
        for s in [line(t[1], t[2]), line(t[2], t[0])] {
            let (a, b) = (self.away2(s), self.away2(best));
            if a > b || (a == b && s > best) {
                best = s;
            }
        }
        best
    }

    /// Halves triangles until each one's longest side is no more than `size`
    /// asks in its middle. `false` when there would be more than `most`.
    fn refine(&mut self, most: usize, size: impl Fn(Vec2) -> f64) -> bool {
        let mut open: Vec<u32> = (0..self.all.len() as u32).collect();
        let mut count = open.len();
        while let Some(i) = open.pop() {
            while let Some(t) = self.all[i as usize] {
                let long = self.away2(self.longest(t));
                if long <= size(self.middle(t)).powi(2) {
                    break;
                }
                // Walk over longest sides until two triangles share theirs:
                // each is longer than the last, so the walk ends.
                let mut at = (i, t);
                let side = loop {
                    let side = self.longest(at.1);
                    let next = self.sides[&side].iter().flatten().find(|&&n| n != at.0).copied();
                    match next.and_then(|n| Some((n, self.all[n as usize]?))) {
                        Some(n) if self.longest(n.1) != side => at = n,
                        _ => break side,
                    }
                };
                let new = self.halve(side);
                count += new.len() / 2;
                open.extend(new);
                if count > most {
                    return false;
                }
            }
        }
        true
    }

    /// Cuts the triangles on both sides of a line across its middle.
    fn halve(&mut self, side: (u32, u32)) -> Vec<u32> {
        let m = self.points.len() as u32;
        let (a, b) = (self.points[side.0 as usize], self.points[side.1 as usize]);
        self.points.push([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
        let mut new = Vec::with_capacity(4);
        for i in self.sides.remove(&side).into_iter().flatten().flatten() {
            let Some(t) = self.all[i as usize].take() else { continue };
            for k in 0..3 {
                if let Some(two) = self.sides.get_mut(&line(t[k], t[(k + 1) % 3])) {
                    two.iter_mut().filter(|s| **s == Some(i)).for_each(|s| *s = None);
                }
            }
            // Turned so the cut side comes first.
            let k = (0..3).find(|&k| line(t[k], t[(k + 1) % 3]) == side).unwrap_or(0);
            let [p, q, r] = [t[k], t[(k + 1) % 3], t[(k + 2) % 3]];
            new.push(self.add([p, m, r]));
            new.push(self.add([m, q, r]));
        }
        new
    }

    fn middle(&self, t: [u32; 3]) -> Vec2 {
        let [a, b, c] = t.map(|i| self.points[i as usize]);
        [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0]
    }

    /// Those with water in them, or by the water: nearer to it than they are
    /// long.
    fn kept(&self, shore: impl Fn(Vec2) -> f64) -> Vec<[u32; 3]> {
        let known: Vec<f64> = self.points.iter().map(|&p| shore(p)).collect();
        let there = |t: &[u32; 3]| {
            let near = t.iter().map(|&i| known[i as usize]).fold(f64::NEG_INFINITY, f64::max);
            near >= -self.away2(self.longest(*t)).sqrt()
        };
        self.all.iter().flatten().filter(|t| there(t)).copied().collect()
    }
}

/// The triangles, and only the corners they have.
fn used(points: &[Vec2], triangles: &[[u32; 3]], vertex: impl Fn(Vec2) -> Vertex) -> Sheet {
    let mut names = vec![u32::MAX; points.len()];
    let mut out = Sheet::default();
    for t in triangles {
        let t = t.map(|i| {
            let name = &mut names[i as usize];
            if *name == u32::MAX {
                *name = out.vertices.len() as u32;
                out.vertices.push(vertex(points[i as usize]));
            }
            *name
        });
        out.triangles.push(t);
    }
    out
}

/// A river as a strip, some corners across at every station.
fn strip(course: &Course, most: usize, vertex: impl Fn(Vec2, f64, Vec2, Vec2) -> Vertex) -> Sheet {
    let all = &course.stations;
    if all.len() < 2 {
        return Sheet::default();
    }
    let widest = all.iter().map(|s| s.half).fold(0.0, f64::max);
    let mut wide = ((2.0 * widest / FINEST).ceil() as usize).max(4).min(24);
    let mut every = 1;
    while wide > 4 && 2 * wide * all.len() > most {
        wide /= 2;
    }
    let rows = |every: usize| (all.len() - 1).div_ceil(every) + 1;
    while 2 * wide * (rows(every) - 1) > most && every < all.len() {
        every *= 2;
    }
    let mut out = Sheet::default();
    let across_all = wide + 1;
    for k in 0..rows(every) {
        let s = &all[(k * every).min(all.len() - 1)];
        for j in 0..across_all {
            let t = 2.0 * j as f64 / wide as f64 - 1.0;
            let left = beside(s, t);
            let p = [s.at[0] - s.ahead[1] * left, s.at[1] + s.ahead[0] * left];
            let flow = s.ahead.map(|v| v * s.speed * across(t));
            out.vertices.push(vertex(p, s.z, flow, [left * UV, -s.run * UV]));
        }
    }
    let dry = |i: usize| out.vertices[i].shore < -1.0 && out.vertices[i].shore > -FAR / 2.0;
    for k in 0..rows(every) - 1 {
        for j in 0..wide {
            // From the right bank to the left, and the next row further on.
            let i = k * across_all + j;
            let (a, b, c, d) = (i, i + across_all, i + across_all + 1, i + 1);
            if ![a, b, c, d].into_iter().all(dry) {
                out.triangles.extend([[a, b, c], [a, c, d]].map(|t| t.map(|v| v as u32)));
            }
        }
    }
    out
}
