//! Where snow ridges stand: one great ridge near the middle with a summit and
//! a pass, arms that join it, spurs down from them all, and smaller ridges
//! apart from it, no two alike.

use forge_shapes::noise::{hash, unit};

use crate::field::smooth;
use crate::stamp::turned;

/// A place on a crest.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    /// From the middle of the area.
    pub at: [f64; 2],
    /// Its height, of the whole rise.
    pub tall: f64,
}

/// A crest, as a line of places.
#[derive(Clone, Debug)]
pub(crate) struct Ridge {
    pub nodes: Vec<Node>,
    /// The box its slopes stay in, from the middle of the area.
    pub lo: [f64; 2],
    pub hi: [f64; 2],
}

/// How far out a ridge's foot is for each unit it is tall.
pub(crate) const WIDE: f64 = 1.55;
/// How far past its foot, in world units, the ground is still looked at.
pub(crate) const PAST: f64 = 5.0;

type Vec2 = [f64; 2];

fn turn(v: Vec2, degrees: f64) -> Vec2 {
    let (cos, sin) = turned(degrees);
    [v[0] * cos - v[1] * sin, v[1] * cos + v[0] * sin]
}

fn along(p: Vec2, way: Vec2, by: f64) -> Vec2 {
    [p[0] + way[0] * by, p[1] + way[1] * by]
}

fn length(v: Vec2) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Lays ridges out one after another.
struct Range {
    seed: u32,
    rise: f64,
    scale: f64,
    /// How many crests there have been, for numbers of their own.
    count: i32,
    all: Vec<Vec<Node>>,
}

impl Range {
    fn roll(&self, x: i32, y: i32, k: i32) -> f64 {
        f64::from(unit(hash(self.seed, x, y, k)))
    }

    /// A number of the last crest's own.
    fn own(&self, k: i32) -> f64 {
        self.roll(self.count, k, 91)
    }

    /// A crest that winds away from a place. `tall` gives its height at each
    /// share of its length, with a number of that place's own.
    fn walk(&mut self, from: Vec2, way: Vec2, long: f64, tall: impl Fn(f64, f64) -> f64) -> Vec<Node> {
        self.count += 1;
        let n = (long / (self.scale * 0.17)).round().max(3.0) as i32;
        let lean = (self.own(1) - 0.5) * 13.0;
        let (mut at, mut way) = (from, way);
        (0..=n)
            .map(|k| {
                let node = Node { at, tall: tall(f64::from(k) / f64::from(n), self.own(40 + k)) };
                way = turn(way, lean + 44.0 * (self.own(10 + k) - 0.5));
                at = along(at, way, long / f64::from(n));
                node
            })
            .collect()
    }

    /// Keeps a crest, with spurs down from it, to either side in turn.
    fn keep(&mut self, crest: Vec<Node>) {
        for k in 1..crest.len() - 1 {
            self.count += 1;
            let (a, b, tall) = (crest[k - 1].at, crest[k + 1].at, crest[k].tall);
            if self.own(3) < 0.2 || tall < 0.25 {
                continue;
            }
            let v = [b[0] - a[0], b[1] - a[1]];
            let way = v.map(|c| c / length(v).max(1e-9));
            let left = (k + usize::from(self.own(2) > 0.625)) % 2 == 1;
            let aside = 48.0 + 38.0 * self.own(4);
            let long = self.rise * tall * (1.5 + 1.3 * self.own(5));
            let way = turn(way, if left { aside } else { -aside });
            let spur = self.walk(crest[k].at, way, long, |t, _| tall * (0.86 - 0.8 * t));
            self.all.push(spur);
        }
        self.all.push(crest);
    }

    /// The great ridge and the arms that join it. `least` is how far the area
    /// goes from its middle the shorter way.
    fn great(&mut self, way: Vec2, least: f64) {
        let long = self.scale * 2.1;
        // Past the middle, which stays clear of it.
        let aside = (self.scale * (0.28 + 0.2 * self.roll(0, 1, 92))).min(least * 0.5);
        let aside = if self.roll(0, 2, 92) < 0.5 { -aside } else { aside };
        let from = along(along([0.0; 2], way, -long / 2.0), [-way[1], way[0]], aside);
        // The pass is on one half of it and the summit on the other.
        let pass = 0.3 + 0.4 * self.roll(0, 3, 92);
        let summit = if pass > 0.5 { 0.28 } else { 0.72 };
        let crest = self.walk(from, way, long, |t, roll| {
            let peak = 0.5 * (1.0 - (t - summit).abs() / 0.2).max(0.0);
            let low = mix(0.1, 1.0, smooth(((t - pass).abs() - 0.02) / 0.13));
            (0.62 + 0.22 * (roll - 0.5) + peak) * low * smooth(t / 0.22) * smooth((1.0 - t) / 0.22)
        });
        let ends =
            [2 + usize::from(self.roll(1, 0, 93) >= 0.5), crest.len() - 4 - usize::from(self.roll(1, 1, 93) >= 0.5)];
        let arms: Vec<_> = ends.map(|j| crest[j]).to_vec();
        self.keep(crest);
        for (k, Node { at, tall }) in arms.into_iter().enumerate() {
            let left = (self.roll(1, 2, 93) < 0.5) != (k == 0);
            let k = k as i32;
            let aside = 50.0 + 35.0 * self.roll(1, 5 + k, 93);
            let long = self.scale * (0.7 + 0.6 * self.roll(1, 3 + k, 93));
            let arm = self.walk(at, turn(way, if left { aside } else { -aside }), long, |t, _| {
                let saddle = 1.0 - 0.55 * (1.0 - (t - 0.45).abs() / 0.16).max(0.0);
                tall.max(0.35) * (0.8 - 0.7 * t * t) * saddle
            });
            self.keep(arm);
        }
    }

    /// Smaller ridges where there is room, each its own length, height and
    /// way.
    fn others(&mut self, way: Vec2, half: Vec2) {
        let every = self.scale * 0.8;
        let [w, h] = half.map(|v| (v / every).ceil() as i32 + 1);
        for (x, y) in (-h..=h).flat_map(|y| (-w..=w).map(move |x| (x, y))) {
            let at = [(x, 94), (y, 95)].map(|(v, k)| (f64::from(v) + 0.8 * (self.roll(x, y, k) - 0.5)) * every);
            let long = self.scale * (0.45 + 0.8 * self.roll(x, y, 97) * self.roll(x, y, 90));
            let room = long * 0.35 + self.scale * 0.24;
            let near = |n: &Node| length([n.at[0] - at[0], n.at[1] - at[1]]) < room;
            if self.roll(x, y, 96) < 0.2 || length(at) < self.scale * 0.2 || self.all.iter().flatten().any(near) {
                continue;
            }
            let way = turn(way, 140.0 * (self.roll(x, y, 98) - 0.5));
            let tall = 0.22 + 0.5 * self.roll(x, y, 99);
            let crest = self.walk(along(at, way, -long / 2.0), way, long, |t, roll| {
                tall * smooth(t / 0.35) * smooth((1.0 - t) / 0.45) * (0.75 + 0.5 * roll)
            });
            self.keep(crest);
        }
    }
}

/// The ridges over an area that goes `half` from its middle each way.
pub(crate) fn set_out(seed: u32, rise: f64, scale: f64, half: Vec2) -> Vec<Ridge> {
    let mut range = Range { seed, rise, scale, count: 0, all: Vec::new() };
    let way = turn([1.0, 0.0], range.roll(0, 0, 92) * 360.0);
    range.great(way, half[0].min(half[1]));
    range.others(way, half);
    range
        .all
        .into_iter()
        .map(|nodes| {
            let reach = |n: &Node| n.tall * rise * WIDE + 1.0 + PAST;
            let edge = |a: usize, sign: f64| {
                nodes.iter().map(|n| (n.at[a] * sign) + reach(n)).fold(f64::NEG_INFINITY, f64::max) * sign
            };
            let (lo, hi) = ([edge(0, -1.0), edge(1, -1.0)], [edge(0, 1.0), edge(1, 1.0)]);
            Ridge { nodes, lo, hi }
        })
        .collect()
}
