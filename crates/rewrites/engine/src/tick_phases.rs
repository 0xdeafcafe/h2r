//! The tick phases ported from the lifted bodies one phase at a time
//! (docs/rewrites/sim-bridge/notes/2026-11-28-sim-guest-calls.md, "Per tick";
//! docs/rewrites/sim-rewrite.md, "The tick driver"). Each module is one
//! phase: its own body and the callees ported with it, over guest memory,
//! with the guest's reads, writes and calls in retail order.
//!
//! A callee owned by another subsystem stays a guest call, named in the
//! module's `GUEST_CALLS`. A path no port covers yet panics by name.
//!
//! The driver calls [`run`] for a `Port` row whose entry [`owns`] returns
//! true; the row is [`crate::sim_tick::Owner::Rust`]. The screen shake is a
//! `World` row ([`screen_shake::ROW`]): the driver runs it as one, and
//! [`run`] runs it alone, for the differential tests.

use guest_layout::entry::{Cx, EntryError};

pub mod cluster_visibility;
pub mod fpu;
pub mod object_walks;
pub mod physics_activity;
pub mod recording_playback;
pub mod screen_shake;
pub mod sound_classes;
pub mod sound_history;

/// Every phase entry this module runs.
pub const ENTRIES: &[u32] = &[
    screen_shake::ENTRY,
    physics_activity::ENTRY,
    sound_history::ENTRY,
    recording_playback::ENTRY,
    cluster_visibility::ENTRY,
    crate::game_shared::ENTRY,
    object_walks::PRE,
    object_walks::POST,
    object_walks::FINALIZE,
];

/// Whether `entry` is a phase this module runs.
pub fn owns(entry: u32) -> bool {
    ENTRIES.contains(&entry)
}

/// Runs phase `entry`. `reserve` is the stack the driver keeps below its
/// entry `esp`; `record` is the update record (`EBX` in every phase after
/// the first).
pub async fn run(cx: &Cx, reserve: u32, record: u32, entry: u32) -> Result<(), EntryError> {
    match entry {
        screen_shake::ENTRY => screen_shake::run(cx, reserve, record).await,
        physics_activity::ENTRY => physics_activity::run(cx, reserve, record).await,
        sound_history::ENTRY => sound_history::run(cx, reserve, record).await,
        recording_playback::ENTRY => recording_playback::run(cx, reserve, record).await,
        cluster_visibility::ENTRY => cluster_visibility::run(cx, reserve, record).await,
        crate::game_shared::ENTRY => crate::game_shared::run(cx, reserve).await,
        object_walks::PRE | object_walks::POST | object_walks::FINALIZE => {
            object_walks::run(cx, reserve, record, entry).await;
            Ok(())
        }
        _ => panic!("tick_phases: phase {entry:#x} is not one of ENTRIES"),
    }
}

/// Lays out guest memory where every phase here does nothing: for the
/// driver's tests, which run the whole tick on a sparse guest.
#[cfg(test)]
pub(crate) fn idle(g: &mut guest_layout::testing::FakeGuest) {
    sound_history::tests::idle(g);
    physics_activity::tests::idle(g);
    crate::frame_services::resource_cache::tests::idle(g);
    screen_shake::tests::idle(g);
    crate::frame_services::net_levels::tests::idle(g);
    g.map(crate::game_seam::engine::SHOW & !0xfff, 0x1000);
    recording_playback::tests::idle(g);
    cluster_visibility::tests::idle(g);
    object_walks::idle(g);
}
