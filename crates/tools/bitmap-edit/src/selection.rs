//! What a selection tool selects, as a mask of the picture's size: a
//! rectangle, an ellipse, a lasso's outline, or the pixels a wand finds.

use serde::{Deserialize, Serialize};

use crate::document::NodeId;
use crate::error::Error;
use crate::mask::Mask;
use crate::rect::Rect;

/// A selection tool's result, as a value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Select {
    All,
    /// The part of `rect` inside the picture.
    Rectangle {
        rect: Rect,
    },
    /// The ellipse that fills the box at (`x`, `y`) of `w` by `h`.
    Ellipse {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        #[serde(default = "yes")]
        smooth: bool,
    },
    /// The outline through `points`, closed. Where it crosses itself, all
    /// that it goes round is selected.
    Lasso {
        points: Vec<[f32; 2]>,
        #[serde(default = "yes")]
        smooth: bool,
    },
    /// The pixels whose every channel is within `tolerance` of the one at
    /// `at`: those joined to it, or every one in the picture. Reads `layer`,
    /// or what the picture shows.
    Wand {
        at: [u32; 2],
        #[serde(default = "tolerance")]
        tolerance: u8,
        #[serde(default = "yes")]
        contiguous: bool,
        #[serde(default)]
        layer: Option<NodeId>,
    },
}

fn yes() -> bool {
    true
}

/// CS4's own.
fn tolerance() -> u8 {
    32
}

/// The rectangle `r`, clipped, of a `width` by `height` picture.
pub fn rectangle(width: u32, height: u32, r: Rect) -> Result<Mask, Error> {
    let mut m = Mask::new(width, height, 0)?;
    let r = r.intersect(m.bounds());
    m.write_changed(r, &vec![255; r.w as usize * r.h as usize])?;
    Ok(m)
}

/// The ellipse in the box at (`x`, `y`) of `w` by `h`.
pub fn ellipse(
    width: u32,
    height: u32,
    [x, y, w, h]: [f32; 4],
    smooth: bool,
) -> Result<Mask, Error> {
    if [x, y, w, h].iter().any(|v| !v.is_finite()) || w <= 0.0 || h <= 0.0 {
        return Err(Error::Params(
            "an ellipse needs a width and a height".to_owned(),
        ));
    }
    let (rx, ry) = (w * 0.5, h * 0.5);
    let (cx, cy) = (x + rx, y + ry);
    scan(width, height, (y, y + h), smooth, &|sy| {
        let t = (sy - cy) / ry;
        let left = 1.0 - t * t;
        if left <= 0.0 {
            return Vec::new();
        }
        let half = rx * left.sqrt();
        vec![(cx - half, cx + half)]
    })
}

/// What the closed outline through `points` goes round.
pub fn lasso(width: u32, height: u32, points: &[[f32; 2]], smooth: bool) -> Result<Mask, Error> {
    if points.len() < 3 || points.iter().flatten().any(|v| !v.is_finite()) {
        return Err(Error::Params(
            "a lasso needs three points or more".to_owned(),
        ));
    }
    let top = points.iter().fold(f32::INFINITY, |m, p| m.min(p[1]));
    let bottom = points.iter().fold(f32::NEG_INFINITY, |m, p| m.max(p[1]));
    scan(width, height, (top, bottom), smooth, &|sy| {
        // Where the outline crosses the line, and which way it goes there.
        let mut hits: Vec<(f32, i32)> = Vec::new();
        for (i, a) in points.iter().enumerate() {
            let b = &points[(i + 1) % points.len()];
            let (lo, hi, way) = if a[1] < b[1] { (a, b, 1) } else { (b, a, -1) };
            if sy >= lo[1] && sy < hi[1] {
                let t = (sy - lo[1]) / (hi[1] - lo[1]);
                hits.push((lo[0] + (hi[0] - lo[0]) * t, way));
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        let (mut turns, mut from) = (0, 0.0);
        for (x, way) in hits {
            if turns == 0 {
                from = x;
            }
            turns += way;
            if turns == 0 {
                out.push((from, x));
            }
        }
        out
    })
}

/// How many lines of each row a smooth edge is measured on.
const LINES: u32 = 8;

/// Fills the spans `spans` gives for a height, over the rows from `rows.0`
/// to `rows.1`: smoothly by the share of each pixel they cover, or whole
/// pixels by their centres.
fn scan(
    width: u32,
    height: u32,
    rows: (f32, f32),
    smooth: bool,
    spans: &dyn Fn(f32) -> Vec<(f32, f32)>,
) -> Result<Mask, Error> {
    let mut out = Mask::new(width, height, 0)?;
    let limit = height as f32;
    let first = rows.0.floor().clamp(0.0, limit) as u32;
    let last = rows.1.ceil().clamp(0.0, limit) as u32;
    let wide = width as f32;
    let mut share = vec![0.0f32; width as usize];
    for y in first..last {
        share.fill(0.0);
        if smooth {
            for k in 0..LINES {
                let sy = y as f32 + (k as f32 + 0.5) / LINES as f32;
                for (a, b) in spans(sy) {
                    cover(&mut share, a.clamp(0.0, wide), b.clamp(0.0, wide));
                }
            }
        } else {
            for (a, b) in spans(y as f32 + 0.5) {
                let a = (a - 0.5).ceil().clamp(0.0, wide) as usize;
                let b = (b - 0.5).ceil().clamp(0.0, wide) as usize;
                if a < b {
                    share[a..b].fill(LINES as f32);
                }
            }
        }
        let row: Vec<u8> = share
            .iter()
            .map(|v| (v / LINES as f32 * 255.0 + 0.5).min(255.0) as u8)
            .collect();
        out.write_changed(Rect::new(0, y, width, 1), &row)?;
    }
    Ok(out)
}

/// Adds the part of each pixel from `a` to `b` (inside the row) covers.
fn cover(row: &mut [f32], a: f32, b: f32) {
    if b <= a {
        return;
    }
    let (i, j) = (a.floor() as usize, b.floor() as usize);
    if i == j {
        row[i] += b - a;
        return;
    }
    row[i] += (i + 1) as f32 - a;
    for v in &mut row[i + 1..j] {
        *v += 1.0;
    }
    if j < row.len() {
        row[j] += b - j as f32;
    }
}

/// The pixels of `rgba` (`width * height`) whose every channel is within
/// `tolerance` of the one at `at`: those joined to it by a side
/// (`contiguous`), or all of them. A clear pixel is like any other clear
/// pixel, whatever colour it hides.
pub fn wand(
    width: u32,
    height: u32,
    rgba: &[u8],
    at: [u32; 2],
    tolerance: u8,
    contiguous: bool,
) -> Result<Mask, Error> {
    let (w, h) = (width as usize, height as usize);
    if rgba.len() != w * h * 4 {
        return Err(Error::Rect(format!(
            "{width}x{height} needs {} bytes, got {}",
            w * h * 4,
            rgba.len()
        )));
    }
    if at[0] >= width || at[1] >= height {
        return Err(Error::Rect(format!(
            "the point {},{} is outside the {width}x{height} picture",
            at[0], at[1]
        )));
    }
    let seed = (at[1] * width + at[0]) as usize;
    let of = |i: usize| &rgba[i * 4..i * 4 + 4];
    let want = of(seed);
    let near = |i: usize| {
        let p = of(i);
        (p[3] == 0 && want[3] == 0) || p.iter().zip(want).all(|(a, b)| a.abs_diff(*b) <= tolerance)
    };
    let mut out = vec![0u8; w * h];
    if contiguous {
        let mut stack = vec![seed];
        out[seed] = 255;
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            let around = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then_some(i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then_some(i + w),
            ];
            for n in around.into_iter().flatten() {
                if out[n] == 0 && near(n) {
                    out[n] = 255;
                    stack.push(n);
                }
            }
        }
    } else {
        for (i, v) in out.iter_mut().enumerate() {
            if near(i) {
                *v = 255;
            }
        }
    }
    Mask::from_bytes(width, height, &out)
}
