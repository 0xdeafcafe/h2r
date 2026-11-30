//! The `Ai` store and the guest's AI arrays (docs/rewrites/sim-ai/ai-port-plan.md, "The store";
//! docs/rewrites/sim-world/sim-world.md, "The phase stores"; docs/rewrites/sim-ai/ai-boundary.md,
//! "Two copies, one state"): [`Ai::refresh`] reads what a crossing into the AI needs, the arrays
//! staying in the guest, [`Ai::scatter`] writes what the Rust side changed back, for the guest
//! functions that remain. [`Ai::import`] reads every record now, for harnesses whose memory is gone
//! after the read.
//!
//! | Part | Refresh | Scatter |
//! |---|---|---|
//! | A datum array (actors, props, ..., vocalisations) | the header (allocation state: `next_salt`, `free_scan_start`, high water), the bitmap and each set bit's salt; a record is read through the [`GuestReader`] the first time a port touches its slot (`sim_world::Pool::in_place`) | the dirty slots the store holds, their salts and bitmap bits, then the header words |
//! | A block (globals, player slots, dialogue, ..., script globals, the swarm spawners) | the block's bytes | the block's bytes |
//! | The command script context words | four words | four words |
//! | `[0x46fc80]`, `[0x4f5768]` | the words | the words |
//! | `[0x4f55e0]`, `[0x4f55e5]`, `[0x4686c4]` | the bytes and the word (set outside the AI) | none |
//! | The flock tables (`0x5044d8` to `0x5047f4`) | the floats the guest's init built | none |
//!
//! Every array's valid byte (`+0x29`) is mirrored too: the map's disposal clears it (`1c7b20`).
//!
//! Not mirrored: the sight cache (`[0x557c6c]`, a `13e1a0` cache the AI never reads typed). The
//! recorded animation (`[0x4f5724]`) is imported and scattered for its valid byte and the slots a
//! reset frees, but never marked dirty by a restore: `sim_players::screen::Playbacks` fills it.
//!
//! A pointer global that is zero is an array or block the guest has not made (no map loaded): the
//! import leaves the Rust side empty and the scatter writes nothing there.

use std::any::Any;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use guest_layout::{DatumArray, Fault, Mem, MemMut, Off, RecordImage};
use sim_world::{Pool, Reader, Record, RestoreError, Store, Writer, kind};

use crate::flocks::FlockTables;
use crate::records::*;
use crate::store::{Ai, name};
use crate::tags::AiTags;

/// Why a guest array could not be read in.
#[derive(Debug, PartialEq, Eq)]
pub enum ImportError {
    Fault(Fault),
    /// An array's own state disagrees with itself, or its element is not the record's size.
    Corrupt { array: &'static str, what: &'static str },
}

impl From<Fault> for ImportError {
    fn from(f: Fault) -> Self {
        ImportError::Fault(f)
    }
}

/// The section's version.
pub const VERSION: u16 = 1;

/// The pointer globals of the arrays.
pub mod at {
    pub const GLOBALS: u32 = 0x004f_55d0;
    pub const PLAYER_SLOTS: u32 = 0x004f_55cc;
    pub const ACTORS: u32 = 0x004f_55f0;
    pub const PROPS: u32 = 0x0050_241c;
    pub const PROP_REFS: u32 = 0x0050_2418;
    pub const TRACKS: u32 = 0x0050_2414;
    pub const CLUMPS: u32 = 0x0050_2420;
    pub const JOINTS: u32 = 0x0050_2424;
    pub const FIRING_SETS: u32 = 0x0051_eca4;
    pub const SQUADS: u32 = 0x0051_e9d8;
    pub const SQUAD_GROUPS: u32 = 0x0051_e9dc;
    pub const SWARMS: u32 = 0x0050_44c8;
    pub const SWARM_SPAWNERS: u32 = 0x0050_44c4;
    pub const FLOCKS: u32 = 0x0051_ecb4;
    pub const COMMAND_SCRIPTS: u32 = 0x0050_2408;
    pub const CS_RECORDS: u32 = 0x0050_2404;
    pub const VOCALISATIONS: u32 = 0x004f_9398;
    pub const DIALOGUE: u32 = 0x004f_939c;
    pub const PATH_REFS: u32 = 0x004f_93a0;
    pub const SWARM_GLOBALS: u32 = 0x0050_44cc;
    pub const FLOCK_GLOBALS: u32 = 0x0050_44d0;
    pub const SCRIPT_GLOBALS: u32 = 0x0050_47f4;
    /// The command script context words, in `CsContext` order (the words themselves, not pointers).
    pub const CS_CONTEXT: [u32; 4] = [0x0050_240c, 0x0050_2410, 0x0050_2428, 0x0050_242c];
    pub const BYTE_4F55E0: u32 = 0x004f_55e0;
    pub const BYTE_4F55E5: u32 = 0x004f_55e5;
    pub const WORD_4686C4: u32 = 0x0046_86c4;
    pub const CURRENT_ACTOR: u32 = 0x0046_fc80;
    pub const WORD_4F5768: u32 = 0x004f_5768;
    /// The recorded animation's array (one slot).
    pub const RECORDED: u32 = 0x004f_5724;
    /// The flock direction tables, contiguous.
    pub const FLOCK_TABLES: u32 = 0x0050_44d8;
}

/// Bytes of the flock tables (`0x5044d8` to `0x5047f4`).
const FLOCK_TABLE_BYTES: usize = (16 + 9) * 7 * 4 + 8 * 3 * 4;

fn global<M: Mem + ?Sized>(m: &M, at: u32) -> Result<u32, Fault> {
    Off::<u32>::new(0).read(m, at)
}

/// Reads guest memory from outside a memory closure: what an in-place pool loads a slot through.
/// A crossing into the AI installs one for its length ([`reading`]); a harness sets its own
/// ([`set_reader`]).
pub type GuestReader = Arc<dyn Fn(u32, &mut [u8]) -> Result<(), Fault> + Send + Sync>;

static READER: Mutex<Option<GuestReader>> = Mutex::new(None);

fn reader_slot() -> MutexGuard<'static, Option<GuestReader>> {
    READER.lock().unwrap_or_else(|e| e.into_inner())
}

/// The reader an in-place slot is loaded through, from here on: a harness's, over memory it
/// keeps for the process.
pub fn set_reader(r: GuestReader) {
    *reader_slot() = Some(r);
}

/// The reader of a crossing, held while the crossing runs ([`reading`]).
#[must_use = "the reader is the crossing's only while this is held"]
pub struct Reading {
    /// The reader to put back when the crossing ends: `Some` when the crossing's reader is over
    /// memory the entry owns, which nothing may keep after it.
    restore: Option<Option<GuestReader>>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        if let Some(prev) = self.restore.take() {
            *reader_slot() = prev;
        }
    }
}

/// Installs the reader of a crossing over `cx`'s memory, each read taking the memory for itself
/// (so a slot is never loaded inside another memory closure: the crossings' own closures touch
/// no unloaded slot). When `cx` runs on the process's memory ([`Cx::process_memory`]: the game's
/// runtime) the reader is over that handle and stays after the crossing, for a load outside one
/// (a save of the world). Otherwise the entry owns the memory: the reader holds the entry's `Cx`
/// only until the returned [`Reading`] drops, which puts the previous reader back, so no entry
/// handle outlives its entry.
///
/// [`Cx::process_memory`]: guest_layout::entry::Cx::process_memory
pub fn reading(cx: &guest_layout::entry::Cx) -> Reading {
    match cx.process_memory() {
        Some(mem) => {
            set_reader(Arc::new(move |addr, buf| {
                let mut out = Ok(());
                guest_layout::entry::Mem::with(&*mem, &mut |m| out = m.read(addr, buf));
                out
            }));
            Reading { restore: None }
        }
        None => {
            let cx = cx.clone();
            let prev = reader_slot().replace(Arc::new(move |addr, buf| cx.read(|m| m.read(addr, buf))));
            Reading { restore: Some(prev) }
        }
    }
}

thread_local! {
    /// Set while a crossing's own memory closure runs: a slot loaded then would take the memory
    /// twice (a deadlock in the runtime), so it panics by name instead.
    static CROSSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with [`CROSSING`] set.
fn crossing<R>(f: impl FnOnce() -> R) -> R {
    let was = CROSSING.with(|c| c.replace(true));
    let r = f();
    CROSSING.with(|c| c.set(was));
    r
}

/// The records of one guest array, read in place (docs/rewrites/sim-ai/ai-boundary.md, "Two
/// copies, one state"): slot `i` is the element at `data + i * T::SIZE`, read when it is first
/// touched.
struct InPlace<T> {
    array: &'static str,
    data: u32,
    _record: std::marker::PhantomData<fn() -> T>,
}

impl<T: RecordImage> sim_world::Source<T> for InPlace<T> {
    fn load(&self, index: u16) -> T {
        assert!(
            !CROSSING.with(|c| c.get()),
            "sim-ai: {} slot {index} was first touched inside a crossing's memory closure",
            self.array
        );
        let reader = READER
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| panic!("sim-ai: {} slot {index} is in place and no guest reader is set", self.array));
        let mut bytes = vec![0u8; T::SIZE];
        let at = self.data.wrapping_add(u32::from(index) * T::SIZE as u32);
        reader(at, &mut bytes).unwrap_or_else(|f| panic!("sim-ai: {} slot {index}: {f:?}", self.array));
        T::from_retail(&bytes)
    }
}

/// How a pool takes the guest's records.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Take {
    /// Every live record, decoded now: the harnesses' import.
    Whole,
    /// The header, the bitmap and the salts; each record when it is first touched.
    InPlace,
}

/// The array `at` names, read in: `None` while the guest has not made it.
fn import_pool<T: RecordImage + 'static, M: Mem + ?Sized>(
    m: &M,
    array_name: &'static str,
    at: u32,
    take: Take,
) -> Result<Option<Pool<T>>, ImportError> {
    let addr = global(m, at)?;
    if addr == 0 {
        return Ok(None);
    }
    let corrupt = |what| ImportError::Corrupt { array: array_name, what };
    // The array's header in one read (a crossing reads every pool's, after every callout), its
    // fields decoded from the bytes at `DatumArray`'s offsets.
    let mut head = [0u8; DatumArray::SIZE as usize];
    m.read_bytes(addr, &mut head)?;
    let word = |off: u32| u32::from_le_bytes(head[off as usize..][..4].try_into().expect("four bytes"));
    let capacity = (word(DatumArray::MAXIMUM_COUNT.offset) as i32).max(0) as u32;
    let high = (word(DatumArray::HIGH_WATER.offset) as i32).max(0) as u32;
    let scan = (word(0x34) as i32).max(0) as u32;
    let next_salt = u16::from_le_bytes([head[0x40], head[0x41]]);
    let stride = T::SIZE as u32;
    if word(DatumArray::ELEMENT_SIZE.offset) != stride {
        return Err(corrupt("element size is not the record's"));
    }
    let (data, bitmap) = (word(DatumArray::DATA.offset), word(DatumArray::BITMAP.offset));
    let valid = head[VALID as usize] != 0;
    let mut words = vec![0u8; (high.div_ceil(32) * 4) as usize];
    if high > 0 {
        m.read_bytes(bitmap, &mut words)?;
    }
    let bit = |slot: u32| {
        let word = u32::from_le_bytes(words[(slot >> 5) as usize * 4..][..4].try_into().expect("four bytes"));
        word & (1 << (slot & 31)) != 0
    };
    let mut pool = match take {
        Take::Whole => {
            let mut elements = vec![0u8; (high * stride) as usize];
            if high > 0 {
                m.read_bytes(data, &mut elements)?;
            }
            let mut parts = Vec::with_capacity(high as usize);
            for slot in 0..high {
                let element = &elements[(slot * stride) as usize..][..stride as usize];
                let salt = u16::from_le_bytes([element[0], element[1]]);
                if salt == 0 || !bit(slot) {
                    parts.push((0, None));
                } else {
                    parts.push((salt, Some(T::from_retail(element))));
                }
            }
            Pool::from_parts(capacity, next_salt, scan, parts).map_err(corrupt)?
        }
        Take::InPlace => {
            // A slot is live when its bit is set and its salt is not 0, as the whole read has it;
            // only a set bit's salt is read.
            let mut salts = Vec::with_capacity(high as usize);
            for slot in 0..high {
                let salt = if bit(slot) { Off::<u16>::new(0).read(m, data.wrapping_add(slot * stride))? } else { 0 };
                salts.push(salt);
            }
            let source = Arc::new(InPlace::<T> { array: array_name, data, _record: std::marker::PhantomData });
            Pool::in_place(capacity, next_salt, scan, salts, source).map_err(corrupt)?
        }
    };
    // The header's valid byte: `data_make_valid` sets it, the map's disposal clears it.
    pool.set_valid(valid);
    Ok(Some(pool))
}

/// The datum header's valid byte.
const VALID: u32 = 0x29;

/// The dirty slots of `pool` into the guest's array at `at`, then the header words; the pool is
/// clean after. A pool whose array the guest has not made is left as it is.
fn scatter_pool<T: RecordImage + Record, M: MemMut + ?Sized>(m: &mut M, at: u32, pool: &Pool<T>) -> Result<(), Fault> {
    let dirty = pool.dirty_slots();
    let addr = global(&*m, at)?;
    if addr == 0 {
        pool.clear_dirty();
        return Ok(());
    }
    // The valid byte goes every time: it is neither a slot nor dirty-tracked.
    m.write_bytes(addr.wrapping_add(VALID), &[u8::from(pool.is_valid())])?;
    if dirty.is_empty() {
        return Ok(());
    }
    let array = DatumArray::at(addr);
    let (data, bitmap) = (array.data(&*m)?, array.bitmap(&*m)?);
    let stride = T::SIZE as u32;
    for slot in dirty {
        let slot = u32::from(slot);
        let element = data.wrapping_add(slot * stride);
        let word_at = bitmap.wrapping_add((slot >> 5) * 4);
        let mut word = Off::<u32>::new(0).read(&*m, word_at)?;
        let live = pool.handle_at(slot as u16);
        if live.is_some_and(|h| pool.get_loaded(h).is_none()) {
            // A live slot never loaded is the guest's record already.
            continue;
        }
        match live.and_then(|h| pool.get_loaded(h).map(|r| (h, r))) {
            Some((h, record)) => {
                let mut bytes = record.to_retail();
                bytes[..2].copy_from_slice(&h.salt().to_le_bytes());
                m.write_bytes(element, &bytes)?;
                word |= 1 << (slot & 31);
            }
            None => {
                m.write_bytes(element, &[0, 0])?;
                word &= !(1 << (slot & 31));
            }
        }
        m.write_bytes(word_at, &word.to_le_bytes())?;
    }
    let put = |m: &mut M, off: u32, v: &[u8]| m.write_bytes(addr.wrapping_add(off), v);
    put(m, 0x34, &(pool.free_scan_start() as i32).to_le_bytes())?;
    put(m, 0x38, &(pool.high_water() as i32).to_le_bytes())?;
    put(m, 0x3c, &(pool.len() as i32).to_le_bytes())?;
    put(m, 0x40, &pool.next_salt().to_le_bytes())?;
    pool.clear_dirty();
    Ok(())
}

/// The block the pointer global `at` names, read in: `None` while the guest has not made it.
fn import_block<T: RecordImage, M: Mem + ?Sized>(m: &M, at: u32) -> Result<Option<T>, Fault> {
    let addr = global(m, at)?;
    if addr == 0 {
        return Ok(None);
    }
    let mut bytes = vec![0u8; T::SIZE];
    m.read_bytes(addr, &mut bytes)?;
    Ok(Some(T::from_retail(&bytes)))
}

fn scatter_block<T: RecordImage, M: MemMut + ?Sized>(m: &mut M, at: u32, block: &T) -> Result<(), Fault> {
    let addr = global(&*m, at)?;
    if addr == 0 {
        return Ok(());
    }
    m.write_bytes(addr, &block.to_retail())
}

fn f32_at(bytes: &[u8], i: usize) -> f32 {
    f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().expect("four bytes"))
}

fn tables_from(bytes: &[u8]) -> FlockTables {
    let mut t = FlockTables::default();
    let mut i = 0;
    for ring in &mut t.rings {
        for v in ring.iter_mut() {
            *v = f32_at(bytes, i);
            i += 1;
        }
    }
    for c in &mut t.circle {
        for v in c.iter_mut() {
            *v = f32_at(bytes, i);
            i += 1;
        }
    }
    for fan in &mut t.fans {
        for v in fan.iter_mut() {
            *v = f32_at(bytes, i);
            i += 1;
        }
    }
    t
}

/// Bytes from `heap`, 16-aligned; `heap` moves past them.
fn bump(heap: &mut u32, len: u32) -> u32 {
    let at = heap.next_multiple_of(16);
    *heap = at + len;
    at
}

fn put_u32<M: MemMut + ?Sized>(m: &mut M, at: u32, v: u32) -> Result<(), Fault> {
    m.write_bytes(at, &v.to_le_bytes())
}

/// Makes the guest array `pool` stands for at `heap` and points the global `at` at it: the header
/// words `datum_new` leaves, empty, and the name `seed` stands for.
fn lay_pool<T: RecordImage, M: MemMut + ?Sized>(m: &mut M, heap: &mut u32, at: u32, seed: u16, pool: &Pool<T>) -> Result<(), Fault> {
    let cap = pool.capacity();
    let header = bump(heap, 0x4c);
    let data = bump(heap, cap * T::SIZE as u32);
    let bitmap = bump(heap, cap.div_ceil(32) * 4);
    // The name's first two bytes, which `datum_delete_all` seeds the next salt from.
    m.write_bytes(header, &seed.to_le_bytes())?;
    put_u32(m, header + 0x20, cap)?;
    put_u32(m, header + 0x24, T::SIZE as u32)?;
    m.write_bytes(header + VALID, &[u8::from(pool.is_valid())])?;
    put_u32(m, header + 0x2c, 0x6440_7440)?;
    put_u32(m, header + 0x34, 0)?;
    put_u32(m, header + 0x38, 0)?;
    put_u32(m, header + 0x3c, 0)?;
    m.write_bytes(header + 0x40, &pool.next_salt().to_le_bytes())?;
    put_u32(m, header + 0x44, data)?;
    put_u32(m, header + 0x48, bitmap)?;
    put_u32(m, at, header)
}

fn lay_block<T: RecordImage, M: MemMut + ?Sized>(m: &mut M, heap: &mut u32, at: u32) -> Result<(), Fault> {
    let block = bump(heap, T::SIZE as u32);
    put_u32(m, at, block)
}

impl Ai {
    /// Makes every array and block the guest's allocators make, empty, from `heap` upward, and
    /// points the globals at them: the memory a harness scatters a seeded store into
    /// (`tests/differential/lifted.rs`). The caller maps the memory and calls
    /// [`Self::mark_all_dirty`] before the scatter.
    pub fn lay_out<M: MemMut + ?Sized>(&self, m: &mut M, heap: &mut u32) -> Result<(), Fault> {
        lay_pool(m, heap, at::ACTORS, name::ACTOR, &self.actors)?;
        lay_pool(m, heap, at::PROPS, name::PROP, &self.props)?;
        lay_pool(m, heap, at::PROP_REFS, name::PROP, &self.prop_refs)?;
        lay_pool(m, heap, at::TRACKS, name::TRACK, &self.tracks)?;
        lay_pool(m, heap, at::CLUMPS, name::CLUMP, &self.clumps)?;
        lay_pool(m, heap, at::JOINTS, name::JOINT, &self.joints)?;
        lay_pool(m, heap, at::FIRING_SETS, name::FIRING_SET, &self.firing_sets)?;
        lay_pool(m, heap, at::SQUADS, name::SQUAD, &self.squads)?;
        lay_pool(m, heap, at::SQUAD_GROUPS, name::SQUAD, &self.squad_groups)?;
        lay_pool(m, heap, at::SWARMS, name::SWARM, &self.swarms)?;
        lay_pool(m, heap, at::FLOCKS, name::FLOCK, &self.flocks)?;
        lay_pool(m, heap, at::COMMAND_SCRIPTS, name::COMMAND_SCRIPT, &self.command_scripts)?;
        lay_pool(m, heap, at::CS_RECORDS, name::JOINT, &self.cs_records)?;
        lay_pool(m, heap, at::VOCALISATIONS, name::VOCALISATION, &self.vocalisations)?;
        lay_pool(m, heap, at::RECORDED, name::RECORDED, &self.recorded)?;
        lay_block::<AiGlobals, M>(m, heap, at::GLOBALS)?;
        lay_block::<PlayerSlots, M>(m, heap, at::PLAYER_SLOTS)?;
        lay_block::<DialogueGlobals, M>(m, heap, at::DIALOGUE)?;
        lay_block::<PathRefs, M>(m, heap, at::PATH_REFS)?;
        lay_block::<SwarmGlobals, M>(m, heap, at::SWARM_GLOBALS)?;
        lay_block::<FlockGlobals, M>(m, heap, at::FLOCK_GLOBALS)?;
        lay_block::<ScriptGlobals, M>(m, heap, at::SCRIPT_GLOBALS)?;
        let spawners = bump(heap, (self.swarm_spawners.len() * SwarmSpawner::SIZE) as u32);
        put_u32(m, at::SWARM_SPAWNERS, spawners)
    }

    /// Reads every array and block the guest holds into the store, every live record decoded:
    /// the harnesses' import (`tests/differential/oracle.rs`), whose memory is gone after it. A
    /// crossing in the game is [`Self::refresh`].
    pub fn import<M: Mem + ?Sized>(&mut self, m: &M) -> Result<(), ImportError> {
        crossing(|| self.read_in(m, Take::Whole))
    }

    /// A crossing into the AI (docs/rewrites/sim-ai/ai-boundary.md, "Two copies, one state"):
    /// each array's header, bitmap and live salts, and the blocks, replacing what the Rust side
    /// holds (a crossing out scattered it). No record is read: a slot is read through the
    /// process's [`GuestReader`] the first time a port touches it.
    pub fn refresh<M: Mem + ?Sized>(&mut self, m: &M) -> Result<(), ImportError> {
        crossing(|| self.read_in(m, Take::InPlace))
    }

    /// The guest's arrays and blocks into the store, replacing what it holds: the guest's
    /// writers are authoritative until a port owns them. A part the guest has not made keeps its
    /// empty form.
    fn read_in<M: Mem + ?Sized>(&mut self, m: &M, take: Take) -> Result<(), ImportError> {
        macro_rules! pool {
            ($field:ident, $name:literal, $seed:expr, $at:expr) => {
                self.$field = match import_pool(m, $name, $at, take)? {
                    Some(p) => p,
                    None => Pool::new(self.$field.capacity(), $seed),
                };
            };
        }
        macro_rules! block {
            ($field:ident, $at:expr) => {
                self.$field = import_block(m, $at)?.unwrap_or_default();
            };
        }
        block!(globals, at::GLOBALS);
        block!(player_slots, at::PLAYER_SLOTS);
        pool!(actors, "actors", name::ACTOR, at::ACTORS);
        pool!(props, "props", name::PROP, at::PROPS);
        pool!(prop_refs, "prop references", name::PROP, at::PROP_REFS);
        pool!(tracks, "tracks", name::TRACK, at::TRACKS);
        pool!(clumps, "clumps", name::CLUMP, at::CLUMPS);
        pool!(joints, "joints", name::JOINT, at::JOINTS);
        pool!(firing_sets, "firing sets", name::FIRING_SET, at::FIRING_SETS);
        pool!(squads, "squads", name::SQUAD, at::SQUADS);
        pool!(squad_groups, "squad groups", name::SQUAD, at::SQUAD_GROUPS);
        pool!(swarms, "swarms", name::SWARM, at::SWARMS);
        pool!(flocks, "flocks", name::FLOCK, at::FLOCKS);
        pool!(command_scripts, "command scripts", name::COMMAND_SCRIPT, at::COMMAND_SCRIPTS);
        pool!(cs_records, "command script records", name::JOINT, at::CS_RECORDS);
        pool!(vocalisations, "vocalisations", name::VOCALISATION, at::VOCALISATIONS);
        pool!(recorded, "recorded animation", name::RECORDED, at::RECORDED);
        block!(dialogue, at::DIALOGUE);
        block!(path_refs, at::PATH_REFS);
        block!(swarm_globals, at::SWARM_GLOBALS);
        block!(flock_globals, at::FLOCK_GLOBALS);
        block!(script_globals, at::SCRIPT_GLOBALS);
        // The spawners: five records in one block.
        let spawners = global(m, at::SWARM_SPAWNERS)?;
        if spawners != 0 {
            for (i, s) in self.swarm_spawners.iter_mut().enumerate() {
                let mut bytes = vec![0u8; SwarmSpawner::SIZE];
                m.read_bytes(spawners.wrapping_add((i * SwarmSpawner::SIZE) as u32), &mut bytes)?;
                *s = SwarmSpawner::from_retail(&bytes);
            }
        }
        let mut words = [0u8; 16];
        for (i, a) in at::CS_CONTEXT.iter().enumerate() {
            m.read_bytes(*a, &mut words[i * 4..i * 4 + 4])?;
        }
        self.cs_context = CsContext::from_retail(&words);
        self.byte_4f55e0 = Off::<u8>::new(0).read(m, at::BYTE_4F55E0)?;
        self.byte_4f55e5 = Off::<u8>::new(0).read(m, at::BYTE_4F55E5)?;
        self.word_4686c4 = Off::<i16>::new(0).read(m, at::WORD_4686C4)?;
        self.current_actor = global(m, at::CURRENT_ACTOR)?;
        self.word_4f5768 = Off::<i16>::new(0).read(m, at::WORD_4F5768)?;
        let mut tables = vec![0u8; FLOCK_TABLE_BYTES];
        m.read_bytes(at::FLOCK_TABLES, &mut tables)?;
        self.flock_tables = tables_from(&tables);
        self.limits_from_pools();
        Ok(())
    }

    /// The array counts of [`Ai::limits`] become the pools' capacities: after an import the
    /// guest's arrays are the store's, whatever counts its allocators made.
    fn limits_from_pools(&mut self) {
        let l = &mut self.limits;
        l.actors = self.actors.capacity();
        l.props = self.props.capacity();
        l.prop_refs = self.prop_refs.capacity();
        l.tracks = self.tracks.capacity();
        l.clumps = self.clumps.capacity();
        l.joints = self.joints.capacity();
        l.firing_sets = self.firing_sets.capacity();
        l.squads = self.squads.capacity();
        l.squad_groups = self.squad_groups.capacity();
        l.swarms = self.swarms.capacity();
        l.flocks = self.flocks.capacity();
        l.command_scripts = self.command_scripts.capacity();
        l.cs_records = self.cs_records.capacity();
        l.vocalisations = self.vocalisations.capacity();
    }

    /// Writes what the Rust side changed into the guest: the dirty slots of each array with its
    /// header words, and every block and word the AI writes.
    pub fn scatter<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        crossing(|| self.scatter_in(m))
    }

    fn scatter_in<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        scatter_pool(m, at::ACTORS, &self.actors)?;
        scatter_pool(m, at::PROPS, &self.props)?;
        scatter_pool(m, at::PROP_REFS, &self.prop_refs)?;
        scatter_pool(m, at::TRACKS, &self.tracks)?;
        scatter_pool(m, at::CLUMPS, &self.clumps)?;
        scatter_pool(m, at::JOINTS, &self.joints)?;
        scatter_pool(m, at::FIRING_SETS, &self.firing_sets)?;
        scatter_pool(m, at::SQUADS, &self.squads)?;
        scatter_pool(m, at::SQUAD_GROUPS, &self.squad_groups)?;
        scatter_pool(m, at::SWARMS, &self.swarms)?;
        scatter_pool(m, at::FLOCKS, &self.flocks)?;
        scatter_pool(m, at::COMMAND_SCRIPTS, &self.command_scripts)?;
        scatter_pool(m, at::CS_RECORDS, &self.cs_records)?;
        scatter_pool(m, at::VOCALISATIONS, &self.vocalisations)?;
        scatter_pool(m, at::RECORDED, &self.recorded)?;
        scatter_block(m, at::GLOBALS, &self.globals)?;
        scatter_block(m, at::PLAYER_SLOTS, &self.player_slots)?;
        scatter_block(m, at::DIALOGUE, &self.dialogue)?;
        scatter_block(m, at::PATH_REFS, &self.path_refs)?;
        scatter_block(m, at::SWARM_GLOBALS, &self.swarm_globals)?;
        scatter_block(m, at::FLOCK_GLOBALS, &self.flock_globals)?;
        scatter_block(m, at::SCRIPT_GLOBALS, &self.script_globals)?;
        let spawners = global(&*m, at::SWARM_SPAWNERS)?;
        if spawners != 0 {
            for (i, s) in self.swarm_spawners.iter().enumerate() {
                m.write_bytes(spawners.wrapping_add((i * SwarmSpawner::SIZE) as u32), &s.to_retail())?;
            }
        }
        let words = self.cs_context.to_retail();
        for (i, a) in at::CS_CONTEXT.iter().enumerate() {
            m.write_bytes(*a, &words[i * 4..i * 4 + 4])?;
        }
        m.write_bytes(at::CURRENT_ACTOR, &self.current_actor.to_le_bytes())?;
        m.write_bytes(at::WORD_4F5768, &self.word_4f5768.to_le_bytes())?;
        Ok(())
    }

    /// Each array's valid byte, in the order of [`Ai::encode`]'s pools: what the map's disposal
    /// clears and the new map sets (`1c7b20`, `1c79e0`).
    pub fn valid_flags(&self) -> [bool; 15] {
        [
            self.actors.is_valid(),
            self.props.is_valid(),
            self.prop_refs.is_valid(),
            self.tracks.is_valid(),
            self.clumps.is_valid(),
            self.joints.is_valid(),
            self.firing_sets.is_valid(),
            self.squads.is_valid(),
            self.squad_groups.is_valid(),
            self.swarms.is_valid(),
            self.flocks.is_valid(),
            self.command_scripts.is_valid(),
            self.cs_records.is_valid(),
            self.vocalisations.is_valid(),
            self.recorded.is_valid(),
        ]
    }

    /// Whether any array holds a slot the guest has not seen.
    pub fn is_dirty(&self) -> bool {
        self.actors.is_dirty()
            || self.props.is_dirty()
            || self.prop_refs.is_dirty()
            || self.tracks.is_dirty()
            || self.clumps.is_dirty()
            || self.joints.is_dirty()
            || self.firing_sets.is_dirty()
            || self.squads.is_dirty()
            || self.squad_groups.is_dirty()
            || self.swarms.is_dirty()
            || self.flocks.is_dirty()
            || self.command_scripts.is_dirty()
            || self.cs_records.is_dirty()
            || self.vocalisations.is_dirty()
    }

    /// The section's canonical bytes: each pool (length-prefixed), then each block and word.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        macro_rules! pool {
            ($($p:ident),*) => {$({
                let b = self.$p.encode();
                w.u32(b.len() as u32);
                w.bytes(&b);
            })*};
        }
        pool!(
            actors, props, prop_refs, tracks, clumps, joints, firing_sets, squads, squad_groups, swarms, flocks,
            command_scripts, cs_records, vocalisations, recorded
        );
        self.globals.write(&mut w);
        self.player_slots.write(&mut w);
        self.cs_context.write(&mut w);
        self.dialogue.write(&mut w);
        self.path_refs.write(&mut w);
        self.swarm_globals.write(&mut w);
        self.flock_globals.write(&mut w);
        self.script_globals.write(&mut w);
        self.sight_cache.write(&mut w);
        for s in &self.swarm_spawners {
            s.write(&mut w);
        }
        w.u8(self.byte_4f55e0);
        w.u8(self.byte_4f55e5);
        w.u16(self.word_4686c4 as u16);
        w.u32(self.current_actor);
        w.u16(self.word_4f5768 as u16);
        w.finish()
    }

    /// The store a saved section holds; the pools take this store's capacities.
    pub fn decode(&self, version: u16, body: &[u8]) -> Result<Ai, RestoreError> {
        if version != VERSION {
            return Err(RestoreError::SectionVersion { kind: kind::AI, version });
        }
        let mut r = Reader::new(body);
        let mut ai = Ai::with_limits(self.limits);
        macro_rules! pool {
            ($($p:ident: $name:expr),*) => {$({
                let n = r.u32()? as usize;
                let b = r.take(n)?;
                ai.$p = Pool::decode(kind::AI, self.$p.capacity(), $name, self.$p.version(), b)?;
            })*};
        }
        pool!(
            actors: name::ACTOR, props: name::PROP, prop_refs: name::PROP, tracks: name::TRACK, clumps: name::CLUMP,
            joints: name::JOINT, firing_sets: name::FIRING_SET, squads: name::SQUAD, squad_groups: name::SQUAD,
            swarms: name::SWARM, flocks: name::FLOCK, command_scripts: name::COMMAND_SCRIPT, cs_records: name::JOINT,
            vocalisations: name::VOCALISATION, recorded: name::RECORDED
        );
        ai.globals = AiGlobals::read(&mut r)?;
        ai.player_slots = PlayerSlots::read(&mut r)?;
        ai.cs_context = CsContext::read(&mut r)?;
        ai.dialogue = DialogueGlobals::read(&mut r)?;
        ai.path_refs = PathRefs::read(&mut r)?;
        ai.swarm_globals = SwarmGlobals::read(&mut r)?;
        ai.flock_globals = FlockGlobals::read(&mut r)?;
        ai.script_globals = ScriptGlobals::read(&mut r)?;
        ai.sight_cache = SightCache::read(&mut r)?;
        for s in &mut ai.swarm_spawners {
            *s = SwarmSpawner::read(&mut r)?;
        }
        ai.byte_4f55e0 = r.u8()?;
        ai.byte_4f55e5 = r.u8()?;
        ai.word_4686c4 = r.u16()? as i16;
        ai.current_actor = r.u32()?;
        ai.word_4f5768 = r.u16()? as i16;
        // A restore puts the arrays in the guest's copy at the next scatter.
        ai.mark_all_dirty();
        Ok(ai)
    }

    /// Marks every slot of every array dirty: the guest's copy is not known to agree.
    pub fn mark_all_dirty(&self) {
        self.actors.mark_all_dirty();
        self.props.mark_all_dirty();
        self.prop_refs.mark_all_dirty();
        self.tracks.mark_all_dirty();
        self.clumps.mark_all_dirty();
        self.joints.mark_all_dirty();
        self.firing_sets.mark_all_dirty();
        self.squads.mark_all_dirty();
        self.squad_groups.mark_all_dirty();
        self.swarms.mark_all_dirty();
        self.flocks.mark_all_dirty();
        self.command_scripts.mark_all_dirty();
        self.cs_records.mark_all_dirty();
        self.vocalisations.mark_all_dirty();
    }
}

/// The tag views of the map the AI runs in (`AiTags::load_guest`), with the map epoch they were
/// read at (`sim_world::map_epoch`). `dispose_map` and `deactivate_bsp` move the epoch
/// (docs/rewrites/engine/world-teardown.md), so a map load or a bsp switch reads them again.
static TAGS: Mutex<Option<((u64, [u32; 4]), Arc<AiTags>)>> = Mutex::new(None);

/// The tag views, read from the guest's loaded tags when the map epoch has moved. A tag the views
/// need that is not there is a named stop.
pub fn tags<M: Mem + ?Sized>(m: &M) -> Arc<AiTags> {
    // The epoch, and the scenario, bsp, globals and tag index words as well: a map load that
    // did not pass the teardown drivers still reads the new map's tags.
    let word = |at: u32| guest_layout::Off::<u32>::new(0).read(m, at).unwrap_or(0);
    let epoch = (sim_world::map_epoch(), [word(0x004e_0350), word(0x004e_0348), word(0x004e_034c), word(0x004e_3b44)]);
    // No map loaded yet (the map lifecycle slots run before the tags are): no views, and
    // nothing held, so the first read after the load is the map's.
    if epoch.1[0] == 0 || epoch.1[3] == 0 {
        return Arc::new(AiTags::default());
    }
    let mut held = TAGS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((e, t)) = &*held
        && *e == epoch
    {
        return Arc::clone(t);
    }
    let t = Arc::new(AiTags::load_guest(m).unwrap_or_else(|f| panic!("sim-ai: the AI's tags could not be read: {f:?}")));
    *held = Some((epoch, Arc::clone(&t)));
    t
}

/// Drops the tag views: the next [`tags`] reads the map that is loaded then. Called by
/// `engine::lifecycle::drop_derived` when the map epoch moves, and by nothing else.
pub fn forget_tags() {
    *TAGS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The AI state shared between the world (which saves it) and the tick (whose seams scatter and
/// import it around a guest call).
pub type Shared = Arc<Mutex<Ai>>;

/// The process's AI state.
pub static AI: LazyLock<Shared> = LazyLock::new(Shared::default);

/// The state, whatever a panicked holder left.
pub fn lock(a: &Mutex<Ai>) -> MutexGuard<'_, Ai> {
    a.lock().unwrap_or_else(|e| e.into_inner())
}

/// The world's AI store, kind 8 (`World::attach`).
pub struct AiStore(pub Shared);

impl Store for AiStore {
    fn kind(&self) -> u16 {
        kind::AI
    }
    fn version(&self) -> u16 {
        VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock(&self.0).encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(lock(&self.0).decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(ai) = state.downcast::<Ai>() {
            *lock(&self.0) = *ai;
        }
    }
    fn handle(&self) -> Option<&dyn Any> {
        Some(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use guest_layout::FlatRam;

    use super::*;

    /// Guest memory with an `Ai` of three clumps (the middle one freed) laid out and scattered,
    /// and the process's reader over it.
    fn laid() -> Arc<Mutex<FlatRam>> {
        let mut ai = Ai::new();
        let mut handles = Vec::new();
        for first in [7u32, 8, 9] {
            let mut c = Clump::default();
            c.set_first_actor(first);
            handles.push(ai.clumps.alloc(c).expect("room"));
        }
        ai.clumps.free(handles[1]).expect("live");
        let mut ram = FlatRam::new(0x0040_0000, 0x0040_0000);
        let mut heap = 0x0060_0000;
        ai.lay_out(&mut ram, &mut heap).expect("lay out");
        ai.mark_all_dirty();
        ai.scatter(&mut ram).expect("scatter");
        let mem = Arc::new(Mutex::new(ram));
        let read = Arc::clone(&mem);
        set_reader(Arc::new(move |addr, buf| read.lock().unwrap().read_bytes(addr, buf)));
        mem
    }

    #[test]
    fn a_refresh_reads_no_record_and_holds_what_a_whole_import_does() {
        let mem = laid();
        let mut lazy = Ai::new();
        lazy.refresh(&*mem.lock().unwrap()).expect("refresh");
        assert_eq!((lazy.clumps.len(), lazy.clumps.high_water(), lazy.clumps.loaded_count()), (2, 3, 0));
        let mut whole = Ai::new();
        whole.import(&*mem.lock().unwrap()).expect("import");
        assert_eq!(lazy.encode(), whole.encode());
        assert_eq!(lazy.clumps.loaded_count(), 2, "the encode read each live clump");
    }

    #[test]
    fn a_scatter_after_a_refresh_writes_the_touched_slot_alone() {
        let mem = laid();
        let mut ai = Ai::new();
        ai.refresh(&*mem.lock().unwrap()).expect("refresh");
        let last = ai.clumps.handle_at(2).expect("slot 2 is live");
        ai.clumps.get_mut(last).expect("live").set_first_actor(42);
        assert_eq!(ai.clumps.loaded_count(), 1);
        ai.scatter(&mut *mem.lock().unwrap()).expect("scatter");
        let mut back = Ai::new();
        back.import(&*mem.lock().unwrap()).expect("import");
        let firsts: Vec<u32> = back.clumps.iter().map(|(_, c)| c.first_actor()).collect();
        assert_eq!(firsts, vec![7, 42]);
    }

    #[test]
    fn a_crossing_over_entry_memory_keeps_no_handle_after_it() {
        use guest_layout::entry::{Cx, Regs};
        let _laid = laid();
        let before = reader_slot().clone().expect("laid set a reader");
        let owned = Arc::new(Mutex::new(guest_layout::testing::FakeGuest::new()));
        let cx = Cx::new(Arc::clone(&owned), Regs::default());
        assert!(cx.process_memory().is_none(), "a harness's memory is the entry's own");
        {
            let _reading = reading(&cx);
            assert!(!Arc::ptr_eq(&before, reader_slot().as_ref().expect("the crossing's reader")));
        }
        drop(cx);
        assert!(Arc::ptr_eq(&before, reader_slot().as_ref().expect("put back")), "the previous reader is back");
        assert_eq!(Arc::strong_count(&owned), 1, "no reader keeps the entry's memory");
    }

    #[test]
    #[should_panic(expected = "inside a crossing's memory closure")]
    fn a_slot_first_touched_inside_a_crossing_panics_by_name() {
        let mem = laid();
        let mut ai = Ai::new();
        ai.refresh(&*mem.lock().unwrap()).expect("refresh");
        let h = ai.clumps.handle_at(0).expect("live");
        crossing(|| ai.clumps.get(h).map(|c| c.first_actor()));
    }
}
