//! Shared by interactive play, headless simulation and dedicated hosts.
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};
use guest_layout::points;
use engine::sim_physics::PORTS;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};

pub struct NativePhysics;

/// The Havok world step, phase 5 of the simulation rewrite
/// (docs/engine/sim-havok/sim-rewrite-havok.md), with no switch. The world passes
/// replay the retail frame at their resume sites,
/// and the kernels they absorb answer every call they cover
/// (`engine::sim_physics::parity`): the broadphase batch update, the
/// island integrate, the deactivation test, the convex agent's process
/// call, the closest-feature query, the add-point call and the contact
/// commit. A call a kernel cannot take is counted by reason. The structure
/// polygon builder is Rust whole (`engine::sim_physics::structure_polygon`),
/// and so is the weld pass with its leaves (`engine::sim_physics::weld`,
/// `weld_leaves`). The two
/// unconstrained-motion methods and the integer MOPP box query are
/// compared with the guest at every call. The label names the hooks.
pub const PHYSICS: &str = "sim.native.physics";

impl Feature for NativePhysics {
    fn manifest(&self) -> Manifest {
        Manifest::new("native-simulation-physics", "Native simulation updates").always_on()
            .doc("docs/live/sim-bench/sim-budget.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(SnapshotPolicy::Stateless);
        for &(_, calls) in engine::sim_physics::GUEST_CALL_LISTS {
            b.calls_guest_slice(calls);
        }
        b.calls_guest_slice(engine::sim_anim::palette::GUEST_CALLS);
        for port in PORTS {
            // An animation body or a typed entry owns this entry and its
            // return sites where there is one; the independent port remains
            // a differential oracle there, and is the implementation
            // everywhere else.
            let installed = !crate::sim_native::owns_anim(port.point.base)
                && crate::sim_objects::typed(port.point.base).is_none();
            if installed {
                b.raw()
                    .implement(port.point, port.name, move |cpu, ctx, pc| {
                        assert_eq!(pc, port.point.base, "{}", port.name);
                        standalone(port, cpu, ctx, pc)
                    })
                    .context_only()
                    .replaces_guest();
            }
        }
        install_physics(b);
        install_contact_filters(b);
        install_bracket(b);
        install_level_agents(b);
        install_agent_registration(b);
        crate::lifecycle::install(b);
        Ok(())
    }
}

/// The game contact filters (`sim_havok::halo::contact_filter`) on the
/// guest contact listener: the commit's listener walk calls it in guest
/// code, so the filter's test runs at its entry and a refused event gets
/// its reject word, which the listener's first test answers by returning
/// (docs/engine/sim-havok/havok-runtime.md, "Keeping a body off the
/// structure"). With no filter registered nothing is read.
fn install_contact_filters(b: &mut Builder) {
    use sim_havok::halo::contact_filter;
    use sim_havok::mem::{Journal, Words};
    struct Mem<'a>(&'a dyn guest_layout::memory::GuestMemory);
    impl Words for Mem<'_> {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.u32(addr).ok()
        }
    }
    b.raw().before(&points::HAVOK_CONTACT_LISTENER, "game contact filters", |call| {
        let Some(event) = call.arg_u32("event") else {
            return Ok(hooks::Flow::Continue);
        };
        let mut mem = call.ctx.memory();
        let refused = {
            let view = Mem(&*mem);
            contact_filter::refuses_event(&Journal::new(&view), event).unwrap_or(false)
        };
        if refused {
            mem.write_bytes(event.wrapping_add(contact_filter::REJECT), &1u32.to_le_bytes(), 1)?;
        }
        Ok(hooks::Flow::Continue)
    });
}

fn standalone(
    port: &'static engine::sim_physics::Port,
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    pc: u32,
) -> Result<TransferAbi, GuestFault> {
    let transfer = {
        let mut mem = ctx.memory();
        if !engine::sim_physics::supported(port, cpu, &mem) {
            count_outside(port.name);
        }
        port.invoke(cpu, &mut mem, pc)?
    };
    crate::port_callout::finish(cpu, ctx, transfer, port.resumes, port.name, move |cpu, ctx, site| {
        standalone(port, cpu, ctx, site)
    })
}

/// Calls each standalone port ran outside its float environment, by label.
static OUTSIDE: std::sync::Mutex<std::collections::BTreeMap<&'static str, u64>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

fn count_outside(name: &'static str) {
    *OUTSIDE.lock().unwrap_or_else(|e| e.into_inner()).entry(name).or_default() += 1;
}

/// Every standalone port's count of calls run outside its float
/// environment, by label (`sim.port.*`).
pub fn outside_counts() -> Vec<(&'static str, u64)> {
    OUTSIDE.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(&k, &v)| (k, v)).collect()
}

/// The original at an entry, or its resume at a site.
fn original(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32, resume: bool) -> Result<TransferAbi, GuestFault> {
    let original = if resume {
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

/// The contact commit's arm from `next`: a guest call (a listener, a
/// removal, or a call out inside a Rust listener or removal) is made with the
/// arm's esp, registers and arguments already set, its return token where retail
/// has its return site, and the kernel resumes when it returns; a return
/// goes to the commit's caller.
fn commit_step(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    mut drive: engine::sim_physics::parity::CommitDrive,
    next: engine::sim_physics::parity::CommitNext,
) -> Result<TransferAbi, GuestFault> {
    use engine::sim_physics::parity::{self, CommitNext};
    match next {
        CommitNext::Return { target } => Ok(TransferAbi::ret(target)),
        CommitNext::Call { target } => {
            let rt = ctx.runtime().clone();
            ctx.call_guest_named(cpu, &mut rt.memory(), target, "physics.contact.commit", move |cpu, ctx| {
                let next = {
                    let mut mem = ctx.memory();
                    parity::commit_resume(&mut drive, cpu, &mut mem)
                };
                commit_step(cpu, ctx, drive, next)
            })
        }
    }
}

/// A weld leaf from `leaf`: a guest call is made with the leaf's esp, ecx
/// and arguments already set, its return token where retail has its return
/// address, and the leaf resumes when it returns; a return goes to the
/// leaf's caller.
fn leaf_step(cpu: &mut CpuAbi, ctx: &mut ExecCtx, leaf: engine::sim_physics::weld_leaves::Leaf) -> Result<TransferAbi, GuestFault> {
    use engine::sim_physics::weld_leaves::{self, Leaf};
    match leaf {
        Leaf::Done { target } => Ok(TransferAbi::ret(target)),
        Leaf::Call { target, then } => {
            let rt = ctx.runtime().clone();
            ctx.call_guest_named(cpu, &mut rt.memory(), target, "physics.weld.leaf", move |cpu, ctx| {
                let leaf = {
                    let mut mem = ctx.memory();
                    weld_leaves::resume(then, cpu, &mut mem)?
                };
                leaf_step(cpu, ctx, leaf)
            })
        }
    }
}

/// The counter value for the weld's monitor record, read outside the
/// memory lock (the counter's clock takes the kernel lock, which comes
/// first), and only while the stream is on.
fn weld_tsc(ctx: &mut ExecCtx) -> u64 {
    let on = engine::sim_physics::weld::monitor_on(&ctx.memory());
    if on { ctx.runtime().read_tsc() } else { 0 }
}

/// The weld pass from `next`: a guest call is made with the pass's esp,
/// ecx and arguments already set, its return token where retail has its
/// return address, and the pass resumes when it returns; a return goes to
/// the caller.
fn weld_step(
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    mut state: engine::sim_physics::weld::Weld,
    next: engine::sim_physics::weld::Next,
) -> Result<TransferAbi, GuestFault> {
    use engine::sim_physics::weld::Next;
    match next {
        Next::Done { target } => Ok(TransferAbi::ret(target)),
        Next::Call { target } => {
            let rt = ctx.runtime().clone();
            ctx.call_guest_named(cpu, &mut rt.memory(), target, "physics.weld", move |cpu, ctx| {
                let tsc = weld_tsc(ctx);
                let next = {
                    let mut mem = ctx.memory();
                    state.resume(cpu, &mut mem, tsc)?
                };
                weld_step(cpu, ctx, state, next)
            })
        }
    }
}

/// A world entry's frame replay when its model takes the state, else the
/// original.
fn replay(port: &'static engine::sim_physics::Port, cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
    let resume = pc != port.point.base && port.resumes.contains(&pc);
    if pc == port.point.base || resume {
        let mut mem = ctx.memory();
        if engine::sim_physics::supported(port, cpu, &mem) {
            return port.invoke(cpu, &mut mem, pc);
        }
    }
    original(cpu, ctx, pc, resume)
}

/// The checkpoint bracket `0x1c2b10` is Rust (`engine::havok_bracket`), and
/// the step wrapper `0x311100`, collide phase `0x30fcb0`, island collide
/// `0x317d30` and the two listener walks `0x3188c0` and `0x3187a0` are the
/// shell's (`engine::havok_shell`): the bracket was the last lifted caller
/// of the first, so none has a hook and all five leave the lift. What the bracket and the
/// step call stays lifted, each to its own slice (the shell's list is the
/// tick driver's, `sim_bridge::tick::GUEST_CALL_LISTS`).
fn install_bracket(b: &mut Builder) {
    b.calls_guest_slice(engine::havok_bracket::GUEST_CALLS);
    b.replaces_guest_at(0x0031_1100, "havok_world_step");
    b.replaces_guest_at(0x0030_fcb0, "havok_collide_phase");
    b.replaces_guest_at(0x0031_7d30, "havok_island_collide");
    b.replaces_guest_at(0x0031_88c0, "havok_island_listeners");
    b.replaces_guest_at(0x0031_87a0, "havok_step_listeners");
    b.raw()
        .implement_async(&points::HAVOK_CHECKPOINT_BRACKET, PHYSICS, engine::havok_bracket::entry)
        .replaces_guest();
    // Halo's own island deactivation pass after a rebuild: the deactivation
    // `0x30cc60` it called is the shell's, so the lifted function is pruned.
    b.raw()
        .implement_async(&points::HAVOK_ISLAND_REBUILD, PHYSICS, engine::havok_rebuild::entry)
        .replaces_guest();
}

/// The Havok agent registrations (`engine::sim_physics::havok_registration`),
/// whole. The agent functions they store into the dispatcher are called from
/// guest code, so each is declared to stay lifted.
fn install_agent_registration(b: &mut Builder) {
    use engine::sim_physics::havok_registration as registration;
    let stored: Vec<u32> = registration::stored_addresses().into_iter().collect();
    b.calls_guest_slice(&stored);
    b.raw()
        .implement_async(&points::HAVOK_AGENT_REGISTRATION, PHYSICS, registration::entry)
        .replaces_guest();
}

/// The level-mesh agents (`engine::havok_level_agents`, docs/engine/sim-havok/havok-level-agents.md):
/// typed entries that answer every call by address, the pair pass's
/// inline arms aside.
fn install_level_agents(b: &mut Builder) {
    use engine::havok_level_agents::{self as agents, reversed};
    for calls in agents::GUEST_CALLS {
        b.calls_guest_slice(calls);
    }
    for (point, entry) in [
        (&points::HAVOK_TREE_REVERSED, reversed::tree_entry as fn(guest_layout::entry::Cx) -> guest_layout::entry::EntryFuture),
        (&points::HAVOK_WELD_REVERSED, reversed::weld_entry),
        (&points::HAVOK_SPHERE_WELD_REVERSED, reversed::sphere_weld_entry),
        (&points::HAVOK_TREE_CHILDREN, agents::children::entry),
        (&points::HAVOK_TREE_PROCESS, agents::tree::entry),
        (&points::HAVOK_SPHERE_WELD_PROCESS, agents::sphere_weld::entry),
    ] {
        b.raw().implement_async(point, PHYSICS, entry).replaces_guest();
    }
}

fn install_physics(b: &mut Builder) {
    use engine::sim_physics::parity::{self, Step};
    for port in engine::sim_physics::PHYSICS_PORTS {
        b.raw()
            .implement(port.point, PHYSICS, move |cpu, ctx, pc| replay(port, cpu, ctx, pc))
            .resumes(port.resumes)
            .context_only()
            .after_feature("sim-submix");
    }
    // The island integrate: `parity::integrate_enter` answers every call
    // its model takes. A declined call, counted by reason, runs the
    // entry's frame replay with its resume sites. Ordered as the other
    // world entries.
    let integrate = &engine::sim_physics::ISLAND_INTEGRATE;
    b.raw()
        .implement(integrate.point, PHYSICS, move |cpu, ctx, pc| {
            if pc == integrate.point.base {
                let step = {
                    let mut mem = ctx.memory();
                    parity::integrate_enter(cpu, &mut mem)
                };
                if let Step::Answered { target } = step {
                    return Ok(TransferAbi::ret(target));
                }
            }
            replay(integrate, cpu, ctx, pc)
        })
        .resumes(integrate.resumes)
        .context_only()
        .after_feature("sim-submix");
    // The structure polygon builder, whole: every call is answered in Rust
    // (one retail has no defined answer for gets the empty shape and a
    // gap), so its lifted body leaves the lift
    // (docs/engine/sim-havok/havok-structure.md, "The builder's entry").
    b.raw()
        .implement(&points::HAVOK_STRUCTURE_POLYGON, PHYSICS, |cpu, ctx, _| {
            let mut mem = ctx.memory();
            engine::sim_physics::structure_polygon::entry(cpu, &mut mem)
        })
        .context_only()
        .replaces_guest()
        .after_feature("sim-submix");
    // The weld pass's leaves, whole: Rust kernels whose only guest calls
    // are the memory system's virtuals and the array growth, each made at
    // retail's esp with the leaf resumed on its return (`leaf_step`), so
    // their lifted bodies leave the lift
    // (docs/engine/sim-havok/havok-collide.md, "The weld pass").
    for &point in engine::sim_physics::weld_leaves::POINTS {
        b.raw()
            .implement(point, PHYSICS, |cpu, ctx, pc| {
                let leaf = {
                    let mut mem = ctx.memory();
                    engine::sim_physics::weld_leaves::enter(pc, cpu, &mut mem)?
                };
                leaf_step(cpu, ctx, leaf)
            })
            .context_only()
            .replaces_guest()
            .after_feature("sim-submix");
    }
    // The welding agents' process call, a structural port: Rust between
    // its guest calls (`weld_step`), so its lifted body leaves the lift
    // (docs/engine/sim-havok/havok-collide.md, "The weld pass").
    b.raw()
        .implement(&points::HAVOK_WELD_CONTACTS, PHYSICS, |cpu, ctx, _| {
            use engine::sim_physics::weld;
            let tsc = weld_tsc(ctx);
            let (state, next) = {
                let mut mem = ctx.memory();
                weld::Weld::begin(cpu, &mut mem, tsc)?
            };
            weld_step(cpu, ctx, state, next)
        })
        .context_only()
        .replaces_guest()
        .after_feature("sim-submix");
    // The convex agent's process call: a declined call runs the lifted
    // original. Ordered as the other world entries.
    let convex = &points::HAVOK_CONVEX_PROCESS;
    b.raw()
        .implement(convex, PHYSICS, move |cpu, ctx, pc| {
            if pc == convex.base {
                let step = {
                    let mut mem = ctx.memory();
                    parity::convex_enter(cpu, &mut mem)
                };
                if let Step::Answered { target } = step {
                    return Ok(TransferAbi::ret(target));
                }
            }
            original(cpu, ctx, pc, false)
        })
        .context_only()
        .after_feature("sim-submix");
    // The closest-feature query, whole: it and the region only it reaches
    // (the triangle case `0x303dd0` and its penetration call) leave the
    // lift. A call the model refuses has no lifted body to run, so it stops
    // by name (docs/engine/sim-havok/havok-convex.md, "The query arm").
    let query = &points::HAVOK_CLOSEST_QUERY;
    b.raw()
        .implement(query, PHYSICS, move |cpu, ctx, _| {
            let mut mem = ctx.memory();
            match parity::query_enter(cpu, &mut mem) {
                Step::Answered { target } => Ok(TransferAbi::ret(target)),
                Step::Guest => panic!(
                    "havok closest query {:#010x}: no Rust answer ({}), and its lifted body is pruned",
                    query.base,
                    parity::query_refusal(cpu, &mem)
                ),
            }
        })
        .context_only()
        .replaces_guest()
        .after_feature("sim-submix");
    // The add-point call, as the process call. Cdecl: the return pops
    // nothing but its address.
    let add = &points::HAVOK_ADD_POINT;
    b.raw()
        .implement(add, PHYSICS, move |cpu, ctx, pc| {
            if pc == add.base {
                let step = {
                    let mut mem = ctx.memory();
                    parity::point_enter(cpu, &mut mem)
                };
                if let Step::Answered { target } = step {
                    return Ok(TransferAbi::ret(target));
                }
            }
            original(cpu, ctx, pc, false)
        })
        .context_only()
        .after_feature("sim-submix");
    // The contact commit: the `Commit` kernel driven step by step, Halo's
    // contact callback and the manager's removal in Rust, each other
    // listener or removal and each call out inside Halo's listener or the
    // removal a guest call at retail's esp whose return resumes the kernel (`commit_step`). Only a decline before any store runs the
    // lifted original. `ret 0x10`.
    let commit = &points::HAVOK_CONTACT_COMMIT;
    b.raw()
        .implement(commit, PHYSICS, move |cpu, ctx, pc| {
            if pc == commit.base {
                let begun = {
                    let mut mem = ctx.memory();
                    parity::commit_begin(cpu, &mut mem)
                };
                if let Some((drive, next)) = begun {
                    return commit_step(cpu, ctx, drive, next);
                }
            }
            original(cpu, ctx, pc, false)
        })
        .context_only()
        .after_feature("sim-submix");
    let test = &points::HAVOK_DEACTIVATION_TEST;
    b.raw()
        .implement(test, PHYSICS, move |cpu, ctx, pc| {
            if pc == test.base {
                let step = {
                    let mut mem = ctx.memory();
                    parity::deactivation_enter(cpu, &mut mem)
                };
                if let Step::Answered { target } = step {
                    return Ok(TransferAbi::ret(target));
                }
            }
            original(cpu, ctx, pc, false)
        })
        .context_only()
        .after_feature("sim-submix");
    // The broadphase batch update: `parity::broadphase_enter` answers every
    // call it captures; a declined call, counted, runs the lifted original.
    let batch = &points::HAVOK_BROADPHASE_BATCH;
    b.raw()
        .implement(batch, PHYSICS, move |cpu, ctx, pc| {
            if pc == batch.base {
                let step = {
                    let mut mem = ctx.memory();
                    parity::broadphase_enter(cpu, &mut mem)
                };
                if let Step::Answered { target } = step {
                    return Ok(TransferAbi::ret(target));
                }
            }
            original(cpu, ctx, pc, false)
        })
        .context_only()
        .optional();
    // The compare-only arms: the call runs, and the prediction is compared
    // with what it left. The MOPP box arm observes phase 2's entry, which
    // the native collision world answers (sim_native::install_collision).
    let pose = &points::HAVOK_MOTION_POSE;
    b.raw()
        .observe_before(pose, "physics-motion-pose-begin", move |o| {
            if o.addr == pose.base {
                parity::motion_pose_begin(o.thread_id, o.cpu, &o.guest());
            }
        })
        .optional();
    b.raw()
        .observe_after(pose, "physics-motion-pose-end", move |o| {
            if o.addr == pose.base {
                parity::motion_pose_end(o.thread_id, o.cpu, &o.guest());
            }
        })
        .optional();
    let forces = &points::HAVOK_MOTION_FORCES;
    b.raw()
        .observe_before(forces, "physics-motion-forces-begin", move |o| {
            if o.addr == forces.base {
                parity::motion_forces_begin(o.thread_id, o.cpu, &o.guest());
            }
        })
        .optional();
    b.raw()
        .observe_after(forces, "physics-motion-forces-end", move |o| {
            if o.addr == forces.base {
                parity::motion_forces_end(o.thread_id, o.cpu, &o.guest());
            }
        })
        .optional();
    let mopp = &points::COLLISION_MOPP_BOX;
    b.raw()
        .observe_before(mopp, "physics-mopp-box-begin", move |o| {
            if o.addr == mopp.base {
                parity::mopp_box_begin(o.thread_id, o.cpu, &mut o.guest());
            }
        })
        .optional();
    b.raw()
        .observe_after(mopp, "physics-mopp-box-end", move |o| {
            if o.addr == mopp.base {
                parity::mopp_box_end(o.thread_id, o.cpu, &o.guest());
            }
        })
        .optional();
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::sim_physics::PHYSICS_PORTS;

    #[test]
    fn every_standalone_port_is_a_label_not_a_switch() {
        for port in PORTS {
            assert!(port.name.starts_with("sim.port."), "{}", port.name);
            let key = format!("impl.{}", port.name);
            assert!(hooks::switches::table::get(&key).is_none(), "{key} is a switch");
        }
    }

    #[test]
    fn the_havok_port_switches_are_retired() {
        for key in [
            "sim.native_havok_solver",
            "sim.native_havok_support_vertices",
            "sim.native_havok_weld",
            "sim.native_mopp_box",
        ] {
            assert!(
                hooks::Switches::parse(&format!("impl.{key}")).is_err(),
                "{key} still parses"
            );
        }
    }

    #[test]
    fn physics_installs_the_world_entries_and_the_capture_arms() {
        let mut registry = hooks::Registry::new(hooks::Switches::parse("-impl.sim.native").unwrap());
        registry.add(&super::NativePhysics).unwrap();
        let plan = registry.build(&hooks::Base).unwrap();
        // A standalone port installs where no subsystem body owns its
        // point: the first-person pose, alone. `-impl.sim.native` leaves
        // the physics entries in place: they have no switch.
        for port in PORTS {
            let installed = plan.chains.get(&port.point.base).and_then(|c| c.implement.as_ref());
            let free = port.point.base == points::FIRST_PERSON_POSE_UPDATE.base;
            assert_eq!(installed.map(|h| h.label), free.then_some(port.name), "{}", port.name);
            if let Some(hook) = installed {
                assert!(hook.replaces_guest());
                assert!(hook.continuation_sites().0.is_empty());
            }
        }
        for port in PHYSICS_PORTS.iter().chain([&engine::sim_physics::ISLAND_INTEGRATE]) {
            let chain = &plan.chains[&port.point.base];
            let hook = chain.implement.as_ref().unwrap();
            assert_eq!(hook.label, PHYSICS);
            assert_eq!(hook.continuation_sites().0, port.resumes);
        }
        // The checkpoint bracket is an async entry, and the step wrapper
        // and the collide phase have no hook: Rust owns both.
        let bracket = plan.chains[&points::HAVOK_CHECKPOINT_BRACKET.base].implement.as_ref().unwrap();
        assert!(bracket.replaces_guest() && bracket.continuation_sites().0.is_empty());
        let rebuild = plan.chains[&points::HAVOK_ISLAND_REBUILD.base].implement.as_ref().unwrap();
        assert!(rebuild.replaces_guest() && rebuild.continuation_sites().0.is_empty());
        // So are the agent registrations, made once at world build.
        let registration = plan.chains[&points::HAVOK_AGENT_REGISTRATION.base].implement.as_ref().unwrap();
        assert_eq!(registration.label, PHYSICS);
        assert!(registration.replaces_guest() && registration.continuation_sites().0.is_empty());
        // The level-mesh agents are typed entries with no lifted body to
        // fall back to.
        for point in [&points::HAVOK_TREE_REVERSED, &points::HAVOK_WELD_REVERSED, &points::HAVOK_SPHERE_WELD_REVERSED, &points::HAVOK_TREE_CHILDREN, &points::HAVOK_TREE_PROCESS, &points::HAVOK_SPHERE_WELD_PROCESS] {
            let hook = plan.chains[&point.base].implement.as_ref().unwrap();
            assert_eq!(hook.label, PHYSICS, "{:?}", point.name);
            assert!(hook.replaces_guest() && hook.continuation_sites().0.is_empty(), "{:?}", point.name);
        }
        for gone in [0x0031_1100, 0x0030_fcb0, 0x0031_7d30, 0x0031_88c0, 0x0031_87a0] {
            assert!(!plan.chains.contains_key(&gone), "{gone:#x} has a hook");
        }
        // The deactivation test is an implementation with no resume sites.
        for point in [&points::HAVOK_DEACTIVATION_TEST, &points::HAVOK_WELD_CONTACTS, &points::HAVOK_STRUCTURE_POLYGON, &points::HAVOK_CONVEX_PROCESS, &points::HAVOK_CLOSEST_QUERY, &points::HAVOK_ADD_POINT, &points::HAVOK_CONTACT_COMMIT] {
            let hook = plan.chains[&point.base].implement.as_ref().unwrap();
            assert_eq!(hook.label, PHYSICS);
            assert!(hook.continuation_sites().0.is_empty(), "{:?}", point.name);
        }
        // The polygon builder, the closest-feature query and the weld pass
        // have no lifted body to fall back to.
        for point in [&points::HAVOK_STRUCTURE_POLYGON, &points::HAVOK_CLOSEST_QUERY, &points::HAVOK_WELD_CONTACTS] {
            assert!(plan.chains[&point.base].implement.as_ref().unwrap().replaces_guest(), "{:?}", point.name);
        }
        // The weld leaves are Rust whole: no resume sites, no lifted body.
        for point in engine::sim_physics::weld_leaves::POINTS {
            let hook = plan.chains[&point.base].implement.as_ref().unwrap();
            assert_eq!(hook.label, PHYSICS);
            assert!(hook.replaces_guest() && hook.continuation_sites().0.is_empty(), "{:?}", point.name);
        }
        // The broadphase batch is one implementation; both motion methods
        // and the MOPP box query keep their observer pairs.
        let chain = &plan.chains[&points::HAVOK_BROADPHASE_BATCH.base];
        assert_eq!(chain.implement.as_ref().unwrap().label, PHYSICS);
        assert!(chain.observe_before.is_empty() && chain.observe_after.is_empty());
        for point in [
            &points::HAVOK_MOTION_POSE,
            &points::HAVOK_MOTION_FORCES,
            &points::COLLISION_MOPP_BOX,
        ] {
            let chain = &plan.chains[&point.base];
            assert!(chain.implement.is_none(), "{:?}", point.name);
            assert_eq!((chain.observe_before.len(), chain.observe_after.len()), (1, 1), "{:?}", point.name);
            assert!(chain.observe_before[0].optional && chain.observe_after[0].optional);
        }
        // No arm audits the guest: the contact walk and the map load are
        // not hooked.
        assert!(!plan.chains.contains_key(&points::HAVOK_CONTACT_WALK.base));
        assert!(!plan.chains.contains_key(&points::CACHE_TAGS_LOAD.base));
        // The contact filters run before the guest contact listener.
        let chain = &plan.chains[&points::HAVOK_CONTACT_LISTENER.base];
        assert!(chain.implement.is_none() && chain.before.len() == 1);
        assert_eq!(
            plan.chains.len(),
            // The world passes; 14 more: the first-person pose, eight
            // implementations (integrate, polygon, convex, query, add
            // point, commit, deactivation, broadphase), three observed
            // chains (two motion methods, MOPP box), the checkpoint
            // bracket and the island rebuild; the agent registrations;
            // the weld pass and its leaves; the six level-mesh agents;
            // the contact listener; the four lifecycle drivers. The five
            // `replaces_guest_at` bodies add no chain.
            PHYSICS_PORTS.len() + 1 + 8 + 3 + 2 + 1 + 1 + engine::sim_physics::weld_leaves::POINTS.len() + 6 + 1 + 4,
            "unexpected extra chains"
        );
    }
}
