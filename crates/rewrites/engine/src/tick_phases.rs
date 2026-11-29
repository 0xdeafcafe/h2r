//! The tick phases ported from the lifted bodies one phase at a time
//! (docs/engine/notes/2026-11-28-sim-guest-calls.md, "Per tick";
//! docs/engine/sim-rewrite.md, "The tick driver"). Each module is one
//! phase: its own body and the callees ported with it, over guest memory,
//! with the guest's reads, writes and calls in retail order.
//!
//! A callee owned by another subsystem stays a guest call, named in the
//! module's `GUEST_CALLS`. A path no port covers yet panics by name.
//!
//! The driver calls [`run`] for a row whose entry [`owns`] returns true;
//! the row is [`crate::sim_tick::Owner::Rust`].

use guest_layout::entry::{Cx, EntryError};

pub mod cluster_visibility;
pub mod fpu;
pub mod game_over_check;
pub mod game_over_fade;
pub mod game_results;
pub mod game_save_policy;
pub mod input_random;
pub mod net_flag_decay;
pub mod object_list_update;
pub mod physics_activity;
pub mod recording_playback;
pub mod screen_shake;
pub mod sound_classes;
pub mod sound_history;
pub mod state_4f55ec;
pub mod time_clock;

/// Every phase entry this module runs.
pub const ENTRIES: &[u32] = &[game_over_fade::ENTRY, game_results::ENTRY, input_random::ENTRY, time_clock::ENTRY, net_flag_decay::ENTRY, screen_shake::ENTRY, game_over_check::ENTRY, state_4f55ec::ENTRY, object_list_update::ENTRY, game_save_policy::ENTRY, physics_activity::ENTRY, sound_history::ENTRY, recording_playback::ENTRY, cluster_visibility::ENTRY];

/// Whether `entry` is a phase this module runs.
pub fn owns(entry: u32) -> bool {
    ENTRIES.contains(&entry)
}

/// Runs phase `entry`. `reserve` is the stack the driver keeps below its
/// entry `esp`; `record` is the update record (`EBX` in every phase after
/// the first).
pub async fn run(cx: &Cx, reserve: u32, record: u32, entry: u32) -> Result<(), EntryError> {
    let _ = record;
    match entry {
        game_over_fade::ENTRY => game_over_fade::run(cx, reserve).await,
        game_results::ENTRY => game_results::run(cx, reserve, record).await,
        input_random::ENTRY => input_random::run(cx, reserve, record).await,
        time_clock::ENTRY => time_clock::run(cx, reserve, record).await,
        net_flag_decay::ENTRY => net_flag_decay::run(cx, reserve, record).await,
        screen_shake::ENTRY => screen_shake::run(cx, reserve, record).await,
        game_over_check::ENTRY => game_over_check::run(cx, reserve, record).await,
        state_4f55ec::ENTRY => state_4f55ec::run(cx, reserve, record).await,
        object_list_update::ENTRY => object_list_update::run(cx, reserve, record).await,
        game_save_policy::ENTRY => game_save_policy::run(cx, reserve, record).await,
        physics_activity::ENTRY => physics_activity::run(cx, reserve, record).await,
        sound_history::ENTRY => sound_history::run(cx, reserve, record).await,
        recording_playback::ENTRY => recording_playback::run(cx, reserve, record).await,
        cluster_visibility::ENTRY => cluster_visibility::run(cx, reserve, record).await,
        _ => panic!("tick_phases: phase {entry:#x} is not one of ENTRIES"),
    }
}

/// Lays out guest memory where every phase here does nothing: for the
/// driver's tests, which run the whole tick on a sparse guest.
#[cfg(test)]
pub(crate) fn idle(g: &mut guest_layout::testing::FakeGuest) {
    game_over_fade::tests::idle(g);
    sound_history::tests::idle(g);
    physics_activity::tests::idle(g);
    game_save_policy::tests::idle(g);
    object_list_update::tests::idle(g);
    state_4f55ec::tests::idle(g);
    game_over_check::tests::idle(g);
    screen_shake::tests::idle(g);
    net_flag_decay::tests::idle(g);
    time_clock::tests::idle(g);
    input_random::tests::idle(g);
    game_results::tests::idle(g);
    recording_playback::tests::idle(g);
    cluster_visibility::tests::idle(g);
}
