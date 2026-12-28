//! What the motion capture page decides, apart from any camera or picture
//! (docs/apps/studio/mocap.md): when a recording starts, stops or is thrown
//! away ([`Recorder`]), the steps Undo takes ([`History`]), and where the
//! character stands over the person ([`Fit`]).

mod fit;
mod history;
mod recorder;

pub use fit::Fit;
pub use history::History;
pub use recorder::{Did, Ended, Recorder, Rules, State};
