//! The four lifecycle drivers as Rust entries (docs/rewrites/engine/world-teardown.md,
//! lane L1): new map `0x137ca0`, dispose map `0x137d00`, activate BSP
//! `0x137d40` and deactivate BSP `0x137da0`, each `engine::lifecycle`'s walk
//! over the table. Every row is still a guest call, so the game plays as
//! before; a lane that ports a row changes its `Slot` in `engine::lifecycle::TABLE`.
//!
//! The entries keep the lifted drivers (no `replaces_guest`): the table's
//! callbacks stay reachable through them, and the agent's `ReactivateStructure`
//! (`STRUCTURE_BSP_DEACTIVATE` then `STRUCTURE_BSP_ACTIVATE`) runs these
//! entries by the same addresses.
use guest_layout::points;
use hooks::Builder;

/// The hooks' label.
pub const LIFECYCLE: &str = "sim.native.lifecycle";

/// Declares the drivers' own guest calls and installs the four entries.
pub fn install(b: &mut Builder) {
    b.calls_guest_slice(&[engine::lifecycle::CONTROLFP, engine::lifecycle::COPY_OPTIONS]);
    // The objects row's four native slots call these themselves.
    b.calls_guest_slice(::sim_objects::table::lifecycle::GUEST_CALLS);
    b.raw().implement_async(&points::GAME_NEW_MAP, LIFECYCLE, engine::lifecycle::new_map);
    b.raw().implement_async(&points::GAME_DISPOSE_MAP, LIFECYCLE, engine::lifecycle::dispose_map);
    b.raw().implement_async(&points::STRUCTURE_BSP_ACTIVATE, LIFECYCLE, engine::lifecycle::activate_bsp);
    b.raw().implement_async(&points::STRUCTURE_BSP_DEACTIVATE, LIFECYCLE, engine::lifecycle::deactivate_bsp);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_entries_are_the_drivers() {
        assert_eq!(points::GAME_NEW_MAP.base, engine::lifecycle::NEW_MAP);
        assert_eq!(points::GAME_DISPOSE_MAP.base, engine::lifecycle::DISPOSE_MAP);
        assert_eq!(points::STRUCTURE_BSP_ACTIVATE.base, engine::lifecycle::ACTIVATE_BSP);
        assert_eq!(points::STRUCTURE_BSP_DEACTIVATE.base, engine::lifecycle::DEACTIVATE_BSP);
    }
}
