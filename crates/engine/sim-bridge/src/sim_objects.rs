//! The object update, phase 3 of the simulation rewrite
//! (docs/engine/sim-objects/object-update.md; design docs/engine/sim-objects/sim-rewrite-objects.md),
//! always installed, with no switch.
//!
//! Every body in `engine::sim_objects::BODIES` but the aim update `c7840`
//! (the animation subsystem's, `crate::sim_native`) gets its entry and its
//! return sites ([`table`]): the walks, the per-object updates with
//! `bd090`, the type dispatchers and callbacks with their trees, the wake
//! leaves, the pose and after-root dispatchers, function values with
//! their imports, change colours, the post-update
//! shell, lights and the machine's slot `+48` query. At either, the Rust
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
//! The function value `bab40` runs the Rust evaluator
//! (`engine::sim_objects::functions::arm`) over its register-level body:
//! the evaluator answers once proven against the body, which answers
//! until then. The tag-function curve evaluator `13b390` is Rust's
//! ([`install_curve_arm`]).
//!
//! [`crate::sim_native::SimNative`] calls [`install`]: the bodies hold no
//! state, so the feature's snapshot policy does not change. The arms'
//! Rust-owned data and counters are the map's, cleared after a map load.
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
    static TABLE: LazyLock<Table> = LazyLock::new(|| {
        Table::new(
            objects::BODIES
                .iter()
                .filter(|b| b.point.base != points::UNIT_AIM_UPDATE.base && typed(b.point.base).is_none()),
        )
            .expect("BODIES is consistent")
            .float_free(native_walk::FLOAT_FREE)
    });
    &TABLE
}

/// The label of the typed entry that replaces the body at `entry`, if one
/// does: typed Rust over typed guest callouts (`crate::sim_projectile`,
/// `crate::sim_units`, `crate::sim_biped_leaves`, `crate::sim_biped`,
/// `crate::sim_creature`, `crate::sim_vehicle`, `crate::sim_item`,
/// `crate::sim_weapon`).
pub fn typed(entry: u32) -> Option<&'static str> {
    let projectile = crate::sim_projectile::REPLACED.iter().map(|p| (p.base, crate::sim_projectile::LABEL));
    let vehicle = crate::sim_vehicle::REPLACED.iter().map(|p| (p.base, crate::sim_vehicle::LABEL));
    let item = crate::sim_item::REPLACED.iter().map(|p| (p.base, crate::sim_item::LABEL));
    let weapon = crate::sim_weapon::REPLACED.iter().map(|p| (p.base, crate::sim_weapon::LABEL));
    let scenery = crate::sim_scenery::REPLACED.iter().map(|p| (p.base, crate::sim_scenery::LABEL));
    let device = crate::sim_device::REPLACED.iter().map(|p| (p.base, crate::sim_device::LABEL));
    let machine = crate::sim_machine::REPLACED.iter().map(|p| (p.base, crate::sim_machine::LABEL));
    let slots = crate::sim_device_slots::REPLACED.iter().map(|p| (p.base, crate::sim_device_slots::LABEL));
    let device_use = crate::sim_device_use::REPLACED.iter().map(|p| (p.base, crate::sim_device_use::LABEL));
    let grenade = crate::sim_grenade::REPLACED.iter().map(|p| (p.base, crate::sim_grenade::LABEL));
    let mover = crate::sim_mover_record::REPLACED.iter().map(|p| (p.base, crate::sim_mover_record::LABEL));
    let units = crate::sim_units::REPLACED.iter().map(|p| (p.base, crate::sim_units::LABEL));
    let unit_leaves = crate::sim_units::leaves::REPLACED.iter().map(|p| (p.base, crate::sim_units::leaves::LABEL));
    let after_root = crate::sim_units::after_root::REPLACED.iter().map(|p| (p.base, crate::sim_units::after_root::LABEL));
    let leaves = crate::sim_biped_leaves::REPLACED.iter().map(|p| (p.base, crate::sim_biped_leaves::LABEL));
    let biped = crate::sim_biped::REPLACED.iter().map(|p| (p.base, crate::sim_biped::LABEL));
    let creature = crate::sim_creature::REPLACED.iter().map(|p| (p.base, crate::sim_creature::LABEL));
    let damage = crate::sim_damage_update::REPLACED.iter().map(|p| (p.base, crate::sim_damage_update::LABEL));
    let weapon_leaves = crate::sim_weapon_leaves::REPLACED.iter().map(|p| (p.base, crate::sim_weapon_leaves::LABEL));
    let damage_leaves = crate::sim_damage_leaves::REPLACED.iter().map(|p| (p.base, crate::sim_damage_leaves::LABEL));
    let walks = crate::sim_walks::REPLACED.iter().map(|p| (p.base, crate::sim_walks::LABEL));
    let weapon_writers = crate::sim_weapon_writers::REPLACED.iter().map(|p| (p.base, crate::sim_weapon_writers::LABEL));
    let damage_appliers = crate::sim_damage_appliers::REPLACED.iter().map(|p| (p.base, crate::sim_damage_appliers::LABEL));
    let projectile_leaves = crate::sim_projectile_leaves::REPLACED.iter().map(|p| (p.base, crate::sim_projectile_leaves::LABEL));
    let projectile_tree = crate::sim_projectile_tree::REPLACED.iter().map(|p| (p.base, crate::sim_projectile_tree::LABEL));
    let weapon_fire = crate::sim_weapon_fire::REPLACED.iter().map(|p| (p.base, crate::sim_weapon_fire::LABEL));
    projectile.chain(units).chain(unit_leaves).chain(after_root).chain(leaves).chain(biped).chain(creature).chain(vehicle).chain(item).chain(weapon).chain(scenery).chain(device).chain(machine).chain(slots).chain(device_use).chain(grenade).chain(mover).chain(damage).chain(weapon_leaves).chain(damage_leaves).chain(walks).chain(weapon_writers).chain(damage_appliers).chain(projectile_leaves).chain(projectile_tree).chain(weapon_fire).find(|&(base, _)| base == entry).map(|(_, label)| label)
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
    crate::sim_projectile::install(b);
    crate::sim_units::install(b);
    crate::sim_biped_leaves::install(b);
    crate::sim_biped::install(b);
    crate::sim_creature::install(b);
    crate::sim_vehicle::install(b);
    crate::sim_item::install(b);
    crate::sim_weapon::install(b);
    crate::sim_scenery::install(b);
    crate::sim_device::install(b);
    crate::sim_machine::install(b);
    crate::sim_device_slots::install(b);
    crate::sim_device_use::install(b);
    crate::sim_grenade::install(b);
    crate::sim_equipment::install(b);
    crate::sim_ai_entries::install(b);
    crate::sim_mover_record::install(b);
    crate::sim_damage_update::install(b);
    crate::sim_weapon_leaves::install(b);
    crate::sim_weapon_writers::install(b);
    crate::sim_damage_leaves::install(b);
    crate::sim_walks::install(b);
    crate::sim_damage_appliers::install(b);
    crate::sim_projectile_leaves::install(b);
    crate::sim_projectile_tree::install(b);
    crate::sim_weapon_fire::install(b);
    crate::sim_melee::install(b);
    install_events(b);
    crate::sim_damage_flash::install(b);
    install_curve_arm(b);
    // The arms' data and counters are the map's: a new map starts over.
    b.raw().observe_before(&points::CACHE_TAGS_LOAD, CURVE_ARM_RESET, |_| {
        engine::sim_objects::functions::parity::reset()
    });
    b.raw().observe_before(&points::CACHE_TAGS_LOAD, FUNCTION_ARM_RESET, |_| {
        engine::sim_objects::functions::arm::reset()
    });
}

/// The map-load observer that clears the curve evaluator's counters.
const CURVE_ARM_RESET: &str = "objects: reset the curve arm";
/// The map-load observer that clears the function arm and its data.
const FUNCTION_ARM_RESET: &str = "objects: reset the function arm";

// These bodies use a Rust continuation for each guest call. Their retail
// return PCs remain selectors in the differential tests and the body table.
const CONTINUED_BODIES: &[u32] = &[
    points::OBJECT_NODE_MATRICES.base,
    points::OBJECT_FUNCTION_VALUE.base,
];

fn continued_body(table: &Table, site: u32) -> Option<&'static objects::Body> {
    let (body, role) = table.at(site)?;
    (role == objects::Role::Site && CONTINUED_BODIES.contains(&body.point.base)).then_some(body)
}

/// Every body of `table`, each entry and site answered by the Rust
/// ([`segment`]). The per-object updates and complete leaf bodies are marked
/// [`hooks::HookRef::replaces_guest`] (`native_walk::REPLACES_GUEST`).
fn install_bodies(b: &mut Builder, table: &'static Table) {
    for &body in table.bodies() {
        let point = body.point;
        let continued = CONTINUED_BODIES.contains(&point.base);
        let sites = if continued { &[][..] } else { body.sites };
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
        if continued || native_walk::REPLACES_GUEST.contains(&point.base) {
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
        |cpu, g, pc| drive(cpu, g, table, pc, |_, transfer| {
            transfer.kind != runtime::abi::CALL || continued_body(table, transfer.resume_pc).is_none()
        }),
        native_walk::callout,
        |cpu, ctx, transfer| {
            let body = continued_body(table, transfer.resume_pc)?;
            Some(crate::port_callout::finish(
                cpu, ctx, transfer, body.sites, body.point.name,
                move |cpu, ctx, site| segment(cpu, ctx, table, site),
            ))
        },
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
/// segment counted (`native_walk::segment`). At `bab40`'s entry the
/// function arm may answer first.
fn drive(
    cpu: &mut CpuAbi,
    g: &mut Guest,
    table: &Table,
    pc: u32,
    admit: impl FnMut(u32, TransferAbi) -> bool,
) -> objects::Result<TransferAbi> {
    use engine::sim_objects::functions::arm::{self as function_arm, Step};
    objects::drive_admitting(cpu, g, table, pc, admit, |body, cpu, g, pc| {
        let value = body.point.base == points::OBJECT_FUNCTION_VALUE.base;
        if value && pc == body.point.base {
            if let Step::Answered { target } = function_arm::enter(cpu, g) {
                return Ok(TransferAbi::ret(target));
            }
        }
        let transfer = native_walk::segment(body, cpu, g, pc)?;
        if value && transfer.kind == runtime::abi::RETURN {
            function_arm::returned(cpu, g);
        }
        Ok(transfer)
    })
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
                    |cpu, g, pc| drive(cpu, g, table, pc, |_, _| true),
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
            let continued = CONTINUED_BODIES.contains(&body.point.base);
            assert_eq!(implement.continuation_sites().0, if continued { &[][..] } else { body.sites });
            assert_eq!(
                implement.replaces_guest(),
                continued || native_walk::REPLACES_GUEST.contains(&body.point.base),
                "{}",
                body.point.name
            );
        }
        // The bodies hold no state; the manager keeps the "sim-native"
        // section, with no bytes.
        assert!(plan.save_sections().iter().all(|(_, bytes)| bytes.is_empty()));
        let entries = CONTINUED_BODIES.iter().copied().collect();
        assert_eq!(plan.replaced(&entries).len(), CONTINUED_BODIES.len());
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
    fn ports_at_owned_points_stand_down() {
        for point in [
            &points::OBJECT_PRE_UPDATE,
            &points::OBJECT_FUNCTION_VALUE,
            &points::OBJECT_TYPE_POSE,
            &points::OBJECT_TYPE_AFTER_ROOT,
        ] {
            assert!(owns(point.base), "{}", point.name);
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
    fn a_map_load_resets_both_arms() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        let load = &plan.chains[&points::CACHE_TAGS_LOAD.base];
        for label in [CURVE_ARM_RESET, FUNCTION_ARM_RESET] {
            assert!(load.observe_before.iter().any(|h| h.label == label), "{label}");
        }
    }

    /// The real `bab40` body under the driver with the arm on: the
    /// evaluator's prediction at the entry matches the body's return.
    #[test]
    fn the_function_arm_compares_the_value_body_at_its_return() {
        use engine::sim_objects::functions::arm;
        use runtime::guest::Permissions;
        const STACK: u32 = 0x007f_0800;
        const OUT: u32 = 0x007f_0f00;
        const POOL: u32 = 0x0050_0000;
        arm::reset();
        let mut g = Guest::new();
        g.map_zeroed(0x000b_0000, 0x0010_0000, Permissions::RW).unwrap();
        g.map_zeroed(0x0041_0000, 0x0020_0000, Permissions::RW).unwrap();
        // The physics component's names (`1d3550`'s immediates), read when the arm builds its library.
        g.map_zeroed(0x001d_3000, 0x1000, Permissions::RW).unwrap();
        g.map_zeroed(0x007f_0000, 0x1000, Permissions::RW).unwrap();
        g.set_u32(engine::function_eval::constant::ONE, 1.0f32.to_bits()).unwrap();
        g.set_u32(points::OBJECTS.base, POOL).unwrap();
        g.set_u32(POOL + 0x44, POOL + 0x1000).unwrap();
        g.set_u32(POOL + 0x1000 + 12 + 8, POOL + 0x2000).unwrap();
        // `bab40(object 1, name 0, OUT)`, returning outside the table.
        for (off, v) in [(0, 0x0001_2345), (4, 0x1234_0001), (8, 0), (0xc, OUT)] {
            g.set_u32(STACK + off, v).unwrap();
        }
        let mut cpu = CpuAbi { esp: STACK, ecx: 0xaabb_ccdd, mxcsr: 0x1fa0, ..Default::default() };
        cpu.x87.control = 0x027f;
        let value = points::OBJECT_FUNCTION_VALUE.base;
        let transfer = drive(&mut cpu, &mut g, &objects::TABLE, value, |_, _| true).unwrap();
        assert_eq!(transfer, TransferAbi::ret(0x0001_2345));
        assert_eq!(g.u32(OUT).unwrap(), 1.0f32.to_bits());
        let s = arm::status();
        assert_eq!((s.checked, s.matched, s.mismatched, s.answered, s.dropped), (1, 1, 0, 0, 0));
        arm::reset();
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
    fn damage_functions_lights_and_the_pose_dispatchers_are_rust_bodies() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        for point in [
            &points::OBJECT_FUNCTION_VALUE,
            &points::OBJECT_TYPE_POSE,
            &points::OBJECT_TYPE_AFTER_ROOT,
        ] {
            let implement = plan.chains[&point.base].implement.as_ref().unwrap();
            assert_eq!(implement.label, OBJECTS, "{}", point.name);
        }
        // The projectile update, the unit, biped, creature, vehicle, item, weapon, scenery,
        // device, machine and mover-record entries are the
        // typed entries.
        for point in crate::sim_projectile::REPLACED
            .iter()
            .chain(&crate::sim_units::REPLACED)
            .chain(&crate::sim_units::leaves::REPLACED)
            .chain(&crate::sim_units::after_root::REPLACED)
            .chain(&crate::sim_biped_leaves::REPLACED)
            .chain(&crate::sim_biped::REPLACED)
            .chain(&crate::sim_creature::REPLACED)
            .chain(&crate::sim_vehicle::REPLACED)
            .chain(&crate::sim_item::REPLACED)
            .chain(&crate::sim_weapon::REPLACED)
            .chain(&crate::sim_scenery::REPLACED)
            .chain(&crate::sim_device::REPLACED)
            .chain(&crate::sim_machine::REPLACED)
            .chain(&crate::sim_device_slots::REPLACED)
            .chain(&crate::sim_device_use::REPLACED)
            .chain(&crate::sim_grenade::REPLACED)
            .chain(&crate::sim_mover_record::REPLACED)
            .chain(&crate::sim_damage_update::REPLACED)
            .chain(&crate::sim_weapon_leaves::REPLACED)
            .chain(&crate::sim_weapon_writers::REPLACED)
            .chain(&crate::sim_damage_leaves::REPLACED)
            .chain(&crate::sim_walks::REPLACED)
            .chain(&crate::sim_damage_appliers::REPLACED)
            .chain(&crate::sim_projectile_leaves::REPLACED)
            .chain(&crate::sim_projectile_tree::REPLACED)
            .chain(&crate::sim_weapon_fire::REPLACED)
        {
            let implement = plan.chains[&point.base].implement.as_ref().unwrap();
            assert_eq!(Some(implement.label), typed(point.base), "{}", point.name);
            assert!(!owns(point.base), "{}", point.name);
        }
        // Finalize's deletion events and the combat events are emptied by
        // the tick driver's first row, not by a hook: nothing observes
        // `GAME_TICK` here.
        assert!(plan.chains.get(&points::GAME_TICK.base).is_none_or(|c| c.observe_before.is_empty()));
    }

    /// Outside the float environment, the root leaf `baf80` (float-free)
    /// is the Rust's and counted as a segment, and `bd090` is the Rust's
    /// too, counted as `float_env`; the guest runs neither.
    #[test]
    fn a_body_answers_outside_the_float_environment_and_counts_it() {
        use runtime::guest::Permissions;
        use runtime::{Dispatch, Runtime};
        const STACK: u32 = 0x0057_0800;
        const CALLER: u32 = 0x0001_2345;
        let pose = points::OBJECT_NODE_MATRICES.base;
        let root = points::OBJECT_ROOT.base;
        let mut d = Dispatch::default();
        d.register_generated_rust(pose, |_, _, _| panic!("bd090 is never the guest's")).unwrap();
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
        let before = (count(root), count(pose));
        let mut cpu = ftz();
        let t = segment(&mut cpu, &mut ctx, table(), root).unwrap();
        assert_eq!(t, TransferAbi::ret(CALLER));
        assert_eq!((cpu.eax, cpu.esp), (u32::MAX, STACK + 4));
        assert_eq!(count(root).segments, before.0.segments + 1);
        assert_eq!(count(root).refused, before.0.refused, "float-free");
        // bd090 on an object pool the guest does not map: the Rust body
        // runs, and faults or calls out, but never enters its original.
        let mut cpu = ftz();
        let _ = segment(&mut cpu, &mut ctx, table(), pose);
        assert_eq!(count(pose).refused[0], before.1.refused[0] + 1);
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
