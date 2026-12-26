//! The Textures tool's brush and eraser, a round stamp repeated along a
//! stroke, with the shape and the spacing [`crate::PaintBrush`] shares. A
//! clone stamp is the same stamp reading its colour from another place
//! of a layer ([`stamp_with`]).

use serde::{Deserialize, Serialize};

use crate::canvas::Canvas;
use crate::color::{Channels, blend};
use crate::error::Error;
use crate::rect::Rect;

/// A brush. The eraser is the same brush with `erase` set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brush {
    /// Diameter in pixels.
    pub size: f32,
    /// 0 is a soft edge across the whole radius, 1 a hard one (one
    /// pixel of anti-aliasing).
    pub hardness: f32,
    /// Coverage of one stamp, 0 to 1. Stamps along a stroke add up, as a
    /// brush's flow does.
    pub opacity: f32,
    /// Distance between stamps as a fraction of `size`.
    pub spacing: f32,
    /// `R,G,B,A`; the alpha scales `opacity` when every channel is
    /// written, and is the value painted when alpha is written alone.
    pub color: [u8; 4],
    /// Take alpha away instead of adding colour.
    pub erase: bool,
    /// The channels written.
    pub channels: Channels,
}

impl Default for Brush {
    fn default() -> Self {
        Brush {
            size: 16.0,
            hardness: 0.8,
            opacity: 1.0,
            spacing: 0.25,
            color: [255, 255, 255, 255],
            erase: false,
            channels: Channels::ALL,
        }
    }
}

impl Brush {
    /// Checks the parameters are finite and in range.
    pub fn validate(&self) -> Result<(), Error> {
        let bad = |what: &str, v: f32| Error::Params(format!("{what} {v} is out of range"));
        if !(self.size.is_finite() && self.size > 0.0 && self.size <= 4096.0) {
            return Err(bad("size", self.size));
        }
        if !(self.hardness.is_finite() && (0.0..=1.0).contains(&self.hardness)) {
            return Err(bad("hardness", self.hardness));
        }
        if !(self.opacity.is_finite() && (0.0..=1.0).contains(&self.opacity)) {
            return Err(bad("opacity", self.opacity));
        }
        if !(self.spacing.is_finite() && self.spacing > 0.0 && self.spacing <= 4.0) {
            return Err(bad("spacing", self.spacing));
        }
        if !self.channels.any() {
            return Err(Error::Params("no channel is written".into()));
        }
        Ok(())
    }

    /// Coverage 0 to 1 at `dist` pixels from the stamp's centre, before
    /// `opacity`.
    pub fn coverage(&self, dist: f32) -> f32 {
        round_cover(Falloff::Smooth, self.size * 0.5, self.hardness, dist)
    }

    /// Distance between stamps, in pixels (at least one).
    pub fn step(&self) -> f32 {
        (self.size * self.spacing).max(1.0)
    }
}

/// How a round tip fades from its hard core to its rim.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Falloff {
    /// A smoothstep, with a pixel of anti-aliasing at the rim.
    #[default]
    Smooth,
    /// A straight line, and no anti-aliasing: a pixel is in by its centre.
    Linear,
}

/// Coverage 0 to 1 of a round tip of radius `r` at `dist` from its centre.
pub(crate) fn round_cover(falloff: Falloff, r: f32, hardness: f32, dist: f32) -> f32 {
    let inner = r * hardness;
    match falloff {
        Falloff::Linear => {
            if dist <= inner {
                1.0
            } else if dist >= r {
                0.0
            } else {
                (r - dist) / (r - inner)
            }
        }
        Falloff::Smooth => {
            let edge = (r - dist + 0.5).clamp(0.0, 1.0);
            if hardness >= 1.0 || dist <= inner {
                return edge;
            }
            let t = ((r - dist) / (r - inner)).clamp(0.0, 1.0);
            edge.min(t * t * (3.0 - 2.0 * t))
        }
    }
}

/// One stamp centred at (`cx`, `cy`) (pixel centres are at `x + 0.5`).
/// Returns the pixels it may have changed, clipped to the canvas.
pub fn stamp(canvas: &mut Canvas, brush: &Brush, cx: f32, cy: f32) -> Rect {
    stamp_with(canvas, brush, cx, cy, &|_, _| brush.color)
}

/// One stamp whose colour at each pixel is `colour_at`'s (a clone stamp
/// reads the pixel under another place of a layer); as [`stamp`]
/// otherwise. The blend takes it as the brush's colour.
pub fn stamp_with(
    canvas: &mut Canvas,
    brush: &Brush,
    cx: f32,
    cy: f32,
    colour_at: &dyn Fn(u32, u32) -> [u8; 4],
) -> Rect {
    let r = brush.size * 0.5 + 1.0;
    let x0 = (cx - r).floor().max(0.0) as u32;
    let y0 = (cy - r).floor().max(0.0) as u32;
    let x1 = ((cx + r).ceil().max(0.0) as u32).min(canvas.width());
    let y1 = ((cy + r).ceil().max(0.0) as u32).min(canvas.height());
    if x1 <= x0 || y1 <= y0 {
        return Rect::default();
    }
    for y in y0..y1 {
        for x in x0..x1 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let a = brush.coverage((dx * dx + dy * dy).sqrt()) * brush.opacity;
            if a <= 0.0 {
                continue;
            }
            let old = canvas.pixel(x, y);
            let new = blend(old, colour_at(x, y), a, brush.erase, brush.channels);
            if new != old {
                canvas.set_pixel(x, y, new);
            }
        }
    }
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// Where a stroke's stamps go: the last point (`x`, `y`, pressure) and how
/// far the next stamp is. Every brush walks by it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Walker {
    last: Option<[f32; 3]>,
    /// Distance walked since the last stamp.
    walked: f32,
}

impl Walker {
    /// Extends the walk to (`x`, `y`) at the pressure `p`: a stamp at the
    /// first point, then stamps along the line, each `step` of the pressure
    /// there after the one before.
    pub fn to(
        &mut self,
        [x, y, p]: [f32; 3],
        step: &dyn Fn(f32) -> f32,
        stamp: &mut dyn FnMut([f32; 3]),
    ) {
        let Some([lx, ly, lp]) = self.last else {
            self.last = Some([x, y, p]);
            self.walked = 0.0;
            stamp([x, y, p]);
            return;
        };
        let (dx, dy) = (x - lx, y - ly);
        let len = (dx * dx + dy * dy).sqrt();
        if len > 0.0 {
            let mut gap = step(lp);
            let mut at = (gap - self.walked).max(0.0);
            while at <= len {
                let t = at / len;
                let here = lp + (p - lp) * t;
                stamp([lx + dx * t, ly + dy * t, here]);
                gap = step(here);
                at += gap;
            }
            // `at` is the next stamp's distance along this segment.
            self.walked = len - (at - gap);
        }
        self.last = Some([x, y, p]);
    }
}

/// A stroke of a [`Brush`] in progress.
#[derive(Clone, Debug, Default)]
pub struct Stroke(Walker);

impl Stroke {
    pub fn new() -> Stroke {
        Stroke::default()
    }

    /// Extends the stroke to (`x`, `y`): a stamp at the first point, then
    /// stamps every [`Brush::step`] along the line. Returns what the
    /// stamps touched.
    pub fn to(&mut self, canvas: &mut Canvas, brush: &Brush, x: f32, y: f32) -> Rect {
        self.to_with(canvas, brush, x, y, &|_, _| brush.color)
    }

    /// As [`Stroke::to`], each stamp's colour at a pixel being
    /// `colour_at`'s there ([`stamp_with`]).
    pub fn to_with(
        &mut self,
        canvas: &mut Canvas,
        brush: &Brush,
        x: f32,
        y: f32,
        colour_at: &dyn Fn(u32, u32) -> [u8; 4],
    ) -> Rect {
        let mut dirty = Rect::default();
        self.0.to([x, y, 1.0], &|_| brush.step(), &mut |[x, y, _]| {
            dirty = dirty.union(stamp_with(canvas, brush, x, y, colour_at));
        });
        dirty
    }
}

/// A whole stroke through `points`; the union of what it touched.
pub fn paint(canvas: &mut Canvas, brush: &Brush, points: &[[f32; 2]]) -> Rect {
    let mut s = Stroke::new();
    let mut dirty = Rect::default();
    for p in points {
        dirty = dirty.union(s.to(canvas, brush, p[0], p[1]));
    }
    dirty
}
