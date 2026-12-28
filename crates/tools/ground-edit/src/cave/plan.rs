//! From a drag to a cave: how deep its floor runs, where it comes out, how a
//! handle changes it, and who fits through it.

use super::{Cave, Dug, LID, P3, Ring, STEP, along, long, runs};
use crate::op::Op;
use crate::query::{Climb, Climber};
use crate::sheet::{Ground, Z_UNITS};
use crate::swath::Swath;
use crate::{Result, bad};

/// How steep the way down is: a Warthog and a player go up it.
const DOWN: f64 = 0.36;
/// The ground over the roof when it is planned, past the least there may be.
const SPARE: f64 = 0.35;
/// How near its floor the open ground is where it starts or comes out.
const FLUSH: f64 = 0.3;
/// How far apart the places are that the ground is looked at.
const FINE: f64 = 0.5;

/// What a drag digs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub width: f32,
    pub height: f32,
    /// [`Cave::room`]. A cave that comes out has none.
    pub room: f32,
    pub rough: f32,
    pub seed: u32,
    /// How much further down it goes than it has to for a roof.
    pub depth: f32,
    /// Comes up to the ground at its far end. One that runs out of a hillside
    /// does so without.
    pub out: bool,
}

impl Plan {
    /// The cave along `points`, from its opening inwards. Its floor is level
    /// from the opening while the ground ahead covers it, or else goes down
    /// until there is ground enough for a roof; it dips under thin ground,
    /// and ends where it comes out of a hillside.
    pub fn cave(&self, id: &str, ground: &Ground, points: &[[f32; 2]]) -> Result<Cave> {
        // A hand shakes: what is less than a quarter of its width is that.
        let mut path: Vec<P3> = Vec::new();
        for p in points {
            let p = [f64::from(p[0]), f64::from(p[1]), 0.0];
            if path.last().is_none_or(|q| long([p[0] - q[0], p[1] - q[1]]) > FINE) {
                path.push(p);
            }
        }
        if path.len() > 2 {
            path = straightened(&path, (f64::from(self.width) * 0.25).max(FINE));
        }
        let whole: f64 = path.windows(2).map(|w| long([w[1][0] - w[0][0], w[1][1] - w[0][1]])).sum();
        if whole < 2.0 {
            return Err(bad("cave", "drag from its opening inwards"));
        }
        let mut spots = along(&path, FINE);
        let step = long([spots[1][0] - spots[0][0], spots[1][1] - spots[0][1]]);
        let off = || bad("cave", "it leaves the ground");
        let over = |p: [f64; 2]| ground.blend_at(p).map(|z| z / Z_UNITS).ok_or_else(off);
        let (half, room) = (f64::from(self.width) / 2.0, f64::from(self.room));
        let room = if self.out || room <= half { 0.0 } else { room };
        let high = f64::from(self.height) + f64::from(self.rough) + LID + SPARE;
        let end = spots[spots.len() - 1];

        // At each place: the ground, the least of it over the whole width,
        // and how much there has to be over the floor.
        let mut mid = Vec::with_capacity(spots.len());
        let mut least = Vec::with_capacity(spots.len());
        let mut need = Vec::with_capacity(spots.len());
        for (i, p) in spots.iter().enumerate() {
            let (a, b) = (spots[i.saturating_sub(1)], spots[(i + 1).min(spots.len() - 1)]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let l = long(d).max(1e-9);
            let far = long([p[0] - end[0], p[1] - end[1]]);
            let wide = (room * room - far * far).max(0.0).sqrt().max(half);
            let side = |s: f64| [p[0] + d[1] / l * s * 1.1, p[1] - d[0] / l * s * 1.1];
            let here = over([p[0], p[1]])?;
            mid.push(here);
            least.push(here.min(over(side(wide))?).min(over(side(-wide))?));
            need.push(high + (wide - half) * 0.5);
        }
        if room > 0.0 {
            // The chamber goes on past the last point.
            let mut last = f64::INFINITY;
            for k in 0..24 {
                let (x, y) = AROUND[k % 6];
                let (x, y) = match k / 6 {
                    0 => (x, y),
                    1 => (-y, x),
                    2 => (-x, -y),
                    _ => (y, -x),
                };
                last = last.min(over([end[0] + x * room, end[1] + y * room])?);
            }
            if let Some(l) = least.last_mut() {
                *l = l.min(last);
            }
        }

        // The way in: over open ground there is no cave yet.
        let level = (0..spots.len()).find(|&i| least[i] - mid[0] >= need[i]);
        if let Some(under) = level {
            let from = (0..under).rev().find(|&i| mid[i] - mid[0] <= FLUSH).unwrap_or(0);
            spots.drain(..from);
            mid.drain(..from);
            least.drain(..from);
            need.drain(..from);
        }
        let n = spots.len();
        let (z0, depth) = (mid[0], f64::from(self.depth).max(0.0));
        let gone = |i: usize| i as f64 * step;
        let mut z: Vec<f64> = match level {
            Some(_) => {
                let under = (0..n).find(|&i| least[i] - z0 >= need[i]).unwrap_or(0);
                (0..n).map(|i| z0 - (DOWN * gone(i.saturating_sub(under))).min(depth)).collect()
            }
            None => (0..n).map(|i| (z0 - DOWN * gone(i)).max(z0 - need[0] - depth)).collect(),
        };
        let covered = |z: &[f64], i: usize| least[i] - z[i] >= need[i] - 1e-6;
        let Some(under) = (0..n).find(|&i| covered(&z, i)) else {
            let more = (need[0] / DOWN + 2.0 * half).max(gone(n - 1) + 1.0);
            return Err(bad("cave", format!("drag it further in: it takes about {more:.0} units to get under the ground here")));
        };

        // Where it comes out, and where it has to go deeper.
        let mut came = None;
        let mut thin = vec![false; n];
        let mut i = under;
        while i < n {
            if covered(&z, i) {
                i += 1;
                continue;
            }
            let back = (i..n).find(|&j| covered(&z, j)).unwrap_or(n);
            if let Some(j) = (i..back).find(|&j| mid[j] <= z[j] + FLUSH) {
                came = Some(j);
                break;
            }
            thin[i..back].fill(true);
            i = back;
        }
        let last = came.unwrap_or(n - 1);
        for (i, z) in z.iter_mut().enumerate().filter(|(i, _)| thin[*i]) {
            *z = z.min(least[i] - need[i]);
        }
        for i in 1..=last {
            z[i] = z[i].min(z[i - 1] + DOWN * step);
        }
        for i in (0..last).rev() {
            z[i] = z[i].min(z[i + 1] + DOWN * step);
        }
        for (i, z) in z.iter_mut().enumerate() {
            *z = z.max(z0 - DOWN * gone(i));
        }
        let mut floor: Vec<P3> = (0..=last).map(|i| [spots[i][0], spots[i][1], z[i]]).collect();
        if let Some(j) = came {
            // In a steep face the way out is between two places.
            let (inside, outside) = (spots[j - 1], spots[j]);
            let level = z[j];
            let (mut lo, mut hi) = (0.0, 1.0);
            let at = |t: f64| [0, 1].map(|k| inside[k] + (outside[k] - inside[k]) * t);
            if mid[j] < level {
                for _ in 0..20 {
                    let t = (lo + hi) / 2.0;
                    if over(at(t))? > level { lo = t } else { hi = t }
                }
            }
            let p = at(hi);
            floor[j] = [p[0], p[1], level.max(over(p)?)];
        } else if self.out {
            let up = mid[last];
            for (i, p) in floor.iter_mut().enumerate() {
                p[2] = p[2].max(up - DOWN * gone(last - i));
            }
            floor[last][2] = up;
        }
        let mut path = straightened(&floor, 0.2);
        let mut loose = 0.4;
        while path.len() > 24 {
            path = straightened(&floor, loose);
            loose *= 2.0;
        }
        Ok(Cave {
            id: id.into(),
            path: path.into_iter().map(super::bits).collect(),
            width: self.width,
            height: self.height,
            room: if came.is_some() { 0.0 } else { room as f32 },
            rough: self.rough,
            seed: self.seed,
        })
    }
}

/// A quarter of a circle of 1.
const AROUND: [(f64, f64); 6] =
    [(1.0, 0.0), (0.966, 0.259), (0.866, 0.5), (0.707, 0.707), (0.5, 0.866), (0.259, 0.966)];

/// The points of `line` it cannot do without, when it may be `loose` off.
fn straightened(line: &[P3], loose: f64) -> Vec<P3> {
    let mut keep = vec![false; line.len()];
    let mut open = vec![[0, line.len() - 1]];
    while let Some([a, b]) = open.pop() {
        (keep[a], keep[b]) = (true, true);
        let d = [0, 1, 2].map(|k| line[b][k] - line[a][k]);
        let len2 = d.iter().map(|v| v * v).sum::<f64>().max(1e-12);
        let away = |i: usize| {
            let v = [0, 1, 2].map(|k| line[i][k] - line[a][k]);
            let t = ((v[0] * d[0] + v[1] * d[1] + v[2] * d[2]) / len2).max(0.0).min(1.0);
            [0, 1, 2].iter().map(|&k| (v[k] - d[k] * t) * (v[k] - d[k] * t)).sum::<f64>().sqrt()
        };
        let worst = (a + 1..b).map(|i| (away(i), i)).max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, i)) = worst.filter(|w| w.0 > loose) {
            open.extend([[a, i], [i, b]]);
        }
    }
    line.iter().zip(keep).filter(|(_, keep)| *keep).map(|(p, _)| *p).collect()
}

impl Cave {
    /// Whether it opens at its first and at its last point.
    pub fn opens(&self, ground: &Ground) -> [bool; 2] {
        let flush = |p: Option<&[f32; 3]>| {
            p.and_then(|p| Some(ground.blend_at([f64::from(p[0]), f64::from(p[1])])? / Z_UNITS - f64::from(p[2])))
                .is_some_and(|up| up.abs() <= STEP)
        };
        [flush(self.path.first()), self.room == 0.0 && flush(self.path.last())]
    }

    /// The cave with point `k` of its path at `to`. An opening stays on the
    /// ground; any other point stays as deep as it is.
    pub fn moved(&self, ground: &Ground, k: usize, to: [f32; 2]) -> Cave {
        let mut out = self.clone();
        let [first, last] = self.opens(ground);
        let open = (k == 0 && first) || (k + 1 == self.path.len() && last);
        if let Some(p) = out.path.get_mut(k) {
            let up = ground.blend_at(to.map(f64::from)).filter(|_| open).map(|z| (z / Z_UNITS) as f32);
            *p = [to[0], to[1], up.unwrap_or(p[2])];
        }
        out
    }

    /// This, as much deeper as it takes to keep a roof where `was` had one:
    /// the same cave when it was lower, or its chamber smaller. Near its
    /// openings the roof may go.
    pub fn under_roof(&self, was: &Cave, ground: &Ground) -> Cave {
        let line: Vec<P3> = self.path.iter().map(|p| p.map(f64::from)).collect();
        if line.len() < 2 {
            return self.clone();
        }
        let (spots, open) = (along(&line, FINE), self.opens(ground));
        let end = spots[spots.len() - 1];
        let wide = |c: &Cave, p: &P3| {
            let (half, room) = (f64::from(c.width) / 2.0, f64::from(c.room));
            let far = long([p[0] - end[0], p[1] - end[1]]);
            (room * room - far * far).max(0.0).sqrt().max(half)
        };
        let top = |c: &Cave, p: &P3| {
            f64::from(c.height) + f64::from(c.rough) + LID + (wide(c, p) - f64::from(c.width) / 2.0) * 0.5
        };
        let inside = (f64::from(was.height) + LID + 1.0) / DOWN;
        let last = spots.len() - 1;
        let mut short = 0.0f64;
        for (i, p) in spots.iter().enumerate() {
            let near = |open: bool, k: usize| open && (k as f64) * FINE < inside;
            if near(open[0], i) || near(open[1], last - i) {
                continue;
            }
            let (a, b) = (spots[i.saturating_sub(1)], spots[(i + 1).min(last)]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let l = long(d).max(1e-9);
            let over = |s: f64| ground.blend_at([p[0] + d[1] / l * s, p[1] - d[0] / l * s]).map(|z| z / Z_UNITS - p[2]);
            let half = wide(self, p) * 1.1;
            let Some(cover) = [0.0, half, -half].into_iter().filter_map(over).reduce(f64::min) else { continue };
            if cover >= top(was, p) {
                short = short.max(top(self, p) + SPARE / 2.0 - cover);
            }
        }
        if short > 0.0 { self.deeper(ground, short as f32) } else { self.clone() }
    }

    /// The cave `by` deeper all along but for its openings: no further, for
    /// each unit from one of them, than a way down goes.
    pub fn deeper(&self, ground: &Ground, by: f32) -> Cave {
        let mut out = self.clone();
        let open = self.opens(ground);
        let mut gone = vec![0.0f64];
        for w in self.path.windows(2) {
            let d = [0, 1].map(|k| f64::from(w[1][k]) - f64::from(w[0][k]));
            gone.push(gone[gone.len() - 1] + long(d));
        }
        let whole = gone[gone.len() - 1];
        for (p, gone) in out.path.iter_mut().zip(gone) {
            let near = |open: bool, d: f64| if open { d } else { f64::INFINITY };
            let room = near(open[0], gone).min(near(open[1], whole - gone)) * DOWN;
            p[2] -= f64::from(by).max(-room).min(room) as f32;
        }
        out
    }

    /// How high it is over the edges of something `wide` in the middle of it.
    pub fn clear(&self, wide: f32) -> f32 {
        let across = f64::from(wide / self.width.max(0.01));
        let (mut a, mut up) = (0.0, f64::from(self.height));
        for m in (2..5).rev() {
            let (b, to) = (super::ACROSS[m], super::UP[m] * f64::from(self.height));
            if across <= b {
                return (up + (to - up) * ((across - a) / (b - a)).max(0.0)) as f32;
            }
            (a, up) = (b, to);
        }
        0.0
    }
}

impl Ground {
    /// What fills in the stretch of cave `id` within `reach` of `path`: up to
    /// its near side it keeps its name, and from its far side on it is a cave
    /// of its own. A part with no opening left, or no roof, is filled in with
    /// it. `None` when the path is nowhere near the cave.
    pub fn cave_without(&self, id: &str, path: &[[f32; 2]], reach: f32) -> Option<Vec<Op>> {
        let dug = self.caves().iter().find(|c| c.cave.id == id)?;
        let line: Vec<P3> = dug.cave.path.iter().map(|p| p.map(f64::from)).collect();
        if path.is_empty() {
            return None;
        }
        let spots = along(&line, FINE);
        // A place inside its walls counts as the middle of it there.
        let onto = |p: &[f32; 2]| {
            let p = p.map(f64::from);
            dug.lining.ring_at(p).map_or(p, |r| [f64::from(r.at[0]), f64::from(r.at[1])])
        };
        let swath = Swath::new(path.iter().map(onto).collect(), 0.0);
        let stays: Vec<bool> = spots.iter().map(|p| swath.near([p[0], p[1]]).distance > f64::from(reach)).collect();
        if stays.iter().all(|s| *s) {
            return None;
        }
        // Whether it has a roof at each place, by the ring nearest to it.
        let rings = dug.lining.rings();
        let far = |p: &P3, r: &Ring| long([p[0] - f64::from(r.at[0]), p[1] - f64::from(r.at[1])]);
        let roofed = |p: &P3| rings.iter().min_by(|a, b| far(p, a).total_cmp(&far(p, b))).is_some_and(|r| r.roofed);
        let roofed: Vec<bool> = spots.iter().map(roofed).collect();
        let mut out = Vec::new();
        let mut number = 2;
        for [mut a, mut b] in runs(&stays) {
            // It is walled off where it has a roof.
            if a > 0 {
                a = (a..=b).find(|&i| roofed[i]).unwrap_or(b);
            }
            if b + 1 < spots.len() {
                b = (a..=b).rev().find(|&i| roofed[i]).unwrap_or(a);
            }
            let under = roofed[a..=b].iter().filter(|r| **r).count();
            if under == b - a + 1 || (under as f64) * FINE < 4.0 * dug.cave.step() {
                continue;
            }
            let id = if out.is_empty() {
                id.to_owned()
            } else {
                let taken = |name: &String| self.caves().iter().any(|c| c.cave.id == *name);
                let free = (number..).map(|k| format!("{id}-{k}")).find(|name| !taken(name))?;
                number += 1;
                free
            };
            out.push(Op::Cave(Cave {
                id,
                path: straightened(&spots[a..=b], 0.2).into_iter().map(super::bits).collect(),
                room: if b + 1 == spots.len() { dug.cave.room } else { 0.0 },
                ..dug.cave.clone()
            }));
        }
        if out.is_empty() {
            out.push(Op::Uncave { id: id.to_owned() });
        }
        Some(out)
    }
}

impl Dug {
    /// Whether `who` goes in and through: by its width, its height, and how
    /// steep the floor is.
    pub fn lets(&self, who: &Climber) -> Climb {
        let say = |ok: Option<bool>, needs: Option<String>| Climb { name: who.name.clone(), ok, needs };
        // A little room either side: the rock is not even.
        if who.width + 0.2 > self.cave.width {
            return say(Some(false), None);
        }
        let Some(tall) = who.tall else { return say(None, Some(format!("how high the {} is", who.name))) };
        if tall > self.cave.clear(who.width) - self.cave.rough * 0.3 {
            return say(Some(false), None);
        }
        let Some(slope) = who.slope else {
            return say(None, Some(format!("the steepest slope the {} climbs", who.name)));
        };
        let steepest = self.lining.rings().windows(2).map(|w| {
            let d = [0, 1, 2].map(|k| f64::from(w[1].at[k]) - f64::from(w[0].at[k]));
            d[2].abs() / long([d[0], d[1]]).max(1e-6)
        });
        say(Some(steepest.fold(0.0, f64::max) <= f64::from(slope).to_radians().tan()), None)
    }
}
