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
pub enum Holds {
    /// Colours, or any that mean the same whichever way a face lies.
    Colours,
    /// Which way the surface looks, along the picture: these turn with it.
    Bumps,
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

/// Pixels added up: each number, and the colours by their alpha.
#[derive(Default)]
struct Sum {
    plain: [f64; 4],
    colour: [f64; 3],
}

/// Reads a picture between its pixels. It goes round at its edges.
struct Source<'a> {
    w: i64,
    h: i64,
    rgba: &'a [u8],
    holds: Holds,
    /// The alpha is how clear a pixel is, so a clear one has no colour to
    /// give.
    clear: bool,
}

impl Source<'_> {
    fn stored(&self, x: i64, y: i64) -> [u8; 4] {
        let at = (y.rem_euclid(self.h) * self.w + x.rem_euclid(self.w)) as usize * 4;
        [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2], self.rgba[at + 3]]
    }

    fn value(&self, x: i64, y: i64) -> [f64; 4] {
        self.stored(x, y).map(f64::from)
    }

    /// Adds `v` to `sum`, `share` of it: its colour by how much of that
    /// there is.
    fn add(&self, sum: &mut Sum, v: [f64; 4], share: f64) {
        (0..4).for_each(|c| sum.plain[c] += v[c] * share);
        (0..3).for_each(|c| sum.colour[c] += v[c] * v[3] * share);
    }

    /// What was added up, all of it `whole` shares.
    fn mean(&self, sum: &Sum, whole: f64) -> [f64; 4] {
        let mut v = sum.plain.map(|s| s / whole);
        if self.clear && sum.plain[3] > 0.0 {
            (0..3).for_each(|c| v[c] = sum.colour[c] / sum.plain[3]);
        }
        v
    }

    fn between(&self, p: P) -> [f64; 4] {
        let q = p.map(|v| v - 0.5);
        let lo = q.map(f64::floor);
        let part = [0, 1].map(|i| q[i] - lo[i]);
        let mut sum = Sum::default();
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let share = [dx, dy].iter().zip(part).map(|(d, f)| if *d == 1 { f } else { 1.0 - f }).product::<f64>();
            if share > 0.0 {
                self.add(&mut sum, self.value(lo[0] as i64 + dx, lo[1] as i64 + dy), share);
            }
        }
        self.mean(&sum, 1.0)
    }

    /// What the pixel at `x`, `y` of a face shows that is read through
    /// `back`.
    fn read(&self, back: &Back, turn: &[[f64; 2]; 2], x: i64, y: i64) -> [u8; 4] {
        let reads = back.reads();
        let middle = back.at([x as f64 + 0.5, y as f64 + 0.5]);
        let turns = !matches!(self.holds, Holds::Colours) && (turn[0][0] - 1.0).abs() + turn[0][1].abs() + (turn[1][1] - 1.0).abs() > 1e-6;
        let whole = middle.map(|v| v - 0.5);
        if reads == 1 && !turns && whole.iter().all(|v| (v - v.round()).abs() < ON) {
            return self.stored(whole[0].round() as i64, whole[1].round() as i64);
        }
        let mut sum = Sum::default();
        for n in 0..reads * reads {
            let part = |k: u32| (f64::from(k) + 0.5) / f64::from(reads);
            let v = self.between(back.at([x as f64 + part(n % reads), y as f64 + part(n / reads)]));
            self.add(&mut sum, v, 1.0);
        }
        let mut v = self.mean(&sum, f64::from(reads * reads));
        if !matches!(self.holds, Holds::Colours) {
            let n = [0, 1, 2].map(|c| v[c] / 127.5 - 1.0);
            let n = [turn[0][0] * n[0] + turn[0][1] * n[1], turn[1][0] * n[0] + turn[1][1] * n[1], n[2]];
            let long = n.iter().map(|c| c * c).sum::<f64>().sqrt();
            // Two that look opposite ways have nothing between them.
            let n = if long > 1e-3 { n.map(|c| c / long) } else { [0.0, 0.0, 1.0] };
            (0..3).for_each(|c| v[c] = (n[c] + 1.0) * 127.5);
        }
        v.map(|c| c.round().clamp(0.0, 255.0) as u8)
    }
}

/// `rgba`, a picture of `w` by `h`, with what the `moved` faces showed at
/// their old places painted at their new ones, and `room` rings of pixels
/// round it. `stay` are the other faces that show the picture: what they
/// show stays.
pub fn carry(w: u32, h: u32, rgba: &[u8], moved: &[Moved], stay: &[[[f32; 2]; 3]], room: u32, holds: Holds) -> Result<Carried, Error> {
    let plan = Plan::new(w, h, moved, stay, room)?;
    Ok(Carried { rgba: plan.paint(rgba, holds, false)?, kept: plan.kept })
}

/// Which pixels of a picture what moved is painted on, and where each is
/// read: the same for every layer of it.
pub(crate) struct Plan {
    w: u32,
    h: u32,
    /// For each moved face that has a place, the way back to its old one.
    backs: Vec<Option<(Back, [[f64; 2]; 2])>>,
    /// The pixels on a moved face: where, which face, and which copy of the
    /// picture.
    on: Vec<(usize, u32, i64, i64)>,
    /// Those of `on` that other faces show.
    theirs: Vec<bool>,
    /// The pixels round them, each with the one of `on` it is like.
    rings: Vec<(usize, usize)>,
    /// How many pixels of what moved lie on other faces.
    pub(crate) kept: usize,
}

impl Plan {
    pub(crate) fn new(w: u32, h: u32, moved: &[Moved], stay: &[[[f32; 2]; 3]], room: u32) -> Result<Plan, Error> {
        check_size(w, h)?;
        let cells = w as usize * h as usize;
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

        let known: Vec<bool> = on.iter().map(Option::is_some).collect();
        let on: Vec<(usize, u32, i64, i64)> = on.iter().enumerate().filter_map(|(at, on)| on.map(|(n, x, y)| (at, n, x, y))).collect();
        let mut rings = Vec::new();
        if room > 0 {
            let mut nth = vec![0; cells];
            for (i, (at, ..)) in on.iter().enumerate() {
                nth[*at] = i;
            }
            let near = homes(w, h, &known, room, true);
            // The game reads a pixel past their edges too.
            let beside = homes(w, h, &theirs, 1, true);
            for (at, from) in near.iter().enumerate().filter(|(at, from)| **from != NONE && !known[*at]) {
                if beside[at] == NONE {
                    rings.push((at, nth[*from as usize]));
                }
            }
        }
        let theirs: Vec<bool> = on.iter().map(|(at, ..)| theirs[*at]).collect();
        let kept = theirs.iter().filter(|t| **t).count();
        Ok(Plan { w, h, backs, on, theirs, rings, kept })
    }

    /// `rgba`, a layer of the picture, with what moved painted at its new
    /// place. Its alpha is how `clear` a pixel is, or a number of its own.
    pub(crate) fn paint(&self, rgba: &[u8], holds: Holds, clear: bool) -> Result<Vec<u8>, Error> {
        let (w, h) = (self.w, self.h);
        let bytes = w as usize * h as usize * 4;
        if rgba.len() != bytes {
            return Err(Error::Rect(format!("{w}x{h} needs {bytes} bytes, got {}", rgba.len())));
        }
        let source = Source { w: i64::from(w), h: i64::from(h), rgba, holds, clear };
        let read = |&(at, n, x, y): &(usize, u32, i64, i64)| match &self.backs[n as usize] {
            Some((back, turn)) => source.read(back, turn, x, y),
            None => source.stored((at % w as usize) as i64, (at / w as usize) as i64),
        };
        let paint: Vec<[u8; 4]> = self.on.iter().map(read).collect();
        let mut out = rgba.to_vec();
        let mut put = |at: usize, v: &[u8; 4]| out[at * 4..at * 4 + 4].copy_from_slice(v);
        for (((at, ..), v), _) in self.on.iter().zip(&paint).zip(&self.theirs).filter(|(_, theirs)| !**theirs) {
            put(*at, v);
        }
        for (at, from) in &self.rings {
            put(*at, &paint[*from]);
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
