//! The game tick `0x00137fe0` from Rust (docs/engine/sim-rewrite.md, "The
//! tick driver"): the x87 control word, the simulation update record, the
//! phases in retail order, the record's close, and the tick count. Each
//! phase is owned by the guest or by Rust ([`Owner`]); the [`Ledger`] counts
//! the guest phases the driver still calls, and `tick-ledger.toml` in
//! `sim-bridge` holds the number that may only fall.
//!
//! Pure data and one async body over [`Cx`]: the installer is
//! `sim_bridge::tick`, the differential proof is
//! `tests/sim_tick_differential.rs`.

use std::sync::Mutex;
// The host clock: std's `Instant` natively, the page's on wasm32.
use timeline::host_clock::Instant;

use std::future::Future;
use std::pin::Pin;

use guest_layout::entry::{Cx, EntryError, EntryResult, GuestCall, Regs, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_world::StoreId as S;
use sim_world::{Access, StoreId, StoreSet, Tick, World};

/// Who runs a phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The lifted original, called with a guest call.
    Guest,
    /// A Rust body in this driver.
    Rust,
}

/// How a phase is called. Retail sets the registers once for the run, so
/// every phase after the first sees `EBX` = record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Phase 1 (`0x14d3a0`): the record as stack argument 0 (`ret 4`) and
    /// `ECX` = record.
    StackRecordEcx,
    /// Phases 2-29: no stack argument, `EBX` = record (`0x138db0` reads it).
    EbxRecord,
}

/// Who runs a row's body, as the design's `Run` (docs/engine/sim-world/sim-world-design.md,
/// "The schedule"). A `Port` or `Guest` row is a seam: guest memory must
/// agree with the world before it runs and the world must read what it
/// wrote after.
#[derive(Clone, Copy, Debug)]
pub enum Run {
    /// Rust over typed stores. It touches no guest memory itself and has no
    /// row seam; a guest function it still needs is a counted callout
    /// ([`Callouts`], docs/engine/sim-world/sim-world.md, "World rows and callouts").
    /// The object walks (rows 10, 12 and 13) are the exception: their kernels
    /// read and write guest memory, so the driver brackets each with the
    /// row's own seam ([`Seam::bracket_before`]).
    World(WorldRow),
    /// Rust that still addresses guest memory: a seam.
    Port,
    /// The lifted body: a seam. The row's [`Form`] says how it is called.
    Guest,
}

/// The future of a `World` row's body.
pub type RowFuture<'a> = Pin<Box<dyn Future<Output = Result<(), EntryError>> + Send + 'a>>;

/// A `World` row's body: the borrow its declared sets gate, the tick, and
/// the handle for its callouts.
pub type WorldBody = for<'a> fn(&'a mut Access<'_>, &'a Tick, &'a Callouts<'a>) -> RowFuture<'a>;

/// A `World` row: its body and the guest functions it may call.
#[derive(Clone, Copy, Debug)]
pub struct WorldRow {
    pub body: WorldBody,
    /// The callees the body may call, each with its own store sets. A
    /// callee's sets lie inside the row's `reads` and `writes`.
    pub callees: &'static [Callee],
}

/// A guest function a `World` row calls until a later slice ports it: one
/// function, with the stores it reads and the stores it writes. The seam
/// around the call scatters the dirty slots of `reads` and `writes` before
/// it and imports `writes` after it.
#[derive(Clone, Copy, Debug)]
pub struct Callee {
    pub entry: u32,
    pub name: &'static str,
    pub reads: StoreSet,
    pub writes: StoreSet,
}

impl Callee {
    /// The row-shaped record the [`Seam`] takes: a callee is seamed as a
    /// `Guest` row with its own sets.
    const fn as_row(&self) -> System {
        System {
            entry: self.entry,
            name: self.name,
            reads: self.reads,
            writes: self.writes,
            run: Run::Guest,
            form: Form::EbxRecord,
        }
    }
}

/// What a callout was called with, kept until its time is known: the target,
/// the registers it set and its first four stack arguments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallArgs {
    pub target: u32,
    pub regs: [Option<u32>; 6],
    pub stack: [Option<u32>; 4],
}

impl CallArgs {
    pub fn of(c: &GuestCall) -> Self {
        let mut stack = [None; 4];
        for (s, a) in stack.iter_mut().zip(&c.args) {
            *s = Some(*a);
        }
        CallArgs { target: c.target, regs: [c.eax, c.ecx, c.edx, c.ebx, c.esi, c.edi], stack }
    }
}

/// A slow callout's description for `profile.capture`'s spikes
/// (docs/extensions/agent/agent-api-render.md, "`profile`: where a frame goes"):
/// the target, the registers set and the first stack arguments, then what the
/// callee's kind names. An AI callee (`ai_*`) names its actor (`eax`, the
/// actor update's callees' argument). A Havok agent's collide
/// (`havok_agent_collide`, the bodies its first two arguments) names the
/// agent and its table, and each body's collidable, entity and Halo object
/// (the entity's component record's object, as `0x1c3f30` reads it).
/// A read that faults leaves its field out.
pub fn slow_args(name: &str, c: &CallArgs, m: &dyn GuestMemory) -> Vec<(&'static str, u32)> {
    const REGS: [&str; 6] = ["eax", "ecx", "edx", "ebx", "esi", "edi"];
    const STACK: [&str; 4] = ["arg0", "arg1", "arg2", "arg3"];
    const A: [&str; 3] = ["body_a", "entity_a", "object_a"];
    const B: [&str; 3] = ["body_b", "entity_b", "object_b"];
    let mut v = vec![("target", c.target)];
    v.extend(REGS.iter().zip(c.regs).filter_map(|(n, r)| r.map(|r| (*n, r))));
    v.extend(STACK.iter().zip(c.stack).filter_map(|(n, r)| r.map(|r| (*n, r))));
    let body = |v: &mut Vec<(&'static str, u32)>, coll: u32, names: [&'static str; 3]| {
        // A child shape points back to its parent. Only the root
        // collidable is embedded at +0xc in the entity.
        v.push((names[0], coll));
        let mut root = coll;
        for depth in 0..=64 {
            let Ok(parent) = m.u32(root.wrapping_add(0xc)) else { return };
            if parent == 0 {
                break;
            }
            // A diagnostic read of corrupt data must terminate.
            if depth == 64 {
                return;
            }
            root = parent;
        }
        let entity = root.wrapping_sub(0xc);
        v.push((names[1], entity));
        if let Some(object) = crate::havok_evict::entity_object(m, entity) {
            v.push((names[2], object));
        }
    };
    let agent = |v: &mut Vec<(&'static str, u32)>, agent: u32| {
        v.push(("agent", agent));
        if let Ok(vt) = m.u32(agent) {
            v.push(("agent_vt", vt));
        }
    };
    if name.starts_with("ai_") {
        if let Some(actor) = c.regs[0] {
            v.push(("actor", actor));
        }
    } else if name == "havok_agent_collide" {
        if let Some(at) = c.regs[1] {
            agent(&mut v, at);
        }
        if let (Some(a), Some(b)) = (c.stack[0], c.stack[1]) {
            body(&mut v, a, A);
            body(&mut v, b, B);
        }
    }
    v
}

/// What a `World` row's body calls the guest through. Each [`call`](Self::call)
/// scatters the callee's dirty slots, makes the call, imports the callee's
/// writes and counts it in the [`Ledger`] under the row.
pub struct Callouts<'a> {
    cx: &'a Cx,
    seam: &'a dyn Seam,
    row: &'a System,
    callees: &'static [Callee],
    index: usize,
    ledger: &'a Mutex<Ledger>,
    // The Havok shell reads and writes the arena directly between calls.
    grouped: bool,
}

impl Callouts<'_> {
    /// The tick record's address (`EBX` in every phase after the first): the
    /// record sits `RECORD_SIZE` below the entry stack ([`GUEST_RESERVE`]
    /// keeps every call clear of it).
    pub fn record(&self) -> u32 {
        self.cx.entry().esp.wrapping_sub(RECORD_SIZE)
    }

    /// The stack pointer at the row's entry (`record` is `RECORD_SIZE`
    /// above it): a body that keeps its out-pointers on the guest stack
    /// below the reserve of its calls addresses them from it.
    pub fn entry_esp(&self) -> u32 {
        self.cx.entry().esp
    }

    /// The row's memory handle, for a reader that takes the memory itself, outside any closure
    /// here: the AI's in-place slots load through it (`sim_ai::guest::reading`).
    pub fn memory(&self) -> Cx {
        self.cx.clone()
    }

    /// A read of guest memory the World does not hold: the state a callee's
    /// registers name (a tag's data, a record the render step owns). The
    /// row's declared callees are still the only way it writes the guest.
    pub fn guest_read<R>(&self, f: impl FnOnce(&dyn guest_layout::memory::GuestMemory) -> R) -> R {
        self.cx.read(f)
    }

    /// A guest call to `callee` with the tick's stack room ([`GUEST_RESERVE`])
    /// reserved; the body sets its registers and passes it to
    /// [`call`](Self::call).
    pub fn guest_call(&self, callee: &Callee) -> GuestCall {
        GuestCall::new(callee.entry).reserve(GUEST_RESERVE)
    }

    /// Reads guest memory no store holds: the tag data, the image's
    /// constants and the globals a callee's arguments name. A store's
    /// records are never read here; they are in the `World`.
    pub fn read<T>(&self, f: impl FnOnce(&dyn guest_layout::memory::GuestMemory) -> T) -> T {
        self.cx.read(f)
    }

    /// Writes guest memory no store holds: the stack block a callee reads
    /// its operands from ([`scratch`](Self::scratch)).
    pub fn write<T>(&self, f: impl FnOnce(&mut dyn guest_layout::memory::GuestMemory) -> T) -> T {
        self.cx.write(f)
    }

    /// The address of a block of `bytes` on the guest stack, below the tick
    /// record, for the structures a callee reads or writes through
    /// pointers. A call that uses it is made with
    /// [`guest_call_below`](Self::guest_call_below), so its frame lies
    /// beneath the block.
    pub fn scratch(&self, bytes: u32) -> u32 {
        self.record().wrapping_sub(bytes.next_multiple_of(16))
    }

    /// [`guest_call`](Self::guest_call) with the `bytes` of
    /// [`scratch`](Self::scratch) kept clear as well.
    pub fn guest_call_below(&self, callee: &Callee, bytes: u32) -> GuestCall {
        GuestCall::new(callee.entry).reserve(below(bytes))
    }

    /// The guest's memory around a call: the argument block a row builds for
    /// a callee, the out-parameters it reads back, and the byte a returned
    /// pointer names. Never a store: a store's records are the `World`'s, and
    /// the callee's seam moves them. Each use is a place a later slice takes
    /// a typed field or the callee's port, named in the row that uses it.
    pub fn frame<R>(&self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<R, MemFault>) -> Result<R, EntryError> {
        Ok(self.cx.write(f)?)
    }

    /// Calls `callee` (declared by the row) with `call`. `a` is the row's own
    /// borrow: the seam around the call reaches the world through it
    /// ([`Access::lend`]), so a body holds the stores it took out of the
    /// world back in it across the call. The body holds no record borrow
    /// across it: the guest may change any slot of the stores in the callee's
    /// `writes`, so the body resolves its handles again.
    pub async fn call(&self, a: &mut Access<'_>, callee: &Callee, call: GuestCall) -> Result<Regs, EntryError> {
        self.call_sequence(a, callee, call, || Ok(None)).await
    }

    /// Several calls through one declared slot, with one scatter and one
    /// import for the sequence. Only guest memory may be touched between
    /// them. A grouped Havok shell owns the scatter and import for all its
    /// sequences. Each leaf still has its own ledger entry and timing.
    pub(crate) async fn call_sequence(
        &self,
        a: &mut Access<'_>,
        callee: &Callee,
        mut call: GuestCall,
        mut next: impl FnMut() -> Result<Option<GuestCall>, MemFault> + Send,
    ) -> Result<Regs, EntryError> {
        let counter = crate::store_stats::callout_cached(callee.name);
        let _scope = crate::store_stats::enter_callout();
        let mut start = Instant::now();
        let seam_row = self.declared(callee);
        if !self.grouped {
            self.cx.write(|m| self.seam.call_before(&seam_row, a.lend(), m))?;
        }
        loop {
            let args = CallArgs::of(&call);
            self.ledger.lock().unwrap_or_else(|e| e.into_inner()).record_callout(self.index);
            let regs = self.cx.call_as(callee.name, call).await?;
            // The completed call may have written the stores even when
            // reading the next child fails. Close the seam and count it
            // before propagating either error.
            let following = next();
            let imported = if self.grouped || matches!(following, Ok(Some(_))) {
                Ok(())
            } else {
                self.cx.write(|m| self.seam.call_after(&seam_row, a.lend(), m))
            };
            self.slowest(counter, callee.name, start, &args);
            imported?;
            let Some(following) = following? else { return Ok(regs) };
            call = following;
            start = Instant::now();
        }
    }

    /// Counts the call that started at `start` under its callee, and keeps it as the callee's
    /// slowest ([`crate::store_stats::Seam::is_slowest`]) when it is, with its arguments
    /// described ([`slow_args`]). The call's one pair of clock reads is both: the seams it
    /// crossed are sampled meanwhile ([`crate::store_stats::enter_callout`]).
    fn slowest(&self, counter: &crate::store_stats::Seam, name: &str, start: Instant, args: &CallArgs) {
        let ns = ns_between(start, Instant::now());
        counter.record(ns);
        if counter.is_slowest(ns) {
            let args = self.cx.read(|m| slow_args(name, args, m));
            counter.set_slowest(crate::store_stats::Slowest { ns, args });
        }
    }

    /// [`call`](Self::call) for a row whose stores are shared handles
    /// (`sim_objects::store`, `sim_effects::table`), not stores the world
    /// holds by value: the seam reaches them through the process's tables, and
    /// is given an empty world. A callee that names a store held by value
    /// (the players) is [`call`](Self::call)'s, and the seam panics by name if
    /// it is asked for one here.
    pub async fn call_shared(&self, callee: &Callee, call: GuestCall) -> Result<Regs, EntryError> {
        let counter = crate::store_stats::callout_cached(callee.name);
        let _scope = crate::store_stats::enter_callout();
        let (start, args) = (Instant::now(), CallArgs::of(&call));
        let seam_row = self.declared(callee);
        self.cx.write(|m| self.seam.call_before(&seam_row, &mut World::new(1), m))?;
        self.ledger.lock().unwrap_or_else(|e| e.into_inner()).record_callout(self.index);
        let regs = self.cx.call_as(callee.name, call).await?;
        self.cx.write(|m| self.seam.call_after(&seam_row, &mut World::new(1), m))?;
        self.slowest(counter, callee.name, start, &args);
        Ok(regs)
    }

    /// The callee as the row declared it, checked against the row's stores.
    fn declared(&self, callee: &Callee) -> System {
        // The AI row's table is sorted by address, with no dynamic entries.
        let declared = if self.row.entry == crate::ai_update::ENTRY {
            self.callees.binary_search_by_key(&callee.entry, |c| c.entry).ok().map(|i| &self.callees[i])
        } else {
            self.callees.iter().find(|c| c.entry == callee.entry && (c.entry != 0 || c.name == callee.name))
        };
        let Some(declared) = declared else {
            panic!("row {} calls {:#x} ({}), which it did not declare", self.row.name, callee.entry, callee.name);
        };
        let covered = self.row.reads.union(self.row.writes);
        for store in declared.reads.union(declared.writes).iter() {
            assert!(
                covered.contains(store),
                "row {}: callee {} touches store {} the row does not declare",
                self.row.name,
                declared.name,
                store.name()
            );
        }
        declared.as_row()
    }
}

/// Who lends the driver the [`World`] for a `World` row. The row's future is
/// `Send` and runs across awaits, so the world is moved out for the row and
/// put back after it, not held behind a lock guard: the bridge's impl
/// (`sim_bridge::tick::ProcessWorld`) leaves a placeholder in `WORLD` for
/// the row's span, and nothing else reads `WORLD` then.
pub trait WorldLend: Sync {
    fn take(&self) -> World;
    fn put(&self, world: World);
}

/// A fresh World holding the game store over the process's game state
/// (`sim_game::GAME`) and an empty effects store, lent to each `World` row
/// and dropped after it. It is
/// the lender of [`Rows::NONE`] and [`Rows::TESTS`], whose ticks have no
/// bridge: the rows run over the game store with the defaults the guest's
/// records give a fresh store, and the stores a row reaches by `Access` are
/// otherwise empty.
pub struct GameWorld;

impl WorldLend for GameWorld {
    fn take(&self) -> World {
        let mut world = World::new(1);
        world
            .attach(Box::new(sim_game::GameStore(std::sync::Arc::clone(&sim_game::GAME))))
            .expect("a world without one takes the game store");
        // The lights row's stores (`crate::lights_seam`): the process's
        // tables, empty unless a test fills them.
        world
            .attach(Box::new(sim_objects::store::ObjectStore(std::sync::Arc::clone(&sim_objects::store::OBJECT_TABLE))))
            .expect("a world without one takes the objects store");
        world
            .attach(Box::new(sim_objects::store::LightsStore(std::sync::Arc::clone(&sim_objects::store::LIGHTS))))
            .expect("a world without one takes the lights store");
        world
            .attach(Box::new(::sim_effects::table::EffectsStore(::sim_effects::table::Shared::default())))
            .expect("a world without one takes the effects store");
        world
            .attach(Box::new(sim_players::PlayersState::default()))
            .expect("a world without one takes the players store");
        world
    }

    fn put(&self, _: World) {}
}

/// One phase of the tick.
#[derive(Clone, Copy, Debug)]
pub struct System {
    /// The guest function (a phase's guest entry is kept after a Rust body
    /// takes it over: it names the phase and is what the differential test
    /// compares against).
    pub entry: u32,
    pub name: &'static str,
    /// The stores the row reads.
    pub reads: StoreSet,
    /// The stores the row writes: what its seam imports after it.
    pub writes: StoreSet,
    pub run: Run,
    pub form: Form,
}

impl System {
    /// Who runs the row, as the ledger counts it: the guest, or Rust (a
    /// `World` or `Port` row).
    pub const fn owner(&self) -> Owner {
        match self.run {
            Run::Guest => Owner::Guest,
            Run::World(_) | Run::Port => Owner::Rust,
        }
    }

    /// Whether the row needs a seam: guest memory is in play.
    pub const fn is_seam(&self) -> bool {
        !matches!(self.run, Run::World(_))
    }

    /// The callees a `World` row declares; none for the others.
    pub const fn callees(&self) -> &'static [Callee] {
        match self.run {
            Run::World(row) => row.callees,
            Run::Port | Run::Guest => &[],
        }
    }

    /// The stores a seam scatters before the row: its reads and writes.
    pub const fn seam_before(&self) -> StoreSet {
        self.reads.union(self.writes)
    }
}

const fn rust(entry: u32, name: &'static str, reads: StoreSet, writes: StoreSet) -> System {
    System { entry, name, reads, writes, run: Run::Port, form: Form::EbxRecord }
}

const fn world(entry: u32, name: &'static str, reads: StoreSet, writes: StoreSet, row: WorldRow) -> System {
    System { entry, name, reads, writes, run: Run::World(row), form: Form::EbxRecord }
}

/// A `World` row whose guest entry takes the record as its first row does
/// ([`Form::StackRecordEcx`]): the form names how the lifted body is called,
/// which the differential tests still do.
const fn world_first(entry: u32, name: &'static str, reads: StoreSet, writes: StoreSet, row: WorldRow) -> System {
    System { entry, name, reads, writes, run: Run::World(row), form: Form::StackRecordEcx }
}

/// The store sets of the table's rows, spelled once.
const fn set(ids: &[StoreId]) -> StoreSet {
    StoreSet::of(ids)
}

const NONE: StoreSet = StoreSet::EMPTY;
/// The stores no seam carries: the world's typed input ([`StoreId::Input`],
/// set by the envelope), the anim, scripts and ext stores, and the sound table
/// (`sim_sound::instances::Sounds`, reached through its entries), which have no
/// guest mirror to scatter or import (`sim_bridge::world::seam_held` is false
/// for each). A row names none of them: what it touches of them is not a seam.
pub const RUST_OWNED: StoreSet = StoreSet::of(&[StoreId::Anim, StoreId::Scripts, StoreId::Input, StoreId::Ext, StoreId::Sound]);
/// Every store a seam can carry: what a row whose sets are still unmapped declares.
pub const EVERY: StoreSet = StoreSet::EVERY.without(RUST_OWNED);

/// The row phases 24 and 25 run before: `first_person`.
const FIRST_PERSON: u32 = 0x0016_5dc1;

/// The phases in the order `game_tick` calls them
/// (docs/reviews/2026-11-20-sim.md, section 2.1), less phases 24 and 25
/// (`0x123430`, `0x225730`), which the frame's services run
/// ([`crate::frame_services`]), which `run_table` runs before row 26. Phase 1 takes the record as a stack argument
/// with `ECX` = record; the rest take no argument and see `EBX` = record
/// ([`Form`]). `first_person` (`0x165dc1`) and `hud` (`0x1917b2`) are odd
/// addresses; the differential test checks the table, with those two
/// services, against the lifted body.
///
/// Each row's `reads` and `writes` are the stores of
/// docs/engine/sim-world/sim-world-design.md, "End-state rows". A row whose sets the
/// design leaves open declares every store, so its seam copies all of them;
/// the slice that ports it narrows them. Rows 10 and 12 also write the
/// physics store: their callees still wake and move Havok bodies in the
/// heap.
pub const SYSTEMS: &[System] = &[
    // A World row, crate::players_seam::rows: the spawn scans and the
    // per-player records, sim_players::system::before, and its callees.
    world_first(
        0x0014_d3a0,
        "players_before",
        set(&[S::Game, S::Objects, S::Input, S::Players]),
        set(&[S::Players, S::Objects, S::Rng]),
        crate::players_seam::rows::BEFORE,
    ),
    // A World row, crate::players_seam::rows; its system is sim_players::input_random.
    world(0x0013_8db0, "input_random", set(&[S::Input]), set(&[S::Rng]), crate::players_seam::rows::RANDOM),
    // The AI update, a World row (crate::ai_update::row): sim_ai::update::ai_update over the
    // AI store; the systems and callees sim-ai has not ported are the row's declared callees.
    world(
        0x001c_83c0,
        "ai",
        set(&[S::Objects, S::Players, S::Game]),
        // The free tree `b8460` (`obj_b8460`) ends the object's effects and deletes its lights.
        set(&[S::Ai, S::Objects, S::Rng, S::Effects, S::Lights]),
        crate::ai_update::row::ROW,
    ),
    // crate::tick_phases::recording_playback.
    rust(0x001f_b510, "pool_walk_4f5724", EVERY, EVERY),
    // crate::tick_phases::sound_history: the history cells are its own typed
    // store (sim_sound::history::HISTORY), imported and scattered by the phase.
    rust(0x0020_b660, "periodic_sound_walk", set(&[S::Game]), NONE),
    // The engine's update, a Port row (crate::game_shared): the shared steps in Rust over
    // guest memory, the rules host's rules beside them; the engine object's virtuals and the
    // steps no module owns yet are its guest calls.
    rust(
        0x0015_c150,
        "game_engine",
        set(&[S::Players, S::Objects, S::Game]),
        set(&[S::Game, S::Players, S::Objects]),
    ),
    // The post-game results, a World row (crate::game_seam::results): the
    // CRT time and the engine's standings are its callees.
    world(0x0019_5ed0, "stats_update", set(&[S::Players, S::Game]), set(&[S::Game]), crate::game_seam::rows::RESULTS),
    // The HaloScript scheduler, crate::hs_update; its threads stay guest.
    rust(0x0020_9310, "script_scheduler", EVERY, EVERY),
    // crate::tick_phases::cluster_visibility.
    rust(0x0013_8c10, "cluster_visibility", NONE, set(&[S::Players])),
    // The object walks, rows 10, 12 and 13, are World rows
    // (crate::tick_phases::object_walks::rows): the walks and the per-object
    // updates `bc470` and `bc820` are Rust; the walks' leaves, the updates'
    // callees and the type slots are their callees.
    world(
        crate::tick_phases::object_walks::PRE,
        "objects_before_physics",
        set(&[S::Physics]),
        set(&[S::Objects, S::Physics]),
        crate::tick_phases::object_walks::PRE_ROW,
    ),
    // The Havok step's shell, a World row (crate::havok_shell,
    // docs/engine/havok-world-design.md, HV2): the shell is Rust; the step,
    // the glue and the walk's leaves are its callees.
    world(HAVOK_STEP, "havok_step", set(&[S::Objects]), set(&[S::Physics, S::Objects]), crate::havok_shell::ROW),
    world(
        crate::tick_phases::object_walks::POST,
        "objects_after_physics",
        set(&[S::Physics, S::Players, S::Game]),
        set(&[S::Objects, S::Effects, S::Lights, S::Rng, S::Physics]),
        crate::tick_phases::object_walks::POST_ROW,
    ),
    // The delete's tree pass `b8460` runs `bee60` on each object: its attachment table's
    // effects are asked to end (`177610`, which marks, detaches or frees them in the
    // guest's array) and its lights deleted (`c3260`), so the seam imports both.
    world(
        crate::tick_phases::object_walks::FINALIZE,
        "objects_final",
        NONE,
        set(&[S::Objects, S::Effects, S::Lights]),
        crate::tick_phases::object_walks::FINAL_ROW,
    ),
    // crate::tick_phases::physics_activity.
    rust(0x0022_68e0, "game_save_update", set(&[S::Players]), set(&[S::Physics])),
    // The effect walk, a World row (crate::effects_seam, docs/engine/sim-effects/effects-parts.md):
    // the alive test, the cull and the delete are Rust; the guest functions
    // they call and the event clock (0x1792b0) are its callees. It reads the
    // players' first-person block, which the update places births from.
    // The event clock's light parts make lights, so the row writes them too.
    world(0x0017_6e40, "effects", set(&[S::Objects, S::Players]), set(&[S::Effects, S::Objects, S::Rng, S::Lights]), crate::effects_seam::rows::EFFECTS_ROW),
    // The light walk, a World row (crate::lights_seam): the record update,
    // the link and the list removal are its callouts.
    world(0x000c_1400, "lights", set(&[S::Objects]), set(&[S::Objects, S::Lights]), crate::lights_seam::rows::WALK),
    // The game engine's round countdown and end, a World row
    // (crate::game_seam::rounds): the round's leaves and the engine's state
    // virtual are its callees.
    world(
        0x0015_ca10,
        "post_game",
        set(&[S::Game, S::Players, S::Objects]),
        // The round reset `157ae0` frees every object (`159e20` -> `b8460` -> `bee60`).
        set(&[S::Game, S::Players, S::Objects, S::Effects, S::Lights]),
        crate::game_seam::rows::POST_GAME,
    ),
    // A World row, crate::players_seam::rows: the players' counters, replies
    // and records, sim_players::system::after, and its callees.
    world(
        0x0014_d8b0,
        "players_after",
        set(&[S::Objects, S::Game, S::Input, S::Players]),
        set(&[S::Players, S::Objects, S::Rng]),
        crate::players_seam::rows::AFTER,
    ),
    // The timers, a World row (crate::game_seam::rows): the AI's notice
    // (0x1c9830) is its callee after each timer that fires.
    world(0x001d_f500, "state_4f55ec_update", NONE, set(&[S::Game, S::Ai]), crate::game_seam::rows::TIMERS),
    // The game-over check, a World row.
    world(0x0013_8e40, "game_over_check", set(&[S::Players]), set(&[S::Game]), crate::game_seam::rows::CHECK),
    // The after-game countdown, a World row. The end fade (0x188cd0, the sound
    // classes' targets in guest memory) is Rust, tick_phases::sound_classes.
    world(0x0013_8eb0, "script_globals_step", NONE, set(&[S::Game]), crate::game_seam::rows::FADE),
    // The checkpoint policy, a World row (crate::game_seam::policy): the AI's
    // blocker, the safety queries and retail's save are its callees.
    world(0x0022_6050, "game_save_policy", EVERY, set(&[S::Game]), crate::game_seam::rows::SAVE),
    // The timed block, a World row.
    world(0x0013_c680, "time_clock_13c680", NONE, set(&[S::Game]), crate::game_seam::rows::CLOCK),
    // The first-person block's per-user refresh, crate::players_phases. The
    // block is still in the players store, so the row writes it too.
    world(0x0016_5dc1, "first_person", set(&[S::Objects, S::Players]), set(&[S::Players, S::Seats]), crate::players_phases::row::ROW),
    // The screen shake, a World row (crate::tick_phases::screen_shake): no
    // callee; it reads the user map and the game time, and writes the
    // seats' screen records.
    world(0x0015_3950, "screen_shake_players", set(&[S::Players, S::Game]), set(&[S::Seats]), crate::tick_phases::screen_shake::ROW),
    // The HUD update, a World row (crate::players_phases::hud): its four
    // callees are the guest's.
    world(0x0019_17b2, "hud", set(&[S::Objects, S::Players]), set(&[S::Players, S::Seats]), crate::players_phases::hud::ROW),
    // The countdown requests, a World row (crate::countdown_requests): no
    // callee; the render's countdown block is the seats'.
    world(0x0016_f200, "countdown_requests", set(&[S::Game]), set(&[S::Seats]), crate::countdown_requests::ROW),
];

const HAVOK_STEP: u32 = 0x001c_3d30;

/// What a row's seam does around the row, on the driver's behalf. `engine`
/// owns the table and the call order; the bridge owns the stores, so it
/// implements this (`sim_bridge::tick::WorldSeam`) and the driver calls it
/// around every `Port` and `Guest` row and around each callout of a `World`
/// row; a `World` row itself has no seam.
pub trait Seam: Sync {
    /// The bridge can publish the object table once for the entire Havok
    /// shell. Its nested writers refresh from the arena and flush in place.
    /// Observing seams still receive each individual call by default.
    fn group_havok_calls(&self) -> bool {
        false
    }

    /// Before the row: scatter the dirty slots of `row.seam_before()`. A
    /// memory fault is returned, and ends the tick as any guest fault does.
    fn before(&self, row: &System, m: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), guest_layout::memory::MemFault>;
    /// After the row: import `row.writes`. The memory is lent mutably so a
    /// seam can drain its write watches (`sim_bridge::world::import_stores`);
    /// it writes no guest state. A memory fault is returned.
    fn after(&self, row: &System, m: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), guest_layout::memory::MemFault>;
    /// Before a `World` row, with the world the driver lent it: import what
    /// the row reads from outside the stores (the update record, the
    /// engine's globals), as typed derived state in the world. `record` is
    /// the tick record's address.
    fn enter(
        &self,
        _row: &System,
        _record: u32,
        _world: &mut World,
        _m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        Ok(())
    }
    /// After a `World` row, with the world the driver lent it: write to the
    /// guest what the guest's readers that remain take from the row.
    fn leave(
        &self,
        _row: &System,
        _world: &mut World,
        _m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        Ok(())
    }
    /// Before a `World` row's callout: [`Seam::before`] for the callee as a
    /// row, with the row's world (the row has lent it through
    /// [`Access::lend`], so the stores it holds are in it).
    fn call_before(
        &self,
        callee: &System,
        _world: &mut World,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        self.before(callee, m)
    }
    /// After a `World` row's callout: [`Seam::after`] for the callee as a
    /// row, with the row's world. The memory is lent mutably so a seam can
    /// drain its write watch (`sim_bridge::world::import_callout`); it writes
    /// no guest state.
    fn call_after(
        &self,
        callee: &System,
        _world: &mut World,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        self.after(callee, m)
    }
    /// Before a bracketed `World` row (the object walks,
    /// `tick_phases::object_walks::is_row`), with the world the driver lent
    /// it: [`Seam::before`] for the row, over that world. Its callouts then
    /// have no seam of their own.
    fn bracket_before(
        &self,
        row: &System,
        _world: &mut World,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        self.before(row, m)
    }
    /// After a bracketed `World` row: [`Seam::after`] for the row, over the
    /// lent world.
    fn bracket_after(
        &self,
        row: &System,
        _world: &mut World,
        m: &mut dyn guest_layout::memory::GuestMemory,
    ) -> Result<(), guest_layout::memory::MemFault> {
        self.after(row, m)
    }
}

/// No seam: the lifted-reference tests, whose world is not in play.
pub struct NoSeam;

impl Seam for NoSeam {
    fn before(&self, _: &System, _: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), guest_layout::memory::MemFault> {
        Ok(())
    }
    fn after(&self, _: &System, _: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), guest_layout::memory::MemFault> {
        Ok(())
    }
}

/// The tick rate, in ticks per second. The rate is a parameter of the
/// driver's clock, not a literal in a system: [`tick_length`] is the one
/// place it becomes a step in seconds. 30 for now (the owner's call), and
/// the game-time record's length field (`TIME_LENGTH`) is where retail
/// keeps the same number.
pub const TICK_RATE_HZ: u32 = 30;

/// One tick's length in seconds at `rate_hz`, as the f32 the game-time
/// record holds.
pub fn tick_length(rate_hz: u32) -> f32 {
    1.0 / rate_hz as f32
}

/// The callouts of `table`'s `World` rows that read or write `store`: what
/// `seam-ledger.toml`'s `callout_rows` counts, one per callee per row.
pub fn callout_rows(table: &[System], store: StoreId) -> usize {
    table.iter().flat_map(|row| row.callees()).filter(|c| c.reads.union(c.writes).contains(store)).count()
}

/// Phases the guest still runs.
pub const fn guest_phases() -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < SYSTEMS.len() {
        if matches!(SYSTEMS[i].owner(), Owner::Guest) {
            n += 1;
        }
        i += 1;
    }
    n
}

/// Guest calls and time per phase, and the ticks they were made in.
///
/// Time is nanoseconds on the monotonic clock ([`Instant`]), kept as a
/// running total and as the last tick's. The driver reads the clock once
/// after each phase (the phase's time runs from the previous read), once
/// when the phases start and once at each tick's entry and exit, and
/// nothing else touches it: a ledger no one reads costs those reads.
/// Phase times are consecutive spans inside the tick, so the last tick's
/// phase times sum to at most [`Ledger::tick_last_ns`]. A tick that skips
/// its phases (the run flag clear) leaves the last tick's phase times 0.
///
/// The loop time is the span from one tick's entry to the next's: the
/// tick plus everything the game thread does between ticks, sound
/// included, which runs outside the phases. A pause, a menu or a
/// stalled thread lengthens it, so read it over a window of play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ledger {
    calls: [u32; SYSTEMS.len()],
    callouts: [u32; SYSTEMS.len() + 1],
    ticks: u64,
    tick: u32,
    phase_ns: [u64; SYSTEMS.len()],
    phase_last_ns: [u64; SYSTEMS.len()],
    tick_ns: u64,
    tick_last_ns: u64,
    loop_ns: u64,
    loop_last_ns: u64,
    loops: u64,
    last_entry: Option<Instant>,
    cpu_ns: u64,
    faults: timeline::host::Faults,
}

impl Default for Ledger {
    fn default() -> Self {
        Self::new()
    }
}

impl Ledger {
    pub const fn new() -> Self {
        Ledger {
            calls: [0; SYSTEMS.len()],
            callouts: [0; SYSTEMS.len() + 1],
            ticks: 0,
            tick: 0,
            phase_ns: [0; SYSTEMS.len()],
            phase_last_ns: [0; SYSTEMS.len()],
            tick_ns: 0,
            tick_last_ns: 0,
            loop_ns: 0,
            loop_last_ns: 0,
            loops: 0,
            last_entry: None,
            cpu_ns: 0,
            faults: timeline::host::Faults { minor: 0, major: 0, preempted: 0 },
        }
    }
    /// A guest call to phase `phase` (an index into [`SYSTEMS`]).
    pub fn record(&mut self, phase: usize) {
        self.calls[phase] = self.calls[phase].saturating_add(1);
    }
    /// A callout from `World` row `phase` (an index into the table, or
    /// [`ENVELOPE_ROW`] for the envelope).
    pub fn record_callout(&mut self, phase: usize) {
        self.callouts[phase] = self.callouts[phase].saturating_add(1);
    }
    /// Callouts made by row `phase` since the start.
    pub fn callouts(&self, phase: usize) -> u32 {
        self.callouts[phase]
    }
    /// Callouts over all rows.
    pub fn total_callouts(&self) -> u64 {
        self.callouts.iter().map(|&c| u64::from(c)).sum()
    }
    /// A tick is entered at `now`: the span since the last entry is a loop.
    pub fn begin_tick(&mut self, now: Instant) {
        if let Some(prev) = self.last_entry {
            let ns = ns_between(prev, now);
            self.loop_last_ns = ns;
            self.loop_ns = self.loop_ns.saturating_add(ns);
            self.loops += 1;
        }
        self.last_entry = Some(now);
    }
    /// A tick ended; `tick` is the game time's count after it (unchanged
    /// when the record's run flag was clear at the close). `phase_ns` is
    /// each phase's time this tick (0 for a phase not run) and `tick_ns`
    /// the tick's, entry to exit.
    pub fn finish_tick(&mut self, tick: u32, phase_ns: &[u64; SYSTEMS.len()], tick_ns: u64) {
        self.ticks += 1;
        self.tick = tick;
        self.phase_last_ns = *phase_ns;
        self.tick_last_ns = tick_ns;
        self.tick_ns = self.tick_ns.saturating_add(tick_ns);
        for (total, ns) in self.phase_ns.iter_mut().zip(phase_ns) {
            *total = total.saturating_add(*ns);
        }
    }
    /// What the host says of a tick's body: the game thread's CPU time in
    /// it and the process's page faults and preemptions over it
    /// ([`timeline::host::Faults`]). Against [`Ledger::tick_ns`], a tick
    /// whose CPU time is well under its wall time waited or was descheduled.
    pub fn host_usage(&mut self, cpu_ns: u64, faults: timeline::host::Faults) {
        self.cpu_ns = self.cpu_ns.saturating_add(cpu_ns);
        self.faults.minor = self.faults.minor.saturating_add(faults.minor);
        self.faults.major = self.faults.major.saturating_add(faults.major);
        self.faults.preempted = self.faults.preempted.saturating_add(faults.preempted);
    }
    /// The game thread's CPU time in tick bodies over every tick ([`Ledger::host_usage`]).
    pub fn cpu_ns(&self) -> u64 {
        self.cpu_ns
    }
    /// The process's page faults and preemptions in tick bodies over every tick.
    pub fn faults(&self) -> timeline::host::Faults {
        self.faults
    }
    /// Guest calls to phase `phase` since the start.
    pub fn calls(&self, phase: usize) -> u32 {
        self.calls[phase]
    }
    /// Ticks the driver has run.
    pub fn ticks(&self) -> u64 {
        self.ticks
    }
    /// The game tick count after the last tick the driver ran.
    pub fn tick(&self) -> u32 {
        self.tick
    }
    /// Guest calls over all phases.
    pub fn total_calls(&self) -> u64 {
        self.calls.iter().map(|&c| u64::from(c)).sum()
    }
    /// Nanoseconds in phase `phase` over every tick.
    pub fn phase_ns(&self, phase: usize) -> u64 {
        self.phase_ns[phase]
    }
    /// Nanoseconds in phase `phase` in the last tick.
    pub fn phase_last_ns(&self, phase: usize) -> u64 {
        self.phase_last_ns[phase]
    }
    /// Nanoseconds in the tick body over every tick.
    pub fn tick_ns(&self) -> u64 {
        self.tick_ns
    }
    /// Nanoseconds in the last tick body.
    pub fn tick_last_ns(&self) -> u64 {
        self.tick_last_ns
    }
    /// Nanoseconds from tick entry to the next tick's entry, summed over
    /// [`Ledger::loops`] spans.
    pub fn loop_ns(&self) -> u64 {
        self.loop_ns
    }
    /// The last such span.
    pub fn loop_last_ns(&self) -> u64 {
        self.loop_last_ns
    }
    /// Entry-to-entry spans measured (one fewer than the ticks entered).
    pub fn loops(&self) -> u64 {
        self.loops
    }
}

fn ns_between(from: Instant, to: Instant) -> u64 {
    u64::try_from(to.saturating_duration_since(from).as_nanos()).unwrap_or(u64::MAX)
}

/// The CRT routine that sets the x87 control word.
pub const CONTROL_WORD_FN: u32 = 0x0032_12d6;
/// `_controlfp(new, mask)`'s arguments for 53-bit precision, round to
/// nearest and every exception masked. The differential test checks them
/// against the lifted call.
pub const CONTROL_WORD_NEW: u32 = 0x0009_001f;
pub const CONTROL_WORD_MASK: u32 = 0x000f_ffff;
/// The simulation update record's size.
pub const RECORD_SIZE: u32 = 0x4048;
/// The stack room below the entry `ESP` that every guest call of the tick
/// keeps clear: the update record sits in it. A call's frame lies beneath
/// this, whatever the record becomes (docs/engine/sim-world/sim-world-design.md, P3a).
pub const GUEST_RESERVE: u32 = RECORD_SIZE;

/// The reserve that keeps a row's [`Callouts::scratch`] block of `bytes`
/// clear as well. `scratch` rounds the block up to 16 bytes, so the reserve
/// must too: an unrounded one left the block's first bytes (the Havok
/// step's `dt`) under every callee's stack.
pub const fn below(bytes: u32) -> u32 {
    GUEST_RESERVE + bytes.next_multiple_of(16)
}
/// Clears the record (`EAX` = record).
pub const RECORD_BUILD: u32 = 0x0006_82e0;
/// Applies the record (one stack argument, `ret 4`).
pub const RECORD_BEFORE: u32 = 0x0006_83a0;
/// Closes the record (`ESI` = record).
pub const RECORD_AFTER: u32 = 0x0006_84e0;

/// The envelope's open, a `World` row before row 1: the build, the edit
/// point and the apply ([`crate::envelope`], docs/engine/sim-world/sim-world-design.md,
/// P3a to P3d).
pub const ENVELOPE_OPEN: WorldRow = crate::envelope::OPEN;
/// The envelope's close, the same row after the last: the close.
pub const ENVELOPE_CLOSE: WorldRow = crate::envelope::CLOSE;

/// The envelope row. It is not in [`SYSTEMS`], whose rows are the phases;
/// the driver runs it around them, and the ledger counts its callouts under
/// [`ENVELOPE_ROW`]. Its sets cover its callees' ([`crate::envelope`]): the
/// apply's callees read the players and objects and write them and the game,
/// and the save table reads the Havok state.
pub const ENVELOPE: System = System {
    entry: RECORD_BUILD,
    name: "envelope",
    reads: StoreSet::of(&[StoreId::Objects, StoreId::Players, StoreId::Physics, StoreId::Game]),
    writes: StoreSet::of(&[StoreId::Input, StoreId::Players, StoreId::Game, StoreId::Objects]),
    run: Run::World(ENVELOPE_OPEN),
    form: Form::EbxRecord,
};
/// The envelope row as its close runs it: the same sets and ledger slot as [`ENVELOPE`], with
/// the close's own entry ([`RECORD_AFTER`]), so a seam tells the close from the open
/// (`sim_bridge::tick::WorldSeam::enter` reads the stores again at the open, and at the close
/// only when the guest wrote them since).
pub const ENVELOPE_CLOSE_ROW: System = System {
    entry: RECORD_AFTER,
    name: "envelope",
    reads: ENVELOPE.reads,
    writes: ENVELOPE.writes,
    run: Run::World(ENVELOPE_CLOSE),
    form: Form::EbxRecord,
};
/// The envelope's slot in the ledger: after `SYSTEMS`' rows.
pub const ENVELOPE_ROW: usize = SYSTEMS.len();
/// The rows outside [`SYSTEMS`] that make callouts, for [`callout_rows`].
pub const ENVELOPE_TABLE: &[System] = &[ENVELOPE];

/// The control word's CRT routine and the envelope's callees ahead of the
/// guest phases: the driver's own fixed calls.
const FIXED_CALLS: usize = 1 + crate::envelope::GUEST_CALLS.len();

const fn guest_call_count() -> usize {
    let mut count = FIXED_CALLS;
    let mut index = 0;
    while index < SYSTEMS.len() {
        if matches!(SYSTEMS[index].owner(), Owner::Guest) {
            count += 1;
        }
        index += 1;
    }
    count
}

const fn guest_calls() -> [u32; guest_call_count()] {
    let mut calls = [0; guest_call_count()];
    calls[0] = CONTROL_WORD_FN;
    let mut index = 0;
    while index < crate::envelope::GUEST_CALLS.len() {
        calls[1 + index] = crate::envelope::GUEST_CALLS[index];
        index += 1;
    }
    let mut index = 0;
    let mut next = FIXED_CALLS;
    while index < SYSTEMS.len() {
        let phase = &SYSTEMS[index];
        if matches!(phase.owner(), Owner::Guest) {
            calls[next] = phase.entry;
            next += 1;
        }
        index += 1;
    }
    calls
}

pub const GUEST_CALLS: &[u32] = &guest_calls();
/// The tick count in the game-time record.
pub const TIME_TICK: u32 = 8;
/// The record byte (a `u8`) that says the tick runs its phases. Read after
/// the record's before step (it gates the phases and the clock step) and
/// again after the close (it gates the tick count).
pub const RUN_FLAG: u32 = 4;
/// The tick clock's f32 field (`[TICK_CLOCK] + 4`), which gains the tick length.
pub const CLOCK_TIME: u32 = 4;
/// The tick clock's counter (`[TICK_CLOCK] + 0x14`), which falls to zero.
pub const CLOCK_COUNTER: u32 = 0x14;
/// The tick length in the game-time record (f32).
pub const TIME_LENGTH: u32 = 4;

/// The tick body in the lifted body's form: every phase a guest call,
/// Rust-owned ones included ([`Bodies::NONE`]), with `ledger` counting each.
/// Returns as the original does (no value, no argument bytes). The record
/// is on the guest stack below the entry `ESP`, and every call reserves it.
pub async fn run(cx: Cx, ledger: &'static Mutex<Ledger>) -> EntryResult {
    run_with(cx, ledger, Present::Always, Bodies::NONE).await
}

/// Whether the Rust-owned phases run their Rust body. A phase whose body
/// is off is a guest call, counted in the ledger like any guest phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bodies {
    /// The Rust bodies ([`crate::ai_update`], [`crate::hs_update`],
    /// [`crate::players_phases`], [`crate::countdown_requests`]); off only in tests, as the lifted
    /// reference.
    pub rust: bool,
}

impl Bodies {
    pub const NONE: Bodies = Bodies { rust: false };
    pub const ALL: Bodies = Bodies { rust: true };

    fn runs(self, phase: &System) -> bool {
        phase.owner() == Owner::Rust && self.rust
    }
}

/// The effects phase's entry.
pub const EFFECTS: u32 = 0x0017_6e40;

/// Which seat-presentation phases a tick calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Present {
    /// Every phase, as retail does.
    Always,
    /// The presentation phases ([`is_presentation`]) only when a local user
    /// is mapped: with none, the guest bodies have no seat to work on and
    /// the tick does not call them. When they run, they draw from the
    /// presentation stream ([`PresentSeeds`]), so the sim's draws are the
    /// same with any number of views.
    LocalOnly,
}

/// The presentation's own copy of the two shared random seeds
/// (`[RANDOM_SEEDS]` `+0` and `+4`, docs/engine/sim-rewrite.md, "The tick
/// driver"). Around each presentation phase the driver puts these in the
/// guest's seed words and the sim's back after, so first person, the HUD
/// and the camera step this stream and never the sim's. It starts as the
/// sim's seeds at the first presentation phase it covers, lives for the
/// process, and is not saved: a view's draws are not sim state.
pub struct PresentSeeds(Mutex<Option<[u32; 2]>>);

impl PresentSeeds {
    pub const fn new() -> Self {
        PresentSeeds(Mutex::new(None))
    }

    /// The seeds the presentation draws next, `None` before its first phase.
    pub fn get(&self) -> Option<[u32; 2]> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read_pair(m: &dyn GuestMemory, base: u32) -> Result<[u32; 2], MemFault> {
        Ok([m.u32(base)?, m.u32(base.wrapping_add(4))?])
    }

    /// Only missing seed words allow an unisolated phase. A write fault
    /// stops the tick before the row can draw from a mixed pair.
    fn swap_in(&self, m: &mut dyn GuestMemory) -> Result<Option<(u32, [u32; 2])>, MemFault> {
        let saved = m.u32(guest_layout::points::RANDOM_SEEDS.base).ok()
            .filter(|&base| base != 0)
            .and_then(|base| Self::read_pair(m, base).ok().map(|sim| (base, sim)));
        let Some((base, sim)) = saved else {
            UNISOLATED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return Ok(None);
        };
        let present = self.get().unwrap_or(sim);
        m.set_u32(base, present[0])?;
        if let Err(fault) = m.set_u32(base.wrapping_add(4), present[1]) {
            if let Err(rollback) = m.set_u32(base, sim[0]) {
                eprintln!("tick: rolling back the first simulation seed also failed: {rollback:?}");
            }
            return Err(fault);
        }
        Ok(saved)
    }

    /// Always try both restores. Publish the presentation draws only when
    /// the row, the readback and the restoration all succeeded.
    fn swap_out(&self, m: &mut dyn GuestMemory, (base, sim): (u32, [u32; 2]), completed: bool) -> Result<(), MemFault> {
        let next = completed.then(|| Self::read_pair(m, base));
        let first = m.set_u32(base, sim[0]);
        let second = m.set_u32(base.wrapping_add(4), sim[1]);
        first.and(second)?;
        if let Some(pair) = next {
            let pair = pair?;
            *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(pair);
        }
        Ok(())
    }

    async fn run(&self, cx: &Cx, row: impl Future<Output = Result<(), EntryError>>) -> Result<(), EntryError> {
        let Some(saved) = cx.write(|m| self.swap_in(m))? else {
            return row.await;
        };
        let done = row.await;
        let restored = cx.write(|m| self.swap_out(m, saved, done.is_ok()));
        if let (Err(_), Err(fault)) = (&done, &restored) {
            eprintln!("tick: restoring simulation seeds after a failed presentation row also failed: {fault:?}");
        }
        done.and(restored.map_err(EntryError::Fault))
    }
}

impl Default for PresentSeeds {
    fn default() -> Self {
        Self::new()
    }
}

/// The driver's presentation stream.
pub static PRESENT_SEEDS: PresentSeeds = PresentSeeds::new();

/// Presentation phases that ran on the sim's seeds because the seed words
/// did not read (no game loaded): the one way a view's draws can reach the
/// sim stream.
static UNISOLATED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// [`UNISOLATED`]'s count since start.
pub fn unisolated() -> u64 {
    UNISOLATED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The first-person, HUD and countdown-requests phases
/// ([`crate::countdown_requests`]).
pub fn is_presentation(phase: usize) -> bool {
    matches!(SYSTEMS[phase].entry, 0x0016_5dc1 | 0x0019_17b2 | 0x0016_f200)
}

/// The players' globals pointer; `+0xc` holds four local users' player
/// indices, `u32::MAX` for an unmapped user.
pub const LOCAL_USERS: u32 = 0x004e_8c20;
pub const LOCAL_USER_SLOTS: u32 = 0xc;
pub const LOCAL_USER_COUNT: u32 = 4;

/// Mapped local users now.
pub fn local_users(m: &dyn guest_layout::memory::GuestMemory) -> u32 {
    let Ok(base) = m.u32(LOCAL_USERS) else {
        return LOCAL_USER_COUNT;
    };
    let mut n = 0;
    for u in 0..LOCAL_USER_COUNT {
        match m.u32(base.wrapping_add(LOCAL_USER_SLOTS + 4 * u)) {
            Ok(u32::MAX) => {}
            // An unreadable slot counts as a user: the phase runs.
            _ => n += 1,
        }
    }
    n
}

/// One `World` row: the driver's [`WorldLend`] moves the world out for the
/// row, the row's body runs over an `Access` of its declared sets with a
/// [`Callouts`] handle, and the world goes back. `index` is the row's place
/// in the ledger. The tests of a row's body call this with the tick they
/// want; [`run_table`] calls it with the game's.
pub async fn run_world_row(
    cx: &Cx,
    rows: &Rows<'_>,
    ledger: &Mutex<Ledger>,
    index: usize,
    phase: &System,
    world_row: WorldRow,
    tick: &Tick,
) -> Result<(), EntryError> {
    let Some(host) = rows.world else {
        panic!("row {} is a World row and the driver has no World to lend it", phase.name);
    };
    // The object walks are bracketed as the `Port` rows they were: the row's
    // stores go out before the body and come back after it, and the callouts
    // between have no seam (the walks visit every object, and the kernels
    // read and write guest memory between their calls).
    let bracketed = crate::tick_phases::object_walks::is_row(phase.entry);
    let grouped = bracketed || (phase.entry == HAVOK_STEP && rows.seam.group_havok_calls());
    let callouts = Callouts { cx, seam: rows.seam, row: phase, callees: world_row.callees, index, ledger, grouped };
    let mut world = host.take();
    // The seam brackets the body: the inputs from the guest before it, and
    // what the guest's remaining readers take from it after.
    let record = cx.entry().esp.wrapping_sub(RECORD_SIZE);
    let done = match cx.write(|m| {
        rows.seam.enter(phase, record, &mut world, m)?;
        if bracketed {
            rows.seam.bracket_before(phase, &mut world, m)?;
        } else if grouped {
            rows.seam.call_before(phase, &mut world, m)?;
        }
        Ok(())
    }) {
        Ok(()) => {
            let done = {
                let mut access = Access::new(&mut world, phase.name, phase.reads, phase.writes);
                (world_row.body)(&mut access, tick, &callouts).await
            };
            // Refresh even on a failed call. Always return the lent world
            // and preserve an earlier guest fault over a refresh failure.
            let done = if bracketed {
                done.and(cx.write(|m| rows.seam.bracket_after(phase, &mut world, m)).map_err(EntryError::Fault))
            } else if grouped {
                done.and(cx.write(|m| rows.seam.call_after(phase, &mut world, m)).map_err(EntryError::Fault))
            } else {
                done
            };
            match done {
                Ok(()) => cx.write(|m| rows.seam.leave(phase, &mut world, m)).map_err(EntryError::Fault),
                err => err,
            }
        }
        Err(fault) => Err(EntryError::Fault(fault)),
    };
    host.put(world);
    done
}

/// The `World` row of [`SYSTEMS`] at `entry`, run alone over [`Rows::TESTS`]:
/// the [`GameWorld`] lender and no seam, so a callout is a bare guest call.
/// The tests' way to run a row's body (the differential tests against the
/// lifted body; the seats' rows with no store of their own).
pub async fn run_row_alone(cx: &Cx, entry: u32, tick: &Tick) -> Result<(), EntryError> {
    let index = SYSTEMS.iter().position(|r| r.entry == entry).expect("a row of the table");
    let phase = &SYSTEMS[index];
    let Run::World(row) = phase.run else {
        panic!("row {} is not a World row", phase.name);
    };
    let ledger = Mutex::new(Ledger::new());
    run_world_row(cx, &Rows::TESTS, &ledger, index, phase, row, tick).await
}

/// An answer to the tick from a row (hooks' `TickFlow::Answer`): the body
/// returns in place of the rest of the tick.
pub type RowAnswer = Box<dyn FnOnce(Cx) -> guest_layout::entry::EntryFuture + Send>;

/// What the driver's clock and the tick rows give the body: the tick rate
/// (the clock step is [`tick_length`] of it) and the rows run after a
/// `SYSTEMS` row, named by the row.
pub struct Rows<'a> {
    pub rate_hz: u32,
    /// Runs the rows placed after `SYSTEMS` row `name`; `Some` answers the
    /// tick.
    pub after: &'a (dyn Fn(&'static str) -> Option<RowAnswer> + Send + Sync),
    /// What the driver does around every `Port` and `Guest` row, and around
    /// each callout of a `World` row.
    pub seam: &'a dyn Seam,
    /// Lends the World to a `World` row. With none, such a row panics.
    pub world: Option<&'a dyn WorldLend>,
}

/// `players_before`'s guest entry (phase 1).
pub const PLAYERS_BEFORE: u32 = 0x0014_d3a0;
/// `players_after`'s guest entry (phase 18).
pub const PLAYERS_AFTER: u32 = 0x0014_d8b0;

impl Rows<'static> {
    /// The tick rate and no rows; the `World` rows run over [`GameWorld`].
    pub const NONE: Rows<'static> = Rows { rate_hz: TICK_RATE_HZ, after: &|_| None, seam: &NoSeam, world: Some(&GameWorld) };
    /// 4 Hz, a tick length of 0.25 s: the step the tests' game-time records
    /// hold, so the driver's clock equals the lifted body's. The players'
    /// rows run over [`GameWorld`]'s empty players, so a test counts no
    /// guest call for them.
    pub const TESTS: Rows<'static> = Rows { rate_hz: 4, after: &|_| None, seam: &NoSeam, world: Some(&GameWorld) };
}

/// [`run`] with a presentation mode and the Rust phase bodies on.
pub async fn run_with(cx: Cx, ledger: &'static Mutex<Ledger>, present: Present, bodies: Bodies) -> EntryResult {
    run_rows(cx, ledger, present, bodies, &Rows::NONE).await
}

/// A row's error, named on stderr before it ends the tick: the tick entry's
/// own report names only `game_tick`, so this line says which row faulted.
fn row_failed<T, E: Into<EntryError>>(index: usize, phase: &System, r: Result<T, E>) -> Result<T, EntryError> {
    r.map_err(|e| {
        let e = e.into();
        eprintln!("tick: row {index} `{}` ({:#010x}) failed: {e}", phase.name, phase.entry);
        e
    })
}

/// [`run_with`] at the rows' tick rate, running the rows after each `SYSTEMS` row.
pub async fn run_rows(
    cx: Cx,
    ledger: &'static Mutex<Ledger>,
    present: Present,
    bodies: Bodies,
    rows: &Rows<'_>,
) -> EntryResult {
    run_table(cx, ledger, present, bodies, rows, SYSTEMS).await
}

/// [`run_rows`] over `table`, which is [`SYSTEMS`] outside the tests (a test
/// runs a short table of its own; the ledger's arrays are `SYSTEMS` long).
pub async fn run_table(
    cx: Cx,
    ledger: &'static Mutex<Ledger>,
    present: Present,
    bodies: Bodies,
    rows: &Rows<'_>,
    table: &[System],
) -> EntryResult {
    assert!(table.len() <= SYSTEMS.len(), "the ledger holds {} rows", SYSTEMS.len());
    let entered = Instant::now();
    let (cpu_in, faults_in) = (timeline::host::thread_cpu_ns(), timeline::host::process_faults());
    // Counts made until the tick returns are tick-time (render_census).
    let _scope = crate::render_census::TickScope::enter();
    ledger.lock().unwrap_or_else(|e| e.into_inner()).begin_tick(entered);
    // The tick's first row: the last tick's events go (`events_clear`).
    #[cfg(feature = "runtime-glue")]
    crate::sim_objects::damage::tick_starts();
    let record = cx.entry().esp.wrapping_sub(RECORD_SIZE);
    let call = |target: u32| GuestCall::new(target).reserve(GUEST_RESERVE);
    cx.call(call(CONTROL_WORD_FN).args([CONTROL_WORD_NEW, CONTROL_WORD_MASK])).await?;
    // The tick number is the game-time record's, or the ledger's when the
    // record is not mapped.
    let tick_number = || {
        cx.read(|m| m.u32(guest_layout::points::GAME_TIME.base).and_then(|t| m.u32(t.wrapping_add(TIME_TICK))))
            .unwrap_or_else(|_| ledger.lock().unwrap_or_else(|e| e.into_inner()).tick())
    };
    // The envelope's open: the build and the apply, callouts of one World row.
    run_world_row(&cx, rows, ledger, ENVELOPE_ROW, &ENVELOPE, ENVELOPE_OPEN, &Tick::new(tick_number(), rows.rate_hz)).await?;
    let flag_at = record.wrapping_add(RUN_FLAG);
    let runs = cx.read(|m| m.u8(flag_at))? != 0;
    let mut phase_ns = [0u64; SYSTEMS.len()];
    let opened = Instant::now();
    let mut mark = opened;
    if runs {
        // Each phase's time runs from the previous clock read to the one
        // after its call.
        let views = match present {
            Present::Always => LOCAL_USER_COUNT,
            Present::LocalOnly => cx.read(|m| local_users(m)),
        };
        for (i, phase) in table.iter().enumerate() {
            // Phases 24 and 25 (the frame's services) run between the
            // timed block and `first_person`, as `game_tick` calls them,
            // so the first-person walk's cache requests stamp the frame
            // the cache's tick has just stepped. The lifted reference
            // keeps them in its own table.
            if phase.entry == FIRST_PERSON && bodies.rust {
                crate::frame_services::step(&cx, GUEST_RESERVE).await.inspect_err(|e| eprintln!("tick: the frame services before row {i} failed: {e}"))?;
            }
            if views == 0 && is_presentation(i) {
                if let Some(answer) = (rows.after)(phase.name) {
                    return answer(cx.clone()).await;
                }
                continue;
            }
            // `H2_SIM_NEST=1`: the row's guest calls and Rust entries by
            // target, inclusive and exclusive (`timeline::nest`).
            let _nest = timeline::nest::row(phase.name);
            // The whole row runs inside the seed swap, including its seams.
            let row = async {
                if let Run::World(world_row) = phase.run {
                    return run_world_row(&cx, rows, ledger, i, phase, world_row, &Tick::new(tick_number(), rows.rate_hz)).await;
                }
                cx.write(|m| rows.seam.before(phase, m))?;
                let guest = !bodies.runs(phase)
                    || match phase.entry {
                        crate::ai_update::ENTRY => {
                            crate::ai_update::run(&cx, GUEST_RESERVE).await?;
                            false
                        }
                        crate::hs_update::ENTRY => {
                            crate::hs_update::run(&cx, GUEST_RESERVE).await?;
                            false
                        }
                        entry if crate::tick_phases::owns(entry) => {
                            crate::tick_phases::run(&cx, GUEST_RESERVE, record, entry).await?;
                            false
                        }
                        _ => true,
                    };
                if guest {
                    ledger.lock().unwrap_or_else(|e| e.into_inner()).record(i);
                    let c = call(phase.entry);
                    let c = match phase.form {
                        Form::StackRecordEcx => c.args([record]).ecx(record),
                        Form::EbxRecord => c.ebx(record),
                    };
                    cx.call(c).await?;
                }
                cx.write(|m| rows.seam.after(phase, m))?;
                Ok(())
            };
            let done = if present == Present::LocalOnly && is_presentation(i) {
                PRESENT_SEEDS.run(&cx, row).await
            } else {
                row.await
            };
            row_failed(i, phase, done)?;
            let now = Instant::now();
            phase_ns[i] = ns_between(mark, now);
            mark = now;
            if let Some(answer) = (rows.after)(phase.name) {
                return answer(cx.clone()).await;
            }
        }
        // After the phases, still in the run branch (0x1380b4..0x1380db):
        // the counter falls to zero, the clock gains the tick length.
        cx.write(|m| {
            let clock = m.u32(guest_layout::points::TICK_CLOCK.base)?;
            let counter = clock.wrapping_add(CLOCK_COUNTER);
            let left = m.u32(counter)?.saturating_sub(1);
            m.set_u32(counter, left)?;
            let length = tick_length(rows.rate_hz);
            m.set_f32(m.u32(guest_layout::points::GAME_TIME.base)?.wrapping_add(TIME_LENGTH), length)?;
            let at = clock.wrapping_add(CLOCK_TIME);
            let now = m.f32(at)?;
            m.set_f32(at, now + length)?;
            Ok::<_, guest_layout::memory::MemFault>(())
        })?;
    }
    // The envelope's close.
    run_world_row(&cx, rows, ledger, ENVELOPE_ROW, &ENVELOPE_CLOSE_ROW, ENVELOPE_CLOSE, &Tick::new(tick_number(), rows.rate_hz)).await?;
    // The close may clear the flag; the tick counts only if it is still set.
    let advance = cx.read(|m| m.u8(flag_at))? != 0;
    let tick = cx.write(|m| {
        let time = m.u32(guest_layout::points::GAME_TIME.base)?;
        let at = time.wrapping_add(TIME_TICK);
        let now = m.u32(at)?;
        if !advance {
            return Ok::<_, guest_layout::memory::MemFault>(now);
        }
        let next = now.wrapping_add(1);
        m.set_u32(at, next)?;
        Ok::<_, guest_layout::memory::MemFault>(next)
    })?;
    // The census: bodies still carrying the dirty-pose bit as the tick ends.
    if let Some(scan) = cx.read(|m| crate::render_census::scan_poses(m)) {
        crate::render_census::record_scan(scan);
    }
    let ended = Instant::now();
    let tick_ns = ns_between(entered, ended);
    // Use the same boundaries as the phase ledger. This also accounts for
    // a tick with its run flag clear and the trailing skipped seat rows.
    crate::seam_static!("open", "tick", "").record(ns_between(entered, opened));
    crate::seam_static!("close", "tick", "").record(ns_between(mark, ended));
    let cpu_ns = cpu_in.zip(timeline::host::thread_cpu_ns()).map_or(0, |(a, b)| b.saturating_sub(a));
    let faults = faults_in.zip(timeline::host::process_faults()).map_or_else(Default::default, |(a, b)| b.minus(a));
    crate::frame_ledger::add(crate::frame_ledger::Step::Tick, tick_ns);
    let mut l = ledger.lock().unwrap_or_else(|e| e.into_inner());
    l.finish_tick(tick, &phase_ns, tick_ns);
    l.host_usage(cpu_ns, faults);
    Ok(Ret::new(0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    mod havok;

    mod presentation_seeds {
        use super::*;
        use guest_layout::entry::{self, EntryFuture};
        use guest_layout::testing::FakeGuest;

        const BASE: u32 = 0x10000;
        const SIM: [u32; 2] = [7, 11];
        const PRESENT: [u32; 2] = [13, 17];

        fn guest() -> FakeGuest {
            let mut m = FakeGuest::new();
            m.put_u32(guest_layout::points::RANDOM_SEEDS.base, BASE)
                .put_u32(BASE, SIM[0])
                .put_u32(BASE + 4, SIM[1]);
            m
        }

        #[test]
        fn a_failed_row_restores_both_sim_seeds_and_discards_partial_draws() {
            let f = |cx: Cx| -> EntryFuture {
                Box::pin(async move {
                    let stream = PresentSeeds(Mutex::new(Some(PRESENT)));
                    let row = async {
                        cx.call(GuestCall::new(1)).await?;
                        Err(EntryError::Stalled)
                    };
                    let done = stream.run(&cx, row).await;
                    assert_eq!(stream.get(), Some(PRESENT));
                    done?;
                    Ok(Ret::new(0, 0))
                })
            };
            let run = entry::testing::run(&f, guest(), Regs::default(), |_, m| {
                assert_eq!(PresentSeeds::read_pair(m, BASE), Ok(PRESENT));
                m.set_u32(BASE, 23).unwrap();
                m.set_u32(BASE + 4, 29).unwrap();
                Regs::default()
            });
            assert_eq!(run.result.unwrap_err(), EntryError::Stalled);
            assert_eq!(PresentSeeds::read_pair(&run.guest, BASE), Ok(SIM));
        }

        struct RejectWrite(FakeGuest, u32);

        impl GuestMemory for RejectWrite {
            fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
                self.0.read(addr, buf)
            }

            fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
                if addr == self.1 {
                    return Err(MemFault { addr, len: data.len() as u32, write: true });
                }
                self.0.write(addr, data)
            }
        }

        #[test]
        fn a_failed_swap_in_reports_the_write_and_rolls_back_the_first_word() {
            let stream = PresentSeeds(Mutex::new(Some(PRESENT)));
            for addr in [BASE, BASE + 4] {
                let mut m = RejectWrite(guest(), addr);
                assert_eq!(stream.swap_in(&mut m), Err(MemFault { addr, len: 4, write: true }));
                assert_eq!(PresentSeeds::read_pair(&m, BASE), Ok(SIM));
            }
        }

        #[test]
        fn restoration_attempts_both_words_and_reports_the_fault() {
            let stream = PresentSeeds::new();
            for addr in [BASE, BASE + 4] {
                let mut m = RejectWrite(guest(), addr);
                m.0.put_u32(BASE, 23).put_u32(BASE + 4, 29);
                let result = stream.swap_out(&mut m, (BASE, SIM), true);
                assert_eq!(result, Err(MemFault { addr, len: 4, write: true }));
                let other = usize::from(addr == BASE);
                assert_eq!(m.u32(BASE + 4 * other as u32), Ok(SIM[other]));
                assert_eq!(stream.get(), None);
            }
        }
    }

    /// A slow callout is described by what it was given: an AI callee's
    /// actor, a Havok agent and both bodies with their objects.
    #[test]
    fn a_slow_callout_names_its_actor_or_its_agent_and_bodies() {
        use guest_layout::testing::FakeGuest;
        let mut g = FakeGuest::new();
        g.map(0x0051_e000, 0x1000).map(0x0070_0000, 0x10000);
        let (agent, vt, entity_a, entity_b) = (0x0070_0100, 0x0070_0200, 0x0070_1000, 0x0070_2000);
        g.put_u32(agent, vt);
        // Entity A's component property `0x2001` is component 3, whose record holds the object.
        let (props, pool, records) = (0x0070_3000, 0x0070_4000, 0x0070_5000);
        g.put_u32(entity_a + 0x30, props).put_u32(entity_a + 0x34, 1).put_u32(props, 0x2001).put_u32(props + 4, 0x0005_0003);
        g.put_u32(0x0051_e9b8, pool).put_u32(pool + 0x44, records).put_u32(records + 3 * 160 + 8, 0xe00a_0007);
        let get = |v: &[(&str, u32)], k: &str| v.iter().find(|(n, _)| *n == k).map(|(_, w)| *w);
        // An agent's collide: the agent in `ecx`, the bodies its first two arguments.
        let call = GuestCall::new(0x0040_0000).ecx(agent).args([entity_a + 0xc, entity_b + 0xc, 0, 0]);
        let v = slow_args("havok_agent_collide", &CallArgs::of(&call), &g);
        assert_eq!((get(&v, "target"), get(&v, "ecx"), get(&v, "arg1")), (Some(0x0040_0000), Some(agent), Some(entity_b + 0xc)));
        assert_eq!((get(&v, "agent"), get(&v, "agent_vt")), (Some(agent), Some(vt)));
        assert_eq!((get(&v, "body_a"), get(&v, "entity_a"), get(&v, "object_a")), (Some(entity_a + 0xc), Some(entity_a), Some(0xe00a_0007)));
        assert_eq!((get(&v, "entity_b"), get(&v, "object_b")), (Some(entity_b), None));
        let child = 0x0070_8000;
        g.put_u32(child + 0xc, entity_a + 0xc);
        let call = GuestCall::new(0x0040_0000).ecx(agent).args([child, entity_b + 0xc, 0, 0]);
        let v = slow_args("havok_agent_collide", &CallArgs::of(&call), &g);
        assert_eq!((get(&v, "body_a"), get(&v, "entity_a"), get(&v, "object_a")), (Some(child), Some(entity_a), Some(0xe00a_0007)));
        // An AI callee: its actor.
        let v = slow_args("ai_1f3190", &CallArgs::of(&GuestCall::new(0x001f_3190).eax(0xe001_0004)), &g);
        assert_eq!(get(&v, "actor"), Some(0xe001_0004));
        // Unreadable bodies retain the supplied arguments.
        let v = slow_args("havok_agent_collide", &CallArgs::of(&GuestCall::new(1).args([0, 0x0900_0000])), &g);
        assert_eq!((get(&v, "arg1"), get(&v, "object_b")), (Some(0x0900_0000), None));
    }

    /// A tick's host usage adds up in the ledger.
    #[test]
    fn the_ledger_sums_the_ticks_cpu_time_and_faults() {
        let mut l = Ledger::new();
        l.host_usage(5, timeline::host::Faults { minor: 1, major: 2, preempted: 3 });
        l.host_usage(7, timeline::host::Faults { minor: 10, major: 0, preempted: 1 });
        assert_eq!((l.cpu_ns(), l.faults()), (12, timeline::host::Faults { minor: 11, major: 2, preempted: 4 }));
    }

    /// The row order is retail's (docs/reviews/2026-11-20-sim.md, section
    /// 2.1): the names, in order, are pinned.
    #[test]
    fn the_rows_are_retail_order() {
        let names: Vec<&str> = SYSTEMS.iter().map(|p| p.name).collect();
        assert_eq!(
            names,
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
        assert!(SYSTEMS.iter().all(|p| !p.name.starts_with("unknown_")));
    }

    /// `objects_final` runs `b8460` on each deleted object, whose `bee60` ends the object's
    /// effects (`177610`) and deletes its lights in the guest's arrays; the seam must import
    /// them, or the held effects table keeps an effect the guest has stopped or freed, and a
    /// later scatter writes the stale flags (without bits 2 and 6) back over it.
    #[test]
    fn the_finalize_row_imports_the_effects_and_lights_its_deletes_write() {
        let row = SYSTEMS.iter().find(|p| p.name == "objects_final").unwrap();
        for store in [StoreId::Objects, StoreId::Effects, StoreId::Lights] {
            assert!(row.writes.contains(store), "{store:?}");
        }
    }

    /// Every row that frees objects (the tree pass `b8460`, whose `bee60` ends the object's
    /// effects and deletes its lights in the guest's arrays) writes the effects and the lights,
    /// and so does each callee of a `World` row that is or reaches the free. The first list
    /// is the rows with a path to `b8460` in `h2 graph` that frees in the tick: the three
    /// object walks' deletes (before, after, final), the AI's `obj_b8460` and the round reset
    /// `157ae0` of the post-game row. A row that names `b8460` or `157ae0` as a callee is held
    /// to the same, so a new row cannot declare the free and leave the stores out. The rows
    /// whose sets are `EVERY` pass by construction.
    #[test]
    fn every_row_that_frees_objects_writes_the_effects_and_lights() {
        const FREES: [&str; 5] = ["objects_after_physics", "objects_final", "ai", "post_game", "pool_walk_4f5724"];
        const FREE_CALLEES: [u32; 2] = [0x000b_8460, 0x0015_7ae0];
        let need = [StoreId::Effects, StoreId::Lights];
        for row in SYSTEMS {
            let names_free = row.callees().iter().any(|c| FREE_CALLEES.contains(&c.entry));
            if FREES.contains(&row.name) || names_free {
                for store in need {
                    assert!(row.writes.contains(store), "row {} frees objects but does not write {store:?}", row.name);
                }
            }
            for callee in row.callees().iter().filter(|c| FREE_CALLEES.contains(&c.entry)) {
                for store in need {
                    assert!(callee.writes.contains(store), "callee {} frees objects but does not write {store:?}", callee.name);
                }
            }
        }
        assert!(SYSTEMS.iter().filter(|r| FREES.contains(&r.name)).count() == FREES.len());
    }

    #[test]
    fn the_tick_rate_is_a_parameter() {
        assert_eq!(TICK_RATE_HZ, 30);
        assert_eq!(tick_length(TICK_RATE_HZ), 1.0 / 30.0);
        assert_eq!(tick_length(60), 1.0 / 60.0);
    }

    #[test]
    fn there_are_27_phases_each_entry_once() {
        assert_eq!(SYSTEMS.len(), 27);
        let mut seen = std::collections::BTreeSet::new();
        assert!(SYSTEMS.iter().all(|p| seen.insert(p.entry)));
        assert_eq!(SYSTEMS[0].entry, 0x0014_d3a0);
        assert_eq!(SYSTEMS[26].entry, 0x0016_f200);
    }

    /// With the Rust bodies on, the AI update (disabled), the scheduler
    /// (scripts off), the effects row and the countdown requests make no
    /// guest call of their own: the ledger has 0 for them
    /// and 1 for every other phase.
    #[test]
    fn effects_phase_ledger_is_zero() {
        use crate::effects_seam::tests::{STACK, answer, guest};
        use guest_layout::entry::{self, EntryFuture, Regs};
        let mut g = guest();
        let clock = 0x0052_0100;
        g.map(guest_layout::points::TICK_CLOCK.base & !0xfff, 0x1000);
        g.put_u32(guest_layout::points::TICK_CLOCK.base, clock).put_u32(clock + CLOCK_COUNTER, 5);
        // The countdown requests' bytes, none pending; scripts off; AI
        // disabled (its globals at a zero page).
        g.map(crate::countdown_requests::FIRST, 2).map(crate::hs_update::ENABLED, 1);
        g.map(crate::ai_update::GLOBALS, 4).map(AI_GLOBALS, 4).put_u32(crate::ai_update::GLOBALS, AI_GLOBALS);
        // No game engine: the game globals at a zero page, table slot 0.
        g.map(crate::game_seam::engine::GAME, 4).map(GAME_GLOBALS, 0x1000).put_u32(crate::game_seam::engine::GAME, GAME_GLOBALS);
        g.map(crate::game_seam::engine::ENGINES, 4);
        // The effects row's globals (the default marker and colour, the linked-scale word): zero pages.
        g.map(0x0046_8000, 0x1000).map(0x0043_f000, 0x1000);
        // First person: no local user is mapped to a player.
        g.map(crate::players_phases::BLOCK, 4).map(crate::players_phases::GLOBALS, 4).map(PLAYERS_GLOBALS, 0x20);
        g.put_u32(crate::players_phases::GLOBALS, PLAYERS_GLOBALS);
        for user in 0..4 {
            g.put_u32(PLAYERS_GLOBALS + 0xc + 4 * user, u32::MAX);
        }
        // The HUD: the user states at a zero page, the overlays' gate off.
        let (hud_states, hud_gate) = (crate::players_phases::hud::STATES, crate::players_phases::hud::OVERLAY_GATE);
        g.map(hud_states, 4).map(hud_gate, 4).map(HUD_STATES, 0x2000);
        g.put_u32(hud_states, HUD_STATES).put_u32(hud_gate, GAME_GLOBALS);
        // The phases in crate::tick_phases, each with nothing to do.
        crate::tick_phases::idle(&mut g);
        // Players before: an empty players array (count 0).
        // The first-person row's import reads it, so it is a valid retail
        // datum array of 16 players with none live.
        g.map(crate::players_phases::PLAYERS, 4).map(PLAYERS_ARRAY, 0x1000);
        g.put_u32(crate::players_phases::PLAYERS, PLAYERS_ARRAY);
        g.put_u32(PLAYERS_ARRAY + 0x20, 16).put_u32(PLAYERS_ARRAY + 0x24, 0x21c).put_u16(PLAYERS_ARRAY + 0x40, 0x8001);
        let ledger: &'static Mutex<Ledger> = Box::leak(Box::new(Mutex::new(Ledger::new())));
        let f =
            move |cx: Cx| -> EntryFuture { Box::pin(run_rows(cx, ledger, Present::Always, Bodies::ALL, &Rows::TESTS)) };
        crate::envelope::test_globals(&mut g);
        crate::envelope::test_run(&mut g, true);
        let entry_regs = Regs { esp: STACK, esi: 0x1122_3344, edi: 0x5566_7788, ..Default::default() };
        let run = entry::testing::run(&f, g, entry_regs, answer);
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        let l = ledger.lock().unwrap();
        let effects = SYSTEMS.iter().position(|p| p.entry == EFFECTS).unwrap();
        assert_eq!(SYSTEMS[effects].owner(), Owner::Rust);
        for i in 0..SYSTEMS.len() {
            assert_eq!(l.calls(i), u32::from(SYSTEMS[i].owner() == Owner::Guest), "{}", SYSTEMS[i].name);
        }
        assert_eq!(SYSTEMS[26].owner(), Owner::Rust, "the countdown requests");
        assert!(!targets_of(&run).contains(&crate::countdown_requests::ENTRY));
        assert!(!targets_of(&run).contains(&crate::hs_update::ENTRY));
        assert!(!targets_of(&run).contains(&crate::ai_update::ENTRY));
        assert!(!targets_of(&run).contains(&crate::game_seam::rounds::ENTRY));
        assert!(!targets_of(&run).contains(&crate::players_phases::FIRST_PERSON));
        assert!(!targets_of(&run).contains(&crate::players_phases::hud::ENTRY));
        assert_eq!(SYSTEMS[25].entry, crate::players_phases::hud::ENTRY);
        assert_eq!(SYSTEMS[25].owner(), Owner::Rust, "the HUD");
        assert!(!targets_of(&run).contains(&PLAYERS_BEFORE));
        assert!(!targets_of(&run).contains(&PLAYERS_AFTER));
        assert_eq!(l.total_calls(), guest_phases() as u64);
        let targets: Vec<u32> = run.calls.iter().map(|c| c.target).collect();
        assert!(!targets.contains(&EFFECTS));
        for point in [
            &guest_layout::points::OBJECTS_PRE_PHYSICS,
            &guest_layout::points::OBJECTS_POST_PHYSICS,
            &guest_layout::points::OBJECTS_FINALIZE,
        ] {
            assert!(!targets.contains(&point.base), "the tick runs {} directly", point.name);
        }
        let walk_calls: Vec<_> = run.calls.iter().filter(|c| crate::tick_phases::object_walks::GUEST_CALLS.contains(&c.target)).collect();
        assert_eq!(walk_calls.iter().map(|c| c.target).collect::<Vec<_>>(), [0x000f_d910, 0x000f_d910, 0x000b_f380]);
        for call in walk_calls {
            assert_eq!(call.ebx, Some(STACK - RECORD_SIZE));
            assert_eq!(call.esi, Some(entry_regs.esi));
            assert_eq!(call.edi, Some(entry_regs.edi));
            assert_eq!(call.reserve, GUEST_RESERVE + size_of::<u32>() as u32);
        }
        // The object rows are `World` rows: the walks' leaves are callouts
        // under their rows, and no row is a guest call.
        let row = |entry: u32| SYSTEMS.iter().position(|p| p.entry == entry).unwrap();
        use crate::tick_phases::object_walks::{FINALIZE, POST, PRE};
        assert_eq!((l.callouts(row(PRE)), l.callouts(row(POST)), l.callouts(row(FINALIZE))), (0, 1, 2));
        // The effects row is a World row over the lender's empty effects
        // store: it has nothing to walk, so it calls none of its callees
        // (`crate::effects_seam::tests` walks a populated store).
        assert!(matches!(SYSTEMS[effects].run, Run::World(_)));
        assert!(!targets.contains(&::sim_effects::walk::ALIVE));
        assert_eq!(SYSTEMS[effects - 1].entry, crate::tick_phases::physics_activity::ENTRY);
        // The row after the walk is the lights walk, a `World` row: it has
        // no guest body to call, and over the tests' empty tables it makes
        // no callout.
        assert!(matches!(SYSTEMS[effects + 1].run, Run::World(_)));
        assert!(!targets.contains(&SYSTEMS[effects + 1].entry));
    }

    /// A zero page for the AI globals in the driver tests.
    const AI_GLOBALS: u32 = 0x0057_0000;
    const PLAYERS_GLOBALS: u32 = 0x0057_2000;
    /// A zero page for the HUD's user states in the driver tests.
    const HUD_STATES: u32 = 0x0057_4000;
    /// A zero page for the game globals in the driver tests.
    const GAME_GLOBALS: u32 = 0x0057_1000;
    /// A zeroed page for the players array header in the driver tests.
    const PLAYERS_ARRAY: u32 = 0x0058_0000;

    fn targets_of(run: &guest_layout::entry::testing::Run) -> Vec<u32> {
        run.calls.iter().map(|c| c.target).collect()
    }

    #[test]
    fn the_ledger_counts_by_phase() {
        let mut l = Ledger::new();
        l.record(3);
        l.record(3);
        l.finish_tick(9, &[0; SYSTEMS.len()], 0);
        assert_eq!((l.calls(3), l.calls(4), l.ticks(), l.tick(), l.total_calls()), (2, 0, 1, 9, 2));
    }

    #[test]
    fn the_ledger_totals_phase_time_and_keeps_the_last_tick() {
        let mut l = Ledger::new();
        let mut a = [0u64; SYSTEMS.len()];
        a[2] = 30;
        a[5] = 20;
        let mut b = [0u64; SYSTEMS.len()];
        b[2] = 10;
        l.finish_tick(1, &a, 60);
        l.finish_tick(2, &b, 15);
        assert_eq!((l.phase_ns(2), l.phase_ns(5), l.phase_last_ns(2), l.phase_last_ns(5)), (40, 20, 10, 0));
        assert_eq!((l.tick_ns(), l.tick_last_ns()), (75, 15));
        let sum: u64 = (0..SYSTEMS.len()).map(|i| l.phase_ns(i)).sum();
        assert!(sum <= l.tick_ns());
    }

    // A `World` row with one callout (docs/engine/sim-world/sim-world.md, "World rows
    // and callouts"), run by `run_table` over a one-row table.

    const CALLEE: Callee = Callee {
        entry: 0x0010_0000,
        name: "test_callee",
        reads: set(&[S::Objects]),
        writes: set(&[S::Rng]),
    };

    /// Sets the world's stream, calls the callee (which answers 5 in `EAX`),
    /// resolves the stream again and adds the answer.
    fn world_body<'a>(a: &'a mut Access<'_>, t: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
        Box::pin(async move {
            assert_eq!((a.row(), t.rate_hz, t.tick), ("test_world_row", 4, 0));
            let _ = a.read(S::Objects);
            a.write(S::Rng).rng = sim_world::Rng::new(7);
            let regs = c.call(a, &CALLEE, c.guest_call(&CALLEE)).await?;
            let state = a.read(S::Rng).rng.state();
            a.write(S::Rng).rng = sim_world::Rng::new(state + regs.eax);
            Ok(())
        })
    }

    static WORLD_TABLE: &[System] = &[System {
        entry: 0x0010_0001,
        name: "test_world_row",
        reads: set(&[S::Objects]),
        writes: set(&[S::Rng]),
        run: Run::World(WorldRow { body: world_body, callees: &[CALLEE] }),
        form: Form::EbxRecord,
    }];

    struct Lend(Mutex<Option<World>>);

    impl WorldLend for Lend {
        fn take(&self) -> World {
            self.0.lock().unwrap().take().expect("the world is lent once at a time")
        }
        fn put(&self, world: World) {
            *self.0.lock().unwrap() = Some(world);
        }
    }

    /// The seam calls and the guest call, in order.
    #[derive(Default)]
    struct Log(Mutex<Vec<String>>);

    impl Log {
        fn push(&self, line: String) {
            self.0.lock().unwrap().push(line);
        }
    }

    fn names(set: StoreSet) -> Vec<&'static str> {
        set.iter().map(|s| s.name()).collect()
    }

    impl Seam for Log {
        fn group_havok_calls(&self) -> bool {
            true
        }

        fn before(&self, row: &System, _: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), guest_layout::memory::MemFault> {
            self.push(format!("before {} {:?}", row.name, names(row.seam_before())));
            Ok(())
        }
        fn after(&self, row: &System, _: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), guest_layout::memory::MemFault> {
            self.push(format!("after {} {:?}", row.name, names(row.writes)));
            Ok(())
        }
    }

    struct Driven {
        log: &'static Log,
        lend: &'static Lend,
        ledger: &'static Mutex<Ledger>,
        run: guest_layout::entry::testing::Run,
    }

    fn drive_world_row() -> Driven {
        drive_table(WORLD_TABLE)
    }

    fn drive_table(table: &'static [System]) -> Driven {
        use crate::effects_seam::tests::{STACK, answer, guest};
        use guest_layout::entry::{self, EntryFuture};
        let mut g = guest();
        let clock = 0x0052_0100;
        g.map(guest_layout::points::TICK_CLOCK.base & !0xfff, 0x1000);
        g.put_u32(guest_layout::points::TICK_CLOCK.base, clock).put_u32(clock + CLOCK_COUNTER, 5);
        let log: &'static Log = Box::leak(Box::new(Log::default()));
        let lend: &'static Lend = Box::leak(Box::new(Lend(Mutex::new(Some(GameWorld.take())))));
        let ledger: &'static Mutex<Ledger> = Box::leak(Box::new(Mutex::new(Ledger::new())));
        let rows: &'static Rows<'static> = Box::leak(Box::new(Rows {
            rate_hz: 4,
            after: Rows::TESTS.after,
            seam: log,
            world: Some(lend),
        }));
        let f = move |cx: Cx| -> EntryFuture {
            Box::pin(run_table(cx, ledger, Present::Always, Bodies::NONE, rows, table))
        };
        crate::envelope::test_globals(&mut g);
        crate::envelope::test_run(&mut g, true);
        let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |c, m| {
            if c.target == CALLEE.entry {
                log.push("call".to_owned());
                return Regs { eax: 5, ..Default::default() };
            }
            answer(c, m)
        });
        Driven { log, lend, ledger, run }
    }

    #[test]
    fn the_havok_shell_shares_one_object_crossing_but_counts_every_call() {
        fn body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
            Box::pin(async move {
                let mut sibling = Some(c.guest_call(&CALLEE));
                let regs = c.call_sequence(a, &CALLEE, c.guest_call(&CALLEE), || Ok(sibling.take())).await?;
                assert_eq!(regs.eax, 5);
                assert_eq!(c.call(a, &CALLEE, c.guest_call(&CALLEE)).await?.eax, 5);
                Ok(())
            })
        }
        let table = Box::leak(Box::new([System {
            entry: HAVOK_STEP,
            name: "shell",
            run: Run::World(WorldRow { body, callees: &[CALLEE] }),
            ..WORLD_TABLE[0]
        }]));
        let d = drive_table(table);
        assert_eq!(d.run.result, Ok(Ret::new(0, 0)));
        assert_eq!(d.ledger.lock().unwrap().callouts(0), 3);
        let log = d.log.0.lock().unwrap();
        let row: Vec<_> = log.iter().map(String::as_str).filter(|line| !line.contains("record_")).collect();
        assert_eq!(row, [r#"before shell ["rng", "objects"]"#, "call", "call", "call", r#"after shell ["rng"]"#]);
        // The real shell cannot grow a callback to a store outside its bracket.
        let shell = SYSTEMS.iter().find(|s| s.entry == HAVOK_STEP).unwrap();
        for callee in shell.callees() {
            assert!(callee.reads.iter().all(|id| shell.seam_before().contains(id)));
            assert!(callee.writes.iter().all(|id| shell.writes.contains(id)));
        }
    }

    #[test]
    fn a_virtual_sequence_uses_its_own_stores_once_and_counts_each_leaf() {
        const FIRST: Callee = Callee { entry: 0, name: "first", reads: set(&[]), writes: set(&[S::Objects]) };
        const SLOT: Callee = Callee { entry: 0, name: "slot", ..CALLEE };
        fn body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
            Box::pin(async move {
                let mut second = Some(c.guest_call(&CALLEE));
                let regs = c.call_sequence(a, &SLOT, c.guest_call(&CALLEE), || Ok(second.take())).await?;
                assert_eq!(regs.eax, 5);
                Ok(())
            })
        }
        static TABLE: &[System] = &[System {
            entry: 0x0010_0001,
            name: "sequence",
            reads: set(&[S::Objects]),
            writes: set(&[S::Rng]),
            run: Run::World(WorldRow { body, callees: &[FIRST, SLOT] }),
            form: Form::EbxRecord,
        }];
        let d = drive_table(TABLE);
        assert_eq!(d.run.result, Ok(Ret::new(0, 0)));
        assert_eq!(d.ledger.lock().unwrap().callouts(0), 2);
        let log = d.log.0.lock().unwrap();
        let calls = log.iter().map(String::as_str).filter(|line| !line.contains("record_")).collect::<Vec<_>>();
        assert_eq!(calls, [r#"before slot ["rng", "objects"]"#, "call", "call", r#"after slot ["rng"]"#]);
    }

    #[test]
    fn a_fault_reading_the_next_child_still_imports_the_completed_call() {
        fn body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
            Box::pin(async move {
                c.call_sequence(a, &CALLEE, c.guest_call(&CALLEE), || {
                    Err(MemFault { addr: 0x1234, len: 4, write: false })
                }).await?;
                Ok(())
            })
        }
        static TABLE: &[System] = &[System {
            entry: 0x0010_0001,
            name: "sequence",
            reads: set(&[S::Objects]),
            writes: set(&[S::Rng]),
            run: Run::World(WorldRow { body, callees: &[CALLEE] }),
            form: Form::EbxRecord,
        }];
        let d = drive_table(TABLE);
        assert!(d.run.result.is_err());
        assert_eq!(d.ledger.lock().unwrap().callouts(0), 1);
        let log = d.log.0.lock().unwrap();
        assert!(log.windows(2).any(|lines| lines[0] == "call" && lines[1] == format!("after {} [\"rng\"]", CALLEE.name)));
    }

    #[test]
    fn a_world_row_runs_over_a_world() {
        let d = drive_world_row();
        assert_eq!(d.run.result, Ok(Ret::new(0, 0)));
        // The body's writes landed in the lent world, and the callout's answer reached it.
        assert_eq!(d.lend.take().rng.state(), 12);
        // The row is no guest call of its own.
        assert!(!d.run.calls.iter().any(|c| c.target == WORLD_TABLE[0].entry));
        assert_eq!(d.ledger.lock().unwrap().calls(0), 0);
        assert!(!WORLD_TABLE[0].is_seam());
        assert_eq!(WORLD_TABLE[0].owner(), Owner::Rust);
    }

    #[test]
    fn a_callout_scatters_before_the_call_and_imports_after() {
        let d = drive_world_row();
        // The callee's own sets, around the one guest call; the row has no seam of its own.
        let log = d.log.0.lock().unwrap();
        let (envelope, row): (Vec<&str>, Vec<&str>) = log.iter().map(String::as_str).partition(|l| l.contains("record_"));
        assert_eq!(
            row,
            [
                r#"before test_callee ["rng", "objects"]"#,
                "call",
                r#"after test_callee ["rng"]"#
            ]
        );
        // The envelope's three callouts, all before the rows: the gather's two (engine type 1, a
        // tick that runs) and the edit point. The close has none for this type.
        let words: Vec<String> = envelope.iter().map(|l| l.split(' ').take(2).collect::<Vec<_>>().join(" ")).collect();
        assert_eq!(
            words,
            [
                "before record_gather_events",
                "after record_gather_events",
                "before record_gather_local",
                "after record_gather_local",
                "before record_edit",
                "after record_edit",
            ]
        );
    }

    #[test]
    fn the_ledger_counts_a_callout_under_its_row() {
        let d = drive_world_row();
        let l = d.ledger.lock().unwrap();
        // The row's one callout, and the envelope's three under its own row.
        assert_eq!((l.callouts(0), l.callouts(ENVELOPE_ROW), l.total_callouts(), l.total_calls()), (1, 3, 4, 0));
        assert_eq!(callout_rows(ENVELOPE_TABLE, S::Objects), 5, "the envelope's object callouts (seam ledger)");
        assert_eq!((callout_rows(WORLD_TABLE, S::Objects), callout_rows(WORLD_TABLE, S::Rng)), (1, 1));
        assert_eq!(callout_rows(WORLD_TABLE, S::Players), 0);
        // The bridge's seam_ratchet_does_not_grow checks production totals
        // against seam-ledger.toml across the schedule and envelope together.
        assert_eq!(callout_rows(ENVELOPE_TABLE, S::Rng), 0, "the envelope declares no RNG callee");
    }

    /// The anim, scripts, ext and input stores have no seam: no `Port` or
    /// `Guest` row names them and no callee does (`seam-ledger.toml` at 0).
    #[test]
    fn the_rust_owned_stores_have_no_seam() {
        for store in RUST_OWNED.iter() {
            for row in SYSTEMS.iter().filter(|r| !matches!(r.run, Run::World(_))) {
                assert!(!row.seam_before().contains(store), "{} seams {}", row.name, store.name());
            }
            assert_eq!(callout_rows(SYSTEMS, store) + callout_rows(ENVELOPE_TABLE, store), 0, "{}", store.name());
        }
    }

    #[test]
    fn the_loop_is_entry_to_entry() {
        let mut l = Ledger::new();
        let t = Instant::now();
        l.begin_tick(t);
        assert_eq!((l.loops(), l.loop_ns()), (0, 0), "the first entry starts the span");
        l.begin_tick(t + std::time::Duration::from_millis(16));
        l.begin_tick(t + std::time::Duration::from_millis(48));
        assert_eq!((l.loops(), l.loop_last_ns(), l.loop_ns()), (2, 32_000_000, 48_000_000));
    }
}
