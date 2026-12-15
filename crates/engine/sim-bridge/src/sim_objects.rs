//! The object update, phase 3 of the simulation rewrite
//! (docs/engine/sim-objects/object-update.md; design docs/engine/sim-objects/sim-rewrite-objects.md),
//! always installed, with no switch.
//!
//! Every body in `engine::sim_objects::BODIES` but the aim update `c7840`
//! (the animation subsystem's, `crate::sim_native`) and those a typed entry
//! replaces ([`typed`]) gets its entry and its return sites ([`table`]). At
//! either, the Rust
//! runs the body and every body it reaches ([`objects::drive_with`]); a
//! true callout to code with no body is made in place where the runtime
//! can (`ExecCtx::call_inline`, docs/runtime/sim-10x-callouts.md) and the
//! Rust frame carries on at its site. No body hands a call to its
//! original: one entered outside the float environment its arithmetic
//! assumes is counted (`float_env`, `native_walk::Refusal`) and still
//! answered. The per-function ports at a point a body owns
//! (`sim_physics::PORTS`, `sim_native::ENTRIES`) stay test oracles.
//!
//! A body whose point another feature hooks too is guarded when the plan
//! is installed (`hooks::install::guard_shared_bodies`): calls into it go
//! through its chain, so those hooks run around the body. The damage
//! update is a typed entry (`crate::sim_damage_update`), so the Halo 1 health
//! model's `before` and `after` on it run around the entry by the chain.
//!
//! The tick's combat events (`sim_state::events`) are recorded by
//! observers at the damage report and the player kill credit, and the
//! buffer is emptied at the tick's entry (docs/engine/sim-objects/object-update.md,
//! "Slice 8 body"); finalize records its `ObjectDeleted` events into the
//! same buffer.
//!
//! The node matrices `bd090` and the function value `bab40` are typed
//! entries (`crate::sim_post_pose`, `crate::sim_function_values`), so the
//! table leaves their bodies out. The tag-function curve evaluator
//! `13b390` is Rust's ([`install_curve_arm`]).
//!
//! [`crate::sim_native::SimNative`] calls [`install`]: the bodies hold no
//! state, so the feature's snapshot policy does not change. The curve
//! arm's counters and the function library
//! (`engine::sim_objects::functions::library`) are the map's, cleared
//! after a map load.
use hooks::Builder;
use guest_layout::points;
use engine::sim_objects::native_walk::{self, Refusal};
use engine::sim_objects::{self as objects, Table, damage};
use runtime::{CpuAbi, ExecCtx, Fallback, Guest, GuestFault, Inline, TransferAbi};
use std::sync::LazyLock;

/// The label of the bodies' implementations.
pub const OBJECTS: &str = "sim.native.objects";

/// The installed bodies: every body but the aim update `c7840`, with the
/// float-free ones marked (`native_walk::FLOAT_FREE`).
pub fn table() -> &'static Table {
    static TABLE: LazyLock<Table> = LazyLock::new(|| build_table().expect("BODIES is consistent"));
    &TABLE
}

/// [`table`]'s build: `BODIES` less the aim update and every body a typed
/// entry replaces. Its own function so a broken table fails in a test
/// (`the_installed_table_builds_without_the_typed_bodies`), not at boot.
fn build_table() -> Result<Table, objects::TableError> {
    Table::new(installed_bodies()).map(|t| t.float_free(native_walk::FLOAT_FREE))
}

/// The bodies [`table`] holds.
fn installed_bodies() -> impl Iterator<Item = &'static objects::Body> {
    objects::BODIES
        .iter()
        .filter(|b| b.point.base != points::UNIT_AIM_UPDATE.base && typed(b.point.base).is_none())
}

/// The label of the typed entry that replaces the body at `entry`, if one
/// does: typed Rust over typed guest callouts, one row per module in
/// [`crate::typed_entries::ALL`].
pub fn typed(entry: u32) -> Option<&'static str> {
    crate::typed_entries::label(entry)
}

/// Whether a body owns `addr`, so the per-function port there stands down.
pub fn owns(addr: u32) -> bool {
    table().owns(addr)
}

pub(crate) fn install(b: &mut Builder) {
    for &(_, calls) in engine::sim_objects::GUEST_CALL_LISTS {
        b.calls_guest_slice(calls);
    }
    for calls in engine::sim_physics::OBJECT_GUEST_CALL_LISTS {
        b.calls_guest_slice(calls);
    }
    install_bodies(b, table());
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

/// Every body of `table`, each entry and site answered by the Rust
/// ([`segment`]). The per-object updates and complete leaf bodies are marked
/// [`hooks::HookRef::replaces_guest`] (`native_walk::REPLACES_GUEST`).
fn install_bodies(b: &mut Builder, table: &'static Table) {
    for &body in table.bodies() {
        let point = body.point;
        let sites = body.sites;
        let hook = b
            .raw()
            .implement(point, OBJECTS, move |cpu, ctx, pc| {
                assert!(pc == point.base || sites.contains(&pc), "{}: entry at {pc:#x}", point.name);
                segment(cpu, ctx, table, pc)
            })
            .resumes(sites)
            .context_only()
            // Another feature hooks this point too: calls go through the
            // chain (`hooks::install::guard_shared_bodies`).
            .when_shared(move |entry| {
                table.guard(entry);
            });
        if native_walk::REPLACES_GUEST.contains(&point.base) {
            hook.replaces_guest();
        }
    }
}

/// One entry or site of a body of `table` at `pc`: the Rust runs it and
/// every body it reaches, and carries on after each true callout the
/// runtime makes in place ([`drive_in_place`]). A float environment off
/// the body's is counted (`float_env`) and the Rust still answers. Each
/// callout is counted ([`native_walk::callout`]).
fn segment(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    table: &'static Table,
    pc: u32,
) -> Result<TransferAbi, GuestFault> {
    drive_in_place(
        cpu,
        ctx,
        table,
        pc,
        pc != table.at(pc).expect("installed object segment").0.point.base,
        |cpu, pc| {
            if !table.supports_at(pc, cpu) {
                native_walk::refused(pc, Refusal::FloatEnv);
            }
            true
        },
        |cpu, g, pc| drive(cpu, g, table, pc),
        native_walk::callout,
        |_, _, _| None,
    )
}

/// Run `drive` from `pc` (an entry, or a site when `site`) under a memory
/// guard, then make the true callout it ends with in place
/// (`ExecCtx::call_inline`, docs/runtime/sim-10x-callouts.md) and carry on
/// at its site, until a transfer leaves for the runner: a return or tail
/// jump out of the table, or a callout the runtime left to it (`note`
/// hears each callout's site and why). Where `admit` refuses the Rust at
/// `pc` the original runs, at its resume when `pc` is a site (only the
/// sound table, `crate::sim_sound`, refuses; the object bodies' `admit`
/// counts and admits). Only a call to a body site is made in place, so
/// the runner's resume registration is the one an inline handoff returns
/// through. `continue_in_rust` handles callouts whose bodies use a
/// continuation token instead of an image resume.
fn drive_in_place(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    table: &Table,
    mut pc: u32,
    mut site: bool,
    mut admit: impl FnMut(&CpuAbi, u32) -> bool,
    mut drive: impl FnMut(&mut CpuAbi, &mut Guest, u32) -> objects::Result<TransferAbi>,
    mut note: impl FnMut(u32, Option<Fallback>),
    continue_in_rust: impl Fn(&mut CpuAbi, &mut ExecCtx, TransferAbi)
        -> Option<Result<TransferAbi, GuestFault>>,
) -> Result<TransferAbi, GuestFault> {
    loop {
        if !admit(cpu, pc) {
            return original(cpu, ctx, pc, site);
        }
        let transfer = {
            let mut mem = ctx.memory();
            drive(cpu, &mut mem, pc)?
        };
        let at = transfer.resume_pc;
        if transfer.kind != runtime::abi::CALL || !table.resumes(at) {
            return Ok(transfer);
        }
        if let Some(next) = continue_in_rust(cpu, ctx, transfer) {
            return next;
        }
        match ctx.call_inline(cpu, transfer.target_pc, at) {
            Inline::Returned => {
                note(at, None);
                (pc, site) = (at, true);
            }
            Inline::Leave { transfer, why } => {
                note(at, Some(why));
                return Ok(transfer);
            }
        }
    }
}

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

/// Run the body at `pc` and every body it reaches in `table`, each
/// segment counted (`native_walk::segment`).
fn drive(cpu: &mut CpuAbi, g: &mut Guest, table: &Table, pc: u32) -> objects::Result<TransferAbi> {
    objects::drive_with(cpu, g, table, pc, native_walk::segment)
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

/// Install `table`'s bodies under `label`, each call admitted only inside
/// the table's float environment (else the original runs), for a table
/// that is not the object update's; the tests install their own tables.
#[cfg(test)]
pub(crate) fn install_table(
    b: &mut Builder,
    table: &'static Table,
    label: &'static str,
    generated_sites: fn(u32) -> &'static [u32],
) {
    for &body in table.bodies() {
        let point = body.point;
        b.raw()
            .implement(point, label, move |cpu, ctx, pc| {
                let site = pc != point.base && body.sites.contains(&pc);
                if pc != point.base && !site {
                    return original(cpu, ctx, pc, site);
                }
                drive_in_place(
                    cpu,
                    ctx,
                    table,
                    pc,
                    site,
                    |cpu, _| table.supports(cpu),
                    |cpu, g, pc| drive(cpu, g, table, pc),
                    |_, _| {},
                    |_, _, _| None,
                )
            })
            .resumes(body.sites)
            .generated_resumes(generated_sites(point.base))
            .context_only()
            .when_shared(move |entry| {
                table.guard(entry);
            });
    }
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
    use guest_layout::points;
    use engine::sim_objects::{Body, Cx, Next};

    fn ret(_: &mut Cx<'_>, _: u32) -> objects::Result<Next> {
        Ok(Next::Ret { pop: 4 })
    }

    static PRE_SITES: [u32; 2] = [0xb6f6e, 0xb6f7f];
    static TEST_BODIES: [Body; 2] = [
        Body { point: &points::OBJECTS_PRE_PHYSICS, sites: &PRE_SITES, run: ret },
        Body { point: &points::OBJECT_FUNCTION_VALUE, sites: &[], run: ret },
    ];

    fn test_table() -> &'static Table {
        static T: std::sync::LazyLock<Table> =
            std::sync::LazyLock::new(|| Table::new(TEST_BODIES.iter()).unwrap());
        &T
    }

    #[test]
    fn every_body_but_the_aim_update_installs_with_its_sites() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        for body in objects::BODIES {
            let implement = plan.chains[&body.point.base].implement.as_ref().unwrap();
            if body.point.base == points::UNIT_AIM_UPDATE.base {
                assert_eq!(implement.label, crate::sim_native::ANIM, "the animation subsystem's");
                continue;
            }
            if let Some(label) = typed(body.point.base) {
                assert_eq!(implement.label, label, "the typed entry's");
                continue;
            }
            assert_eq!(implement.label, OBJECTS, "{}", body.point.name);
            assert_eq!(implement.continuation_sites().0, body.sites);
            assert_eq!(
                implement.replaces_guest(),
                native_walk::REPLACES_GUEST.contains(&body.point.base),
                "{}",
                body.point.name
            );
        }
        // The bodies hold no state; the manager keeps the "sim-native"
        // section, with no bytes.
        assert!(plan.save_sections().iter().all(|(_, bytes)| bytes.is_empty()));
        // The node matrices and the function value are typed entries.
        for point in [&points::OBJECT_NODE_MATRICES, &points::OBJECT_FUNCTION_VALUE] {
            assert!(typed(point.base).is_some(), "{}", point.name);
            assert!(plan.chains[&point.base].implement.as_ref().unwrap().replaces_guest(), "{}", point.name);
        }
        // The switches are gone.
        for gone in ["impl.sim.native.objects", "impl.sim.native.objects.functions"] {
            assert!(Switches::parse(gone).is_err(), "{gone}");
        }
    }

    #[test]
    fn every_body_entry_is_installed_with_its_sites() {
        let mut registry = Registry::new(Switches::defaults());
        let feature = Installs(test_table());
        registry.add(&feature).unwrap();
        let plan = registry.build(&Base).unwrap();
        assert_eq!(plan.chains.len(), TEST_BODIES.len());
        for body in &TEST_BODIES {
            let implement = plan.chains[&body.point.base].implement.as_ref().unwrap();
            assert_eq!(implement.label, OBJECTS);
            assert_eq!(implement.continuation_sites().0, body.sites);
        }
    }

    #[test]
    fn the_installed_table_builds_without_the_typed_bodies() {
        let table = build_table().expect("the installed table builds");
        // The typed entries' bodies are left out, `bd090` and `bab40` among
        // them; every other body is in, with its sites.
        for point in [&points::OBJECT_NODE_MATRICES, &points::OBJECT_FUNCTION_VALUE, &points::UNIT_AIM_UPDATE] {
            assert!(!table.owns(point.base), "{}", point.name);
        }
        assert!(objects::BODIES.iter().any(|b| b.point.base == points::OBJECT_NODE_MATRICES.base), "bd090 stays an oracle");
        assert!(objects::BODIES.iter().any(|b| b.point.base == points::OBJECT_FUNCTION_VALUE.base), "bab40 stays an oracle");
        assert_eq!(table.bodies().len(), installed_bodies().count());
        for body in installed_bodies() {
            assert!(table.owns(body.point.base), "{}", body.point.name);
            for &site in body.sites {
                assert_eq!(table.at(site).map(|(b, _)| b.point.base), Some(body.point.base), "{} site {site:#x}", body.point.name);
            }
        }
    }

    #[test]
    fn ports_at_owned_points_stand_down() {
        assert!(owns(points::OBJECT_SPATIAL_VISIT.base));
        // A typed entry owns its point, not the body table.
        for point in [
            &points::OBJECT_PRE_UPDATE,
            &points::OBJECT_TYPE_POSE,
            &points::OBJECT_TYPE_AFTER_ROOT,
            &points::OBJECT_NODE_MATRICES,
            &points::OBJECT_FUNCTION_VALUE,
        ] {
            assert!(!owns(point.base), "{}", point.name);
        }
        // The aim update is the animation subsystem's.
        assert!(!owns(points::UNIT_AIM_UPDATE.base));
        // A site is not an entry: the port there is not displaced by it.
        let site = objects::TABLE.at(points::OBJECTS_PRE_PHYSICS.base).unwrap().0.sites[0];
        assert!(!owns(site));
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

    #[test]
    fn the_function_value_and_typed_rows_carry_their_labels() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        let value = plan.chains[&points::OBJECT_FUNCTION_VALUE.base].implement.as_ref().unwrap();
        assert_eq!(value.label, crate::sim_function_values::LABEL);
        // Every point a registry row replaces is that row's typed entry,
        // under the row's label.
        for (label, point) in crate::typed_entries::replaced() {
            let implement = plan.chains[&point.base].implement.as_ref().unwrap();
            assert_eq!(implement.label, label, "{}", point.name);
            assert_eq!(Some(implement.label), typed(point.base), "{}", point.name);
            assert!(!owns(point.base), "{}", point.name);
        }
        // Finalize's deletion events and the combat events are emptied by
        // the tick driver's first row, not by a hook: nothing observes
        // `GAME_TICK` here.
        assert!(plan.chains.get(&points::GAME_TICK.base).is_none_or(|c| c.observe_before.is_empty()));
    }

    /// Outside the float environment, the root leaf `baf80` (float-free)
    /// is the Rust's and counted as a segment, and the spatial visit
    /// `bb050` (SSE) is the Rust's too, counted as `float_env`; the guest
    /// runs neither.
    #[test]
    fn a_body_answers_outside_the_float_environment_and_counts_it() {
        use runtime::guest::Permissions;
        use runtime::{Dispatch, Runtime};
        const STACK: u32 = 0x0057_0800;
        const CALLER: u32 = 0x0001_2345;
        let visit = points::OBJECT_SPATIAL_VISIT.base;
        let root = points::OBJECT_ROOT.base;
        // Two bodies of the live table.
        assert!(owns(visit) && owns(root));
        static T: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| {
            Table::new(objects::BODIES.iter().filter(|b| {
                [points::OBJECT_SPATIAL_VISIT.base, points::OBJECT_ROOT.base].contains(&b.point.base)
            }))
            .unwrap()
            .float_free(native_walk::FLOAT_FREE)
        });
        let table = || -> &'static Table { &T };
        let mut d = Dispatch::default();
        d.register_generated_rust(visit, |_, _, _| panic!("bb050 is never the guest's")).unwrap();
        d.register_generated_rust(root, |_, _, _| panic!("the root leaf is never the guest's")).unwrap();
        let mut g = Guest::new();
        g.map_zeroed(0x0057_0000, 0x1000, Permissions::RW).unwrap();
        g.set_u32(STACK, CALLER).unwrap();
        let mut ctx = ExecCtx::new(Runtime::new(g, d), 1);
        let count = |entry: u32| native_walk::stats().into_iter().find(|s| s.entry == entry).unwrap();
        // Flush to zero.
        let ftz = || {
            let mut cpu = CpuAbi { esp: STACK, ecx: u32::MAX, mxcsr: 0x9f80, ..Default::default() };
            cpu.x87.control = 0x027f;
            cpu
        };
        let before = (count(root), count(visit));
        let mut cpu = ftz();
        let t = segment(&mut cpu, &mut ctx, table(), root).unwrap();
        assert_eq!(t, TransferAbi::ret(CALLER));
        assert_eq!((cpu.eax, cpu.esp), (u32::MAX, STACK + 4));
        assert_eq!(count(root).segments, before.0.segments + 1);
        assert_eq!(count(root).refused, before.0.refused, "float-free");
        // bb050 over globals the guest does not map: the Rust body runs,
        // and faults or calls out, but never enters its original.
        let mut cpu = ftz();
        let _ = segment(&mut cpu, &mut ctx, table(), visit);
        assert_eq!(count(visit).refused[0], before.1.refused[0] + 1);
    }

    static DAMAGE_BODIES: [Body; 2] = [
        Body { point: &points::OBJECTS_PRE_PHYSICS, sites: &PRE_SITES, run: ret },
        Body { point: &points::OBJECT_DAMAGE_UPDATE, sites: &[], run: ret },
    ];

    /// A feature with a `before` at the damage update, as the Halo 1
    /// health model has.
    struct HooksDamage;

    impl hooks::Feature for HooksDamage {
        fn manifest(&self) -> hooks::Manifest {
            hooks::Manifest::new("damage-hook-test", "a before at the damage update")
        }
        fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
            b.snapshot(hooks::SnapshotPolicy::Stateless);
            b.raw().before(&points::OBJECT_DAMAGE_UPDATE, "test", |_| Ok(hooks::Flow::Continue));
            Ok(())
        }
    }

    #[test]
    fn a_body_another_feature_hooks_is_guarded_and_the_others_are_not() {
        static T: std::sync::LazyLock<Table> =
            std::sync::LazyLock::new(|| Table::new(DAMAGE_BODIES.iter()).unwrap());
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&Installs(&T)).unwrap();
        registry.add(&HooksDamage).unwrap();
        let plan = registry.build(&Base).unwrap();
        hooks::install::guard_shared_bodies(plan.chains.values());
        assert!(T.guarded(points::OBJECT_DAMAGE_UPDATE.base));
        assert!(!T.guarded(points::OBJECTS_PRE_PHYSICS.base));

        // Alone, nothing is guarded.
        static U: std::sync::LazyLock<Table> =
            std::sync::LazyLock::new(|| Table::new(DAMAGE_BODIES.iter()).unwrap());
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&Installs(&U)).unwrap();
        let plan = registry.build(&Base).unwrap();
        hooks::install::guard_shared_bodies(plan.chains.values());
        assert!(!U.guarded(points::OBJECT_DAMAGE_UPDATE.base));
    }

    /// A feature that installs a given table, so the installer is tested
    /// on bodies of its own.
    struct Installs(&'static Table);

    impl hooks::Feature for Installs {
        fn manifest(&self) -> hooks::Manifest {
            hooks::Manifest::new("sim-objects-test", "test bodies")
        }
        fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
            b.snapshot(hooks::SnapshotPolicy::Stateless);
            install_table(b, self.0, OBJECTS, |_| &[]);
            Ok(())
        }
    }
}
