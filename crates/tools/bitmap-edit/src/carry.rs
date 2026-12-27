//! Taking a picture's pixels along when the faces that show them are moved
//! on it (docs/tools/bitmap-edit/picture-document.md, "Taking pixels
//! along"): what a face showed at its old place is painted at its new one,
//! so the model looks as it did.
//!
//! Each pixel of the new place is read back through its face from where it
//! lay. A move by whole pixels copies them; a turn or a size reads between
//! them. The rings round a piece get its nearest pixel, since the game reads
//! a little past an edge. What other faces show is never painted over, and
//! what lies at the old place is left there.

use std::collections::HashMap;

use crate::canvas::check_size;
use crate::error::Error;
use crate::pad::{MAX_PAD, NONE, homes};

/// A face of more pictures than this has every pixel in too many places.
const MOST_TILES: f64 = 16.0;
/// Closer to a pixel's middle than this is on it.
const ON: f64 = 1e-3;
/// Most places read each way for a pixel of a face that was made smaller.
const MOST_READS: f64 = 8.0;

/// A triangle that lies somewhere else than it did, by the shares of the
/// picture its corners were and are at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub was: [[f32; 2]; 3],
    pub now: [[f32; 2]; 3],
}

/// What the numbers of a picture are.
#[derive(Clone, Copy, Debug)]
pub enum Holds<'a> {
    /// Colours, or any that mean the same whichever way a face lies.
    Colours,
    /// Which way the surface looks, along the picture: these turn with it.
    Bumps,
    /// The same, each the number (in every channel) of one of these.
    Table(&'a [[u8; 4]; 256]),
}

/// A picture with what moved painted at its new place.
#[derive(Clone, Debug, PartialEq)]
pub struct Carried {
    pub rgba: Vec<u8>,
    /// How many pixels of what moved lie on other faces. Those kept theirs.
    pub kept: usize,
}

type P = [f64; 2];

/// Where a pixel is read from: `[a, b, c]` a row.
#[derive(Clone, Copy)]
struct Back([[f64; 3]; 2]);

impl Back {
    /// What takes the corners `now` to `was`, in pixels.
    fn new(now: &[P; 3], was: &[P; 3]) -> Option<Self> {
        let d = |t: &[P; 3], n: usize| [t[n][0] - t[0][0], t[n][1] - t[0][1]];
        let (a, b) = (d(now, 1), d(now, 2));
        let det = a[0] * b[1] - a[1] * b[0];
        if !(det.abs() > 1e-9) {
            return None;
        }
        let (p, q) = (d(was, 1), d(was, 2));
        Some(Self([0, 1].map(|i| {
            let x = (p[i] * b[1] - q[i] * a[1]) / det;
            let y = (q[i] * a[0] - p[i] * b[0]) / det;
            [x, y, was[0][i] - x * now[0][0] - y * now[0][1]]
        })))
    }

    fn at(&self, p: P) -> P {
        self.0.map(|r| r[0] * p[0] + r[1] * p[1] + r[2])
    }

    /// How a direction along the picture turns when a face goes from its old
    /// place to its new one. Nothing turns that had no room there.
    fn turn(&self) -> [[f64; 2]; 2] {
        let [[a, b, _], [c, d, _]] = self.0;
        let det = a * d - b * c;
        if det.abs() < 1e-9 {
            return [[1.0, 0.0], [0.0, 1.0]];
        }
        // The way back is a turn, or a turn of its mirror; the way there is
        // that the other way round.
        if det > 0.0 {
            let (s, c) = (c - b).atan2(a + d).sin_cos();
            [[c, s], [-s, c]]
        } else {
            let (s, c) = (c + b).atan2(a - d).sin_cos();
            [[c, s], [s, -c]]
        }
    }

    /// How many places to read each way so that no pixel is passed over.
    fn reads(&self) -> u32 {
        let long = [0, 1].map(|k| self.0[0][k].hypot(self.0[1][k]));
        (long[0].max(long[1]).min(MOST_READS) - ON).ceil().max(1.0) as u32
    }
}

/// The pixels whose middles `t` holds, those on its edges too.
fn pixels(t: &[P; 3], most: f64, mut each: impl FnMut(i64, i64)) {
    let end = |i: usize| (t[0][i].min(t[1][i]).min(t[2][i]), t[0][i].max(t[1][i]).max(t[2][i]));
    let ((x0, x1), (y0, y1)) = (end(0), end(1));
    if !((x1 - x0) * (y1 - y0) <= most) {
        return;
    }
    let side = |a: P, b: P, q: P| (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]);
    if side(t[0], t[1], t[2]).abs() <= 1e-9 {
        return;
    }
    for y in y0.floor() as i64..y1.ceil() as i64 {
        for x in x0.floor() as i64..x1.ceil() as i64 {
            let q = [x as f64 + 0.5, y as f64 + 0.5];
            let s = [side(t[0], t[1], q), side(t[1], t[2], q), side(t[2], t[0], q)];
            if s.iter().all(|v| *v >= -1e-6) || s.iter().all(|v| *v <= 1e-6) {
                each(x, y);
            }
        }
    }
}

/// Reads a picture between its pixels. It goes round at its edges.
struct Source<'a> {
    w: i64,
    h: i64,
    rgba: &'a [u8],
    holds: Holds<'a>,
    /// The number in the table nearest to a colour, once it was looked up.
    known: HashMap<[u8; 4], u8>,
}

impl Source<'_> {
    fn stored(&self, x: i64, y: i64) -> [u8; 4] {
        let at = (y.rem_euclid(self.h) * self.w + x.rem_euclid(self.w)) as usize * 4;
        [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2], self.rgba[at + 3]]
    }

    fn value(&self, x: i64, y: i64) -> [f64; 4] {
        let p = self.stored(x, y);
        match self.holds {
            Holds::Table(of) => of[usize::from(p[0])],
            _ => p,
        }
        .map(f64::from)
    }

    fn between(&self, p: P) -> [f64; 4] {
        let q = p.map(|v| v - 0.5);
        let lo = q.map(f64::floor);
        let part = [0, 1].map(|i| q[i] - lo[i]);
        let mut out = [0.0; 4];
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let share = [dx, dy].iter().zip(part).map(|(d, f)| if *d == 1 { f } else { 1.0 - f }).product::<f64>();
            if share > 0.0 {
                let v = self.value(lo[0] as i64 + dx, lo[1] as i64 + dy);
                (0..4).for_each(|c| out[c] += v[c] * share);
            }
        }
        out
    }

    /// What the pixel at `x`, `y` of a face shows that is read through
    /// `back`.
    fn read(&mut self, back: &Back, turn: &[[f64; 2]; 2], x: i64, y: i64) -> [u8; 4] {
        let reads = back.reads();
        let middle = back.at([x as f64 + 0.5, y as f64 + 0.5]);
        let turns = !matches!(self.holds, Holds::Colours) && (turn[0][0] - 1.0).abs() + turn[0][1].abs() + (turn[1][1] - 1.0).abs() > 1e-6;
        let whole = middle.map(|v| v - 0.5);
        if reads == 1 && !turns && whole.iter().all(|v| (v - v.round()).abs() < ON) {
            return self.stored(whole[0].round() as i64, whole[1].round() as i64);
        }
        let mut sum = [0.0; 4];
        for n in 0..reads * reads {
            let part = |k: u32| (f64::from(k) + 0.5) / f64::from(reads);
            let v = self.between(back.at([x as f64 + part(n % reads), y as f64 + part(n / reads)]));
            (0..4).for_each(|c| sum[c] += v[c]);
        }
        let mut v = sum.map(|s| s / f64::from(reads * reads));
        if !matches!(self.holds, Holds::Colours) {
            let n = [0, 1, 2].map(|c| v[c] / 127.5 - 1.0);
            let n = [turn[0][0] * n[0] + turn[0][1] * n[1], turn[1][0] * n[0] + turn[1][1] * n[1], n[2]];
            let long = n.iter().map(|c| c * c).sum::<f64>().sqrt();
            // Two that look opposite ways have nothing between them.
            let n = if long > 1e-3 { n.map(|c| c / long) } else { [0.0, 0.0, 1.0] };
            (0..3).for_each(|c| v[c] = (n[c] + 1.0) * 127.5);
        }
        let v = v.map(|c| c.round().clamp(0.0, 255.0) as u8);
        match self.holds {
            Holds::Table(of) => [*self.known.entry(v).or_insert_with(|| nearest(of, v)); 4],
            _ => v,
        }
    }
}

/// The number in `of` of what is nearest to `v`, and as clear as it is.
pub fn nearest(of: &[[u8; 4]; 256], v: [u8; 4]) -> u8 {
    let far = |e: &[u8; 4]| {
        let apart: u32 = (0..3).map(|c| u32::from(e[c].abs_diff(v[c])).pow(2)).sum();
        apart + if (e[3] < 128) == (v[3] < 128) { 0 } else { 1 << 20 }
    };
    (0..=255u8).min_by_key(|n| far(&of[usize::from(*n)])).unwrap_or(0)
}

/// `rgba`, a picture of `w` by `h`, with what the `moved` faces showed at
/// their old places painted at their new ones, and `room` rings of pixels
/// round it. `stay` are the other faces that show the picture: what they
/// show stays.
pub fn carry(w: u32, h: u32, rgba: &[u8], moved: &[Moved], stay: &[[[f32; 2]; 3]], room: u32, holds: Holds<'_>) -> Result<Carried, Error> {
    check_size(w, h)?;
    let cells = w as usize * h as usize;
    if rgba.len() != cells * 4 {
        return Err(Error::Rect(format!("{w}x{h} needs {} bytes, got {}", cells * 4, rgba.len())));
    }
    if room > MAX_PAD {
        return Err(Error::Params(format!("{room} rings is more than {MAX_PAD}")));
    }
    let corners = moved.iter().flat_map(|m| m.was.iter().chain(&m.now)).chain(stay.iter().flatten());
    if corners.flatten().any(|v| !v.is_finite()) {
        return Err(Error::Params("a corner is nowhere".to_owned()));
    }
    let size = [f64::from(w), f64::from(h)];
    let most = MOST_TILES * size[0] * size[1];
    let laid = |t: &[[f32; 2]; 3]| t.map(|p| [0, 1].map(|i| f64::from(p[i]) * size[i]));
    let cell = |x: i64, y: i64| (y.rem_euclid(i64::from(h)) * i64::from(w) + x.rem_euclid(i64::from(w))) as usize;

    let mut theirs = vec![false; cells];
    for t in stay {
        pixels(&laid(t), most, |x, y| theirs[cell(x, y)] = true);
    }
    // Which face each pixel is on, and which copy of the picture that is.
    let mut on: Vec<Option<(u32, i64, i64)>> = vec![None; cells];
    let backs: Vec<Option<(Back, [[f64; 2]; 2])>> = moved
        .iter()
        .map(|m| Back::new(&laid(&m.now), &laid(&m.was)).map(|b| (b, b.turn())))
        .collect();
    for (n, m) in moved.iter().enumerate().filter(|(n, _)| backs[*n].is_some()) {
        pixels(&laid(&m.now), most, |x, y| {
            on[cell(x, y)].get_or_insert((n as u32, x, y));
        });
    }

    let mut source = Source { w: i64::from(w), h: i64::from(h), rgba, holds, known: HashMap::new() };
    let mut out = rgba.to_vec();
    let mut kept = 0;
    let mut paint = vec![None; cells];
    for (at, on) in on.iter().enumerate() {
        let Some((n, x, y)) = *on else { continue };
        let Some((back, turn)) = &backs[n as usize] else { continue };
        let v = source.read(back, turn, x, y);
        paint[at] = Some(v);
        if theirs[at] {
            kept += 1;
        } else {
            out[at * 4..at * 4 + 4].copy_from_slice(&v);
        }
    }
    if room > 0 {
        let known: Vec<bool> = paint.iter().map(Option::is_some).collect();
        let near = homes(w, h, &known, room, true);
        // The game reads a pixel past their edges too.
        let beside = homes(w, h, &theirs, 1, true);
        for (at, from) in near.iter().enumerate().filter(|(at, from)| **from != NONE && !known[*at]) {
            if beside[at] == NONE && let Some(v) = paint[*from as usize] {
                out[at * 4..at * 4 + 4].copy_from_slice(&v);
            }
        }
    }
    Ok(Carried { rgba: out, kept })
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
