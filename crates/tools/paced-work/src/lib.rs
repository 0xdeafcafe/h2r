//! Pieces of background work in an order, and how fast they may go
//! (docs/tools/paced-work/paced-work.md).
//!
//! - [`pace`]: what the machine and the person are doing, to how many
//!   workers run and how long each rests, with the reason. One function.
//! - [`queue`]: the work, and which piece may start a unit now.
//! - [`desk`]: where threads wait for their turn.
//! - [`crew`]: threads for work that is a list of units.
//!
//! Nothing here reads a clock or asks the system: the caller does.
#![forbid(unsafe_code)]

pub mod crew;
pub mod desk;
pub mod pace;
pub mod queue;

pub use crew::{Crew, Unit, Units};
pub use desk::{Desk, Turn};
pub use pace::{Ask, Facts, Heat, Mode, Pace, Ramp, Speed, Why, pace};
pub use queue::{Queue, Row, Start, State, Ticket, Work};
