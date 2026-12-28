//! Every change to a ground, as a value: what an undo step is named after,
//! what an agent sends and what a recipe stores.

use serde::{Deserialize, Serialize};

use crate::area::Area;
use crate::brush::{Ramp, Stroke};
use crate::cave::{self, Cave};
use crate::cut::{Extrude, Slice};
use crate::edit::Change;
use crate::erode::Erode;
use crate::join::{self, Join};
use crate::paint::{Fill, Repaint};
use crate::regenerate::Regenerate;
use crate::resize::Resize;
use crate::run::Run;
use crate::sheet::{Draft, Ground, units};
use crate::stamp::{Mirror, Stamp};
use crate::{Result, bad, within};

/// One change to a ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// A brush along a path.
    Stroke(Stroke),
    /// A ramp or a road along a path with heights.
    Ramp(Ramp),
    /// Copies one area of ground onto another.
    Stamp(Stamp),
    /// Copies one half of the map onto the other.
    Mirror(Mirror),
    /// Cuts along a line and moves one side up or down.
    Slice(Slice),
    /// Pulls an outlined area up or pushes it down.
    Extrude(Extrude),
    /// Locks an area, so no other op moves it, or with `on` false frees it.
    Lock { area: Area, on: bool },
    /// Sets the height everything under is water, or takes the water away.
    /// The ground stays as it is.
    Water {
        #[serde(default)]
        level: Option<f32>,
    },
    /// Joins the ground to a mesh piece's open rim.
    Join(Join),
    /// Takes a join off again.
    Unjoin { id: String },
    /// Digs a tunnel or a chamber under the ground, with its openings.
    Cave(Cave),
    /// Fills a cave in again.
    Uncave { id: String },
    /// Sets the materials and the rules that lay them.
    Paint(Repaint),
    /// Paints an area by hand, or gives it back to the rules.
    Fill(Fill),
    /// Weathers the ground: rain cuts channels, loose slopes settle.
    Erode(Erode),
    /// Makes new ground from a seed and a style.
    Regenerate(Regenerate),
    /// Makes the sheet larger or smaller.
    Resize(Resize),
}

impl Op {
    fn draft(&self, ground: &Ground) -> Result<Draft> {
        match self {
            Op::Stroke(s) => s.draft(ground, 0),
            Op::Ramp(r) => r.draft(ground),
            Op::Stamp(s) => s.draft(ground),
            Op::Mirror(m) => m.draft(ground),
            Op::Slice(s) => s.draft(ground),
            Op::Extrude(e) => e.draft(ground),
            Op::Lock { area, on } => area.lock(ground, *on),
            Op::Water { level } => {
                let level = level.map(|z| within("water level", z, -4_096.0, 4_096.0)).transpose()?;
                Ok(Draft { water: Some(level.map(units)), ..Draft::default() })
            }
            Op::Join(j) => j.draft(ground),
            Op::Unjoin { id } => join::unjoin(ground, id),
            Op::Cave(c) => c.draft(ground),
            Op::Uncave { id } => cave::fill_in(ground, id),
            Op::Paint(p) => p.draft(ground),
            Op::Fill(f) => f.draft(ground),
            Op::Erode(_) | Op::Regenerate(_) => Run::new(ground, self)?.whole(ground),
            // Not a change to samples there are.
            Op::Resize(_) => Err(bad("sheet", "its size is no change to part of it")),
        }
    }
}

impl Ground {
    /// Does an op. The same op on the same ground always gives the same
    /// ground; when it is refused, nothing has changed.
    pub fn apply(&mut self, op: &Op) -> Result<Change> {
        match op {
            Op::Resize(r) => r.apply(self),
            Op::Mirror(m) if !self.caves().is_empty() => cave::mirrored(self, m),
            _ => {
                let draft = op.draft(self)?;
                self.commit(draft)
            }
        }
    }
}
