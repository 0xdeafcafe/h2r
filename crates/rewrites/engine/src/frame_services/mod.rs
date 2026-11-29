//! The services the frame steps, not the simulation's rows
//! (docs/engine/sim-world-design.md, "Outside the World"): the resource
//! cache's tick ([`resource_cache`], retail's tick phase 24 `0x123430`) and
//! the net levels' fall ([`net_levels`], phase 25 `0x225730`). Both read
//! the wall clock or the cache's age, not the simulation's state, so the
//! `World` does not hold them and the tick table has no row for either.
//!
//! [`step`] runs them once per tick number, after the table and before the
//! node matrices. A service addresses guest memory itself and makes its own
//! guest calls: the cache's placement `0x123550` and read `0x1235b0`, and
//! the network's net-record update `0x18fe9e`. There is no row seam: what
//! they read is outside the stores, and what they write is imported at the
//! next tick's first seam.

use std::sync::Mutex;

use guest_layout::entry::{Cx, EntryError};

pub mod net_levels;
pub mod resource_cache;

/// The guest phases the services replace (`hooks` removes them from the
/// lift, as the table's Rust rows are).
pub const PHASES: &[(u32, &str)] =
    &[(resource_cache::ENTRY, "tick_phase_object_list_update"), (net_levels::ENTRY, "tick_phase_net_flag_decay")];

/// Runs the services once for the tick number the game-time record holds:
/// `last` is the number they last ran for, and a tick that held the count
/// (a clear run flag) does not run them again.
pub async fn step(cx: &Cx, reserve: u32, last: &Mutex<Option<u32>>) -> Result<(), EntryError> {
    let tick = cx.read(|m| {
        m.u32(guest_layout::points::GAME_TIME.base).and_then(|t| m.u32(t.wrapping_add(crate::sim_tick::TIME_TICK)))
    })?;
    {
        let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
        if *last == Some(tick) {
            return Ok(());
        }
        *last = Some(tick);
    }
    resource_cache::run(cx, reserve).await?;
    net_levels::run(cx, reserve).await
}

/// One service by its guest entry, for the differential tests.
pub async fn run_entry(cx: &Cx, reserve: u32, entry: u32) -> Result<(), EntryError> {
    match entry {
        resource_cache::ENTRY => resource_cache::run(cx, reserve).await,
        net_levels::ENTRY => net_levels::run(cx, reserve).await,
        _ => panic!("frame_services: {entry:#x} is not one of PHASES"),
    }
}
