//! The netgame equipment state sized by `map::limits::Limits`
//! (docs/rewrites/engine/netgame-equipment.md): the game engine globals'
//! allocation and the four routines that address the state array by the
//! globals or read the object's entry byte signed, answered by
//! `engine::game_shared::netgame` with [`LIMITS`]. The per-tick update
//! `0x15ae70`, the spawner `0x15aad0` and its drop `0x15b1e0` stay lifted:
//! they take the array as an argument, which row 6 passes
//! (`engine::game_shared::update`).
use engine::game_shared::netgame::{self, LIMITS};
use guest_layout::entry::EntryFuture;
use guest_layout::points;
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};

pub const ID: &str = "netgame-equipment";
/// The hooks' label.
pub const LABEL: &str = "sim.native.netgame_equipment";

/// The five entries, each replaced whole.
pub const ENTRIES: [&points::Point; 5] = [
    &points::GAME_ENGINE_INITIALIZE,
    &points::NETGAME_STATE_CLEAR,
    &points::NETGAME_STATE_RESET,
    &points::NETGAME_STATE_REBIND,
    &points::NETGAME_ITEM_RELEASE,
];

/// The feature: every run, as the game engine globals are allocated at
/// start-up and the state is game state.
pub struct NetgameEquipment;

impl Feature for NetgameEquipment {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Netgame equipment state for the engine's entry limit")
            .always_on()
            .doc("docs/rewrites/engine/netgame-equipment.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // The array is in the game-state arena, saved and restored with it.
        b.snapshot(SnapshotPolicy::Stateless);
        b.calls_guest_slice(netgame::GUEST_CALLS);
        b.raw()
            .implement_async(&points::GAME_ENGINE_INITIALIZE, LABEL, |cx| -> EntryFuture {
                Box::pin(netgame::initialize(cx, LIMITS))
            })
            .replaces_guest();
        b.raw()
            .implement_async(&points::NETGAME_STATE_CLEAR, LABEL, |cx| -> EntryFuture {
                Box::pin(netgame::clear_entry(cx, LIMITS))
            })
            .replaces_guest();
        b.raw()
            .implement_async(&points::NETGAME_STATE_RESET, LABEL, |cx| -> EntryFuture {
                Box::pin(netgame::reset(cx, LIMITS))
            })
            .replaces_guest();
        b.raw()
            .implement_async(&points::NETGAME_STATE_REBIND, LABEL, |cx| -> EntryFuture {
                Box::pin(netgame::rebind_entry(cx, LIMITS))
            })
            .replaces_guest();
        b.raw()
            .implement_async(&points::NETGAME_ITEM_RELEASE, LABEL, |cx| -> EntryFuture {
                Box::pin(netgame::release_entry(cx, LIMITS))
            })
            .replaces_guest();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_five_entries_are_replaced_and_the_calls_declared() {
        use std::collections::BTreeSet;
        let mut registry = hooks::Registry::new(hooks::Switches::defaults());
        registry.add(&NetgameEquipment).unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        let entries: BTreeSet<u32> = ENTRIES.iter().map(|p| p.base).collect();
        assert_eq!(entries.len(), 5);
        assert_eq!(plan.replaced(&entries).keys().copied().collect::<BTreeSet<_>>(), entries);
        for entry in &entries {
            let implement = plan.chains[entry].implement.as_ref().expect("an implementation");
            assert_eq!(implement.label, LABEL);
            assert!(implement.replaces_guest(), "{entry:#010x}");
        }
        assert_eq!(
            [0x0015_7450, 0x0015_ace0, 0x0015_ad30, 0x0015_adb0, 0x0015_b220],
            ENTRIES.map(|p| p.base)
        );
    }
}
