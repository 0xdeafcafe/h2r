//! The Director: watch the paired Firefight game, then nudge it
//! (docs/apps/studio/director.md).
//!
//! The observation a second ([`obs`]), the verbs a plan, a policy or a
//! model may use ([`actions`]), the gate's verdicts ([`gate`]), the room
//! plans ([`plan`]) and their local rules ([`policy`]), the trace rows
//! ([`trace`]), the replay page ([`replay`]), the terrain builder ([`terrain`]), the brain behind one decision ([`brain`]) and the loop
//! that runs them with its [`Handle`] ([`run`]). The agent API over it is
//! `api/director.rs`. World units throughout; ticks are game ticks at 30
//! a second.

pub use studio_director::director::{actions, gate, places, plan, policy, site, templates, terrain, trace};
pub mod brain;
pub mod expedition;
pub mod live;
pub mod obs;
pub mod replay;
pub mod run;

pub use run::Handle;

#[cfg(test)]
mod tests;
