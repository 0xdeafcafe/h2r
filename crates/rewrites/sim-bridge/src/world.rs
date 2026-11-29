//! The process's `World` (docs/engine/sim-world.md, "Store slots"): it
//! holds the sound table's `Sounds` as its sound store, the object
//! table as its objects store, the players state as its players store and
//! the Havok heap as its physics store, and its save is the one snapshot section of
//! the native sim's state. `World::save` is
//! the format; no store saves itself elsewhere.

use std::any::Any;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use guest_layout::memory::MemFault;
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};
use sim_objects::{EffectTable, LightTable, ObjectTable};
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

/// The shared object table: the pool is the truth for the objects array,
/// and the world saves it in its objects section. The process's table is
/// the one its [`WORLD`] holds ([`objects`]).
pub type SharedObjects = Arc<Mutex<ObjectTable>>;

/// The object table the process's [`WORLD`] holds as its objects store
/// (`World::get`), for the writers and the render readers that run outside
/// a tick row. The World's lock is held only to take the handle.
pub fn objects() -> SharedObjects {
    Arc::clone(lock(&WORLD).get::<SharedObjects>().expect("the process's World holds the objects store"))
}

pub fn lock_objects(t: &Mutex<ObjectTable>) -> MutexGuard<'_, ObjectTable> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// Read the guest's objects array into `objects` (docs/engine/sim-world.md,
/// "Store slots"): the table the world holds is the arena's live objects.
/// No map loaded, or the global unreadable, leaves an empty table. An array
/// that disagrees with itself is a bug in the writer that left it so.
pub fn import_objects(m: &(impl guest_layout::Mem + ?Sized), objects: &Mutex<ObjectTable>) {
    let table = match ObjectTable::import(m) {
        Ok(Some(t)) => t,
        Ok(None) | Err(sim_objects::ImportError::Fault(_)) => ObjectTable::default(),
        Err(e) => panic!("objects: the guest's objects array is corrupt: {e:?}"),
    };
    *lock_objects(objects) = table;
    import_lights(m, &LIGHT_TABLE);
    import_effects(m, &EFFECT_TABLE);
}

/// The shared light table: the pool is the truth for the lights array, and
/// the world saves it in its lights section.
pub type SharedLights = Arc<Mutex<LightTable>>;

/// The process's light table.
pub static LIGHT_TABLE: LazyLock<SharedLights> = LazyLock::new(SharedLights::default);

pub fn lock_lights(t: &Mutex<LightTable>) -> MutexGuard<'_, LightTable> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// Read the guest's lights array into `lights`, as [`import_objects`] does
/// for the objects: no map loaded leaves an empty table.
pub fn import_lights(m: &(impl guest_layout::Mem + ?Sized), lights: &Mutex<LightTable>) {
    let table = match LightTable::import(m) {
        Ok(Some(t)) => t,
        Ok(None) | Err(sim_objects::ImportError::Fault(_)) => LightTable::default(),
        Err(e) => panic!("lights: the guest's lights array is corrupt: {e:?}"),
    };
    *lock_lights(lights) = table;
}

/// The light table as the world's lights store; a restore puts the decoded
/// pool in the table, like [`ObjectStore`].
pub struct LightStore(pub SharedLights);

impl Store for LightStore {
    fn kind(&self) -> u16 {
        kind::LIGHTS
    }
    fn version(&self) -> u16 {
        LightTable::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock_lights(&self.0).encode()
    }
    fn section_hash(&self) -> u64 {
        lock_lights(&self.0).section_hash()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(lock_lights(&self.0).decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(table) = state.downcast::<LightTable>() {
            *lock_lights(&self.0) = *table;
        }
    }
}

/// The shared effect table: the pool is the truth for the effects array
/// (`[4ea93c]`), and the world saves it in its effects section.
pub type SharedEffects = Arc<Mutex<EffectTable>>;

/// The process's effect table.
pub static EFFECT_TABLE: LazyLock<SharedEffects> = LazyLock::new(SharedEffects::default);

pub fn lock_effects(t: &Mutex<EffectTable>) -> MutexGuard<'_, EffectTable> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// Read the guest's effects array into `effects`, as [`import_lights`]
/// does for the lights: no map loaded leaves an empty table.
pub fn import_effects(m: &(impl guest_layout::Mem + ?Sized), effects: &Mutex<EffectTable>) {
    let table = match EffectTable::import(m) {
        Ok(Some(t)) => t,
        Ok(None) | Err(sim_objects::ImportError::Fault(_)) => EffectTable::default(),
        Err(e) => panic!("effects: the guest's effects array is corrupt: {e:?}"),
    };
    *lock_effects(effects) = table;
}

/// The effect table as the world's effects store, like [`LightStore`].
pub struct EffectStore(pub SharedEffects);

impl Store for EffectStore {
    fn kind(&self) -> u16 {
        kind::EFFECTS
    }
    fn version(&self) -> u16 {
        EffectTable::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock_effects(&self.0).encode()
    }
    fn section_hash(&self) -> u64 {
        lock_effects(&self.0).section_hash()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(lock_effects(&self.0).decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(table) = state.downcast::<EffectTable>() {
            *lock_effects(&self.0) = *table;
        }
    }
}

/// The object table as the world's objects store. A restore puts the
/// decoded pool in the table; the guest arena comes back with the machine
/// snapshot it was taken with, so the two halves are one checkpoint
/// (docs/engine/sim-world.md, "Store slots").
pub struct ObjectStore(pub SharedObjects);

impl Store for ObjectStore {
    fn kind(&self) -> u16 {
        kind::OBJECTS
    }
    fn version(&self) -> u16 {
        ObjectTable::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock_objects(&self.0).encode()
    }
    fn section_hash(&self) -> u64 {
        lock_objects(&self.0).section_hash()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(lock_objects(&self.0).decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(table) = state.downcast::<ObjectTable>() {
            *lock_objects(&self.0) = *table;
        }
    }
    fn handle(&self) -> Option<&dyn Any> {
        Some(&self.0)
    }
}

/// The shared players state: the pool is the truth for the players array,
/// their globals and the first-person blocks, and the world saves it in its
/// players section.
pub type SharedPlayers = Arc<Mutex<PlayersState>>;

/// The process's players state.
pub static PLAYERS_STATE: LazyLock<SharedPlayers> = LazyLock::new(SharedPlayers::default);

pub fn lock_players(t: &Mutex<PlayersState>) -> MutexGuard<'_, PlayersState> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// Read the guest's players array, globals and first-person block into
/// `players` (docs/engine/sim-world.md, "The players store"). No game
/// initialised, or the globals unreadable, leaves an empty state. An array
/// that disagrees with itself is a bug in the writer that left it so.
pub fn import_players(m: &(impl guest_layout::Mem + ?Sized), players: &Mutex<PlayersState>) {
    let state = match PlayersState::import(m) {
        Ok(Some(s)) => s,
        Ok(None) | Err(sim_players::ImportError::Fault(_)) => PlayersState::default(),
        Err(e) => panic!("players: the guest's players array is corrupt: {e:?}"),
    };
    *lock_players(players) = state;
}

/// The players state as the world's players store. A restore puts the
/// decoded state in the shared one; the guest arena comes back with the
/// machine snapshot it was taken with, so the two halves are one checkpoint.
pub struct PlayersStore(pub SharedPlayers);

impl Store for PlayersStore {
    fn kind(&self) -> u16 {
        kind::PLAYERS
    }
    fn version(&self) -> u16 {
        PlayersState::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock_players(&self.0).encode()
    }
    fn section_hash(&self) -> u64 {
        lock_players(&self.0).section_hash()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(PlayersState::decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(state) = state.downcast::<PlayersState>() {
            *lock_players(&self.0) = *state;
        }
    }
}

/// The shared Havok heap (docs/engine/sim-world.md, "The physics heap").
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
    let Some(h) = Heap::import(read) else {
        panic!("physics: the Havok heap at [{:#x}] is unreadable or not retail's size", sim_havok::heap::BASE_GLOBAL);
    };
    *lock_heap(heap) = h;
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
            *lock_heap(&self.0) = *heap;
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
    with_stores(sounds, objects, SharedLights::default(), SharedPlayers::default())
}

/// A world that holds `sounds`, `objects`, `lights` and `players` as its stores.
pub fn with_stores(sounds: Shared, objects: SharedObjects, lights: SharedLights, players: SharedPlayers) -> World {
    with_all_stores(sounds, objects, lights, players, SharedScripts::default(), SharedHeap::default(), SharedEffects::default())
}

/// A world that holds every store: `sounds`, `objects`, `lights`,
/// `players`, `scripts`, `heap` and `effects`.
pub fn with_all_stores(
    sounds: Shared,
    objects: SharedObjects,
    lights: SharedLights,
    players: SharedPlayers,
    scripts: SharedScripts,
    heap: SharedHeap,
    effects: SharedEffects,
) -> World {
    let mut w = World::new(1);
    w.attach(Box::new(ScriptStore(scripts))).expect("a world without one takes the scripts store");
    w.attach(Box::new(EffectStore(effects))).expect("a world without one takes the effects store");
    w.attach(Box::new(LightStore(lights))).expect("a world without one takes the lights store");
    w.attach(Box::new(PlayersStore(players))).expect("a world without one takes the players store");
    w.attach(Box::new(ObjectStore(objects))).expect("an empty world takes the objects store");
    w.attach(Box::new(PhysicsStore(heap))).expect("a world without one takes the physics store");
    w.attach(Box::new(SoundStore(sounds))).expect("a world without one takes the sound store");
    w.attach(Box::new(sim_world::ext::store::ExtStore)).expect("a world without one takes the extension store");
    // The small tick phases' stores (docs/engine/sim-world.md, "The phase stores"):
    // each lives in its owning crate, and the tick steps the process's copy.
    w.attach(Box::new(sim_game::GameStore(Arc::clone(&sim_game::GAME)))).expect("a world without one takes the game store");
    w.attach(Box::new(sim_havok::activity::ActivityStore(Arc::clone(&sim_havok::activity::ACTIVITY)))).expect("a world without one takes the activity store");
    w.attach(Box::new(sim_sound::history::HistoryStore(Arc::clone(&sim_sound::history::HISTORY)))).expect("a world without one takes the sound history store");
    w.attach(Box::new(sim_players::screen::ScreenStore(Arc::clone(&sim_players::screen::SCREEN)))).expect("a world without one takes the screen store");
    w.attach(Box::new(sim_world::cache::CacheStore(Arc::clone(&sim_world::cache::CACHE)))).expect("a world without one takes the cache store");
    w.attach(Box::new(sim_world::net::NetStore(Arc::clone(&sim_world::net::NET)))).expect("a world without one takes the net store");
    w
}

/// The process's world, over the process's tables ([`entries::SHARED`],
/// [`HAVOK_HEAP`]) and a fresh object table, which [`objects`] reaches.
pub static WORLD: LazyLock<Mutex<World>> = LazyLock::new(|| {
    Mutex::new(with_all_stores(
        Arc::clone(&entries::SHARED),
        SharedObjects::default(),
        Arc::clone(&LIGHT_TABLE),
        Arc::clone(&PLAYERS_STATE),
        Arc::clone(&SCRIPT_TABLE),
        Arc::clone(&HAVOK_HEAP),
        Arc::clone(&EFFECT_TABLE),
    ))
});

pub fn lock(w: &Mutex<World>) -> MutexGuard<'_, World> {
    w.lock().unwrap_or_else(|e| e.into_inner())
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
            .doc("docs/engine/sim-world.md")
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

// The row seams (docs/engine/sim-world-design.md, "Guest memory and the
// seams"): before a `Port` or `Guest` row the dirty slots of its stores go to
// the arena, and after it the stores it writes are read back. The driver
// calls these through `crate::tick::WorldSeam`.

/// What a row seam does for `store`: the stores the bridge holds are
/// scattered and imported; the rest live in the guest's arena only until
/// their slice moves them, so a seam has nothing to copy for them.
pub const fn seam_held(store: StoreId) -> bool {
    match store {
        StoreId::Objects | StoreId::Lights | StoreId::Effects | StoreId::Players | StoreId::Physics | StoreId::Game => true,
        StoreId::Rng
        | StoreId::Anim
        | StoreId::Sound
        | StoreId::Ai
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
pub fn scatter_dirty(stores: StoreSet, m: &mut dyn guest_layout::memory::GuestMemory) -> Result<(), MemFault> {
    let mut first = Ok(());
    let mut note = |r: Result<(), MemFault>| {
        if first.is_ok() {
            first = r;
        }
    };
    // The `World` rows' records (`sim_game::rows`) go out before every seam
    // row, whatever its sets: a row that does not name the game store can
    // still be followed by a read of the guest's copy.
    note(engine::game_seam::scatter(m, &sim_game::GAME));
    for store in stores.iter() {
        match store {
            StoreId::Objects => {
                let shared = objects();
                let t = lock_objects(&shared);
                if t.is_dirty() {
                    let sent = t.scatter(&mut *m);
                    if sent.is_ok() {
                        t.clear_dirty();
                    }
                    note(sent);
                }
            }
            StoreId::Lights => {
                let t = lock_lights(&LIGHT_TABLE);
                if t.is_dirty() {
                    let sent = t.scatter(&mut *m);
                    if sent.is_ok() {
                        t.clear_dirty();
                    }
                    note(sent);
                }
            }
            StoreId::Effects => {
                let t = lock_effects(&EFFECT_TABLE);
                if t.is_dirty() {
                    let sent = t.scatter(&mut *m);
                    if sent.is_ok() {
                        t.clear_dirty();
                    }
                    note(sent);
                }
            }
            StoreId::Players => {
                let t = lock_players(&PLAYERS_STATE);
                if t.players.is_dirty() {
                    let sent = t.scatter(&mut *m);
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

/// After a row: read each held store in `stores` back from the arena. An
/// import replaces the store's slots, which is right because the guest was
/// handed the truth before it ran; it leaves the store clean. The objects'
/// import reads the lights and effects arrays with them.
pub fn import_stores(stores: StoreSet, m: &dyn guest_layout::memory::GuestMemory) -> Result<(), MemFault> {
    if stores.contains(StoreId::Objects) {
        import_objects(m, &objects());
    } else {
        if stores.contains(StoreId::Lights) {
            import_lights(m, &LIGHT_TABLE);
        }
        if stores.contains(StoreId::Effects) {
            import_effects(m, &EFFECT_TABLE);
        }
    }
    if stores.contains(StoreId::Players) {
        import_players(m, &PLAYERS_STATE);
    }
    if stores.contains(StoreId::Physics) {
        import_heap(m, &HAVOK_HEAP);
    }
    // The game store's records and the inputs of the `World` rows: the
    // players' globals and the engine's are among the inputs, so a row that
    // writes the players refreshes them too. A fault is returned.
    if stores.contains(StoreId::Game) || stores.contains(StoreId::Players) {
        engine::game_seam::import(m, &sim_game::GAME)?;
    }
    Ok(())
}

/// Whether the per-row check of the objects store is on
/// (`H2_OBJECTS_COMPARE`, docs/runtime/switches.md): at every `Port` or
/// `Guest` row's seam, [`check_objects_level`] runs.
pub fn objects_compare_on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("H2_OBJECTS_COMPARE").is_some_and(|v| v != "0"));
    *ON
}

/// The per-row compare of docs/engine/sim-world-design.md, row O1: an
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

    /// The light pool is the world's lights section, like the objects.
    #[test]
    fn the_world_saves_the_light_table_and_restores_it_into_its_table() {
        let sounds = || Arc::new(Mutex::new(entries::Table::guest()));
        let a = SharedLights::new(Mutex::new(LightTable::new(8, 0x696c)));
        let mut light = sim_objects::LightRecord::default();
        light.set_flags(2);
        let h = lock_lights(&a).alloc(light.clone()).unwrap();
        lock_lights(&a).alloc(light.clone()).unwrap();
        lock_lights(&a).delete(h).unwrap();
        let saved = with_stores(sounds(), SharedObjects::default(), Arc::clone(&a), SharedPlayers::default()).save();
        let b = SharedLights::new(Mutex::new(LightTable::new(8, 0x696c)));
        let mut world = with_stores(sounds(), SharedObjects::default(), Arc::clone(&b), SharedPlayers::default());
        assert_ne!(world.save(), saved);
        world.restore_into(&saved).unwrap();
        assert_eq!(lock_lights(&b).encode(), lock_lights(&a).encode());
        assert_eq!(world.save(), saved);
    }

    /// The players state is the world's players section: a save carries it,
    /// a restore into another world puts it in that world's state, and the
    /// next handle after the restore is the one the saved state would hand
    /// out.
    #[test]
    fn the_world_saves_the_players_and_restores_them_into_its_state() {
        use sim_players::{Player, PlayersState};

        let a = Arc::new(Mutex::new(PlayersState::default()));
        let sounds = || Arc::new(Mutex::new(entries::Table::guest()));
        let objects = || Arc::new(Mutex::new(ObjectTable::default()));
        let (first, _) = {
            let mut s = lock_players(&a);
            (s.alloc(Player::default()).unwrap(), s.alloc(Player::default()).unwrap())
        };
        lock_players(&a).delete(first).unwrap();
        lock_players(&a).first_person.bytes[4] = 9;
        let saved = with_stores(sounds(), objects(), SharedLights::default(), Arc::clone(&a)).save();
        let b = Arc::new(Mutex::new(PlayersState::default()));
        let mut world = with_stores(sounds(), objects(), SharedLights::default(), Arc::clone(&b));
        assert_ne!(world.save(), saved);
        world.restore_into(&saved).unwrap();
        assert_eq!(lock_players(&b).encode(), lock_players(&a).encode());
        assert_eq!(world.save(), saved);
        assert_eq!(
            lock_players(&b).alloc(Player::default()),
            lock_players(&a).alloc(Player::default())
        );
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
        let a = Arc::new(Mutex::new(Heap { globals: [0x0080_0000, 0, 2, 0, 0, 0], bytes }));
        let saved = with_all_stores(sounds(), SharedObjects::default(), SharedLights::default(), SharedPlayers::default(), SharedScripts::default(), Arc::clone(&a), SharedEffects::default()).save();
        let b = SharedHeap::default();
        let mut world = with_all_stores(sounds(), SharedObjects::default(), SharedLights::default(), SharedPlayers::default(), SharedScripts::default(), Arc::clone(&b), SharedEffects::default());
        assert_ne!(world.save(), saved);
        world.restore_into(&saved).unwrap();
        assert_eq!(*lock_heap(&b), *lock_heap(&a));
        assert_eq!(world.save(), saved);
    }
}
