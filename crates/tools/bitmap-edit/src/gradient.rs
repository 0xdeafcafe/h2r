//! Gradients: CS4's five shapes through any number of colour stops.

use serde::{Deserialize, Serialize};

use crate::blend::{BlendMode, fractions};
use crate::error::Error;

/// The shape of a gradient drawn from one point to another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientKind {
    /// Along the line from the first point to the second.
    #[default]
    Linear,
    /// Outwards from the first point in circles.
    Radial,
    /// Anticlockwise round the first point, from the line.
    Angle,
    /// Along the line both ways from the first point.
    Reflected,
    /// Outwards from the first point in squares, a corner on the line.
    Diamond,
}

/// A colour of a gradient, `at` 0 to 1 of the way.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub at: f32,
    pub colour: [u8; 4],
}

/// A gradient over a layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gradient {
    #[serde(default)]
    pub kind: GradientKind,
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// Two or more, in order.
    pub stops: Vec<Stop>,
    #[serde(default)]
    pub reverse: bool,
    /// Scatters each pixel's rounding, which hides the bands of a gradient
    /// of few steps.
    #[serde(default)]
    pub dither: bool,
    #[serde(default)]
    pub blend: BlendMode,
    #[serde(default = "full")]
    pub opacity: f32,
}

fn full() -> f32 {
    1.0
}

impl Gradient {
    pub fn validate(&self) -> Result<(), Error> {
        let bad = |s: &str| Err(Error::Params(s.to_owned()));
        if self.from.iter().chain(&self.to).any(|v| !v.is_finite()) {
            return bad("a gradient goes from a point to a point");
        }
        if self.from == self.to {
            return bad("a gradient needs a length");
        }
        if self.stops.len() < 2 {
            return bad("a gradient needs two stops or more");
        }
        if self.stops.iter().any(|s| !(0.0..=1.0).contains(&s.at)) {
            return bad("a gradient's stops are at 0 to 1");
        }
        if self.stops.windows(2).any(|w| w[1].at < w[0].at) {
            return bad("a gradient's stops go in order");
        }
        if !(0.0..=1.0).contains(&self.opacity) {
            return bad("a gradient's opacity is 0 to 1");
        }
        Ok(())
    }

    /// How far along the point (`x`, `y`) is, 0 to 1.
    pub fn along(&self, x: f32, y: f32) -> f32 {
        let (ax, ay) = (self.to[0] - self.from[0], self.to[1] - self.from[1]);
        let (dx, dy) = (x - self.from[0], y - self.from[1]);
        let long = ax * ax + ay * ay;
        // Along the line and across it, in lengths of it.
        let (u, v) = ((dx * ax + dy * ay) / long, (dy * ax - dx * ay) / long);
        let t = match self.kind {
            GradientKind::Linear => u,
            GradientKind::Radial => (u * u + v * v).sqrt(),
            GradientKind::Angle => (-v.atan2(u) / std::f32::consts::TAU).rem_euclid(1.0),
            GradientKind::Reflected => u.abs(),
            GradientKind::Diamond => u.abs() + v.abs(),
        }
        .clamp(0.0, 1.0);
        if self.reverse { 1.0 - t } else { t }
    }

    /// The colour `t` of the way along, as fractions.
    pub fn colour(&self, t: f32) -> [f32; 4] {
        let (Some(first), Some(last)) = (self.stops.first(), self.stops.last()) else {
            return [0.0; 4];
        };
        if t <= first.at {
            return fractions(first.colour);
        }
        if t >= last.at {
            return fractions(last.colour);
        }
        let k = self.stops.iter().rposition(|s| s.at <= t).unwrap_or(0);
        let (a, b) = (self.stops[k], self.stops[k + 1]);
        let s = (t - a.at) / (b.at - a.at);
        let (ca, cb) = (fractions(a.colour), fractions(b.colour));
        [0, 1, 2, 3].map(|i| ca[i] + (cb[i] - ca[i]) * s)
    }
}
