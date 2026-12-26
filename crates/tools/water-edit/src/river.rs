//! Rivers: a path made smooth, the water down it, and the bed that holds it.
//!
//! The water's height is worked out from the mouth up. At each place it is
//! as deep as told over the ground there, or as high as the water below it
//! when that is higher: so it never runs uphill, and stands behind a hump
//! until it is over it.

use ground_edit::sheet::CELL;
use ground_edit::{Ground, Op, Ramp, Side};

use crate::doc::Bend;
use crate::lay::{Note, Vec2};
use crate::{Result, bad, smooth};

/// World units from one station to the next, at most.
const STEP: f64 = 0.75;
/// The most stations a river has.
const MOST: usize = 16_384;
/// Where the bed is read across the river, of its half width.
const ACROSS: [f64; 3] = [-0.5, 0.0, 0.5];
/// How far either way the water's height is evened out, in world units.
const EVEN: f64 = 3.0;
/// How far under the lower bank a dug river's water stands.
const FREEBOARD: f64 = 0.15;
/// How far past its edge a river's height is still known, for the shore.
const PAST: f64 = 2.0;
/// How near to the middle of a bend's circle its inner bank may come: this
/// much of the way.
pub(crate) const TIGHT: f64 = 0.9;

/// A place along a river's middle.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Station {
    pub at: Vec2,
    /// The way it runs, of unit length.
    pub ahead: Vec2,
    pub half: f64,
    /// How far along the river.
    pub run: f64,
    /// How much it turns a world unit, in radians; above 0 to the left.
    pub turn: f64,
    pub z: f64,
    /// How fast the water is in the middle, in world units a second.
    pub speed: f64,
}

impl Station {
    fn beside(&self, left: f64) -> Vec2 {
        [self.at[0] - self.ahead[1] * left, self.at[1] + self.ahead[0] * left]
    }
}

/// A river's water.
#[derive(Clone, Debug)]
pub(crate) struct Course {
    /// From the source to the mouth.
    pub stations: Vec<Station>,
}

/// The river at a place.
pub(crate) struct Near {
    pub z: f64,
    pub flow: Vec2,
}

/// Where a place lies beside a stretch.
struct Beside {
    distance: f64,
    along: f64,
}

fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn length(v: Vec2) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// The path as stations close together, on the smooth line through its bends.
/// Heights and speeds are still to come.
fn stations(path: &[Bend]) -> Result<Vec<Station>> {
    let at: Vec<Vec2> = path.iter().map(|b| b.at.map(f64::from)).collect();
    let long: Vec<f64> = at.windows(2).map(|w| length(sub(w[1], w[0]))).collect();
    if long.iter().sum::<f64>() > STEP * (MOST - path.len()) as f64 {
        return Err(bad("river", format!("it is longer than {} world units", STEP * (MOST - path.len()) as f64)));
    }
    let way = |k: usize| sub(at[k + 1], at[k]).map(|v| v / long[k]);
    // At each bend, the way of the arc through it and the two beside it.
    let ways: Vec<Vec2> = (0..at.len())
        .map(|k| match k {
            0 => way(0),
            k if k + 1 == at.len() => way(k - 1),
            k => {
                let (a, b, s) = (way(k - 1), way(k), long[k - 1] + long[k]);
                let v = [0, 1].map(|i| (a[i] * long[k] + b[i] * long[k - 1]) / s);
                // Of full length, so a sharp corner becomes a round bend.
                v.map(|c| c / length(v).max(1e-9))
            }
        })
        .collect();
    let mut places: Vec<(Vec2, f64)> = Vec::new();
    for k in 0..long.len() {
        let n = (long[k] / STEP).ceil().max(1.0) as usize;
        let last = usize::from(k + 1 == long.len());
        for j in 0..n + last {
            let t = j as f64 / n as f64;
            let (a, b) = (t * t * (3.0 - 2.0 * t), t * (1.0 - t));
            let p = [0, 1]
                .map(|i| mix(at[k][i], at[k + 1][i], a) + long[k] * b * (ways[k][i] * (1.0 - t) - ways[k + 1][i] * t));
            places.push((p, mix(f64::from(path[k].width), f64::from(path[k + 1].width), t) / 2.0));
        }
    }
    let mut out: Vec<Station> = Vec::with_capacity(places.len());
    let last = places.len() - 1;
    for (k, &(at, half)) in places.iter().enumerate() {
        let v = sub(places[(k + 1).min(last)].0, places[k.saturating_sub(1)].0);
        let ahead = v.map(|c| c / length(v).max(1e-9));
        let run = out.last().map_or(0.0, |s| s.run + length(sub(at, s.at)));
        out.push(Station { at, ahead, half, run, turn: 0.0, z: 0.0, speed: 0.0 });
    }
    for k in 1..last {
        let (a, b) = (out[k - 1], out[k + 1]);
        let side = a.ahead[0] * b.ahead[1] - a.ahead[1] * b.ahead[0];
        // More than a quarter turn between two is as sharp as it counts.
        let back = a.ahead[0] * b.ahead[0] + a.ahead[1] * b.ahead[1] < 0.0;
        out[k].turn = if back { side.signum() } else { side } / (b.run - a.run).max(1e-9);
    }
    Ok(out)
}

fn ground_at(ground: &Ground, p: Vec2) -> Option<f64> {
    ground.at_place(p.map(|v| v as f32)).map(|point| f64::from(point.z))
}

fn lowest(ground: &Ground, places: impl Iterator<Item = Vec2>) -> Option<f64> {
    places.filter_map(|p| ground_at(ground, p)).min_by(f64::total_cmp)
}

/// Fills in where there is no ground with what is known next to it.
fn known(z: Vec<Option<f64>>) -> Result<Vec<f64>> {
    let Some(first) = z.iter().flatten().next().copied() else {
        return Err(bad("river", "there is no ground under it"));
    };
    let mut last = first;
    Ok(z.into_iter()
        .map(|v| {
            last = v.unwrap_or(last);
            last
        })
        .collect())
}

/// Lays water down a path. `other` gives the height of the other water at a
/// place, where there is any.
pub(crate) fn course(
    ground: &Ground,
    path: &[Bend],
    deep: f64,
    speed: f64,
    other: impl Fn(Vec2) -> Option<f64>,
) -> Result<(Course, Vec<Note>)> {
    let mut all = stations(path)?;
    let bed = known(all.iter().map(|s| lowest(ground, ACROSS.iter().map(|a| s.beside(a * s.half)))).collect())?;

    // From the mouth up: never lower than the water below it.
    let mouth = other(all[all.len() - 1].at).unwrap_or(f64::NEG_INFINITY);
    let up = |least: &[f64]| {
        let mut z = least.to_vec();
        let mut below = mouth;
        for v in z.iter_mut().rev() {
            *v = v.max(below);
            below = *v;
        }
        z
    };
    let steps = up(&bed.iter().map(|b| b + deep).collect::<Vec<_>>());
    // Evened out along it, so a rough bed gives no stairs, and still nowhere
    // less than half as deep as told.
    let even: Vec<f64> = (0..all.len())
        .map(|k| {
            // As far to both sides, or its ends would not stay where they are.
            let reach = ((EVEN / STEP) as usize).min(k).min(all.len() - 1 - k);
            let part = &steps[k - reach..=k + reach];
            let mean = part.iter().sum::<f64>() / part.len() as f64;
            // Never higher, or it would come over its banks.
            mean.min(steps[k]).max(bed[k] + deep / 2.0)
        })
        .collect();
    for (s, z) in all.iter_mut().zip(up(&even)) {
        s.z = z;
    }

    // It ends where it runs into other water.
    let under = |s: &Station| other(s.at).is_some_and(|z| z >= s.z - 0.01);
    let ends = all.iter().rposition(|s| !under(s)).map_or(0, |k| (k + 2).min(all.len()));
    all.truncate(ends);

    // The same water passes everywhere.
    let room = |s: &Station, bed: f64| s.half * (s.z - bed).max(deep / 4.0);
    if let Some(first) = all.first().map(|s| room(s, bed[0])) {
        for (s, b) in all.iter_mut().zip(&bed) {
            s.speed = speed * (first / room(s, *b)).max(0.2).min(5.0);
        }
    }

    let mut notes = Vec::new();
    if let Some(s) = all.iter().find(|s| s.turn.abs() * s.half > 1.0) {
        notes.push(Note::TightBend { at: s.at.map(|v| v as f32) });
    }
    let (mut places, mut most) = (Vec::new(), 0.0f64);
    let mut from = f64::NEG_INFINITY;
    for s in &all {
        for side in [-1.0, 1.0] {
            let p = s.beside(side * (s.half + CELL / 2.0));
            let short = ground_at(ground, p).map_or(0.0, |g| s.z - g);
            if short > 0.05 && other(p).is_none() {
                most = most.max(short);
                // One mark every few units is enough to find them by.
                if s.run - from >= 4.0 && places.len() < 64 {
                    from = s.run;
                    places.push(p.map(|v| v as f32));
                }
            }
        }
    }
    if !places.is_empty() {
        notes.push(Note::LowBank { places, most: most as f32 });
    }
    Ok((Course { stations: all }, notes))
}

impl Course {
    pub fn bounds(&self) -> (Vec2, Vec2) {
        let over = |a: usize, sign: f64| {
            self.stations.iter().map(|s| s.at[a] * sign + s.half + PAST).fold(f64::NEG_INFINITY, f64::max) * sign
        };
        ([over(0, -1.0), over(1, -1.0)], [over(0, 1.0), over(1, 1.0)])
    }

    /// Where `p` lies beside the stretch from station `k` to the next; `None`
    /// before the source and past the mouth.
    fn beside(&self, k: usize, p: Vec2) -> Option<Beside> {
        let (a, b) = (&self.stations[k], &self.stations[k + 1]);
        let (ab, ap) = (sub(b.at, a.at), sub(p, a.at));
        let t = (ap[0] * ab[0] + ap[1] * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-12);
        if (k == 0 && t < 0.0) || (k + 2 == self.stations.len() && t > 1.0) {
            return None;
        }
        let along = t.max(0.0).min(1.0);
        Some(Beside { distance: length([ap[0] - ab[0] * along, ap[1] - ab[1] * along]), along })
    }

    fn between(&self, k: usize, t: f64, of: impl Fn(&Station) -> f64) -> f64 {
        mix(of(&self.stations[k]), of(&self.stations[k + 1]), t)
    }

    /// The river at a place; `None` beside it.
    pub fn near(&self, p: Vec2) -> Option<Near> {
        let all = (0..self.stations.len().saturating_sub(1)).filter_map(|k| Some((k, self.beside(k, p)?)));
        let (k, near) = all.min_by(|a, b| a.1.distance.total_cmp(&b.1.distance))?;
        let half = self.between(k, near.along, |s| s.half);
        if near.distance > half {
            return None;
        }
        let speed = self.between(k, near.along, |s| s.speed) * across(near.distance / half);
        let ahead = [0, 1].map(|a| self.between(k, near.along, |s| s.ahead[a]) * speed);
        Some(Near { z: self.between(k, near.along, |s| s.z), flow: ahead })
    }

    /// For each sample of a box, how high the river stands there and whether
    /// it is within its width.
    pub fn tops(&self, ground: &Ground, first: [usize; 2], size: [usize; 2]) -> Vec<Option<(f64, bool)>> {
        let [w, h] = size;
        let mut out = vec![None; w * h];
        if w == 0 || h == 0 {
            return out;
        }
        let mut best = vec![f64::INFINITY; w * h];
        let o = ground.place(first[0], first[1]);
        for k in 0..self.stations.len().saturating_sub(1) {
            let (a, b) = (&self.stations[k], &self.stations[k + 1]);
            let reach = a.half.max(b.half) + PAST;
            let span = |axis: usize| {
                let (lo, hi) = (a.at[axis].min(b.at[axis]) - reach, a.at[axis].max(b.at[axis]) + reach);
                let last = (size[axis] - 1) as f64;
                let on = |v: f64| ((v - o[axis]) / CELL).max(0.0).min(last) as usize;
                on(lo)..=on(hi)
            };
            for r in span(1) {
                for c in span(0) {
                    let p = [o[0] + c as f64 * CELL, o[1] + r as f64 * CELL];
                    let Some(near) = self.beside(k, p) else { continue };
                    let i = r * w + c;
                    if near.distance < best[i] && near.distance <= reach {
                        best[i] = near.distance;
                        let half = self.between(k, near.along, |s| s.half);
                        out[i] = Some((self.between(k, near.along, |s| s.z), near.distance <= half));
                    }
                }
            }
        }
        out
    }
}

/// How fast it is off the middle, `t` of the way to the bank.
pub(crate) fn across(t: f64) -> f64 {
    1.0 - 0.85 * t * t
}

/// The cuts that give a river its bed: every bank stands over the water, the
/// bed goes down all the way, and it is `deep` in the middle. They only dig.
/// Lay them on the ground in turn, then the river.
pub fn dig(ground: &Ground, path: &[Bend], deep: f32) -> Result<Vec<Op>> {
    crate::Shape::River { path: path.to_vec(), deep, speed: 0.0 }.check("river")?;
    let all = stations(path)?;
    // The lowest ground across it, and a little past its banks.
    let low = known(
        all.iter()
            .map(|s| {
                let half = s.half + 2.0 * CELL;
                let n = (half / CELL).ceil() as i32;
                lowest(ground, (-n..=n).map(|k| s.beside(half * f64::from(k) / f64::from(n))))
            })
            .collect(),
    )?;
    let mut top = f64::INFINITY;
    let bed: Vec<f64> = low
        .iter()
        .map(|z| {
            top = top.min(z - FREEBOARD);
            top - f64::from(deep)
        })
        .collect();
    let mut out = Vec::new();
    let mut from = 0;
    while from + 1 < all.len() {
        // A ramp has one width, so a river that widens is dug in stretches.
        let wide = |k: usize| all[k].half;
        let alike = |k: usize| (wide(k) / wide(from)).max(wide(from) / wide(k)) < 1.15;
        let to = (from + 1..all.len())
            .take_while(|&k| k == from + 1 || (alike(k) && k - from < 1_024))
            .last()
            .unwrap_or(from + 1);
        let half = (from..=to).map(wide).fold(f64::INFINITY, f64::min);
        out.push(Op::Ramp(Ramp {
            path: (from..=to).map(|k| [all[k].at[0], all[k].at[1], bed[k]].map(|v| v as f32)).collect(),
            // Its banks end where the water does.
            width: half as f32,
            soft: (half / 2.0) as f32,
            side: Side::Cut,
        }));
        from = to;
    }
    Ok(out)
}

/// World units to the left of a river's middle, for a place `t` of the way to
/// that bank, -1 to 1. On the inner side of a bend tighter than the river is
/// wide the bank comes nearer, or the strip would fold over.
pub(crate) fn beside(s: &Station, t: f64) -> f64 {
    let turned = (s.turn * t.signum() * s.half).max(TIGHT);
    t * s.half * TIGHT / turned
}

/// How calm its waves are, 0 at the bank and in shallows, 1 in the open.
pub(crate) fn calm(depth: f64, shore: f64, height: f64) -> f64 {
    smooth(depth / (2.0 * height + 0.4)) * smooth(shore / (4.0 * height + 0.6))
}
