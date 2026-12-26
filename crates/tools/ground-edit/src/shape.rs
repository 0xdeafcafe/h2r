//! What each style of new ground looks like, before the weather.
//!
//! Each is laid out so it can be played on: a canyon has a floor right across
//! and roads out of it on both sides, a mesa has a ramp to its top, ridges
//! have passes, hills have a long side, and a coast's cliffs have ways up
//! through them.

use forge_shapes::noise::{hash, unit};

use crate::brush::rough;
use crate::field::smooth;
use crate::regenerate::Style;
use crate::ridges::{self, PAST, Ridge, WIDE};
use crate::stamp::turned;

/// Rise over run of the way up a mesa: 15 degrees...
const RAMP: f64 = 0.27;
/// ...and of the roads out of a canyon: 14 degrees.
const ROAD: f64 = 0.25;
/// How much a coast's beach rises for each it runs: 5.7 degrees.
const BEACH: f64 = 0.1;
/// Mesas either side of a place, each way, that can reach it: a mesa and its
/// ramp are together shorter than three from one to the next.
const NEAR: i32 = 4;

/// A style in one place.
pub(crate) struct Shape {
    style: Style,
    seed: u32,
    rise: f64,
    scale: f64,
    middle: [f64; 2],
    /// The cosine and sine of the way the seed turns it.
    way: (f64, f64),
    mesas: Mesas,
    ridges: Vec<Ridge>,
}

/// Mesas, one to a square, with some left out.
#[derive(Default)]
struct Mesas {
    /// Squares either side of the middle one, each way.
    out: [i32; 2],
    all: Vec<Option<Mesa>>,
}

#[derive(Clone, Copy)]
struct Mesa {
    /// From the middle of the area.
    at: [f64; 2],
    radius: f64,
    /// How much longer it is than wide.
    long: f64,
    tall: f64,
    /// The way its ramp goes down, along its length.
    ramp: (f64, f64),
}

impl Mesas {
    fn get(&self, x: i32, y: i32) -> Option<&Mesa> {
        let [w, h] = self.out;
        if x.abs() > w || y.abs() > h {
            return None;
        }
        self.all[((y + h) * (2 * w + 1) + x + w) as usize].as_ref()
    }
}

/// From the middle of one mesa's square to the next.
fn apart(scale: f64) -> f64 {
    scale * 1.35
}

/// Rise over run of the mesas' ramps: steeper when they would else run past
/// the mesas beyond.
fn climb(rise: f64, scale: f64) -> f64 {
    RAMP.max(rise / (2.0 * apart(scale)))
}

fn length(v: [f64; 2]) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn clamp(t: f64) -> f64 {
    t.max(0.0).min(1.0)
}

/// The higher of two, rounded over `round` where they meet.
fn joined(a: f64, b: f64, round: f64) -> f64 {
    if round <= 0.0 {
        return a.max(b);
    }
    let near = (round - (a - b).abs()).max(0.0) / round;
    a.max(b) + round * near * near / 4.0
}

impl Shape {
    /// `half` is how far the area goes from its middle, along x and y.
    pub fn new(style: Style, seed: u32, [rise, scale]: [f64; 2], middle: [f64; 2], half: [f64; 2]) -> Shape {
        let way = turned(f64::from(hash(seed, 0xc0a5, 0, 0) % 360));
        let mut shape = Shape { style, seed, rise, scale, middle, way, mesas: Mesas::default(), ridges: Vec::new() };
        match style {
            Style::Mesa => shape.mesas = shape.set_out(half),
            Style::SnowRidges => shape.ridges = ridges::set_out(seed, rise, scale, half),
            _ => {}
        }
        shape
    }

    /// Noise `k` of this shape, in lumps `scale` across, -1 to 1.
    fn noise(&self, k: i32, p: [f64; 2], scale: f64, octaves: u32) -> f64 {
        rough(hash(self.seed, k, 0x5a9e, 0), p, scale as f32, octaves, false)
    }

    /// A number of the seed's own, 0 to 1.
    fn roll(&self, x: i32, y: i32, k: i32) -> f64 {
        f64::from(unit(hash(self.seed, x, y, k)))
    }

    /// `p`, moved about, so what noise makes there does not lie on a grid.
    fn bent(&self, p: [f64; 2]) -> [f64; 2] {
        let by = self.scale * 0.35;
        [p[0] + by * self.noise(1, p, self.scale, 2), p[1] + by * self.noise(2, p, self.scale, 2)]
    }

    /// World units above the level.
    pub fn height(&self, p: [f64; 2]) -> f64 {
        let (rise, scale) = (self.rise, self.scale);
        // From the middle, along the seed's way and across it.
        let d = [p[0] - self.middle[0], p[1] - self.middle[1]];
        let along = d[0] * self.way.0 + d[1] * self.way.1;
        let across = d[1] * self.way.0 - d[0] * self.way.1;
        let grain = rise * self.noise(9, p, scale / 5.0, 3);
        match self.style {
            Style::Hills => rise * self.hills(p, along, across) + 0.015 * grain,
            Style::Canyon => self.canyon(p, along, across) + 0.02 * grain,
            Style::Coast => self.coast(p, along, across) + 0.01 * grain,
            Style::Mesa => {
                self.mesa(p, d) + 0.14 * rise * self.noise(6, self.bent(p), scale * 0.6, 2) + 0.02 * grain
            }
            Style::SnowRidges => self.snow(p, d) + 0.015 * grain,
        }
    }

    /// Low rises over open ground, `by` of the whole rise, with a crag for an
    /// edge. How high they are comes and goes, and where they run out is the
    /// way up.
    fn crags(&self, p: [f64; 2], q: [f64; 2], by: f64) -> f64 {
        let tall = smooth(0.42 + 1.15 * self.noise(10, p, self.scale * 0.55, 1));
        by * tall * smooth((self.noise(7, q, self.scale * 0.75, 3) - 0.02) / 0.07)
    }

    /// High ground cut by a winding floor, its walls a cliff, a shelf and a
    /// cliff, with roads from the floor to the top on both sides.
    fn canyon(&self, p: [f64; 2], along: f64, across: f64) -> f64 {
        let (rise, scale) = (self.rise, self.scale);
        let line = |k: i32, u: f64, scale: f64| self.noise(k, [u, 0.0], scale, 2);
        // The middle of its floor, which passes through the area's.
        let bend = |u: f64| 0.4 * scale * (line(3, u, scale) - line(3, 0.0, scale));
        let lean = (bend(along + 1.0) - bend(along - 1.0)) / 2.0;
        let off = (across - bend(along)) / (1.0 + lean * lean).sqrt();
        // How far out from the wall's foot, and up the wall.
        let half = 12.5 + 2.0 * line(4, along, scale * 0.6);
        let wide = rise * 0.95;
        let plain = off.abs() - half;
        let out = plain + self.broken(p);
        let t = clamp(out / wide);
        let mut h = rise * (0.42 * smooth(t / 0.28) + 0.58 * smooth((t - 0.58) / 0.36));

        // One road after another along each side, the two sides in turn, one
        // of them at the middle.
        let run = rise / ROAD;
        let apart = (scale * 1.1).max(run + 10.0);
        let left = off >= 0.0;
        let first = hash(self.seed, 0, 0x60ad, 1) & 1 == 0;
        let along = if left == first { along } else { along - apart / 2.0 };
        let n = (along / apart).round();
        let up = hash(self.seed, n as i32, 0x60ad, if left { 3 } else { 1 }) & 1 == 0;
        let from = if up { along - n * apart } else { n * apart - along };
        let part = from / run + 0.5;
        // It leaves the floor well inside the foot, and ends well past the rim.
        let on = clamp(part);
        let aside = (plain - (on * (wide + 11.0) - 3.0)).abs();
        let beyond = (-part).max(part - 1.0).max(0.0) * run;
        h += (rise * on - h) * (1.0 - smooth((aside - 4.4) / 1.8)) * (1.0 - smooth(beyond / 9.0));

        let q = self.bent(p);
        let swell = 0.1 * smooth((out - wide - 6.0) / 18.0) * self.noise(6, q, scale * 0.5, 2);
        // Clear of the roads' ends.
        let crags = smooth((out - wide - 14.0) / 16.0) * self.crags(p, q, 0.3);
        let floor = 0.05 * (1.0 - smooth(t / 0.2)) * self.noise(8, q, scale * 0.35, 2);
        h + rise * (swell + crags + floor)
    }

    /// How far a cliff's edge stands out or in, in world units: buttresses of
    /// uneven width, and a cleft here and there.
    fn broken(&self, p: [f64; 2]) -> f64 {
        let much = smooth(0.5 + 1.4 * self.noise(23, p, 24.0, 1));
        let cleft = clamp(1.0 - self.noise(24, p, 19.0, 2).abs() / 0.15);
        5.0 * self.noise(21, p, 15.0, 2)
            + (0.9 + 1.7 * much) * self.noise(22, p, 6.0, 2)
            + 3.6 * cleft * cleft * (1.0 - 0.6 * much)
    }

    /// Hills either side of a winding valley with a stream bed in it. One, by
    /// the valley near the middle, is clearly the highest. Each is long on one
    /// side and steep on the other, where the rock shows.
    fn hills(&self, p: [f64; 2], along: f64, across: f64) -> f64 {
        let scale = self.scale;
        let side = if self.roll(0, 0, 71) < 0.5 { -1.0 } else { 1.0 };
        let bend = 0.55 * scale * self.noise(31, [along, 0.0], scale * 1.2, 2);
        let off = across - bend + side * scale * 0.22;
        let open = 0.13 + 0.28 * smooth(0.5 + 0.9 * self.noise(3, self.bent(p), scale * 0.8, 3));
        let bed = 1.0 - smooth((off + 5.0 * self.noise(36, p, 14.0, 1)).abs() / 4.0);
        let mut h = open * smooth((off.abs() - 9.0) / (scale * 0.5)) - 0.04 * bed;

        let every = scale * 1.45;
        let [cx, cy] = [along, across].map(|v| (v / every).round() as i32);
        for (x, y) in (cy - 1..=cy + 1).flat_map(|y| (cx - 1..=cx + 1).map(move |x| (x, y))) {
            let highest = (x, y) == (0, 0);
            let (at, tall, wide) = if highest {
                let at = [(self.roll(0, 0, 76) - 0.5) * 0.5 * scale, side * scale * 0.52];
                (at, 0.92, scale * 0.78)
            } else {
                let at = [(x, 72), (y, 73)].map(|(v, k)| (f64::from(v) + 0.5 * (self.roll(x, y, k) - 0.5)) * every);
                (at, 0.37 + 0.25 * self.roll(x, y, 74), scale * (0.45 + 0.2 * self.roll(x, y, 75)))
            };
            if !highest && self.roll(x, y, 77) < 0.25 {
                continue;
            }
            let (cos, sin) = turned(180.0 * self.roll(x, y, 78));
            let v = [along - at[0], across - at[1]];
            let (a, b) = ((v[0] * cos + v[1] * sin) / 1.35, v[1] * cos - v[0] * sin);
            // Its foot comes sooner on the steep side.
            let b = if b > 0.0 { b * 1.7 } else { b };
            let out = (length([a, b]) + 5.0 * self.noise(33, p, scale * 0.45, 2)) / wide;
            if out >= 1.0 {
                continue;
            }
            let t = 1.0 - out.max(0.0);
            let rocky = smooth((b / wide + 0.05) * 4.0) * smooth(0.75 + 1.2 * self.noise(34, p, scale * 0.5, 1));
            let up = tall * self.banded(p, t * t * (1.9 - 0.9 * t), rocky);
            h = joined(h, h * 0.5 + up, up.min(0.08));
        }
        h
    }

    /// A slope from 0 to 1 with up to two cliffs on it where it is `rocky`.
    /// How high each lies, how it winds and where it runs out are its own.
    fn banded(&self, p: [f64; 2], t: f64, rocky: f64) -> f64 {
        let cliff = |k: i32, at: f64| {
            let at = at + 0.12 * self.noise(k, p, 21.0, 1);
            let out = 0.1 * self.noise(k + 1, p, 13.0, 2) + 0.05 * self.noise(k + 2, p, 5.0, 2);
            let there = smooth(0.85 + 1.4 * self.noise(k + 3, p, 24.0, 1));
            (smooth((t + out - at + 0.045) / 0.09), there * rocky)
        };
        let ((low, a), (high, b)) = (cliff(60, 0.34), cliff(64, 0.7));
        let (a, b) = (0.36 * a, 0.38 * b);
        (1.0 - a - b) * t + a * low + b * high
    }

    /// Sea on one side and hills on the other. Where the land stands out to
    /// sea it ends in a cliff over a strip of beach, with stacks off it; the
    /// coves between have wide beaches that climb gently inland, and here and
    /// there a way up breaks the cliff.
    fn coast(&self, p: [f64; 2], along: f64, across: f64) -> f64 {
        let (rise, scale) = (self.rise, self.scale);
        // How far the land stands out, -1 to 1, and where that puts the shore.
        let out = |u: f64| self.noise(3, [u, 0.0], scale * 0.75, 2);
        let shore = |u: f64| 0.62 * scale * (out(u) - out(0.0));
        let inland = along + shore(across) + 0.07 * scale * self.noise(41, p, scale * 0.3, 2);
        let head = smooth(0.42 + 1.5 * out(across) + 0.35 * self.noise(42, p, scale * 0.6, 1));
        let mut h = if inland < 0.0 {
            -0.55 * rise * smooth(-inland / (scale * (1.0 - 0.5 * head)))
        } else {
            let beach = 17.0 - 13.0 * head;
            let back = (inland - beach).max(0.0);
            // A cliff, often in two with a shelf between.
            let shelf = 0.35 + 0.3 * self.noise(48, p, 21.0, 1);
            let low = smooth((back + self.broken(p) - 1.5) / (3.2 + 2.0 * self.noise(43, p, 11.0, 1)));
            let above = 4.0 * self.noise(46, p, 13.0, 2) + 1.5 * self.noise(47, p, 5.0, 2);
            let face = low * (shelf + (1.0 - shelf) * smooth((back + above - 6.0) / 3.4));
            let apart = scale * 1.1;
            let u = across / apart + 0.5 * self.roll(0, 0, 80);
            let gap = (u - u.round()).abs() * apart;
            let steep = smooth((head - 0.22) * 2.6) * smooth((gap - 6.0) / 9.0);
            let cliff = face * (0.72 + 0.28 * smooth(back / (scale * 0.5)));
            let gentle = smooth(back / (10.0 + scale * 0.65));
            let hill = 0.42 + 0.3 * smooth(0.5 + 0.9 * self.noise(4, self.bent(p), scale * 0.7, 3)) + 0.28 * head;
            BEACH * inland.min(beach) + rise * hill * (gentle + (cliff - gentle) * steep)
        };

        // Off some headlands a stack, and off some of those a smaller one.
        let every = scale * 0.42;
        let n = (across / every).round() as i32;
        for k in n - 1..=n + 1 {
            let u = (f64::from(k) + 0.7 * (self.roll(k, 0, 81) - 0.5)) * every;
            if self.roll(k, 0, 82) < 0.4 || out(u) < 0.1 {
                continue;
            }
            for (j, second) in [(0, 0.0), (1, 1.0)] {
                if j == 1 && self.roll(k, j, 87) < 0.5 {
                    continue;
                }
                let u = u + 9.0 * (self.roll(k, j, 83) - 0.5) * second;
                let off = 7.0 + 9.0 * second + 5.0 * self.roll(k, j, 84);
                let v = [along + shore(u) + off, across - u];
                if length(v) > 24.0 {
                    continue;
                }
                let (cos, sin) = turned(360.0 * self.roll(k, j, 89));
                let radius = (2.4 + 3.0 * self.roll(k, j, 85) * self.roll(k, j, 88)) * (1.0 - 0.3 * second);
                let edge = length([(v[0] * cos + v[1] * sin) / 1.6, v[1] * cos - v[0] * sin]) - radius
                    + 2.6 * self.noise(44, p, 5.5, 2);
                let tall = rise
                    * (0.62 - 0.2 * second)
                    * (0.6 + 0.5 * self.roll(k, j, 86))
                    * (1.0 + 0.5 * self.noise(45, p, 5.0, 2));
                let stack = -0.8 + (tall + 0.8) * smooth(1.0 - edge / 1.6);
                h = h.max(h + (stack - h) * smooth(1.0 - edge / 5.0));
            }
        }
        h
    }

    /// Where the mesas are: the first in the middle, and the ramp of each
    /// where there is the most room for it.
    fn set_out(&self, half: [f64; 2]) -> Mesas {
        let every = apart(self.scale);
        let out = half.map(|v| (v / every).ceil() as i32 + 1);
        let roll = |x: i32, y: i32, k: i32| f64::from(unit(hash(self.seed, x, y, k)));
        let squares = move || (-out[1]..=out[1]).flat_map(move |y| (-out[0]..=out[0]).map(move |x| [x, y]));
        let all = squares()
            .map(|[x, y]| {
                let (long, ramp) = (1.0 + 0.5 * roll(x, y, 56), (1.0, 0.0));
                if [x, y] == [0, 0] {
                    return Some(Mesa { at: [0.0; 2], radius: self.scale * 0.3, long, tall: self.rise, ramp });
                }
                let at = |v: i32, k: i32| (f64::from(v) + 0.5 * (roll(x, y, k) - 0.5)) * every;
                (roll(x, y, 50) >= 0.15).then(|| Mesa {
                    at: [at(x, 51), at(y, 52)],
                    radius: self.scale * (0.2 + 0.14 * roll(x, y, 53)),
                    long,
                    tall: self.rise * (0.6 + 0.4 * roll(x, y, 54)),
                    ramp,
                })
            })
            .collect();
        let mut mesas = Mesas { out, all };
        let ways: Vec<_> = squares()
            .map(|[x, y]| {
                let mesa = mesas.get(x, y)?;
                let turn = roll(x, y, 55);
                let ways = (0..16).map(|k| turned((f64::from(k) + turn) * 22.5));
                ways.map(|way| (self.room(&mesas, [x, y], mesa, way, half), way)).max_by(|a, b| a.0.total_cmp(&b.0))
            })
            .collect();
        for (mesa, way) in mesas.all.iter_mut().zip(ways) {
            if let (Some(mesa), Some((_, way))) = (mesa, way) {
                mesa.ramp = way;
            }
        }
        mesas
    }

    /// How far a ramp that way stays from other mesas and the area's edge.
    fn room(&self, mesas: &Mesas, [x, y]: [i32; 2], mesa: &Mesa, way: (f64, f64), half: [f64; 2]) -> f64 {
        let run = mesa.tall / climb(self.rise, self.scale);
        let mut room = f64::INFINITY;
        for share in [0.5, 1.0] {
            let far = mesa.radius * mesa.long + run * share;
            let end = [mesa.at[0] + way.0 * far, mesa.at[1] + way.1 * far];
            for (nx, ny) in (y - NEAR..=y + NEAR).flat_map(|ny| (x - NEAR..=x + NEAR).map(move |nx| (nx, ny))) {
                if let Some(m) = mesas.get(nx, ny).filter(|_| [nx, ny] != [x, y]) {
                    room = room.min(length([end[0] - m.at[0], end[1] - m.at[1]]) - m.radius * m.long);
                }
            }
            room = room.min(half[0] - end[0].abs()).min(half[1] - end[1].abs());
        }
        room
    }

    /// Flat-topped hills, a cliff over loose stone, each with a ramp up.
    fn mesa(&self, p: [f64; 2], d: [f64; 2]) -> f64 {
        let every = apart(self.scale);
        let slope = climb(self.rise, self.scale);
        let edge = self.broken(p);
        // Bent, but by nothing in the middle.
        let (q, m) = (self.bent(p), self.bent(self.middle));
        let e = [0, 1].map(|a| d[a] + 0.6 * ((q[a] - p[a]) - (m[a] - self.middle[a])));
        let [cx, cy] = d.map(|v| (v / every).round() as i32);
        let mut top = 0.0f64;
        for (x, y) in (cy - NEAR..=cy + NEAR).flat_map(|y| (cx - NEAR..=cx + NEAR).map(move |x| (x, y))) {
            let Some(mesa) = self.mesas.get(x, y) else { continue };
            let v = [e[0] - mesa.at[0], e[1] - mesa.at[1]];
            let reach = mesa.radius * mesa.long;
            if length(v) > reach + mesa.tall / slope + 12.0 {
                continue;
            }
            let along = v[0] * mesa.ramp.0 + v[1] * mesa.ramp.1;
            let aside = v[1] * mesa.ramp.0 - v[0] * mesa.ramp.1;
            // World units out from its edge.
            let out = length([along / mesa.long, aside * mesa.long.sqrt()]) - mesa.radius + edge;
            let loose = clamp(1.0 - (out - 1.5) / (mesa.tall * 0.75));
            let mut h = mesa.tall * (0.6 * (1.0 - smooth(out / 3.5)) + 0.4 * loose * loose.sqrt());
            // The ramp cuts into the top a little, so no lip is left.
            let run = along - (reach - 6.0);
            let ramp = mesa.tall - run.max(0.0) * slope;
            if run > -4.0 && ramp > 0.0 {
                h = h.max(ramp - (aside.abs() - 6.0).max(0.0) * 1.1);
                h += (ramp - h) * (1.0 - smooth((aside.abs() - 5.5) / 3.0)) * smooth((run + 4.0) / 4.0);
            }
            top = top.max(h);
        }
        top
    }

    /// Ridges laid out by [`ridges::set_out`], with drifts between.
    fn snow(&self, p: [f64; 2], d: [f64; 2]) -> f64 {
        let q = self.bent(p);
        let e = [0, 1].map(|a| d[a] + 0.3 * (q[a] - p[a]));
        let uneven = 2.2 * self.noise(51, p, 13.0, 3) + 0.5 * self.broken(p);
        let mut top = 0.0;
        for ridge in &self.ridges {
            if (0..2).any(|a| e[a] < ridge.lo[a] || e[a] > ridge.hi[a]) {
                continue;
            }
            for pair in ridge.nodes.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let ab = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
                let ap = [e[0] - a.at[0], e[1] - a.at[1]];
                let t = clamp((ab[0] * ap[0] + ab[1] * ap[1]) / (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-9));
                let tall = (a.tall + (b.tall - a.tall) * t) * self.rise;
                let far = length([ap[0] - ab[0] * t, ap[1] - ab[1] * t]);
                let wide = WIDE * tall + 1.0;
                if far > wide + PAST {
                    continue;
                }
                // Rounded, or the crest would be a crease, and with spurs and
                // hollows on its sides.
                let far = (far * far + 2.5).sqrt() - 1.58 + uneven * clamp(far / 6.0) * clamp(tall / 6.0);
                let up = clamp(1.0 - far.max(0.0) / wide);
                let up = tall * up * (0.4 + 0.6 * up);
                top = joined(top, up, up.min(1.2));
            }
        }
        top + 0.09 * self.rise * self.noise(4, q, self.scale * 0.5, 2)
    }
}
