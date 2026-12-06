//! Colour shares of a picture (docs/apps/studio/visual-bible.md,
//! `reference.sample`): a palette of `n` colours with the share of the
//! picture each covers, a region's mean, and single pixels. Plain RGBA8
//! rows, no GPU and no outside service. Fully transparent pixels are not
//! part of the picture and are left out of every share.

use serde::Serialize;

/// An RGBA8 picture, rows top first.
#[derive(Clone, Copy, Debug)]
pub struct Rgba<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: &'a [u8],
}

/// A rectangle in pixels: `[x, y, w, h]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn from_xywh([x, y, w, h]: [u32; 4]) -> Rect {
        Rect { x, y, w, h }
    }
}

/// One colour of a palette.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Swatch {
    /// `#rrggbb`: the mean of the pixels it covers.
    pub srgb: String,
    /// 0 to 1 of the opaque pixels sampled.
    pub share: f64,
    pub pixels: u64,
}

/// The most colours a palette holds.
pub const PALETTE_MAX: usize = 16;

pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl Rgba<'_> {
    /// The whole picture.
    pub fn all(&self) -> Rect {
        Rect { x: 0, y: 0, w: self.width, h: self.height }
    }

    /// `rect` when it lies inside the picture and is not empty.
    pub fn inside(&self, rect: Rect) -> Result<Rect, String> {
        let fits = rect.w > 0
            && rect.h > 0
            && rect.x.checked_add(rect.w).is_some_and(|r| r <= self.width)
            && rect.y.checked_add(rect.h).is_some_and(|b| b <= self.height);
        if fits {
            Ok(rect)
        } else {
            Err(format!(
                "[{}, {}, {}, {}] is not inside the {}x{} picture",
                rect.x, rect.y, rect.w, rect.h, self.width, self.height
            ))
        }
    }

    /// The pixel at `x, y`, or `None` outside.
    pub fn at(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = ((y as usize) * (self.width as usize) + x as usize) * 4;
        self.pixels.get(i..i + 4).map(|p| [p[0], p[1], p[2], p[3]])
    }

    fn opaque(&self, rect: Rect) -> impl Iterator<Item = [u8; 3]> + '_ {
        (rect.y..rect.y + rect.h)
            .flat_map(move |y| (rect.x..rect.x + rect.w).map(move |x| (x, y)))
            .filter_map(|(x, y)| self.at(x, y))
            .filter(|p| p[3] != 0)
            .map(|p| [p[0], p[1], p[2]])
    }

    /// The mean colour of the opaque pixels in `rect`; `None` when there
    /// are none.
    pub fn mean(&self, rect: Rect) -> Option<String> {
        let mut sum = [0u64; 3];
        let mut n = 0u64;
        for p in self.opaque(rect) {
            for c in 0..3 {
                sum[c] += u64::from(p[c]);
            }
            n += 1;
        }
        (n > 0).then(|| hex(sum.map(|s| ((s + n / 2) / n) as u8)))
    }

    /// At most `n` colours of `rect` with their shares, largest first.
    ///
    /// Deterministic: each pixel falls in a bin of 4 bits a channel; the
    /// `n` fullest bins (ties to the lower bin) seed the palette; every bin
    /// then joins the seed nearest its own mean (ties to the earlier seed),
    /// and a swatch is the mean of the pixels that joined it.
    pub fn palette(&self, rect: Rect, n: usize) -> Vec<Swatch> {
        let n = n.clamp(1, PALETTE_MAX);
        let mut bins = vec![(0u64, [0u64; 3]); 4096];
        let mut total = 0u64;
        for p in self.opaque(rect) {
            let key = (usize::from(p[0] >> 4) << 8) | (usize::from(p[1] >> 4) << 4) | usize::from(p[2] >> 4);
            let bin = &mut bins[key];
            bin.0 += 1;
            for c in 0..3 {
                bin.1[c] += u64::from(p[c]);
            }
            total += 1;
        }
        if total == 0 {
            return Vec::new();
        }
        let mean = |b: &(u64, [u64; 3])| b.1.map(|s| s as f64 / b.0 as f64);
        let mut full: Vec<usize> = (0..bins.len()).filter(|&k| bins[k].0 > 0).collect();
        full.sort_by(|&a, &b| bins[b].0.cmp(&bins[a].0).then(a.cmp(&b)));
        let seeds: Vec<[f64; 3]> = full.iter().take(n).map(|&k| mean(&bins[k])).collect();
        let mut joined = vec![(0u64, [0u64; 3]); seeds.len()];
        for &k in &full {
            let m = mean(&bins[k]);
            let d = |s: &[f64; 3]| (0..3).map(|c| (s[c] - m[c]).powi(2)).sum::<f64>();
            let mut best = 0;
            for (i, s) in seeds.iter().enumerate().skip(1) {
                if d(s) < d(&seeds[best]) {
                    best = i;
                }
            }
            joined[best].0 += bins[k].0;
            for c in 0..3 {
                joined[best].1[c] += bins[k].1[c];
            }
        }
        let mut out: Vec<Swatch> = joined
            .into_iter()
            .filter(|j| j.0 > 0)
            .map(|(count, sum)| Swatch {
                srgb: hex(sum.map(|s| ((s + count / 2) / count) as u8)),
                share: count as f64 / total as f64,
                pixels: count,
            })
            .collect();
        out.sort_by(|a, b| b.pixels.cmp(&a.pixels).then_with(|| a.srgb.cmp(&b.srgb)));
        out
    }
}
