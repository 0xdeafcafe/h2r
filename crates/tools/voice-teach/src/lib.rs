//! Teaching a voice from its own lines (docs/apps/studio/design/voice-teach.md).
//!
//! - [`judge`]: what is measured of a line, and why one is left out.
//! - [`choice`]: which lines are ticked, what is said each time, how long.
//! - [`event`]: what the voice model's `teach` tells, a line at a time, and
//!   why it ended.
//! - [`run`]: a teaching on disk: where it is, the points it is heard at,
//!   and the ones that are kept.
//!
//! It runs no model, starts no process and knows no window.

pub mod choice;
pub mod event;
pub mod judge;
pub mod run;

pub use choice::{Choices, Ready, SAY};
pub use event::Event;
pub use judge::{Heard, Spoken, Why, judge, measure};
pub use run::{Ask, Kept, Point, Run, State};
