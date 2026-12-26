//! Every change to a ground, as a value: what an undo step is named after,
//! what an agent sends and what a recipe stores.

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::brush::{Ramp, Stroke};
use crate::edit::Change;
use crate::join::{self, Join};
use crate::sheet::{Draft, Ground};

/// One change to a ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// A brush along a path.
    Stroke(Stroke),
    /// A ramp or a road along a path with heights.
    Ramp(Ramp),
    /// Joins the ground to a mesh piece's open rim.
    Join(Join),
    /// Takes a join off again.
    Unjoin { id: String },
}

impl Op {
    fn draft(&self, ground: &Ground) -> Result<Draft> {
        match self {
            Op::Stroke(s) => s.draft(ground, 0),
            Op::Ramp(r) => r.draft(ground),
            Op::Join(j) => j.draft(ground),
            Op::Unjoin { id } => join::unjoin(ground, id),
        }
    }
}

impl Ground {
    /// Does an op. The same op on the same ground always gives the same
    /// ground; when it is refused, nothing has changed.
    pub fn apply(&mut self, op: &Op) -> Result<Change> {
        let draft = op.draft(self)?;
        self.commit(draft)
    }
}
