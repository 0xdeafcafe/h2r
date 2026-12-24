//! The four lifecycle drivers as Rust entries (docs/engine/engine/world-teardown.md,
//! lane L1): new map `0x137ca0`, dispose map `0x137d00`, activate BSP
//! `0x137d40` and deactivate BSP `0x137da0`, each `engine::lifecycle`'s walk
//! over the table. The walk calls the lifted callbacks and the native
//! object slots in retail order.
//!
//! Each entry replaces its whole guest driver. `engine::lifecycle::guest_call_slice`
//! declares the calls derived from the guest slots plus `_controlfp` and the
//! options copy; the objects row's native callbacks declare their own calls.
//! The walk retains the original callback order, including the agent's
//! `ReactivateStructure` (`STRUCTURE_BSP_DEACTIVATE` then
//! `STRUCTURE_BSP_ACTIVATE`) path through these same addresses.
use guest_layout::points;
use hooks::Builder;

/// The hooks' label.
pub const LIFECYCLE: &str = "sim.native.lifecycle";

/// Declares the drivers' own guest calls and installs the four entries.
pub fn install(b: &mut Builder) {
    use ::sim_objects::table::lifecycle::{self as objects, addr};

    b.calls_guest_slice(engine::lifecycle::guest_call_slice());
    // Row 27, columns 2..=5. Walk runs these four bodies directly over
    // its Cx. The retail image test checks the readers and sole stored
    // reference of each entry. Nested callouts still use the dispatcher.
    b.calls_guest_slice(objects::GUEST_CALLS);
    b.replaces_guest_at(addr::NEW_MAP, "objects_initialize_for_new_map");
    b.replaces_guest_at(addr::DISPOSE_MAP, "objects_dispose_from_old_map");
    b.replaces_guest_at(addr::ACTIVATE_BSP, "objects_initialize_for_new_structure_bsp");
    b.replaces_guest_at(addr::DEACTIVATE_BSP, "objects_dispose_from_old_structure_bsp");
    b.raw().implement_async(&points::GAME_NEW_MAP, LIFECYCLE, engine::lifecycle::new_map).replaces_guest();
    b.raw().implement_async(&points::GAME_DISPOSE_MAP, LIFECYCLE, engine::lifecycle::dispose_map).replaces_guest();
    b.raw().implement_async(&points::STRUCTURE_BSP_ACTIVATE, LIFECYCLE, engine::lifecycle::activate_bsp).replaces_guest();
    b.raw().implement_async(&points::STRUCTURE_BSP_DEACTIVATE, LIFECYCLE, engine::lifecycle::deactivate_bsp).replaces_guest();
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

    #[test]
    fn the_four_drivers_are_replaced_and_all_callbacks_are_declared() {
        use std::collections::BTreeSet;

        let feature = hooks::from_fn("lifecycle-prune-test", |b| {
            install(b);
            Ok(())
        });
        let mut registry = hooks::Registry::new(hooks::Switches::defaults());
        registry.add(&feature).unwrap();
        let plan = registry.build(&hooks::Base).unwrap();

        let drivers = BTreeSet::from([
            engine::lifecycle::NEW_MAP,
            engine::lifecycle::DISPOSE_MAP,
            engine::lifecycle::ACTIVATE_BSP,
            engine::lifecycle::DEACTIVATE_BSP,
        ]);
        assert_eq!(plan.replaced(&drivers).keys().copied().collect::<BTreeSet<_>>(), drivers);
        for driver in &drivers {
            let implement = plan.chains[driver].implement.as_ref().expect("driver implementation");
            assert_eq!(implement.label, LIFECYCLE);
            assert!(implement.replaces_guest(), "{driver:#010x}");
        }

        // Guest slots run through the dispatcher. Native slots run directly
        // in Rust and only their nested guest calls need declarations.
        let table_calls = engine::lifecycle::TABLE
            .iter()
            .flat_map(|row| [row.new_map, row.dispose_map, row.activate_bsp, row.deactivate_bsp])
            .filter_map(engine::lifecycle::Slot::guest)
            .chain([engine::lifecycle::CONTROLFP, engine::lifecycle::COPY_OPTIONS])
            .collect::<BTreeSet<_>>();
        assert_eq!(
            table_calls,
            engine::lifecycle::guest_call_slice().iter().copied().collect::<BTreeSet<_>>()
        );

        let row = &engine::lifecycle::TABLE[27];
        let objects = [row.new_map, row.dispose_map, row.activate_bsp, row.deactivate_bsp].map(|slot| {
            let engine::lifecycle::Slot::Native { entry, .. } = slot else { panic!("expected native objects slot") };
            assert!(!plan.calls_guest.contains_key(&entry));
            entry
        });
        assert_eq!(plan.replaced_at.keys().copied().collect::<BTreeSet<_>>(), BTreeSet::from(objects));

        // Every guest slot and the objects row's nested calls must remain
        // lift roots in this lifecycle-only plan.
        for target in table_calls
            .into_iter()
            .chain(::sim_objects::table::lifecycle::GUEST_CALLS.iter().copied())
        {
            assert!(plan.calls_guest.contains_key(&target), "undeclared lifecycle callout {target:#010x}");
        }
    }
}
