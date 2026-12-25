//! The tick phases ported from the lifted bodies one phase at a time
//! (docs/engine/sim-bridge/notes/2026-11-28-sim-guest-calls.md, "Per tick";
//! docs/engine/sim-rewrite.md, "The tick driver"). Each module is one
//! phase: its own body and the callees ported with it, over guest memory,
//! with the guest's reads, writes and calls in retail order.
//!
//! A callee owned by another subsystem stays a guest call, named in the
//! module's `GUEST_CALLS`. A path no port covers yet panics by name.
//!
//! The driver binds each remaining memory-backed phase to a concrete
//! handler in [`MemoryPhase`]. Screen shake and the object walks use
//! world rows instead.

use guest_layout::entry::{Cx, EntryError};

pub mod cluster_visibility;
pub mod fpu;
pub mod object_walks;
pub mod physics_activity;
pub mod recording_playback;
pub mod screen_shake;
pub mod sound_classes;
pub mod sound_history;

/// Tick implementations that still read the guest's data layout directly.
/// Every variant has a Rust body. The guest entry is only used for comparison
/// and for tracing calls across the boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryPhase {
    RecordedAnimations,
    SoundHistory,
    MatchRules,
    Scripts,
    ClusterVisibility,
    PhysicsActivity,
}

impl MemoryPhase {
    pub async fn run(self, cx: &Cx, reserve: u32) -> Result<(), EntryError> {
        match self {
            Self::RecordedAnimations => recording_playback::run(cx, reserve).await,
            Self::SoundHistory => sound_history::run(cx).await,
            Self::MatchRules => crate::game_shared::run(cx, reserve).await,
            Self::Scripts => crate::hs_update::run(cx, reserve).await,
            Self::ClusterVisibility => cluster_visibility::run(cx, reserve).await,
            Self::PhysicsActivity => physics_activity::run(cx, reserve).await,
        }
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
