//! The object update's installer, always on, with no switch
//! (docs/engine/sim-objects/object-update.md; design
//! docs/engine/sim-objects/sim-rewrite-objects.md).
//!
//! Every object function the update reaches is a typed entry over the
//! `sim_objects` kernels, one row per module in [`crate::typed_entries::ALL`]
//! ([`typed`] names the row that replaces a point); the walks and the
//! per-object updates are rows of the tick table
//! (`engine::tick_phases::object_walks`). [`install`] adds those entries,
//! the guest calls the object physics ports declare, the event observers
//! and the tag-function curve evaluator `13b390` ([`install_curve_arm`]).
//!
//! The tick's combat events (`sim_state::events`) are recorded by
//! observers at the damage report and the player kill credit, and the
//! buffer is emptied at the tick's entry (docs/engine/sim-objects/object-update.md,
//! "Slice 8 body"); finalize records its `ObjectDeleted` events into the
//! same buffer. The damage update is a typed entry
//! (`crate::sim_damage_update`), so the Halo 1 health model's `before` and
//! `after` on it run around the entry by the chain.
//!
//! [`crate::sim_native::SimNative`] calls [`install`]: nothing here holds
//! state, so the feature's snapshot policy does not change. The curve
//! arm's counters and the function library
//! (`engine::sim_objects::functions::library`) are the map's, cleared
//! after a map load.
use hooks::Builder;
use guest_layout::points;
use engine::sim_objects::damage;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};

/// The label of the curve evaluator's implementation.
pub const OBJECTS: &str = "sim.native.objects";

/// The label of the typed entry that replaces the function at `entry`, if
/// one does: typed Rust over typed guest callouts, one row per module in
/// [`crate::typed_entries::ALL`].
pub fn typed(entry: u32) -> Option<&'static str> {
    crate::typed_entries::label(entry)
}

pub(crate) fn install(b: &mut Builder) {
    for calls in engine::sim_physics::OBJECT_GUEST_CALL_LISTS {
        b.calls_guest_slice(calls);
    }
    crate::typed_entries::install(b);
    install_events(b);
    crate::sim_damage_flash::install(b);
    install_curve_arm(b);
    // The curve arm's counters and the function library are the map's: a
    // new map starts over.
    b.raw().observe_before(&points::CACHE_TAGS_LOAD, CURVE_ARM_RESET, |_| {
        engine::sim_objects::functions::parity::reset()
    });
    b.raw().observe_before(&points::CACHE_TAGS_LOAD, FUNCTION_LIBRARY_RESET, |_| {
        engine::sim_objects::functions::library::reset()
    });
    // `sim.pools`' counts are the map's too (docs/extensions/agent/agent-api-world.md,
    // "`sim.pools`"): the collector's, and the physics pressure check's, whose
    // own module (`crate::sim_physics`) hooks no map load.
    b.raw().observe_before(&points::CACHE_TAGS_LOAD, POOL_COUNTS_RESET, |_| {
        sim_objects::object_callouts::collect_counts::reset();
        engine::havok_pressure::counts::reset();
    });
}

/// The map-load observer that clears the curve evaluator's counters.
const CURVE_ARM_RESET: &str = "objects: reset the curve arm";
/// The map-load observer that clears the collector's and the pressure
/// check's counts.
const POOL_COUNTS_RESET: &str = "objects: reset the pool counts";
/// The map-load observer that clears the function library.
const FUNCTION_LIBRARY_RESET: &str = "objects: reset the function library";

/// The tag-function curve evaluator `13b390` (`FUNCTION_EVALUATE`): Rust
/// answers every call (`engine::sim_objects::functions::parity::enter`),
/// the idiomatic kernel or, for what it does not carry, the
/// register-level port.
fn install_curve_arm(b: &mut Builder) {
    use engine::sim_objects::functions::parity;
    let point = &points::FUNCTION_EVALUATE;
    b.raw()
        .implement(point, OBJECTS, move |cpu, ctx, pc| {
            if pc != point.base {
                unimplemented!("objects curve: entered at {pc:#x}, not the entry");
            }
            let target = {
                let mem = ctx.memory();
                parity::enter(cpu, &mem)
            };
            Ok(TransferAbi::ret(target))
        })
        .context_only()
        .optional()
        .replaces_guest();
}

/// The event observers. They write only the game thread's event buffer.
fn install_events(b: &mut Builder) {
    b.raw()
        .observe_before(&points::DAMAGE_REPORT, "events: damage", |o| {
            if let (Some(report), Some(victim)) = (o.arg_u32("report"), o.arg_u32("victim")) {
                damage::damage_report(&o.guest(), report, victim);
                damage::trace_depleting(&o.guest(), o.cpu.esp, report, victim);
            }
        })
        .optional();
    b.raw().observe_before(&points::PLAYER_KILLED, "events: kill", |o| {
        damage::player_killed(&o.guest(), o.cpu.esp);
    });
}

/// The original at an entry, or its resume at a site.
pub(crate) fn original(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32, site: bool) -> Result<TransferAbi, GuestFault> {
    let original = if site {
        ctx.runtime().resolve_original_resume(pc)
    } else {
        ctx.runtime().resolve_original(pc).map(|h| (h, pc))
    };
    let (handler, selector) = original.ok_or(GuestFault {
        addr: pc,
        len: 1,
        access: runtime::guest::Access::Execute,
        reason: runtime::guest::FaultReason::Unmapped,
    })?;
    Ok(handler.invoke(cpu, ctx, selector))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim_native::SimNative;
    use hooks::{Base, Registry, Switches};

    #[test]
    fn every_typed_row_installs_under_its_label() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        // Every point a registry row replaces is that row's typed entry,
        // under the row's label.
        for (label, point) in crate::typed_entries::replaced() {
            let implement = plan.chains[&point.base].implement.as_ref().unwrap();
            assert_eq!(implement.label, label, "{}", point.name);
            assert_eq!(Some(implement.label), typed(point.base), "{}", point.name);
        }
        // The node matrices and the function value are typed entries.
        for point in [&points::OBJECT_NODE_MATRICES, &points::OBJECT_FUNCTION_VALUE] {
            assert!(typed(point.base).is_some(), "{}", point.name);
            assert!(plan.chains[&point.base].implement.as_ref().unwrap().replaces_guest(), "{}", point.name);
        }
        let value = plan.chains[&points::OBJECT_FUNCTION_VALUE.base].implement.as_ref().unwrap();
        assert_eq!(value.label, crate::sim_function_values::LABEL);
        // The aim update is the animation subsystem's, not a typed row.
        assert_eq!(typed(points::UNIT_AIM_UPDATE.base), None);
        // Nothing here holds state; the manager keeps the "sim-native"
        // section, with no bytes.
        assert!(plan.save_sections().iter().all(|(_, bytes)| bytes.is_empty()));
        // Finalize's deletion events and the combat events are emptied by
        // the tick driver's first row, not by a hook: nothing observes
        // `GAME_TICK` here.
        assert!(plan.chains.get(&points::GAME_TICK.base).is_none_or(|c| c.observe_before.is_empty()));
        // The switches are gone.
        for gone in ["impl.sim.native.objects", "impl.sim.native.objects.functions"] {
            assert!(Switches::parse(gone).is_err(), "{gone}");
        }
    }

    #[test]
    fn events_are_recorded_at_the_tick_the_damage_report_and_the_kill() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        for (point, label) in [
            (&points::DAMAGE_REPORT, "events: damage"),
            (&points::PLAYER_KILLED, "events: kill"),
        ] {
            let chain = &plan.chains[&point.base];
            assert!(chain.observe_before.iter().any(|h| h.label == label), "{}", point.name);
        }
    }

    #[test]
    fn a_converted_effects_flash_wraps_the_damage_feedback() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        let chain = &plan.chains[&points::DAMAGE_FLASH.base];
        let label = crate::sim_damage_flash::LABEL;
        assert!(chain.before.iter().any(|h| h.label == label));
        assert!(chain.after.iter().any(|h| h.label == label));
    }

    #[test]
    fn a_map_load_resets_the_curve_arm_and_the_function_library() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        let load = &plan.chains[&points::CACHE_TAGS_LOAD.base];
        for label in [CURVE_ARM_RESET, FUNCTION_LIBRARY_RESET, POOL_COUNTS_RESET] {
            assert!(load.observe_before.iter().any(|h| h.label == label), "{label}");
        }
    }

    #[test]
    fn the_curve_evaluator_is_the_kernels() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        let chain = &plan.chains[&points::FUNCTION_EVALUATE.base];
        let implement = chain.implement.as_ref().unwrap();
        assert_eq!(implement.label, OBJECTS);
        assert!(implement.optional);
        assert!(chain.observe_before.is_empty() && chain.observe_after.is_empty());
        assert!(implement.continuation_sites().0.is_empty());
    }
}
