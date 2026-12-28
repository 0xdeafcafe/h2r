//! What moving and turning a thing shows in ick's level
//! (docs/apps/studio/editor-scenario.md, "The gizmo"): the solid arrows and
//! rings, the turn between two poses, the number written on the way it goes
//! and the keys that work right now. World units, Z up.

mod solid;
mod words;

pub use solid::{Face, Flat, arrow, clockwise, flatten, ring, sweep, ticks, turn_between};
pub use words::{Key, Keys, Run, State, keys, moved, turned};

/// A point or a direction.
pub type V3 = [f32; 3];
