//! The services the frame steps, not the simulation's rows
//! (docs/rewrites/sim-world/sim-world-design.md, "Outside the World"): the resource
//! cache's tick ([`resource_cache`], retail's tick phase 24 `0x123430`) and
//! the net levels' fall ([`net_levels`], phase 25 `0x225730`). Both read
//! the wall clock or the cache's age, not the simulation's state, so the
//! `World` does not hold them and the tick table has no row for either.
//!
//! [`step`] runs them inside the table's walk, between the timed block and
//! `first_person` (`sim_tick::run_table`), where `game_tick` calls them. A service addresses guest memory itself and makes its own
//! guest calls: the cache's placement `0x123550` and read `0x1235b0`, and
//! the network's net-record update `0x18fe9e`. There is no row seam: what
//! they read is outside the stores, and what they write is imported at the
//! next tick's first seam.

use guest_layout::entry::{Cx, EntryError};

pub mod net_levels;
pub mod resource_cache;

/// The guest phases the services replace (`hooks` removes them from the
/// lift, as the table's Rust rows are).
pub const PHASES: &[(u32, &str)] =
    &[(resource_cache::ENTRY, "tick_phase_object_list_update"), (net_levels::ENTRY, "tick_phase_net_flag_decay")];

/// Runs the services, phases 24 then 25, as `game_tick` calls them: the
/// table's driver calls it before `first_person`, in a tick whose run flag is
/// set (the phases do not run otherwise).
pub async fn step(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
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
