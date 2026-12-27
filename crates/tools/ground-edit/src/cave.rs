//! Caves: a tunnel or a chamber under the ground, from an opening inwards
//! (docs/apps/studio/ground.md, "Caves").
//!
//! A cave is a path along the middle of its floor. Rings of rock stand along
//! it, a step apart, and bands between them are its floor, walls and roof.
//! Where the ground is too thin for a roof the walls go up to it instead: that
//! stretch is a mouth, and its rim is a [`Join`], so the ground meets it
//! corner for corner as it does a mesh piece. One rule makes the mouth in a
//! hillside, the way down from a field, and the way out at the far end.
//!
//! What is dug is worked out when the op is done and kept: later strokes move
//! the ground up to a rim, not the rim. [`Ground::thin_roofs`] says where they
//! came too near a roof.

use std::sync::Arc;

use forge_shapes::noise::{hash, unit};
use serde::{Deserialize, Serialize};

use crate::join::{self, Join};
use crate::look::Kind;
use crate::outline::cross;
use crate::sheet::{Draft, Ground};
use crate::{Result, bad, within};

mod over;
mod plan;
pub(crate) use over::mirrored;
pub use over::partner;
pub use plan::Plan;

/// The ground over a roof, at the least, in world units.
pub const LID: f64 = 0.5;
/// How wide, how high and how large a chamber may be, in world units.
pub const WIDTHS: [f32; 2] = [1.0, 24.0];
pub const HEIGHTS: [f32; 2] = [0.8, 16.0];
pub const MAX_ROOM: f32 = 32.0;
/// How uneven its rock may be, in world units.
pub const MAX_ROUGH: f32 = 0.6;
const MAX_POINTS: usize = 64;
/// How long a cave may be: its collision is the level's, which has an end.
const LONGEST: f64 = 400.0;
/// How far an open end's floor may be under the ground or over it.
const STEP: f64 = 0.75;
/// What the names of the mouths' [`Join`]s start with, and no one else's.
const MOUTH: &str = "cave/";

/// A tunnel or a chamber.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cave {
    /// Digging again under the same name digs it anew.
    pub id: String,
    /// The middle of its floor, from its opening inwards. It goes through
    /// every point and bends evenly between them.
    pub path: Vec<[f32; 3]>,
    /// The width of its floor, and how high its roof is, in world units.
    pub width: f32,
    pub height: f32,
    /// How far the walls of the chamber at its far end are from the last
    /// point; at 0 it ends as it goes.
    #[serde(default)]
    pub room: f32,
    /// How far the rock stands out or back, in world units.
    #[serde(default)]
    pub rough: f32,
    #[serde(default)]
    pub seed: u32,
}

/// A corner of a face: where it is, its normal, and how far along and round
/// the cave it is, in world units, for a picture that repeats.
pub type Corner = ([f32; 3], [f32; 3], [f32; 2]);

/// A cave's floor, walls and roof. Every face looks into it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lining {
    pub faces: Vec<[Corner; 3]>,
    /// Places the ground has to stay above, for each closed ring.
    roof: Vec<[f32; 3]>,
    /// The middle of each ring's floor, how far its walls are, how high its
    /// roof is, and whether it has one.
    rings: Vec<Ring>,
}

/// One ring of a cave, for whoever draws its shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub at: [f32; 3],
    /// The unit way it goes on, seen from above.
    pub way: [f32; 2],
    pub half: f32,
    pub high: f32,
    pub roofed: bool,
}

/// A cave as it is in the ground.
#[derive(Clone, Debug, PartialEq)]
pub struct Dug {
    pub cave: Cave,
    pub lining: Arc<Lining>,
}

impl Dug {
    /// Whether the join `id` is one of its mouths.
    pub fn owns(&self, id: &str) -> bool {
        id.starts_with(&mouths_of(&self.cave.id))
    }
}

impl Lining {
    pub fn rings(&self) -> &[Ring] {
        &self.rings
    }

    /// The ring whose walls are round `at`, seen from above, the nearest of
    /// them.
    fn ring_at(&self, at: [f64; 2]) -> Option<&Ring> {
        let far = |r: &&Ring| long([at[0] - f64::from(r.at[0]), at[1] - f64::from(r.at[1])]);
        self.rings.iter().filter(|r| far(r) <= f64::from(r.half)).min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Where it is open to the sky: each mouth's first and last ring.
    pub fn mouths(&self) -> Vec<[usize; 2]> {
        runs(&self.rings.iter().map(|r| !r.roofed).collect::<Vec<_>>())
    }
}

/// The runs of `true`, each its first and last.
fn runs(on: &[bool]) -> Vec<[usize; 2]> {
    let mut out: Vec<[usize; 2]> = Vec::new();
    for (i, _) in on.iter().enumerate().filter(|(_, on)| **on) {
        match out.last_mut() {
            Some(run) if run[1] + 1 == i => run[1] = i,
            _ => out.push([i, i]),
        }
    }
    out
}

/// Whether `id` is the join of a cave's mouth.
pub fn is_mouth(id: &str) -> bool {
    id.starts_with(MOUTH)
}

fn mouths_of(id: &str) -> String {
    format!("{MOUTH}{id}/")
}

/// A ring's place before it has corners.
#[derive(Clone, Copy)]
struct Station {
    at: [f64; 3],
    way: [f64; 2],
    half: f64,
    high: f64,
}

/// The corners of a ring's walls and roof: up the left, over and down the
/// right, looking along the cave. How far across, as shares of half its width,
/// and how far up, as shares of its height.
const ACROSS: [f64; 5] = [1.0, 1.04, 1.07, 0.72, 0.27];
const UP: [f64; 5] = [0.0, 0.34, 0.68, 0.91, 1.0];
pub const WALL: usize = 10;
/// The first and last corner of the roof: the tops of the walls.
const ROOF: [usize; 2] = [2, 7];

type P3 = [f64; 3];

fn bits(p: P3) -> [f32; 3] {
    p.map(|v| v as f32)
}

fn long(v: [f64; 2]) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn way_to(a: P3, b: P3) -> Option<[f64; 2]> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l = long(d);
    (l > 1e-6).then(|| d.map(|v| v / l))
}

fn place(p: P3) -> String {
    format!("({:.1}, {:.1})", p[0], p[1])
}

/// Points a step apart along the curve through `points`.
fn along(points: &[P3], step: f64) -> Vec<P3> {
    let n = points.len();
    let far = |i: usize| long([points[i + 1][0] - points[i][0], points[i + 1][1] - points[i][1]]).max(1e-6);
    // How fast it goes through each point, for each unit of the way.
    let speed: Vec<P3> = (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(n - 1));
            let over: f64 = (a..b).map(far).sum();
            [0, 1, 2].map(|k| (points[b][k] - points[a][k]) / over)
        })
        .collect();
    let mut fine = vec![points[0]];
    for i in 0..n - 1 {
        let l = far(i);
        let parts = (l / 0.25).ceil().max(1.0);
        for s in 1..=parts as usize {
            let t = s as f64 / parts;
            let (u, w) = (t * t, t * t * t);
            fine.push([0, 1, 2].map(|k| {
                let (p, q) = (points[i][k], points[i + 1][k]);
                (2.0 * w - 3.0 * u + 1.0) * p + (w - 2.0 * u + t) * l * speed[i][k] + (3.0 * u - 2.0 * w) * q
                    + (w - u) * l * speed[i + 1][k]
            }));
        }
    }
    let gone: Vec<f64> = std::iter::once(0.0)
        .chain(fine.windows(2).scan(0.0, |sum, w| {
            *sum += long([w[1][0] - w[0][0], w[1][1] - w[0][1]]);
            Some(*sum)
        }))
        .collect();
    let whole = gone[gone.len() - 1];
    let parts = (whole / step).round().max(2.0) as usize;
    let mut at = 0;
    let mut out: Vec<P3> = (0..parts)
        .map(|k| {
            let to = whole * k as f64 / parts as f64;
            while at + 2 < gone.len() && gone[at + 1] < to {
                at += 1;
            }
            let t = ((to - gone[at]) / (gone[at + 1] - gone[at]).max(1e-9)).max(0.0).min(1.0);
            [0, 1, 2].map(|k| fine[at][k] + (fine[at + 1][k] - fine[at][k]) * t)
        })
        .collect();
    out.push(points[n - 1]);
    out
}

impl Cave {
    /// How far apart its rings are.
    fn step(&self) -> f64 {
        (f64::from(self.width) * 0.4).max(0.75).min(2.0)
    }

    fn check(&self) -> Result<()> {
        if self.id.is_empty() || self.id.contains('/') {
            return Err(bad("cave", "it needs a name, with no / in it"));
        }
        within("cave width", self.width, WIDTHS[0], WIDTHS[1])?;
        within("cave height", self.height, HEIGHTS[0], HEIGHTS[1])?;
        within("cave room", self.room, 0.0, MAX_ROOM)?;
        within("cave rough", self.rough, 0.0, MAX_ROUGH)?;
        if !(2..=MAX_POINTS).contains(&self.path.len()) {
            return Err(bad("cave", format!("a path of {} points; it takes 2 to {MAX_POINTS}", self.path.len())));
        }
        if self.path.iter().flatten().any(|v| !(v.abs() <= 200_000.0)) {
            return Err(bad("cave", "a point is not on any map"));
        }
        if self.room > 0.0 && self.room <= self.width / 2.0 {
            return Err(bad("cave", format!("a chamber {} across is no wider than the way to it", 2.0 * self.room)));
        }
        Ok(())
    }

    /// Where its rings stand.
    fn stations(&self) -> Result<Vec<Station>> {
        self.check()?;
        let points: Vec<P3> = self.path.iter().map(|p| p.map(f64::from)).collect();
        if let Some(w) = points.windows(2).find(|w| way_to(w[0], w[1]).is_none()) {
            return Err(bad("cave", format!("two points of its path are in one place, {}", place(w[0]))));
        }
        let whole: f64 = points.windows(2).map(|w| long([w[1][0] - w[0][0], w[1][1] - w[0][1]])).sum();
        if whole > LONGEST {
            return Err(bad("cave", format!("it is {whole:.0} units long, and may be {LONGEST:.0}")));
        }
        let (half, high, room) = (f64::from(self.width) / 2.0, f64::from(self.height), f64::from(self.room));
        let step = self.step();
        let spots = along(&points, step);
        let ways = |spots: &[P3]| -> Vec<[f64; 2]> {
            let last = spots.len() - 1;
            (0..=last).map(|i| way_to(spots[i.saturating_sub(1)], spots[(i + 1).min(last)]).unwrap_or([1.0, 0.0])).collect()
        };
        let mut out: Vec<Station> =
            spots.iter().zip(ways(&spots)).map(|(&at, way)| Station { at, way, half, high }).collect();
        if room > 0.0 {
            // Straight through the chamber, from where its wall is met.
            let end = spots[spots.len() - 1];
            let from = |p: &P3| long([p[0] - end[0], p[1] - end[1]]);
            let met = spots.iter().rposition(|p| from(p) >= room).filter(|&i| i > 0);
            let met = met.ok_or_else(|| bad("cave", "its chamber reaches its opening: drag it further in"))?;
            out.truncate(met + 1);
            let (gate, far) = (spots[met], from(&spots[met]));
            let way = way_to(gate, end).unwrap_or(out[met].way);
            let on = far + room * 0.96;
            let parts = (on / step).ceil().max(3.0);
            for k in 1..=parts as usize {
                let s = on * k as f64 / parts;
                let off = s - far;
                let wide = (room * room - off * off).max(0.0).sqrt();
                let half = if off < 0.0 { wide.max(half) } else { wide };
                let z = gate[2] + (end[2] - gate[2]) * (s / far).min(1.0);
                let high = high + (half - f64::from(self.width) / 2.0).max(0.0) * 0.5;
                out.push(Station { at: [gate[0] + way[0] * s, gate[1] + way[1] * s, z], way, half, high });
            }
        }
        // Rings that cross on the inside of a bend would turn the rock over.
        for w in out.windows(2) {
            for side in [-1.0, 1.0] {
                let edge = |s: &Station| {
                    let far = side * s.half * 1.25;
                    [s.at[0] + s.way[1] * far, s.at[1] - s.way[0] * far]
                };
                let (a, b) = (edge(&w[0]), edge(&w[1]));
                let on = |way: [f64; 2]| (b[0] - a[0]) * way[0] + (b[1] - a[1]) * way[1];
                if on(w[0].way) < 0.05 || on(w[1].way) < 0.05 {
                    return Err(bad("cave", format!("it bends too tightly for its width at {}", place(w[0].at))));
                }
            }
        }
        for (i, a) in out.iter().enumerate() {
            for (j, b) in out.iter().enumerate().skip(i + 1) {
                let apart = a.half + b.half + 0.5;
                if (j - i) as f64 * step > 2.0 * apart + 2.0 && meets(a, b, apart) {
                    return Err(bad("cave", format!("it runs into itself at {}", place(a.at))));
                }
            }
        }
        Ok(out)
    }

    /// Digs it in `ground`: its rock, and the rim of each of its mouths.
    fn dig(&self, ground: &Ground) -> Result<(Vec<Join>, Lining)> {
        let stations = self.stations()?;
        let n = stations.len();
        let rough = f64::from(self.rough);
        let chance = |i: usize, k: usize, what: i32| f64::from(unit(hash(self.seed, i as i32, k as i32, what)));
        // Each ring's corners over its middle: across, and up.
        let shape = |i: usize| -> [[f64; 2]; WALL] {
            let s = &stations[i];
            let amp = rough.min(s.half * 0.3).min(s.high * 0.3);
            let mut out = [[0.0; 2]; WALL];
            for (k, corner) in out.iter_mut().enumerate() {
                let (side, m) = if k < 5 { (-1.0, k) } else { (1.0, WALL - 1 - k) };
                let across = s.half * ACROSS[m]
                    + match m {
                        0 => 0.0,
                        1 => amp * 0.5 * chance(i, k, 0),
                        2 => amp * (0.5 + 0.5 * chance(i, k, 0)),
                        _ => amp * 0.4 * (chance(i, k, 0) - 0.5),
                    };
                let up = s.high * UP[m]
                    + match m {
                        0 => 0.0,
                        1 | 2 => amp * 0.5 * (chance(i, k, 1) - 0.5),
                        _ => amp * chance(i, k, 1),
                    };
                *corner = [side * across, up];
            }
            out
        };
        let shapes: Vec<_> = (0..n).map(shape).collect();
        let over = |p: [f64; 2]| {
            let z = ground.blend_at(p).ok_or_else(|| bad("cave", "it leaves the ground"))?;
            Ok::<f64, crate::Error>(z / crate::sheet::Z_UNITS)
        };
        let spot = |i: usize, across: f64, bow: f64| {
            let s = &stations[i];
            [s.at[0] + s.way[1] * across + s.way[0] * bow, s.at[1] - s.way[0] * across + s.way[1] * bow]
        };
        // It has a roof where the ground is thick enough over all of it.
        let mut roofed = vec![false; n];
        for (i, roofed) in roofed.iter_mut().enumerate() {
            let mut least = f64::INFINITY;
            for k in ROOF[0]..=ROOF[1] {
                let [across, up] = shapes[i][k];
                least = least.min(over(spot(i, across, 0.0))? - stations[i].at[2] - up);
            }
            *roofed = least >= LID;
        }
        for [a, b] in runs(&roofed) {
            // Too short to be told from the mouths beside it.
            if b - a < 2 {
                roofed[a..=b].fill(false);
            }
        }
        if !roofed.contains(&true) {
            return Err(bad("cave", "it has no roof anywhere: take it deeper, or further in"));
        }
        let open: Vec<bool> = roofed.iter().map(|r| !r).collect();
        let mouths = runs(&open);
        if mouths.is_empty() {
            return Err(bad("cave", "it has no opening: start it where its floor meets the ground"));
        }
        for &[a, b] in &mouths {
            for i in a..=b {
                let s = &stations[i];
                let up = over([s.at[0], s.at[1]])? - s.at[2];
                let end = (i == 0 || i == n - 1).then_some(if i == 0 { "opening" } else { "far end" });
                if up < -STEP {
                    return Err(bad("cave", format!("the ground is {:.1} under its floor at {}", -up, place(s.at))));
                }
                if let Some(end) = end.filter(|_| up > STEP) {
                    return Err(bad("cave", format!("the floor of its {end} is {up:.1} under open ground: start it on the ground, or take it deeper")));
                }
            }
        }

        // The rings, now that each knows whether it is at the edge of a mouth:
        // those bow out of it, so no rim runs dead straight.
        let mut rock = Rock::default();
        let mut feet: Vec<Foot> = Vec::with_capacity(n);
        let mut gone = 0.0;
        for i in 0..n {
            let s = &stations[i];
            if i > 0 {
                let p = &stations[i - 1].at;
                gone += long([s.at[0] - p[0], s.at[1] - p[1]]);
            }
            let first = if open[i] { i == 0 } else { i + 1 < n && open[i + 1] };
            let last = if open[i] { i == n - 1 } else { i > 0 && open[i - 1] };
            let bow = 0.15 * s.half.min(3.0) * if first { -1.0 } else if last { 1.0 } else { 0.0 };
            let bowed = |across: f64| {
                let edge = shapes[i][if across < 0.0 { ROOF[0] } else { ROOF[1] }][0];
                let part = across / edge;
                bow * (1.0 - part * part).max(0.0)
            };
            let end = open[i] && (i == 0 || i == n - 1);
            let mut wall = [0; WALL];
            let mut tops = [0; WALL];
            let mut round = 0.0;
            let mut before: Option<P3> = None;
            for k in 0..WALL {
                let [across, up] = shapes[i][k];
                let xy = spot(i, across, bowed(across));
                let edge = shapes[i][if k < 5 { ROOF[0] } else { ROOF[1] }][0];
                let sky = over(spot(i, edge, bowed(edge)))? - s.at[2];
                let sky = if end { 0.0 } else { sky.max(0.0) };
                let up = if open[i] { up.min(sky) } else { up };
                let p = [xy[0], xy[1], s.at[2] + up];
                if let Some(b) = before {
                    let d = [p[0] - b[0], p[1] - b[1], p[2] - b[2]];
                    round += (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                }
                before = Some(p);
                wall[k] = rock.corner(p, [gone, round]);
                if k < ROOF[0] || k > ROOF[1] {
                    continue;
                }
                // The ground over it: a rim where there is no roof.
                let z = if open[i] { s.at[2] + sky } else { over(xy)?.max(p[2] + 0.1) };
                tops[k] = rock.corner([p[0], p[1], z], [gone, if k == ROOF[0] { round + z - p[2] } else { round - z + p[2] }]);
                if !open[i] {
                    rock.lining.roof.push(bits(p));
                }
            }
            let floor = [shapes[i][0][0], 0.0, shapes[i][WALL - 1][0]].map(|across| {
                let xy = spot(i, across, bowed(across));
                rock.corner([xy[0], xy[1], s.at[2]], [gone, across])
            });
            feet.push(Foot { wall, tops, floor });
            rock.lining.rings.push(Ring {
                at: bits(s.at),
                way: s.way.map(|v| v as f32),
                half: s.half as f32,
                high: s.high as f32,
                roofed: roofed[i],
            });
        }
        for i in 0..n - 1 {
            let (a, b) = (&feet[i], &feet[i + 1]);
            let sky = open[i] || open[i + 1];
            for k in 0..WALL - 1 {
                if !sky || k < ROOF[0] || k >= ROOF[1] {
                    rock.band([a.wall[k], a.wall[k + 1]], [b.wall[k], b.wall[k + 1]]);
                }
            }
            if sky {
                rock.band([a.wall[ROOF[0]], a.tops[ROOF[0]]], [b.wall[ROOF[0]], b.tops[ROOF[0]]]);
                rock.band([a.tops[ROOF[1]], a.wall[ROOF[1]]], [b.tops[ROOF[1]], b.wall[ROOF[1]]]);
            }
            rock.band([a.floor[2], a.floor[1]], [b.floor[2], b.floor[1]]);
            rock.band([a.floor[1], a.floor[0]], [b.floor[1], b.floor[0]]);
        }
        // The rock over a mouth, where the roof begins.
        for &[a, b] in &mouths {
            for (i, on) in [(a.checked_sub(1), true), ((b + 1 < n).then_some(b + 1), false)] {
                let Some(i) = i else { continue };
                let s = &stations[i];
                // Its own corners: it meets the walls and the roof at an edge.
                let face = |rock: &mut Rock, v: usize| {
                    let p = rock.corners[v].0;
                    let across = (p[0] - s.at[0]) * s.way[1] - (p[1] - s.at[1]) * s.way[0];
                    rock.corner(p, [across, p[2]])
                };
                let low: Vec<usize> = (ROOF[0]..=ROOF[1]).map(|k| face(&mut rock, feet[i].wall[k])).collect();
                let high: Vec<usize> = (ROOF[0]..=ROOF[1]).map(|k| face(&mut rock, feet[i].tops[k])).collect();
                for k in 0..low.len() - 1 {
                    // It looks into the mouth: on along the cave from the
                    // mouth's near side, back along it from the far one.
                    if on {
                        rock.band([low[k], low[k + 1]], [high[k], high[k + 1]]);
                    } else {
                        rock.band([high[k], high[k + 1]], [low[k], low[k + 1]]);
                    }
                }
            }
        }
        // The rock at an end with no opening.
        for (i, on) in [(0, -1.0), (n - 1, 1.0)] {
            if open[i] {
                continue;
            }
            let (s, foot) = (&stations[i], &feet[i]);
            let push = on * (s.half * 0.4).min(0.35 * f64::from(self.width));
            let tip = [s.at[0] + s.way[0] * push, s.at[1] + s.way[1] * push, s.at[2] + 0.45 * s.high];
            let tip = rock.corner(tip, [gone * f64::from(u8::from(on > 0.0)) + push, s.half + s.high]);
            let floor = foot.floor.map(|v| {
                let (p, uv) = rock.corners[v];
                rock.corner(p, uv)
            });
            let edges = foot.wall.windows(2).map(|w| [w[0], w[1]]);
            for [p, q] in edges.chain([[floor[2], floor[1]], [floor[1], floor[0]]]) {
                rock.face(if on > 0.0 { [p, tip, q] } else { [p, q, tip] });
            }
        }

        let rim = |[a, b]: [usize; 2]| -> Vec<[f32; 3]> {
            let at = |v: usize| bits(rock.corners[v].0);
            let (first, last) = (a.saturating_sub(1), (b + 1).min(n - 1));
            // Up the left, across the far end, down the right and back.
            let across = |i: usize| -> Vec<usize> {
                let f = &feet[i];
                match open[i] {
                    true => vec![f.wall[1], f.floor[0], f.floor[1], f.floor[2], f.wall[WALL - 2]],
                    false => f.tops[ROOF[0] + 1..ROOF[1]].to_vec(),
                }
            };
            let left = (first..=last).map(|i| feet[i].tops[ROOF[0]]);
            let right = (first..=last).rev().map(|i| feet[i].tops[ROOF[1]]);
            let corners = left.chain(across(last)).chain(right).chain(across(first).into_iter().rev());
            corners.map(at).collect()
        };
        let named = mouths_of(&self.id);
        let joins = mouths.iter().enumerate().map(|(k, m)| Join { id: format!("{named}{k}"), outline: rim(*m), blend: 0.0 });
        let joins = joins.collect();
        Ok((joins, rock.lined()))
    }

    /// The ground with this cave in it.
    pub(crate) fn draft(&self, base: &Ground) -> Result<Draft> {
        let (mouths, lining) = self.dig(base)?;
        for other in base.caves().iter().filter(|c| c.cave.id != self.id) {
            let theirs = other.lining.rings();
            let hit = lining.rings().iter().find(|a| theirs.iter().any(|b| meets(&a.station(), &b.station(), f64::from(a.half + b.half) + 0.5)));
            if let Some(a) = hit {
                return Err(bad("cave", format!("it runs into the cave \"{}\" at ({:.1}, {:.1})", other.cave.id, a.at[0], a.at[1])));
            }
        }
        let named = mouths_of(&self.id);
        let mut joins: Vec<Join> = base.joins().iter().filter(|j| !j.id.starts_with(&named)).cloned().collect();
        for mouth in mouths {
            join::meets(base, &joins, &mouth)?;
            joins.push(mouth);
        }
        let mut caves: Vec<Dug> = base.caves().iter().filter(|c| c.cave.id != self.id).cloned().collect();
        caves.push(Dug { cave: self.clone(), lining: Arc::new(lining) });
        Ok(Draft { joins: Some(joins), caves: Some(caves), ..Draft::default() })
    }
}

/// The ground with cave `id` filled in.
pub(crate) fn fill_in(base: &Ground, id: &str) -> Result<Draft> {
    let caves: Vec<Dug> = base.caves().iter().filter(|c| c.cave.id != id).cloned().collect();
    if caves.len() == base.caves().len() {
        return Err(bad("cave", format!("there is no cave \"{id}\"")));
    }
    let named = mouths_of(id);
    let joins = base.joins().iter().filter(|j| !j.id.starts_with(&named)).cloned().collect();
    Ok(Draft { joins: Some(joins), caves: Some(caves), ..Draft::default() })
}

/// Whether two rings `apart` or nearer are at one height.
fn meets(a: &Station, b: &Station, apart: f64) -> bool {
    let near = long([a.at[0] - b.at[0], a.at[1] - b.at[1]]) < apart;
    near && a.at[2] - LID < b.at[2] + b.high && b.at[2] - LID < a.at[2] + a.high
}

impl Ring {
    /// Its walls and roof as a line, up the left, over and down the right,
    /// before the rock is made uneven.
    pub fn arch(&self) -> [[f32; 3]; WALL] {
        std::array::from_fn(|k| {
            let (side, m) = if k < 5 { (-1.0, k) } else { (1.0, WALL - 1 - k) };
            let (across, up) = (side * self.half * ACROSS[m] as f32, self.high * UP[m] as f32);
            [self.at[0] + self.way[1] * across, self.at[1] - self.way[0] * across, self.at[2] + up]
        })
    }

    fn station(&self) -> Station {
        Station {
            at: self.at.map(f64::from),
            way: self.way.map(f64::from),
            half: f64::from(self.half),
            high: f64::from(self.high),
        }
    }
}

/// The corners of a ring among the rock's.
struct Foot {
    wall: [usize; WALL],
    /// The ground over the walls' tops and the roof; the others are none.
    tops: [usize; WALL],
    /// Left, middle and right.
    floor: [usize; 3],
}

/// Rock being cut: corners that faces share take one normal from them all.
#[derive(Default)]
struct Rock {
    corners: Vec<(P3, [f64; 2])>,
    faces: Vec<[usize; 3]>,
    lining: Lining,
}

impl Rock {
    fn corner(&mut self, p: P3, uv: [f64; 2]) -> usize {
        self.corners.push((p, uv));
        self.corners.len() - 1
    }

    /// The two faces between an edge and the next ring's, which look to the
    /// right of the way from the first to the second, seen with the edge up.
    fn band(&mut self, [p, q]: [usize; 2], [p2, q2]: [usize; 2]) {
        self.face([p, p2, q2]);
        self.face([p, q2, q]);
    }

    /// A face, unless two of its corners are one place.
    fn face(&mut self, t: [usize; 3]) {
        let at = t.map(|v| bits(self.corners[v].0));
        if at[0] != at[1] && at[1] != at[2] && at[2] != at[0] {
            self.faces.push(t);
        }
    }

    fn lined(self) -> Lining {
        let mut normals = vec![[0.0f64; 3]; self.corners.len()];
        for t in &self.faces {
            let [a, b, c] = t.map(|v| self.corners[v].0);
            let (u, v) = ([0, 1, 2].map(|k| b[k] - a[k]), [0, 1, 2].map(|k| c[k] - a[k]));
            let face = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], cross([u[0], u[1]], [v[0], v[1]])];
            for &i in t {
                for k in 0..3 {
                    normals[i][k] += face[k];
                }
            }
        }
        let corner = |v: usize| -> Corner {
            let (p, uv) = self.corners[v];
            let n = normals[v];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
            (bits(p), n.map(|x| (x / len) as f32), uv.map(|x| x as f32))
        };
        let faces = self.faces.iter().map(|t| t.map(corner)).collect();
        Lining { faces, ..self.lining }
    }
}

impl Ground {
    /// Whether the ground at `p` is over a cave: what remakes whole areas
    /// leaves it alone.
    pub(crate) fn over_cave(&self) -> impl Fn([f64; 2]) -> bool + '_ {
        let reach = |r: &Ring| f64::from(r.half) + 2.0;
        let boxes: Vec<_> = self
            .caves()
            .iter()
            .map(|c| {
                let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
                for r in c.lining.rings() {
                    for k in 0..2 {
                        lo[k] = lo[k].min(f64::from(r.at[k]) - reach(r));
                        hi[k] = hi[k].max(f64::from(r.at[k]) + reach(r));
                    }
                }
                (lo, hi, c.lining.rings())
            })
            .collect();
        move |p| {
            boxes.iter().any(|(lo, hi, rings)| {
                (0..2).all(|k| p[k] >= lo[k] && p[k] <= hi[k])
                    && rings.iter().any(|r| long([p[0] - f64::from(r.at[0]), p[1] - f64::from(r.at[1])]) < reach(r))
            })
        }
    }

    /// The caves whose roof the ground no longer covers, each with the place
    /// it is worst: strokes since it was dug came down to it.
    pub fn thin_roofs(&self) -> Vec<(&str, [f32; 3])> {
        let over = |p: &[f32; 3]| {
            let z = self.blend_at([f64::from(p[0]), f64::from(p[1])]).unwrap_or(f64::NEG_INFINITY);
            z / crate::sheet::Z_UNITS - f64::from(p[2])
        };
        let mut out = Vec::new();
        for c in self.caves() {
            let worst = c.lining.roof.iter().min_by(|a, b| over(a).total_cmp(&over(b)));
            out.extend(worst.filter(|p| over(p) < 0.1).map(|p| (c.cave.id.as_str(), *p)));
        }
        out
    }

    /// The material the caves' rock is, by its place in the paint: the
    /// ground's own rock, or what it is most round the first opening when it
    /// has none.
    pub fn rock(&self) -> usize {
        let rock = |name: &str| crate::materials::source(name).map(|s| s.kind).or_else(|| Kind::of(name)) == Some(Kind::Rock);
        let own = self.paint().materials.iter().position(|m| rock(&m.name));
        let opening = || self.caves().first().and_then(|c| c.cave.path.first()).and_then(|p| self.material_at([p[0], p[1]]));
        own.or_else(opening).unwrap_or(0)
    }

    /// The cave there is at `at`, seen from above.
    pub fn cave_at(&self, at: [f32; 2]) -> Option<&Dug> {
        let at = at.map(f64::from);
        self.caves().iter().find(|c| c.lining.ring_at(at).is_some())
    }
}
