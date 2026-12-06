//! The native simulation's world (docs/rewrites/sim-world/sim-world.md): salted slot
//! pools, a canonical save and restore, an incremental hash and the shared
//! RNG stream. Pure: no guest memory, no tags, no hooks.
//!
//! Float rules are `sim-core`'s: `clippy.toml` bans `mul_add`.
#![deny(clippy::disallowed_methods)]

pub mod cache;
pub mod ext;
pub mod hash;
pub mod net;
pub mod pool;
pub mod rng;
pub mod save;
pub mod schedule;

pub use hash::Fnv64;
pub use pool::{Handle, Pool, Record, Source, StaleHandle};
pub use rng::Rng;
pub use save::{BUILD_STAMP, Reader, RestoreError, Writer};
pub use schedule::{
    Access, ApplyInput, CONTROL_BYTES, DecodeError, ENTRIES, ENTRY_BYTES, EVENT_BYTES, EVENTS, PROFILE_BYTES, SetChange,
    StoreId, StoreSet, Tick, TickInput,
};

use std::any::Any;
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

/// The map epoch: moves each time a map is disposed or a BSP deactivated
/// (docs/rewrites/engine/world-teardown.md, "Stores"). A projection of a map's data
/// (a tag view, a clip, a decoded BSP) keys on it and is dropped when it
/// moves. A process counter, not a saved field: the projections it guards
/// are process-wide, and a restore does not change which map is loaded.
static MAP_EPOCH: AtomicU64 = AtomicU64::new(0);

/// The current map epoch.
pub fn map_epoch() -> u64 {
    MAP_EPOCH.load(Ordering::Acquire)
}

/// Moves the map epoch on and returns it. Called by `dispose_map` and
/// `deactivate_bsp`, once each, before the derived caches drop.
pub fn bump_map_epoch() -> u64 {
    MAP_EPOCH.fetch_add(1, Ordering::AcqRel) + 1
}

/// A store's reaction to the four lifecycle drivers (`0x137ca0`, `0x137d00`,
/// `0x137d40`, `0x137da0`). Each defaults to nothing; a store implements the
/// ones its table row has a callback for. The driver calls them in retail's
/// row order.
pub trait Lifecycle {
    fn new_map(&mut self) {}
    fn dispose_map(&mut self) {}
    fn activate_bsp(&mut self) {}
    fn deactivate_bsp(&mut self) {}
}

/// Section kinds, in the order sections are saved and hashed. A store
/// that is not filled yet has a reserved kind and writes no section.
pub mod kind {
    pub const RNG: u16 = 1;
    pub const OBJECTS: u16 = 2;
    /// Reserved for the Havok heap (docs/rewrites/sim-havok/sim-rewrite-havok.md): a
    /// byte store whose allocation order is part of its state.
    pub const PHYSICS: u16 = 3;
    pub const ANIM: u16 = 4;
    pub const PLAYERS: u16 = 5;
    pub const SOUND: u16 = 6;
    pub const EFFECTS: u16 = 7;
    pub const AI: u16 = 8;
    pub const SCRIPTS: u16 = 9;
    /// The extension records (rules VM state, Forge state) and their
    /// checkpoint slot copies ([`crate::ext`]).
    pub const EXT: u16 = 10;
    /// The lights datum array (`sim_objects::lights::LightTable`).
    pub const LIGHTS: u16 = 11;
    /// The game state (`sim_game::GameState`): results, game over, timers,
    /// the timed block, the save policy and the cluster sets.
    pub const GAME: u16 = 12;
    /// The physics activity pool (`sim_havok::activity`).
    pub const ACTIVITY: u16 = 13;
    /// The sound tags' history counters (`sim_sound::history`).
    pub const SOUND_HISTORY: u16 = 14;
    /// The screen records and the recording playbacks (`sim_players::screen`).
    pub const SCREEN: u16 = 15;
    /// The resource cache's requests (`sim_world::cache`).
    pub const CACHE: u16 = 16;
    /// The net levels (`sim_world::net`).
    pub const NET: u16 = 17;
    /// The particle, emitter and particle system pools
    /// (`sim_effects::particle::table`).
    pub const PARTICLES: u16 = 18;
    /// The Halo 1 physics state of the objects whose definition names an
    /// `h1mv` entry (`sim_h1::H1Store`, docs/rewrites/h1-physics.md).
    pub const H1: u16 = 19;
    /// The first kind a game's crate takes for its own section
    /// (docs/dev/multi-game.md); a game's kind is an offset from here, and
    /// kinds `20` to `63` are reserved for them.
    pub const GAME_FIRST: u16 = 20;
    /// The test store; the one store wave 1 fills.
    pub const PROBE: u16 = 0x100;
}

/// Slots in the probe pool.
pub const PROBE_CAPACITY: u32 = 64;
/// Name seed of the probe pool's first salt (`name[0..2] | 0x8000`).
pub const PROBE_NAME: u16 = 0x7072;

/// The test store's record: `value` and `name` are simulation state;
/// `scratch` is derived state a rebuild recomputes, so it is neither saved
/// nor hashed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub value: u64,
    pub name: u16,
    pub scratch: u32,
}

impl Record for Probe {
    fn write(&self, w: &mut Writer) {
        w.u64(self.value);
        w.u16(self.name);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        Ok(Self { value: r.u64()?, name: r.u16()?, scratch: 0 })
    }
}

/// A subsystem's store held by the world through its section: a crate
/// that depends on this one (sound) owns the type, the world saves,
/// hashes and restores it in its kind's place.
pub trait Store: Send {
    /// The section kind ([`kind`]).
    fn kind(&self) -> u16;
    fn version(&self) -> u16;
    /// The section's canonical bytes.
    fn encode(&self) -> Vec<u8>;
    fn section_hash(&self) -> u64 {
        Fnv64::of(&self.encode())
    }
    /// A saved section checked and decoded; nothing changes yet.
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError>;
    /// Put in what [`Store::decode`] returned.
    fn install(&mut self, state: Box<dyn Any + Send>);
    /// The shared handle this store keeps its state in (an
    /// `Arc<Mutex<T>>`), for [`World::held`]; a store with no shared handle
    /// answers `None`.
    fn handle(&self) -> Option<&dyn Any> {
        None
    }
    /// The store as `Any`, so a system can reach its typed handle through
    /// [`World::store_mut`]. A store no system reaches by type keeps this.
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        None
    }
    /// The store as `Any`, for [`World::get`].
    fn as_any(&self) -> Option<&dyn Any> {
        None
    }
}

/// The world: every store, then the RNG. Fields are public; a `&mut`
/// borrow of a pool invalidates its cached section hash.
pub struct World {
    pub rng: Rng,
    pub probe: Pool<Probe>,
    /// What the tick's rows read of the update record, set by the driver's
    /// seam before the row ([`TickInput`]). Derived: not saved, not hashed.
    pub input: TickInput,
    /// The subsystems' stores ([`Store`]), in kind order.
    stores: Vec<Box<dyn Store>>,
    /// Decoded projections of external data, rebuilt when their source changes.
    derived: Vec<Box<dyn Any + Send>>,
    /// Cached `sim_hash`, cleared by anything that can change a section.
    rng_hash: Cell<Option<(u32, u64)>>,
}

impl Default for World {
    fn default() -> Self {
        Self::new(1)
    }
}

impl World {
    /// An empty world whose RNG starts at `seed`.
    pub fn new(seed: u32) -> Self {
        Self {
            rng: Rng::new(seed),
            probe: Pool::new(PROBE_CAPACITY, PROBE_NAME),
            input: TickInput::default(),
            stores: Vec::new(),
            derived: Vec::new(),
            rng_hash: Cell::new(None),
        }
    }

    /// The map epoch ([`map_epoch`]).
    pub fn map_epoch(&self) -> u64 {
        map_epoch()
    }

    /// Hold `store` in its kind's place. A kind already held, or one that
    /// is not a subsystem's between the RNG and the probe, is refused.
    pub fn attach(&mut self, store: Box<dyn Store>) -> Result<(), RestoreError> {
        let k = store.kind();
        if k <= kind::RNG || k >= kind::PROBE || self.stores.iter().any(|s| s.kind() == k) {
            return Err(RestoreError::Corrupt { kind: k, what: "store kind taken or reserved" });
        }
        let at = self.stores.partition_point(|s| s.kind() < k);
        self.stores.insert(at, store);
        Ok(())
    }

    /// Hold a typed projection outside the save and hash. The projection
    /// tracks changes to its source, including replacement on restore.
    pub fn hold_derived<T: Any + Send>(&mut self, value: T) {
        assert!(self.derived::<T>().is_none());
        self.derived.push(Box::new(value));
    }

    pub fn derived<T: Any>(&self) -> Option<&T> {
        self.derived.iter().find_map(|value| value.downcast_ref::<T>())
    }

    /// The typed handle a held store keeps its state in: `T` is the
    /// handle's own type (`Arc<Mutex<ObjectTable>>` for the objects), so
    /// a system reaches the store the World holds without a process static.
    /// `None` when no held store has a handle of that type.
    pub fn held<T: Any>(&self) -> Option<&T> {
        self.stores.iter().find_map(|s| s.handle()?.downcast_ref::<T>())
    }

    /// The store of `kind`, mutably, if one is held.
    pub fn store_mut(&mut self, k: u16) -> Option<&mut dyn Store> {
        self.stores.iter_mut().find(|s| s.kind() == k).map(|s| &mut **s as &mut dyn Store)
    }

    /// The held store of type `S`: the typed lookup a system reaches its
    /// store by, with no lock. A store the world does not hold, or that
    /// does not expose itself ([`Store::as_any`]), panics with the type's name.
    pub fn get<S: Any>(&self) -> &S {
        self.stores
            .iter()
            .find_map(|s| s.as_any()?.downcast_ref::<S>())
            .unwrap_or_else(|| panic!("the world holds no store of type {}", std::any::type_name::<S>()))
    }

    /// [`World::get`], mutably.
    pub fn get_mut<S: Any>(&mut self) -> &mut S {
        self.stores
            .iter_mut()
            .find_map(|s| s.as_any_mut()?.downcast_mut::<S>())
            .unwrap_or_else(|| panic!("the world holds no store of type {}", std::any::type_name::<S>()))
    }

    /// The store of `kind`, if one is held.
    pub fn store(&self, k: u16) -> Option<&dyn Store> {
        self.stores.iter().find(|s| s.kind() == k).map(|s| &**s)
    }

    /// The canonical bytes: magic, build stamp, then one section per
    /// filled store in kind order (`u16 kind | u16 version | u32 len |
    /// bytes`). Derived and static state is not in them.
    pub fn save(&self) -> Vec<u8> {
        let mut w = Writer::new();
        save::write_header(&mut w);
        for (kind, version, bytes) in self.sections() {
            w.u16(kind);
            w.u16(version);
            w.u32(bytes.len() as u32);
            w.bytes(&bytes);
        }
        w.finish()
    }

    /// A world from saved bytes. A save from another build stamp is refused
    /// by name; any other fault is a typed error. Nothing is built unless
    /// the whole save is valid. A fresh world holds no subsystem store, so
    /// a save with one is refused as [`RestoreError::UnknownKind`]; restore
    /// it into a world that holds the store ([`World::restore_into`]).
    pub fn restore(bytes: &[u8]) -> Result<World, RestoreError> {
        let mut world = World::new(1);
        world.restore_into(bytes)?;
        Ok(world)
    }

    /// Replace this world's state with a saved one: the RNG, the probe and
    /// every held store. A held store the save lacks is
    /// [`RestoreError::MissingSection`]. On any error `self` is left
    /// exactly as it was.
    pub fn restore_into(&mut self, bytes: &[u8]) -> Result<(), RestoreError> {
        let mut r = Reader::new(bytes);
        save::read_header(&mut r)?;
        let mut last = 0u16;
        let (mut rng, mut probe) = (None, None);
        let mut states: Vec<(usize, Box<dyn Any + Send>)> = Vec::new();
        while !r.is_empty() {
            let kind = r.u16()?;
            let version = r.u16()?;
            let len = r.u32()? as usize;
            let body = r.take(len)?;
            if kind <= last {
                return Err(RestoreError::SectionOrder { kind });
            }
            last = kind;
            match kind {
                kind::RNG => rng = Some(Rng::decode(version, body)?),
                kind::PROBE => {
                    probe = Some(Pool::decode(kind::PROBE, PROBE_CAPACITY, PROBE_NAME, version, body)?);
                }
                other => {
                    let Some(at) = self.stores.iter().position(|s| s.kind() == other) else {
                        return Err(RestoreError::UnknownKind { kind: other });
                    };
                    states.push((at, self.stores[at].decode(version, body)?));
                }
            }
        }
        let rng = rng.ok_or(RestoreError::MissingSection { kind: kind::RNG })?;
        let probe = probe.ok_or(RestoreError::MissingSection { kind: kind::PROBE })?;
        if let Some((_, s)) = self.stores.iter().enumerate().find(|(i, _)| !states.iter().any(|(at, _)| at == i)) {
            return Err(RestoreError::MissingSection { kind: s.kind() });
        }
        self.rng = rng;
        self.probe = probe;
        self.rng_hash.set(None);
        for (at, state) in states {
            self.stores[at].install(state);
        }
        Ok(())
    }

    /// fnv64 over `(kind, version, section hash)` for each section in
    /// order. A pool caches its section hash until a `&mut` borrow, so a
    /// tick that touches one store re-encodes only that store.
    pub fn sim_hash(&self) -> u64 {
        let mut h = Fnv64::new();
        for (kind, version, hash) in self.section_hashes() {
            h.u16(kind);
            h.u16(version);
            h.u64(hash);
        }
        h.finish()
    }

    fn sections(&self) -> Vec<(u16, u16, Vec<u8>)> {
        let mut out = vec![(kind::RNG, Rng::VERSION, self.rng.encode())];
        out.extend(self.stores.iter().map(|s| (s.kind(), s.version(), s.encode())));
        out.push((kind::PROBE, self.probe.version(), self.probe.encode()));
        out
    }

    fn section_hashes(&self) -> Vec<(u16, u16, u64)> {
        let state = self.rng.state();
        let rng = match self.rng_hash.get() {
            Some((s, h)) if s == state => h,
            _ => {
                let h = Fnv64::of(&self.rng.encode());
                self.rng_hash.set(Some((state, h)));
                h
            }
        };
        let mut out = vec![(kind::RNG, Rng::VERSION, rng)];
        out.extend(self.stores.iter().map(|s| (s.kind(), s.version(), s.section_hash())));
        out.push((kind::PROBE, self.probe.version(), self.probe.section_hash()));
        out
    }
}

#[cfg(test)]
mod tests;
