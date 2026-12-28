//! The shapes an op works in: a circle, an outline or the whole ground.

use serde::{Deserialize, Serialize};

use mesh_edit::Falloff;

use crate::outline::Outline;
use crate::sheet::{Draft, Ground};
use crate::{Result, bad, within};

/// A part of the ground, seen from above, in world units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Circle {
        at: [f32; 2],
        radius: f32,
    },
    /// Corner by corner, either way round.
    Outline {
        points: Vec<[f32; 2]>,
    },
    /// Everything past a box, by its south-west and north-east corners.
    Outside {
        from: [f32; 2],
        to: [f32; 2],
    },
    All,
}

/// An [`Area`] that has been checked.
pub(crate) enum Shape {
    Circle { at: [f64; 2], radius: f64 },
    Outline(Outline),
    Outside([f64; 2], [f64; 2]),
    All,
}

impl Area {
    pub(crate) fn shape(&self) -> Result<Shape> {
        match self {
            Area::Circle { at, radius } => {
                if !at.iter().all(|v| v.abs() <= 200_000.0) {
                    return Err(bad("area", "its middle is not on any map"));
                }
                Ok(Shape::Circle { at: at.map(f64::from), radius: within("area size", *radius, 0.01, 1_024.0)? })
            }
            Area::Outline { points } => {
                Ok(Shape::Outline(Outline::new("area", points.iter().map(|p| p.map(f64::from)).collect())?))
            }
            Area::Outside { from, to } => {
                if !from.iter().chain(to).all(|v| v.abs() <= 200_000.0) || (0..2).any(|a| from[a] >= to[a]) {
                    return Err(bad("area", "its box has no inside on any map"));
                }
                Ok(Shape::Outside(from.map(f64::from), to.map(f64::from)))
            }
            Area::All => Ok(Shape::All),
        }
    }

    pub(crate) fn lock(&self, base: &Ground, on: bool) -> Result<Draft> {
        let shape = self.shape()?;
        let (lo, hi) = shape.bounds(base);
        let mut out = Draft::default();
        for [c, r] in base.samples_in(lo, hi) {
            out.visited += 1;
            if shape.depth(base.place(c, r)) >= 0.0 {
                out.locks.push((base.sample_index(c, r) as u32, on));
            }
        }
        Ok(out)
    }
}

impl Shape {
    /// Distance in from the edge; below 0 outside.
    pub fn depth(&self, p: [f64; 2]) -> f64 {
        match self {
            Shape::Circle { at, radius } => {
                let d = [p[0] - at[0], p[1] - at[1]];
                radius - (d[0] * d[0] + d[1] * d[1]).sqrt()
            }
            Shape::Outline(o) => o.depth(p),
            Shape::Outside(lo, hi) => {
                let past = [0, 1].map(|a| (lo[a] - p[a]).max(p[a] - hi[a]));
                let out = past.map(|v| v.max(0.0));
                if out == [0.0; 2] { past[0].max(past[1]) } else { (out[0] * out[0] + out[1] * out[1]).sqrt() }
            }
            Shape::All => f64::INFINITY,
        }
    }

    /// 0 outside, 1 from `soft` in from the edge.
    pub fn weight(&self, p: [f64; 2], soft: f64) -> f64 {
        let depth = self.depth(p);
        if depth < 0.0 {
            0.0
        } else if depth >= soft {
            1.0
        } else {
            1.0 - f64::from(Falloff::Smooth.weight((depth / soft) as f32))
        }
    }

    /// The south-west and north-east corners of its box.
    pub fn bounds(&self, ground: &Ground) -> ([f64; 2], [f64; 2]) {
        match self {
            Shape::Circle { at, radius } => (at.map(|v| v - radius), at.map(|v| v + radius)),
            Shape::Outline(o) => o.bounds(),
            Shape::Outside(..) | Shape::All => (ground.origin(), ground.place(ground.columns() - 1, ground.rows() - 1)),
        }
    }
}
