//! Row 15, `effects` (`0x176e40`), as a `World` row
//! (docs/engine/effects-parts.md; docs/engine/sim-world-design.md, slice
//! E1). The walk is `sim_effects::walk` over the World's effects store;
//! its three Rust callees are the typed kernels `sim_effects::bodies::{alive,
//! culled, delete}` over [`host::Host`], which keeps the effect's fields in
//! the store and makes each guest function the kernels still need a counted
//! callout ([`rows`]); the fourth callee, the event clock `0x1792b0`
//! (`engine::sim_effects::events`), is a callout too.
//!
//! What the body leaves equal to retail: the callees, their order, their
//! arguments and the registers they read; the tick length read once for the
//! row. What differs: the phase's own frame (five saved registers and the
//! tick length) is not written below the driver's stack, and the callees'
//! return addresses are the driver's.
//!
//! The row reads guest memory in one way: [`host::Host::peek`], for state
//! the World does not hold and a callee's registers name (the tag table, the
//! split-screen record, the render-state cache, the default marker and
//! colour). Each peek is `Callouts::guest_read`.

pub mod host;
pub mod rows;

use crate::sim_tick::GUEST_RESERVE;

/// The stack the phase's callees see below the caller's reserve: retail's
/// return address, its four saved registers and the tick length.
pub const FRAME: u32 = 0x18;

/// What every callee is called below: the update record and the phase's
/// frame.
pub const RESERVE: u32 = GUEST_RESERVE + FRAME;

/// The guest functions the row calls (its callees and the entries the
/// typed cull and delete still make for lifted callers), for the lift's
/// pruning (docs/lifter/lift-pruning.md).
pub const GUEST_CALLS: &[u32] = &[
    rows::OBJECT_TEST.entry,
    rows::OBJECT_DATUM.entry,
    rows::ACTIVE.entry,
    rows::FUNCTION_VALUE.entry,
    rows::CHANGE_COLOUR.entry,
    rows::RESTART.entry,
    rows::STOP.entry,
    rows::RETIRE.entry,
    rows::RENDER_STATE.entry,
    rows::CLUSTER.entry,
    rows::SEEN_B.entry,
    rows::SEEN_A.entry,
    rows::SALT_CHECK.entry,
    rows::RELEASE.entry,
    rows::UNLINK.entry,
    rows::CLEAR.entry,
    rows::UPDATE.entry,
    // The datum free the typed delete entry (`sim_bridge::sim_effect_bodies`)
    // calls; the row frees in Rust.
    rows::FREE,
];

#[cfg(test)]
pub(crate) mod tests;
