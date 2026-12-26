//! Slices and raised areas: ground moved as a piece, with a wall at its edge.

use serde::{Deserialize, Serialize};

use crate::brush::{Brush, MAX_BY, MAX_RADIUS, Stroke};
use crate::outline::Outline;
use crate::sheet::{Draft, Ground, Z_UNITS};
use crate::stamp::Line;
use crate::{Result, bad, within};

fn wall() -> f32 {
    0.5
}

/// Cuts the ground along a line and moves what is on its left up or down.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slice {
    /// Two points; left is as seen going from the first to the second.
    pub line: [[f32; 2]; 2],
    /// World units up, or below 0 down.
    pub by: f32,
    /// How wide the wall is from the line to its top. A height sheet has no
    /// upright walls: half a unit, one cell, is the steepest.
    #[serde(default = "wall")]
    pub wall: f32,
    /// How far from the line the moved ground takes to ease back to where it
    /// was. Without it, the line runs right across and the whole side moves.
    #[serde(default)]
    pub reach: Option<f32>,
}

impl Slice {
    pub(crate) fn draft(&self, base: &Ground) -> Result<Draft> {
        let line = Line::new("slice", self.line)?;
        let by = within("slice", self.by, -MAX_BY, MAX_BY)? * Z_UNITS;
        let wall = within("slice wall", self.wall, 0.01, MAX_RADIUS)?;
        if let Some(reach) = self.reach {
            let brush = Brush::Cliff { by: self.by, wall: self.wall, rough: 0.0, seed: 0, facing: None };
            let mut stroke = Stroke::new(brush, self.line.to_vec(), reach);
            stroke.soft = 1.0;
            return stroke.draft(base, 0);
        }
        let mut out = Draft::default();
        for r in 0..base.rows() {
            for c in 0..base.columns() {
                out.visited += 1;
                let left = line.left(base.place(c, r));
                if left > 0.0 {
                    let h = f64::from(base.height(c, r)) + by * (left / wall).min(1.0);
                    out.heights.push((base.sample_index(c, r) as u32, h.round() as i32));
                }
            }
        }
        Ok(out)
    }
}

/// Pulls the ground inside an outline up, or pushes it down.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Extrude {
    /// The edge of what moves, corner by corner, either way round.
    pub outline: Vec<[f32; 2]>,
    /// World units up, or below 0 down.
    pub by: f32,
    /// How far the walls spread outside the outline.
    #[serde(default = "wall")]
    pub wall: f32,
    /// Makes the top level, `by` above the highest ground inside, or the
    /// floor level, below the lowest. Otherwise the ground keeps its shape.
    #[serde(default)]
    pub flat: bool,
}

impl Extrude {
    pub(crate) fn draft(&self, base: &Ground) -> Result<Draft> {
        let edge = Outline::new("pull", self.outline.iter().map(|p| p.map(f64::from)).collect())?;
        let by = within("pull", self.by, -MAX_BY, MAX_BY)? * Z_UNITS;
        let wall = within("pull wall", self.wall, 0.01, MAX_RADIUS)?;
        let (lo, hi) = edge.bounds();
        let mut out = Draft::default();
        let mut reached = Vec::new();
        let mut far: Option<i32> = None;
        for [c, r] in base.samples_in(lo.map(|v| v - wall), hi.map(|v| v + wall)) {
            out.visited += 1;
            let depth = edge.depth(base.place(c, r));
            let h = base.height(c, r);
            if depth >= 0.0 {
                far = Some(far.map_or(h, |f| if by >= 0.0 { f.max(h) } else { f.min(h) }));
            }
            let share = (1.0 + depth / wall).max(0.0).min(1.0);
            if share > 0.0 {
                reached.push((base.sample_index(c, r) as u32, h, share));
            }
        }
        let far = f64::from(far.ok_or_else(|| bad("pull", "the outline holds no corner of the ground's grid"))?);
        out.heights = reached
            .into_iter()
            .map(|(at, h, share)| {
                let h = f64::from(h);
                let moved = if self.flat { far + by } else { h + by };
                (at, (h + (moved - h) * share).round() as i32)
            })
            .collect();
        Ok(out)
    }
}
