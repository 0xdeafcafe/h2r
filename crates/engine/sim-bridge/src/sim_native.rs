//! Independently selectable simulation replacements for the base Xbox image.
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};
use engine::sim_anim::manager;
use sim_collision::{Bail, Entry};
use guest_layout::points;
use engine::sim_native as sim;
use runtime::{CpuAbi, ExecCtx, Guest, GuestFault, TransferAbi};
use runtime::abi;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};

mod manager_arm;
#[cfg(test)]
mod hs_differential;

/// Counter sampled around the private camera and action calls.
pub fn thread_bsp_decodes() -> u64 {
    sim_collision::CollisionWorld::thread_bsp_decodes()
}

pub struct SimNative {
    exported_anim: Vec<AnimBody>,
}

impl SimNative {
    /// Every animation body installs: each replaces its guest body
    /// outright, so none depends on what the image exports.
    pub fn new(_runtime: &runtime::Runtime) -> Self {
        Self { exported_anim: ANIM_BODIES.to_vec() }
    }

    /// The same plan without a runtime.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self { exported_anim: ANIM_BODIES.to_vec() }
    }
}

pub(crate) type Body = fn(&mut CpuAbi, &mut Guest) -> sim::Result;
pub(crate) const ENTRIES: &[(&points::Point, &str, Body)] = &[
    (
        &points::OBJECT_TRANSFORM_COMPOSE,
        "sim.port.transform_compose",
        sim::compose,
    ),
    // The root transform is two or three transform compositions.
    (
        &points::OBJECT_ROOT_TRANSFORM,
        "sim.port.transform_compose",
        sim::root::transform,
    ),
    (
        &points::OBJECT_POSE_MATRIX,
        "sim.port.pose_matrix",
        sim::pose_matrix,
    ),
    (
        &points::SIM_MARKER_TRANSFORMS,
        "sim.port.marker_transforms",
        sim::marker::transforms,
    ),
];

/// `impl.sim.native_simd`: host vector lanes inside the native bodies'
/// packed SSE fast path. On by default, so it follows the native ports;
/// off keeps the scalar per-lane loop for A/B timing. Both are exact.
fn simd_on(switches: &hooks::Switches) -> bool {
    switches.implementation("sim.native_simd", true)
}

impl Feature for SimNative {
    fn manifest(&self) -> Manifest {
        Manifest::new("sim-native", "Native simulation functions").always_on().doc("docs/live/sim-bench/sim-budget.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        sim::set_simd(simd_on(b.switches()));
        // `impl.sim.pose-callees`: `bd090`'s animation callees as leaf ports.
        sim::pose_callees::set_enabled(b.switches().implementation("sim.pose-callees", true));
        // `impl.sim.anim-direct`: a manager row's call to another row runs
        // the callee in Rust, with no guest call between them.
        set_anim_direct(b.switches().implementation("sim.anim-direct", true));
        sim_collision_bridge::preflight::set_cache_spans(
            b.switches().implementation("sim.collision-spans", true),
        );
        sim_collision_bridge::sources::set_journal_reuse(
            b.switches().implementation("sim.phantom-bsp", true),
        );
        for &(_, calls) in engine::sim_native::GUEST_CALL_LISTS {
            b.calls_guest_slice(calls);
        }
        // The hand ports at points no subsystem body owns: the transform
        // composition, the root transform and the pose matrix, reached
        // from guest callers outside the typed entries.
        for &(point, name, body) in ENTRIES {
            let owned = owns_anim(point.base) || crate::sim_seats::owns(point.base);
            if owned {
                continue;
            }
            // The Rust answers every call, and the entry has no resume
            // site: the closure never transfers to the guest body. The
            // port's correctness is the differential test's
            // (`engine/tests/sim_native_differential.rs`).
            b.raw()
                .implement(point, name, move |cpu, ctx, addr| {
                    assert_eq!(addr, point.base, "{name}: entered at {addr:#x}, not its entry");
                    if !sim::supported(cpu) {
                        outside(name);
                    }
                    let mut mem = ctx.memory();
                    body(cpu, &mut mem)
                })
                .context_only()
                .replaces_guest();
        }
        install_anim(b, &self.exported_anim);
        // The native collision world answers every collision query; there
        // is no switch and no guest arm (docs/engine/sim-collision/collision-queries.md).
        install_collision(b);
        crate::sim_objects::install(b);
        crate::sim_object_writers::install(b);
        // Every effect port, always (crate::sim_effects).
        crate::sim_effects::install(b);
        // Phase 7: the seats (crate::sim_seats), and the aim-assist,
        // respawn-gate and pickup-scan kernels (crate::present), always.
        crate::sim_seats::install(b);
        crate::present::install(b);
        // The clip store and the collision world are derived from guest
        // memory and hold no state of their own; a load only has to
        // invalidate them.
        b.snapshot(SnapshotPolicy::section(Vec::new, move |_, _| {
            engine::sim_anim::invalidate();
            sim_collision::invalidate();
            crate::sim_decal_build::invalidate();
            Ok(())
        }));
        Ok(())
    }
}

/// Calls each hand port ran outside the float environment its arithmetic
/// assumes, by label. The port still answered.
static OUTSIDE: std::sync::Mutex<std::collections::BTreeMap<&'static str, u64>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

fn outside(name: &'static str) {
    *OUTSIDE.lock().unwrap_or_else(|e| e.into_inner()).entry(name).or_default() += 1;
}

/// Every hand port's count of calls run outside its float environment,
/// by label (`sim.port.*`).
pub fn outside_counts() -> Vec<(&'static str, u64)> {
    OUTSIDE.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(&k, &v)| (k, v)).collect()
}

/// Animation sampling and pose (docs/engine/sim-rewrite.md), always
/// installed, and the label of its implementations. The group owns the
/// channel manager, graph resolve, stream, marker, unit pose, unit aim and
/// first-person filter entries and the graph walk; the palette, marker and
/// filter kernels run inside them. Each answers from Rust; a call a
/// kernel declines panics with the kernel and the reason, and no guest
/// runs it.
pub const ANIM: &str = "sim.native.anim";

/// Points after which guest memory no longer matches the clip store: map
/// load, checkpoint revert and full restore (snapshot load is the
/// section's `load`).
const ANIM_INVALIDATE: [(&points::Point, &str); 3] = [
    (&points::CACHE_TAGS_LOAD, "anim-invalidate-map"),
    (&points::GAME_STATE_REVERT, "anim-invalidate-revert"),
    (&points::GAME_STATE_RESTORE, "anim-invalidate-restore"),
];

/// How a body runs. Both answer every segment from Rust and continue after
/// a guest callee through a runner continuation (`port_callout::finish`),
/// so no body resumes in its own guest text and every body's guest code is
/// left out of the lift.
#[derive(Clone, Copy)]
enum AnimRun {
    Pose(fn(&mut CpuAbi, &mut Guest, u32) -> Result<Option<TransferAbi>, GuestFault>),
    Manager,
}

#[derive(Clone, Copy)]
struct AnimBody {
    point: &'static points::Point,
    sites: &'static [u32],
    run: AnimRun,
}

// The unit pose `112070` is a typed entry (`crate::sim_poses_crate`,
// `sim_objects::unit_slots`), not a pose body here.
const POSE_BODIES: [AnimBody; 2] = [
    AnimBody {
        point: &points::UNIT_AIM_UPDATE,
        sites: engine::sim_anim::UNIT_AIM_SITES,
        run: AnimRun::Pose(engine::sim_anim::unit_aim),
    },
    AnimBody {
        point: &points::FIRST_PERSON_FILTER_UPDATE,
        sites: engine::sim_anim::FIRST_PERSON_FILTER_SITES,
        run: AnimRun::Pose(engine::sim_anim::first_person_filters),
    },
];

// A manager row owns its static point. When the hook catalogue already
// names the entry, use that point's signature and image-map name.
static ANIM_BODIES: std::sync::LazyLock<Vec<AnimBody>> = std::sync::LazyLock::new(|| {
    POSE_BODIES.into_iter().chain(manager::bodies().map(|body| AnimBody {
        point: points::by_base(body.entry).unwrap_or(&body.point),
        sites: body.sites,
        run: AnimRun::Manager,
    })).collect()
});

/// Owns the animation entries, including manager callouts with Rust continuations.
pub(crate) fn owns_anim(addr: u32) -> bool {
    [points::SIM_MARKER_TRANSFORMS.base, points::SIM_MARKER_GROUP.base, points::SIM_MARKER_FILL.base].contains(&addr)
        || ANIM_BODIES.iter().any(|body| body.point.base == addr)
}

fn install_anim(b: &mut Builder, exports: &[AnimBody]) {
    for &(_, calls) in engine::sim_anim::GUEST_CALL_LISTS {
        b.calls_guest_slice(calls);
    }
    for calls in engine::sim_physics::ANIM_GUEST_CALL_LISTS {
        b.calls_guest_slice(calls);
    }
    install_anim_bodies(b, exports);
    install_anim_points(b);
    observe_anim_invalidate(b);
    fit_anim_cache(b);
}

/// The pose bodies and manager rows in `exports`. Each replaces its guest
/// body: the closure never transfers into it, a call out to the guest
/// continues in a runner continuation, and no resume site is named.
fn install_anim_bodies(b: &mut Builder, exports: &[AnimBody]) {
    for &body in exports {
        b.raw()
            .implement(body.point, ANIM, move |cpu, ctx, pc| match body.run {
                AnimRun::Pose(run) => {
                    assert_eq!(pc, body.point.base, "{}: entered at {pc:#x}, not its entry", body.point.name);
                    run_pose(body, run, cpu, ctx, pc)
                }
                AnimRun::Manager => run_manager(body, cpu, ctx, pc),
            })
            .context_only()
            // Another feature hooks this row too: calls to it go through
            // its chain, never directly ([`direct_row`]).
            .when_shared(guard_anim)
            .replaces_guest();
    }
}

/// `impl.sim.anim-direct` (on): a manager row's call or tail jump to
/// another manager row runs the callee in Rust in the same invocation
/// ([`run_rows`]). Off, every call between rows goes through a runner
/// continuation.
static ANIM_DIRECT: AtomicBool = AtomicBool::new(true);

pub(crate) fn set_anim_direct(on: bool) {
    ANIM_DIRECT.store(on, Relaxed);
}

/// Manager rows whose chain holds another feature's hooks: a call to one
/// goes through the runner, so those hooks run around the row. Kept for
/// the process: a later plan without the hook only loses the direct call.
static ANIM_SHARED: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static ANY_ANIM_SHARED: AtomicBool = AtomicBool::new(false);

fn guard_anim(entry: u32) {
    let mut shared = ANIM_SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if !shared.contains(&entry) {
        shared.push(entry);
    }
    ANY_ANIM_SHARED.store(true, Relaxed);
}

/// The manager rows by entry.
static MANAGER_ROWS: LazyLock<Vec<AnimBody>> = LazyLock::new(|| {
    let mut rows: Vec<AnimBody> =
        ANIM_BODIES.iter().copied().filter(|b| matches!(b.run, AnimRun::Manager)).collect();
    rows.sort_unstable_by_key(|b| b.point.base);
    rows
});

/// The manager row entered at `entry`, unless another hook shares it.
fn direct_row(entry: u32) -> Option<AnimBody> {
    let at = MANAGER_ROWS.binary_search_by_key(&entry, |b| b.point.base).ok()?;
    if ANY_ANIM_SHARED.load(Relaxed) {
        let shared = ANIM_SHARED.lock().unwrap_or_else(|e| e.into_inner());
        if shared.contains(&entry) {
            return None;
        }
    }
    Some(MANAGER_ROWS[at])
}

/// The deepest chain of direct calls; a call below it goes to the runner.
const DIRECT_DEPTH: usize = 64;

/// A row a direct call left: the row and the return site its call pushed.
#[derive(Clone, Copy)]
struct Caller {
    body: AnimBody,
    site: u32,
}

fn run_manager(
    body: AnimBody,
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    pc: u32,
) -> Result<TransferAbi, GuestFault> {
    run_rows(body, Vec::new(), ANIM_DIRECT.load(Relaxed), cpu, ctx, pc)
}

/// Run `body` from `pc`. With `direct`, a call to another manager row
/// (`direct_row`) leaves the retail return site on the guest stack, as
/// the retail call does, and the callee runs here; its return to that
/// site resumes the caller here too. A tail jump to a row runs it in place
/// of the jumping row. Every other call goes to the runner
/// (`port_callout::finish`), and its continuation carries on with the
/// callers still waiting (`callers`). A direct callee's tail jump to guest
/// code becomes the caller's call: the guest callee's return resumes the
/// caller at the site.
fn run_rows(
    mut body: AnimBody,
    mut callers: Vec<Caller>,
    direct: bool,
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    mut pc: u32,
) -> Result<TransferAbi, GuestFault> {
    loop {
        let transfer = manager_arm::run(cpu, ctx, pc, body.point.base, body.point.name)?;
        let enters = transfer.route == abi::ENTRY && matches!(transfer.kind, abi::CALL | abi::JUMP);
        if direct && enters {
            if let Some(next) = direct_row(transfer.target_pc) {
                if transfer.kind == abi::JUMP {
                    body = next;
                    pc = next.point.base;
                    continue;
                }
                let site = transfer.resume_pc;
                if callers.len() < DIRECT_DEPTH && body.sites.contains(&site) {
                    callers.push(Caller { body, site });
                    body = next;
                    pc = next.point.base;
                    continue;
                }
            }
        }
        let Some(caller) = callers.last().copied() else {
            return crate::port_callout::finish(
                cpu, ctx, transfer, body.sites, body.point.name,
                move |cpu, ctx, site| run_rows(body, Vec::new(), direct, cpu, ctx, site),
            );
        };
        match transfer.kind {
            abi::RETURN if transfer.target_pc == caller.site => {
                callers.pop();
                cpu.eip = caller.site;
                body = caller.body;
                pc = caller.site;
            }
            abi::CALL => {
                return crate::port_callout::finish(
                    cpu, ctx, transfer, body.sites, body.point.name,
                    move |cpu, ctx, site| run_rows(body, callers, direct, cpu, ctx, site),
                );
            }
            abi::JUMP if transfer.route == abi::ENTRY => {
                let pushed = ctx.memory().u32(cpu.esp)?;
                assert_eq!(
                    pushed, caller.site,
                    "anim {}: tail jump to {:#x} inside a direct call from {}",
                    body.point.name, transfer.target_pc, caller.body.point.name,
                );
                callers.pop();
                let call = TransferAbi::call(transfer.target_pc, caller.site);
                return crate::port_callout::finish(
                    cpu, ctx, call, caller.body.sites, caller.body.point.name,
                    move |cpu, ctx, site| run_rows(caller.body, callers, direct, cpu, ctx, site),
                );
            }
            abi::FAULT | abi::STOP => return Ok(transfer),
            _ => panic!(
                "anim {}: {transfer:?} inside a direct call from {} (return site {:#x})",
                body.point.name, caller.body.point.name, caller.site,
            ),
        }
    }
}

fn run_pose(
    body: AnimBody,
    run: fn(&mut CpuAbi, &mut Guest, u32) -> Result<Option<TransferAbi>, GuestFault>,
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
    pc: u32,
) -> Result<TransferAbi, GuestFault> {
    let transfer = run(cpu, &mut ctx.memory(), pc)?;
    if let Some(transfer) = transfer {
        return crate::port_callout::finish(
            cpu, ctx, transfer, body.sites, body.point.name,
            move |cpu, ctx, site| run_pose(body, run, cpu, ctx, site),
        );
    }
    let mem = ctx.memory();
    let stack = stack_words(|at| mem.u32(at).ok(), cpu.esp);
    segment_declined(body.point.name, cpu, &mem, pc, body.point.base, None, stack)
}

/// The four words at `esp`, as a declined segment's panic prints them.
pub(crate) fn stack_words(read: impl Fn(u32) -> Option<u32>, esp: u32) -> [Option<u32>; 4] {
    std::array::from_fn(|i| read(esp.wrapping_add(4 * i as u32)))
}

/// A segment body declined at `pc`: no guest runs it.
/// `plan::segment` declines before it plans when the float environment is
/// not the ports', and otherwise on a fault inside the plan; either way it
/// leaves `cpu` as it was. The panic names the access the plan refused
/// (`sim::take_decline`), `esi` and `edx` as they are at `pc`, and the four
/// stack words at `esp` as they are at `pc`. At a body's entry those are the
/// return address and the first three arguments. At a resume site (the
/// graph preload's `0x1dda11`, after its `1dafc0`) they are the body's own
/// frame: the caller's saved `edi` and `esi`, the return address, then the
/// key (clip index in the high word, inherited graph in the low); `edx` is
/// the graph. They are not the entry's registers.
fn segment_declined(
    name: &str,
    cpu: &mut CpuAbi,
    g: &Guest,
    pc: u32,
    entry: u32,
    end: Option<u32>,
    stack: [Option<u32>; 4],
) -> Result<TransferAbi, GuestFault> {
    let words = stack.map(|w| w.map_or("?".to_owned(), |w| format!("{w:#x}")));
    let from = format!("esi {:#x}, edx {:#x}, stack at esp [{}]", cpu.esi, cpu.edx, words.join(", "));
    let message = if !sim::supported(cpu) {
        format!("anim {name}: float at {pc:#x} ({from})")
    } else {
        match sim::take_decline() {
            Some((at, why)) if at == pc => format!("anim {name}: fault at {pc:#x}: {why} ({from})"),
            _ => format!("anim {name}: fault at {pc:#x}: no decline recorded ({from})"),
        }
    };
    // The neutral answer exists at an entry whose `ret N` is known: the
    // object's animation update is skipped. At a resume site the stack is
    // the body's own frame, so there is none.
    let cleanup = (pc == entry).then(|| entry_cleanup(g, entry, end)).flatten();
    let Some(cleanup) = cleanup else { unimplemented!("{message}") };
    logging::gap!((), "{message}");
    cpu.eax = 0;
    g.ret(cpu, cleanup)
}

/// The callee's stack cleanup: 1daea0's known `ret 4`, else the `ret N`
/// that ends the body in the guest image.
fn entry_cleanup(g: &Guest, entry: u32, end: Option<u32>) -> Option<u32> {
    if entry == 0x1daea0 {
        return Some(4);
    }
    let end = end?;
    if g.u8(end.wrapping_sub(3)).ok()? == 0xc2 {
        return Some(u32::from(g.u16(end.wrapping_sub(2)).ok()?));
    }
    (g.u8(end.wrapping_sub(1)).ok()? == 0xc3).then_some(0)
}

/// The stream, marker and graph walk points of the animation group.
fn install_anim_points(b: &mut Builder) {
    let point = &points::SIM_ANIMATION_STREAM;
    b.raw()
        .implement(point, ANIM, move |cpu, ctx, addr| {
            // The kernel checks the float environment itself.
            if addr != point.base {
                unimplemented!("anim stream: entered at {addr:#x}, not its entry");
            }
            let mut mem = ctx.memory();
            match engine::sim_anim::stream(cpu, &mut *mem, &engine::sim_anim::STORE)? {
                Ok(transfer) => Ok(transfer),
                Err(why) => unimplemented!("anim stream: {why}"),
            }
        })
        .context_only()
        .replaces_guest();
    // The marker lookup, run by the register-level port with the Rust
    // kernel inside it (phase 1c). A float environment off the port's is
    // counted and still answered.
    let marker = &points::SIM_MARKER_TRANSFORMS;
    b.raw()
        .implement(marker, ANIM, move |cpu, ctx, addr| {
            if addr != marker.base {
                unimplemented!("anim marker transforms: entered at {addr:#x}, not its entry");
            }
            if !sim::supported(cpu) {
                outside(MARKER);
            }
            let mut mem = ctx.memory();
            sim::marker::transforms(cpu, &mut *mem)
        })
        .context_only()
        .replaces_guest();
    // The marker group scan `1d8f00` and the wrapper `1d90b0`, the two
    // other guest callers' entries into the marker family. `1d8f50` has
    // no guest caller left, so no hook names it.
    for (point, body, name) in [
        (&points::SIM_MARKER_GROUP, sim::marker::group as Body, "anim marker group"),
        (&points::SIM_MARKER_FILL, sim::marker::fill as Body, "anim marker fill"),
    ] {
        b.raw()
            .implement(point, ANIM, move |cpu, ctx, addr| {
                if addr != point.base {
                    unimplemented!("{name}: entered at {addr:#x}, not its entry");
                }
                if !sim::supported(cpu) {
                    outside(MARKER);
                }
                let mut mem = ctx.memory();
                body(cpu, &mut mem)
            })
            .context_only()
            .replaces_guest();
    }
    // The graph walk `1dd1c0`: the body answers every call
    // (docs/engine/engine/skeleton-walk.md, "The graph walk `1dd1c0`"); a
    // declined plan panics with its reason.
    let walk = &points::ANIM_GRAPH_MATRICES;
    b.raw()
        .implement(walk, ANIM, move |cpu, ctx, addr| {
            if addr != walk.base {
                unimplemented!("anim graph walk: entered at {addr:#x}, not its entry");
            }
            let mut mem = ctx.memory();
            match engine::sim_anim::graph_walk::run(cpu, &mut *mem)? {
                Ok(transfer) => Ok(transfer),
                Err(why) => unimplemented!("anim graph walk: {}", why.name()),
            }
        })
        .context_only()
        .optional()
        .replaces_guest();
}

/// The marker port's label in [`outside_counts`].
const MARKER: &str = "sim.anim.marker_transforms";

/// Drop the derived animation state.
fn observe_anim_invalidate(b: &mut Builder) {
    for (point, label) in ANIM_INVALIDATE {
        b.raw().observe_before(point, label, |_| engine::sim_anim::invalidate());
    }
}

/// The animation cache sized to the map just loaded, after `0x1233a0` turns
/// it on and before the pool takes the arena's free pages
/// (docs/engine/sim-anim/animation-cache.md).
fn fit_anim_cache(b: &mut Builder) {
    b.raw().after(&points::ANIMATION_CACHE_MAP_START, "anim-cache-fit", |c| {
        let mut memory = c.ctx.runtime().memory();
        manager::resource_size::fit_to_map(&mut memory)?;
        Ok(())
    });
}

/// The collision queries' hook label. The native collision world is the
/// only path, with no switch (docs/engine/sim-collision/collision-queries.md).
pub const COLLISION: &str = "sim.native.collision";

type CollisionBody = fn(
    &mut CpuAbi,
    &mut Guest,
    &sim_collision::CollisionWorld,
) -> Result<Option<TransferAbi>, GuestFault>;

const COLLISION_ENTRIES: [(&points::Point, Entry, CollisionBody); 9] = [
    (
        &points::COLLISION_POINT_TO_LEAF,
        Entry::PointToLeaf,
        sim_collision_bridge::bsp::point_to_leaf,
    ),
    (
        &points::COLLISION_LOCATION,
        Entry::Location,
        sim_collision_bridge::bsp::location,
    ),
    (
        &points::COLLISION_VECTOR_TEST,
        Entry::VectorTest,
        sim_collision_bridge::bsp::parity::dispatch_vector,
    ),
    (
        &points::COLLISION_BSP_SEGMENT,
        Entry::VectorContext,
        sim_collision_bridge::bsp::parity::dispatch_context,
    ),
    (
        &points::COLLISION_INSTANCE_TRACE,
        Entry::InstanceTrace,
        sim_collision_bridge::queries::trace,
    ),
    (
        &points::COLLISION_MOPP_BOX,
        Entry::MoppBox,
        sim_collision_bridge::mopp::mopp_box,
    ),
    (
        &points::COLLISION_CLUSTER_FLOOD,
        Entry::ClusterFlood,
        cluster_flood,
    ),
    (
        &points::SIM_COLLISION_QUERY,
        Entry::Query,
        sim_collision_bridge::queries::query::query,
    ),
    (
        &points::COLLISION_GEOMETRY_TEST,
        Entry::ObjectSphere,
        sim_collision_bridge::queries::object_sphere_pretest,
    ),
];

/// Entry G through the spatial dispatch it shares with H.
fn cluster_flood(
    c: &mut CpuAbi,
    g: &mut Guest,
    world: &sim_collision::CollisionWorld,
) -> Result<Option<TransferAbi>, GuestFault> {
    sim_collision_bridge::clusters::spatial::dispatch(Entry::ClusterFlood, c, g, world)
}

/// Entries an image's plan may lack.
const OPTIONAL_COLLISION: [Entry; 4] = [Entry::VectorTest, Entry::VectorContext, Entry::ClusterFlood, Entry::Query];

// The spatial visit `bb050` is a body of `sim_objects` (the walks'
// callouts), so it has no hook here; its flood is G's.

/// Points after which the collision BSPs in guest memory may differ from
/// the decoded ones: map load and structure switch (snapshot load is the
/// section's `load`). Checkpoint revert and restore leave tag data alone.
const COLLISION_INVALIDATE: [(&points::Point, &str); 2] = [
    (&points::CACHE_TAGS_LOAD, "collision-invalidate-map"),
    (&points::BSP_SWITCH, "collision-invalidate-bsp"),
];

/// A collision call no Rust body answers: logs `collision: <entry>: <cause>`
/// once (a gap; `H2_GAPS=panic` panics with it) and answers the entry's
/// neutral result: no hit, no leaf, no keys, no cluster. An environment
/// names the MXCSR and the x87 words.
fn collision_unhandled(entry: Entry, why: Bail, cpu: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let data_cause = if matches!(why, Bail::Data | Bail::Fault) { sim_collision::take_data_cause() } else { None };
    let message = if why == Bail::Env {
        format!(
            "collision: {}: env (mxcsr {:#x}, x87 control {:#x} status {:#x} tag {:#x}, eflags {:#x})",
            entry.name(),
            cpu.mxcsr,
            cpu.x87.control,
            cpu.x87.status,
            cpu.x87.tag,
            cpu.eflags,
        )
    } else if let Some(cause) = data_cause {
        format!("collision: {}: {} ({cause})", entry.name(), why.name())
    } else {
        format!("collision: {}: {}", entry.name(), why.name())
    };
    logging::gap!((), "{message}");
    collision_neutral(entry, cpu, g)
}

/// The neutral answer of a collision entry: `al` 0 (no hit) or `eax` -1
/// (no leaf), the entry's own stack cleanup, and the caller's return.
fn collision_neutral(entry: Entry, cpu: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi, GuestFault> {
    use sim_collision::layout;
    let (eax, cleanup) = match entry {
        Entry::PointToLeaf => (u32::MAX, 0),
        Entry::Location => {
            // The eight-byte location at esi: no leaf, no cluster.
            let out = cpu.esi;
            let _ = g.write(out, u32::MAX.to_le_bytes());
            let _ = g.write(out + 4, u16::MAX.to_le_bytes());
            let _ = g.write(out + 6, u16::MAX.to_le_bytes());
            (u32::MAX, 0)
        }
        Entry::VectorTest | Entry::VectorContext => (cpu.eax & !0xff, layout::VECTOR_ARGS),
        Entry::InstanceTrace => (cpu.eax & !0xff, 0xc),
        Entry::ClusterFlood => (0, layout::FLOOD_ARGS),
        Entry::ObjectVisit => (0, layout::VISIT_ARGS),
        Entry::MoppBox => (0, 12),
        Entry::MoppRay => (0, 0x14),
        Entry::ObjectSphere => (cpu.eax & !0xff, 4),
        Entry::Query => (cpu.eax & !0xff, 0x18),
    };
    cpu.eax = eax;
    g.ret(cpu, cleanup)
}

fn install_collision(b: &mut Builder) {
    // The whole query (entry J, installed below) consults the live
    // instances' hulls (`sim_collision::hulls`); `world.instance.set` says
    // `collides: true` from here on.
    sim_collision::hulls::register();
    // The terrain patches (`sim_collision::patches`) answer in the same arm.
    sim_collision::patches::register();
    // The level collection's child for a live face key
    // (`sim_collision::live_faces`); any other key runs the lifted getter.
    install_live_child(b);
    // The level's key filter pass, which appends the live keys; the bodies
    // read both, so they register after both.
    install_live_keys(b);
    // The pane break, refused on a wide map before it reads the guest's
    // empty collision.
    install_pane_break(b);
    sim_collision::live_faces::register_bodies();
    // The lighting's structure hit resolves nothing for a live hull's hit;
    // any other record runs the lifted routine.
    install_hull_light(b);
    // The MOPP ray's body runs its callbacks in Rust; no arm runs the guest.
    b.raw().implement(&points::COLLISION_MOPP_RAY, COLLISION, mopp_ray).optional().replaces_guest();
    // The MOPP box walk's low-side calls and the array's grow run through
    // runner continuations; the walk answers every caller.
    b.calls_guest_at(0x002d_91d0, "hk-array-grow");
    b.raw()
        .implement(&points::SIM_MOPP_BOX, COLLISION, mopp_box_walk)
        .optional()
        .replaces_guest();
    // BSP_SWITCH's listener callbacks and direct callouts run through
    // runner continuations (docs/engine/sim-collision/collision-queries.md).
    b.calls_guest(&points::STRUCTURE_BSP_DEACTIVATE);
    b.calls_guest(&points::STRUCTURE_BSP_ACTIVATE);
    b.calls_guest_at(0x0012_2bc0, "structure-bsp-unload");
    b.calls_guest_at(0x0012_2b40, "structure-bsp-load");
    b.calls_guest_at(0x0016_e2c0, "structure-bsp-tag-reference");
    b.raw()
        .implement(&points::BSP_SWITCH, COLLISION, bsp_switch)
        .optional()
        .replaces_guest();
    // The float MOPP ray interpreter, answering every caller.
    crate::collision_ray_walk::install(b);
    install_thunks(b);
    for (point, entry, body) in COLLISION_ENTRIES {
        let hook = b.raw()
            .implement(point, COLLISION, move |cpu, ctx, addr| {
                if addr != point.base {
                    unimplemented!("collision: {}: entered at {addr:#x}, not {:#x}", entry.name(), point.base);
                }
                let world: &'static sim_collision::CollisionWorld = &sim_collision::WORLD;
                world.observe_environment(entry, cpu.mxcsr, cpu.x87.control);
                let mut mem = ctx.memory();
                if !sim::supported(cpu) {
                    world.record::<()>(entry, &Err(Bail::Env));
                    return collision_unhandled(entry, Bail::Env, cpu, &mut mem);
                }
                let _ = sim_collision::take_bail();
                if let Some(transfer) = body(cpu, &mut mem, world)? {
                    return Ok(transfer);
                }
                // A body that does not answer has recorded why.
                match sim_collision::take_bail() {
                    Some((_, why)) => collision_unhandled(entry, why, cpu, &mut mem),
                    None => {
                        logging::gap!((), "collision: {}: declined with no cause", entry.name());
                        collision_neutral(entry, cpu, &mut mem)
                    }
                }
            })
            .replaces_guest();
        // As before they were answered here, these points may be absent
        // from an image's plan.
        if OPTIONAL_COLLISION.contains(&entry) {
            hook.optional();
        }
    }
    for (point, label) in COLLISION_INVALIDATE {
        b.raw()
            .observe_before(point, label, |_| sim_collision::invalidate());
    }
    crate::collision_ports::install(b);
    crate::collision_sweep_ports::install(b);
    crate::collision_lists::install(b);
    crate::collision_locations::install(b);
    crate::collision_light_lists::install(b);
    crate::collision_geometry::install(b);
    crate::collision_object_ports::install(b);
    crate::display_layout_ports::install(b);
}

/// `0x001ef950`: a type 6 key answers with its live face; every other call
/// runs the lifted original.
fn install_live_child(b: &mut Builder) {
    let point = &points::HAVOK_LEVEL_CHILD;
    b.raw()
        .implement(point, COLLISION, move |cpu, ctx, addr| {
            if addr == point.base {
                let rt = Arc::clone(ctx.runtime());
                let mut mem = rt.memory();
                let g: &mut Guest = &mut mem;
                if let Some(transfer) = sim_collision_bridge::mopp::live_child::level_child_live(cpu, g)? {
                    return Ok(transfer);
                }
            }
            if let Some(original) = ctx.runtime().resolve_original(addr) {
                return Ok(original.invoke(cpu, ctx, addr));
            }
            let event = ctx.emit(runtime::Event::UnsupportedTarget {
                pc: cpu.eip,
                target: addr,
                kind: runtime::abi::JUMP,
                route: runtime::abi::ENTRY,
            });
            Ok(TransferAbi::fault(event))
        })
        .optional();
}

/// `0x0014ac60`: a live hull's hit resolves nothing
/// (`sim_collision_bridge::queries::hull_light`); every other call runs the
/// lifted original.
fn install_hull_light(b: &mut Builder) {
    let point = &points::LIGHTING_STRUCTURE_HIT;
    b.raw()
        .implement(point, COLLISION, move |cpu, ctx, addr| {
            if addr == point.base {
                let rt = Arc::clone(ctx.runtime());
                let mut mem = rt.memory();
                let g: &mut Guest = &mut mem;
                if let Some(transfer) = sim_collision_bridge::queries::hull_light::structure_hit_live(cpu, g)? {
                    return Ok(transfer);
                }
            }
            if let Some(original) = ctx.runtime().resolve_original(addr) {
                return Ok(original.invoke(cpu, ctx, addr));
            }
            let event = ctx.emit(runtime::Event::UnsupportedTarget {
                pc: cpu.eip,
                target: addr,
                kind: runtime::abi::JUMP,
                route: runtime::abi::ENTRY,
            });
            Ok(TransferAbi::fault(event))
        })
        .optional();
}

/// `0x00184060`, the pane break: on a wide map refused in Rust, a gap
/// (`sim_collision_bridge::glass`); on a retail map the lifted original
/// runs.
fn install_pane_break(b: &mut Builder) {
    let point = &points::PANE_BREAK;
    b.raw()
        .implement(point, COLLISION, move |cpu, ctx, addr| {
            if addr == point.base {
                let rt = Arc::clone(ctx.runtime());
                let mem = rt.memory();
                let g: &Guest = &mem;
                if let Some(transfer) = sim_collision_bridge::glass::pane_break(cpu, g)? {
                    return Ok(transfer);
                }
            }
            if let Some(original) = ctx.runtime().resolve_original(addr) {
                return Ok(original.invoke(cpu, ctx, addr));
            }
            let event = ctx.emit(runtime::Event::UnsupportedTarget {
                pc: cpu.eip,
                target: addr,
                kind: runtime::abi::JUMP,
                route: runtime::abi::ENTRY,
            });
            Ok(TransferAbi::fault(event))
        })
        .optional();
}

/// `0x001eece0`: with a live face the level's filter pass is answered here
/// (`sim_collision_bridge::mopp::live_keys`); with none, or when it hands
/// the pass back, the lifted original runs.
fn install_live_keys(b: &mut Builder) {
    let point = &points::HAVOK_LEVEL_KEYS;
    b.raw()
        .implement(point, COLLISION, move |cpu, ctx, addr| {
            if addr == point.base {
                let rt = Arc::clone(ctx.runtime());
                let mut mem = rt.memory();
                let g: &mut Guest = &mut mem;
                if let Some(transfer) = sim_collision_bridge::mopp::live_keys::level_keys(cpu, g)? {
                    return Ok(transfer);
                }
            }
            if let Some(original) = ctx.runtime().resolve_original(addr) {
                return Ok(original.invoke(cpu, ctx, addr));
            }
            let event = ctx.emit(runtime::Event::UnsupportedTarget {
                pc: cpu.eip,
                target: addr,
                kind: runtime::abi::JUMP,
                route: runtime::abi::ENTRY,
            });
            Ok(TransferAbi::fault(event))
        })
        .optional();
}

/// `BSP_SWITCH` `0x11c1b0`: the structure switch and its listener loop,
/// with each callout finished through a runner continuation
/// ([`sim_collision_bridge::clusters::bsp_switch::run`]).
fn bsp_switch(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
    let transfer = {
        let mut mem = ctx.memory();
        sim_collision_bridge::clusters::bsp_switch::run(cpu, &mut *mem, pc)?
    };
    crate::port_callout::finish(
        cpu,
        ctx,
        transfer,
        sim_collision_bridge::clusters::bsp_switch::SITES,
        "BSP_SWITCH",
        bsp_switch,
    )
}

/// The small family bodies of `sim_collision_bridge::clusters::thunks`: each a
/// register-exact replay with its guest calls as runner continuations.
fn install_thunks(b: &mut Builder) {
    use sim_collision_bridge::clusters::thunks as t;
    for (target, name) in [
        (0x0028_fc50, "object-state-zero-a"),
        (0x0029_5210, "object-state-one-a"),
        (0x0028_fd00, "object-state-zero-b"),
        (0x0029_52e0, "object-state-one-b"),
        (0x0029_0190, "object-state-zero-c"),
        (0x0028_fe50, "object-state-zero-d"),
        (0x0021_61d0, "variant-validate"),
        (0x0019_d650, "variant-recheck"),
        (0x0021_6240, "variant-store"),
        (0x0021_73d0, "variant-load-store"),
        (0x002d_67c7, "handle-close"),
        (0x0024_6c60, "collision-model-bsp-physics"),
    ] {
        b.calls_guest_at(target, name);
    }
    use sim_collision_bridge::clusters::model_postprocess;
    macro_rules! thunk {
        ($point:ident, $($module:ident)::+, $name:literal) => {{
            fn body(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
                let transfer = {
                    let mut mem = ctx.memory();
                    $($module)::+::run(cpu, &mut *mem, pc)?
                };
                crate::port_callout::finish(cpu, ctx, transfer, $($module)::+::SITES, $name, |cpu, ctx, site| body(cpu, ctx, site))
            }
            b.raw().implement(&points::$point, COLLISION, body).optional().replaces_guest();
        }};
    }
    thunk!(OBJECT_STATE_THUNK_A, t::object_a, "OBJECT_STATE_THUNK_A");
    thunk!(OBJECT_STATE_THUNK_B, t::object_b, "OBJECT_STATE_THUNK_B");
    thunk!(OBJECT_STATE_THUNK_C, t::object_c, "OBJECT_STATE_THUNK_C");
    thunk!(OBJECT_STATE_THUNK_D, t::object_d, "OBJECT_STATE_THUNK_D");
    thunk!(VARIANT_CHECK, t::variant_check, "VARIANT_CHECK");
    thunk!(VARIANT_SAVE, t::variant_save, "VARIANT_SAVE");
    thunk!(VARIANT_LOAD, t::variant_load, "VARIANT_LOAD");
    thunk!(HANDLE_CLOSE, t::handle_close, "HANDLE_CLOSE");
    thunk!(COLLISION_MODEL_POSTPROCESS, model_postprocess, "COLLISION_MODEL_POSTPROCESS");
    thunk!(OBJECT_FILTER, t::object_filter, "OBJECT_FILTER");
    thunk!(RECORD_FLAGS_CLEAR, t::flag_clear, "RECORD_FLAGS_CLEAR");
}

/// `SIM_MOPP_BOX` `0x2ff8b0`: the integer box interpreter and its array
/// grow, finished through runner continuations
/// ([`sim_collision_bridge::mopp::walk_box::run`]).
fn mopp_box_walk(cpu: &mut CpuAbi, ctx: &mut ExecCtx, pc: u32) -> Result<TransferAbi, GuestFault> {
    let transfer = {
        let mut mem = ctx.memory();
        sim_collision_bridge::mopp::walk_box::run(cpu, &mut *mem, &sim_collision::WORLD, pc)?
    };
    crate::port_callout::finish(
        cpu,
        ctx,
        transfer,
        sim_collision_bridge::mopp::walk_box::SITES,
        "SIM_MOPP_BOX",
        mopp_box_walk,
    )
}

/// Entry I, `0x301800`: the walk and every terminal's callbacks in Rust
/// ([`sim_collision_bridge::mopp::CollectorCast::run`]), then `ret 0x14`
/// with the caller's callee-saved registers. It makes no guest call: a
/// callback with no port is a named gap (`sim_collision_bridge::mopp::ray::callbacks`).
fn mopp_ray(cpu: &mut CpuAbi, ctx: &mut ExecCtx, addr: u32) -> Result<TransferAbi, GuestFault> {
    use sim_collision::WORLD;
    use sim_collision_bridge::mopp::CollectorCast;
    if addr != points::COLLISION_MOPP_RAY.base {
        unimplemented!("collision: mopp_ray: entered at {addr:#x}");
    }
    WORLD.observe_environment(Entry::MoppRay, cpu.mxcsr, cpu.x87.control);
    let rt = Arc::clone(ctx.runtime());
    let mut mem = rt.memory();
    if !sim::supported(cpu) {
        WORLD.record::<()>(Entry::MoppRay, &Err(Bail::Env));
        return collision_unhandled(Entry::MoppRay, Bail::Env, cpu, &mut mem);
    }
    let g: &mut Guest = &mut mem;
    let cast = CollectorCast::begin(cpu, g, &WORLD);
    WORLD.record(Entry::MoppRay, &cast);
    let mut cast = match cast {
        Ok(cast) => cast,
        // Nothing is written before the setup succeeds; no guest ray answers.
        Err(why) => return collision_unhandled(Entry::MoppRay, why, cpu, g),
    };
    let entry = *cpu;
    if let Err(why) = cast.run(g, cpu) {
        // The setup and earlier callbacks have written guest memory; the
        // caller's registers come back as the ray's return gives them.
        (cpu.ebx, cpu.esi, cpu.edi, cpu.ebp, cpu.esp) = (entry.ebx, entry.esi, entry.edi, entry.ebp, entry.esp);
        return collision_unhandled(Entry::MoppRay, why, cpu, g);
    }
    (cpu.ebx, cpu.esi, cpu.edi, cpu.ebp, cpu.esp) = (entry.ebx, entry.esi, entry.edi, entry.ebp, entry.esp);
    g.ret(cpu, 0x14)
}

/// `plan` with only the animation group's implementations and the
/// observers at its invalidation points.
#[cfg(test)]
pub(crate) fn only_anim(plan: &mut hooks::Plan) {
    plan.chains.retain(|&addr, c| {
        if c.implement.as_ref().is_some_and(|h| h.label != ANIM) {
            c.implement = None;
        }
        c.implement.is_some() || ANIM_INVALIDATE.iter().any(|(p, _)| p.base == addr)
    });
    for chain in plan.chains.values_mut() {
        chain.before.clear();
        chain.after.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hooks::{Base, Registry, Switches};

    #[test]
    fn the_mopp_ray_installer_makes_no_guest_call() {
        // The needles are split so this test's own text cannot match them.
        let source = include_str!("sim_native.rs");
        let head = concat!("fn mopp", "_ray(cpu");
        let body = source.split(head).nth(1).expect("the installer");
        let body = &body[..body.find("\n}\n").expect("its end")];
        assert!(body.contains(".run(g, cpu)"), "the callbacks run in Rust");
        for call in [concat!("call", "_guest"), concat!("Guest", "Call"), concat!("mopp_ray", "_step")] {
            assert!(!body.contains(call), "{call}");
            assert!(!source.contains(&format!("fn {call}")), "{call}");
        }
    }

    #[test]
    fn hand_ports_install_where_no_subsystem_body_owns_the_point() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        for &(point, name, _) in ENTRIES {
            let hook = plan.chains[&point.base].implement.as_ref().unwrap();
            if owns_anim(point.base) {
                assert_eq!(hook.label, ANIM, "{name}");
            } else {
                assert_eq!(hook.label, name);
            }
        }
        // The transform composition, root transform and pose matrix have
        // no subsystem body; the marker lookup is anim's; the unit pose is
        // a typed entry (`crate::sim_poses_crate`).
        assert!(!owns_anim(points::OBJECT_TRANSFORM_COMPOSE.base));
        assert!(!owns_anim(points::SIM_UNIT_POSE.base) && owns_anim(points::SIM_MARKER_TRANSFORMS.base));
        // The per-function switches are gone.
        for key in [
            "impl.sim.native_transform_compose",
            "impl.sim.native_pose_matrix",
            "impl.sim.native_unit_pose",
            "impl.sim.native_marker_transforms",
            "impl.sim.native_unit_aim",
            "impl.sim.native_first_person_pose",
            "impl.sim.native_first_person_filters",
        ] {
            assert!(Switches::parse(key).is_err(), "{key}");
        }
    }

    #[test]
    fn anim_replaces_the_stream_call_and_invalidates_on_reload() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        let stream = &plan.chains[&points::SIM_ANIMATION_STREAM.base];
        assert_eq!(stream.implement.as_ref().unwrap().label, ANIM);
        let marker = &plan.chains[&points::SIM_MARKER_TRANSFORMS.base];
        assert_eq!(marker.implement.as_ref().unwrap().label, ANIM);
        for (point, label) in ANIM_INVALIDATE {
            let chain = &plan.chains[&point.base];
            assert!(chain.implement.is_none());
            assert!(chain.observe_before.iter().any(|h| h.label == label), "{label}");
        }
        // The unit pose is the typed entry's.
        let pose = plan.chains[&points::SIM_UNIT_POSE.base].implement.as_ref().unwrap();
        assert_eq!(pose.label, crate::sim_poses_crate::LABEL);
        assert!(pose.replaces_guest());
        // The graph walk is the body's, with no compare hooks.
        let walk = &plan.chains[&points::ANIM_GRAPH_MATRICES.base];
        assert_eq!(walk.implement.as_ref().unwrap().label, ANIM);
        assert_eq!((walk.before.len(), walk.after.len()), (0, 0));
        assert_eq!(plan.save_sections(), vec![("sim-native", Vec::new())]);
        // The subsystem and the retired per-function switches are gone.
        for key in ["impl.sim.native.anim", "impl.sim.native_rotation_codec", "impl.sim.native_animation_stream", "impl.sim.native_graph_resolve"] {
            assert!(Switches::parse(key).is_err(), "{key}");
        }
    }

    #[test]
    fn animation_owns_aim_and_filters_and_the_first_person_pose_port_installs() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        registry.add(&crate::sim_physics::NativePhysics).unwrap();
        let plan = registry.build(&Base).unwrap();
        for point in [&points::UNIT_AIM_UPDATE, &points::FIRST_PERSON_FILTER_UPDATE] {
            let hook = plan.chains[&point.base].implement.as_ref().unwrap();
            assert_eq!(hook.label, ANIM, "{}", point.name);
            assert!(hook.continuation_sites().0.is_empty());
            assert!(hook.replaces_guest());
        }
        // The movement that calls the aim update is the typed unit entry.
        let movement = plan.chains[&points::UNIT_MOVEMENT.base].implement.as_ref().unwrap();
        assert_eq!(movement.label, crate::sim_units::LABEL);
        // The first-person pose has no subsystem body: its port installs.
        let pose = plan.chains[&points::FIRST_PERSON_POSE_UPDATE.base].implement.as_ref().unwrap();
        assert_eq!(pose.label, "sim.port.first_person_pose");
    }

    /// The animation plan with every body's original registered, so a hook
    /// that still fell back to the guest would return its selector.
    fn anim_with_originals() -> (hooks::Plan, ExecCtx) {
        let mut dispatch = runtime::Dispatch::default();
        let owner = 0x14000;
        dispatch.register_generated_rust(owner, |_, _, selector| Ok(TransferAbi::ret(selector))).unwrap();
        for body in ANIM_BODIES.iter() {
            dispatch.register_generated_rust(body.point.base, |_, _, selector| Ok(TransferAbi::jump(selector))).unwrap();
            for &pc in body.sites {
                dispatch.register_resume(pc, owner, pc - body.point.base).unwrap();
            }
        }
        let mut guest = Guest::new();
        guest.install_trap(4);
        let rt = runtime::Runtime::new(guest, dispatch);
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::new(&rt)).unwrap();
        let plan = registry.build(&Base).unwrap();
        (plan, ExecCtx::new(rt, 1))
    }

    #[test]
    #[should_panic(expected = ": float at")]
    fn a_declined_animation_segment_panics_and_never_runs_the_original() {
        let (plan, mut ctx) = anim_with_originals();
        let entry = ANIM_BODIES[0].point.base;
        let hook = plan.chains[&entry].implement.as_ref().unwrap();
        let hooks::Run::Implement(run) = &hook.run else { unreachable!() };
        // MXCSR 0 is off the ports' float environment: every segment declines.
        let mut cpu = CpuAbi { mxcsr: 0, ..CpuAbi::default() };
        let _ = run(&mut cpu, &mut ctx, entry);
    }

    #[test]
    fn every_animation_entry_panics_on_a_decline() {
        let (plan, mut ctx) = anim_with_originals();
        let cpu = CpuAbi { mxcsr: 0, ..CpuAbi::default() };
        for body in ANIM_BODIES.iter() {
            let entry = body.point.base;
            let hook = plan.chains[&entry].implement.as_ref().unwrap();
            let hooks::Run::Implement(run) = &hook.run else { unreachable!() };
            {
                let pc = entry;
                let mut at = cpu;
                let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let _ = run(&mut at, &mut ctx, pc);
                }))
                .expect_err("a declined segment panics");
                let message = err.downcast_ref::<String>().map(String::as_str).unwrap_or_default();
                let want = format!("anim {}: float at {pc:#x} (esi {:#x}, edx {:#x}, stack at esp [?, ?, ?, ?])", body.point.name, cpu.esi, cpu.edx);
                assert_eq!(message.trim_start_matches("not implemented: "), want, "{pc:#x}");
                assert_eq!(at, cpu, "{pc:#x}");
            }
        }
    }

    #[test]
    fn a_declined_segment_names_why_in_its_panic() {
        let (plan, mut ctx) = anim_with_originals();
        for entry in [0x1c6f60, 0x1ccda0] {
            let body = ANIM_BODIES.iter().find(|b| b.point.base == entry).unwrap();
            let hook = plan.chains[&entry].implement.as_ref().unwrap();
            let hooks::Run::Implement(run) = &hook.run else { unreachable!() };
            // The ports' float environment: the plan refuses on the test
            // guest's access trap, and the panic says so.
            let mut cpu = CpuAbi::default();
            let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = run(&mut cpu, &mut ctx, entry);
            }))
            .expect_err("a declined segment panics");
            let message = err.downcast_ref::<String>().map(String::as_str).unwrap_or_default();
            let want = format!(
                "not implemented: anim {}: fault at {entry:#x}: an access trap is installed (esi 0x0, edx 0x0, stack at esp [?, ?, ?, ?])",
                body.point.name
            );
            assert_eq!(message, want);
        }
    }

    /// The channel element `1c6440` calls the graph element `1daea0`,
    /// which calls the preload `1dd9d0`; both return. The fixture is
    /// `manager::tests::declined_caller_return_preserves_the_committed_graph_result`'s
    /// with a return address for the outer row.
    fn chain_fixture() -> (Guest, CpuAbi) {
        use runtime::guest::Permissions;
        const CHANNEL: u32 = 0x10000;
        let mut g = Guest::new();
        for entry in [0x1c6440, 0x1daea0, 0x1dd9d0] {
            let body = manager::bodies().find(|b| b.entry == entry).unwrap();
            g.map_zeroed(entry, body.end - entry, Permissions::RX).unwrap();
        }
        let (tags, graph, clips) = (CHANNEL + 0x100, CHANNEL + 0x200, CHANNEL + 0x300);
        g.map_zeroed(CHANNEL, 0x1000, Permissions::RW).unwrap();
        g.map_zeroed(points::TAG_ENTRIES.base, 4, Permissions::RW).unwrap();
        g.map_zeroed(sim::graph::ENABLED, 1, Permissions::READ).unwrap();
        g.set_u32(points::TAG_ENTRIES.base, tags).unwrap();
        g.set_u32(tags + 8, graph).unwrap();
        g.set_u32(graph + 0x30, clips).unwrap();
        g.set_u32(CHANNEL + 4, 0x0001_ffff).unwrap();
        let sp = CHANNEL + 0xf00;
        g.set_u32(sp, CHAIN_EXIT).unwrap();
        (g, CpuAbi { ecx: CHANNEL, esp: sp, ..Default::default() })
    }

    const CHAIN_EXIT: u32 = 0x30000;

    /// `impl.sim.anim-direct`: the three rows run in one invocation with no
    /// guest call, and leave the registers and memory `manager::drive`
    /// leaves over the same chain. `manager_differential`'s
    /// `channel_lookup_drives_graph_and_preload` holds that chain to the
    /// lifted original, byte for byte.
    #[test]
    fn direct_rows_leave_what_the_manager_drive_leaves() {
        let (mut want_ram, mut want) = chain_fixture();
        let reference = manager::drive(&mut want, &mut want_ram, 0x1c6440, |_| true).unwrap();
        assert_eq!(reference, Some(TransferAbi::ret(CHAIN_EXIT)));

        let (g, mut got) = chain_fixture();
        let mut ctx = ExecCtx::new(runtime::Runtime::new(g, runtime::Dispatch::default()), 1);
        let channel = *MANAGER_ROWS.iter().find(|b| b.point.base == 0x1c6440).unwrap();
        let transfer = run_rows(channel, Vec::new(), true, &mut got, &mut ctx, 0x1c6440).unwrap();
        assert_eq!(transfer, TransferAbi::ret(CHAIN_EXIT));
        assert!(ctx.live_continuations().is_empty(), "no runner continuation");
        want.eip = CHAIN_EXIT;
        got.eip = CHAIN_EXIT;
        assert_eq!(got, want);
        let mem = ctx.memory();
        for at in 0x10000..0x11000u32 {
            assert_eq!(mem.u8(at).unwrap(), want_ram.u8(at).unwrap(), "{at:#x}");
        }
    }

    /// A row another feature's hook shares is never entered directly.
    #[test]
    fn a_shared_row_is_not_entered_directly() {
        // The unit pose is a typed entry, not a manager row; the resource
        // data row `1dd7c0` is one no other test here enters directly.
        assert!(direct_row(points::SIM_UNIT_POSE.base).is_none());
        assert!(direct_row(0x1dd7c0).is_some());
        guard_anim(0x1dd7c0);
        assert!(direct_row(0x1dd7c0).is_none());
        assert!(direct_row(0x1dd9d0).is_some());
    }

    /// Every animation entry, the pose bodies and the manager and graph
    /// rows alike, is replaced outright: marked, with no resume site, and
    /// installed whatever the image exports (its guest body is left out).
    #[test]
    fn every_animation_entry_is_replaced_outright() {
        let mut dispatch = runtime::Dispatch::default();
        for (point, _) in ANIM_INVALIDATE {
            dispatch.register_generated_rust(point.base, |_, _, _| panic!("registration only")).unwrap();
        }
        for body in ANIM_BODIES.iter() {
            dispatch.register_generated_rust(body.point.base, |_, _, _| panic!("registration only")).unwrap();
        }
        let rt = runtime::Runtime::new(Guest::new(), dispatch);
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::new(&rt)).unwrap();
        let mut plan = registry.build(&Base).unwrap();
        // Only the animation group is under test: the object bodies, the
        // hand ports and the effect ports always install but need their own
        // originals.
        only_anim(&mut plan);
        for body in ANIM_BODIES.iter() {
            let hook = plan.chains[&body.point.base].implement.as_ref().unwrap();
            assert_eq!(hook.label, ANIM, "{:#x}", body.point.base);
            assert!(hook.replaces_guest(), "{:#x}", body.point.base);
            assert!(hook.continuation_sites().0.is_empty(), "{:#x}", body.point.base);
        }
        let graph = plan.chains[&points::SIM_GRAPH_RESOLVE.base].implement.as_ref().unwrap();
        assert!(std::ptr::eq(graph.point, &points::SIM_GRAPH_RESOLVE));
        let installed = plan.install(&rt).unwrap();
        assert_eq!(installed.off_reason("sim-native"), None);
        for body in ANIM_BODIES.iter() {
            assert!(installed.placed.contains(&body.point.base), "{:#x}", body.point.base);
        }
    }

    #[test]
    fn collision_takes_its_entries_and_invalidates_on_reload() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        for (point, entry, _) in COLLISION_ENTRIES {
            assert_eq!(point.base, entry.addr());
            let chain = &plan.chains[&point.base];
            assert_eq!(chain.implement.as_ref().unwrap().label, COLLISION);
            assert!(chain.render_thread().is_err(), "shares the collision world");
        }
        for (point, label) in COLLISION_INVALIDATE {
            let chain = &plan.chains[&point.base];
            // The structure switch is a port (`bsp_switch`) as well as an
            // invalidation point; the map load is only observed.
            if point.base == points::BSP_SWITCH.base {
                assert_eq!(chain.implement.as_ref().unwrap().label, COLLISION);
            } else {
                assert!(chain.implement.is_none());
            }
            // The map load is also observed by every arm's reset: the
            // collision invalidation is one of them.
            if point.base == points::CACHE_TAGS_LOAD.base {
                assert!(chain.observe_before.iter().any(|h| h.label == label), "{label}");
            } else {
                assert_eq!(chain.observe_before.len(), 1, "{label}");
            }
        }
        for (point, entry, _) in COLLISION_ENTRIES {
            let chain = &plan.chains[&point.base];
            let body = chain.implement.as_ref().unwrap();
            assert_eq!(body.optional, OPTIONAL_COLLISION.contains(&entry), "{}", entry.name());
            // Nothing runs the lifted entry to compare at its return.
            assert!(chain.shadow.is_none() && chain.before.is_empty(), "{}", entry.name());
        }
        let ray = &plan.chains[&points::COLLISION_MOPP_RAY.base];
        assert_eq!(ray.implement.as_ref().unwrap().label, COLLISION);
        assert!(ray.before.is_empty());
        // The ray's interpreter and the instanced child have no observers.
        for point in [&points::SIM_MOPP_RAY, &points::COLLISION_INSTANCE_CHILD] {
            assert!(plan.chains.get(&point.base).is_none_or(|c| c.observe_before.is_empty()), "{}", point.name);
        }
        // No switch turns the collision world off: `-impl.sim.native`
        // leaves every entry in place.
        let mut registry = Registry::new(Switches::parse("-impl.sim.native").unwrap());
        registry.add(&SimNative::for_tests()).unwrap();
        let off = registry.build(&Base).unwrap();
        for (point, entry, _) in COLLISION_ENTRIES {
            assert!(off.chains[&point.base].implement.is_some(), "{:#x}", entry.addr());
        }
        assert_eq!(plan.save_sections(), vec![("sim-native", Vec::new())]);
        assert!(hooks::Switches::parse(&format!("impl.{COLLISION}")).is_err(), "the switch is deleted");
    }

    /// An environment no kernel reproduces is not left to the guest: each
    /// entry counts it, then panics naming the entry and the words.
    #[test]
    fn collision_entries_count_and_name_an_unsupported_environment() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        let rt = runtime::Runtime::new(Guest::new(), runtime::Dispatch::default());
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut cpu = CpuAbi {
            mxcsr: 0x1f3d,
            ..CpuAbi::default()
        };
        cpu.x87.control = 0x017f; // Reserved PC; rejected before any memory access.
        let before = sim_collision::stats();
        let entries = COLLISION_ENTRIES
            .iter()
            .map(|&(point, entry, _)| (point, entry))
            .chain([(&points::COLLISION_MOPP_RAY, Entry::MoppRay)]);
        for (point, entry) in entries.clone() {
            let hook = plan.chains[&point.base].implement.as_ref().unwrap();
            let hooks::Run::Implement(run) = &hook.run else {
                unreachable!()
            };
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = run(&mut cpu, &mut ctx, point.base);
            }))
            .expect_err(entry.name());
            let message = panic.downcast_ref::<String>().map(String::as_str).unwrap_or("");
            assert!(
                message.contains(&format!("collision: {}: env (mxcsr 0x1f3d", entry.name())),
                "{message}"
            );
        }
        let after = sim_collision::stats();
        for (_, entry) in entries {
            let old = &before.entries[entry as usize];
            let new = &after.entries[entry as usize];
            let name = entry.name();
            assert_eq!(
                new.mxcsr.get(&cpu.mxcsr).copied().unwrap_or(0),
                old.mxcsr.get(&cpu.mxcsr).copied().unwrap_or(0) + 1,
                "{name}"
            );
            assert_eq!(
                new.x87_control.get(&cpu.x87.control).copied().unwrap_or(0),
                old.x87_control.get(&cpu.x87.control).copied().unwrap_or(0) + 1,
                "{name}"
            );
            let env = Bail::Env as usize;
            assert_eq!(new.bails[env] - old.bails[env], 1, "{}", entry.name());
        }
    }

    /// An access trap does not hand a query to the guest: the body answers
    /// (or panics for its own cause), and every collision hook is marked as
    /// one whose guest body never runs.
    #[test]
    fn collision_under_a_memory_trap_never_declines_to_the_guest() {
        let mut registry = Registry::new(Switches::defaults());
        registry.add(&SimNative::for_tests()).unwrap();
        let plan = registry.build(&Base).unwrap();
        let mut guest = Guest::new();
        guest.install_trap(4);
        let rt = runtime::Runtime::new(guest, runtime::Dispatch::default());
        let mut ctx = ExecCtx::new(rt, 1);
        let mut points: Vec<u32> = COLLISION_ENTRIES.iter().map(|(p, _, _)| p.base).collect();
        points.push(points::COLLISION_MOPP_RAY.base);
        for base in points {
            let hook = plan.chains[&base].implement.as_ref().unwrap();
            assert!(hook.replaces_guest(), "{base:#x}");
            let hooks::Run::Implement(run) = &hook.run else { unreachable!() };
            let mut cpu = CpuAbi { mxcsr: 0x1fa0, ..CpuAbi::default() };
            let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = run(&mut cpu, &mut ctx, base);
            }));
            if let Err(payload) = caught {
                let text = payload
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                assert!(text.contains("collision: "), "{base:#x}: {text}");
                assert!(!text.contains(": trap"), "{base:#x}: {text}");
            }
        }
    }

    #[test]
    fn simd_lanes_default_on_and_switch_off_independently() {
        assert!(simd_on(&Switches::defaults()));
        assert!(!simd_on(
            &Switches::defaults().with("impl.sim.native_simd", false)
        ));
        // The sub-switch follows the `impl.sim` group when unset.
        assert!(!simd_on(&Switches::defaults().with("impl.sim", false)));
        assert!(simd_on(
            &Switches::defaults()
                .with("impl.sim", false)
                .with("impl.sim.native_simd", true)
        ));
    }
}
