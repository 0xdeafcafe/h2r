//! What moving and turning a thing shows in ick's level
//! (docs/apps/studio/editor-scenario.md, "The gizmo"): the solid arrows and
//! rings, the turn between two poses, whether it keeps to the ground, the number written on the way it goes
//! and the keys that work right now. World units, Z up.

mod footing;
mod solid;
mod words;

pub use footing::{Footing, slope, steepness};
pub use solid::{Face, Flat, arrow, block, clockwise, flatten, ring, sweep, ticks, turn_between};
pub use words::{Feet, Key, Keys, Run, State, keys, moved, sized, turned};

/// A point or a direction.
pub type V3 = [f32; 3];
