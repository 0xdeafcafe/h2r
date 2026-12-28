//! Where a tag is tried in the game (docs/tools/try-range/try-range.md): what
//! is done with it ([`Kind`]), the stage of ramps and boards ([`spot`]), and,
//! with the feature `build`, the grid room as a map of its own ([`room`]). The
//! desktop's Studio and the page's worker make the same room.

pub mod grid;
mod kind;
pub mod spot;

#[cfg(feature = "build")]
mod course;
#[cfg(feature = "build")]
pub mod room;

pub use grid::Colours;
pub use kind::Kind;
pub use spot::{Part, Pose, Spot};

/// The room's own map, which is also the name it is started by.
pub const LEVEL: &str = "ick_range";

/// How far over the ground a thing is let go, in world units.
pub const LIFT: f32 = 0.25;

/// The start of the room.
pub const SPOT: Spot = Spot { at: [0.0; 3], quarter: 0, built: true };
