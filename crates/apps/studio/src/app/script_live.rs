//! What the paired game reported about this level's scripts. The two
//! read-only requests can answer at different game ticks. Neither identifies
//! a byte of the editor's source, or says that an absent thread has finished.

use super::script_sample::Sampler;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Thread {
    pub name: String,
    pub kind: String,
    pub wake: i64,
    pub slot: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Global {
    pub name: String,
    pub ty: String,
    pub value: String,
}

#[derive(Default)]
pub(crate) struct Live {
    pub threads: Vec<Thread>,
    pub globals: Vec<Global>,
    pub tick: Option<u64>,
    pub globals_tick: Option<u64>,
    pub stale: bool,
    pub pending: bool,
    /// Freeze just this reading. Does not pause or otherwise change the game.
    pub held: bool,
    pub note: &'static str,
    /// Technical details for a tooltip only.
    pub detail: Option<String>,
    pub(super) sampler: Sampler,
}
