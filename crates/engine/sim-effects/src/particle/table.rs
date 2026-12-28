//! The particle store: the particle, emitter and system pools as Rust
//! data, and the world's section for them (docs/engine/sim-world/sim-world.md,
//! "Store slots"). [`ParticleTable`] is the truth for the three guest
//! arrays (`[0x51ec84]`, `[0x51ec88]`, `[0x510c74]`) when a guest runs:
//! [`ParticleTable::import`] reads them and [`ParticleTable::scatter`]
//! writes them back for the guest functions that remain (the render side
//! reads them). With no guest, a table made by
//! [`ParticleTable::with_limits`] stands alone and Theater steps it
//! ([`super::stepper`], at [`ParticleLimits::RAISED`]).

use std::any::Any;
use std::sync::{Arc, Mutex, MutexGuard};

use guest_layout::{DatumArray, Fault, Mem, MemMut, Off};
use sim_world::{Handle, Pool, Reader, RestoreError, StaleHandle, Store, Writer, kind};

use super::records::{Emitter, Image, LocationRecord, Particle, System};
use crate::table::ImportError;

/// The section kind.
pub const KIND: u16 = kind::PARTICLES;
/// The guest globals holding each array's pointer.
pub const PARTICLES: u32 = 0x0051_ec84;
pub const EMITTERS: u32 = 0x0051_ec88;
pub const SYSTEMS: u32 = 0x0051_0c74;
pub const LOCATIONS: u32 = 0x0051_ec8c;

/// The most of each record the four pools hold
/// (docs/engine/sim-effects/effects-parts.md, "Pool limits").
///
/// [`ParticleLimits::RETAIL`] is retail's initialiser `0x173de0` (`mov ebx`
/// at `0x173e0e`, `0x173e47`, `0x173e80`, `0x173eb9`). The running game
/// makes the guest arrays at `sim_bridge::sim_pool_setup::Limits::at`
/// ([`crate::setup`]); an imported table takes each capacity from the
/// guest's array header.
/// [`ParticleTable::with_limits`] sizes a table Rust makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ParticleLimits {
    /// Particles (`[0x51ec84]`, `0x40` bytes each).
    pub particles: u32,
    /// Emitters (`[0x51ec88]`, `0x4c` bytes each).
    pub emitters: u32,
    /// Systems (`[0x510c74]`, `0x54` bytes each).
    pub systems: u32,
    /// The systems' locations (`[0x51ec8c]`, `0x34` bytes each).
    pub locations: u32,
}

impl ParticleLimits {
    /// Retail's arrays.
    pub const RETAIL: Self = Self { particles: 0x400, emitters: 0x100, systems: 0x80, locations: 0x100 };
    /// This build's (`pool_sizes::TABLE`), and the Theater stepper's table
    /// ([`super::stepper::Stepper::new`]) whatever the game runs at.
    pub const RAISED: Self = Self {
        particles: pool_sizes::Pool::Particles.here(),
        emitters: pool_sizes::Pool::ParticleEmitters.here(),
        systems: pool_sizes::Pool::ParticleSystems.here(),
        locations: pool_sizes::Pool::ParticleLocations.here(),
    };
}

impl Default for ParticleLimits {
    fn default() -> Self {
        Self::RETAIL
    }
}

/// One datum array as a pool of `R`.
pub struct Slab<R: Image> {
    pool: Pool<R>,
    name: u16,
    /// The guest array's header and data addresses at the last import.
    header: u32,
    data: u32,
    /// The elements freed since the last scatter, as they stood when freed:
    /// `datum_delete` clears only the salt word, so the body stays in the
    /// guest's array.
    graves: Mutex<Vec<(u16, Vec<u8>)>>,
    /// Allocations refused because every slot was live. Not state: never
    /// saved, and a decoded or imported pool starts at 0.
    dropped: u64,
}

impl<R: Image> Slab<R> {
    pub fn new(capacity: u32, name: u16) -> Self {
        Self { pool: Pool::new(capacity, name), name, header: 0, data: 0, graves: Mutex::default(), dropped: 0 }
    }

    pub fn capacity(&self) -> u32 {
        self.pool.capacity()
    }
    pub fn len(&self) -> u32 {
        self.pool.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pool.is_empty()
    }
    pub fn high_water(&self) -> u32 {
        self.pool.high_water()
    }
    /// The allocations this pool refused because it was full.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    /// `datum_new`: `None` when the pool is full, counted in
    /// [`Self::dropped`].
    pub fn alloc(&mut self, record: R) -> Option<Handle> {
        let Some(h) = self.pool.alloc(record) else {
            self.dropped += 1;
            return None;
        };
        self.graves.get_mut().unwrap().retain(|(slot, _)| *slot != h.index());
        Some(h)
    }
    /// `datum_delete` (`16ba40`).
    pub fn free(&mut self, h: Handle) -> Result<R, StaleHandle> {
        let r = self.pool.free(h)?;
        let mut graves = self.graves.lock().unwrap();
        graves.retain(|(slot, _)| *slot != h.index());
        graves.push((h.index(), r.to_retail()));
        drop(graves);
        Ok(r)
    }
    pub fn get(&self, h: Handle) -> Option<&R> {
        self.pool.get(h)
    }
    pub fn get_mut(&mut self, h: Handle) -> Option<&mut R> {
        self.pool.get_mut(h)
    }
    /// The record a chain word names: retail indexes by the low 16 bits
    /// and never looks at the salt.
    pub fn at_chain(&self, word: u32) -> Option<Handle> {
        self.pool.handle_at(word as u16)
    }
    /// [`Self::get`] for a handle that came out of guest memory (a list head,
    /// a call argument): retail indexes the slot and reads or writes its
    /// bytes whether or not it is live, which only a freed slot's stale bytes
    /// see and nothing live reads. A free slot here is a gap at `site` (one
    /// log per site) and `None`; the caller skips the step.
    pub fn live(&self, h: Handle, site: &'static str) -> Option<&R> {
        let r = self.pool.get(h);
        if r.is_none() {
            self.gone(site);
        }
        r
    }
    /// [`Self::get_mut`] with [`Self::live`]'s gap.
    pub fn live_mut(&mut self, h: Handle, site: &'static str) -> Option<&mut R> {
        if self.pool.get(h).is_none() {
            self.gone(site);
            return None;
        }
        self.pool.get_mut(h)
    }
    /// [`Self::at_chain`] with [`Self::live`]'s gap: a chain word that names a free slot.
    pub fn chain(&self, word: u32, site: &'static str) -> Option<Handle> {
        let h = self.at_chain(word);
        if h.is_none() {
            self.gone(site);
        }
        h
    }
    #[cold]
    fn gone(&self, site: &str) {
        logging::gap!((), "effects {site}: a slot of the pool {:#x} is not live; retail reads and writes the freed slot's bytes, which nothing live reads; the step is skipped", self.name);
    }
    pub fn iter(&self) -> impl Iterator<Item = (Handle, &R)> {
        self.pool.iter()
    }
    pub fn encode(&self) -> Vec<u8> {
        self.pool.encode()
    }
    pub fn section_hash(&self) -> u64 {
        self.pool.section_hash()
    }
    pub fn clear_dirty(&self) {
        self.pool.clear_dirty()
    }
    /// The guest array's header address at the last import (0 before one).
    pub fn header_addr(&self) -> u32 {
        self.header
    }
    pub fn datum_addr(&self, slot: u32) -> u32 {
        self.data.wrapping_add(slot.wrapping_mul(R::SIZE as u32))
    }

    fn decode(&self, version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        Ok(Self {
            pool: Pool::decode(KIND, self.pool.capacity(), self.name, version, body)?,
            name: self.name,
            header: self.header,
            data: self.data,
            graves: Mutex::default(),
            dropped: 0,
        })
    }

    /// The array the global `global` points at, with its allocation state.
    /// `None` while the global is 0.
    pub fn import<M: Mem + ?Sized>(m: &M, global: u32) -> Result<Option<Self>, ImportError> {
        let addr = Off::<u32>::new(0).read(m, global)?;
        if addr == 0 {
            return Ok(None);
        }
        let array = DatumArray::at(addr);
        let capacity = array.maximum_count(m)?.max(0) as u32;
        let high = array.high_water(m)?.max(0) as u32;
        let scan = Off::<i32>::new(0x34).read(m, addr)?.max(0) as u32;
        let next_salt = Off::<u16>::new(0x40).read(m, addr)?;
        let name = Off::<u16>::new(0).read(m, addr)?;
        let (data, bitmap) = (array.data(m)?, array.bitmap(m)?);
        if array.element_size(m)? as usize != R::SIZE {
            return Err(ImportError::Corrupt("element size is not the particle phase's"));
        }
        let mut parts = Vec::with_capacity(high as usize);
        for slot in 0..high {
            let at = data.wrapping_add(slot * R::SIZE as u32);
            let word = Off::<u32>::new(0).read(m, bitmap.wrapping_add((slot >> 5) * 4))?;
            let salt = Off::<u16>::new(0).read(m, at)?;
            if salt == 0 || word & (1 << (slot & 31)) == 0 {
                parts.push((0, None));
                continue;
            }
            let mut bytes = vec![0u8; R::SIZE];
            m.read_bytes(at, &mut bytes)?;
            parts.push((salt, Some(R::from_retail(&bytes))));
        }
        let pool = Pool::from_parts(capacity, next_salt, scan, parts).map_err(ImportError::Corrupt)?;
        Ok(Some(Self { pool, name, header: addr, data, graves: Mutex::default(), dropped: 0 }))
    }

    /// Write the pool to the array `global` points at: the allocation
    /// state, every element and bitmap word up to the larger of the old and
    /// new high water. The array's storage is the guest's and stays. A
    /// global that is 0 writes nothing.
    pub fn scatter<M: MemMut + ?Sized>(&self, m: &mut M, global: u32) -> Result<(), Fault> {
        let addr = Off::<u32>::new(0).read(&*m, global)?;
        if addr == 0 {
            return Ok(());
        }
        let array = DatumArray::at(addr);
        let (data, bitmap) = (array.data(&*m)?, array.bitmap(&*m)?);
        let span = (array.high_water(&*m)?.max(0) as u32).max(self.high_water());
        let size = R::SIZE as u32;
        // A freed element keeps its body (`datum_delete` clears the salt word
        // only): the guest's bytes, or the record as this table freed it.
        let mut elements = vec![0u8; (span * size) as usize];
        m.read_bytes(data, &mut elements)?;
        for slot in 0..span as usize {
            elements[slot * R::SIZE..][..2].fill(0);
        }
        for (slot, bytes) in self.graves.lock().unwrap().drain(..) {
            let at = usize::from(slot) * R::SIZE;
            if at + R::SIZE <= elements.len() && bytes.len() == R::SIZE {
                elements[at + 2..at + R::SIZE].copy_from_slice(&bytes[2..]);
            }
        }
        let mut words = vec![0u32; span.div_ceil(32) as usize];
        for (h, r) in self.pool.iter() {
            let at = (u32::from(h.index()) * size) as usize;
            elements[at..at + R::SIZE].copy_from_slice(&r.to_retail());
            elements[at..at + 2].copy_from_slice(&h.salt().to_le_bytes());
            words[usize::from(h.index()) >> 5] |= 1 << (h.index() & 31);
        }
        m.write_bytes(data, &elements)?;
        m.write_bytes(bitmap, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>())?;
        let put = |m: &mut M, at: u32, v: &[u8]| m.write_bytes(addr.wrapping_add(at), v);
        put(m, 0x34, &(self.pool.free_scan_start() as i32).to_le_bytes())?;
        put(m, 0x38, &(self.high_water() as i32).to_le_bytes())?;
        put(m, 0x3c, &(self.len() as i32).to_le_bytes())?;
        put(m, 0x40, &self.pool.next_salt().to_le_bytes())?;
        self.pool.clear_dirty();
        Ok(())
    }
}

/// The three pools.
pub struct ParticleTable {
    pub particles: Slab<Particle>,
    pub emitters: Slab<Emitter>,
    pub systems: Slab<System>,
    /// The systems' locations (`[0x51ec8c]`, `0x34` bytes).
    pub locations: Slab<LocationRecord>,
}

impl Default for ParticleTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ParticleTable {
    pub const VERSION: u16 = 2;

    /// An empty table of retail's capacities.
    pub fn new() -> Self {
        Self::with_limits(ParticleLimits::RETAIL)
    }

    /// An empty table of `limits`.
    pub fn with_limits(limits: ParticleLimits) -> Self {
        Self {
            particles: Slab::new(limits.particles, 0),
            emitters: Slab::new(limits.emitters, 0),
            systems: Slab::new(limits.systems, 0),
            locations: Slab::new(limits.locations, 0),
        }
    }

    /// The capacities the four pools have.
    pub fn limits(&self) -> ParticleLimits {
        ParticleLimits {
            particles: self.particles.capacity(),
            emitters: self.emitters.capacity(),
            systems: self.systems.capacity(),
            locations: self.locations.capacity(),
        }
    }

    /// An empty table of these capacities, the locations as many as the
    /// systems.
    pub fn with_capacity(particles: u32, emitters: u32, systems: u32) -> Self {
        Self { particles: Slab::new(particles, 0), emitters: Slab::new(emitters, 0), systems: Slab::new(systems, 0), locations: Slab::new(systems, 0) }
    }

    /// The three pools, length-prefixed, particles first.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        for body in [self.particles.encode(), self.emitters.encode(), self.systems.encode(), self.locations.encode()] {
            w.u32(body.len() as u32);
            w.bytes(&body);
        }
        w.finish()
    }

    pub fn section_hash(&self) -> u64 {
        sim_world::Fnv64::of(&self.encode())
    }

    /// A table from [`Self::encode`]'s bytes, with this table's capacities.
    pub fn decode(&self, version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        if version != Self::VERSION {
            return Err(RestoreError::SectionVersion { kind: KIND, version });
        }
        let mut r = Reader::new(body);
        let part = |r: &mut Reader<'_>| -> Result<Vec<u8>, RestoreError> {
            let n = r.u32()? as usize;
            Ok(r.take(n)?.to_vec())
        };
        let (p, e, s, l) = (part(&mut r)?, part(&mut r)?, part(&mut r)?, part(&mut r)?);
        Ok(Self {
            particles: self.particles.decode(1, &p)?,
            emitters: self.emitters.decode(1, &e)?,
            systems: self.systems.decode(1, &s)?,
            locations: self.locations.decode(1, &l)?,
        })
    }

    /// Read the guest's four arrays, each at the capacity its header
    /// holds. No array loaded leaves that pool empty at retail's capacity,
    /// as `0x173de0` would make it.
    pub fn import<M: Mem + ?Sized>(m: &M) -> Result<Self, ImportError> {
        let l = ParticleLimits::RETAIL;
        Ok(Self {
            particles: Slab::import(m, PARTICLES)?.unwrap_or_else(|| Slab::new(l.particles, 0)),
            emitters: Slab::import(m, EMITTERS)?.unwrap_or_else(|| Slab::new(l.emitters, 0)),
            systems: Slab::import(m, SYSTEMS)?.unwrap_or_else(|| Slab::new(l.systems, 0)),
            locations: Slab::import(m, LOCATIONS)?.unwrap_or_else(|| Slab::new(l.locations, 0)),
        })
    }

    /// Write all three back to the guest.
    pub fn scatter<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        self.particles.scatter(m, PARTICLES)?;
        self.emitters.scatter(m, EMITTERS)?;
        self.systems.scatter(m, SYSTEMS)?;
        self.locations.scatter(m, LOCATIONS)
    }
}

/// The shared table: the pool is the truth, the world saves it in its
/// particle section.
pub type Shared = Arc<Mutex<ParticleTable>>;

pub fn lock(t: &Mutex<ParticleTable>) -> MutexGuard<'_, ParticleTable> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// The table as the world's particle store.
pub struct ParticleStore(pub Shared);

impl Store for ParticleStore {
    fn kind(&self) -> u16 {
        KIND
    }
    fn version(&self) -> u16 {
        ParticleTable::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock(&self.0).encode()
    }
    fn section_hash(&self) -> u64 {
        lock(&self.0).section_hash()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(lock(&self.0).decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(table) = state.downcast::<ParticleTable>() {
            *lock(&self.0) = *table;
        }
    }
    fn handle(&self) -> Option<&dyn Any> {
        Some(&self.0)
    }
}
