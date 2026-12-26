//! What each style of new ground looks like, before the weather.
//!
//! Each is laid out so it can be played on: a canyon has a floor right across
//! and roads out of it on both sides, a mesa has a ramp to its top, ridges
//! have passes, and the crags on open ground run out here and there.

use forge_shapes::noise::{hash, unit};

use crate::brush::rough;
use crate::field::smooth;
use crate::regenerate::Style;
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

impl Shape {
    /// `half` is how far the area goes from its middle, along x and y.
    pub fn new(style: Style, seed: u32, [rise, scale]: [f64; 2], middle: [f64; 2], half: [f64; 2]) -> Shape {
        let way = turned(f64::from(hash(seed, 0xc0a5, 0, 0) % 360));
        let mut shape = Shape { style, seed, rise, scale, middle, way, mesas: Mesas::default() };
        if style == Style::Mesa {
            shape.mesas = shape.set_out(half);
        }
        shape
    }

    /// Noise `k` of this shape, in lumps `scale` across, -1 to 1.
    fn noise(&self, k: i32, p: [f64; 2], scale: f64, octaves: u32) -> f64 {
        rough(hash(self.seed, k, 0x5a9e, 0), p, scale as f32, octaves, false)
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
        let grain = 0.02 * rise * self.noise(9, p, scale / 5.0, 3);
        match self.style {
            Style::Hills => {
                let q = self.bent(p);
                rise * (0.7 * smooth(0.5 + 0.8 * self.noise(3, q, scale, 3)) + self.crags(p, q, 0.4)) + grain
            }
            Style::Canyon => self.canyon(p, along, across) + grain,
            Style::Coast => self.coast(p, along, grain),
            Style::Mesa => {
                self.mesa(p, d) + 0.14 * rise * self.noise(6, self.bent(p), scale * 0.6, 2) + grain
            }
            Style::SnowRidges => self.ridges(p, along, across) + grain,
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
        let out = off.abs() - half + 2.5 * self.noise(5, p, scale * 0.22, 2);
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
        let aside = (out - (on * (wide + 11.0) - 3.0)).abs();
        let beyond = (-part).max(part - 1.0).max(0.0) * run;
        h += (rise * on - h) * (1.0 - smooth((aside - 4.4) / 1.8)) * (1.0 - smooth(beyond / 9.0));

        let q = self.bent(p);
        let swell = 0.1 * smooth((out - wide - 6.0) / 18.0) * self.noise(6, q, scale * 0.5, 2);
        // Clear of the roads' ends.
        let crags = smooth((out - wide - 14.0) / 16.0) * self.crags(p, q, 0.3);
        let floor = 0.05 * (1.0 - smooth(t / 0.2)) * self.noise(8, q, scale * 0.35, 2);
        h + rise * (swell + crags + floor)
    }

    /// Sea on one side and hills on the other, with open beach in some places
    /// between and in others a bluff close over the water.
    fn coast(&self, p: [f64; 2], along: f64, grain: f64) -> f64 {
        let (rise, scale) = (self.rise, self.scale);
        let inland = along + scale * 0.25 * self.noise(3, p, scale, 3);
        if inland < 0.0 {
            return -0.6 * rise * smooth(-inland / scale) + grain * smooth(-inland / 12.0);
        }
        let open = smooth(0.55 + 1.3 * self.noise(11, p, scale * 0.6, 2));
        let beach = 5.0 + 10.0 * open;
        let q = self.bent(p);
        let hill = 0.35 + 0.4 * smooth(0.5 + 0.8 * self.noise(4, q, scale * 0.7, 3)) + self.crags(p, q, 0.35);
        let back = (inland - beach).max(0.0);
        BEACH * inland.min(beach) + rise * hill * smooth(back / (9.0 + scale * 0.6 * open))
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
        let edge = 2.0 * self.noise(5, p, self.scale * 0.2, 2);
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

    /// Winding crests side by side, each with passes through it, and drifts
    /// between.
    fn ridges(&self, p: [f64; 2], along: f64, across: f64) -> f64 {
        let (rise, scale) = (self.rise, self.scale);
        let every = scale * 0.85;
        let k = (across / every).round() as i32;
        // Its foot is not even, so it has spurs.
        let spurs = 5.0 * self.noise(5, p, scale * 0.25, 3);
        let mut top = 0.0f64;
        for n in k - 2..=k + 2 {
            let roll = |j: i32| f64::from(unit(hash(self.seed, n, j, 0x51de)));
            let line = |j: i32, scale: f64| self.noise(j + 10 * (n + 64), [along, 0.0], scale, 2);
            let crest = (f64::from(n) + 0.5 + 0.25 * (roll(1) - 0.5) + 0.35 * line(11, scale)) * every;
            let off = across - crest;
            // Rounded, or the crest would be a crease.
            let off = (off * off + 9.0).sqrt() - 3.0 + spurs;
            let apart = scale * 1.3;
            let u = along / apart + roll(2);
            let gap = (u - u.round()).abs() * apart;
            let pass = 0.12 + 0.88 * smooth((gap - 4.0) / (scale * 0.35));
            let tall = rise * pass * (0.8 + 0.3 * line(12, scale * 0.5));
            let t = clamp(1.0 - off.max(0.0) / (rise * 1.35));
            top = top.max(tall * (0.35 * t + 0.65 * t * t));
        }
        top + 0.09 * rise * self.noise(4, self.bent(p), scale * 0.5, 2)
    }
}
