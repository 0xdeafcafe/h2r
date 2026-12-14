//! The process's `World` (docs/engine/sim-world/sim-world.md, "Store slots"): it
//! holds the sound table's `Sounds` as its sound store, the object
//! table as its objects store, the players state as its players store and
//! the Havok heap as its physics store, and its save is the one snapshot section of
//! the native sim's state. `World::save` is
//! the format; no store saves itself elsewhere.

use std::any::Any;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use engine::sim_anim::manager::{EventPayloads, GraphNames, ResourceState};
use guest_layout::memory::MemFault;
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};
use sim_objects::store::{LIGHTS, LightsStore, SharedLights, import_lights, scatter_lights};
pub use sim_objects::store::lock_lights;
use sim_objects::ObjectTable;
use sim_players::PlayersState;
use sim_script::{ScriptStore, Shared as SharedScripts};
use sim_havok::heap::Heap;
use sim_sound::instances::Sounds;
use sim_world::{RestoreError, Store, StoreId, StoreSet, World, kind};

use crate::sim_sound::entries::{self, Shared};

const ID: &str = "sim-world";

/// The table's sounds as the world's sound store: the world encodes them
/// in place, and a restore puts decoded sounds back in the table.
pub struct SoundStore(pub Shared);

impl Store for SoundStore {
    fn kind(&self) -> u16 {
        kind::SOUND
    }
    fn version(&self) -> u16 {
        Sounds::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        entries::lock(&self.0).sounds.encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(Sounds::decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(sounds) = state.downcast::<Sounds>() {
            entries::lock(&self.0).restore(*sounds);
        }
    }
}

/// The object table the process's [`WORLD`] holds as its objects store: the
/// process's table, for the writers and the render readers outside a tick
/// row, and for the seams, which run with `WORLD` locked or with the world
/// lent to a `World` row.
pub fn objects() -> SharedObjects {
    Arc::clone(&OBJECT_TABLE)
}

/// The light table the process's [`WORLD`] holds as its lights store, for a
/// reader between ticks (`sim.lights`).
pub fn lights() -> SharedLights {
    Arc::clone(&LIGHTS)
}

// The object table and its store are `sim_objects::store`, so a `World` row
// in `engine` reaches them through the world's typed lookup.
pub use sim_objects::store::{OBJECT_TABLE, ObjectStore, SharedObjects, lock_objects};

/// Read the guest's objects array into `objects` (docs/engine/sim-world/sim-world.md,
/// "Store slots"): the table the world holds is the arena's live objects.
/// No map loaded, or the global unreadable, leaves an empty table. An array
/// that disagrees with itself is a bug in the writer that left it so.
pub fn import_objects(m: &(impl guest_layout::Mem + ?Sized), objects: &Mutex<ObjectTable>) {
    import_object_table(m, objects);
    import_lights(m, &LIGHTS);
    sim_effects::table::import(m, &effects());
}

/// [`import_objects`] for the object table alone: what a callout whose
/// callee writes objects (not lights or effects) reads back.
///
/// The table the world holds is read in place ([`ObjectTable::resync_with`]:
/// bulk header reads, the guest's allocations and frees followed in place,
/// no change to a slot that agrees), and replaced by a whole import only
/// for another array. Every body is compared: no write watch vouches here.
/// A debug build, and a run with `H2_OBJECTS_COMPARE`, checks each in-place
/// result against a whole import.
pub fn import_object_table(m: &(impl guest_layout::Mem + ?Sized), objects: &Mutex<ObjectTable>) {
    {
        let mut held = lock_objects(objects);
        if matches!(held.resync_with(m, &sim_objects::AnyWritten), Ok(true)) {
            if cfg!(debug_assertions) || objects_compare_on() {
                assert_resync_is_import(m, &held);
            }
            return;
        }
    }
    let table = match ObjectTable::import(m) {
        Ok(Some(t)) => t,
        Ok(None) | Err(sim_objects::ImportError::Fault(_)) => ObjectTable::default(),
        Err(e) => panic!("objects: the guest's objects array is corrupt: {e:?}"),
    };
    *lock_objects(objects) = table;
}

/// The world's reads of the object table after a callout, over their own
/// write watch (`crate::object_writes::ObjectReads`).
static WORLD_READS: LazyLock<Mutex<crate::object_writes::ObjectReads>> =
    LazyLock::new(|| Mutex::new(crate::object_writes::ObjectReads::new("sim-world objects")));

/// [`import_object_table`] over a write watch (docs/engine/sim-objects/sim-rewrite-objects.md,
/// "Reading the guest again"): what a callout's guest code wrote is read
/// again, and a body on a page no store reached since the table was last
/// read this way is kept, not compared. The seam around a callout
/// ([`import_callout`]) reads through it; a memory with no runtime guest
/// (a test's) compares every body.
pub fn import_object_table_watched(m: &mut dyn guest_layout::memory::GuestMemory, objects: &Mutex<ObjectTable>) {
    let mut reads = WORLD_READS.lock().unwrap_or_else(|e| e.into_inner());
    reads.sync(m, &mut lock_objects(objects));
}

/// The in-place read `held` is a whole import of the arena, bit for bit: a
/// difference is a bug in [`ObjectTable::resync_in_place`], and panics.
pub(crate) fn assert_resync_is_import(m: &(impl guest_layout::Mem + ?Sized), held: &ObjectTable) {
    let full = ObjectTable::import(m).ok().flatten().expect("objects: the arena imports after an in-place read");
    assert!(
        held.encode() == full.encode() && !held.is_dirty(),
        "objects: an in-place read differs from a whole import: {:?}",
        held.differences(&full).iter().take(5).collect::<Vec<_>>()
    );
}

/// Read the guest's AI arrays and blocks into the process's AI store (`sim_ai::guest`): what a
/// row or a callout that writes the AI leaves is the guest's, and the store takes it. No map
/// loaded (a fault reading the pointer globals) leaves the store as it is; an array that
/// disagrees with itself is a bug in the writer that left it so.
pub fn import_ai(m: &(impl guest_layout::Mem + ?Sized)) {
    match sim_ai::guest::lock(&sim_ai::guest::AI).refresh(m) {
        Ok(()) | Err(sim_ai::guest::ImportError::Fault(_)) => {}
        Err(e) => panic!("ai: the guest's AI arrays are corrupt: {e:?}"),
    }
}

/// [`import_ai`] over a write watch (docs/engine/sim-ai/ai-boundary.md,
/// "Two copies, one state"): a pool whose array no store reached since the
/// store was last read this way is kept, loaded records and all
/// (`crate::ai_reads`). The seam around a callout ([`import_callout`]) reads
/// through it; a memory with no runtime guest (a test's) reads every pool.
pub fn import_ai_watched(m: &mut dyn guest_layout::memory::GuestMemory) {
    let mut ai = sim_ai::guest::lock(&sim_ai::guest::AI);
    match crate::ai_reads::refresh_callout(m, &mut ai) {
        Ok(()) | Err(sim_ai::guest::ImportError::Fault(_)) => {}
        Err(e) => panic!("ai: the guest's AI arrays are corrupt: {e:?}"),
    }
}

/// The shared effect table: the pool is the truth for the effects array
/// (`[4ea93c]`), and the world saves it in its effects section. The
/// process's table is the one its [`WORLD`] holds ([`effects`]).
pub type SharedEffects = sim_effects::table::Shared;

/// The process's effect table, the one its [`WORLD`] holds.
pub static EFFECT_TABLE: LazyLock<SharedEffects> = LazyLock::new(SharedEffects::default);

/// The effect table the process's [`WORLD`] holds as its effects store, for
/// the seams that run outside a row's own borrow (`WORLD` locked, or the
/// world lent to a row).
pub fn effects() -> SharedEffects {
    Arc::clone(&EFFECT_TABLE)
}

/// The shared Havok heap (docs/engine/sim-world/sim-world.md, "The physics heap").
pub type SharedHeap = Arc<Mutex<Heap>>;

/// The process's Havok heap.
pub static HAVOK_HEAP: LazyLock<SharedHeap> = LazyLock::new(SharedHeap::default);

pub fn lock_heap(h: &Mutex<Heap>) -> MutexGuard<'_, Heap> {
    h.lock().unwrap_or_else(|e| e.into_inner())
}

/// Read the guest's Havok heap and the memory system's globals into
/// `heap`. No heap reserved (base 0) is an empty heap; a base whose block
/// faults or whose size word is not retail's is a bug in what wrote it.
pub fn import_heap(m: &(impl guest_layout::Mem + ?Sized), heap: &Mutex<Heap>) {
    let read = |at: u32, buf: &mut [u8]| m.read_bytes(at, buf).ok();
    // Into the shared copy's own buffer: no megabyte allocated per import.
    let mut held = lock_heap(heap);
    crate::physics_writes::invalidate();
    if held.import_in_place(read).is_none() {
        panic!("physics: the Havok heap at [{:#x}] is unreadable or not retail's size", sim_havok::heap::BASE_GLOBAL);
    }
}

/// The Havok heap as the world's physics store. As with the objects, a
/// restore puts the decoded heap in the shared copy and guest memory
/// returns with the machine snapshot taken in the same call.
pub struct PhysicsStore(pub SharedHeap);

impl Store for PhysicsStore {
    fn kind(&self) -> u16 {
        kind::PHYSICS
    }
    fn version(&self) -> u16 {
        Heap::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock_heap(&self.0).encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(Heap::decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(heap) = state.downcast::<Heap>() {
            let mut held = lock_heap(&self.0);
            crate::physics_writes::invalidate();
            *held = *heap;
        }
    }
}

/// The process's scripts section: the script runtime reads and commits its
/// VM state here, and the world saves it ([`ScriptStore`]).
pub static SCRIPT_TABLE: LazyLock<SharedScripts> = LazyLock::new(SharedScripts::default);

/// A world that holds `table` as its sound store and a fresh object table
/// and heap.
pub fn with_table(table: Shared) -> World {
    with_tables(table, SharedObjects::default())
}

/// A world that holds `sounds` and `objects` as its stores, and a fresh
/// heap.
pub fn with_tables(sounds: Shared, objects: SharedObjects) -> World {
    with_stores(sounds, objects, SharedLights::default())
}

/// A world that holds `sounds`, `objects` and `lights` as its stores, and a
/// fresh players state.
pub fn with_stores(sounds: Shared, objects: SharedObjects, lights: SharedLights) -> World {
    with_all_stores(sounds, objects, lights, SharedScripts::default(), SharedHeap::default(), SharedEffects::default())
}

/// A world that holds every store: `sounds`, `objects`, `lights`,
/// `scripts`, `heap` and `effects`, and the players state by value.
pub fn with_all_stores(
    sounds: Shared,
    objects: SharedObjects,
    lights: SharedLights,
    scripts: SharedScripts,
    heap: SharedHeap,
    effects: SharedEffects,
) -> World {
    let mut w = World::new(1);
    w.hold_derived(Arc::new(Mutex::new(GraphNames::default())));
    w.hold_derived(Arc::new(Mutex::new(EventPayloads::default())));
    w.hold_derived(Arc::new(Mutex::new(ResourceState::default())));
    w.attach(Box::new(ScriptStore(scripts))).expect("a world without one takes the scripts store");
    w.attach(Box::new(sim_effects::table::EffectsStore(effects))).expect("a world without one takes the effects store");
    w.attach(Box::new(LightsStore(lights))).expect("a world without one takes the lights store");
    w.attach(Box::new(PlayersState::default())).expect("a world without one takes the players store");
    w.attach(Box::new(ObjectStore(objects))).expect("an empty world takes the objects store");
    w.attach(Box::new(PhysicsStore(heap))).expect("a world without one takes the physics store");
    w.attach(Box::new(SoundStore(sounds))).expect("a world without one takes the sound store");
    w.attach(Box::new(sim_world::ext::store::ExtStore)).expect("a world without one takes the extension store");
    // The small tick phases' stores (docs/engine/sim-world/sim-world.md, "The phase stores"):
    // each lives in its owning crate, and the tick steps the process's copy.
    w.attach(Box::new(sim_game::GameStore(Arc::clone(&sim_game::GAME)))).expect("a world without one takes the game store");
    w.attach(Box::new(sim_ai::guest::AiStore(Arc::clone(&sim_ai::guest::AI)))).expect("a world without one takes the AI store");
    w.attach(Box::new(sim_havok::activity::ActivityStore(Arc::clone(&sim_havok::activity::ACTIVITY)))).expect("a world without one takes the activity store");
    w.attach(Box::new(sim_sound::history::HistoryStore(Arc::clone(&sim_sound::history::HISTORY)))).expect("a world without one takes the sound history store");
    w.attach(Box::new(sim_players::screen::ScreenStore(Arc::clone(&sim_players::screen::SCREEN)))).expect("a world without one takes the screen store");
    w.attach(Box::new(sim_world::cache::CacheStore(Arc::clone(&sim_world::cache::CACHE)))).expect("a world without one takes the cache store");
    w.attach(Box::new(sim_world::net::NetStore(Arc::clone(&sim_world::net::NET)))).expect("a world without one takes the net store");
    // The games' stores behind the engine's seams
    // (`sim_objects::steps::register_store`): proxies of the stores the
    // process holds for their steps, so the world saves, hashes and restores
    // them in their kinds' places.
    for store in sim_objects::steps::shared_stores() {
        w.attach(store).expect("a world without one takes a game's store");
    }
    w
}

/// The process's world, over the process's tables ([`entries::SHARED`],
/// [`HAVOK_HEAP`]) and a fresh object table, which [`objects`] reaches.
pub static WORLD: LazyLock<Mutex<World>> = LazyLock::new(|| {
    Mutex::new(with_all_stores(
        Arc::clone(&entries::SHARED),
        Arc::clone(&OBJECT_TABLE),
        Arc::clone(&LIGHTS),
        Arc::clone(&SCRIPT_TABLE),
        Arc::clone(&HAVOK_HEAP),
        Arc::clone(&EFFECT_TABLE),
    ))
});

/// What [`WORLD`] holds during a `World` row, which runs on the real world
/// (`tick::ProcessWorld`): an empty world carrying the handles of the stores
/// held as shared tables (the objects, the effects and the lights), so a
/// reader that reaches them through `WORLD` finds the row's tables. The
/// players are held by value and are in the world the row has lent, which
/// the seam of its callouts receives (`Callouts::call`); `WORLD` has none of
/// them then, and a reader of them panics by name ([`with_players`]).
pub fn placeholder(real: &World) -> World {
    let mut w = World::new(1);
    if let Some(resources) = real.derived::<Arc<Mutex<ResourceState>>>() {
        w.hold_derived(Arc::clone(resources));
    }
    if let Some(events) = real.derived::<Arc<Mutex<EventPayloads>>>() {
        w.hold_derived(Arc::clone(events));
    }
    if let Some(names) = real.derived::<Arc<Mutex<GraphNames>>>() {
        w.hold_derived(Arc::clone(names));
    }
    if let Some(objects) = real.held::<SharedObjects>() {
        w.attach(Box::new(ObjectStore(Arc::clone(objects)))).expect("an empty world takes the objects store");
    }
    if let Some(effects) = real.held::<SharedEffects>() {
        w.attach(Box::new(sim_effects::table::EffectsStore(Arc::clone(effects))))
            .expect("a world without one takes the effects store");
    }
    if let Some(lights) = real.held::<SharedLights>() {
        w.attach(Box::new(LightsStore(Arc::clone(lights)))).expect("a world without one takes the lights store");
    }
    w
}

pub fn lock(w: &Mutex<World>) -> MutexGuard<'_, World> {
    w.lock().unwrap_or_else(|e| e.into_inner())
}

/// Decoded animation graph names held by the active World, including
/// while a native tick row borrows that World.
pub(crate) fn graph_names() -> Arc<Mutex<GraphNames>> {
    Arc::clone(lock(&WORLD).derived().expect("world holds animation graph names"))
}

pub(crate) fn animation_resources() -> Arc<Mutex<ResourceState>> {
    Arc::clone(lock(&WORLD).derived().expect("world holds animation resource state"))
}

pub(crate) fn animation_events() -> Arc<Mutex<EventPayloads>> {
    Arc::clone(lock(&WORLD).derived().expect("world holds animation event payloads"))
}

/// The process world's players state, for a reader between ticks (the
/// renderer, the HUD): the world's typed lookup under its lock. Not for a
/// `World` row, which holds the world lent to it ([`engine::sim_tick::WorldLend`]),
/// and not for a reader already inside [`lock`].
pub fn with_players<R>(f: impl FnOnce(&PlayersState) -> R) -> R {
    f(lock(&WORLD).get::<PlayersState>())
}

/// The world as the machine snapshot's section: saved with
/// `World::save`, loaded with `World::restore_into`.
pub struct SimWorld {
    world: &'static Mutex<World>,
}

impl SimWorld {
    pub fn process() -> Self {
        Self { world: &WORLD }
    }
}

impl Feature for SimWorld {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The native sim's World: its stores in one snapshot section")
            .always_on()
            .doc("docs/engine/sim-world/sim-world.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        let (save, load) = (self.world, self.world);
        b.snapshot(SnapshotPolicy::section(
            move || lock(save).save(),
            move |bytes, _| lock(load).restore_into(bytes).map_err(|e| format!("sim world: {e}")),
        ));
        Ok(())
    }
}

// The row seams (docs/engine/sim-world/sim-world-design.md, "Guest memory and the
// seams"): before a `Port` or `Guest` row the dirty slots of its stores go to
// the arena, and after it the stores it writes are read back. The driver
// calls these through `crate::tick::WorldSeam`.

/// What a row seam does for `store`: the stores the bridge holds are
/// scattered and imported; the rest live in the guest's arena only until
/// their slice moves them, so a seam has nothing to copy for them.
pub const fn seam_held(store: StoreId) -> bool {
    match store {
        StoreId::Objects | StoreId::Lights | StoreId::Effects | StoreId::Players | StoreId::Physics | StoreId::Game | StoreId::Ai => true,
        StoreId::Rng
        | StoreId::Anim
        | StoreId::Sound
        | StoreId::Scripts
        | StoreId::Ext
        | StoreId::Input
        | StoreId::Seats => false,
    }
}

/// Before a row: write the dirty slots of each held store in `stores` to
/// the arena and mark the store clean. A store with no dirty slot costs a
/// check. The Havok heap has no Rust writer yet, so it is never dirty and
/// has nothing to scatter. A fault is an arena that is not there, or a
/// table that disagrees with it: the first is returned after every store
/// has been tried, and the slots that did not go stay dirty.
pub fn scatter_dirty(stores: StoreSet, world: &World, m: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), MemFault> {
    scatter_stores(stores, world, m, false, false)
}

/// [`scatter_dirty`] for a callout. The players always go when declared. The
/// game's records and the lights go when the callee declares them
/// ([`StoreId::Game`], [`StoreId::Lights`]); a callee that names neither reads
/// the guest's copy, and what stayed dirty goes at the next seam row.
/// A callout that writes Seats keeps the live first-person block in the
/// arena. The shared random stream goes when the callee names it.
pub fn scatter_callout(
    callee: &engine::sim_tick::System,
    world: &World,
    m: &mut dyn guest_layout::memory::GuestMemory,
) -> Result<(), MemFault> {
    let stores = callee.seam_before();
    let live_seats = callee.writes.contains(StoreId::Seats) || engine::players_phases::row::keeps_live_block(callee.entry);
    let mut first = scatter_stores(stores, world, m, true, live_seats);
    if stores.contains(StoreId::Rng) {
        let sent = engine::players_seam::scatter_seed(&world.rng, m);
        if first.is_ok() {
            first = sent;
        }
    }
    first
}

/// The records the `World` rows leave dirty, back into the guest. The game's records
/// (`sim_game::rows`) and the lights go out before every seam row, whatever its sets: a
/// row that does not name the store can still be followed by a read of the guest's copy
/// (row 16, `lights`, is a `World` row, and the readers after it, the link `c2d00` and
/// the frame's light gather, read the array the row left). A callout sends a store when
/// its callee declares it ([`StoreId::Game`], [`StoreId::Lights`]), and what it leaves
/// dirty goes at the next seam row or the leave of the `World` row. A store with nothing
/// dirty costs a flag check, with no timer.
pub(crate) fn scatter_records(
    stores: StoreSet,
    callout: bool,
    m: &mut dyn guest_layout::memory::GuestMemory,
    game: &Mutex<sim_game::GameState>,
    lights: &Mutex<sim_objects::LightTable>,
) -> Result<(), MemFault> {
    let mut first = Ok(());
    if (!callout || stores.contains(StoreId::Game)) && sim_game::lock(game).dirty.any() {
        let _t = engine::seam_static!("world scatter game", "write", "").time();
        first = engine::game_seam::scatter(m, game);
    }
    if (!callout || stores.contains(StoreId::Lights)) && sim_objects::store::lock_lights(lights).is_dirty() {
        let _t = engine::seam_static!("world scatter lights", "write", "").time();
        let sent = scatter_lights(m, lights);
        if first.is_ok() {
            first = sent;
        }
    }
    first
}

fn scatter_stores(
    stores: StoreSet,
    world: &World,
    m: &mut dyn guest_layout::memory::GuestMemory,
    callout: bool,
    live_seats: bool,
) -> Result<(), MemFault> {
    let mut first = Ok(());
    let mut note = |r: Result<(), MemFault>| {
        if first.is_ok() {
            first = r;
        }
    };
    note(scatter_records(stores, callout, m, &sim_game::GAME, &LIGHTS));
    for store in stores.iter() {
        match store {
            StoreId::Objects => {
                let _t = engine::seam_static!("world scatter objects", "write", "").time();
                note(scatter_object_table(&mut *m, &objects()))
            }
            StoreId::Ai => {
                let _t = engine::seam_static!("world scatter ai", "write", "").time();
                // The blocks go with the arrays: a row that names the AI hands the guest all of it.
                let sent = sim_ai::guest::lock(&sim_ai::guest::AI)
                    .scatter(&mut *m)
                    .map_err(|f| MemFault { addr: f.addr, len: f.len as _, write: f.write });
                note(sent);
            }
            StoreId::Effects => {
                let _t = engine::seam_static!("world scatter effects", "write", "").time();
                let shared = effects();
                let t = sim_effects::table::lock(&shared);
                if t.is_dirty() {
                    let sent = t.scatter(&mut *m);
                    if sent.is_ok() {
                        t.clear_dirty();
                    }
                    note(sent);
                }
            }
            StoreId::Players => {
                let _t = engine::seam_static!("world scatter players", "write", "").time();
                let t = world.get::<PlayersState>();
                if callout || t.players.is_dirty() {
                    let sent = if live_seats {
                        t.scatter_records(&mut *m)
                    } else {
                        t.scatter(&mut *m)
                    };
                    if sent.is_ok() {
                        t.players.clear_dirty();
                    }
                    note(sent);
                }
            }
            _ => {}
        }
    }
    first
}

/// The objects store's half of [`scatter_dirty`]: the table's dirty slots
/// and block headers to the arena ([`ObjectTable::scatter_dirty_at`]), and
/// the table clean. The slots it left alone are not written, so their
/// pages stay unwritten for the callout's watched read
/// ([`import_object_table_watched`]). A guest call made outside a row seam
/// (the tick-end node matrices, `crate::tick`) brackets itself with this
/// and [`import_object_table_watched`].
pub fn scatter_object_table(m: &mut dyn guest_layout::memory::GuestMemory, objects: &Mutex<ObjectTable>) -> Result<(), MemFault> {
    sim_objects::store::scatter_objects_at(m, objects, "world seam")
}

/// After a row: read each held store in `stores` back from the arena. A
/// read replaces what the guest changed, which is right because the guest
/// was handed the truth before it ran; it leaves the store clean. The
/// objects' read takes the lights and effects arrays with them. The object
/// table and the effects array are read over the world's write watches, as
/// after a callout ([`import_object_table_watched`],
/// `crate::effect_writes::import_watched`): only what the guest wrote since
/// the last such read.
pub fn import_stores(stores: StoreSet, world: &mut World, m: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), MemFault> {
    if stores.contains(StoreId::Objects) {
        import_object_table_watched(&mut *m, &OBJECT_TABLE);
    }
    if stores.contains(StoreId::Objects) || stores.contains(StoreId::Effects) {
        import_effects_scattered(&mut *m);
    }
    if stores.contains(StoreId::Objects) || stores.contains(StoreId::Lights) {
        let _t = engine::seam_static!("world import lights", "read", "").time();
        crate::light_writes::import_watched(&mut *m, &LIGHTS);
    }
    if stores.contains(StoreId::Players) {
        import_players(world, m);
    }
    if stores.contains(StoreId::Ai) {
        let _t = engine::seam_static!("world import ai", "read", "").time();
        import_ai(m);
    }
    if stores.contains(StoreId::Physics) {
        let _t = engine::seam_static!("world import physics", "read", "bytes").time();
        crate::physics_writes::import(m, &mut lock_heap(&HAVOK_HEAP));
    }
    // The game store's records and the inputs of the `World` rows: the
    // players' globals and the engine's are among the inputs, so a row that
    // writes the players refreshes them too. A fault is returned.
    if stores.contains(StoreId::Game) || stores.contains(StoreId::Players) {
        let _t = engine::seam_static!("world import game", "read", "").time();
        engine::game_seam::import(m, &sim_game::GAME)?;
    }
    Ok(())
}

/// The envelope open's import of [`TICK_ENTRY`], as [`import_stores`] makes it, and the page
/// runs the players' and the game's reads came from (what the close asks the write watch about,
/// [`crate::envelope_watch`]).
pub fn import_tick_entry(world: &mut World, m: &mut dyn guest_layout::memory::GuestMemory) -> Result<Vec<(u32, u32)>, MemFault> {
    import_stores(StoreSet::of(&[StoreId::Objects]), world, &mut *m)?;
    let reads = crate::envelope_watch::Reads::new(&*m);
    import_players(world, &reads);
    {
        let _t = engine::seam_static!("world import game", "read", "").time();
        engine::game_seam::import(&reads, &sim_game::GAME)?;
    }
    Ok(reads.into_spans())
}

/// The envelope close's import of [`TICK_ENTRY`]: the objects (watched reads of their own), and
/// the players and the game records unless the guest wrote none of the bytes the open read them
/// from since ([`crate::envelope_watch::vouches`]), when the world already holds them.
pub fn import_tick_close(world: &mut World, m: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), MemFault> {
    import_stores(StoreSet::of(&[StoreId::Objects]), world, &mut *m)?;
    if crate::envelope_watch::vouches(&mut *m) {
        return Ok(());
    }
    import_players(world, &*m);
    let _t = engine::seam_static!("world import game", "read", "").time();
    engine::game_seam::import(&*m, &sim_game::GAME)
}

/// The effects table read back from the arena, after its own writes went
/// out: a row that leaves the table dirty (the effects walk's last delete,
/// a cleared chain head) has not yet handed the guest its writes, and a read
/// that took the guest's element for the truth would put a deleted effect
/// back, with the heads the delete cleared (the unlink then ran on it every
/// tick and freed whatever the stale locations' indices held).
pub(crate) fn import_effects_scattered(m: &mut dyn guest_layout::memory::GuestMemory) {
    {
        let shared = effects();
        let t = sim_effects::table::lock(&shared);
        if t.is_dirty() && t.scatter(&mut *m).is_ok() {
            t.clear_dirty();
        }
    }
    crate::effect_writes::import_watched(&mut *m, &EFFECT_TABLE);
}

/// Refresh the frame's players and the stores the object import carries.
/// Frame entry can run before the game timers exist, so it refreshes the
/// player store directly.
pub(crate) fn import_frame_tables(m: &mut dyn guest_layout::memory::GuestMemory, objects: &Mutex<ObjectTable>) {
    import_object_table_watched(&mut *m, objects);
    import_effects_scattered(&mut *m);
    crate::light_writes::import_watched(&mut *m, &LIGHTS);
    import_players(&mut lock(&WORLD), &*m);
}

fn import_players(world: &mut World, m: &dyn guest_layout::memory::GuestMemory) {
    let _t = engine::seam_static!("world import players", "read", "").time();
    engine::players_seam::refresh_players(world, m);
}

/// Whether the per-row check of the objects store is on
/// (`H2_OBJECTS_COMPARE`, docs/runtime/switches.md): at every `Port` or
/// `Guest` row's seam, [`check_objects_level`] runs.
pub fn objects_compare_on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("H2_OBJECTS_COMPARE").is_some_and(|v| v != "0"));
    *ON
}

/// The per-row compare of docs/engine/sim-world/sim-world-design.md, row O1: an
/// import of the arena equals the objects store, bit for bit, except what
/// the store changed since the arena last agreed (`ObjectTable::differences`).
/// A row that wrote objects in the arena without declaring `Objects` in its
/// `writes`, or a Rust writer that did not mark its slot, shows as a named
/// difference here. A difference panics with the row's name and the first
/// few. No map loaded (no array to import) is nothing to check.
pub fn check_objects_level(row: &str, m: &dyn guest_layout::memory::GuestMemory) {
    let Ok(Some(arena)) = sim_objects::ObjectTable::import(m) else { return };
    let shared = objects();
    let diffs = lock_objects(&shared).differences(&arena);
    if !diffs.is_empty() {
        let shown: Vec<_> = diffs.iter().take(5).cloned().collect();
        panic!("objects: at row {row} the arena and the store differ ({} in all): {}", diffs.len(), shown.join("; "));
    }
}

/// After a callout: read back what the callee writes. Unlike
/// [`import_stores`] it reads the object table alone (not the lights and
/// effects arrays), the players, and the shared random stream; the game
/// store's inputs are read when the row leaves. The object table, the
/// effects array and the AI's pools are read over their write watches
/// ([`import_object_table_watched`], `crate::effect_writes::import_watched`,
/// [`import_ai_watched`]): only what the guest wrote since the last such read.
pub fn import_callout(stores: StoreSet, world: &mut World, m: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), MemFault> {
    if stores.contains(StoreId::Objects) {
        import_object_table_watched(&mut *m, &OBJECT_TABLE);
    }
    if stores.contains(StoreId::Effects) {
        import_effects_scattered(&mut *m);
    }
    if stores.contains(StoreId::Ai) {
        import_ai_watched(&mut *m);
    }
    if stores.contains(StoreId::Lights) {
        let _t = engine::seam_static!("callout import lights", "read", "").time();
        crate::light_writes::import_watched(&mut *m, &LIGHTS);
    }
    let m: &dyn guest_layout::memory::GuestMemory = &*m;
    if stores.contains(StoreId::Players) {
        let _t = engine::seam_static!("callout import players", "read", "").time();
        engine::players_seam::refresh_players(world, m);
    }
    if stores.contains(StoreId::Rng) {
        world.rng = engine::players_seam::read_seed(m)?;
    }
    Ok(())
}

/// The stores a tick's first seam reads in whole: what the guest wrote
/// since the last tick (the loader, the frame loop, a hook), so the world
/// starts the tick equal to the arena.
pub const TICK_ENTRY: StoreSet = StoreSet::of(&[StoreId::Objects, StoreId::Players, StoreId::Game]);

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use sim_objects::{ObjectRecord, ObjectTable};

    use super::*;

    fn rec(addr: u32) -> ObjectRecord {
        ObjectRecord { flags: 3, kind: 1, cluster: 0, body_size: 2, body_addr: addr, body: vec![9, 8] }
    }

    /// The object pool is the world's objects section: a save carries it,
    /// a restore into another world puts it in that world's table, and
    /// the next handle after the restore is the one the saved table would
    /// hand out.
    #[test]
    fn the_world_saves_the_object_table_and_restores_it_into_its_table() {
        let a = Arc::new(Mutex::new(ObjectTable::default()));
        let sounds = || Arc::new(Mutex::new(entries::Table::guest()));
        let h = lock_objects(&a).alloc(rec(0x100)).unwrap();
        lock_objects(&a).alloc(rec(0x200)).unwrap();
        lock_objects(&a).delete(h).unwrap();
        let saved = with_tables(sounds(), Arc::clone(&a)).save();
        let b = Arc::new(Mutex::new(ObjectTable::default()));
        let mut world = with_tables(sounds(), Arc::clone(&b));
        assert_ne!(world.save(), saved);
        world.restore_into(&saved).unwrap();
        assert_eq!(lock_objects(&b).encode(), lock_objects(&a).encode());
        assert_eq!(world.save(), saved);
        assert_eq!(lock_objects(&b).alloc(rec(0x300)), lock_objects(&a).alloc(rec(0x300)));
    }

    /// A callout's import of the object table reads the held table in place
    /// when the guest allocated and freed nothing, and a whole import
    /// otherwise; either way the table is a whole import's.
    #[test]
    fn the_object_table_import_is_in_place_unless_the_guest_allocated() {
        use guest_layout::object::header;
        use guest_layout::{Object, ObjectHeader, ObjectType};
        use sim_objects::synth;

        let mut p = synth::Pool::new();
        p.add(0, 0xef62, ObjectType::Biped, header::ACTIVE | header::AWAKE);
        p.add(1, 0xef63, ObjectType::Scenery, header::ACTIVE);
        p.add(3, 0xef65, ObjectType::Weapon, header::ACTIVE);
        for slot in [0, 1, 3] {
            let h = p.header(slot);
            h.set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
        }
        p.free(2);
        let w = |p: &mut synth::Pool, at: u32, v: &[u8]| guest_layout::MemMut::write_bytes(&mut p.ram, synth::POOL + at, v).unwrap();
        w(&mut p, 0x34, &2i32.to_le_bytes());
        w(&mut p, 0x3c, &3i32.to_le_bytes());
        w(&mut p, 0x40, &0xef67u16.to_le_bytes());
        let table = Mutex::new(ObjectTable::default());
        import_object_table(&p.ram, &table);
        assert_eq!(lock_objects(&table).len(), 3);
        // A body written by a callee: read in place, equal to a whole import.
        let b = p.body(1);
        b.set(&mut p.ram, Object::HEALTH, 0.25).unwrap();
        import_object_table(&p.ram, &table);
        let full = ObjectTable::import(&p.ram).unwrap().unwrap();
        assert_eq!(lock_objects(&table).encode(), full.encode());
        // An object freed by the callee: followed in place, equal to a whole import.
        p.free(1);
        // The guest's delete lowers the scan start to the slot it freed: a
        // free slot below it is a corrupt array.
        w(&mut p, 0x34, &1i32.to_le_bytes());
        w(&mut p, 0x3c, &2i32.to_le_bytes());
        import_object_table(&p.ram, &table);
        assert_eq!(lock_objects(&table).len(), 2);
        assert_eq!(lock_objects(&table).encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
    }

    /// The light pool is the world's lights section, like the objects.
    #[test]
    fn the_world_saves_the_light_table_and_restores_it_into_its_table() {
        let sounds = || Arc::new(Mutex::new(entries::Table::guest()));
        let a = SharedLights::new(Mutex::new(sim_objects::LightTable::new(8, 0x696c)));
        let mut light = sim_objects::LightRecord::default();
        light.set_flags(2);
        let h = lock_lights(&a).alloc(light.clone()).unwrap();
        lock_lights(&a).alloc(light.clone()).unwrap();
        lock_lights(&a).delete(h).unwrap();
        let saved = with_stores(sounds(), SharedObjects::default(), Arc::clone(&a)).save();
        let b = SharedLights::new(Mutex::new(sim_objects::LightTable::new(8, 0x696c)));
        let mut world = with_stores(sounds(), SharedObjects::default(), Arc::clone(&b));
        assert_ne!(world.save(), saved);
        world.restore_into(&saved).unwrap();
        assert_eq!(lock_lights(&b).encode(), lock_lights(&a).encode());
        assert_eq!(world.save(), saved);
    }

    /// A light the effect update makes (an effect's light part:
    /// `LIGHT_CREATE` `0xc0350` inside the callout `0x1792b0`) is in the
    /// sim's table after the callout's seam, so the light walk's next
    /// scatter keeps it. Read without the lights, the table did not hold
    /// it, and the walk's scatter (every live light of the table, the
    /// bitmap rebuilt from them) freed the slot the guest had just filled.
    #[test]
    fn a_light_the_effect_update_makes_survives_the_light_walks_scatter() {
        use guest_layout::datum::DatumArray;
        use guest_layout::memory::{FlatMemory, GuestMemory};

        const ARRAY: u32 = 0x0058_0000;
        const SEED: u32 = 0x0057_0000;
        let mut m = FlatMemory::new(0x0040_0000, 0x0020_0000);
        m.set_u32(guest_layout::global::LIGHTS.base, ARRAY).unwrap();
        m.set_u32(guest_layout::points::RANDOM_SEEDS.base, SEED).unwrap();
        m.write(ARRAY - 0x100, b"lights\0").unwrap();
        let array = DatumArray::at(ARRAY);
        array.initialize_contiguous(&mut m, ARRAY - 0x100, 16, sim_objects::lights::STRIDE as i32, 0, 0).unwrap();
        array.make_valid(&mut m).unwrap();
        // A light the table already holds (the tick's first import).
        let lamp = array.new_datum(&mut m).unwrap().unwrap();
        let at = array.try_get(&m, lamp).unwrap().unwrap();
        m.set_u16(at + 2, 1).unwrap();
        import_lights(&m, &LIGHTS);

        // The callout: the update's light part makes a light in the array.
        let made = array.new_datum(&mut m).unwrap().unwrap();
        let callee = engine::effects_seam::rows::UPDATE;
        import_callout(callee.writes, &mut World::new(1), &mut m).unwrap();

        // The light walk updates the lamp (the table is dirty), and the next
        // seam scatters the table.
        {
            let mut t = lock_lights(&LIGHTS);
            let h = t.handle_at(lamp.index()).unwrap();
            t.get_mut(h).unwrap().set_u32(sim_objects::lights::field::CREATED, 7);
        }
        scatter_lights(&mut m, &LIGHTS).unwrap();

        assert!(
            array.try_get(&m, made).unwrap().is_some(),
            "the light the effect update made was freed by the scatter (callee writes {:?})",
            callee.writes
        );
        assert!(array.try_get(&m, lamp).unwrap().is_some());
        assert_eq!(lock_lights(&LIGHTS).len(), 2);
    }

    /// The players state is the world's players section: a save carries it,
    /// a restore into another world puts it in that world's state, and the
    /// next handle after the restore is the one the saved state would hand
    /// out.
    #[test]
    fn the_world_saves_the_players_and_restores_them_into_its_state() {
        use sim_players::Player;

        let sounds = || Arc::new(Mutex::new(entries::Table::guest()));
        let mut a = with_tables(sounds(), SharedObjects::default());
        let (first, _) = {
            let s = a.get_mut::<PlayersState>();
            (s.alloc(Player::default()).unwrap(), s.alloc(Player::default()).unwrap())
        };
        a.get_mut::<PlayersState>().delete(first).unwrap();
        a.get_mut::<PlayersState>().first_person.bytes[4] = 9;
        let saved = a.save();
        let mut b = with_tables(sounds(), SharedObjects::default());
        assert_ne!(b.save(), saved);
        b.restore_into(&saved).unwrap();
        assert_eq!(b.get::<PlayersState>().encode(), a.get::<PlayersState>().encode());
        assert_eq!(b.save(), saved);
        assert_eq!(
            b.get_mut::<PlayersState>().alloc(Player::default()),
            a.get_mut::<PlayersState>().alloc(Player::default())
        );
    }

    /// The typed lookup finds the store by its type, and a world without
    /// it panics by the type's name.
    #[test]
    #[should_panic(expected = "the world holds no store of type")]
    fn the_typed_lookup_panics_by_type_for_a_missing_store() {
        World::new(1).get::<PlayersState>();
    }

    /// The heap is the world's physics section, between the objects and
    /// the sounds: a save carries its bytes and a restore puts them in the
    /// other world's heap.
    #[test]
    fn the_world_saves_the_havok_heap_and_restores_it_into_its_heap() {
        use sim_havok::heap::{HEADER, HEAP_SIZE};
        let sounds = || Arc::new(Mutex::new(entries::Table::guest()));
        let mut bytes = vec![0; (HEADER + HEAP_SIZE) as usize];
        bytes[..4].copy_from_slice(&HEAP_SIZE.to_le_bytes());
        bytes[0x40] = 7;
        let a = Arc::new(Mutex::new(Heap { globals: [0x0080_0000, 0, 2, 0, 0, 0, 0], bytes }));
        let saved = with_all_stores(sounds(), SharedObjects::default(), SharedLights::default(), SharedScripts::default(), Arc::clone(&a), SharedEffects::default()).save();
        let b = SharedHeap::default();
        let mut world = with_all_stores(sounds(), SharedObjects::default(), SharedLights::default(), SharedScripts::default(), Arc::clone(&b), SharedEffects::default());
        assert_ne!(world.save(), saved);
        world.restore_into(&saved).unwrap();
        assert_eq!(*lock_heap(&b), *lock_heap(&a));
        assert_eq!(world.save(), saved);
    }
}
