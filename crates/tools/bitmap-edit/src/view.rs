//! What the canvas shows of a layer, apart from its pixels: one channel or
//! all, a mip of the chain, and the layer tiled to check its seams. Nothing
//! here edits.

use serde::{Deserialize, Serialize};

use crate::canvas::Canvas;
use crate::error::Error;
use crate::resample::resample;

/// The canvas's channel view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    /// The colour, opaque.
    #[default]
    Rgb,
    /// One channel as grey.
    Red,
    Green,
    Blue,
    Alpha,
    /// The colour blended by its alpha over a checker (drawn under it).
    Checker,
}

impl View {
    pub const ALL: [View; 6] = [
        View::Rgb,
        View::Red,
        View::Green,
        View::Blue,
        View::Alpha,
        View::Checker,
    ];

    pub fn label(self) -> &'static str {
        match self {
            View::Rgb => "RGB",
            View::Red => "R",
            View::Green => "G",
            View::Blue => "B",
            View::Alpha => "A",
            View::Checker => "Alpha over checker",
        }
    }

    /// The pixel as shown: a channel as opaque grey, the colour opaque, or
    /// (the checker) as it is, to be blended over the checker.
    pub fn shown(self, p: [u8; 4]) -> [u8; 4] {
        match self {
            View::Rgb => [p[0], p[1], p[2], 255],
            View::Red => [p[0], p[0], p[0], 255],
            View::Green => [p[1], p[1], p[1], 255],
            View::Blue => [p[2], p[2], p[2], 255],
            View::Alpha => [p[3], p[3], p[3], 255],
            View::Checker => p,
        }
    }

    /// `rgba` (row-major RGBA8) as shown, in place.
    pub fn apply(self, rgba: &mut [u8]) {
        if self == View::Checker {
            return;
        }
        for px in rgba.chunks_exact_mut(4) {
            let s = self.shown([px[0], px[1], px[2], px[3]]);
            px.copy_from_slice(&s);
        }
    }
}

/// `v` wrapped onto `0..n`: the image pixel a point of the tiled preview
/// shows (`n` at least 1).
pub fn wrap(v: i64, n: u32) -> u32 {
    v.rem_euclid(i64::from(n.max(1))) as u32
}

/// The pixel under (`x`, `y`) of the layer tiled without end.
pub fn tiled_pixel(canvas: &Canvas, x: i64, y: i64) -> [u8; 4] {
    canvas.pixel(wrap(x, canvas.width()), wrap(y, canvas.height()))
}

/// How well a layer tiles: the mean difference (0 to 255, over the four
/// channels) between the last column and the first, as the tiled preview
/// puts them side by side, and between the last row and the first; and
/// the same mean between neighbouring columns and rows inside the image.
/// A seam shows where the edge's number is well above the inside's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seams {
    pub across_x: f32,
    pub across_y: f32,
    pub inside_x: f32,
    pub inside_y: f32,
}

fn diff(a: [u8; 4], b: [u8; 4]) -> f32 {
    (0..4)
        .map(|c| (f32::from(a[c]) - f32::from(b[c])).abs())
        .sum::<f32>()
        / 4.0
}

/// The [`Seams`] of a layer.
pub fn seams(canvas: &Canvas) -> Seams {
    let (w, h) = (canvas.width(), canvas.height());
    let mean = |pairs: &mut dyn Iterator<Item = ([u8; 4], [u8; 4])>| {
        let (mut sum, mut n) = (0.0f64, 0u64);
        for (a, b) in pairs {
            sum += f64::from(diff(a, b));
            n += 1;
        }
        if n == 0 { 0.0 } else { (sum / n as f64) as f32 }
    };
    let px = |x: u32, y: u32| canvas.pixel(x, y);
    Seams {
        across_x: mean(&mut (0..h).map(|y| (px(w - 1, y), px(0, y)))),
        across_y: mean(&mut (0..w).map(|x| (px(x, h - 1), px(x, 0)))),
        inside_x: mean(&mut (0..h).flat_map(|y| (1..w).map(move |x| (y, x))).map(|(y, x)| (px(x - 1, y), px(x, y)))),
        inside_y: mean(&mut (1..h).flat_map(|y| (0..w).map(move |x| (y, x))).map(|(y, x)| (px(x, y - 1), px(x, y)))),
    }
}

/// How many levels a full mip chain of `w` by `h` has (mip 0 included).
pub fn mip_levels(w: u32, h: u32) -> u32 {
    32 - w.max(h).max(1).leading_zeros()
}

/// Mip `level` of a layer, each level the box-filtered half of the one
/// above it (in linear light, colour weighted by alpha; a side stops at
/// one pixel): its size and pixels. Level 0 is the layer.
pub fn mip(canvas: &Canvas, level: u32) -> Result<(u32, u32, Vec<u8>), Error> {
    let (mut w, mut h, mut rgba) = (canvas.width(), canvas.height(), canvas.to_rgba());
    for _ in 0..level.min(mip_levels(w, h) - 1) {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        rgba = resample(&rgba, w, h, nw, nh)?;
        (w, h) = (nw, nh);
    }
    Ok((w, h, rgba))
}
