//! A map's payload copied into its cache slot by the host, at disk speed
//! (docs/runtime/cache-slots-host-copy.md, "The payload, copied by the host").
//!
//! The copy machine `0x2141f0` copies a map's payload one chunk at a time
//! (the chunk size per map type at `0x448ff0`, 1 MiB):
//!
//! ```text
//! state 11 (0x214545)  buffer ready; asked = min(chunk, total - offset)
//!                      submit a copy job (0x1a1210): the guest's job
//!                      worker reads `asked` bytes of the source at `offset`
//!                      into the buffer and writes them to the slot file at
//!                      `offset`, piece by piece, one piece a worker slice
//! state 12 (0x2145c4)  ok = moved == asked; checksum ^= 0x123110(buffer, moved)
//!                      offset += moved; state 13 at the end, else 11
//! ```
//!
//! An 814 MB campaign map is about 800 of those chunks, each waiting on
//! the worker's slices and the frames between machine calls. Here the host
//! does the same chunks itself, before the machine's own call: for each
//! chunk but the last it reads the source and writes the slot through the
//! game's own file handles ([`kernel::Kernel::read_at`], `write_at`, the
//! VFS reads and writes `NtReadFile` and `NtWriteFile` make), folds the
//! chunk into the checksum as `0x123110` does, and leaves the machine's
//! globals as retail's state 12 leaves them after that chunk: the offset,
//! the checksum, the asked and moved counts, the buffer holding the chunk,
//! and the job serial `0x4e28f0` counted once per job. The last chunk is
//! the game's own (its job, its checksum, the check against the header's
//! and the end of the payload), so the copy ends exactly as retail's does.
//! A read or write that does not move a whole chunk stops here with
//! nothing recorded for it, and the game copies that chunk itself and
//! meets the same failure. `H2_FEATURES=-map-copy.direct` leaves every
//! chunk to the game.
//!
//! With `map-copy.alias` the slot is not copied at all
//! (docs/runtime/cache-slots.md, "Slot views", "The copy machine binds the
//! view"): at the payload's first chunk the host binds the slot file as a
//! VFS view of the source ([`PayloadFiles::bind_view`]) at its row's
//! capacity, and leaves the machine as retail's state 12 leaves it after
//! the penultimate chunk. The checksum of those chunks comes from a cache
//! keyed by the source's identity ([`CHECKSUMS`]); the first copy of a
//! source reads it chunk by chunk as the host copy does, writing nothing.
//! The game's own last chunk is a write equal to the source, which the
//! view accepts, and its header write lands in the view's overlay. A bind
//! that fails is logged once and the host copies the payload as above.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::GuestMemory;
use timeline::host_clock::Instant;

/// The sub-feature: on by default; `-map-copy.direct` is its A/B arm.
pub const DIRECT: &str = "map-copy.direct";

/// The sub-feature binding the slot as a view of its source instead of
/// copying: on by default with [`DIRECT`]; `-map-copy.alias` is its A/B
/// arm.
pub const ALIAS: &str = "map-copy.alias";

/// Whether `switches` turn slot views on: the copy machine's feature
/// ([`crate::map_copy::FEATURE`]), [`DIRECT`] and [`ALIAS`], each at its
/// default. The boot reads it before the feature is built, to size the
/// slot rows (`campaign_cache::configure`).
pub fn alias_enabled(switches: &hooks::Switches) -> bool {
    let copy = hooks::Feature::manifest(&crate::map_copy::MapCopy).default_on;
    switches.feature(crate::map_copy::FEATURE, copy)
        && switches.feature(DIRECT, true)
        && switches.feature(ALIAS, true)
}

/// Whether the kernel's files bind slot views ([`ALIAS`]), as the
/// feature's build set it ([`set_alias`]).
static ALIAS_ON: AtomicBool = AtomicBool::new(false);

/// Sets whether the kernel's files bind slot views (`map-copy.alias`, with
/// `map-copy.direct` on).
pub fn set_alias(on: bool) {
    ALIAS_ON.store(on, Ordering::Relaxed);
}

/// The copy machine's globals (docs/runtime/cache-slots.md).
pub mod addr {
    /// The machine's state; 11 and 12 copy the payload.
    pub const STATE: u32 = 0x0055_bd04;
    /// The destination slot (0 to 5).
    pub const SLOT: u32 = 0x0055_bd10;
    /// The source file's handle.
    pub const SOURCE: u32 = 0x0055_bd14;
    /// The chunk buffer and its length (`0x213fe0` allocates it).
    pub const BUFFER: u32 = 0x0055_bd18;
    pub const BUFFER_LEN: u32 = 0x0055_bd1c;
    /// Set to cancel the copy (`0x21462d`).
    pub const CANCEL: u32 = 0x0055_bd20;
    /// The bytes the last job moved, and the bytes it was asked for.
    pub const MOVED: u32 = 0x0055_bcf0;
    pub const ASKED: u32 = 0x0055_bcf4;
    /// The payload's next offset and its end.
    pub const OFFSET: u32 = 0x0055_bcf8;
    pub const TOTAL: u32 = 0x0055_bcfc;
    /// The running checksum, compared at the end with the header's (`0x55b7c0`).
    pub const CHECKSUM: u32 = 0x0055_c02c;
    /// The copy's priority, which picks the chunk size: the request's
    /// (`0x213d20`'s stack argument), raised in place when a caller asks
    /// again for the map being copied (`0x213db6`).
    pub const TYPE: u32 = 0x0055_bf24;
    /// Chunk sizes by priority, [`TYPES`] of them: 256 KiB for 0, 1 MiB for
    /// 1 to 6.
    pub const CHUNKS: u32 = 0x0044_8ff0;
    /// The priorities `0x2141f0` indexes its tables with (`0x448fd4` and
    /// [`CHUNKS`], seven entries each).
    pub const TYPES: u32 = 7;
    /// The job serial, incremented by every job submitted (`0x1a1277`).
    pub const JOB_SERIAL: u32 = 0x004e_28f0;
    /// The slot records: the slot file's handle at `+0`.
    pub const RECORDS: u32 = 0x0055_7c90;
    pub const STRIDE: u32 = 0x804;
    /// The slot table: [`SLOT_ROWS`] rows of {first slot, last slot,
    /// capacity} (main menu, shared, single-player shared, multiplayer,
    /// campaign), the capacities written at boot by `campaign_cache`.
    pub const SLOT_TABLE: u32 = 0x0044_8f98;
    pub const SLOT_ROWS: u32 = 5;
}

/// State 11: the next chunk's job is about to be submitted.
pub const PAYLOAD: u32 = 11;

/// The payload's first byte: the slot's header is the 0x800 before it.
const PAYLOAD_FROM: u32 = 0x800;

/// `0x123110`'s seed for an odd count of qwords.
const SEED: u64 = 0x8040_2010_0804_0201;

/// The XOR of `bytes`' whole qwords, unseeded and not folded.
fn xor_qwords(bytes: &[u8]) -> u64 {
    bytes
        .chunks_exact(8)
        .fold(0, |acc, q| acc ^ u64::from_le_bytes(q.try_into().expect("eight bytes")))
}

fn fold(acc: u64) -> u32 {
    acc as u32 ^ (acc >> 32) as u32
}

/// `0x123110(buffer, len)`: the XOR of the buffer's whole qwords, started
/// from `0x8040201008040201` when their count is odd, folded to 32 bits.
/// The bytes after the last whole qword are not read.
pub fn checksum(bytes: &[u8]) -> u32 {
    let qwords = (bytes.len() as u32 >> 3) as usize;
    let seed = if qwords & 1 == 1 { SEED } else { 0 };
    fold(seed ^ xor_qwords(&bytes[..qwords * 8]))
}

/// The capacity of `slot`'s row in the slot table, if a row holds it.
pub fn slot_capacity(m: &dyn GuestMemory, slot: u32) -> Option<u32> {
    (0..addr::SLOT_ROWS).find_map(|row| {
        let at = addr::SLOT_TABLE + 12 * row;
        let (first, last) = (m.u32(at).ok()?, m.u32(at + 4).ok()?);
        (first <= slot && slot <= last).then(|| m.u32(at + 8).ok()).flatten()
    })
}

/// A whole-payload checksum's key: the source's identity as its slot view
/// bound it, prefixed with `v<SLOT_FORMAT>` as a slot-sources record is,
/// and the payload's byte range.
type ChecksumKey = (String, u32, u32);

/// The XOR of every whole qword of a payload (`0x800..total`, the qwords
/// counted from `0x800`), unseeded and not folded, by source: read once,
/// the first time a source is copied into a slot view, and kept by the
/// files ([`PayloadFiles::stored_checksum`], `vfs::Vfs::slot_checksum`) for
/// the next process.
static CHECKSUMS: Mutex<Option<HashMap<ChecksumKey, u64>>> = Mutex::new(None);

/// A checksum key as the files store it: `<v<SLOT_FORMAT> identity> <from> <to>`.
fn stored_key(key: &ChecksumKey) -> String {
    format!("{} {:#x} {:#x}", key.0, key.1, key.2)
}

fn cached_checksum(files: &dyn PayloadFiles, key: &ChecksumKey) -> Option<u64> {
    if let Some(xor) = CHECKSUMS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(key).copied()) {
        return Some(xor);
    }
    let xor = files.stored_checksum(&stored_key(key))?;
    CHECKSUMS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key.clone(), xor);
    Some(xor)
}

fn cache_checksum(files: &dyn PayloadFiles, key: ChecksumKey, xor: u64) {
    files.store_checksum(&stored_key(&key), Some(xor));
    CHECKSUMS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key, xor);
}

fn forget_checksum(files: &dyn PayloadFiles, key: &ChecksumKey) {
    files.store_checksum(&stored_key(key), None);
    if let Some(map) = CHECKSUMS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        map.remove(key);
    }
}

/// The game's files, read and written through its own handles.
pub trait PayloadFiles: Send + Sync {
    /// Up to `out.len()` bytes of the file behind guest handle `handle` at
    /// `offset`.
    fn read_at(&self, handle: u32, offset: u64, out: &mut [u8]) -> Result<usize, String>;
    /// `data` into the file behind guest handle `handle` at `offset`.
    fn write_at(&self, handle: u32, offset: u64, data: &[u8]) -> Result<usize, String>;
    /// The slot file behind `slot` is being filled from `source`
    /// (`vfs::Vfs::note_slot_source`, which a format of N: at the next boot
    /// reads to keep it).
    fn note_source(&self, slot: u32, source: u32) {
        let _ = (slot, source);
    }
    /// Whether slot views are bound instead of copies (`map-copy.alias`).
    fn slot_views(&self) -> bool {
        false
    }
    /// Serves the slot file behind `slot` as a view of `source`,
    /// `capacity` bytes long (`vfs::Vfs::bind_slot_view`). Returns the
    /// source's identity as bound, `None` when it has none.
    fn bind_view(&self, slot: u32, source: u32, capacity: u32) -> Result<Option<String>, String> {
        let _ = (slot, source, capacity);
        Err("these files serve no slot views".into())
    }
    /// Ends the view of the slot file behind `slot`, if any.
    fn unbind_view(&self, slot: u32) {
        let _ = slot;
    }
    /// Whether the slot file behind `slot` is served as a view.
    fn viewed(&self, slot: u32) -> bool {
        let _ = slot;
        false
    }
    /// The change of the source the view of `slot` was bound to, worded
    /// (`vfs::Vfs::check_slot_views`); `None` when it is unchanged.
    fn view_changed(&self, slot: u32) -> Option<String> {
        let _ = slot;
        None
    }
    /// A whole-payload checksum an earlier process stored under `key`
    /// (`vfs::Vfs::slot_checksum`).
    fn stored_checksum(&self, key: &str) -> Option<u64> {
        let _ = key;
        None
    }
    /// Stores the checksum under `key` for later processes, or forgets it
    /// (`vfs::Vfs::set_slot_checksum`).
    fn store_checksum(&self, key: &str, xor: Option<u64>) {
        let _ = (key, xor);
    }
}

impl PayloadFiles for Weak<kernel::Kernel> {
    fn read_at(&self, handle: u32, offset: u64, out: &mut [u8]) -> Result<usize, String> {
        let k = self.upgrade().ok_or("the kernel has ended")?;
        k.read_at(handle, offset, out).map_err(|e| format!("{e:?}"))
    }
    fn write_at(&self, handle: u32, offset: u64, data: &[u8]) -> Result<usize, String> {
        let k = self.upgrade().ok_or("the kernel has ended")?;
        k.write_at(handle, offset, data).map_err(|e| format!("{e:?}"))
    }
    fn note_source(&self, slot: u32, source: u32) {
        if let Some(k) = self.upgrade() {
            k.note_slot_source(slot, source);
        }
    }
    fn slot_views(&self) -> bool {
        ALIAS_ON.load(Ordering::Relaxed)
    }
    fn bind_view(&self, slot: u32, source: u32, capacity: u32) -> Result<Option<String>, String> {
        let k = self.upgrade().ok_or("the kernel has ended")?;
        k.bind_slot_view(slot, source, capacity).map_err(|e| format!("{e:?}"))
    }
    fn unbind_view(&self, slot: u32) {
        if let Some(k) = self.upgrade() {
            k.unbind_slot_view(slot);
        }
    }
    fn viewed(&self, slot: u32) -> bool {
        self.upgrade().is_some_and(|k| k.slot_view_bound(slot))
    }
    fn view_changed(&self, slot: u32) -> Option<String> {
        self.upgrade()?.slot_view_changed(slot)
    }
    fn stored_checksum(&self, key: &str) -> Option<u64> {
        self.upgrade()?.slot_checksum(key)
    }
    fn store_checksum(&self, key: &str, xor: Option<u64>) {
        if let Some(k) = self.upgrade() {
            k.set_slot_checksum(key, xor);
        }
    }
}

/// The game's files, as boot installs them ([`install`]).
static FILES: Mutex<Option<Arc<dyn PayloadFiles>>> = Mutex::new(None);

/// The kernel's files for the host copy and the source records; boot
/// installs them once the kernel exists.
pub fn install(files: Arc<dyn PayloadFiles>) {
    *FILES.lock().unwrap_or_else(|e| e.into_inner()) = Some(files);
}

/// The files [`install`] set, if any.
pub fn installed() -> Option<Arc<dyn PayloadFiles>> {
    FILES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The payload (source, slot file, end) the host stopped copying: the
/// game copies the rest of it.
static GAVE_UP: Mutex<Option<(u32, u32, u32)>> = Mutex::new(None);

fn gave_up() -> std::sync::MutexGuard<'static, Option<(u32, u32, u32)>> {
    GAVE_UP.lock().unwrap_or_else(|e| e.into_inner())
}

/// A payload at its start ([`payload_start`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    /// The destination slot (0 to 5).
    pub slot: u32,
    /// The slot file's and the source's guest handles.
    pub slot_file: u32,
    pub source: u32,
    /// The payload's end (the map's length).
    pub total: u32,
}

/// The payload starting: at its first chunk (state 11, offset 0x800,
/// nothing moved yet). The slot's header is already zeroed on disk (state
/// 8), so a copy that does not finish leaves a slot the game will not use.
pub fn payload_start(m: &dyn GuestMemory) -> Option<Start> {
    let read = || -> Result<Option<Start>, guest_layout::memory::MemFault> {
        if m.u32(addr::STATE)? != PAYLOAD || m.u32(addr::OFFSET)? != 0x800 || m.u32(addr::MOVED)? != 0 {
            return Ok(None);
        }
        let slot = m.u32(addr::SLOT)?;
        if slot > 5 {
            return Ok(None);
        }
        Ok(Some(Start {
            slot,
            slot_file: m.u32(addr::RECORDS + slot * addr::STRIDE)?,
            source: m.u32(addr::SOURCE)?,
            total: m.u32(addr::TOTAL)?,
        }))
    };
    read().ok().flatten()
}

/// The payload the last [`note_start`] recorded, until the machine idles.
static NOTED: Mutex<Option<Start>> = Mutex::new(None);

/// A payload being copied, from its start to the machine's next idle call
/// or the next payload: what its log line reports ([`idle`]).
struct Running {
    start: Start,
    began: Instant,
    /// When a call first found the machine past the payload ([`observe`]):
    /// the line's time ends here, not at the idle call, which can come
    /// frames later (the launch's main menu copy is followed by the menu's
    /// load before the main loop's first call).
    ended: Option<Instant>,
    /// The payload bytes the host copied ([`advance`]).
    host: u64,
    /// The slot is a view of the source ([`ALIAS`]): the payload bytes the
    /// host read for the checksum, and whether it came from [`CHECKSUMS`].
    alias: Option<AliasLine>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct AliasLine {
    read: u64,
    cached: bool,
}

/// The states a payload is copied in: 11 submits a chunk's job, 12 takes it.
fn in_payload(state: u32) -> bool {
    matches!(state, PAYLOAD | 12)
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn running() -> std::sync::MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Records the slot's source once a payload ([`payload_start`],
/// [`PayloadFiles::note_source`]), whichever caller steps the machine, so
/// every copy the game makes is recorded, and starts its log line. Call
/// with guest memory not held.
pub fn note_start(start: Start, files: &dyn PayloadFiles) {
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    if *noted == Some(start) {
        return;
    }
    *noted = Some(start);
    drop(noted);
    let previous = running().replace(Running {
        start,
        began: Instant::now(),
        ended: None,
        host: 0,
        alias: None,
    });
    if let Some(p) = previous {
        report(&p);
    }
    // A view left from the slot's last map would refuse this payload's
    // writes: the host binds it again ([`advance`]) or the payload is
    // copied into the slot's own file.
    if files.slot_views() {
        files.unbind_view(start.slot_file);
        // What came of the same payload before is no answer for this one.
        set_view((start.source, start.slot_file, start.total), None);
    }
    files.note_source(start.slot_file, start.source);
}

/// The machine's state as a call to it begins: once it is out of the
/// payload's states, the payload [`note_start`] began has ended.
pub fn observe(state: u32) {
    if in_payload(state) {
        return;
    }
    if let Some(r) = running().as_mut() {
        r.ended.get_or_insert_with(Instant::now);
    }
}

/// The machine is idle (state 0): the payload copied since [`note_start`]
/// has ended, and its line is logged.
pub fn idle() {
    let ended = running().take();
    if let Some(r) = ended {
        report(&r);
        *NOTED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1e6
}

/// One line a slot copy: `direct` when the host copied its payload's
/// chunks, `in-frame` when the game's own jobs copied all of it. The time
/// is the payload's, from its first chunk to the first call past it.
fn report(r: &Running) {
    logging::debug!(target: "map_copy", "{}", line(r, Instant::now()));
}

fn line(r: &Running, now: Instant) -> String {
    let payload = u64::from(r.start.total.saturating_sub(0x800));
    let ended = r.ended.unwrap_or(now);
    if let Some(a) = r.alias {
        return format!(
            "slot {}: alias, {:.1} MB in {} ms (a view of the source, nothing copied; {:.1} MB read by the host{})",
            r.start.slot,
            mb(payload),
            ended.saturating_duration_since(r.began).as_millis(),
            mb(a.read),
            if a.cached { ", checksum cached" } else { "" },
        );
    }
    let mode = if r.host > 0 { "direct" } else { "in-frame" };
    format!(
        "slot {}: {mode}, {:.1} MB in {} ms ({:.1} MB by the host, {:.1} MB in the game's frames)",
        r.start.slot,
        mb(payload),
        ended.saturating_duration_since(r.began).as_millis(),
        mb(r.host),
        mb(payload.saturating_sub(r.host)),
    )
}

static CENSUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Once, at the machine's first call (after the boot's slot pass
/// `0x213970`, which loads each valid slot's header into its record): one
/// line a slot, `kept` with the map the boot found in it (no copy), or
/// empty.
pub fn census(m: &dyn GuestMemory) {
    if CENSUS.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    use crate::map_slots::{HEADER, PATH, PATH_LEN};
    for slot in 0..6u32 {
        let header = addr::RECORDS + slot * addr::STRIDE + HEADER;
        let path = m.cstr(header + PATH, PATH_LEN - 1).unwrap_or_default();
        if path.is_empty() {
            logging::debug!(target: "map_copy", "slot {slot}: empty at boot");
            continue;
        }
        // The map's length is the header's word at +8.
        let len = m.u32(header + 8).unwrap_or(0);
        logging::info!(
            target: "map_copy",
            "slot {slot}: kept, {} ({:.1} MB) ready at boot, no copy",
            String::from_utf8_lossy(&path),
            mb(u64::from(len)),
        );
    }
}

/// The payload as the machine holds it at state 11.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Payload {
    slot: u32,
    source: u32,
    slot_file: u32,
    buffer: u32,
    chunk: u32,
    offset: u32,
    total: u32,
    checksum: u32,
    serial: u32,
}

/// The payload, when the machine is at state 11 with its buffer allocated
/// at the chunk size (so `0x213fe0` would keep it) and nothing cancels it.
fn payload(m: &dyn GuestMemory) -> Result<Option<Payload>, EntryError> {
    if m.u32(addr::STATE)? != PAYLOAD || m.u8(addr::CANCEL)? != 0 {
        return Ok(None);
    }
    let slot = m.u32(addr::SLOT)?;
    if slot > 5 {
        return Ok(None);
    }
    let kind = m.u32(addr::TYPE)?;
    if kind >= addr::TYPES {
        return Ok(None);
    }
    let chunk = m.u32(addr::BUFFER_LEN)?;
    let buffer = m.u32(addr::BUFFER)?;
    if buffer == 0 || chunk == 0 || chunk != m.u32(addr::CHUNKS + 4 * kind)? {
        return Ok(None);
    }
    Ok(Some(Payload {
        slot,
        source: m.u32(addr::SOURCE)?,
        slot_file: m.u32(addr::RECORDS + slot * addr::STRIDE)?,
        buffer,
        chunk,
        offset: m.u32(addr::OFFSET)?,
        total: m.u32(addr::TOTAL)?,
        checksum: m.u32(addr::CHECKSUM)?,
        serial: m.u32(addr::JOB_SERIAL)?,
    }))
}

/// A payload: its source, slot file and end.
type Key = (u32, u32, u32);

/// A payload's slot view ([`ALIAS`]), from its bind to the payload's end.
#[derive(Clone, Debug, PartialEq, Eq)]
enum View {
    /// Bound: the host reads the chunks for the checksum and writes none.
    Bound(Viewing),
    /// The bind failed, which was logged: the host copies the payload.
    Failed,
    /// It ended mid-payload, which was logged: the host copies the rest.
    Ended,
}

/// A bound payload's checksum in the making.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Viewing {
    /// Where [`CHECKSUMS`] keeps this payload's checksum; `None` once it
    /// is cached, or when the source has no identity to key it by.
    checksum: Option<ChecksumKey>,
    /// The payload's qwords from `0x800` to `next`, XORed: the chunks the
    /// host read in order.
    next: u32,
    xor: u64,
}

/// The views of the payloads bound this session, by payload.
static VIEWS: Mutex<Option<HashMap<Key, View>>> = Mutex::new(None);

fn view_of(key: Key) -> Option<View> {
    VIEWS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&key).cloned()
}

fn set_view(key: Key, view: Option<View>) {
    let mut views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
    let map = views.get_or_insert_with(HashMap::new);
    match view {
        Some(v) => {
            // A session copies a few dozen payloads; the old ones go.
            if map.len() >= 32 && !map.contains_key(&key) {
                map.clear();
            }
            map.insert(key, v);
        }
        None => {
            map.remove(&key);
        }
    }
}

/// The payload's slot line notes the view: bytes read, checksum cached.
fn note_alias(key: Key, read: u64, cached: bool) {
    if let Some(r) = running().as_mut()
        && (r.start.source, r.start.slot_file, r.start.total) == key
    {
        let a = r.alias.get_or_insert_with(AliasLine::default);
        a.read += read;
        a.cached |= cached;
    }
}

/// Binds the payload's slot file as a view of its source at the slot's
/// capacity. A bind that fails is logged (once a payload), any view the
/// slot still had ends, and `None` leaves the payload to the copy.
fn bind(cx: &Cx, files: &dyn PayloadFiles, p: &Payload, key: Key) -> Result<Option<Viewing>, EntryError> {
    if view_of(key) == Some(View::Failed) {
        return Ok(None);
    }
    let capacity = cx.read(|m| Ok::<_, EntryError>(slot_capacity(m, p.slot)))?;
    let bound = capacity
        .ok_or_else(|| format!("no row of the slot table holds slot {}", p.slot))
        .and_then(|c| files.bind_view(p.slot_file, p.source, c));
    match bound {
        Ok(identity) => {
            // The chunks the game copied before this one could be bound,
            // which the payload's checksum counts too.
            let before = before(files, p);
            let v = Viewing {
                checksum: identity
                    .filter(|_| before.is_some())
                    .map(|id| (format!("v{} {id}", vfs::SLOT_FORMAT), PAYLOAD_FROM, p.total)),
                next: p.offset,
                xor: before.unwrap_or(0),
            };
            set_view(key, Some(View::Bound(v.clone())));
            note_alias(key, 0, false);
            Ok(Some(v))
        }
        Err(why) => {
            files.unbind_view(p.slot_file);
            set_view(key, Some(View::Failed));
            logging::warn!(
                target: "map_copy",
                "slot {}: not served as a view of its source ({why}); the payload of {:#x} bytes is copied into the slot file",
                p.slot,
                p.total,
            );
            Ok(None)
        }
    }
}

/// The XOR of the source's qwords from the payload's first byte to its
/// offset; none when a read comes up short.
fn before(files: &dyn PayloadFiles, p: &Payload) -> Option<u64> {
    let mut buf = vec![0u8; p.chunk as usize];
    let (mut at, mut xor) = (PAYLOAD_FROM, 0);
    while at < p.offset {
        let n = (p.offset - at).min(p.chunk);
        let part = &mut buf[..n as usize];
        if files.read_at(p.source, u64::from(at), part) != Ok(part.len()) {
            return None;
        }
        xor ^= xor_qwords(part);
        at += n;
    }
    Some(xor)
}

/// The payload's view past its first chunk, while the slot is still
/// served as it. A view that has gone (the slot file overwritten or its
/// volume formatted) leaves the payload bytes the host did not write
/// missing from the slot file: they are copied now, and the payload is the
/// copy's from here.
fn still_bound(files: &dyn PayloadFiles, p: &Payload, key: Key) -> Option<Viewing> {
    let Some(View::Bound(v)) = view_of(key) else {
        return None;
    };
    if files.viewed(p.slot_file) {
        return Some(v);
    }
    set_view(key, Some(View::Ended));
    logging::warn!(
        target: "map_copy",
        "slot {}: its view of the source ended mid-payload; the {:#x} payload bytes before offset {:#x} are copied into the slot file",
        p.slot,
        p.offset.saturating_sub(PAYLOAD_FROM),
        p.offset,
    );
    let mut buf = vec![0u8; p.chunk as usize];
    let mut at = PAYLOAD_FROM;
    while at < p.offset {
        let n = (p.offset - at).min(p.chunk) as usize;
        let moved = files
            .read_at(p.source, u64::from(at), &mut buf[..n])
            .and_then(|r| if r == n { files.write_at(p.slot_file, u64::from(at), &buf[..n]) } else { Ok(r) });
        match moved {
            Ok(m) if m == n => {}
            Ok(m) => {
                stopped(key, u64::from(at), &format!("{m} of {n} bytes moved"));
                break;
            }
            Err(why) => {
                stopped(key, u64::from(at), &why);
                break;
            }
        }
        at += n as u32;
    }
    None
}

/// With the payload's checksum cached: the machine left as retail's state
/// 12 leaves it after the penultimate chunk, with one read of the last two
/// chunks (the buffer holds the penultimate; the last one's qwords come
/// off the cached XOR, as do those of `done`, the chunks before `p.offset`
/// that the machine's checksum already has). Returns the chunks it stands
/// in for; `None` when one chunk is left or the read comes up short.
fn jump(cx: &Cx, files: &dyn PayloadFiles, p: &Payload, key: Key, xor_all: u64, done: u64) -> Result<Option<u32>, EntryError> {
    let payload = p.total.saturating_sub(p.offset);
    if payload <= p.chunk {
        return Ok(None);
    }
    let chunks = (payload - 1) / p.chunk;
    let last = p.offset + chunks * p.chunk;
    let from = last - p.chunk;
    let mut tail = vec![0u8; (p.total - from) as usize];
    match files.read_at(p.source, u64::from(from), &mut tail) {
        Ok(n) if n == tail.len() => {}
        _ => return Ok(None),
    }
    let (penultimate, final_chunk) = tail.split_at(p.chunk as usize);
    let xor = xor_all ^ done ^ xor_qwords(final_chunk);
    let seed = if (p.chunk >> 3) & 1 == 1 && chunks & 1 == 1 { SEED } else { 0 };
    let checksum = p.checksum ^ fold(xor ^ seed);
    let serial = p.serial.wrapping_add(chunks);
    cx.write(|m| -> Result<(), EntryError> {
        m.set_u32(addr::OFFSET, last)?;
        m.set_u32(addr::CHECKSUM, checksum)?;
        m.set_u32(addr::ASKED, p.chunk)?;
        m.set_u32(addr::MOVED, p.chunk)?;
        m.set_u32(addr::JOB_SERIAL, serial)?;
        m.write(p.buffer, penultimate)?;
        Ok(())
    })?;
    note_alias(key, tail.len() as u64, true);
    if let Some(r) = running().as_mut()
        && (r.start.source, r.start.slot_file, r.start.total) == key
    {
        r.host += u64::from(chunks) * u64::from(p.chunk);
    }
    Ok(Some(chunks))
}

/// Copies the payload's chunks but the last, as retail's states 11 and 12
/// would, until `until` (at least one chunk). Returns the chunks copied.
/// Guest memory is not held while the files are read or written.
///
/// With slot views on ([`PayloadFiles::slot_views`]), the first chunk seen
/// here binds the slot as a view of the source instead ([`bind`]): with
/// the payload's checksum cached the machine is left at once as after the
/// penultimate chunk ([`jump`]); else the chunks are read as above but not
/// written, and the payload's checksum is cached once they are all read.
/// A bind that fails leaves the payload to the copy above.
pub fn advance(cx: &Cx, files: &dyn PayloadFiles, until: Option<Instant>) -> Result<u32, EntryError> {
    // A payload that began inside a boosted call reaches its first chunk
    // here before any hooked call of the machine sees it: record it now.
    let start = cx.read(|m| Ok::<_, EntryError>(payload_start(m)))?;
    if let Some(start) = start {
        note_start(start, files);
    }
    let Some(mut p) = cx.read(payload)? else {
        return Ok(0);
    };
    let key = (p.source, p.slot_file, p.total);
    if *gave_up() == Some(key) {
        return Ok(0);
    }
    let mut view = None;
    let mut new = false;
    if files.slot_views() {
        // The game allocates its buffer at the first chunk, and copies that
        // one itself when it had none: the slot is bound at the next.
        new = start.is_some() || view_of(key).is_none();
        view = if new { bind(cx, files, &p, key)? } else { still_bound(files, &p, key) };
        if *gave_up() == Some(key) {
            return Ok(0);
        }
    }
    // The cached checksum is used only for the source the view holds now.
    let mut cached = match &view {
        Some(v) if new && p.chunk % 8 == 0 => {
            v.checksum.clone().and_then(|k| cached_checksum(files, &k).map(|xor| (k, xor)))
        }
        _ => None,
    };
    if let Some(k) = cached.as_ref().map(|(k, _)| k.clone())
        && let Some(why) = files.view_changed(p.slot_file)
    {
        logging::info!(target: "map_copy", "slot {}: {why}; bound again and its checksum read again", p.slot);
        forget_checksum(files, &k);
        cached = None;
        set_view(key, None);
        view = bind(cx, files, &p, key)?;
    }
    if let (Some(v), Some((_, xor))) = (&mut view, cached)
        && let Some(chunks) = jump(cx, files, &p, key, xor, v.xor)?
    {
        v.checksum = None;
        set_view(key, Some(View::Bound(v.clone())));
        return Ok(chunks);
    }
    // The game's own chunk since the last call (a paced game's one step a
    // frame) is in its buffer: folded in, the checksum stays in order.
    if let Some(v) = &mut view
        && v.checksum.is_some()
        && v.next.checked_add(p.chunk) == Some(p.offset)
        && cx.read(|m| m.u32(addr::MOVED))? == p.chunk
    {
        let game = cx.read(|m| m.bytes(p.buffer, p.chunk as usize))?;
        v.xor ^= xor_qwords(&game);
        v.next = p.offset;
    }
    let mut buf = vec![0u8; p.chunk as usize];
    let mut chunks = 0;
    while p.total.saturating_sub(p.offset) > p.chunk {
        if chunks > 0 && until.is_some_and(|t| Instant::now() >= t) {
            break;
        }
        let at = u64::from(p.offset);
        // A view serves the source's bytes: a write would be the same.
        let viewed = view.is_some();
        let moved = files
            .read_at(p.source, at, &mut buf)
            .and_then(|n| if n == buf.len() && !viewed { files.write_at(p.slot_file, at, &buf) } else { Ok(n) });
        match moved {
            Ok(n) if n == buf.len() => {}
            Ok(n) => {
                stopped(key, at, &format!("{n} of {} bytes moved", buf.len()));
                break;
            }
            Err(why) => {
                stopped(key, at, &why);
                break;
            }
        }
        if let Some(v) = &mut view
            && v.next == p.offset
        {
            v.xor ^= xor_qwords(&buf);
            v.next += p.chunk;
        }
        p.checksum ^= checksum(&buf);
        p.offset += p.chunk;
        p.serial = p.serial.wrapping_add(1);
        chunks += 1;
    }
    if let Some(v) = &mut view {
        note_alias(key, u64::from(chunks) * u64::from(p.chunk), false);
        // Every chunk but the last read in order: the last one's qwords
        // complete the payload's checksum for the next copy of the source.
        if p.total.saturating_sub(p.offset) <= p.chunk
            && p.offset > PAYLOAD_FROM
            && v.next == p.offset
            && p.chunk % 8 == 0
            && let Some(k) = v.checksum.take()
        {
            let mut last = vec![0u8; (p.total - p.offset) as usize];
            if let Ok(n) = files.read_at(p.source, u64::from(p.offset), &mut last)
                && n == last.len()
            {
                cache_checksum(files, k, v.xor ^ xor_qwords(&last));
                note_alias(key, n as u64, false);
            }
        }
        set_view(key, Some(View::Bound(v.clone())));
    }
    if chunks > 0 {
        cx.write(|m| -> Result<(), EntryError> {
            m.set_u32(addr::OFFSET, p.offset)?;
            m.set_u32(addr::CHECKSUM, p.checksum)?;
            m.set_u32(addr::ASKED, p.chunk)?;
            m.set_u32(addr::MOVED, p.chunk)?;
            m.set_u32(addr::JOB_SERIAL, p.serial)?;
            m.write(p.buffer, &buf)?;
            Ok(())
        })?;
        if let Some(r) = running().as_mut() {
            if (r.start.source, r.start.slot_file, r.start.total) == key {
                r.host += u64::from(chunks) * u64::from(p.chunk);
            }
        }
    }
    Ok(chunks)
}

/// Why the host's copy last stopped, as [`stopped`] worded it: the named
/// error a copy that then fails in the game's own jobs (the map never
/// loads, the game returns to its menu) is reported with.
static LAST_STOP: Mutex<Option<String>> = Mutex::new(None);

/// The last stop of the host's copy (`None` when it never stopped): the
/// payload offset and the file's own error, `FileCorrupt` and the like, as
/// the VFS gave it.
pub fn last_stop() -> Option<String> {
    LAST_STOP.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A chunk the host could not copy: the game copies it, and says how it
/// fares. The stop is kept for [`last_stop`] and logged as a warning, since
/// the game meets the same failure at that chunk and its copy fails with no
/// word of why.
fn stopped(key: (u32, u32, u32), at: u64, why: &str) {
    *gave_up() = Some(key);
    let what = format!("the host copy of {:#x} bytes stopped at payload offset {at:#x} ({why})", key.2);
    logging::warn!(target: "map_copy", "{what}; the game copies the rest, and fails at the same chunk if the source's read does (the source's own line names the file)");
    *LAST_STOP.lock().unwrap_or_else(|e| e.into_inner()) = Some(what);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checksum_is_retails_xor_of_whole_qwords() {
        assert_eq!(checksum(&[]), 0);
        // One qword: the odd-count seed, then the qword.
        let one = 0x1122_3344_5566_7788u64;
        let seeded = one ^ 0x8040_2010_0804_0201;
        assert_eq!(checksum(&one.to_le_bytes()), seeded as u32 ^ (seeded >> 32) as u32);
        // Two qwords: no seed. The trailing bytes are not read.
        let mut two = [0u8; 19];
        two[..8].copy_from_slice(&1u64.to_le_bytes());
        two[8..16].copy_from_slice(&(3u64 << 32).to_le_bytes());
        two[16..].copy_from_slice(&[0xff; 3]);
        assert_eq!(checksum(&two), 1 ^ 3);
        // A chunk's checksum XORs with the next one's as the machine folds them.
        let a: Vec<u8> = (0..64u32).map(|i| (i * 7) as u8).collect();
        let b: Vec<u8> = (0..64u32).map(|i| (i * 13 + 1) as u8).collect();
        let both: Vec<u8> = a.iter().zip(&b).map(|(x, y)| x ^ y).collect();
        assert_eq!(checksum(&a) ^ checksum(&b), checksum(&both));
    }

    use crate::map_copy::{JOB_DONE, STEPS, SWITCH_TO_THREAD, YIELDS, steps_within};
    use guest_layout::entry::{EntryFuture, GuestCall, Regs, Ret, testing};
    use guest_layout::testing::FakeGuest;

    const MIB: u32 = 1 << 20;
    const SOURCE: u32 = 0x10;
    const SLOT_FILE: u32 = 0x20;
    const SLOT: u32 = 4;
    const KIND: u32 = 0;
    const BUFFER: u32 = 0x0100_0000;
    const HEADER_CHECKSUM: u32 = 0x0055_b7c0;
    /// The campaign row of the slot table (slots 4 and 5) and its capacity.
    const CAMPAIGN_ROW: u32 = addr::SLOT_TABLE + 4 * 12;
    const CAPACITY: u32 = 64 * MIB;

    /// The disc file and the slot file, by guest handle.
    #[derive(Default)]
    struct Disk {
        source: Vec<u8>,
        slot: Vec<u8>,
        /// Host reads from here on come up short (a failing source).
        short_from: Option<u64>,
        host_reads: u32,
        /// Slot views on (`map-copy.alias`), and what binding does: fail,
        /// or name the source by `identity`.
        views: bool,
        bind_fails: bool,
        /// The machine starts with no buffer, as at a session's first copy.
        no_buffer: bool,
        identity: String,
        /// The slot is a view of the source: a write past the header must
        /// equal the source, and nothing reaches `slot`.
        bound: bool,
        binds: u32,
        bound_capacity: u32,
        /// The next `view_changed` answer.
        changed: Option<String>,
        /// Payload bytes (past the header) written into `slot`, by anyone.
        slot_payload_writes: u64,
        /// The checksums the files keep for later processes, by key.
        stored: HashMap<String, u64>,
    }

    impl Disk {
        /// A write to the slot file, the host's or the job worker's.
        fn put(&mut self, at: usize, data: &[u8]) -> Result<usize, String> {
            if self.bound {
                if data != &self.source[at..at + data.len()] {
                    return Err(format!("the view refused a write at {at:#x}"));
                }
                return Ok(data.len());
            }
            if self.slot.len() < at + data.len() {
                self.slot.resize(at + data.len(), 0);
            }
            self.slot[at..at + data.len()].copy_from_slice(data);
            self.slot_payload_writes += data.len() as u64;
            Ok(data.len())
        }
        /// The slot file as the VFS serves it, up to the source's end.
        fn served(&self) -> Vec<u8> {
            if !self.bound {
                return self.slot.clone();
            }
            let mut out = vec![0u8; 0x800];
            out.extend_from_slice(&self.source[0x800..]);
            out
        }
    }

    #[derive(Clone, Default)]
    struct Files(Arc<Mutex<Disk>>);

    impl PayloadFiles for Files {
        fn slot_views(&self) -> bool {
            self.0.lock().unwrap().views
        }
        fn bind_view(&self, slot: u32, source: u32, capacity: u32) -> Result<Option<String>, String> {
            let mut d = self.0.lock().unwrap();
            assert_eq!((slot, source), (SLOT_FILE, SOURCE));
            d.binds += 1;
            if d.bind_fails {
                return Err("NotSupported".into());
            }
            // As `Vfs::bind_slot_view`: a source past the capacity is not bound.
            if (capacity as usize) < d.source.len() {
                return Err("FileTooLarge".into());
            }
            d.bound = true;
            d.bound_capacity = capacity;
            Ok(Some(d.identity.clone()))
        }
        fn unbind_view(&self, slot: u32) {
            assert_eq!(slot, SLOT_FILE);
            self.0.lock().unwrap().bound = false;
        }
        fn viewed(&self, slot: u32) -> bool {
            slot == SLOT_FILE && self.0.lock().unwrap().bound
        }
        fn view_changed(&self, _slot: u32) -> Option<String> {
            self.0.lock().unwrap().changed.take()
        }
        fn stored_checksum(&self, key: &str) -> Option<u64> {
            self.0.lock().unwrap().stored.get(key).copied()
        }
        fn store_checksum(&self, key: &str, xor: Option<u64>) {
            let mut d = self.0.lock().unwrap();
            match xor {
                Some(xor) => d.stored.insert(key.to_owned(), xor),
                None => d.stored.remove(key),
            };
        }
        fn read_at(&self, handle: u32, offset: u64, out: &mut [u8]) -> Result<usize, String> {
            let mut d = self.0.lock().unwrap();
            assert_eq!(handle, SOURCE, "the host reads the source");
            d.host_reads += 1;
            if d.short_from.is_some_and(|at| offset >= at) {
                return Ok(out.len() / 2);
            }
            let end = (offset as usize + out.len()).min(d.source.len());
            let n = end - offset as usize;
            out[..n].copy_from_slice(&d.source[offset as usize..end]);
            Ok(n)
        }
        fn write_at(&self, handle: u32, offset: u64, data: &[u8]) -> Result<usize, String> {
            let mut d = self.0.lock().unwrap();
            assert_eq!(handle, SLOT_FILE, "the host writes the slot");
            d.put(offset as usize, data)
        }
    }

    /// Retail's states 11 and 12 over synthetic files: state 11 submits a
    /// job for the next chunk (the serial counts it), the worker's next
    /// slice (a yield) reads the source into the buffer and writes the
    /// slot, state 12 checks the count and folds the buffer into the
    /// checksum, written out here dword by dword as `0x123110` reads it.
    struct Machine {
        disk: Files,
        pending: Option<(u32, u32)>,
        /// The state of each step, in order.
        trace: Vec<u32>,
        /// The checksum compare at the end of the payload.
        result: Option<bool>,
    }

    fn reference_checksum(b: &[u8]) -> u32 {
        let n = b.len() / 8;
        let (mut lo, mut hi) = if n % 2 == 1 { (0x0804_0201u32, 0x8040_2010u32) } else { (0, 0) };
        for q in 0..n {
            lo ^= u32::from_le_bytes(b[q * 8..q * 8 + 4].try_into().unwrap());
            hi ^= u32::from_le_bytes(b[q * 8 + 4..q * 8 + 8].try_into().unwrap());
        }
        lo ^ hi
    }

    impl Machine {
        fn new(len: usize) -> (Self, FakeGuest) {
            let source: Vec<u8> = (0..len).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
            let header = reference_checksum(&source[0x800..]);
            let disk = Files::default();
            disk.0.lock().unwrap().source = source;
            let mut g = FakeGuest::new();
            g.map(0x0055_7000, 0x6000).map(0x0044_8000, 0x2000).map(0x004e_2000, 0x1000).map(BUFFER, MIB);
            g.put_u32(addr::STATE, PAYLOAD)
                .put_u32(addr::SLOT, SLOT)
                .put_u32(addr::SOURCE, SOURCE)
                .put_u32(addr::RECORDS + SLOT * addr::STRIDE, SLOT_FILE)
                .put_u32(addr::BUFFER, BUFFER)
                .put_u32(addr::BUFFER_LEN, MIB)
                .put_u32(addr::TYPE, KIND)
                .put_u32(addr::CHUNKS + 4 * KIND, MIB)
                .put_u32(addr::OFFSET, 0x800)
                .put_u32(addr::TOTAL, len as u32)
                .put_u32(addr::MOVED, 0)
                .put_u32(addr::CHECKSUM, 0)
                .put_u32(addr::JOB_SERIAL, 77)
                .put_u32(HEADER_CHECKSUM, header)
                .put_u32(CAMPAIGN_ROW, 4)
                .put_u32(CAMPAIGN_ROW + 4, 5)
                .put_u32(CAMPAIGN_ROW + 8, CAPACITY)
                .put_u8(JOB_DONE, 1);
            (Machine { disk, pending: None, trace: Vec::new(), result: None }, g)
        }
        fn step(&mut self, m: &mut dyn GuestMemory) -> u32 {
            assert_eq!(m.u8(JOB_DONE).unwrap(), 1, "stepped with a job running");
            let state = m.u32(addr::STATE).unwrap();
            self.trace.push(state);
            let offset = m.u32(addr::OFFSET).unwrap();
            match state {
                11 => {
                    // `0x213fe0` allocates the buffer here when there is none.
                    m.set_u32(addr::BUFFER_LEN, MIB).unwrap();
                    let asked = MIB.min(m.u32(addr::TOTAL).unwrap() - offset);
                    m.set_u32(addr::ASKED, asked).unwrap();
                    let serial = m.u32(addr::JOB_SERIAL).unwrap();
                    m.set_u32(addr::JOB_SERIAL, serial + 1).unwrap();
                    m.set_u8(JOB_DONE, 0).unwrap();
                    self.pending = Some((offset, asked));
                    m.set_u32(addr::STATE, 12).unwrap();
                }
                12 => {
                    let moved = m.u32(addr::MOVED).unwrap();
                    assert_eq!(moved, m.u32(addr::ASKED).unwrap());
                    let bytes = m.bytes(BUFFER, moved as usize).unwrap();
                    let sum = m.u32(addr::CHECKSUM).unwrap() ^ reference_checksum(&bytes);
                    m.set_u32(addr::CHECKSUM, sum).unwrap();
                    let offset = offset + moved;
                    m.set_u32(addr::OFFSET, offset).unwrap();
                    if offset >= m.u32(addr::TOTAL).unwrap() {
                        self.result = Some(sum == m.u32(HEADER_CHECKSUM).unwrap());
                        m.set_u32(addr::STATE, 13).unwrap();
                    } else {
                        m.set_u32(addr::STATE, 11).unwrap();
                    }
                }
                // The end of the payload: the steps after it are not modelled.
                13 => {
                    self.trace.pop();
                }
                s => panic!("stepped in state {s}"),
            }
            1
        }
        /// The job worker's slice: the whole job.
        fn yield_(&mut self, m: &mut dyn GuestMemory) {
            if let Some((offset, asked)) = self.pending.take() {
                let at = offset as usize;
                let mut d = self.disk.0.lock().unwrap();
                let buf = d.source[at..at + asked as usize].to_vec();
                d.put(at, &buf).expect("the slot file takes the job's write");
                m.write(BUFFER, &buf).unwrap();
                m.set_u32(addr::MOVED, asked).unwrap();
                m.set_u8(JOB_DONE, 1).unwrap();
            }
        }
        fn callee(&mut self, c: &GuestCall, m: &mut dyn GuestMemory) -> Regs {
            let eax = match c.target {
                t if t == guest_layout::points::CACHE_COPY_STEP.base => self.step(m),
                SWITCH_TO_THREAD => {
                    self.yield_(m);
                    1
                }
                t => panic!("unexpected call to {t:#x}"),
            };
            Regs { eax, ..Default::default() }
        }
    }

    /// The machine's globals and buffer as the copy leaves them.
    fn globals(g: &FakeGuest) -> Vec<u32> {
        let mut out: Vec<u32> =
            [addr::STATE, addr::OFFSET, addr::TOTAL, addr::CHECKSUM, addr::ASKED, addr::MOVED, addr::JOB_SERIAL]
                .iter()
                .map(|&a| g.u32(a).unwrap())
                .collect();
        out.push(reference_checksum(&g.bytes(BUFFER, MIB as usize).unwrap()));
        out
    }

    /// Loading frames until the payload ends: each steps the machine through
    /// the boosted body (the host copying when `direct`), then yields.
    fn load(len: usize, direct: bool, short_from: Option<u64>) -> (Machine, FakeGuest, u32) {
        frames_of(len, direct, short_from, STEPS, None)
    }

    /// [`load`] with the body's steps and time limit: a game's paced main
    /// loop is one step a frame (`map_copy::paced_direct`).
    fn frames_of(
        len: usize,
        direct: bool,
        short_from: Option<u64>,
        steps: u32,
        limit: Option<std::time::Duration>,
    ) -> (Machine, FakeGuest, u32) {
        frames_with(len, direct, steps, limit, |d| d.short_from = short_from)
    }

    /// [`frames_of`] with the disk set up by `setup` (slot views, binds).
    fn frames_with(
        len: usize,
        direct: bool,
        steps: u32,
        limit: Option<std::time::Duration>,
        setup: impl FnOnce(&mut Disk),
    ) -> (Machine, FakeGuest, u32) {
        let (mut m, mut g) = Machine::new(len);
        setup(&mut m.disk.0.lock().unwrap());
        if m.disk.0.lock().unwrap().no_buffer {
            g.put_u32(addr::BUFFER_LEN, 0);
        }
        let files: Option<Arc<dyn PayloadFiles>> = direct.then(|| Arc::new(m.disk.clone()) as Arc<dyn PayloadFiles>);
        let mut frames = 0;
        while g.u32(addr::STATE).unwrap() != 13 {
            frames += 1;
            assert!(frames < 10_000, "the copy never finished");
            if g.u8(JOB_DONE).unwrap() != 0 {
                let files = files.clone();
                let body = move |cx| -> EntryFuture { Box::pin(steps_within(cx, steps, YIELDS, limit, files.clone())) };
                let run = testing::run(&body, g, Regs::default(), |c, mem| m.callee(c, mem));
                assert_eq!(run.result, Ok(Ret::new(1, 0)));
                g = run.guest;
            }
            m.yield_(&mut g);
        }
        (m, g, frames)
    }

    /// An 05a-sized copy in miniature: 40 whole chunks and a partial one.
    /// The host copies all but the last chunk; the slot's bytes, the
    /// checksum and its compare, the job serial and every global the
    /// machine leaves are retail's, and the game takes the last chunk.
    #[test]
    fn the_host_copy_leaves_the_slot_and_the_machine_as_retail_does() {
        let len = 40 * MIB as usize + 0x800 + 12_345;
        let (plain, plain_g, plain_frames) = load(len, false, None);
        let (direct, direct_g, direct_frames) = load(len, true, None);
        let (p, d) = (plain.disk.0.lock().unwrap(), direct.disk.0.lock().unwrap());
        assert_eq!(p.slot[0x800..], p.source[0x800..]);
        assert_eq!(d.slot, p.slot, "the same slot bytes");
        assert_eq!(globals(&direct_g), globals(&plain_g));
        assert_eq!((direct.result, plain.result), (Some(true), Some(true)));
        // Retail: 41 chunks, two steps each. Direct: the host's 40, then the
        // game's last chunk in two steps, in one frame.
        assert_eq!(plain.trace.len(), 82);
        assert_eq!(direct.trace, [11, 12]);
        assert_eq!(d.host_reads, 40);
        assert_eq!(direct_frames, 1, "{direct_frames} vs {plain_frames}");
    }

    /// The next level's copy behind a game (05b's slot 5 during 05a, lab
    /// job 0075: 213.9 MB in 54.7 s, all in the game's frames): the main
    /// loop keeps its one step a frame, and the host copies chunks before
    /// it within `GAME_FRAME_LIMIT`. Same slot bytes, globals and compare as
    /// the game's own copy, in fewer frames.
    #[test]
    fn a_games_paced_copy_gets_the_host_chunks_and_ends_as_retail() {
        use crate::map_copy::GAME_FRAME_LIMIT;
        let len = 20 * MIB as usize + 0x800 + 999;
        let (plain, plain_g, plain_frames) = frames_of(len, false, None, 1, Some(GAME_FRAME_LIMIT));
        let (direct, direct_g, direct_frames) = frames_of(len, true, None, 1, Some(GAME_FRAME_LIMIT));
        assert_eq!(direct.disk.0.lock().unwrap().slot, plain.disk.0.lock().unwrap().slot);
        assert_eq!(globals(&direct_g), globals(&plain_g));
        assert_eq!((direct.result, plain.result), (Some(true), Some(true)));
        // Retail: 21 chunks, a step a frame. The game still takes the last
        // chunk itself, in its own two steps.
        assert_eq!(plain_frames, 42);
        assert!(direct.trace.ends_with(&[11, 12]), "{:?}", direct.trace);
        assert!(direct_frames < plain_frames, "{direct_frames} vs {plain_frames}");
    }

    /// The log line's time is the payload's: from its first chunk to the
    /// first call that finds the machine past it, not the idle call after
    /// (lab job 0075's main menu copy read 1858 ms, its idle call coming
    /// after the menu's 1.3 s load).
    #[test]
    fn a_copys_time_ends_at_the_first_call_past_its_payload() {
        use std::time::Duration;
        let began = Instant::now();
        let start = Start { slot: 2, slot_file: SLOT_FILE, source: SOURCE, total: 0x800 + 3_000_000 };
        let mut r =
            Running { start, began, ended: Some(began + Duration::from_millis(130)), host: 2_000_000, alias: None };
        let idle = began + Duration::from_millis(1858);
        assert_eq!(
            line(&r, idle),
            "slot 2: direct, 3.0 MB in 130 ms (2.0 MB by the host, 1.0 MB in the game's frames)"
        );
        // Not yet seen past it: up to now.
        r.ended = None;
        r.host = 0;
        assert_eq!(
            line(&r, idle),
            "slot 2: in-frame, 3.0 MB in 1858 ms (0.0 MB by the host, 3.0 MB in the game's frames)"
        );
        assert!(in_payload(11) && in_payload(12));
        for state in [0, 8, 10, 13] {
            assert!(!in_payload(state), "{state}");
        }
    }

    /// A source read that comes up short stops the host at that chunk with
    /// nothing recorded for it; the game copies the rest itself, to the
    /// same end.
    #[test]
    fn a_short_host_read_leaves_the_rest_to_the_game() {
        let len = 10 * MIB as usize + 0x800 + 3;
        let (plain, plain_g, _) = load(len, false, None);
        let (direct, direct_g, _) = load(len, true, Some(0x800 + 4 * u64::from(MIB)));
        assert_eq!(direct.disk.0.lock().unwrap().slot, plain.disk.0.lock().unwrap().slot);
        assert_eq!(globals(&direct_g), globals(&plain_g));
        assert_eq!(direct.result, Some(true));
        // Four host chunks, then the game's own seven: 14 steps, with one
        // host read tried and refused.
        assert_eq!(direct.trace.len(), 14);
        assert_eq!(direct.disk.0.lock().unwrap().host_reads, 5);
        // The stop is named for whoever reports the load.
        let stop = last_stop().expect("the host stopped");
        assert!(stop.contains("0x400800") && stop.contains("bytes moved"), "{stop}");
    }

    /// Every priority the machine's tables hold (0 to 6) gets the host
    /// copy; one past them does not. Lab job 0073's main menu and shared
    /// map copies, which the host left to the game, ran above 4.
    #[test]
    fn the_host_copies_at_every_priority() {
        for kind in 0..=addr::TYPES {
            let (m, mut g) = Machine::new(3 * MIB as usize + 0x800 + 5);
            g.put_u32(addr::TYPE, kind).put_u32(addr::CHUNKS + 4 * kind, MIB);
            let files = m.disk.clone();
            let body = move |cx: Cx| -> EntryFuture {
                let files = files.clone();
                Box::pin(async move { advance(&cx, &files, None).map(|n| Ret::new(n, 0)) })
            };
            let run = testing::run(&body, g, Regs::default(), |_, _| panic!("no guest call"));
            let want = if kind < addr::TYPES { 3 } else { 0 };
            assert_eq!(run.result, Ok(Ret::new(want, 0)), "priority {kind}");
        }
    }

    /// Outside the payload, cancelled, or with the buffer not yet at the
    /// chunk size, the host copies nothing.
    #[test]
    fn the_host_copies_only_a_payload_at_state_11() {
        for (at, v) in [(addr::STATE, 12), (addr::CANCEL, 1), (addr::BUFFER, 0), (addr::BUFFER_LEN, MIB / 2)] {
            let (m, mut g) = Machine::new(3 * MIB as usize);
            g.put_u32(at, v);
            let before = globals(&g);
            let files = m.disk.clone();
            let body = move |cx: Cx| -> EntryFuture {
                let files = files.clone();
                Box::pin(async move { advance(&cx, &files, None).map(|n| Ret::new(n, 0)) })
            };
            let run = testing::run(&body, g, Regs::default(), |_, _| panic!("no guest call"));
            assert_eq!(run.result, Ok(Ret::new(0, 0)), "{at:#x} = {v}");
            assert_eq!(globals(&run.guest), before);
            assert_eq!(m.disk.0.lock().unwrap().host_reads, 0);
        }
    }

    /// Slot views on, with the source named `identity`.
    fn viewing(identity: &'static str) -> impl FnOnce(&mut Disk) {
        move |d: &mut Disk| {
            d.views = true;
            d.identity = identity.into();
        }
    }

    /// `map-copy.alias`: the slot is bound as a view of the source at the
    /// campaign row's capacity and nothing is written for the payload; the
    /// machine's globals, the job serial and the checksum compare are the
    /// game's own steps'; the game's last chunk is a write the view takes.
    /// The first copy reads every chunk for the checksum; the next copy of
    /// the same source takes it from the cache and reads the last two.
    #[test]
    fn the_view_leaves_the_machine_as_retail_and_copies_nothing() {
        let len = 40 * MIB as usize + 0x800 + 4_321;
        let (plain, plain_g, _) = load(len, false, None);
        for (run, reads) in [("first", 41), ("cached", 1)] {
            let (alias, alias_g, frames) = frames_with(len, true, STEPS, None, viewing("alias-first"));
            assert_eq!(globals(&alias_g), globals(&plain_g), "{run}");
            assert_eq!((alias.result, plain.result), (Some(true), Some(true)), "{run}");
            assert_eq!(alias.trace, [11, 12], "{run}: the game takes the last chunk");
            assert_eq!(frames, 1, "{run}");
            let d = alias.disk.0.lock().unwrap();
            assert!(d.bound && d.binds == 1, "{run}");
            assert_eq!(d.bound_capacity, CAPACITY, "{run}");
            assert_eq!(d.slot_payload_writes, 0, "{run}: no payload bytes written");
            assert_eq!(d.served()[0x800..], d.source[0x800..], "{run}: the slot reads as the source");
            assert_eq!(d.host_reads, reads, "{run}");
        }
    }

    /// A machine with no buffer yet copies the first chunk itself. The slot
    /// is bound at the second, and all else is as if bound at the first.
    #[test]
    fn a_payload_that_began_with_no_buffer_is_bound_at_its_second_chunk() {
        let len = 40 * MIB as usize + 0x800 + 4_321;
        let (_, plain_g, _) = load(len, false, None);
        for (run, reads) in [("first", 41), ("cached", 2)] {
            // The machine idles between two copies.
            idle();
            let (alias, alias_g, _) = frames_with(len, true, STEPS, None, |d: &mut Disk| {
                viewing("alias-late")(d);
                d.no_buffer = true;
            });
            assert_eq!(globals(&alias_g), globals(&plain_g), "{run}");
            assert_eq!(alias.result, Some(true), "{run}");
            assert_eq!(alias.trace, [11, 12, 11, 12], "{run}: the game takes the first chunk and the last");
            let d = alias.disk.0.lock().unwrap();
            assert!(d.bound && d.binds == 1, "{run}");
            assert_eq!(d.served()[0x800..], d.source[0x800..], "{run}: the slot reads as the source");
            assert_eq!(d.host_reads, reads, "{run}");
        }
    }

    /// A game's paced copy, one step a frame, with the host's reads cut by
    /// `GAME_FRAME_LIMIT`: the game's own chunks between them are folded
    /// from its buffer, so the checksum is still cached for the next copy.
    #[test]
    fn a_paced_view_ends_as_retail_and_caches_the_checksum() {
        use crate::map_copy::GAME_FRAME_LIMIT;
        let len = 20 * MIB as usize + 0x800 + 77;
        let (plain, plain_g, plain_frames) = frames_of(len, false, None, 1, Some(GAME_FRAME_LIMIT));
        let (alias, alias_g, frames) = frames_with(len, true, 1, Some(GAME_FRAME_LIMIT), viewing("alias-paced"));
        assert_eq!(globals(&alias_g), globals(&plain_g));
        assert_eq!((alias.result, plain.result), (Some(true), Some(true)));
        assert!(frames < plain_frames, "{frames} vs {plain_frames}");
        assert_eq!(alias.disk.0.lock().unwrap().slot_payload_writes, 0);
        let (again, again_g, _) = frames_with(len, true, STEPS, None, viewing("alias-paced"));
        assert_eq!(globals(&again_g), globals(&plain_g));
        assert_eq!(again.result, Some(true));
        assert_eq!(again.disk.0.lock().unwrap().host_reads, 1, "the checksum came from the cache");
    }

    /// A source that changed under its view (`check_slot_views`) is bound
    /// again and its checksum read again, not taken from the cache.
    #[test]
    fn a_changed_source_is_bound_again_and_read_again() {
        let len = 12 * MIB as usize + 0x800 + 11;
        let (_, plain_g, _) = load(len, false, None);
        let _ = frames_with(len, true, STEPS, None, viewing("alias-changed"));
        let (alias, alias_g, _) = frames_with(len, true, STEPS, None, |d: &mut Disk| {
            viewing("alias-changed")(d);
            d.changed = Some("its source changed".into());
        });
        assert_eq!(globals(&alias_g), globals(&plain_g));
        assert_eq!(alias.result, Some(true));
        let d = alias.disk.0.lock().unwrap();
        assert_eq!((d.binds, d.host_reads, d.slot_payload_writes), (2, 13, 0));
    }

    /// A bind that fails takes the copy: the same slot bytes, globals and
    /// compare as the game's own steps, the bind tried once for the
    /// payload, and no view left on the slot.
    #[test]
    fn a_failed_bind_takes_the_copy() {
        use crate::map_copy::GAME_FRAME_LIMIT;
        let len = 9 * MIB as usize + 0x800 + 6;
        let (plain, plain_g, _) = frames_of(len, false, None, 1, Some(GAME_FRAME_LIMIT));
        let (alias, alias_g, _) = frames_with(len, true, 1, Some(GAME_FRAME_LIMIT), |d: &mut Disk| {
            viewing("alias-fails")(d);
            d.bind_fails = true;
        });
        assert_eq!(globals(&alias_g), globals(&plain_g));
        assert_eq!(alias.result, Some(true));
        let (p, d) = (plain.disk.0.lock().unwrap(), alias.disk.0.lock().unwrap());
        assert_eq!(d.slot, p.slot, "copied into the slot file");
        assert_eq!(d.slot_payload_writes, p.slot_payload_writes);
        assert!(!d.bound);
        assert_eq!(d.binds, 1, "tried once");
    }

    /// The first copy of a source stores its checksum with the files; a new
    /// process (nothing in memory) whose files hold it reads only the last
    /// chunk, as a cached copy does, and ends as retail.
    #[test]
    fn a_stored_checksum_makes_a_new_processes_first_copy_instant() {
        let len = 14 * MIB as usize + 0x800 + 23;
        let (_, plain_g, _) = load(len, false, None);
        let (first, _, _) = frames_with(len, true, STEPS, None, viewing("stored-first"));
        let stored = first.disk.0.lock().unwrap().stored.clone();
        assert_eq!(stored.len(), 1, "{stored:?}");
        let key = stored.keys().next().unwrap().clone();
        assert!(key.starts_with(&format!("v{} stored-first", vfs::SLOT_FORMAT)), "{key}");
        // A new process: its memory holds no checksum.
        if let Some(map) = CHECKSUMS.lock().unwrap().as_mut() {
            map.retain(|k, _| k.0 != format!("v{} stored-first", vfs::SLOT_FORMAT));
        }
        let (next, next_g, _) = frames_with(len, true, STEPS, None, |d: &mut Disk| {
            viewing("stored-first")(d);
            d.stored = stored.clone();
        });
        assert_eq!(globals(&next_g), globals(&plain_g));
        assert_eq!(next.result, Some(true));
        let d = next.disk.0.lock().unwrap();
        assert_eq!((d.host_reads, d.slot_payload_writes), (1, 0), "the checksum came from the files");
    }

    /// A source larger than the campaign row as the slot files hold it
    /// (`CAPACITY` here; 640 MiB in the game) loads once the row is raised
    /// past them (`campaign_cache`, docs/runtime/cache-slots.md "Rows past
    /// the host files"): bound at the raised row, nothing written for the
    /// payload, the machine as the game's own steps leave it. At the row
    /// unraised the bind is refused and the copy is the game's.
    #[test]
    fn a_source_past_the_held_row_is_bound_at_the_raised_row() {
        const RAISED: u32 = 2 * CAPACITY;
        // The row unraised: refused, tried once, copied into the slot file.
        // (A failed bind is kept for its payload's key, so this payload's
        // total differs from the raised one's.)
        let unraised = CAPACITY as usize + 8 * MIB as usize + 0x800 + 91;
        let (plain, plain_g, _) = load(unraised, false, None);
        let (copied, copied_g, _) = frames_with(unraised, true, STEPS, None, viewing("past-held-unraised"));
        assert_eq!(globals(&copied_g), globals(&plain_g));
        assert_eq!((copied.result, plain.result), (Some(true), Some(true)));
        let d = copied.disk.0.lock().unwrap();
        assert!(!d.bound && d.binds == 1);
        assert_eq!(d.slot, plain.disk.0.lock().unwrap().slot);
        drop(d);
        drop((plain, copied));
        // The row raised before the copy, as the boot does.
        let len = CAPACITY as usize + 8 * MIB as usize + 0x800 + 99;
        let (plain, plain_g, _) = load(len, false, None);
        assert_eq!(plain.result, Some(true));
        drop(plain);
        let (mut m, mut g) = Machine::new(len);
        viewing("past-held-raised")(&mut m.disk.0.lock().unwrap());
        g.put_u32(CAMPAIGN_ROW + 8, RAISED);
        assert_eq!(slot_capacity(&g, SLOT), Some(RAISED));
        let files: Arc<dyn PayloadFiles> = Arc::new(m.disk.clone());
        let mut frames = 0;
        while g.u32(addr::STATE).unwrap() != 13 {
            frames += 1;
            assert!(frames < 10_000, "the copy never finished");
            if g.u8(JOB_DONE).unwrap() != 0 {
                let files = Some(files.clone());
                let body = move |cx| -> EntryFuture { Box::pin(steps_within(cx, STEPS, YIELDS, None, files.clone())) };
                let run = testing::run(&body, g, Regs::default(), |c, mem| m.callee(c, mem));
                assert_eq!(run.result, Ok(Ret::new(1, 0)));
                g = run.guest;
            }
            m.yield_(&mut g);
        }
        assert_eq!(globals(&g), globals(&plain_g));
        assert_eq!(m.result, Some(true));
        assert_eq!(m.trace, [11, 12], "the game takes the last chunk");
        let d = m.disk.0.lock().unwrap();
        assert!(d.bound && d.binds == 1);
        assert_eq!(d.bound_capacity, RAISED);
        assert_eq!(d.slot_payload_writes, 0, "no payload bytes written");
        assert_eq!(d.served()[0x800..], d.source[0x800..]);
    }

    /// The slot table row holding a slot gives its capacity.
    #[test]
    fn a_slots_capacity_is_its_rows() {
        let (_, mut g) = Machine::new(0x1000);
        g.put_u32(addr::SLOT_TABLE + 12 * 3, 3).put_u32(addr::SLOT_TABLE + 12 * 3 + 4, 3);
        g.put_u32(addr::SLOT_TABLE + 12 * 3 + 8, 0x0a00_0000);
        assert_eq!(slot_capacity(&g, 5), Some(CAPACITY));
        assert_eq!(slot_capacity(&g, 3), Some(0x0a00_0000));
        assert_eq!(slot_capacity(&g, 6), None);
    }
}
