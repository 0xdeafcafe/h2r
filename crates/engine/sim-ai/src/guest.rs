//! The `Ai` store and the guest's AI arrays (docs/engine/sim-ai/ai-port-plan.md, "The store";
//! docs/engine/sim-world/sim-world.md, "The phase stores"; docs/engine/sim-ai/ai-boundary.md,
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
//! The player slots past the guest's two (`Ai::more_player_slots`) are mirrored to their home in guest
//! memory when the hooks mapped one ([`set_more_player_slots_home`]): a crossing in reads the home, a
//! crossing out writes it, so a lifted caller of `1c8180` reads and writes any player's slot through the
//! address it answers. With no home (a harness) the crossing leaves them as the store holds them. A hook's
//! callout also lends them to the process's store for the guest call ([`lend_more_player_slots`]), so an
//! entry the callee reaches sees them either way.
//!
//! Not mirrored: the sight cache (`[0x557c6c]`, a `13e1a0` cache the AI never reads typed). The
//! recorded animation (`[0x4f5724]`) is imported and scattered for its valid byte and the slots a
//! reset frees, but never marked dirty by a restore: `sim_players::screen::Playbacks` fills it.
//!
//! A pointer global that is zero is an array or block the guest has not made (no map loaded): the
//! import leaves the Rust side empty and the scatter writes nothing there.

use std::any::Any;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use guest_layout::{DatumArray, Fault, Field, Mem, MemMut, Off, RecordImage, Span};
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

/// The runs of pointer globals and words an import reads, each read once when the memory allows
/// it (`guest_layout::Span`): `[0x4f55cc, 0x4f55f4)`, `[0x4f9398, 0x4f93a4)`,
/// `[0x502404, 0x502430)`, `[0x5044c4, 0x5044d4)`, `[0x51e9d8, 0x51e9e0)` and
/// `[0x51eca4, 0x51ecb8)`. A value outside them, or in a run the memory cannot read plainly, is
/// read as [`global`] reads it, when it is asked for. An import writes nothing, so the copies stay
/// the guest's for its length.
struct Globals<'m, M: ?Sized> {
    m: &'m M,
    near_actors: Span<'m, M, 0x28>,
    near_dialogue: Span<'m, M, 0x0c>,
    near_scripts: Span<'m, M, 0x2c>,
    near_swarms: Span<'m, M, 0x10>,
    near_squads: Span<'m, M, 0x08>,
    near_flocks: Span<'m, M, 0x14>,
}

impl<'m, M: Mem + ?Sized> Globals<'m, M> {
    fn read(m: &'m M) -> Self {
        Globals {
            m,
            near_actors: Span::read(m, at::PLAYER_SLOTS),
            near_dialogue: Span::read(m, at::VOCALISATIONS),
            near_scripts: Span::read(m, at::CS_RECORDS),
            near_swarms: Span::read(m, at::SWARM_SPAWNERS),
            near_squads: Span::read(m, at::SQUADS),
            near_flocks: Span::read(m, at::FIRING_SETS),
        }
    }

    /// The `T` at `at`, as `Off::<T>::new(0).read(m, at)` reads it.
    fn get<T: Field>(&self, at: u32) -> Result<T, Fault> {
        let n = T::SIZE;
        if self.near_actors.covers(at, n) {
            return self.near_actors.at(at);
        }
        if self.near_dialogue.covers(at, n) {
            return self.near_dialogue.at(at);
        }
        if self.near_scripts.covers(at, n) {
            return self.near_scripts.at(at);
        }
        if self.near_swarms.covers(at, n) {
            return self.near_swarms.at(at);
        }
        if self.near_squads.covers(at, n) {
            return self.near_squads.at(at);
        }
        if self.near_flocks.covers(at, n) {
            return self.near_flocks.at(at);
        }
        Off::<T>::new(0).read(self.m, at)
    }

    /// The pointer global at `at`, as [`global`] reads it.
    fn pointer(&self, at: u32) -> Result<u32, Fault> {
        self.get(at)
    }
}

/// Reads guest memory from outside a memory closure: what an in-place pool loads a slot through.
/// A crossing into the AI installs one for its length ([`reading`]); a harness sets its own
/// ([`set_reader`]).
pub type GuestReader = Arc<dyn Fn(u32, &mut [u8]) -> Result<(), Fault> + Send + Sync>;

static READER: Mutex<Option<GuestReader>> = Mutex::new(None);

fn reader_slot() -> MutexGuard<'static, Option<GuestReader>> {
    READER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Guest memory through the reader installed now ([`set_reader`], [`reading`]), for a read outside
/// a memory closure: a free object or player slot's stale element ([`crate::slots`]). With no
/// reader every read faults.
pub(crate) struct ReaderMem(Option<GuestReader>);

impl ReaderMem {
    pub(crate) fn current() -> Self {
        assert!(!CROSSING.with(|c| c.get()), "sim-ai: a guest read inside a crossing's memory closure");
        #[cfg(test)]
        if let Some(r) = THREAD_READER.with(|t| t.borrow().clone()) {
            return Self(Some(r));
        }
        Self(reader_slot().clone())
    }
}

#[cfg(test)]
thread_local! {
    static THREAD_READER: std::cell::RefCell<Option<GuestReader>> = const { std::cell::RefCell::new(None) };
}

/// For a test: `f` with `r` as this thread's reader for [`ReaderMem`], whatever the process's is, so
/// tests that read guest memory outside a crossing run side by side.
#[cfg(test)]
pub(crate) fn with_thread_reader<R>(r: GuestReader, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<GuestReader>);
    impl Drop for Restore {
        fn drop(&mut self) {
            THREAD_READER.with(|t| *t.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(THREAD_READER.with(|t| t.borrow_mut().replace(r)));
    f()
}

impl guest_layout::Mem for ReaderMem {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
        match &self.0 {
            Some(r) => r(addr, buf),
            None => Err(Fault { addr, len: buf.len() as u32, write: false }),
        }
    }
}

/// `out` from guest memory at `addr` through the reader installed now ([`ReaderMem`]): what retail
/// reads past a table the port holds a copy of. A read that faults, or no reader, is zero, as an
/// unmapped guest read is.
pub(crate) fn guest_bytes(addr: u32, out: &mut [u8]) {
    use guest_layout::Mem as _;
    if ReaderMem::current().read_bytes(addr, out).is_err() {
        out.fill(0);
    }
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

/// The records of one guest array, read in place (docs/engine/sim-ai/ai-boundary.md, "Two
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
        // The bytes go through one buffer the thread keeps, not one allocated a load.
        let mut bytes = LOAD_BUF.with(|b| b.take());
        let image = read_buffer(&mut bytes, T::SIZE);
        let at = self.data.wrapping_add(u32::from(index) * T::SIZE as u32);
        // A slot past the array's mapping (a guest handle of none, read unchecked as retail does)
        // reads zero, as an unmapped guest read does.
        if reader(at, image).is_err() {
            logging::gap!((), "sim-ai gap: {} element read faults; read as zero", self.array);
            image.fill(0);
        }
        let record = T::from_retail(image);
        LOAD_BUF.with(|b| b.set(bytes));
        record
    }
}

thread_local! {
    /// The buffer an in-place slot is loaded through ([`InPlace`]), kept between loads.
    static LOAD_BUF: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) };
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
    g: &Globals<'_, M>,
    array_name: &'static str,
    at: u32,
    take: Take,
) -> Result<Option<(Pool<T>, PoolPlace)>, ImportError> {
    let m = g.m;
    let addr = g.pointer(at)?;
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
    // The crossing's buffers live on the thread and are refilled, not allocated, per pool.
    let mut scratch = IMPORT_SCRATCH.with(|s| s.take());
    let r = import_pool_in(g, array_name, take, &mut scratch, (addr, data, bitmap), (capacity, high, scan, next_salt, stride), valid);
    IMPORT_SCRATCH.with(|s| s.set(scratch));
    r
}

/// The buffers a pool's import reads into, kept between imports.
#[derive(Default)]
struct ImportScratch {
    words: Vec<u8>,
    elements: Vec<u8>,
    window: Vec<u8>,
    group: Vec<u32>,
}

// Guest reads overwrite their whole destination on success. Keep the
// largest initialized prefix across pools, including after a small pool.
// The caller must discard the prefix on a fault or explicitly zero it.
fn read_buffer(bytes: &mut Vec<u8>, len: usize) -> &mut [u8] {
    if bytes.len() < len {
        bytes.resize(len, 0);
    }
    &mut bytes[..len]
}

thread_local! {
    static IMPORT_SCRATCH: std::cell::Cell<ImportScratch> = std::cell::Cell::new(ImportScratch::default());
}

/// [`import_pool`] after the header: the bitmap, then the records or salts, into `scratch`.
fn import_pool_in<T: RecordImage + 'static, M: Mem + ?Sized>(
    g: &Globals<'_, M>,
    array_name: &'static str,
    take: Take,
    scratch: &mut ImportScratch,
    (addr, data, bitmap): (u32, u32, u32),
    (capacity, high, scan, next_salt, stride): (u32, u32, u32, u16, u32),
    valid: bool,
) -> Result<Option<(Pool<T>, PoolPlace)>, ImportError> {
    let m = g.m;
    let corrupt = |what| ImportError::Corrupt { array: array_name, what };
    let ImportScratch { words, elements, window, group } = scratch;
    let words = read_buffer(words, (high.div_ceil(32) * 4) as usize);
    if high > 0 {
        m.read_bytes(bitmap, words)?;
    }
    let bit = |slot: u32| {
        let word = u32::from_le_bytes(words[(slot >> 5) as usize * 4..][..4].try_into().expect("four bytes"));
        word & (1 << (slot & 31)) != 0
    };
    let mut pool = match take {
        Take::Whole => {
            let elements = read_buffer(elements, (high * stride) as usize);
            if high > 0 {
                m.read_bytes(data, elements)?;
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
            // only a set bit's salt is read ([`read_salts`]).
            let salts = read_salts(m, data, stride, high, bit, window, group)?;
            let source = Arc::new(InPlace::<T> { array: array_name, data, _record: std::marker::PhantomData });
            Pool::in_place(capacity, next_salt, scan, salts, source).map_err(corrupt)?
        }
    };
    // The header's valid byte: `data_make_valid` sets it, the map's disposal clears it.
    pool.set_valid(valid);
    Ok(Some((pool, PoolPlace { addr, data, bitmap, capacity, stride })))
}

/// Where a pool's guest array lay when a crossing last read it: the array header, its data and
/// bitmap, and the capacity and stride they span. Not state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolPlace {
    addr: u32,
    data: u32,
    bitmap: u32,
    capacity: u32,
    stride: u32,
}

impl PoolPlace {
    /// The bytes a pool read from here stands for: the header, every element and the bitmap.
    fn ranges(&self) -> [(u32, u32); 3] {
        [
            (self.addr, DatumArray::SIZE),
            (self.data, self.capacity.saturating_mul(self.stride)),
            (self.bitmap, self.capacity.div_ceil(32) * 4),
        ]
    }
}

/// What a watched crossing ([`Ai::refresh_with`]) knows of the last read, beside the store: each
/// pool's place and the write watch's drain the store agrees with the guest at. Not state: a new
/// or decoded store has none, and its first crossing reads every pool.
#[derive(Clone, Debug, Default)]
pub struct Watched {
    /// `(watch, drain)`, set by the watch's reader in `sim-bridge` right after it read the store.
    pub read_at: Option<u64>,
    places: [PoolPlace; POOLS],
    /// Each block's address and the bytes the guest held there at the last read or scatter.
    blocks: [BlockImage; BLOCKS],
    /// The swarm spawners' address and the records the guest held there at the last read or
    /// scatter: a scatter of records equal to them touches neither the guest nor an encoding.
    spawners: Option<(u32, Vec<SwarmSpawner>)>,
    /// The flock tables' bytes the store's tables were decoded from; empty before a read.
    flock_tables: Vec<u8>,
}

/// The blocks a crossing reads and scatters: the globals, player slots, dialogue, path references
/// and the swarm, flock and script globals.
const BLOCKS: usize = 7;

/// A block's address in the guest and the bytes the guest holds there as of the last read or
/// scatter of the store. Not state: empty until a crossing reads the block.
#[derive(Clone, Debug, Default)]
struct BlockImage {
    addr: u32,
    image: Vec<u8>,
}

/// Blocks a watched crossing kept as held, and blocks it read, for the tests and the profiles.
pub static BLOCKS_KEPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static BLOCKS_READ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Blocks a scatter found equal to the guest's bytes without reading them, and blocks it compared
/// with the guest's.
pub static BLOCKS_SKIPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Spawner scatters that found the records unchanged since the last read or scatter.
pub static SPAWNERS_SKIPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static BLOCKS_COMPARED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The pools a crossing reads.
const POOLS: usize = 15;

/// Pools a watched crossing kept as held, and pools it read, for the tests and the profiles.
pub static POOLS_KEPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static POOLS_READ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The datum header's valid byte.
const VALID: u32 = 0x29;

/// Bytes of the window [`read_salts`] reads plainly at once: one guest page, the span a fast
/// page table answers for in one lookup.
const SALT_WINDOW: u32 = 0x1000;

/// The salt of each slot below `high` whose bit is set (0 for the others), the element at
/// `data + slot * stride`. The set slots whose salts lie between the first of them and the end
/// of its page are read in one plain read of the span from that salt to the last one's end, when
/// the memory allows it and there are two or more; otherwise each salt is its own two-byte read,
/// in slot order, the first fault returned, as reading them one by one does.
fn read_salts<M: Mem + ?Sized>(
    m: &M,
    data: u32,
    stride: u32,
    high: u32,
    bit: impl Fn(u32) -> bool,
    window: &mut Vec<u8>,
    group: &mut Vec<u32>,
) -> Result<Vec<u16>, Fault> {
    let mut salts = vec![0u16; high as usize];
    let mut slot = 0;
    while slot < high {
        if !bit(slot) {
            slot += 1;
            continue;
        }
        let first = slot;
        let start = first * stride;
        // The set slots whose two salt bytes end inside the window from `start` to the end of
        // its page.
        let limit = SALT_WINDOW - (data.wrapping_add(start) & (SALT_WINDOW - 1));
        group.clear();
        group.push(first);
        let mut next = first + 1;
        while next < high && (next * stride).checked_add(2).is_some_and(|end| end - start <= limit) {
            if bit(next) {
                group.push(next);
            }
            next += 1;
        }
        let last = *group.last().expect("one slot");
        let len = (last * stride + 2 - start) as usize;
        if group.len() > 1 && m.read_plain(data.wrapping_add(start), read_buffer(window, len)) {
            for &s in group.iter() {
                let at =(s * stride - start) as usize;
                salts[s as usize] = u16::from_le_bytes([window[at], window[at + 1]]);
            }
        } else {
            for &s in group.iter() {
                salts[s as usize] = Off::<u16>::new(0).read(m, data.wrapping_add(s * stride))?;
            }
        }
        slot = next;
    }
    Ok(salts)
}

/// Records a watched crossing carried over from the pool it read again, for the tests and the
/// profiles ([`retain_records`]).
pub static RECORDS_KEPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Moves the records `held` had loaded into `pool`, the same array read again, for the slots whose
/// element `unwritten` vouches for (docs/engine/sim-ai/ai-boundary.md, "Two copies, one
/// state"): the guest holds those elements as `held` loaded them, so the record stays loaded and
/// is not read and decoded again when a port next touches it. Nothing is kept when the array moved
/// (another data address, capacity or stride). A debug build checks each kept record against the
/// guest's element.
fn retain_records<T: RecordImage + 'static, M: Mem + ?Sized>(
    m: &M,
    pool: &mut Pool<T>,
    mut held: Pool<T>,
    was: PoolPlace,
    now: PoolPlace,
    unwritten: &dyn sim_objects::Unwritten,
) {
    if was.data != now.data || was.capacity != now.capacity || was.stride != now.stride || now.data == 0 {
        return;
    }
    let stride = now.stride;
    let kept = pool.keep_loaded(&mut held, |slot| unwritten.unwritten(now.data.wrapping_add(u32::from(slot) * stride), stride));
    RECORDS_KEPT.fetch_add(kept as u64, std::sync::atomic::Ordering::Relaxed);
    if cfg!(debug_assertions) && kept != 0 {
        for slot in 0..pool.high_water() as u16 {
            let Some(record) = pool.handle_at(slot).and_then(|h| pool.get_loaded(h)) else { continue };
            let mut guest = vec![0u8; stride as usize];
            if m.read_bytes(now.data.wrapping_add(u32::from(slot) * stride), &mut guest).is_ok() {
                let skip = T::SALT_BYTES;
                assert!(record.to_retail()[skip..] == guest[skip..], "a kept {} record differs from the guest's slot {slot}", T::NAME);
            }
        }
    }
}

/// `bytes` into the guest at `at` where they differ from what it holds there, one store per run
/// of differing bytes (runs closer than [`RUN_GAP`] joined): the arena ends as a whole store
/// leaves it, and a record the port borrowed and left as it was writes nothing, so its pages stay
/// unwritten for the next watched crossing ([`Ai::refresh_with`]).
fn store_runs<M: MemMut + ?Sized>(m: &mut M, at: u32, bytes: &[u8]) -> Result<(), Fault> {
    with_buf(bytes.len(), |held| {
        m.read_bytes(at, held)?;
        write_differences(m, at, bytes, held)
    })
}

fn write_differences<M: MemMut + ?Sized>(m: &mut M, at: u32, bytes: &[u8], held: &[u8]) -> Result<(), Fault> {
    let mut i = 0;
    loop {
        // A dirty actor usually changes a few fields in a large image.
        // Compare equal blocks in bulk, then locate the exact first byte
        // of a run. The writes must not include any block padding.
        const BLOCK: usize = 64;
        while i + BLOCK <= bytes.len() && held[i..i + BLOCK] == bytes[i..i + BLOCK] {
            i += BLOCK;
        }
        let Some(start) = (i..bytes.len()).find(|&j| held[j] != bytes[j]) else { break Ok(()) };
        let mut end = start + 1;
        let mut same = 0;
        let mut j = end;
        while j < bytes.len() && same < RUN_GAP {
            if held[j] != bytes[j] {
                end = j + 1;
                same = 0;
            } else {
                same += 1;
            }
            j += 1;
        }
        if let Err(f) = m.write_bytes(at.wrapping_add(start as u32), &bytes[start..end]) {
            break Err(f);
        }
        // The equal bytes after end have already been checked.
        i = j;
    }
}

/// Equal bytes between two changed ones that [`store_runs`] still stores in one run.
const RUN_GAP: usize = 16;

/// The dirty slots of `pool` into the guest's array at `at`, then the header words; the pool is
/// clean after. A pool whose array the guest has not made is left as it is. Each element, bitmap
/// word and header word is stored only where it differs from the guest's ([`store_runs`]).
fn scatter_pool<T: RecordImage + Record, M: MemMut + ?Sized>(m: &mut M, at: u32, pool: &Pool<T>) -> Result<(), Fault> {
    let dirty = pool.dirty_slots();
    let addr = global(&*m, at)?;
    if addr == 0 {
        pool.clear_dirty();
        return Ok(());
    }
    // The valid byte is neither a slot nor dirty-tracked: stored when the guest's differs, so a
    // pool the entry left alone keeps its header page unwritten for the next watched crossing.
    let valid = [u8::from(pool.is_valid())];
    let mut held = [0u8];
    m.read_bytes(addr.wrapping_add(VALID), &mut held)?;
    if held != valid {
        m.write_bytes(addr.wrapping_add(VALID), &valid)?;
    }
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
        let held_word = Off::<u32>::new(0).read(&*m, word_at)?;
        let mut word = held_word;
        let live = pool.handle_at(slot as u16);
        if live.is_some_and(|h| pool.get_loaded(h).is_none()) {
            // A live slot never loaded is the guest's record already.
            continue;
        }
        match live.and_then(|h| pool.get_loaded(h).map(|r| (h, r))) {
            Some((h, record)) => {
                let mut bytes = record.to_retail();
                bytes[..2].copy_from_slice(&h.salt().to_le_bytes());
                store_runs(m, element, &bytes)?;
                word |= 1 << (slot & 31);
            }
            None => {
                store_runs(m, element, &[0, 0])?;
                word &= !(1 << (slot & 31));
            }
        }
        if word != held_word {
            m.write_bytes(word_at, &word.to_le_bytes())?;
        }
    }
    // The allocation state's four fields are adjacent: one store when the memory allows it, and
    // none when the guest holds them already.
    const STATE: [(u32, u32); 4] = [(0x34, 4), (0x38, 4), (0x3c, 4), (0x40, 2)];
    let mut head = [0u8; 0x42];
    head[0x34..0x38].copy_from_slice(&(pool.free_scan_start() as i32).to_le_bytes());
    head[0x38..0x3c].copy_from_slice(&(pool.high_water() as i32).to_le_bytes());
    head[0x3c..0x40].copy_from_slice(&(pool.len() as i32).to_le_bytes());
    head[0x40..0x42].copy_from_slice(&pool.next_salt().to_le_bytes());
    let mut held = [0u8; 0x42];
    m.read_fields(addr, &mut held, &STATE)?;
    if held[0x34..0x42] != head[0x34..0x42] {
        m.write_fields(addr, &head, &STATE)?;
    }
    pool.clear_dirty();
    Ok(())
}

/// The block the pointer global `at` names, read in with its address and the guest's bytes:
/// `None` while the guest has not made it.
fn import_block<T: RecordImage, M: Mem + ?Sized>(g: &Globals<'_, M>, at: u32) -> Result<Option<(T, BlockImage)>, Fault> {
    let addr = g.pointer(at)?;
    if addr == 0 {
        return Ok(None);
    }
    let mut bytes = vec![0u8; T::SIZE];
    g.m.read_bytes(addr, &mut bytes)?;
    Ok(Some((T::from_retail(&bytes), BlockImage { addr, image: bytes })))
}

/// The block into the guest when its bytes differ from the guest's: a block the entry left alone
/// stores nothing, so its page stays unwritten for the next watched crossing ([`Ai::refresh_with`]).
/// `held` is what the last read or scatter found the guest's bytes to be: a block that encodes to
/// them again is not read from the guest (debug builds check the guest still holds them), and
/// `held` is the block's bytes after.
fn scatter_block<M: MemMut + ?Sized>(m: &mut M, at: u32, image: &[u8], held: &mut BlockImage) -> Result<(), Fault> {
    let addr = global(&*m, at)?;
    if addr == 0 {
        return Ok(());
    }
    if held.addr == addr && held.image == image {
        BLOCKS_SKIPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if cfg!(debug_assertions) {
            with_buf(image.len(), |now| {
                m.read_bytes(addr, now)?;
                assert_eq!(now, image, "the AI block at {at:#x} changed in the guest since the store last read it");
                Ok(())
            })?;
        }
        return Ok(());
    }
    BLOCKS_COMPARED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    store_changed(m, addr, image)?;
    held.addr = addr;
    held.image.clear();
    held.image.extend_from_slice(image);
    Ok(())
}

thread_local! {
    /// The buffer a scatter reads the guest's bytes into to compare them, kept between stores.
    static COMPARE_BUF: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) };
}

/// A full read always overwrites the requested prefix. Keep the larger
/// backing store initialised when a small block follows a large one.
fn with_buf(len: usize, read: impl FnOnce(&mut [u8]) -> Result<(), Fault>) -> Result<(), Fault> {
    let mut buf = COMPARE_BUF.take();
    let result = read(read_buffer(&mut buf, len));
    COMPARE_BUF.set(buf);
    result
}

/// `bytes` stored at `at` when the guest's differ, as a block is ([`scatter_block`]).
fn store_changed<M: MemMut + ?Sized>(m: &mut M, at: u32, bytes: &[u8]) -> Result<(), Fault> {
    with_buf(bytes.len(), |held| {
        m.read_bytes(at, held)?;
        if held != bytes {
            m.write_bytes(at, bytes)?;
        }
        Ok(())
    })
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
        crossing(|| self.read_in(m, Take::Whole, None))
    }

    /// A crossing into the AI (docs/engine/sim-ai/ai-boundary.md, "Two copies, one state"):
    /// each array's header, bitmap and live salts, and the blocks, replacing what the Rust side
    /// holds (a crossing out scattered it). No record is read: a slot is read through the
    /// process's [`GuestReader`] the first time a port touches it.
    pub fn refresh<M: Mem + ?Sized>(&mut self, m: &M) -> Result<(), ImportError> {
        crossing(|| self.read_in(m, Take::InPlace, None))
    }

    /// [`Self::refresh`] with a write watch's vouch: a pool whose global names the array the last
    /// crossing read, which holds no write of its own and whose header, elements and bitmap
    /// `unwritten` vouches for is kept as held, its loaded records with it; every other pool, and
    /// every block the watch cannot vouch for and every word, is read as [`Self::refresh`] reads it. The caller passes a vouch only
    /// for a store read at or after its watch's previous drain ([`Watched::read_at`]).
    pub fn refresh_with<M: Mem + ?Sized>(&mut self, m: &M, unwritten: &dyn sim_objects::Unwritten) -> Result<(), ImportError> {
        crossing(|| self.read_in(m, Take::InPlace, Some(unwritten)))
    }

    /// The span a crossing's write watch should cover for [`Self::refresh_with`]: every pool's
    /// header, elements and bitmap as the last crossing found them. `None` before one.
    pub fn read_span(&self) -> Option<(u32, u32)> {
        self.watched
            .places
            .iter()
            .filter(|p| p.addr != 0)
            .flat_map(|p| p.ranges())
            .chain(self.watched.blocks.iter().filter(|b| b.addr != 0).map(|b| (b.addr, b.image.len() as u32)))
            .chain(self.watched.spawners.iter().map(|(at, records)| (*at, (records.len() * SwarmSpawner::SIZE) as u32)))
            .filter(|&(_, len)| len != 0)
            .map(|(a, len)| (a, a.saturating_add(len)))
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }

    /// The guest's arrays and blocks into the store, replacing what it holds: the guest's
    /// writers are authoritative until a port owns them. A part the guest has not made keeps its
    /// empty form.
    fn read_in<M: Mem + ?Sized>(&mut self, m: &M, take: Take, keep: Option<&dyn sim_objects::Unwritten>) -> Result<(), ImportError> {
        self.stale.clear();
        let g = Globals::read(m);
        let mut index = 0usize;
        macro_rules! pool {
            ($field:ident, $name:literal, $seed:expr, $at:expr) => {
                let i = index;
                index += 1;
                let place = self.watched.places[i];
                let kept = match keep {
                    Some(u) => {
                        place.addr != 0
                            && g.pointer($at)? == place.addr
                            && !self.$field.is_dirty()
                            && place.ranges().iter().all(|&(a, len)| len == 0 || u.unwritten(a, len))
                    }
                    None => false,
                };
                if kept {
                    POOLS_KEPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                } else {
                    POOLS_READ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    // The records the store had loaded stay loaded for the slots whose element no
                    // store reached: a write to one actor does not cost the others their loads.
                    let retain = keep.filter(|_| place.addr != 0 && !self.$field.is_dirty());
                    let (pool, now) = match import_pool(&g, $name, $at, take)? {
                        Some((p, now)) => (p, now),
                        None => (Pool::new(self.$field.capacity(), $seed), PoolPlace::default()),
                    };
                    let held = std::mem::replace(&mut self.$field, pool);
                    if let Some(u) = retain {
                        retain_records(m, &mut self.$field, held, place, now, u);
                    }
                    self.watched.places[i] = now;
                }
            };
        }
        let mut block_index = 0usize;
        macro_rules! block {
            ($field:ident, $at:expr) => {
                let i = block_index;
                block_index += 1;
                // A block the guest left alone since the store last read or scattered it is kept:
                // its bytes are in the store.
                let kept = match keep {
                    Some(u) => {
                        let held = &self.watched.blocks[i];
                        held.addr != 0 && g.pointer($at)? == held.addr && u.unwritten(held.addr, held.image.len() as u32)
                    }
                    None => false,
                };
                if kept {
                    BLOCKS_KEPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    debug_assert!(
                        {
                            let held = &self.watched.blocks[i];
                            let mut now = vec![0u8; held.image.len()];
                            m.read_bytes(held.addr, &mut now).is_ok_and(|()| now == held.image)
                        },
                        "a block the watch vouched for changed in the guest"
                    );
                } else {
                    BLOCKS_READ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    match import_block(&g, $at)? {
                        Some((block, held)) => (self.$field, self.watched.blocks[i]) = (block, held),
                        None => (self.$field, self.watched.blocks[i]) = (Default::default(), BlockImage::default()),
                    }
                }
            };
        }
        block!(globals, at::GLOBALS);
        block!(player_slots, at::PLAYER_SLOTS);
        // The slots past the guest's two, from their home: what a lifted caller of `1c8180` or the
        // players' delete and swap wrote there since the last crossing out.
        read_home(m, more_player_slots_home(), &mut self.more_player_slots);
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
        // The macro counts on past the last block.
        let _ = block_index;
        // The spawners: five records in one block, read as one span when the memory allows it,
        // else a record at a time.
        let spawners = g.pointer(at::SWARM_SPAWNERS)?;
        // Records the guest left alone since the store last read or scattered them are kept, as a
        // block is.
        let spawners_kept = keep.is_some_and(|u| {
            matches!(&self.watched.spawners, Some((held, records)) if *held == spawners && spawners != 0
                && *records == self.swarm_spawners
                && u.unwritten(spawners, (records.len() * SwarmSpawner::SIZE) as u32))
        });
        if spawners_kept {
            BLOCKS_KEPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        } else if spawners != 0 {
            let n = self.swarm_spawners.len();
            let mut bytes = vec![0u8; n * SwarmSpawner::SIZE];
            let fields: Vec<(u32, u32)> =
                (0..n).map(|i| ((i * SwarmSpawner::SIZE) as u32, SwarmSpawner::SIZE as u32)).collect();
            m.read_fields(spawners, &mut bytes, &fields)?;
            for (s, record) in self.swarm_spawners.iter_mut().zip(bytes.chunks(SwarmSpawner::SIZE)) {
                *s = SwarmSpawner::from_retail(record);
            }
            self.watched.spawners = Some((spawners, self.swarm_spawners.clone()));
        } else {
            self.watched.spawners = None;
        }
        let mut words = [0u8; 16];
        for (i, a) in at::CS_CONTEXT.iter().enumerate() {
            words[i * 4..i * 4 + 4].copy_from_slice(&g.get::<[u8; 4]>(*a)?);
        }
        self.cs_context = CsContext::from_retail(&words);
        self.byte_4f55e0 = g.get::<u8>(at::BYTE_4F55E0)?;
        self.byte_4f55e5 = g.get::<u8>(at::BYTE_4F55E5)?;
        self.word_4686c4 = g.get::<i16>(at::WORD_4686C4)?;
        self.current_actor = g.pointer(at::CURRENT_ACTOR)?;
        self.word_4f5768 = g.get::<i16>(at::WORD_4F5768)?;
        // The tables the guest's init built: decoded again only when their bytes changed.
        with_buf(FLOCK_TABLE_BYTES, |tables| {
            m.read_bytes(at::FLOCK_TABLES, tables)?;
            if tables != self.watched.flock_tables.as_slice() {
                self.flock_tables = tables_from(tables);
                self.watched.flock_tables.clear();
                self.watched.flock_tables.extend_from_slice(tables);
            }
            Ok(())
        })?;
        self.limits_from_pools();
        debug_assert_eq!(index, POOLS);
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
    pub fn scatter<M: MemMut + ?Sized>(&mut self, m: &mut M) -> Result<(), Fault> {
        crossing(|| self.scatter_in(m))
    }

    fn scatter_in<M: MemMut + ?Sized>(&mut self, m: &mut M) -> Result<(), Fault> {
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
        // These unsalted byte records already hold their full guest image.
        // A watched comparison need not allocate a second copy per block.
        scatter_block(m, at::GLOBALS, &self.globals.bytes, &mut self.watched.blocks[0])?;
        scatter_block(m, at::PLAYER_SLOTS, &self.player_slots.bytes, &mut self.watched.blocks[1])?;
        write_home(m, more_player_slots_home(), &self.more_player_slots);
        scatter_block(m, at::DIALOGUE, &self.dialogue.bytes, &mut self.watched.blocks[2])?;
        scatter_block(m, at::PATH_REFS, &self.path_refs.bytes, &mut self.watched.blocks[3])?;
        scatter_block(m, at::SWARM_GLOBALS, &self.swarm_globals.bytes, &mut self.watched.blocks[4])?;
        scatter_block(m, at::FLOCK_GLOBALS, &self.flock_globals.bytes, &mut self.watched.blocks[5])?;
        scatter_block(m, at::SCRIPT_GLOBALS, &self.script_globals.bytes, &mut self.watched.blocks[6])?;
        let spawners = global(&*m, at::SWARM_SPAWNERS)?;
        if spawners != 0 {
            // Adjacent records: one store when the memory allows it, else a store each.
            // Stored only when the guest's differ, as a block is ([`scatter_block`]). Records
            // equal to what the last read or scatter found the guest holding are not encoded,
            // read or compared at all.
            let unchanged = matches!(&self.watched.spawners, Some((at, held)) if *at == spawners && *held == self.swarm_spawners);
            if unchanged {
                SPAWNERS_SKIPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if cfg!(debug_assertions) {
                    with_buf(self.swarm_spawners.len() * SwarmSpawner::SIZE, |now| {
                        m.read_bytes(spawners, now)?;
                        for (bytes, spawner) in now.chunks_exact(SwarmSpawner::SIZE).zip(&self.swarm_spawners) {
                            assert_eq!(bytes, spawner.bytes, "the swarm spawners changed in the guest since the store last read them");
                        }
                        Ok(())
                    })?;
                }
            } else {
                let mut image = Vec::with_capacity(self.swarm_spawners.len() * SwarmSpawner::SIZE);
                for spawner in &self.swarm_spawners {
                    image.extend_from_slice(&spawner.bytes);
                }
                let fields: Vec<(u32, u32)> = (0..self.swarm_spawners.len())
                    .map(|i| ((i * SwarmSpawner::SIZE) as u32, SwarmSpawner::SIZE as u32))
                    .collect();
                with_buf(image.len(), |held| {
                    m.read_fields(spawners, held, &fields)?;
                    if held != image.as_slice() {
                        m.write_fields(spawners, &image, &fields)?;
                    }
                    Ok(())
                })?;
                self.watched.spawners = Some((spawners, self.swarm_spawners.clone()));
            }
        }
        // The four words in two adjacent pairs, each pair one store when the memory allows it.
        let words = &self.cs_context.bytes;
        let base = at::CS_CONTEXT[0];
        let mut image = [0u8; 0x24];
        let mut fields = [(0u32, 4u32); 4];
        for (i, a) in at::CS_CONTEXT.iter().enumerate() {
            let off = a - base;
            image[off as usize..off as usize + 4].copy_from_slice(&words[i * 4..i * 4 + 4]);
            fields[i] = (off, 4);
        }
        let mut held = [0u8; 0x24];
        m.read_fields(base, &mut held, &fields)?;
        // The bytes between the fields are not compared: `read_fields` leaves them unspecified.
        let differs = fields.iter().any(|&(o, n)| held[o as usize..(o + n) as usize] != image[o as usize..(o + n) as usize]);
        if differs {
            m.write_fields(base, &image, &fields)?;
        }
        store_changed(m, at::CURRENT_ACTOR, &self.current_actor.to_le_bytes())?;
        store_changed(m, at::WORD_4F5768, &self.word_4f5768.to_le_bytes())?;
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
        w.u32(self.more_player_slots.len() as u32);
        for s in &self.more_player_slots {
            s.write(&mut w);
        }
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
        // The slots past the guest's two: as many as this store's limits make.
        if r.u32()? as usize != ai.more_player_slots.len() {
            return Err(RestoreError::Corrupt { kind: kind::AI, what: "player slots past the guest's two" });
        }
        for s in &mut ai.more_player_slots {
            *s = PlayerSlot::read(&mut r)?;
        }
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
/// (docs/engine/engine/world-teardown.md), so a map load or a bsp switch reads them again.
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

/// Before a hook's guest call: the store's player slots past the guest's two go to the process's
/// store ([`AI`]), which a hook holds empty while it runs. An entry the callee reaches takes that store
/// and reads the guest's for the rest, so it sees every player's slot; what it writes there comes
/// back with [`take_back_more_player_slots`]. (The AI row lends its whole store for a callout.)
pub fn lend_more_player_slots(ai: &Ai) {
    lock(&AI).more_player_slots.clone_from(&ai.more_player_slots);
}

/// After a hook's guest call: the player slots past the guest's two as the process's store holds them
/// now ([`lend_more_player_slots`]).
pub fn take_back_more_player_slots(ai: &mut Ai) {
    ai.more_player_slots.clone_from(&lock(&AI).more_player_slots);
}

/// Where the player slots past the guest's two live in guest memory, 0 for nowhere
/// (docs/engine/sim-ai/ai-port-plan.md, "Fixed counts"): a block `sim-bridge` maps at install
/// (`sim_ai_entries::install`). A lifted caller of `1c8180` keeps the slot address it answers and
/// reads and writes the slot through it, so every slot needs a guest address: slots 0 and 1 are the
/// guest's block (`[0x4f55cc]`), slot `2 + k` is the home's `k`th. Layout: [`HOME_MAGIC`] once a
/// crossing out wrote the slots, then [`HOME_SLOTS`] slots of `0x1c` bytes.
static MORE_PLAYER_SLOTS_HOME: AtomicU32 = AtomicU32::new(0);

/// Slots the home holds: `Limits::GAME`'s past the guest's two.
pub const HOME_SLOTS: usize = crate::Limits::GAME.player_slots as usize - GUEST_PLAYER_SLOTS;

/// The home's first word once a crossing out has written its slots ("Aips"): before that its zeroed
/// bytes are no slots, and a crossing in leaves the store's as they are.
pub const HOME_MAGIC: u32 = 0x7370_6941;

/// The home's bytes: the magic word and [`HOME_SLOTS`] slots.
pub const HOME_BYTES: u32 = (4 + HOME_SLOTS * PlayerSlot::SIZE) as u32;

/// Sets the home's address (0: none). The hooks call it once they have mapped it.
pub fn set_more_player_slots_home(addr: u32) {
    MORE_PLAYER_SLOTS_HOME.store(addr, std::sync::atomic::Ordering::Relaxed);
}

/// The home's address, 0 when the hooks mapped none.
pub fn more_player_slots_home() -> u32 {
    MORE_PLAYER_SLOTS_HOME.load(std::sync::atomic::Ordering::Relaxed)
}

/// The guest address of player slot `i` in the home at `home`: none for slots 0 and 1 (the guest's
/// block), for no home, and for a slot past [`HOME_SLOTS`].
pub fn home_slot_at(home: u32, i: usize) -> Option<u32> {
    let k = i.checked_sub(GUEST_PLAYER_SLOTS)?;
    (home != 0 && k < HOME_SLOTS).then(|| home + 4 + (k * PlayerSlot::SIZE) as u32)
}

/// Reads the home at `home` into `slots` (the store's own, slot 2 first): true when it did. With no
/// home, no magic word yet or a fault the slots stay as the store holds them.
pub fn read_home<M: Mem + ?Sized>(m: &M, home: u32, slots: &mut [PlayerSlot]) -> bool {
    let n = slots.len().min(HOME_SLOTS);
    if home == 0 || n == 0 {
        return false;
    }
    let mut buf = [0u8; HOME_BYTES as usize];
    let bytes = &mut buf[..4 + n * PlayerSlot::SIZE];
    if m.read_bytes(home, bytes).is_err() {
        return false;
    }
    if u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) != HOME_MAGIC {
        return false;
    }
    for (s, b) in slots.iter_mut().zip(bytes[4..].chunks_exact(PlayerSlot::SIZE)) {
        *s = PlayerSlot::from_retail(b);
    }
    true
}

/// Writes `slots` (the store's own, slot 2 first) and the magic word to the home at `home`, when its
/// bytes differ. A fault (a memory without the hooks' arena: a harness in a process whose plan mapped
/// one elsewhere) logs once and writes nothing.
pub fn write_home<M: MemMut + ?Sized>(m: &mut M, home: u32, slots: &[PlayerSlot]) {
    let n = slots.len().min(HOME_SLOTS);
    if home == 0 || n == 0 {
        return;
    }
    let mut buf = [0u8; HOME_BYTES as usize];
    let image = &mut buf[..4 + n * PlayerSlot::SIZE];
    image[..4].copy_from_slice(&HOME_MAGIC.to_le_bytes());
    for (bytes, slot) in image[4..].chunks_exact_mut(PlayerSlot::SIZE).zip(slots) {
        bytes.copy_from_slice(&slot.bytes);
    }
    let mut current = [0u8; HOME_BYTES as usize];
    let now = &mut current[..image.len()];
    if m.read_bytes(home, now).is_ok() && now == image {
        return;
    }
    if let Err(f) = m.write_bytes(home, image) {
        logging::log_once!(warn, target: "sim-ai", "the player slots' home at {home:#x} is not mapped here ({f:?})");
    }
}

/// The engine's mode word (`[[0x4e6948]+8]`), none when there is no engine or a fault.
fn engine_mode_in<M: Mem + ?Sized>(m: &M) -> Option<u32> {
    let engine = global(m, 0x004e_6948).ok()?;
    if engine == 0 {
        return None;
    }
    global(m, engine.wrapping_add(8)).ok()
}

/// The AI part of the players' delete `14c540` (`eax` the player, at its entry) and of each side of
/// the swap `14c320` (`ebx` the old handle, as it calls `158000` just before), for the slots in the
/// home at `home`: in a game whose engine mode is 1, each slot that holds `player` holds none
/// ([`crate::notices::forget_player`]). The lifted bodies do the same to slots 0 and 1 (`[eax]`,
/// `[eax + 0x1c]`); the next crossing in reads the home into the store.
pub fn forget_player_at_home<M: MemMut + ?Sized>(m: &mut M, home: u32, player: u32) {
    if engine_mode_in(&*m) != Some(1) {
        return;
    }
    let mut slots = vec![PlayerSlot::empty(); HOME_SLOTS];
    if !read_home(&*m, home, &mut slots) {
        return;
    }
    if crate::notices::forget_player(&mut slots, player) {
        write_home(m, home, &slots);
    }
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

    #[test]
    fn alternating_scatter_sizes_only_read_the_requested_prefix() {
        let at = 0x0040_0000;
        let mut ram = FlatRam::new(at, 128);
        store_changed(&mut ram, at, &[0x35; 128]).unwrap();
        store_changed(&mut ram, at + 127, &[0xaa]).unwrap();
        let buf = COMPARE_BUF.take();
        assert!(buf.len() >= 128);
        COMPARE_BUF.set(buf);
        let mut expected = [0x35; 128];
        expected[127] = 0xaa;
        let mut actual = [0; 128];
        ram.read_bytes(at, &mut actual).unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn salt_windows_only_read_the_current_group_and_skip_empty_pages() {
        let base = 0x0040_0000;
        let mut ram = FlatRam::new(base, 2 * SALT_WINDOW as usize);
        let data = base + SALT_WINDOW - 8;
        for i in 0..6 {
            ram.write_bytes(data + i * 4, &(11 + i as u16).to_le_bytes()).unwrap();
        }
        let mut window = Vec::new();
        let mut group = Vec::new();
        let mut scan = |bits: u32, buf: &mut Vec<u8>| {
            read_salts(&ram, data, 4, 6, |i| bits & (1 << i) != 0, buf, &mut group).unwrap()
        };
        assert_eq!(scan(0, &mut window), [0; 6]);
        assert_eq!(scan(0b000101, &mut window), [11, 0, 13, 0, 0, 0]);
        assert!(window.is_empty());
        window.resize(128, 0xff);
        assert_eq!(scan(0b101111, &mut window), [11, 12, 13, 14, 0, 16]);
        assert_eq!(scan(0b001100, &mut window), [0, 0, 13, 14, 0, 0]);
        assert_eq!(&window[14..], &[0xff; 114]);
    }

    /// Guest memory with a laid-out `Ai`, and the process's reader over it for the test's length:
    /// the reader is the process's, so the tests that set it run one at a time.
    struct Laid {
        mem: Arc<Mutex<FlatRam>>,
        _serial: MutexGuard<'static, ()>,
    }

    impl std::ops::Deref for Laid {
        type Target = Mutex<FlatRam>;
        fn deref(&self) -> &Mutex<FlatRam> {
            &self.mem
        }
    }

    /// `ai` laid out and scattered, and the process's reader over it.
    fn lay(mut ai: Ai) -> Laid {
        static SERIAL: Mutex<()> = Mutex::new(());
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let mut ram = FlatRam::new(0x0040_0000, 0x0040_0000);
        let mut heap = 0x0060_0000;
        ai.lay_out(&mut ram, &mut heap).expect("lay out");
        ai.mark_all_dirty();
        ai.scatter(&mut ram).expect("scatter");
        let mem = Arc::new(Mutex::new(ram));
        let read = Arc::clone(&mem);
        set_reader(Arc::new(move |addr, buf| read.lock().unwrap().read_bytes(addr, buf)));
        Laid { mem, _serial: serial }
    }

    /// Guest memory with an `Ai` of three clumps (the middle one freed) laid out and scattered,
    /// and the process's reader over it.
    fn laid() -> Laid {
        let mut ai = Ai::new();
        let mut handles = Vec::new();
        for first in [7u32, 8, 9] {
            let mut c = Clump::default();
            c.set_first_actor(first);
            handles.push(ai.clumps.alloc(c).expect("room"));
        }
        ai.clumps.free(handles[1]).expect("live");
        lay(ai)
    }

    /// Four actors (units 10 to 13) laid out and scattered: each `0x888` bytes, so slots 0 and 3
    /// share no page.
    fn laid_actors() -> Laid {
        let mut ai = Ai::new();
        for unit in [10u32, 11, 12, 13] {
            let mut a = Actor::from_retail(&vec![0u8; Actor::SIZE]);
            a.set_unit(unit);
            ai.actors.alloc(a).expect("room");
        }
        lay(ai)
    }

    /// Where actor slot `slot`'s element lies in `mem`.
    fn actor_at(mem: &FlatRam, slot: u16) -> u32 {
        let header = global(mem, at::ACTORS).expect("laid out");
        DatumArray::at(header).data(mem).expect("laid out") + u32::from(slot) * Actor::SIZE as u32
    }

    /// A pool the guest wrote one element of is read again, and the records the store had loaded
    /// on pages no store reached stay loaded: not read or decoded again, and equal to the guest's.
    /// The written slot's record is the guest's when next touched.
    #[test]
    fn a_watched_refresh_keeps_the_records_on_pages_the_guest_left_alone() {
        use std::sync::atomic::Ordering::Relaxed;
        let mem = laid_actors();
        let span = (0x0040_0000, 0x0080_0000);
        let listed = |pages: Vec<u32>| sim_objects::ListedPages { span, pages };
        let mut ai = Ai::new();
        ai.refresh_with(&*mem.lock().unwrap(), &sim_objects::AnyWritten).expect("refresh");
        let (first, last) = (ai.actors.handle_at(0).expect("live"), ai.actors.handle_at(3).expect("live"));
        assert_eq!(ai.actors.get(first).expect("live").unit(), 10);
        assert_eq!(ai.actors.get(last).expect("live").unit(), 13);
        assert_eq!(ai.actors.loaded_count(), 2);
        let before = mem.lock().unwrap().clone();
        let at = actor_at(&mem.lock().unwrap(), 3) + 0x18;
        mem.lock().unwrap().write_bytes(at, &77u32.to_le_bytes()).expect("store");
        let pages = changed_pages(&before, &mem.lock().unwrap());
        let (read, kept) = (POOLS_READ.load(Relaxed), RECORDS_KEPT.load(Relaxed));
        ai.refresh_with(&*mem.lock().unwrap(), &listed(pages)).expect("refresh");
        assert!(POOLS_READ.load(Relaxed) > read, "the actors were read again");
        assert!(RECORDS_KEPT.load(Relaxed) > kept);
        assert!(ai.actors.get_loaded(first).is_some(), "slot 0 lies on pages no store reached");
        assert!(ai.actors.get_loaded(last).is_none(), "slot 3 was written");
        assert_eq!(ai.actors.get(last).expect("live").unit(), 77);
        let mut whole = Ai::new();
        whole.import(&*mem.lock().unwrap()).expect("import");
        assert_eq!(ai.encode(), whole.encode());
        // A pool with a write of its own keeps nothing: the guest's copy replaces it.
        ai.actors.get_mut(first).expect("live").set_unit(5);
        let before = mem.lock().unwrap().clone();
        mem.lock().unwrap().write_bytes(at, &78u32.to_le_bytes()).expect("store");
        let pages = changed_pages(&before, &mem.lock().unwrap());
        ai.refresh_with(&*mem.lock().unwrap(), &listed(pages)).expect("refresh");
        assert!(ai.actors.get_loaded(first).is_none());
        assert_eq!(ai.actors.get(first).expect("live").unit(), 10);
    }

    /// A scatter stores only the bytes of a record that differ from the guest's: a record the port
    /// borrowed and left as it was stores nothing, and a changed field stores that field's run
    /// alone. The guest's bytes end as a whole store leaves them.
    #[test]
    fn actor_stores_match_byte_runs_across_block_boundaries() {
        let at = 0x4000;
        for len in [2, 63, 64, 65, 127, 128, 129, 0x898] {
            let before = vec![0x4d; len];
            for start in [0, 1, 62, 63, 64, 65, 127, len - 1, len] {
                for gap in [0, 1, RUN_GAP - 1, RUN_GAP, RUN_GAP + 1, 64, 128] {
                    let mut image = before.clone();
                    for i in [start, start + gap + 1, start + gap + 2, start + 191] {
                        if let Some(b) = image.get_mut(i) {
                            *b ^= 0xff;
                        }
                    }
                    // Coalesce individual changed bytes independently of
                    // the scatter's search for the first differing byte.
                    let mut expected = Vec::<(u32, u32)>::new();
                    for i in 0..len {
                        if before[i] == image[i] {
                            continue;
                        }
                        let addr = at + i as u32;
                        match expected.last_mut() {
                            Some((base, size)) if addr - (*base + *size) < RUN_GAP as u32 => {
                                *size = addr - *base + 1;
                            }
                            _ => expected.push((addr, 1)),
                        }
                    }
                    let ram = FlatRam::from_bytes(at, before.clone());
                    let mut m = guest_layout::testing::Logged::new(ram, true);
                    store_runs(&mut m, at, &image).unwrap();
                    let writes: Vec<_> = m.log.borrow().iter().filter(|a| a.write)
                        .map(|a| (a.addr, a.len)).collect();
                    assert_eq!(writes, expected, "len={len} start={start} gap={gap}");
                    assert_eq!(m.inner.bytes(), image);
                }
            }
        }
    }

    #[test]
    fn a_scatter_stores_the_changed_bytes_of_a_record_alone() {
        let mem = laid_actors();
        let mut ai = Ai::new();
        ai.refresh(&*mem.lock().unwrap()).expect("refresh");
        let h = ai.actors.handle_at(2).expect("live");
        ai.actors.get_mut(h).expect("live");
        let mut logged = guest_layout::testing::Logged::new(mem.lock().unwrap().clone(), true);
        ai.scatter(&mut logged).expect("scatter");
        let writes: Vec<u32> = logged.log.borrow().iter().filter(|a| a.write).map(|a| a.addr).collect();
        assert!(writes.is_empty(), "an unchanged record stored: {writes:x?}");
        ai.actors.get_mut(h).expect("live").set_unit(99);
        let element = actor_at(&mem.lock().unwrap(), 2);
        let mut logged = guest_layout::testing::Logged::new(mem.lock().unwrap().clone(), true);
        ai.scatter(&mut logged).expect("scatter");
        let writes: Vec<u32> = logged.log.borrow().iter().filter(|a| a.write).map(|a| a.addr).collect();
        assert!(!writes.is_empty() && writes.iter().all(|&a| (element + 0x18..element + 0x1c).contains(&a)), "stores: {writes:x?}");
        // The arena is what the whole store gives.
        let mut whole = mem.lock().unwrap().clone();
        let mut bytes = ai.actors.get(h).expect("live").to_retail();
        bytes[..2].copy_from_slice(&h.salt().to_le_bytes());
        whole.write_bytes(element, &bytes).expect("store");
        assert_eq!(logged.inner.bytes(), whole.bytes());
    }

    /// The pages whose bytes differ between two copies of the same memory.
    fn changed_pages(before: &FlatRam, after: &FlatRam) -> Vec<u32> {
        let mut pages: Vec<u32> = (before.bytes().iter().zip(after.bytes()).enumerate())
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| (before.base() + i as u32) >> 12)
            .collect();
        pages.dedup();
        pages
    }

    /// A watched crossing keeps every pool whose array the guest left alone, reads a pool whose
    /// pages it wrote, and reads a pool with a write of its own whatever the vouch; what it holds
    /// after is what a whole import holds.
    #[test]
    fn a_watched_refresh_keeps_the_pools_the_guest_left_alone() {
        use std::sync::atomic::Ordering::Relaxed;
        let mem = laid();
        let span = (0x0040_0000, 0x0080_0000);
        let listed = |pages: Vec<u32>| sim_objects::ListedPages { span, pages };
        let mut ai = Ai::new();
        ai.refresh_with(&*mem.lock().unwrap(), &sim_objects::AnyWritten).expect("refresh");
        let span_read = ai.read_span().expect("pools read");
        assert!(span_read.0 >= 0x0060_0000 && span_read.1 <= 0x0080_0000, "{span_read:x?}");
        let kept = POOLS_KEPT.load(Relaxed);
        ai.refresh_with(&*mem.lock().unwrap(), &listed(Vec::new())).expect("refresh");
        assert_eq!(POOLS_KEPT.load(Relaxed) - kept, POOLS as u64);
        // The guest frees clump slot 2: not listed, the held pool stands; listed, it is read.
        let before = mem.lock().unwrap().clone();
        let mut other = Ai::new();
        other.refresh(&*mem.lock().unwrap()).expect("refresh");
        let h = other.clumps.handle_at(2).expect("live");
        other.clumps.free(h).expect("live");
        other.scatter(&mut *mem.lock().unwrap()).expect("scatter");
        let pages = changed_pages(&before, &mem.lock().unwrap());
        assert!(!pages.is_empty());
        ai.refresh_with(&*mem.lock().unwrap(), &listed(Vec::new())).expect("refresh");
        assert_eq!(ai.clumps.len(), 2, "the vouch is the caller's promise");
        ai.refresh_with(&*mem.lock().unwrap(), &listed(pages)).expect("refresh");
        assert_eq!(ai.clumps.len(), 1);
        let mut whole = Ai::new();
        whole.import(&*mem.lock().unwrap()).expect("import");
        assert_eq!(ai.encode(), whole.encode());
        // A pool with a write of its own is read, vouch or not.
        let h = ai.clumps.handle_at(0).expect("live");
        ai.clumps.get_mut(h).expect("live").set_first_actor(99);
        ai.refresh_with(&*mem.lock().unwrap(), &listed(Vec::new())).expect("refresh");
        assert_eq!(ai.clumps.get(h).expect("live").first_actor(), 7);
    }

    /// A scatter of a store the entry left alone stores nothing: the valid bytes, the blocks and
    /// the `.data` words the guest holds already are not written again, so a write watch over
    /// them finds its pages unwritten.
    #[test]
    fn a_scatter_of_an_untouched_store_stores_nothing() {
        let mem = laid();
        let mut ai = Ai::new();
        ai.refresh(&*mem.lock().unwrap()).expect("refresh");
        let mut logged = guest_layout::testing::Logged::new(mem.lock().unwrap().clone(), true);
        ai.scatter(&mut logged).expect("scatter");
        let writes: Vec<u32> = logged.log.borrow().iter().filter(|a| a.write).map(|a| a.addr).collect();
        assert!(writes.is_empty(), "stores: {writes:x?}");
        assert_eq!(logged.inner.bytes(), mem.lock().unwrap().bytes());
    }

    /// The spawners scatter touches the guest only when the records differ from what the last
    /// read or scatter found there: an untouched store reads nothing of them; a changed record is
    /// stored, and the next scatter skips again; a spawner the guest changed and a refresh read
    /// is not scattered back over.
    #[test]
    fn a_scatter_of_unchanged_spawners_does_not_touch_the_guest() {
        use std::sync::atomic::Ordering::Relaxed;
        let mem = laid();
        let mut word = [0u8; 4];
        mem.lock().unwrap().read_bytes(at::SWARM_SPAWNERS, &mut word).expect("laid out");
        let spawners = u32::from_le_bytes(word);
        let mut ai = Ai::new();
        ai.refresh(&*mem.lock().unwrap()).expect("refresh");
        let skipped = SPAWNERS_SKIPPED.load(Relaxed);
        let mut logged = guest_layout::testing::Logged::new(mem.lock().unwrap().clone(), true);
        ai.scatter(&mut logged).expect("scatter");
        let span = spawners..spawners + (ai.swarm_spawners.len() * SwarmSpawner::SIZE) as u32;
        // Debug builds re-read the spawners to check the skip (`scatter`), so only release
        // builds also leave them unread; neither writes them.
        let touched = |logged: &guest_layout::testing::Logged<FlatRam>| {
            logged.log.borrow().iter().any(|a| span.contains(&a.addr) && (a.write || !cfg!(debug_assertions)))
        };
        assert!(!touched(&logged), "the spawners were not written (nor read, in a release build)");
        assert_eq!(SPAWNERS_SKIPPED.load(Relaxed) - skipped, 1);
        // A changed record is stored, once.
        ai.swarm_spawners[3].set_first(0x1234_5678);
        ai.scatter(&mut *mem.lock().unwrap()).expect("scatter");
        let mut back = Ai::new();
        back.import(&*mem.lock().unwrap()).expect("import");
        assert_eq!(back.swarm_spawners[3].first(), 0x1234_5678);
        let skipped = SPAWNERS_SKIPPED.load(Relaxed);
        ai.scatter(&mut *mem.lock().unwrap()).expect("scatter");
        assert_eq!(SPAWNERS_SKIPPED.load(Relaxed) - skipped, 1);
        // The guest changes a record and the store reads it: the old value put back is stored.
        let was = ai.swarm_spawners[3].first();
        let mut guest_side = Ai::new();
        guest_side.refresh(&*mem.lock().unwrap()).expect("refresh");
        guest_side.swarm_spawners[3].set_first(7);
        guest_side.scatter(&mut *mem.lock().unwrap()).expect("scatter");
        ai.refresh(&*mem.lock().unwrap()).expect("refresh");
        assert_eq!(ai.swarm_spawners[3].first(), 7);
        ai.swarm_spawners[3].set_first(was);
        ai.scatter(&mut *mem.lock().unwrap()).expect("scatter");
        let mut back = Ai::new();
        back.import(&*mem.lock().unwrap()).expect("import");
        assert_eq!(back.swarm_spawners[3].first(), was);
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

    /// A refresh, a whole import and a scatter through a memory that allows plain spans against
    /// one that refuses them (`guest_layout::testing::Logged`): the same store, the same bytes,
    /// the same fault (docs/hooking/guest-layout/guest-layout.md, "Span accesses").
    #[test]
    fn the_crossings_read_and_write_the_same_with_spans() {
        use guest_layout::testing::Logged;
        let ram = laid().lock().unwrap().clone();
        let both = |m: &FlatRam| (Logged::new(m.clone(), true), Logged::new(m.clone(), false));
        let (plain, each) = both(&ram);
        let (mut a, mut b) = (Ai::new(), Ai::new());
        a.refresh(&plain).expect("refresh");
        b.refresh(&each).expect("refresh");
        assert_eq!(a.encode(), b.encode());
        assert!(plain.count() < each.count(), "refresh: {} with spans, {} field by field", plain.count(), each.count());
        let (plain, each) = both(&ram);
        let (mut a, mut b) = (Ai::new(), Ai::new());
        a.import(&plain).expect("import");
        b.import(&each).expect("import");
        assert_eq!(a.encode(), b.encode());
        // The same edits scattered: the same bytes.
        for ai in [&mut a, &mut b] {
            let h = ai.clumps.handle_at(2).expect("live");
            ai.clumps.get_mut(h).expect("live").set_first_actor(42);
            ai.mark_all_dirty();
        }
        let (mut plain, mut each) = both(&ram);
        a.scatter(&mut plain).expect("scatter");
        b.scatter(&mut each).expect("scatter");
        assert_eq!(plain.inner.bytes(), each.inner.bytes());
        assert!(plain.count() < each.count(), "scatter: {} with spans, {} field by field", plain.count(), each.count());
        // Memory that ends inside the script globals' run: the same fault.
        let short = FlatRam::from_bytes(ram.base(), ram.bytes()[..(0x0050_2410 - ram.base()) as usize].to_vec());
        let (plain, each) = both(&short);
        let (fa, fb) = (Ai::new().import(&plain), Ai::new().import(&each));
        assert_eq!(fa, fb);
        assert!(fa.is_err());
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
