//! The Director: watch the paired Firefight game, then nudge it
//! (docs/apps/studio/director.md).
//!
//! Types only in this slice: the observation a second ([`obs`]), the
//! verbs a plan, a policy or a model may use ([`actions`]), the gate's
//! verdicts ([`gate`]), the room plans ([`plan`]), the trace rows
//! ([`trace`]), the brain behind one decision ([`brain`]) and the run's
//! state and its idle [`Handle`] ([`run`]). The agent API over it is
//! `api/director.rs`. World units throughout; ticks are game ticks at 30
//! a second.

pub mod actions;
pub mod brain;
pub mod gate;
pub mod obs;
pub mod plan;
pub mod run;
pub mod trace;

pub use run::Handle;

#[cfg(test)]
mod tests;
