//! A mask: one byte a pixel, 0 (none of it) to 255 (all of it), in the
//! canvas's shared tiles. The selection is one, and a layer can have one.

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::rect::Rect;
use crate::resample::resample;
use crate::tiles::Tiles;

/// How much of each pixel something covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask(Tiles<1>);

/// How a new selection meets the one there is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
}

/// Furthest [`Mask::grown`] moves an edge, in pixels.
pub const MAX_GROW: i32 = 500;

/// Largest radius [`Mask::feathered`] takes, in pixels.
pub const MAX_FEATHER: f32 = 250.0;

impl Mask {
    /// A mask of one value.
    pub fn new(width: u32, height: u32, value: u8) -> Result<Mask, Error> {
        Ok(Mask(Tiles::new(width, height, [value])?))
    }

    /// A mask of `width * height` bytes, row-major.
    pub fn from_bytes(width: u32, height: u32, bytes: &[u8]) -> Result<Mask, Error> {
        Ok(Mask(Tiles::from_bytes(width, height, bytes)?))
    }

    pub fn width(&self) -> u32 {
        self.0.width()
    }

    pub fn height(&self) -> u32 {
        self.0.height()
    }

    pub fn bounds(&self) -> Rect {
        self.0.bounds()
    }

    /// The value at (`x`, `y`); 0 outside.
    pub fn value(&self, x: u32, y: u32) -> u8 {
        self.0.get(x, y)[0]
    }

    /// `r` clipped to the mask and its values, row-major.
    pub fn read_rect(&self, r: Rect) -> (Rect, Vec<u8>) {
        self.0.read_rect(r)
    }

    /// Every value, row-major.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.read_rect(self.bounds()).1
    }

    /// Writes `bytes` (`r.w * r.h`) into `r`, which must lie inside the
    /// mask, copying only the tiles whose values change. Returns the
    /// rectangle over what changed.
    pub fn write_changed(&mut self, r: Rect, bytes: &[u8]) -> Result<Rect, Error> {
        self.0.write_changed(r, bytes)
    }

    /// The tiles whose allocation differs from `other`'s.
    pub fn changed_tiles(&self, other: &Mask) -> Vec<(u32, u32)> {
        self.0.changed_tiles(&other.0)
    }

    /// The union of the changed tiles' rectangles.
    pub fn changed_rect(&self, other: &Mask) -> Rect {
        self.0.changed_rect(&other.0)
    }

    pub(crate) fn count_into(&self, into: &mut std::collections::BTreeMap<usize, usize>) {
        self.0.count_into(into);
    }

    /// The tiles `r` overlaps, each clipped to `r`.
    pub(crate) fn parts(&self, r: Rect) -> Vec<Rect> {
        self.0
            .tiles_in(r)
            .into_iter()
            .map(|(tx, ty)| self.0.tile_rect(tx, ty).intersect(r))
            .collect()
    }

    /// The smallest rectangle holding every value that is not 0.
    pub fn covered(&self) -> Rect {
        let mut out = Rect::default();
        for part in self.parts(self.bounds()) {
            let (_, v) = self.read_rect(part);
            for (y, row) in (part.y..).zip(v.chunks_exact(part.w as usize)) {
                let first = row.iter().position(|v| *v > 0);
                let last = row.iter().rposition(|v| *v > 0);
                if let (Some(a), Some(b)) = (first, last) {
                    out = out.union(Rect::new(part.x + a as u32, y, (b - a) as u32 + 1, 1));
                }
            }
        }
        out
    }

    /// Whether every value is 0.
    pub fn is_empty(&self) -> bool {
        self.covered().is_empty()
    }

    /// Every value `f` of it, tile by tile.
    fn map(&self, f: impl Fn(u8) -> u8) -> Mask {
        let mut out = self.clone();
        for part in self.parts(self.bounds()) {
            let (_, mut v) = self.read_rect(part);
            for v in &mut v {
                *v = f(*v);
            }
            // The part is a tile of the mask and the length is its own.
            let _ = out.write_changed(part, &v);
        }
        out
    }

    /// What this one leaves out.
    pub fn inverted(&self) -> Mask {
        self.map(|v| 255 - v)
    }

    /// `other` (of the same size) put with this one by `how`.
    pub fn combined(&self, other: &Mask, how: Combine) -> Result<Mask, Error> {
        if self.bounds() != other.bounds() {
            return Err(Error::Size("the masks are not of one size".to_owned()));
        }
        if how == Combine::Replace {
            return Ok(other.clone());
        }
        let mut out = self.clone();
        for part in self.parts(self.bounds()) {
            let (_, mut a) = self.read_rect(part);
            let (_, b) = other.read_rect(part);
            for (a, b) in a.iter_mut().zip(b) {
                *a = match how {
                    Combine::Replace => b,
                    Combine::Add => (*a).max(b),
                    Combine::Subtract => (*a).min(255 - b),
                    Combine::Intersect => (*a).min(b),
                };
            }
            out.write_changed(part, &a)?;
        }
        Ok(out)
    }

    /// The edge (where the value is half) moved out by `by` pixels every
    /// way, or in when `by` is negative. The picture's own edge does not
    /// move in: what is past it counts as covered as the pixels beside it.
    pub fn grown(&self, by: i32) -> Result<Mask, Error> {
        if by.unsigned_abs() > MAX_GROW.unsigned_abs() {
            return Err(Error::Params(format!(
                "a selection grows by up to {MAX_GROW} pixels, not {by}"
            )));
        }
        match by {
            0 => Ok(self.clone()),
            1.. => self.spread(by as u32),
            _ => Ok(self.inverted().spread(by.unsigned_abs())?.inverted()),
        }
    }

    fn spread(&self, by: u32) -> Result<Mask, Error> {
        let area = self.covered().expand(by + 1).intersect(self.bounds());
        if area.is_empty() {
            return Ok(self.clone());
        }
        let (_, mut v) = self.read_rect(area);
        let inside: Vec<bool> = v.iter().map(|v| *v >= 128).collect();
        let far = squared_distances(&inside, area.w as usize, area.h as usize);
        for (v, d) in v.iter_mut().zip(far) {
            let c = (f64::from(by) + 1.0 - d.sqrt()).clamp(0.0, 1.0);
            *v = (*v).max((c * 255.0 + 0.5) as u8);
        }
        let mut out = self.clone();
        out.write_changed(area, &v)?;
        Ok(out)
    }

    /// The edge softened over about `radius` pixels each side: a Gaussian
    /// of that deviation, by three box blurs of whole numbers. The
    /// picture's own edge stays as covered as it is.
    pub fn feathered(&self, radius: f32) -> Result<Mask, Error> {
        if !(radius.is_finite() && (0.0..=MAX_FEATHER).contains(&radius)) {
            return Err(Error::Params(format!(
                "a feather of {radius} is not in 0 to {MAX_FEATHER}"
            )));
        }
        let boxes = box_radii(radius);
        let reach: u32 = boxes.iter().sum::<usize>() as u32;
        let area = self.covered().expand(reach).intersect(self.bounds());
        if reach == 0 || area.is_empty() {
            return Ok(self.clone());
        }
        let (_, v) = self.read_rect(area);
        let (w, h) = (area.w as usize, area.h as usize);
        let mut fine: Vec<u32> = v.into_iter().map(|v| u32::from(v) << 8).collect();
        for r in boxes {
            fine = blur_rows(&fine, w, r);
        }
        fine = turned(&fine, w);
        for r in boxes {
            fine = blur_rows(&fine, h, r);
        }
        fine = turned(&fine, h);
        let v: Vec<u8> = fine
            .into_iter()
            .map(|v| ((v + 128) >> 8).min(255) as u8)
            .collect();
        let mut out = self.clone();
        out.write_changed(area, &v)?;
        Ok(out)
    }

    /// The mask resampled to another size.
    pub fn resized(&self, width: u32, height: u32) -> Result<Mask, Error> {
        // As the alpha of a black picture, which resampling keeps linear.
        let rgba: Vec<u8> = self
            .to_bytes()
            .into_iter()
            .flat_map(|v| [0, 0, 0, v])
            .collect();
        let out = resample(&rgba, self.width(), self.height(), width, height)?;
        let v: Vec<u8> = out.chunks_exact(4).map(|p| p[3]).collect();
        Mask::from_bytes(width, height, &v)
    }
}

/// The radii of three box blurs that together make about a Gaussian of the
/// deviation `sigma`.
fn box_radii(sigma: f32) -> [usize; 3] {
    let s = f64::from(sigma);
    let ideal = (4.0 * s * s + 1.0).sqrt() as usize;
    let low = if ideal.is_multiple_of(2) {
        ideal - 1
    } else {
        ideal
    };
    let l = low as f64;
    let m = ((12.0 * s * s - 3.0 * l * l - 12.0 * l - 9.0) / (-4.0 * l - 4.0)).round();
    [0.0, 1.0, 2.0].map(|i| {
        let width = if i < m { low } else { low + 2 };
        (width - 1) / 2
    })
}

/// Each row of `v` (`w` long) averaged over `r` each side, the ends
/// repeated past themselves.
fn blur_rows(v: &[u32], w: usize, r: usize) -> Vec<u32> {
    if r == 0 {
        return v.to_vec();
    }
    let n = (2 * r + 1) as u32;
    let mut out = Vec::with_capacity(v.len());
    for row in v.chunks_exact(w) {
        let at = |i: usize| row[i.saturating_sub(r).min(w - 1)];
        // `at(i)` is the value at `i - r`.
        let mut sum: u32 = (0..=2 * r).map(at).sum();
        for x in 0..w {
            out.push((sum + n / 2) / n);
            sum = sum + at(x + 2 * r + 1) - at(x);
        }
    }
    out
}

/// `v` (rows `w` long) with its rows as columns.
fn turned(v: &[u32], w: usize) -> Vec<u32> {
    let h = v.len() / w;
    let mut out = Vec::with_capacity(v.len());
    for x in 0..w {
        for y in 0..h {
            out.push(v[y * w + x]);
        }
    }
    out
}

/// For each pixel, the square of the distance to the nearest one that is
/// `inside` (huge when none is): the exact transform, a pass down the
/// columns, then the lower envelope of a parabola per pixel along each row.
fn squared_distances(inside: &[bool], w: usize, h: usize) -> Vec<f64> {
    const FAR: f64 = 1e18;
    let mut down = vec![FAR; w * h];
    for x in 0..w {
        let mut d = FAR;
        for y in 0..h {
            d = if inside[y * w + x] { 0.0 } else { d + 1.0 };
            down[y * w + x] = d;
        }
        let mut d = FAR;
        for y in (0..h).rev() {
            d = if inside[y * w + x] { 0.0 } else { d + 1.0 };
            down[y * w + x] = down[y * w + x].min(d);
        }
    }
    let mut out = vec![FAR; w * h];
    // The parabolas in force, and where each takes over from the last.
    let mut at: Vec<(usize, f64)> = Vec::with_capacity(w);
    for y in 0..h {
        let g = &down[y * w..(y + 1) * w];
        let f = |x: usize| g[x] * g[x];
        at.clear();
        for q in (0..w).filter(|q| g[*q] < FAR) {
            let mut from = f64::NEG_INFINITY;
            while let Some(&(p, start)) = at.last() {
                let (fp, fq) = (f(p) + (p * p) as f64, f(q) + (q * q) as f64);
                let meet = (fq - fp) / (2.0 * (q - p) as f64);
                if meet > start {
                    from = meet;
                    break;
                }
                at.pop();
            }
            at.push((q, from));
        }
        let mut k = 0;
        for x in 0..w {
            while k + 1 < at.len() && at[k + 1].1 <= x as f64 {
                k += 1;
            }
            if let Some(&(p, _)) = at.get(k) {
                let d = x.abs_diff(p) as f64;
                out[y * w + x] = d * d + f(p);
            }
        }
    }
    out
}
