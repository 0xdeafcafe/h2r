//! The game tick from Rust (`impl` of `GAME_TICK`, `0x00137fe0`;
//! docs/engine/sim-rewrite.md, "The tick driver"). [`engine::sim_tick::run`]
//! is the body: the control word, the update record, the 29 phases in retail
//! order and the tick count. There is no switch: this is the tick.
//!
//! The hooks on `GAME_TICK` stay where they were. Rust takes the original's
//! place in the chain, so each `observe_before`, `before`, `after` and
//! `observe_after` hook (lockstep's hash, telemetry, firefight, the agent
//! server and its queued calls, actor-net, cheats, skulls, co-op) runs at the
//! same point around the body. A `before` that returns skips the body as it
//! skipped the original.
//!
//! Particles age as if seen (`engine::particle_seen`,
//! docs/engine/sim-bridge/sim-render-split.md, "6. Render scratch and stamps"): at
//! each particle location's per-frame move the driver's observer sets the
//! stamp the move reads, so no system moves by what a view drew. It is on
//! wherever the tick is, rendered or not.
//!
//! [`LEDGER`] counts and times each guest phase the body calls. `sim.ledger` reads it
//! and `tick-ledger.toml` is its ratchet.

use std::sync::{Arc, Mutex};

use guest_layout::points;
use engine::sim_tick::{self, Ledger};
use sim_game::schedule::Phase;
use hooks::{BuildError, Builder, EntryFuture, Feature, Manifest, SnapshotPolicy};

pub const ID: &str = "sim-tick";

/// The process's ledger, over every tick the driver runs.
pub static LEDGER: Mutex<Ledger> = Mutex::new(Ledger::new());

/// A copy of the ledger now.
pub fn ledger() -> Ledger {
    *LEDGER.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct TickDriver;

/// The label of the particle locations' as-seen observer.
pub const AS_SEEN: &str = "particles age as if seen";

/// The tick: the 29 phases, then the node matrices of every object left
/// with a dirty pose ([`engine::tick_poses`], docs/engine/sim-bridge/sim-render-split.md,
/// "2. Node matrices"), so the frame step reads matrices and never builds
/// them. Then the sound phase
/// (`crate::sim_sound::entries::phase`, docs/engine/sim-sound/sound-instances.md,
/// "The sound phase"). It runs once per tick number, so a tick whose
/// run flag held the count does not step the sounds again.
pub async fn run(
    cx: guest_layout::entry::Cx,
    present: sim_tick::Present,
    bodies: sim_tick::Bodies,
    sound: crate::sim_sound::entries::Shared,
) -> guest_layout::entry::EntryResult {
    body(cx, &sim_tick::Rows::NONE, present, bodies, sound).await
}

/// [`run`] with the tick rows (docs/engine/sim-bridge/sim-rewrite-tick.md): the
/// rows at the start, one after each `SYSTEMS` row that has any, and the
/// rows at the end. A row's answer ends the tick, as a `before` hook's did.
pub async fn run_hosted(
    cx: guest_layout::entry::Cx,
    host: hooks::TickHost,
    present: sim_tick::Present,
    bodies: sim_tick::Bodies,
    sound: crate::sim_sound::entries::Shared,
) -> guest_layout::entry::EntryResult {
    let start = timeline::sim_loop::work("start_rows");
    let flow = run_rows(&host, hooks::At::Start)?;
    drop(start);
    if let Some(flow) = flow {
        return answer(cx, flow).await;
    }
    let after = |name: &'static str| -> Option<sim_tick::RowAnswer> {
        if !host.has_after(name) {
            return None;
        }
        match host.run(hooks::At::After(name)) {
            Ok(Some(hooks::TickFlow::Answer(a))) => Some(a),
            Ok(Some(hooks::TickFlow::Skip)) => {
                Some(Box::new(|_| Box::pin(async { Ok(guest_layout::entry::Ret::new(0, 0)) })))
            }
            Ok(_) => None,
            Err(f) => {
                eprintln!("tick: a row after {name} faulted: {f:?}");
                None
            }
        }
    };
    let rows = sim_tick::Rows {
        rate_hz: sim_tick::TICK_RATE_HZ,
        after: &after,
        seam: &sim_tick::NoSeam,
        world: None,
    };
    let ret = body(cx.clone(), &rows, present, bodies, sound).await?;
    let end = {
        let _rows = timeline::sim_loop::work("end_rows");
        run_rows(&host, hooks::At::End)?
    };
    // The end rows run after the body's own build, and a row that moves,
    // spawns or re-attaches an object (a rules script placing the player's
    // unit) sets its pose dirty again. The frame step reads matrices and
    // never builds them, so each frame until the next tick would refuse the
    // object (`native-objects: ... until a tick builds its pose`): build
    // what the rows left, as the body's own phase does.
    {
        let _t = engine::frame_ledger::time(engine::frame_ledger::Step::TickPoses);
        build_poses(&cx, &crate::world::objects()).await?;
    }
    if let Some(flow) = end {
        return answer(cx, flow).await;
    }
    Ok(ret)
}

async fn body(
    cx: guest_layout::entry::Cx,
    rows: &sim_tick::Rows<'_>,
    present: sim_tick::Present,
    bodies: sim_tick::Bodies,
    sound: crate::sim_sound::entries::Shared,
) -> guest_layout::entry::EntryResult {
    // The World holds the tick's live stores. A `Port` or `Guest` row still
    // addresses the arena, so the driver gives each one a seam
    // ([`WorldSeam`]): the dirty slots of what it reads and writes go out
    // before it, and what it writes is read back after it. The players'
    // phases are systems over the World's stores.
    let seamed = sim_tick::Rows {
        rate_hz: rows.rate_hz,
        after: rows.after,
        seam: &WorldSeam,
        world: Some(&ProcessWorld),
    };
    // The parity capture brackets what retail's `GAME_TICK` does: the
    // sim's rows and, inside it, the frame's services ([`crate::parity`]).
    crate::parity::entry(&cx, &sound);
    let ret = {
        let _tick = timeline::sim_loop::tick();
        sim_tick::run_rows(cx.clone(), &LEDGER, present, bodies, &seamed).await?
    };
    crate::parity::exit(&cx, &sound);
    // Floating objects on the level's waves, before the poses are built.
    use engine::frame_ledger::{Step, time};
    {
        let _t = time(Step::Buoyancy);
        let _water = timeline::sim_loop::work("water");
        if let Some(waves) = crate::level_water::current() {
            crate::sim_vehicle::water::phase(&cx, &waves).await?;
        }
    }
    {
        let _t = time(Step::TickPoses);
        build_poses(&cx, &crate::world::objects()).await?;
    }
    {
        let _t = time(Step::TickSound);
        let _sound = timeline::sim_loop::work("sound_phase");
        crate::sim_sound::entries::phase(&cx, &sound).await?;
    }
    Ok(ret)
}

/// The frame's update-record run outside the tick (`0x681e0`, after sound).
/// Retail's body takes a `0x4048` frame, and when the network is up, the run
/// block is live, the hold flag is clear and the session is due an update
/// (`0x835c0`, EDX = the session) it runs the build, the apply and the close
/// of the record, and nothing else: the envelope's two rows of the tick, with
/// no phases, no control word and no clock between them.
async fn run_record_idle(cx: guest_layout::entry::Cx) -> guest_layout::entry::EntryResult {
    let _record = timeline::sim_loop::work("idle_record");
    use engine::envelope::{RUN_BLOCK, RUN_ENABLED, RUN_HELD, SESSION};
    // The run block's byte at `+0x1120`.
    const BLOCK_LIVE: u32 = 0x1120;
    let session = cx.read(|m| -> Result<Option<u32>, guest_layout::memory::MemFault> {
        if m.u8(RUN_ENABLED)? == 0 {
            return Ok(None);
        }
        let block = m.u32(RUN_BLOCK)?;
        if block == 0 || m.u8(block.wrapping_add(BLOCK_LIVE))? == 0 || m.u8(RUN_HELD)? != 0 {
            return Ok(None);
        }
        Ok(Some(m.u32(SESSION)?))
    })?;
    let Some(session) = session else { return Ok(guest_layout::entry::Ret::new(0, 0)) };
    let due = cx.call(guest_layout::entry::GuestCall::new(RECORD_DUE).edx(session).reserve(sim_tick::GUEST_RESERVE)).await?;
    if due.eax & 0xff == 0 {
        return Ok(guest_layout::entry::Ret::new(0, 0));
    }
    let rows = sim_tick::Rows { rate_hz: sim_tick::TICK_RATE_HZ, after: &|_| None, seam: &WorldSeam, world: Some(&ProcessWorld) };
    let tick = || {
        cx.read(|m| m.u32(points::GAME_TIME.base).and_then(|t| m.u32(t.wrapping_add(sim_tick::TIME_TICK))))
            .unwrap_or_else(|_| LEDGER.lock().unwrap_or_else(|e| e.into_inner()).tick())
    };
    for (system, row) in [(&sim_tick::ENVELOPE, sim_tick::ENVELOPE_OPEN), (&sim_tick::ENVELOPE_CLOSE_ROW, sim_tick::ENVELOPE_CLOSE)] {
        let at = sim_world::Tick::new(tick(), rows.rate_hz);
        sim_tick::run_world_row(&cx, &rows, &LEDGER, sim_tick::ENVELOPE_ROW, system, row, &at).await?;
    }
    Ok(guest_layout::entry::Ret::new(0, 0))
}

/// Whether the session is due an update (EDX = the session, AL = yes).
const RECORD_DUE: u32 = 0x0008_35c0;

/// The tick-end node matrices ([`engine::tick_poses`]) inside the objects
/// store's seam, as a `Port` row's: the table's dirty slots go to the arena
/// before the builds, and the table reads the arena back after them. The
/// render reads the bodies from the table (`render_bridge::sim_view`), so
/// without the read-back it saw bit 30 still set, and the matrices from
/// before the build, on every object a row after the objects update dirtied
/// (a cinematic's actors): those drew nothing.
async fn build_poses(
    cx: &guest_layout::entry::Cx,
    objects: &Mutex<sim_objects::ObjectTable>,
) -> Result<usize, guest_layout::entry::EntryError> {
    let _poses = timeline::sim_loop::work("poses");
    {
        let _t = engine::seam_static!("tick poses scatter", "poses", "").time();
        cx.write(|m| crate::world::scatter_object_table(m, objects))?;
    }
    let built = engine::tick_poses::run(cx, sim_tick::GUEST_RESERVE).await?;
    engine::tick_poses::preload_overlays(cx, sim_tick::GUEST_RESERVE).await?;
    if built > 0 {
        let _t = engine::seam_static!("tick poses import", "poses", "").time();
        cx.write(|m| crate::world::import_object_table_watched(m, objects));
    }
    Ok(built)
}

/// The frame's poses, built after the frame's import of the arena
/// (`render_bridge::one_frame`) and before anything in it reads a pose.
/// Guest code between the tick's end and the frame sets bit 30 again on
/// objects the tick end built (Cairo's opening: Hood, the Chief, the
/// marines), and the import brings that into the table the render reads.
/// The frame step reads matrices and never builds them, so each of those
/// drew nothing; retail's setup evaluates such a pose at `0x000bd7b2`.
/// Built here, as the tick end builds them, the frame step finds none.
/// Counted in `sim.render_writes` (`frame_pose_builds`). A map that has not
/// ticked yet (a load, the menu) is left to its first tick.
pub async fn build_frame_poses(
    cx: &guest_layout::entry::Cx,
    objects: &Mutex<sim_objects::ObjectTable>,
) -> Result<usize, guest_layout::entry::EntryError> {
    let ticked = cx
        .read(|m| -> Result<bool, guest_layout::memory::MemFault> {
            let time = m.u32(points::GAME_TIME.base)?;
            Ok(time != 0 && m.u32(time.wrapping_add(sim_tick::TIME_TICK))? > 0)
        })
        .unwrap_or(false);
    if !ticked {
        return Ok(0);
    }
    let built = build_poses(cx, objects).await?;
    engine::render_census::frame_pose_builds(built as u64);
    Ok(built)
}

/// The row seams over the process's stores (docs/engine/sim-world/sim-world-design.md,
/// "Guest memory and the seams"). Before a `Port` or `Guest` row it scatters
/// the dirty slots of the row's `reads` and `writes`; after it, it imports
/// the row's `writes`. The envelope's build, the tick's first seam, also reads [`crate::world::TICK_ENTRY`]
/// in whole, for what the guest wrote between ticks.
pub struct WorldSeam;

static GROUP_HAVOK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl sim_tick::Seam for WorldSeam {
    fn group_havok_calls(&self) -> bool {
        GROUP_HAVOK.load(std::sync::atomic::Ordering::Relaxed) && !crate::world::objects_compare_on()
    }

    fn before(
        &self,
        row: &sim_tick::System,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        // A `Port` or `Guest` row runs with the process world in place.
        let world = crate::world::lock(&crate::world::WORLD);
        crate::world::scatter_dirty(row.seam_before(), &world, m)?;
        if crate::world::objects_compare_on() {
            crate::world::check_objects_level(row.name, &*m);
        }
        Ok(())
    }

    fn after(
        &self,
        row: &sim_tick::System,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        crate::world::import_stores(row.writes, &mut crate::world::lock(&crate::world::WORLD), &mut *m)?;
        if crate::world::objects_compare_on() {
            crate::world::check_objects_level(row.name, &*m);
        }
        Ok(())
    }

    fn enter(
        &self,
        row: &sim_tick::System,
        record: u32,
        world: &mut sim_world::World,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        // The tick's first row reads what the guest wrote since the last
        // tick, in whole, noting where the players and the game records
        // were read from. The close reads them again, unless the guest
        // wrote none of those bytes since the open ([`crate::envelope_watch`]).
        if row.entry == sim_tick::RECORD_BUILD {
            let reads = crate::world::import_tick_entry(world, &mut *m)?;
            crate::envelope_watch::note_open(reads);
        } else if row.entry == sim_tick::RECORD_AFTER {
            crate::world::import_tick_close(world, &mut *m)?;
            // The object functions that step every tick, read or not
            // (docs/engine/sim-objects/object-functions-native.md).
            engine::sim_objects::functions::library::tick(&*m);
        } else if row.step == Some(Phase::Effects) {
            // First-person slot notifications (168896 -> 166992) install
            // reload and switch clips in the arena during the object
            // walks, including the final pass over new objects. Take
            // those writes once, before effects publishes the players'
            // block back to the arena and would restore the old clip.
            world.get_mut::<sim_players::PlayersState>().capture_first_person(&*m)?;
        }
        engine::ai_update::row::enter(row, world, &*m)?;
        // Rows 1 and 18 read the object table over the world's write watch, as the
        // seams around them do: only what the guest wrote since is read again.
        engine::players_seam::enter_with(row, record, world, m, crate::world::import_world_objects_watched)
    }

    fn leave(
        &self,
        row: &sim_tick::System,
        world: &mut sim_world::World,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        engine::players_seam::leave(row, world, m)?;
        engine::ai_update::row::leave(row, world, m)?;
        crate::world::leave_lights(row.writes, m, &sim_objects::store::LIGHTS)?;
        if row.step == Some(Phase::FirstPerson) {
            world.get_mut::<sim_players::PlayersState>().capture_first_person(&*m)?;
        }
        // The game records a row changed go out, and a row that writes the
        // players refreshes the game store's inputs (the players' globals),
        // as a seam row's import does: `game_seam::leave`. The envelope's open
        // notes where that import reads and arms the watch the close asks.
        if row.entry == sim_tick::RECORD_BUILD && row.writes.contains(sim_world::StoreId::Players) {
            engine::game_seam::scatter(m, &sim_game::GAME)?;
            let reads = crate::envelope_watch::Reads::new(&*m);
            engine::game_seam::import(&reads, &sim_game::GAME)?;
            let spans = reads.into_spans();
            crate::envelope_watch::arm(m, spans);
            return Ok(());
        }
        engine::game_seam::leave(row.writes, m, &sim_game::GAME)
    }

    fn call_before(
        &self,
        callee: &sim_tick::System,
        world: &mut sim_world::World,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        crate::world::scatter_callout(callee, world, m)
    }

    fn call_after(
        &self,
        callee: &sim_tick::System,
        world: &mut sim_world::World,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        crate::world::import_callout(callee.writes, world, m)
    }

    /// A `Port` row's [`before`](Self::before) over the world lent to the
    /// row (the object walks): `WORLD` holds the placeholder meanwhile.
    fn bracket_before(
        &self,
        row: &sim_tick::System,
        world: &mut sim_world::World,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        crate::world::scatter_dirty(row.seam_before(), world, m)?;
        if crate::world::objects_compare_on() {
            crate::world::check_objects_level(row.name, &*m);
        }
        Ok(())
    }

    /// A `Port` row's [`after`](Self::after) over the lent world.
    fn bracket_after(
        &self,
        row: &sim_tick::System,
        world: &mut sim_world::World,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        crate::world::import_stores(row.writes, world, &mut *m)?;
        if crate::world::objects_compare_on() {
            crate::world::check_objects_level(row.name, &*m);
        }
        Ok(())
    }
}

/// The process's World ([`crate::world::WORLD`]) as the driver lends it to a
/// `World` row (`sim_tick::WorldLend`): the world is moved out for the row
/// and put back after it, so the row's future holds no lock guard. `WORLD`
/// holds a placeholder then ([`crate::world::placeholder`]: the handles of
/// the shared tables, the objects', effects' and lights'); a `World` row
/// reaches the stores through `Access`, and the seam of its callouts through
/// the world it lends them or, for a row over the shared tables, through the
/// process's tables.
pub struct ProcessWorld;

impl sim_tick::WorldLend for ProcessWorld {
    fn take(&self) -> sim_world::World {
        let mut guard = crate::world::lock(&crate::world::WORLD);
        let placeholder = crate::world::placeholder(&guard);
        std::mem::replace(&mut *guard, placeholder)
    }

    fn put(&self, world: sim_world::World) {
        *crate::world::lock(&crate::world::WORLD) = world;
    }
}

/// Runs the rows at `at`; a row's answer ends the tick.
fn run_rows(
    host: &hooks::TickHost,
    at: hooks::At,
) -> Result<Option<hooks::TickFlow>, guest_layout::entry::EntryError> {
    host.run(at).map_err(|f| {
        guest_layout::entry::EntryError::Fault(guest_layout::memory::MemFault {
            addr: f.addr,
            len: f.len as _,
            write: false,
        })
    })
}

/// What a row's answer returns in place of the tick.
async fn answer(cx: guest_layout::entry::Cx, flow: hooks::TickFlow) -> guest_layout::entry::EntryResult {
    match flow {
        hooks::TickFlow::Answer(make) => make(cx).await,
        _ => Ok(guest_layout::entry::Ret::new(0, 0)),
    }
}

/// The Rust phase bodies: every one (AI, the scheduler, effects, post_game, the
/// countdown requests). The
/// lifted form ([`sim_tick::Bodies::NONE`]) is the tests' reference only.
pub const BODIES: sim_tick::Bodies = sim_tick::Bodies::ALL;

pub const GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    ("engine::sim_tick", sim_tick::GUEST_CALLS),
    ("engine::envelope", engine::envelope::GUEST_CALLS),
    ("engine::ai_update", engine::ai_update::GUEST_CALLS),
    ("engine::ai_update::callees", engine::ai_update::callees::ADDRESSES),
    ("engine::effects_seam", engine::effects_seam::GUEST_CALLS),
    ("engine::players_phases", engine::players_phases::GUEST_CALLS),
    ("engine::players_phases::slot", engine::players_phases::slot::GUEST_CALLS),
    ("engine::players_phases::pose", engine::players_phases::pose::GUEST_CALLS),
    ("engine::animation_manager", engine::animation_manager::GUEST_CALLS),
    ("engine::players_phases::hud", engine::players_phases::hud::GUEST_CALLS),
    ("engine::tick_poses", engine::tick_poses::GUEST_CALLS),
    ("engine::game_seam", engine::game_seam::GUEST_CALLS),
    ("engine::game_shared", engine::game_shared::GUEST_CALLS),
    ("engine::lights_seam", engine::lights_seam::GUEST_CALLS),
    ("engine::havok_shell", engine::havok_shell::GUEST_CALLS),
    ("engine::players_seam", engine::players_seam::GUEST_CALLS),
    ("engine::game_seam::rounds", engine::game_seam::rounds::GUEST_CALLS),
    ("engine::game_seam::policy", engine::game_seam::policy::GUEST_CALLS),
    ("engine::frame_services::net_levels", engine::frame_services::net_levels::GUEST_CALLS),
    ("engine::tick_phases::screen_shake", engine::tick_phases::screen_shake::GUEST_CALLS),
    ("engine::frame_services::resource_cache", engine::frame_services::resource_cache::GUEST_CALLS),
    ("engine::tick_phases::physics_activity", engine::tick_phases::physics_activity::GUEST_CALLS),
    ("engine::tick_phases::sound_history", engine::tick_phases::sound_history::GUEST_CALLS),
    ("engine::tick_phases::recording_playback", engine::tick_phases::recording_playback::GUEST_CALLS),
    ("engine::tick_phases::object_walks", engine::tick_phases::object_walks::GUEST_CALLS),
    ("engine::tick_phases::cluster_visibility", engine::tick_phases::cluster_visibility::GUEST_CALLS),
    ("sim_bridge::unit_mouth", crate::unit_mouth::GUEST_CALLS),
];

/// What the driver replaces and calls (docs/recompiler/emit/lift-pruning.md): the
/// phases whose Rust body runs are replaced, with no hook at their entries
/// (`SYSTEMS` rows owned by Rust), and the guest functions the driver and
/// those bodies call stay in the lift. The object walks' entries are
/// among them: the object rows run the walks, and no hook answers the
/// entries.
fn declare_guest(b: &mut Builder) {
    use engine::sim_tick::{Owner, SYSTEMS};
    let name = |prefix: &str, phase: &str| -> &'static str { Box::leak(format!("{prefix}{phase}").into_boxed_str()) };
    for phase in SYSTEMS {
        // A row that is its own callee (the engine's update) keeps its
        // lifted body: the row's callout calls it.
        let own_callee = phase.callees().iter().any(|c| c.entry == phase.entry);
        if matches!(phase.owner(), Owner::Rust) && !own_callee {
            b.replaces_guest_at(phase.entry, name("tick_phase_", phase.name));
        }
    }
    // The update record's build and close are the envelope's
    // (`engine::envelope`): their guest bodies leave the lift. The apply's
    // entry is the edit point, implemented in `TickDriver::build`.
    b.replaces_guest_at(sim_tick::RECORD_BUILD, "tick_record_build");
    b.replaces_guest_at(sim_tick::RECORD_AFTER, "tick_record_close");
    // The session's due test, called by the frame's record run.
    b.calls_guest_at(RECORD_DUE, "record_update_due");
    // The frame's services are Rust too: their guest entries leave the lift.
    for &(entry, name) in engine::frame_services::PHASES {
        b.replaces_guest_at(entry, name);
    }
    for &(_, calls) in GUEST_CALL_LISTS {
        b.calls_guest_slice(calls);
    }
    // Other guest callers still use the first-person slot refresh.
    b.calls_guest_at(engine::players_phases::SLOT_REFRESH, "first_person_slot_refresh");
    // The pose is Rust under the finish (`players_phases::pose`); its
    // register-level port (`sim_physics::first_person`) still serves the
    // guest callers, so the entry stays in the lift.
    b.calls_guest_at(engine::players_phases::finish::POSE, "first_person_pose");
}

impl Feature for TickDriver {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The game tick, run from Rust").doc("docs/engine/sim-rewrite.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // The body's state is its future, parked while a phase runs; the
        // ledger is a counter of this process, not of the game.
        b.snapshot(SnapshotPolicy::Stateless);
        // The object rows' biped and creature post updates (`sim_object_update`).
        crate::sim_object_update::register_unit_posts();
        engine::tick_phases::object_walks::BATCH_READS.store(
            b.switches().implementation("sim.tick-walks", true),
            std::sync::atomic::Ordering::Relaxed,
        );
        sim_objects::table::SHARE_TREE_HEAD.store(b.switches().implementation("sim.tick-trees", false), std::sync::atomic::Ordering::Relaxed);
        sim_players::REUSE_VIEW_INPUTS.store(b.switches().implementation("sim.tick-views", false), std::sync::atomic::Ordering::Relaxed);
        GROUP_HAVOK.store(b.switches().implementation("sim.tick-havok", false), std::sync::atomic::Ordering::Relaxed);
        engine::tick_poses::NATIVE_RENDER_ONLY.store(b.switches().implementation("sim.tick-poses", true), std::sync::atomic::Ordering::Relaxed);
        crate::physics_store::WATCH_HEAP.store(b.switches().implementation("sim.tick-heap", true), std::sync::atomic::Ordering::Relaxed);
        let present = crate::present::mode(b.switches());
        let bodies = BODIES;
        let sound = Arc::clone(&crate::sim_sound::entries::SHARED);
        b.raw()
            .implement_tick(&points::GAME_TICK, "tick driver", move |cx, host| -> EntryFuture {
                Box::pin(run_hosted(cx, host, present, bodies, sound.clone()))
            })
            .replaces_guest();
        // The update record's apply is `sim_players::apply_input`, run by the
        // envelope (`engine::envelope`). The point stays where the film and
        // co-op hooks edit the record, so they wrap this return, as they
        // wrapped the retail body.
        b.raw()
            .implement_async(&points::SIM_UPDATE_APPLY, "update record edit point", |_cx| -> EntryFuture {
                Box::pin(async { Ok(guest_layout::entry::Ret::new(0, 4)) })
            })
            .replaces_guest();
        // The frame's own run of the record, outside the tick: its callers
        // reach the Rust envelope, not the pruned build and close.
        b.raw()
            .implement_async(&points::RECORD_UPDATE_IDLE, "record update outside the tick", |cx| -> EntryFuture {
                Box::pin(run_record_idle(cx))
            })
            .replaces_guest();
        declare_guest(b);
        b.raw()
            .observe_before(&points::PARTICLE_LOCATION_MOVE, AS_SEEN, |o| {
                let location = o.cpu.ebx;
                let _ = engine::particle_seen::as_seen(&mut *o.guest(), location);
            })
            .optional();
        Ok(())
    }
}

#[cfg(test)]
mod differential;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, Regs};
    use engine::sim_tick::{Owner, SYSTEMS};

    #[test]
    fn the_rust_bodies_always_run() {
        assert!(BODIES.rust);
        let rust: Vec<_> = SYSTEMS.iter().filter(|p| p.owner() == Owner::Rust).map(|p| p.name).collect();
        assert_eq!(
            rust,
            [
                "players_before",
                "input_random",
                "ai",
                "pool_walk_4f5724",
                "periodic_sound_walk",
                "game_engine",
                "stats_update",
                "script_scheduler",
                "cluster_visibility",
                "objects_before_physics",
                "havok_step",
                "objects_after_physics",
                "objects_final",
                "game_save_update",
                "effects",
                "lights",
                "post_game",
                "players_after",
                "state_4f55ec_update",
                "game_over_check",
                "script_globals_step",
                "game_save_policy",
                "time_clock_13c680",
                "first_person",
                "screen_shake_players",
                "hud",
                "countdown_requests",
            ]
        );
    }
    use guest_layout::memory::GuestMemory;
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;
    const TIME: u32 = 0x0052_0000;
    /// The tick clock, where `TICK_CLOCK` points.
    const CLOCK: u32 = 0x0052_0100;
    const RECORD: u32 = STACK - sim_tick::RECORD_SIZE;

    #[test]
    fn effects_publication_preserves_the_object_walks_reload_and_weapon_switch() {
        use engine::sim_tick::Seam;
        use sim_players::PlayersState;
        use sim_players::seats::first_person::block::SLOT_BASE;

        let mut g = guest(0);
        let mut world = sim_world::World::new(1);
        world.attach(Box::new(PlayersState::default())).unwrap();
        let effects = SYSTEMS.iter().find(|row| row.entry == sim_tick::EFFECTS).unwrap();
        let slot = g.u32(engine::players_phases::BLOCK).unwrap() + SLOT_BASE as u32;
        let old = 0xe001_0001;
        let new = 0xe002_0002;
        g.put_u32(slot + 4, old).put_u32(slot + 0x84, 0x0400_000c); // idle
        world.get_mut::<PlayersState>().capture_first_person(&g).unwrap();

        // Each notification updates guest memory after the last player
        // import. Exercise the first publication even with reuse off.
        for (weapon, clip) in [
            (old, 0x0c00_0064), // reload_empty
            (old, 0x0b00_0065), // reload_full
            (old, 0x0800_0025), // put_away
            (new, 0x0500_0024), // ready
        ] {
            g.put_u32(slot + 4, weapon).put_u32(slot + 0x84, clip);
            WorldSeam.enter(effects, RECORD, &mut world, &mut g).unwrap();
            let players = world.get::<PlayersState>();
            players.scatter_first_person(&mut g).unwrap();
            assert_eq!(g.u32(slot + 4).unwrap(), weapon);
            assert_eq!(g.u32(slot + 0x84).unwrap(), clip);
        }
    }

    pub(crate) fn guest(tick: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000).map(0x0051_0000, 0x1000).map(TIME, 0x1000);
        // The Havok memory system's globals: a tick reads the heap in at its exit (no heap: base 0).
        g.map(sim_havok::heap::GLOBALS & !0xfff, 0x1000);
        // The game store's seam reads its records at the tick's first row and
        // returns a fault: an engine, a timer table with no timers, the rest zero.
        let (game, timers) = (0x0063_4000, 0x0063_8000);
        g.map(game, 0x2000).map(timers, 0x1000).map(0x0045_d000, 0x1000).map(0x004e_3000, 0x5000);
        g.map(0x004f_5000, 0x1000).map(0x0054_7000, 0x1000);
        // The globals the game rows' imports read (every row of the game
        // store imports every record): their pages mapped, each pointer at a
        // zeroed block unless set below.
        let zero = 0x0066_0000;
        g.map(zero, 0x4000);
        // The objects and effects stores' globals (heap, pools): all null.
        g.map(0x004d_0000, 0x2_0000);
        for page in [
            0x0045_d000, 0x0045_e000, 0x0047_0000, 0x004c_f000, 0x004e_0000, 0x004e_6000, 0x004e_8000, 0x004e_9000,
            // The AI store's pointer globals (`sim_ai::guest::at`), all null.
            0x0046_8000, 0x0046_f000, 0x004f_9000, 0x0050_2000, 0x0050_4000,
            0x0051_0000, 0x0051_1000, 0x0051_e000, 0x0055_e000,
        ] {
            g.map(page, 0x1000);
        }
        for at in [
            engine::game_seam::check::PLAYERS,
            engine::game_seam::clock::BLOCK,
            engine::game_seam::clock::TABLE,
            engine::game_seam::save::WORLD,
        ] {
            g.put_u32(at, zero);
        }
        g.put_u32(engine::game_seam::engine::GAME, game);
        // The shared random stream's seed word, which the players row reads at its entry.
        g.put_u32(points::RANDOM_SEEDS.base, TIME + 0x200);
        g.put_u32(engine::game_seam::check::ENGINE, game).put_u32(engine::game_seam::timers::TABLE, timers);
        g.put_u32(points::GAME_TIME.base, TIME).put_u32(TIME + 8, tick).put_f32(TIME + 4, 0.25);
        g.put_u32(points::TICK_CLOCK.base, CLOCK).put_f32(CLOCK + 4, 1.0).put_u32(CLOCK + 0x14, 5);
        // The Havok heap's globals (`sim_havok::heap::GLOBALS`): all 0, no heap reserved.
        g.map(sim_havok::heap::GLOBALS & !0xfff, 0x1000);
        seats_globals(&mut g, zero);
        // The object rows walk an empty pool.
        engine::tick_phases::object_walks::test_idle(&mut g);
        g
    }

    /// The globals the seats' `World` rows read (first person, the screen shake, the HUD
    /// and the countdown requests run in Rust even in the lifted form): no
    /// hold, no countdown, every user mapped at 4 ticks a second with the
    /// fade scale 1, the HUD's gate off, no request pending and no unit for
    /// first person. `zero` is a
    /// zeroed block of at least `0x3000` bytes.
    fn seats_globals(g: &mut FakeGuest, zero: u32) {
        use engine::tick_phases::screen_shake as shake;
        g.map(shake::ROWS & !0xfff, 0x1000).map(engine::countdown_requests::FIRST & !0xfff, 0x1000);
        // The screen block (no hold: `0xffff`) and the effects' rows.
        let (block, rows) = (zero + 0x1000, zero + 0x2000);
        g.put_u32(shake::BLOCK, block).put_u16(block + 4, 0xffff).put_u32(shake::ROWS, rows);
        g.put_f32(shake::SCALE, 1.0).put_f32(shake::ONE, 1.0).put_u16(TIME + 2, 4);
        // The HUD's user states and the overlays' gate record.
        let hud = engine::players_phases::hud::STATES;
        g.put_u32(hud, zero + 0x400).put_u32(engine::players_phases::hud::OVERLAY_GATE, zero + 0x800);
        // First person: every user (mapped above, to player 0) holds the unit its
        // player holds, none (`-1`), with the selection it maps to: nothing is
        // refreshed and no slot is read.
        let (blocks, header, player) = (0x0070_0000, zero + 0x2a00, zero + 0x2c00);
        g.map(blocks, 0x9000);
        g.put_u32(engine::players_phases::BLOCK, blocks);
        for user in 0..4 {
            let at = blocks + user * engine::players_phases::USER_SIZE;
            g.put_u32(at + 4, u32::MAX);
        }
        // The players array the row's import reads must be a valid retail
        // datum array: 16 slots of 0x21c bytes, slot 0 live.
        let bitmap = zero + 0x2e40;
        g.put_u32(engine::players_phases::PLAYERS, header).put_u32(header + 0x44, player);
        g.put_u32(header + 0x20, 16).put_u32(header + 0x24, 0x21c).put_u32(header + 0x38, 1).put_u32(header + 0x3c, 1);
        g.put_u16(header + 0x40, 0x8002).put_u32(header + 0x48, bitmap).put_u32(bitmap, 1);
        g.put_u16(player, 0x8001);
        g.put_u32(player + engine::players_phases::UNIT, u32::MAX);
    }

    /// One tick over a fake guest with a fresh ledger. The record's before
    /// step sets the run flag to `flag`; the close sets it to `after`.
    fn tick_with(from: u32, flag: u8, after: u8) -> (entry::testing::Run, &'static Mutex<Ledger>) {
        let ledger: &'static Mutex<Ledger> = Box::leak(Box::new(Mutex::new(Ledger::new())));
        let f = move |cx: guest_layout::entry::Cx| -> EntryFuture { Box::pin(sim_tick::run_rows(cx, ledger, sim_tick::Present::Always, sim_tick::Bodies::NONE, &sim_tick::Rows::TESTS)) };
        let regs = Regs { esp: STACK, ..Default::default() };
        let callee = move |c: &guest_layout::entry::GuestCall, m: &mut dyn GuestMemory| {
            let at = RECORD + sim_tick::RUN_FLAG;
            if c.target == CLOSE {
                m.set_u8(at, after).unwrap();
            }
            Regs::default()
        };
        let mut g = guest(from);
        engine_two(&mut g);
        engine::envelope::test_run(&mut g, flag != 0);
        (entry::testing::run(&f, g, regs, callee), ledger)
    }

    /// The callouts of a tick over an empty world, in order: row 1's
    /// prologue and co-op walk. Row 18 calls nothing over no players.
    const PLAYERS_CALLOUTS: [u32; 2] =
        [engine::players_seam::calls::PROLOGUE.entry, engine::players_seam::calls::COOP_WALK.entry];

    /// The envelope's callouts before row 1 in a tick over the test guest
    /// (engine type 2): the gather's events, the local
    /// controls when the tick runs, and the edit point.
    fn open_callouts(runs: bool) -> Vec<u32> {
        use engine::envelope as e;
        let mut calls = vec![e::GATHER_EVENTS.entry];
        if runs {
            calls.push(e::GATHER_LOCAL.entry);
        }
        calls.push(e::EDIT.entry);
        calls
    }

    /// The engine of the test guests: type 2, whose close sends the update to
    /// each peer of kind 2: one, a view of that kind in the network block's
    /// peer table.
    pub(crate) fn engine_two(g: &mut FakeGuest) {
        const VIEW: u32 = engine::envelope::TEST_NETWORK + 0x400;
        engine::envelope::test_globals(g);
        g.put_u32(engine::envelope::TEST_NETWORK + 8, 2);
        g.put_u32(engine::envelope::TEST_NETWORK + 0x40, VIEW).put_u8(VIEW + 2, 2);
    }

    /// The tick's last guest call: the close's send to the one peer.
    const CLOSE: u32 = engine::envelope::CLOSE_SEND.entry;

    /// The HUD row's callouts in a tick over the test guest, after the last
    /// guest row: the two updates, then each of the four users' states (the
    /// overlays' gate is off).
    fn hud_callouts() -> Vec<u32> {
        use engine::players_phases::hud as h;
        vec![h::SHARED, h::MESSAGES, h::USER_STATE, h::USER_STATE, h::USER_STATE, h::USER_STATE]
    }

    /// The rows the lifted form calls in the guest: all but the `World` rows,
    /// and the one whose callee is its own entry (the engine's update).
    fn called() -> Vec<&'static sim_tick::System> {
        SYSTEMS.iter().filter(|p| !matches!(p.run, sim_tick::Run::World(_)) || own_callee(p)).collect()
    }

    fn own_callee(p: &sim_tick::System) -> bool {
        p.callees().iter().any(|c| c.entry == p.entry)
    }

    /// The deferred fire `fd910` and the collector `bf380`: the object rows'
    /// callouts over the empty pool (`object_walks::test_idle`).
    const WALK_CALLOUTS: [u32; 2] = [0x000f_d910, 0x000b_f380];

    /// The guest calls of the rows in table order: each guest-called row's
    /// entry, and the object rows' callouts over the empty pool (the post
    /// walk's deferred fire; the final walk's deferred fire and collector).
    fn phase_calls() -> Vec<u32> {
        use engine::tick_phases::object_walks::{FINALIZE, POST};
        let mut calls = Vec::new();
        for p in SYSTEMS {
            if !matches!(p.run, sim_tick::Run::World(_)) || own_callee(p) {
                calls.push(p.entry);
            }
            match p.entry {
                POST => calls.push(WALK_CALLOUTS[0]),
                FINALIZE => calls.extend(WALK_CALLOUTS),
                _ => {}
            }
        }
        calls
    }

    fn tick(from: u32) -> (entry::testing::Run, &'static Mutex<Ledger>) {
        tick_with(from, 1, 1)
    }

    #[test]
    fn ledger_counts_guest_phases() {
        let (run, ledger) = tick(5);
        assert_eq!(run.result, Ok(hooks::Ret::new(0, 0)));
        let targets: Vec<u32> = run.calls.iter().map(|c| c.target).collect();
        let mut want = vec![sim_tick::CONTROL_WORD_FN];
        want.extend(open_callouts(true));
        // Row 1 is a `World` row: over an empty world its system calls the
        // prologue and the co-op walk, as callouts, before the first guest row.
        want.extend(PLAYERS_CALLOUTS);
        want.extend(phase_calls());
        // The seats' `World` rows come after the last guest row (the game
        // save's update); first person calls nothing with no mapped user, and
        // the HUD's four callees are its callouts.
        assert_eq!(called().last().map(|p| p.name), Some("game_save_update"));
        want.extend(hud_callouts());
        want.push(CLOSE);
        assert_eq!(targets, want);
        // `sim_tick::run` is the lifted form: every phase but a `World` row
        // (which has no guest body to call) a guest call.
        let l = ledger.lock().unwrap();
        for (i, p) in SYSTEMS.iter().enumerate() {
            assert_eq!(l.calls(i), u32::from(!matches!(p.run, sim_tick::Run::World(_))), "{}", p.name);
        }
        assert_eq!((l.ticks(), l.tick()), (1, 6));
        // The phases' times are spans inside the tick: they sum to at most
        // the tick's, in the total and in the last tick.
        let sum: u64 = (0..SYSTEMS.len()).map(|i| l.phase_ns(i)).sum();
        let last: u64 = (0..SYSTEMS.len()).map(|i| l.phase_last_ns(i)).sum();
        assert!(sum <= l.tick_ns() && last <= l.tick_last_ns(), "{sum} {last} {}", l.tick_ns());
        assert_eq!((sum, l.tick_ns()), (last, l.tick_last_ns()), "one tick: total is last");
        assert_eq!(l.loops(), 0, "one entry has no span yet");
        assert_eq!(run.guest.u32(TIME + 8), Ok(6), "the tick count moved by one");
        // The record sits below the entry stack and the body's calls below it.
        // The gather's change and run gate are Rust; its events come first.
        assert_eq!(run.calls[1].target, engine::envelope::GATHER_EVENTS.entry);
        // A callout keeps the row's scratch below the record as well.
        for c in &run.calls {
            let callout = PLAYERS_CALLOUTS.contains(&c.target);
            let hud = hud_callouts().contains(&c.target);
            let walk = WALK_CALLOUTS.contains(&c.target);
            // The HUD keeps the saved `esi` (a 4 byte frame) under its return
            // address; its reserve covers the frame rounded up to 16, as scratch does.
            let reserve = if callout {
                sim_tick::GUEST_RESERVE + 0x200
            } else if hud {
                sim_tick::below(4)
            } else if walk {
                // The object walks' frame word under the tick's reserve.
                sim_tick::GUEST_RESERVE + 4
            } else {
                sim_tick::GUEST_RESERVE
            };
            assert_eq!(c.reserve, reserve, "{:#x}", c.target);
        }
        // The control word's mask is retail's.
        assert_eq!(run.calls[0].args, [sim_tick::CONTROL_WORD_NEW, 0x000f_ffff]);
        // The prologue takes the record in ECX; the guest rows EBX.
        let opened = 1 + open_callouts(true).len();
        let prologue = &run.calls[opened];
        assert_eq!((prologue.target, prologue.ecx), (PLAYERS_CALLOUTS[0], Some(RECORD)));
        let phases = &run.calls[opened + PLAYERS_CALLOUTS.len()..][..phase_calls().len()];
        for c in phases {
            assert_eq!((c.args.len(), c.ecx, c.ebx), (0, None, Some(RECORD)), "{:#x}", c.target);
        }
        // The clock step: the counter fell by one, the clock gained 0.25.
        assert_eq!(run.guest.u32(CLOCK + 0x14), Ok(4));
        assert_eq!(run.guest.f32(CLOCK + 4), Ok(1.25));
    }

    /// A clear run flag skips the phases and the clock; the close still runs
    /// and the tick does not move.
    #[test]
    fn a_clear_run_flag_skips_the_phases() {
        let (run, ledger) = tick_with(5, 0, 0);
        let targets: Vec<u32> = run.calls.iter().map(|c| c.target).collect();
        let mut want = vec![sim_tick::CONTROL_WORD_FN];
        want.extend(open_callouts(false));
        want.push(CLOSE);
        assert_eq!(targets, want);
        assert_eq!(run.guest.u32(TIME + 8), Ok(5));
        assert_eq!((run.guest.u32(CLOCK + 0x14), run.guest.f32(CLOCK + 4)), (Ok(5), Ok(1.0)));
        assert_eq!(ledger.lock().unwrap().tick(), 5);
    }

    /// A close that clears the flag leaves the tick where it was, though the
    /// phases and the clock ran.
    #[test]
    fn a_close_that_clears_the_flag_holds_the_tick() {
        let (run, _) = tick_with(5, 1, 0);
        let opened = 1 + open_callouts(true).len();
        assert_eq!(run.calls.len(), opened + PLAYERS_CALLOUTS.len() + phase_calls().len() + hud_callouts().len() + 1);
        assert_eq!(run.guest.u32(TIME + 8), Ok(5));
        assert_eq!(run.guest.u32(CLOCK + 0x14), Ok(4));
    }

    /// After the record's close, the tick builds the node matrices of each
    /// object still carrying a dirty pose (`engine::tick_poses`): one
    /// `0x000bd090` call per object, in index order, and none for a clean
    /// or held one.
    #[test]
    fn the_tick_ends_with_the_dirty_poses_built() {
        use engine::tick_poses::{BODY_FLAGS, DIRTY, HOLD, PARENT};
        let (pool, slots) = (0x0060_0000, 0x0060_1000);
        let mut g = guest(5);
        // A retail datum array: three 12-byte headers, all three bits set.
        let bitmap = 0x0060_2000;
        g.put_u32(points::OBJECTS.base, pool).put_u32(pool + 0x20, 3).put_u32(pool + 0x24, 12);
        g.put_u32(pool + 0x38, 3).put_u32(pool + 0x44, slots).put_u32(pool + 0x48, bitmap).put_u32(bitmap, 0b111);
        g.put_u16(pool + 0x40, 0x8001);
        for (i, flags) in [DIRTY, DIRTY | HOLD, DIRTY].into_iter().enumerate() {
            let (slot, body) = (slots + 12 * i as u32, 0x0061_0000 + 0x100 * i as u32);
            g.put_u16(slot, 7).put_u32(slot + 8, body);
            g.put_u32(body + BODY_FLAGS, flags).put_u32(body + PARENT, u32::MAX);
        }
        engine_two(&mut g);
        engine::envelope::test_run(&mut g, true);
        let callee = |c: &guest_layout::entry::GuestCall, m: &mut dyn GuestMemory| {
            let at = RECORD + sim_tick::RUN_FLAG;
            match c.target {
                CLOSE => m.set_u8(at, 1).unwrap(),
                t if t == points::OBJECT_NODE_MATRICES.base => {
                    let flags = 0x0061_0000 + 0x100 * (c.args[0] & 0xffff) + BODY_FLAGS;
                    let v = m.u32(flags).unwrap();
                    m.set_u32(flags, v & !DIRTY).unwrap();
                }
                _ => {}
            }
            Regs::default()
        };
        let table = Arc::new(Mutex::new(crate::sim_sound::entries::Table::guest()));
        let f = move |cx: guest_layout::entry::Cx| -> EntryFuture {
            Box::pin(run(cx, sim_tick::Present::Always, sim_tick::Bodies::NONE, Arc::clone(&table)))
        };
        let r = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, callee);
        assert_eq!(r.result, Ok(hooks::Ret::new(0, 0)));
        let after = r.calls.iter().position(|c| c.target == CLOSE).unwrap();
        let tail: Vec<_> = r.calls[after + 1..].iter().map(|c| (c.target, c.args.clone())).collect();
        let bd090 = points::OBJECT_NODE_MATRICES.base;
        assert_eq!(tail, [(bd090, vec![7 << 16]), (bd090, vec![7 << 16 | 2])]);
        assert_eq!(engine::tick_poses::plan(&r.guest), Some(vec![]));
    }

    /// The tick-end build runs in the objects store's seam: a pose the
    /// table holds dirty reaches the arena before the build, and the table
    /// (what the render reads, `render_bridge::sim_view`) reads back the
    /// cleared bit 30 after it.
    #[test]
    fn the_tick_end_build_leaves_the_table_level_with_the_arena() {
        use engine::tick_poses::{BODY_FLAGS, DIRTY, PARENT};
        let (pool, slots, bitmap, body) = (0x0060_0000, 0x0060_1000, 0x0060_2000, 0x0061_0000);
        let mut g = guest(5);
        g.put_u32(points::OBJECTS.base, pool).put_u32(pool + 0x20, 1).put_u32(pool + 0x24, 12);
        g.put_u32(pool + 0x38, 1).put_u32(pool + 0x44, slots).put_u32(pool + 0x48, bitmap).put_u32(bitmap, 1);
        g.put_u16(pool + 0x40, 0x8001);
        g.put_u16(slots, 7).put_u16(slots + 6, 0x20).put_u32(slots + 8, body);
        g.put_u32(body + BODY_FLAGS, 0).put_u32(body + PARENT, u32::MAX);
        let handle = 7 << 16;
        let flags_of = |t: &sim_objects::ObjectTable| {
            let r = t.by_raw(handle).expect("the object");
            u32::from_le_bytes(r.body[BODY_FLAGS as usize..][..4].try_into().unwrap())
        };
        let mut table = sim_objects::ObjectTable::import(&g as &dyn GuestMemory).unwrap().expect("a pool");
        // A Rust writer dirtied the pose in the table, not yet in the arena.
        let record = table.get_mut(sim_world::Handle::from_raw(handle)).expect("the object");
        record.body[BODY_FLAGS as usize..][..4].copy_from_slice(&DIRTY.to_le_bytes());
        let table = Arc::new(Mutex::new(table));
        let t = Arc::clone(&table);
        let f = move |cx: guest_layout::entry::Cx| -> EntryFuture {
            let t = Arc::clone(&t);
            Box::pin(async move {
                let built = build_poses(&cx, &t).await?;
                Ok(guest_layout::entry::Ret::new(built as u32, 0))
            })
        };
        let callee = |c: &guest_layout::entry::GuestCall, m: &mut dyn GuestMemory| {
            assert_eq!((c.target, c.args.as_slice()), (points::OBJECT_NODE_MATRICES.base, &[handle][..]));
            let v = m.u32(body + BODY_FLAGS).unwrap();
            assert_eq!(v & DIRTY, DIRTY, "the table's dirty pose reached the arena before the build");
            m.set_u32(body + BODY_FLAGS, v & !DIRTY).unwrap();
            Regs::default()
        };
        let r = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, callee);
        assert_eq!(r.result, Ok(hooks::Ret::new(1, 0)));
        let table = table.lock().unwrap();
        assert_eq!(flags_of(&table) & DIRTY, 0, "the table reads the build's cleared bit back");
        assert!(!table.is_dirty());
    }

    /// Guest code between ticks set bit 30 in the arena after the tick
    /// end's build, and the frame's import took it into the table (Cairo's
    /// opening). The frame's build clears it before the render reads the
    /// table, so the object draws, and the census counts the build.
    #[test]
    fn the_frame_builds_a_pose_dirtied_between_ticks() {
        use engine::tick_poses::{BODY_FLAGS, DIRTY, HOLD, PARENT};
        let (pool, slots, bitmap) = (0x0060_0000, 0x0060_1000, 0x0060_2000);
        let mut g = guest(5);
        g.put_u32(points::OBJECTS.base, pool).put_u32(pool + 0x20, 3).put_u32(pool + 0x24, 12);
        g.put_u32(pool + 0x38, 3).put_u32(pool + 0x44, slots).put_u32(pool + 0x48, bitmap).put_u32(bitmap, 0b111);
        g.put_u16(pool + 0x40, 0x8001);
        // Clean, dirtied between ticks, held.
        for (i, flags) in [0, DIRTY, DIRTY | HOLD].into_iter().enumerate() {
            let (slot, body) = (slots + 12 * i as u32, 0x0061_0000 + 0x100 * i as u32);
            g.put_u16(slot, 7).put_u16(slot + 6, 0x20).put_u32(slot + 8, body);
            g.put_u32(body + BODY_FLAGS, flags).put_u32(body + PARENT, u32::MAX);
        }
        let dirtied = 7 << 16 | 1;
        // The frame's import: the table is the arena, bit 30 and all.
        let table = sim_objects::ObjectTable::import(&g as &dyn GuestMemory).unwrap().expect("a pool");
        let flags_of = |t: &sim_objects::ObjectTable, raw: u32| {
            let r = t.by_raw(raw).expect("the object");
            u32::from_le_bytes(r.body[BODY_FLAGS as usize..][..4].try_into().unwrap())
        };
        assert_eq!(flags_of(&table, dirtied), DIRTY, "the render would refuse it");
        let table = Arc::new(Mutex::new(table));
        let t = Arc::clone(&table);
        let f = move |cx: guest_layout::entry::Cx| -> EntryFuture {
            let t = Arc::clone(&t);
            Box::pin(async move {
                let built = build_frame_poses(&cx, &t).await?;
                Ok(guest_layout::entry::Ret::new(built as u32, 0))
            })
        };
        let callee = |c: &guest_layout::entry::GuestCall, m: &mut dyn GuestMemory| {
            assert_eq!((c.target, c.args.as_slice()), (points::OBJECT_NODE_MATRICES.base, &[dirtied][..]));
            let flags = 0x0061_0000 + 0x100 * (c.args[0] & 0xffff) + BODY_FLAGS;
            let v = m.u32(flags).unwrap();
            m.set_u32(flags, v & !DIRTY).unwrap();
            Regs::default()
        };
        let before = engine::render_census::snapshot().frame_pose_builds;
        let r = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, callee);
        assert_eq!(r.result, Ok(hooks::Ret::new(1, 0)), "one build: the clean and the held object are left");
        assert!(engine::render_census::snapshot().frame_pose_builds > before);
        let table = table.lock().unwrap();
        assert_eq!(flags_of(&table, dirtied) & DIRTY, 0, "the render reads the built pose");
        assert_eq!(flags_of(&table, 7 << 16 | 2), DIRTY | HOLD, "a held pose stays as it was");
    }

    /// The tick steps the sound phase after the 29 and
    /// once per tick number: a tick whose close held the count does not
    /// step it again.
    #[test]
    fn the_sound_phase_runs_after_the_phases_once_per_tick_number() {
        use crate::sim_sound::entries::{Table, lock};
        let table = Arc::new(Mutex::new(Table::guest()));
        let regs = Regs { esp: STACK, ..Default::default() };
        let mut g = guest(5);
        g.map(0x004e_0000, 0x1_0000).put_u32(points::RANDOM_SEEDS.base, TIME + 0x200);
        engine_two(&mut g);
        engine::envelope::test_run(&mut g, true);
        let callee = |c: &guest_layout::entry::GuestCall, m: &mut dyn GuestMemory| {
            let at = RECORD + sim_tick::RUN_FLAG;
            if c.target == CLOSE {
                m.set_u8(at, 0).unwrap();
            }
            Regs::default()
        };
        for _ in 0..2 {
            let t = Arc::clone(&table);
            let f = move |cx: guest_layout::entry::Cx| -> EntryFuture {
                Box::pin(run(cx, sim_tick::Present::Always, sim_tick::Bodies::NONE, Arc::clone(&t)))
            };
            let r = entry::testing::run(&f, g.clone(), regs, callee);
            assert_eq!(r.result, Ok(hooks::Ret::new(0, 0)));
            assert_eq!(r.calls.last().map(|c| c.target), Some(CLOSE), "the phase makes no guest call");
        }
        assert_eq!(lock(&table).ledger.phase_runs, 1, "tick 5 twice steps once");
    }

    /// The ledger's phase table is at or under `tick-ledger.toml` for
    /// every map kind: the ratchet only falls.
    #[test]
    fn ledger_ratchet_does_not_grow() {
        let text = include_str!("../tick-ledger.toml");
        let mut in_table = false;
        let mut kinds = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if line.starts_with('[') {
                in_table = line == "[guest_phases]";
            } else if in_table {
                let (kind, n) = line.split_once('=').expect("kind = number");
                kinds.push((kind.trim().to_owned(), n.trim().parse::<usize>().expect("a count")));
            }
        }
        assert_eq!(
            kinds.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            ["menu", "multiplayer", "campaign"]
        );
        for (kind, allowed) in kinds {
            assert!(
                sim_tick::guest_phases() <= allowed,
                "{kind}: {} guest phases are called, tick-ledger.toml allows {allowed}",
                sim_tick::guest_phases()
            );
        }
    }

    /// What the driver told the seam, in order: `true` before a row, `false` after.
    struct Recorder(Mutex<Vec<(bool, &'static str)>>);

    impl sim_tick::Seam for Recorder {
        fn before(&self, row: &sim_tick::System, _: &mut dyn GuestMemory) -> Result<(), guest_layout::memory::MemFault> {
            self.0.lock().unwrap().push((true, row.name));
            Ok(())
        }
        fn after(&self, row: &sim_tick::System, _: &mut dyn GuestMemory) -> Result<(), guest_layout::memory::MemFault> {
            self.0.lock().unwrap().push((false, row.name));
            Ok(())
        }
    }

    static RECORDER: Recorder = Recorder(Mutex::new(Vec::new()));
    static RECORDED: sim_tick::Rows<'static> = sim_tick::Rows { rate_hz: 4, after: &|_| None, seam: &RECORDER, world: Some(&sim_tick::GameWorld) };

    /// Every `Port` and `Guest` row of a tick gets its seam, before and
    /// after, in table order, and every row names the stores its seam
    /// imports.
    #[test]
    fn every_port_and_guest_row_has_a_seam() {
        let ledger: &'static Mutex<Ledger> = Box::leak(Box::new(Mutex::new(Ledger::new())));
        let f = move |cx: guest_layout::entry::Cx| -> EntryFuture {
            Box::pin(sim_tick::run_rows(cx, ledger, sim_tick::Present::Always, sim_tick::Bodies::NONE, &RECORDED))
        };
        let regs = Regs { esp: STACK, ..Default::default() };
        let callee = |_c: &guest_layout::entry::GuestCall, _: &mut dyn GuestMemory| {
            Regs::default()
        };
        let mut g = guest(1);
        engine_two(&mut g);
        engine::envelope::test_run(&mut g, true);
        let r = entry::testing::run(&f, g, regs, callee);
        assert_eq!(r.result, Ok(hooks::Ret::new(0, 0)));
        let log = std::mem::take(&mut *RECORDER.0.lock().unwrap());
        // A `World` row has no seam of its own; its callouts do. The envelope
        // opens with the record's gather and edit point and closes with its close;
        // row 1 over an empty world calls the prologue and the co-op walk, and the
        // recorder sees each as a row, before and after. The engine's update
        // is a `World` row whose callee is the lifted function of its own
        // entry: its callout is seamed under that name. The object rows are
        // `World` rows bracketed by the row's own seam (`Seam::bracket_before`,
        // whose default is `before`); their callouts have none.
        let bracketed = |row: &sim_tick::System| engine::tick_phases::object_walks::is_row(row.entry);
        let expected: Vec<_> = SYSTEMS
            .iter()
            .filter(|row| row.is_seam() || own_callee(row) || bracketed(row))
            .flat_map(|row| [(true, row.name), (false, row.name)])
            .collect();
        let callouts = [
            (true, "record_gather_events"),
            (false, "record_gather_events"),
            (true, "record_gather_local"),
            (false, "record_gather_local"),
            (true, "record_edit"),
            (false, "record_edit"),
            (true, "prologue"),
            (false, "prologue"),
            (true, "coop_walk"),
            (false, "coop_walk"),
        ];
        // The HUD, a `World` row after the last guest row, calls its four
        // callees: the two updates and each user's state.
        let hud = ["hud_shared", "hud_messages", "hud_user_state", "hud_user_state", "hud_user_state", "hud_user_state"]
            .into_iter()
            .flat_map(|name| [(true, name), (false, name)]);
        let close = [(true, "record_close_send"), (false, "record_close_send")];
        assert_eq!(
            log,
            callouts.into_iter().chain(expected.iter().copied()).chain(hud).chain(close).collect::<Vec<_>>()
        );
        assert_eq!(expected.len(), 2 * (called().len() + 3));
        for row in SYSTEMS {
            // The sound history is its own typed store, imported and scattered by
            // its phase: the row writes no store a seam would copy back.
            if row.name == "periodic_sound_walk" {
                continue;
            }
            assert!(!row.writes.is_empty(), "{}: a seam imports what the row writes", row.name);
        }
    }

    /// The seam counts per store are at or under `seam-ledger.toml`: the
    /// ratchet only falls.
    #[test]
    fn seam_ratchet_does_not_grow() {
        use sim_tick::Run;
        use sim_world::StoreId;
        let mut table = "";
        let mut allowed = std::collections::BTreeMap::new();
        let text = include_str!("../seam-ledger.toml");
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                table = name;
            } else {
                let (store, n) = line.split_once('=').expect("store = number");
                let n = n.trim().parse::<usize>().expect("a count");
                allowed.insert((table.to_owned(), store.trim().to_owned()), n);
            }
        }
        assert_eq!(allowed.len(), 3 * StoreId::ALL.len(), "every store has a line in all three tables");
        // What the tables count now, per (table, store).
        let mut counted = std::collections::BTreeMap::new();
        for store in StoreId::ALL {
            let n = sim_tick::callout_rows(SYSTEMS, store) + sim_tick::callout_rows(sim_tick::ENVELOPE_TABLE, store);
            counted.insert(("callout_rows".to_owned(), store.name().to_owned()), n);
        }
        let port = |r: &Run| matches!(r, Run::Port(_));
        let guest = |r: &Run| matches!(r, Run::Guest);
        for store in StoreId::ALL {
            for (table, is_kind) in [("port_rows", &port as &dyn Fn(&Run) -> bool), ("guest_rows", &guest)] {
                let n = SYSTEMS.iter().filter(|row| is_kind(&row.run) && row.seam_before().contains(store)).count();
                counted.insert((table.to_owned(), store.name().to_owned()), n);
            }
        }
        // SEAM_LEDGER_BLESS=1 lowers each line to its count (never raises
        // one), so a merge settles at the measured numbers
        // (scripts/agenthooks/ledger.go).
        if std::env::var_os("SEAM_LEDGER_BLESS").is_some() {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("seam-ledger.toml");
            let mut table = String::new();
            let blessed: Vec<String> = text.lines().map(|raw| {
                let line = raw.trim();
                if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                    table = name.to_owned();
                } else if !line.is_empty() && !line.starts_with('#')
                    && let Some((store, _)) = line.split_once('=')
                {
                    let key = (table.clone(), store.trim().to_owned());
                    if let (Some(&n), Some(&cap)) = (counted.get(&key), allowed.get(&key))
                        && n < cap
                    {
                        return format!("{} = {n}", key.1);
                    }
                }
                raw.to_owned()
            }).collect();
            std::fs::write(&path, blessed.join("\n") + "\n").expect("write seam-ledger.toml");
        }
        for ((table, name), n) in &counted {
            let line = allowed.get(&(table.clone(), name.clone()));
            let line = line.unwrap_or_else(|| panic!("seam-ledger.toml has no {table} line for {name}"));
            assert!(n <= line, "{table}.{name}: {n} seam it, seam-ledger.toml allows {line}");
        }
    }

    #[test]
    fn ai_guest_systems_stay_within_ledger() {
        use engine::ai_update::{GUEST_CALLS, SYSTEMS, TEARDOWN};
        let allowed: usize = include_str!("../tick-ledger.toml").lines()
            .find_map(|line| line.strip_prefix("guest_systems = "))
            .expect("AI system budget").parse().expect("system count");
        let calls = SYSTEMS.into_iter().chain([TEARDOWN])
            .filter(|entry| GUEST_CALLS.contains(entry)).count();
        assert!(calls <= allowed, "{calls} direct AI systems exceed {allowed}");
    }

    #[test]
    fn every_particle_location_moves_as_if_seen() {
        let mut r = hooks::Registry::new(hooks::Switches::parse("").unwrap());
        r.add(&TickDriver).unwrap();
        let text = r.build(&hooks::Base).unwrap().text();
        assert!(
            text.contains(&format!("0x00248750 PARTICLE_LOCATION_MOVE: observe_before [sim-tick:{AS_SEEN}]")),
            "{text}"
        );
    }

    /// Every row kind sits in its place around the driver: the observers and
    /// `before` rows at the start, the `after` rows and observers at the end.
    #[test]
    fn existing_tick_rows_keep_their_places() {
        let hooked = hooks::from_fn("tick-hooks", |b: &mut Builder| {
            b.tick().observe_before("obs-before", |_| {});
            b.tick().before("before", |_| Ok(hooks::TickFlow::Continue));
            b.tick().after("after", |_| Ok(()));
            b.tick().observe_after("obs-after", |_| {});
            b.tick().observe_after("mid", |_| {}).after_row("hud");
            Ok(())
        });
        let mut r = hooks::Registry::new(hooks::Switches::parse("").unwrap());
        r.add(&hooked).unwrap();
        r.add(&TickDriver).unwrap();
        let plan = r.build(&hooks::Base).unwrap();
        let text = plan.text();
        assert!(
            text.contains(
                "0x00137fe0 GAME_TICK: implement sim-tick:tick driver\n"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "tick start: observe_before [tick-hooks:obs-before] -> before [tick-hooks:before]\n\
                 tick after hud: observe_after [tick-hooks:mid]\n\
                 tick end: after [tick-hooks:after] -> observe_after [tick-hooks:obs-after]\n"
            ),
            "{text}"
        );
    }
}
