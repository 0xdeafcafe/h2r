//! The object table as a Rust pool (docs/engine/sim-world/sim-world.md "Store
//! slots", docs/engine/sim-objects/sim-rewrite-objects.md section 4): retail's objects
//! datum array (`datum_new` 0x16b840, `datum_delete` 0x16ba40) held as a
//! [`sim_world::Pool`] of header and body records. The pool is the truth;
//! [`ObjectTable::scatter`] writes it to the guest's arena for the guest
//! readers that remain, and [`PoolMem`] shows it to the typed views
//! (`view::Objects`, `sim-state`) as guest memory, so a reader names no
//! different type.
//!
//! Slot allocation is retail's: `Pool::alloc` scans from `free_scan_start`
//! to the high water, salts come from the array's `next_salt` and the high
//! water walks down past free slots on a delete. The save keeps every
//! free slot in place, so the next handle after a restore is the next
//! handle retail would hand out.

use guest_layout::object::ObjectHeader;
use guest_layout::{DatumArray, Fault, Mem, MemMut, Off};
use sim_world::{Fnv64, Handle, Pool, Reader, Record, RestoreError, StaleHandle, Writer, kind};

use std::sync::Mutex;

use crate::heap::{BlockPool, HeapError, Moved};

/// Slots in retail's objects array; an import takes the guest array's own
/// `maximum_count` instead.
pub const OBJECT_CAPACITY: u32 = 2048;

/// Share the array header for one synchronous tree traversal only.
pub static SHARE_TREE_HEAD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The array's name seed: the first two bytes of retail's `"object"`
/// (`data_new` at `0xb67e6` is given `0x800` slots of 12 bytes and the name at
/// `0x45322c`), read as the little-endian word `data_initialize` `0x16b6da`
/// ORs with `0x8000` into `next_salt`: `0x626f`, so the first salt is
/// `0xe26f`.
pub const OBJECT_NAME: u16 = 0x626f;
/// The section kind this table is saved under.
pub const KIND: u16 = kind::OBJECTS;

/// Reads that visited the listed pages' slots alone, and the slots they
/// visited, for the tests and the profiles.
pub static LISTED_READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static LISTED_SLOTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Bytes per header: [`ObjectHeader::SIZE`].
const STRIDE: u32 = ObjectHeader::SIZE;

/// The objects array's header (`DatumArray`, 0x4c bytes) in one read when
/// the memory allows it, else a read per field (`guest_layout::Span`).
type ArrayHead<'m, M> = guest_layout::Span<'m, M, { DatumArray::SIZE as usize }>;
/// One slot's header (`ObjectHeader`) the same way.
type HeaderSpan<'m, M> = guest_layout::Span<'m, M, { STRIDE as usize }>;
/// The header's `free_scan_start`.
const FREE_SCAN_START: Off<i32> = Off::new(0x34);
/// The header's `next_salt`.
const NEXT_SALT: Off<u16> = Off::new(0x40);
/// The allocation state a scatter writes, `(offset, len)` in the array
/// header: `free_scan_start`, `high_water`, `active_count`, `next_salt`.
/// Adjacent, so one store when the memory allows it.
const ALLOCATION_STATE: [(u32, u32); 4] = [(0x34, 4), (0x38, 4), (0x3c, 4), (0x40, 2)];

/// One object: its header (`ObjectHeader`) and its body bytes, which sit
/// in guest memory at `body_addr`. The address is state: the guest's
/// object memory pool places bodies in allocation order (`bf380` moves
/// them), and a header that names a body names that place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectRecord {
    /// Header flags (`guest_layout::object::header`).
    pub flags: u8,
    /// The concrete type byte.
    pub kind: u8,
    pub cluster: u16,
    /// The body's size, as the header stores it.
    pub body_size: u16,
    /// Where the body lives in guest memory; 0 while it has none.
    pub body_addr: u32,
    pub body: Vec<u8>,
}

impl Record for ObjectRecord {
    fn write(&self, w: &mut Writer) {
        w.u8(self.flags);
        w.u8(self.kind);
        w.u16(self.cluster);
        w.u16(self.body_size);
        w.u32(self.body_addr);
        w.u32(self.body.len() as u32);
        w.bytes(&self.body);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let (flags, kind) = (r.u8()?, r.u8()?);
        let (cluster, body_size, body_addr) = (r.u16()?, r.u16()?, r.u32()?);
        let len = r.u32()? as usize;
        Ok(Self { flags, kind, cluster, body_size, body_addr, body: r.take(len)?.to_vec() })
    }
}

/// Why a guest array could not be read in.
#[derive(Debug, PartialEq, Eq)]
pub enum ImportError {
    Fault(Fault),
    /// The array's own state disagrees with itself.
    Corrupt(&'static str),
}

impl From<Fault> for ImportError {
    fn from(f: Fault) -> Self {
        ImportError::Fault(f)
    }
}

/// The objects pool, with the object memory pool's header and block
/// headers beside it ([`BlockPool`]): the bodies' places are state, and
/// the guest sees the headers only through a scatter.
pub struct ObjectTable {
    pool: Pool<ObjectRecord>,
    name: u16,
    heap: BlockPool,
    /// The guest array's data address (where slot 0's header is), which a
    /// block's owner word is an offset into; 0 until an import reads it.
    data_addr: u32,
    /// Each live slot's body as the guest last had it when this table read it
    /// (an import, a refresh, an in-place resync). A scatter compares the
    /// guest's body with it to keep a word the guest wrote after the read ([`Self::write_body`]);
    /// nothing else reads it, and it is not state.
    imported: Baseline,
    /// The buffers a read of the guest reuses ([`Self::read_in`]); not state.
    bufs: ReadBufs,
    /// Where each live slot's body sat at the last read, by page, so a
    /// read the write watch lists pages for visits only the slots on them
    /// ([`Self::read_listed`]). Not state.
    bodies: BodyIndex,
    /// The write watch's drain this table last agreed with the guest at
    /// (`(watch, drain)`, set by the watch's reader in `sim-bridge`), so a
    /// later drain of the same watch vouches for the pages written since;
    /// `None` for a table no watch read. Not state: a new or decoded table
    /// has none.
    read_at: Option<u64>,
    /// The headers of the objects freed since the last scatter, as they stood
    /// when freed: retail's `datum_delete` (`16ba40`) clears only the salt
    /// word, so the rest of the header stays in the guest's array. Not state.
    graves: Mutex<Vec<(u16, [u8; STRIDE as usize])>>,
    /// The guest's copy of a body a scatter reads to merge with
    /// ([`Self::write_body`]), kept between scatters. Not state.
    body_buf: Mutex<Vec<u8>>,
    /// The last [`PoolMem`] shape built, with the pool's stamp it was
    /// built at. Not state.
    shape: Mutex<Option<std::sync::Arc<PoolShape>>>,
    /// The guest's headers and bitmap words as the table last agreed with
    /// them ([`HeaderShadow`]): a listed read compares a written page's
    /// headers with it and visits the slots whose bytes changed alone.
    /// Interior, so a scatter that takes `&self` keeps it. Not state.
    shadow: Mutex<HeaderShadow>,
}

/// The guest's object headers and bitmap words as they stood when the table
/// last agreed with the guest (docs/engine/sim-objects/sim-rewrite-objects.md,
/// "Reading the guest again"): set by a whole read, kept by a listed read
/// for the slots it visits and by [`ObjectTable::scatter_slots_at`] for the
/// slots it puts. While the table is clean its own headers and bits are
/// these bytes, so a slot whose guest header and bit still equal them needs
/// no visit, whatever else the guest wrote on their page. Valid only for
/// the array it names; a whole scatter or a failed read drops it.
#[derive(Default)]
struct HeaderShadow {
    /// `(data, bitmap, high_water)` of the array the bytes are of.
    array: Option<(u32, u32, u32)>,
    /// `high_water * 12` bytes of headers.
    headers: Vec<u8>,
    /// `ceil(high_water / 32) * 4` bytes of bitmap words.
    words: Vec<u8>,
}

impl HeaderShadow {
    /// Whether the bytes are of the array `array`.
    fn is_of(&self, array: (u32, u32, u32)) -> bool {
        self.array == Some(array)
            && self.headers.len() == (array.2 * STRIDE) as usize
            && self.words.len() == (array.2.div_ceil(32) * 4) as usize
    }

    /// The whole array's headers and words, as a whole read found them.
    fn set(&mut self, array: (u32, u32, u32), headers: &[u8], words: &[u8]) {
        self.array = Some(array);
        self.headers.clear();
        self.headers.extend_from_slice(headers);
        self.words.clear();
        self.words.extend_from_slice(words);
    }

    /// Slot `slot`'s header and the word its bit sits in, as the guest now
    /// holds them; past the array the shadow is of, the shadow goes.
    fn put(&mut self, (data, bitmap): (u32, u32), slot: u16, header: &[u8; STRIDE as usize], word: [u8; 4]) {
        let s = u32::from(slot);
        match self.array {
            Some((d, b, high)) if d == data && b == bitmap && s < high => {
                let at = (s * STRIDE) as usize;
                self.headers[at..at + STRIDE as usize].copy_from_slice(header);
                let w = (s >> 5) as usize * 4;
                self.words[w..w + 4].copy_from_slice(&word);
            }
            _ => self.array = None,
        }
    }
}

/// Each slot's body as the guest last had it when the table read it, by
/// slot: what [`ObjectTable::write_body`] compares against, and what a
/// resync that skips a body keeps. A slot the table made itself, or never
/// read, has none.
#[derive(Default)]
struct Baseline(Vec<Option<Vec<u8>>>);

impl Baseline {
    fn get(&self, slot: u16) -> Option<&Vec<u8>> {
        self.0.get(usize::from(slot))?.as_ref()
    }
    fn has(&self, slot: u16) -> bool {
        self.get(slot).is_some()
    }
    /// `body` is the guest's copy of `slot`; the slot's buffer is reused.
    fn set(&mut self, slot: u16, body: &[u8]) {
        let i = usize::from(slot);
        if self.0.len() <= i {
            self.0.resize_with(i + 1, || None);
        }
        match &mut self.0[i] {
            Some(v) if v.as_slice() == body => {}
            Some(v) => {
                v.clear();
                v.extend_from_slice(body);
            }
            none => *none = Some(body.to_vec()),
        }
    }
    fn forget(&mut self, slot: u16) {
        if let Some(v) = self.0.get_mut(usize::from(slot)) {
            *v = None;
        }
    }
    /// Slots from `high` on are free: nothing to compare against.
    fn truncate(&mut self, high: usize) {
        self.0.truncate(high);
    }
}

/// [`ObjectTable::read_in`]'s buffers, kept between reads.
#[derive(Default)]
struct ReadBufs {
    headers: Vec<u8>,
    words: Vec<u8>,
    body: Vec<u8>,
    /// Pending children while re-reading a unit tree after a guest call.
    children: Vec<u32>,
    /// The slots a listed read visits.
    visit: Vec<u16>,
}

/// Cover all edits with one store. Compare a fixed block at a time so a
/// single field change also costs one small copy on a large unit body.
fn changed_body_span(old: &[u8], new: &[u8]) -> Option<std::ops::Range<usize>> {
    debug_assert_eq!(old.len(), new.len());
    const BLOCK: usize = 64;
    let (a, a_tail) = old.as_chunks::<BLOCK>();
    let (b, b_tail) = new.as_chunks::<BLOCK>();
    let mut blocks = a.iter().zip(b).enumerate();
    let Some((first, _)) = blocks.find(|(_, (x, y))| x != y) else {
        return (a_tail != b_tail).then_some(a.len() * BLOCK..old.len());
    };
    let end = if a_tail != b_tail {
        old.len()
    } else {
        let last = blocks.rfind(|(_, (x, y))| x != y).map_or(first, |(i, _)| i);
        (last + 1) * BLOCK
    };
    Some(first * BLOCK..end)
}

/// The table's bodies at its last read, by page ([`ObjectTable::read_listed`]):
/// the array the read was of, each live slot's body range, and the slots
/// whose body lies on each page. Rebuilt by a whole read, and by a listed
/// read that saw a body move.
#[derive(Default)]
struct BodyIndex {
    /// The array read (`data`, `bitmap`, `high_water`); `None` until a read
    /// built the index.
    array: Option<(u32, u32, u32)>,
    /// The array a whole read read, whose index is not built yet: a read
    /// that can list the pages written builds it first. A table read whole
    /// at every crossing never pays for it.
    stale: Option<(u32, u32, u32)>,
    /// Each slot's body `(addr, len)`, `(0, 0)` for none.
    at: Vec<(u32, u32)>,
    /// `(page, slot)` for each page each body lies on, sorted.
    by_page: Vec<(u32, u16)>,
    /// The lowest body byte and one past the highest, `None` with no body.
    extent: Option<(u32, u32)>,
}

impl BodyIndex {
    fn rebuild(&mut self, pool: &Pool<ObjectRecord>, array: (u32, u32, u32)) {
        (self.array, self.stale) = (Some(array), None);
        self.at.clear();
        self.at.resize(array.2 as usize, (0, 0));
        self.by_page.clear();
        self.extent = None;
        for (h, r) in pool.iter() {
            let len = r.body.len() as u32;
            let Some(slot) = self.at.get_mut(usize::from(h.index())) else { continue };
            if r.body_addr == 0 || len == 0 {
                continue;
            }
            *slot = (r.body_addr, len);
            let end = r.body_addr.saturating_add(len);
            self.extent = Some(self.extent.map_or((r.body_addr, end), |(a, b)| (a.min(r.body_addr), b.max(end))));
            for page in r.body_addr >> 12..=(end - 1) >> 12 {
                self.by_page.push((page, h.index()));
            }
        }
        self.by_page.sort_unstable();
    }

    /// The lowest body byte and one past the highest of `pool`'s records.
    fn extent_of(pool: &Pool<ObjectRecord>) -> Option<(u32, u32)> {
        pool.iter()
            .filter(|(_, r)| r.body_addr != 0 && !r.body.is_empty())
            .map(|(_, r)| (r.body_addr, r.body_addr.saturating_add(r.body.len() as u32)))
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }

    /// The slots whose body lies on `page`.
    fn on_page(&self, page: u32) -> impl Iterator<Item = u16> + '_ {
        let at = self.by_page.partition_point(|&(p, _)| p < page);
        self.by_page[at..].iter().take_while(move |&&(p, _)| p == page).map(|&(_, s)| s)
    }
}

/// The slots below `high` whose bit in the bitmap words `first..=last`
/// differs from the shadow's, onto `visit`; the words read in one read
/// into `buf`.
fn changed_bits<M: Mem + ?Sized>(
    m: &M,
    buf: &mut Vec<u8>,
    shadow: &HeaderShadow,
    bitmap: u32,
    (first, last): (u32, u32),
    high: u32,
    visit: &mut Vec<u16>,
) -> Result<(), Fault> {
    buf.resize(((last - first + 1) * 4) as usize, 0);
    m.read_bytes(bitmap + first * 4, buf)?;
    for (i, guest) in buf.chunks_exact(4).enumerate() {
        let w = first as usize + i;
        let held = &shadow.words[w * 4..w * 4 + 4];
        let mut changed = u32::from_le_bytes(guest.try_into().expect("four bytes")) ^ u32::from_le_bytes(held.try_into().expect("four bytes"));
        while changed != 0 {
            let slot = w as u32 * 32 + changed.trailing_zeros();
            changed &= changed - 1;
            if slot < high {
                visit.push(slot as u16);
            }
        }
    }
    Ok(())
}

impl Default for ObjectTable {
    fn default() -> Self {
        Self::new(OBJECT_CAPACITY, OBJECT_NAME)
    }
}

impl ObjectTable {
    /// The section version.
    pub const VERSION: u16 = 2;

    /// An empty table of `capacity` slots whose first salt is
    /// `name | 0x8000`.
    pub fn new(capacity: u32, name: u16) -> Self {
        Self {
            pool: Pool::new(capacity, name),
            name,
            heap: BlockPool::default(),
            data_addr: 0,
            imported: Baseline::default(),
            graves: Mutex::default(),
            bufs: ReadBufs::default(),
            bodies: BodyIndex::default(),
            read_at: None,
            body_buf: Mutex::default(),
            shape: Mutex::default(),
            shadow: Mutex::default(),
        }
    }

    pub fn capacity(&self) -> u32 {
        self.pool.capacity()
    }
    /// Live objects (`active_count`).
    pub fn len(&self) -> u32 {
        self.pool.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pool.is_empty()
    }
    /// Whether a slot changed since the table last agreed with the guest
    /// ([`sim_world::Pool::dirty_slots`]).
    pub fn is_dirty(&self) -> bool {
        self.pool.is_dirty() || self.heap.is_dirty()
    }
    /// The slots changed since the table last agreed with the guest.
    pub fn dirty_slots(&self) -> Vec<u16> {
        self.pool.dirty_slots()
    }
    /// The table and the guest agree: after a scatter.
    pub fn clear_dirty(&self) {
        self.pool.clear_dirty();
        self.heap.clear_dirty();
    }
    /// The object memory pool's header and blocks.
    pub fn heap(&self) -> &BlockPool {
        &self.heap
    }
    pub fn heap_mut(&mut self) -> &mut BlockPool {
        &mut self.heap
    }
    /// The write watch's drain the table last agreed with the guest at
    /// (`(watch, drain)`), `None` when no watch read it.
    pub fn read_at(&self) -> Option<u64> {
        self.read_at
    }
    /// Note the write watch's drain the table agrees with the guest at:
    /// the watch's reader sets it right after it read the table.
    pub fn set_read_at(&mut self, at: Option<u64>) {
        self.read_at = at;
    }
    /// [`Self::scatter_slots_at`] for the dirty slots alone, and the table
    /// clean when they went: what a seam writes before a guest call, so the
    /// bodies the table left alone keep their pages unwritten for the next
    /// watched read (docs/engine/sim-objects/sim-rewrite-objects.md,
    /// "Reading the guest again"). Nothing when the table is clean.
    pub fn scatter_dirty_at<M: MemMut + ?Sized>(&self, m: &mut M, site: &'static str) -> Result<(), Fault> {
        if !self.is_dirty() {
            return Ok(());
        }
        self.scatter_slots_at(m, &self.dirty_slots(), site)?;
        self.clear_dirty();
        Ok(())
    }
    /// Publish an update to existing bodies with no intervening guest
    /// writes (the caller's watch must prove this). Return false before
    /// writing anything when the update also touches the heap or headers,
    /// or the table lacks a baseline. Such edits need the full slot scatter.
    pub fn publish_bodies<M: MemMut + ?Sized>(&mut self, m: &mut M) -> Result<bool, Fault> {
        if self.heap.is_dirty() {
            return Ok(false);
        }
        let slots = self.dirty_slots();
        let shadow = self.shadow.get_mut().unwrap_or_else(|e| e.into_inner());
        let Some(array) = shadow.array else { return Ok(false) };
        if !shadow.is_of(array) || array.0 != self.data_addr || array.2 != self.pool.high_water() {
            return Ok(false);
        }
        for &slot in &slots {
            let Some(h) = self.pool.handle_at(slot) else { return Ok(false) };
            let record = self.pool.get(h).expect("live slot");
            let offset = usize::from(slot) * STRIDE as usize;
            if shadow.headers[offset..offset + STRIDE as usize] != header_bytes(h, record)
                || self.imported.get(slot).is_none_or(|b| b.len() != record.body.len())
            {
                return Ok(false);
            }
        }
        for slot in slots {
            let h = self.pool.handle_at(slot).expect("validated live slot");
            let r = self.pool.get(h).expect("live record");
            let base = self.imported.0[usize::from(slot)].as_mut().expect("validated baseline");
            if let Some(span) = changed_body_span(base, &r.body) {
                let bytes = &r.body[span.clone()];
                m.write_bytes(r.body_addr.wrapping_add(span.start as u32), bytes)?;
                base[span].copy_from_slice(bytes);
            }
        }
        self.clear_dirty();
        Ok(true)
    }

    /// The guest array's data address, 0 before an import read it.
    pub fn data_addr(&self) -> u32 {
        self.data_addr
    }

    /// The owner word a body of slot `slot` has: the address of the
    /// header's body pointer (`+8`).
    pub fn owner_of(&self, slot: u16) -> u32 {
        self.data_addr.wrapping_add(u32::from(slot) * STRIDE).wrapping_add(8)
    }

    /// `18e470` on the store: the pool's blocks slide down, and each moved
    /// body's header names its new address (its record is marked changed,
    /// so a scatter writes the body there). `Err` carries an owner word
    /// that is no live header's body pointer.
    pub fn compact_pool(&mut self) -> Result<(), u32> {
        for Moved { owner, body } in self.heap.compact() {
            let off = owner.wrapping_sub(self.data_addr).wrapping_sub(8);
            let slot = (off % STRIDE == 0 && off / STRIDE < self.capacity()).then_some((off / STRIDE) as u16);
            let h = slot.and_then(|s| self.pool.handle_at(s)).ok_or(owner)?;
            self.pool.get_mut(h).expect("a live handle").body_addr = body;
        }
        Ok(())
    }
    /// One past the highest live slot.
    pub fn high_water(&self) -> u32 {
        self.pool.high_water()
    }
    pub fn free_scan_start(&self) -> u32 {
        self.pool.free_scan_start()
    }
    pub fn next_salt(&self) -> u16 {
        self.pool.next_salt()
    }

    /// `datum_new`: the first free slot at or after the scan start, else
    /// the high water. `None` when the array is full.
    pub fn alloc(&mut self, record: ObjectRecord) -> Option<Handle> {
        let h = self.pool.alloc(record)?;
        self.graves.get_mut().unwrap().retain(|(slot, _)| *slot != h.index());
        // A Rust-made object has no guest copy to be stale against.
        self.imported.forget(h.index());
        Some(h)
    }

    /// `datum_delete`, refusing a handle whose salt is not the slot's.
    pub fn delete(&mut self, h: Handle) -> Result<ObjectRecord, StaleHandle> {
        let header = self.pool.get(h).map(|r| header_bytes(h, r));
        let r = self.pool.free(h)?;
        self.imported.forget(h.index());
        if let Some(header) = header {
            let mut graves = self.graves.lock().unwrap();
            graves.retain(|(slot, _)| *slot != h.index());
            graves.push((h.index(), header));
        }
        Ok(r)
    }

    pub fn get(&self, h: Handle) -> Option<&ObjectRecord> {
        self.pool.get(h)
    }

    /// Borrowing mutably clears the cached section hash.
    pub fn get_mut(&mut self, h: Handle) -> Option<&mut ObjectRecord> {
        self.pool.get_mut(h)
    }

    /// The live object `raw` names: its salt is the slot's, as `get`
    /// requires. `None` for a stale or absent handle.
    pub fn by_raw(&self, raw: u32) -> Option<&ObjectRecord> {
        self.pool.get(Handle::from_raw(raw))
    }

    /// The live object in `raw`'s slot, whatever the salt: retail's walks
    /// that index the headers by `handle & 0xffff` do not compare it.
    pub fn at_slot_of(&self, raw: u32) -> Option<(Handle, &ObjectRecord)> {
        let h = self.pool.handle_at(raw as u16)?;
        self.pool.get(h).map(|r| (h, r))
    }

    /// The object in `raw`'s slot as retail's unchecked read (`handle & 0xffff`) finds it when the
    /// slot is free: `datum_delete` (`16ba40`) clears only the salt word, so the header stays (the
    /// table's own for a slot freed since the last scatter, else the guest's at the array's data
    /// address), and its body is `body_size` bytes at its body address in `m`. A read that faults,
    /// or a table no import placed, gives zero bytes, as an unmapped guest read does.
    pub fn stale_at<M: Mem + ?Sized>(&self, m: &M, raw: u32) -> ObjectRecord {
        let slot = raw as u16;
        let grave = self.graves.lock().unwrap().iter().find(|(g, _)| *g == slot).map(|(_, b)| *b);
        let header = grave.unwrap_or_else(|| {
            let mut b = [0u8; STRIDE as usize];
            let at = self.data_addr.wrapping_add(u32::from(slot) * STRIDE);
            if self.data_addr == 0 || m.read_bytes(at, &mut b).is_err() {
                b = [0; STRIDE as usize];
            }
            b
        });
        let body_size = u16::from_le_bytes([header[6], header[7]]);
        let body_addr = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let mut body = vec![0u8; usize::from(body_size)];
        if body_addr == 0 || m.read_bytes(body_addr, &mut body).is_err() {
            body.fill(0);
        }
        ObjectRecord {
            flags: header[2],
            kind: header[3],
            cluster: u16::from_le_bytes([header[4], header[5]]),
            body_size,
            body_addr,
            body,
        }
    }

    /// The handle of the live object in `slot`.
    pub fn handle_at(&self, slot: u16) -> Option<Handle> {
        self.pool.handle_at(slot)
    }

    /// Live objects in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (Handle, &ObjectRecord)> {
        self.pool.iter()
    }

    /// Replace `h`'s header flags (the walks' ACTIVE, AWAKE, POST, NEW and
    /// DELETE bits). `false` for a stale handle.
    pub fn set_flags(&mut self, h: Handle, flags: u8) -> bool {
        self.pool.get_mut(h).map(|r| r.flags = flags).is_some()
    }

    /// The section's leading bytes: the data address and the pool's
    /// header and blocks (length-prefixed), ahead of the datum pool's own.
    fn prefix(&self) -> Vec<u8> {
        let mut heap = Writer::new();
        self.heap.encode(&mut heap);
        let heap = heap.finish();
        let mut w = Writer::new();
        w.u32(self.data_addr);
        w.u32(heap.len() as u32);
        w.bytes(&heap);
        w.finish()
    }

    /// The canonical section bytes: the prefix, then the pool's, so free
    /// slots keep their place.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.prefix();
        out.extend(self.pool.encode());
        out
    }

    /// Exact equality of the state written by [`Self::encode`], without
    /// allocating two complete snapshots at every debug callout. The pool
    /// header preserves allocation order. Live handles carry slot and salt
    /// in ascending order, so they also determine every free slot below
    /// high water. Dirty marks and import buffers are outside the section.
    pub fn same_state(&self, other: &Self) -> bool {
        self.data_addr == other.data_addr
            && self.heap == other.heap
            && self.capacity() == other.capacity()
            && self.next_salt() == other.next_salt()
            && self.free_scan_start() == other.free_scan_start()
            && self.high_water() == other.high_water()
            && self.len() == other.len()
            && self.iter().eq(other.iter())
    }

    /// Compare a whole guest import with this table as the records arrive.
    /// This is independent of the write watch, the merge baselines and the
    /// resync reader. Only byte buffers survive a check, never a prior record.
    pub fn matches_import<M: Mem + ?Sized>(&self, m: &M) -> Result<bool, ImportError> {
        let Some(addr) = guest_layout::global::OBJECTS.pointer(m)? else {
            return Ok(false);
        };
        let head = ArrayHead::read(m, addr);
        let high = head.get(DatumArray::HIGH_WATER)?.max(0) as u32;
        let data = head.get(DatumArray::DATA)?;
        if high != self.high_water()
            || data != self.data_addr
            || head.get(DatumArray::MAXIMUM_COUNT)?.max(0) as u32 != self.capacity()
            || head.get(DatumArray::ELEMENT_SIZE)? as u32 != STRIDE
            || head.get(FREE_SCAN_START)?.max(0) as u32 != self.free_scan_start()
            || head.get(NEXT_SALT)? != self.next_salt()
        {
            return Ok(false);
        }
        let bitmap = head.get(DatumArray::BITMAP)?;
        thread_local! {
            static BUFS: std::cell::RefCell<ReadBufs> = Default::default();
        }
        BUFS.with_borrow_mut(|bufs| {
            let ReadBufs { headers, words, body, .. } = bufs;
            headers.resize((high * STRIDE) as usize, 0);
            words.resize((high.div_ceil(32) * 4) as usize, 0);
            if high != 0 {
                m.read_bytes(data, headers)?;
                m.read_bytes(bitmap, words)?;
            }
            // Import counts live slots from the bitmap and nonzero salts,
            // including holes below the high water. Do the same here.
            let mut records = self.iter();
            let mut live = 0;
            for (slot, h) in headers.chunks_exact(STRIDE as usize).enumerate() {
                if words[slot / 8] & (1 << (slot % 8)) == 0 || (h[0] | h[1]) == 0 {
                    continue;
                }
                let Some((handle, record)) = records.next() else { return Ok(false) };
                if usize::from(handle.index()) != slot || header_bytes(handle, record) != h {
                    return Ok(false);
                }
                live += 1;
                let len = if record.body_addr == 0 { 0 } else { usize::from(record.body_size) };
                if body.len() < len {
                    body.resize(len, 0);
                }
                if len != 0 {
                    m.read_bytes(record.body_addr, &mut body[..len])?;
                }
                if body[..len] != record.body {
                    return Ok(false);
                }
            }
            if records.next().is_some() || live != self.len() {
                return Ok(false);
            }
            let heap = match BlockPool::import(m) {
                Ok(heap) => heap,
                Err(HeapError::Fault(_)) => BlockPool::default(),
                Err(HeapError::Corrupt(what)) => return Err(ImportError::Corrupt(what)),
            };
            Ok(self.heap == heap)
        })
    }

    /// A table of its own holding this table's state: what a frame reads
    /// while the tick goes on changing this one (`sim_bridge::frame_world`).
    /// A typed copy of saved state, with fresh dirty marks and read
    /// buffers, so the frame reads independently of the ticking table. The
    /// copy holds no merge baselines: a frame reads it and never scatters
    /// it, so it does not pay for a second copy of every body. A scatter of
    /// one would put each body whole, as for a slot the table made itself.
    pub fn frame_copy(&self) -> Self {
        Self {
            pool: self.pool.frame_copy(),
            name: self.name,
            heap: self.heap.frame_copy(),
            data_addr: self.data_addr,
            imported: Baseline::default(),
            bufs: ReadBufs::default(),
            bodies: BodyIndex::default(),
            read_at: None,
            graves: Mutex::default(),
            body_buf: Mutex::default(),
            shape: Mutex::default(),
            shadow: Mutex::default(),
        }
    }

    pub fn section_hash(&self) -> u64 {
        let mut h = Fnv64::new();
        h.bytes(&self.prefix());
        h.u64(self.pool.section_hash());
        h.finish()
    }

    /// Where `arena` (an [`ObjectTable::import`] of the guest) differs from
    /// this table, for the per-row check (`sim_bridge::world::check_objects_level`).
    /// What this table changed since the guest last agreed is not checked:
    /// the slots in [`Self::dirty_slots`], the allocation state while any
    /// slot is dirty, and the object memory pool while it is dirty. The rest
    /// must be equal bit for bit.
    pub fn differences(&self, arena: &ObjectTable) -> Vec<String> {
        let dirty = self.dirty_slots();
        let mut out = Vec::new();
        for slot in 0..self.high_water().max(arena.high_water()) as u16 {
            if dirty.contains(&slot) {
                continue;
            }
            let of = |t: &ObjectTable| t.pool.handle_at(slot).map(|h| (h, t.pool.get(h).cloned()));
            let (mine, theirs) = (of(self), of(arena));
            if mine != theirs {
                out.push(format!("slot {slot}: the store holds {mine:?}, the arena {theirs:?}"));
            }
        }
        if !self.pool.is_dirty() {
            let state = |t: &ObjectTable| (t.len(), t.high_water(), t.free_scan_start(), t.next_salt());
            if state(self) != state(arena) {
                out.push(format!(
                    "allocation state (live, high water, scan start, next salt): the store holds {:?}, the arena {:?}",
                    state(self),
                    state(arena)
                ));
            }
        }
        if !self.heap.is_dirty() && self.heap != arena.heap {
            out.push(format!(
                "the object memory pool: the store holds {} blocks, {} free; the arena {} blocks, {} free",
                self.heap.len(),
                self.heap.free(),
                arena.heap.len(),
                arena.heap.free()
            ));
        }
        out
    }

    /// Fnv64 of one object's saved record, for a per-object compare.
    pub fn record_hash(r: &ObjectRecord) -> u64 {
        let mut w = Writer::new();
        r.write(&mut w);
        Fnv64::of(&w.finish())
    }

    /// A saved section checked and decoded, this table's capacity and name
    /// being the build's. Every slot and block counts as changed.
    pub fn decode(&self, version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        if version != Self::VERSION {
            return Err(RestoreError::SectionVersion { kind: KIND, version });
        }
        let mut r = Reader::new(body);
        let data_addr = r.u32()?;
        let len = r.u32()? as usize;
        let mut heap_bytes = Reader::new(r.take(len)?);
        let heap = BlockPool::decode(&mut heap_bytes)?;
        heap_bytes.end(KIND)?;
        let pool: Pool<ObjectRecord> = Pool::decode(KIND, self.pool.capacity(), self.name, self.pool.version(), &body[8 + len..])?;
        let mut imported = Baseline::default();
        for (h, r) in pool.iter() {
            imported.set(h.index(), &r.body);
        }
        Ok(Self {
            pool,
            name: self.name,
            heap,
            data_addr,
            imported,
            bufs: ReadBufs::default(),
            bodies: BodyIndex::default(),
            read_at: None,
            graves: Mutex::default(),
            body_buf: Mutex::default(),
            shape: Mutex::default(),
            shadow: Mutex::default(),
        })
    }

    /// The table the guest's objects array holds now (`global::OBJECTS`):
    /// the allocation state (`next_salt`, `free_scan_start`), every live
    /// slot's header and its body bytes. A slot is live when its bitmap bit
    /// and its salt agree. `None` while no map is loaded.
    pub fn import<M: Mem + ?Sized>(m: &M) -> Result<Option<Self>, ImportError> {
        let Some(addr) = guest_layout::global::OBJECTS.pointer(m)? else {
            return Ok(None);
        };
        let head = ArrayHead::read(m, addr);
        let mut t = Self::new(head.get(DatumArray::MAXIMUM_COUNT)?.max(0) as u32, OBJECT_NAME);
        t.read_in(m, &head, &crate::AnyWritten, false)?;
        Ok(Some(t))
    }

    /// The guest's array read into this table in place (what [`Self::import`]
    /// and the resyncs share): the array header from `head` (one read of
    /// its 0x4c bytes when the memory allows it), the headers and the
    /// bitmap in two bulk reads,
    /// the allocation state, and each live slot's body. A slot whose header
    /// the table holds already keeps its record when `unwritten` vouches
    /// for its body (only while the table is clean: a Rust write pending is
    /// replaced by the guest's, as an import does), else the body is read
    /// into a reused buffer and taken only when it differs. A slot the guest
    /// freed, made or gave another salt is put as the guest has it, unless
    /// `strict`, which refuses it (`Ok(false)`). When `unwritten` lists the
    /// pages written and they leave the array where the last read found it,
    /// only the slots on those pages are visited ([`Self::read_listed`]).
    /// The object memory pool follows ([`BlockPool::resync`]). Leaves the
    /// table clean.
    fn read_in<M: Mem + ?Sized>(
        &mut self,
        m: &M,
        head: &ArrayHead<'_, M>,
        unwritten: &dyn crate::Unwritten,
        strict: bool,
    ) -> Result<bool, ImportError> {
        if head.get(DatumArray::ELEMENT_SIZE)? as u32 != STRIDE {
            return Err(ImportError::Corrupt("element size is not a header's"));
        }
        let high = head.get(DatumArray::HIGH_WATER)?.max(0) as u32;
        let scan = head.get(FREE_SCAN_START)?.max(0) as u32;
        let next_salt = head.get(NEXT_SALT)?;
        let (data, bitmap) = (head.get(DatumArray::DATA)?, head.get(DatumArray::BITMAP)?);
        if high > self.capacity() {
            return Err(ImportError::Corrupt("counts exceed the pool"));
        }
        let trust = !self.is_dirty();
        let unwritten: &dyn crate::Unwritten = if trust { unwritten } else { &crate::AnyWritten };
        let array = (data, bitmap, high);
        let pages = if strict { None } else { unwritten.written_pages() };
        // A whole read leaves the index stale; it is rebuilt only for a read that can use it.
        if pages.is_some() && self.bodies.stale == Some(array) {
            self.bodies.rebuild(&self.pool, array);
        }
        let listed = pages.filter(|w| self.listable(array, w));
        let mut bufs = std::mem::take(&mut self.bufs);
        // Out of the table while the read runs: a read that fails leaves none.
        let mut shadow = std::mem::take(self.shadow.get_mut().unwrap_or_else(|e| e.into_inner()));
        let mut recount = true;
        let read = match &listed {
            Some(w) => self.read_listed(m, &mut bufs, &mut shadow, array, unwritten, w).map(|changed| {
                recount = changed;
                true
            }),
            None => self.read_slots(m, &mut bufs, &mut shadow, array, unwritten, strict),
        };
        self.bufs = bufs;
        match read {
            Ok(true) => {}
            Ok(false) => return Ok(false),
            Err(e) => {
                (self.bodies.array, self.bodies.stale) = (None, None);
                return Err(e);
            }
        }
        if listed.is_none() {
            self.bodies.array = None;
            self.bodies.stale = Some(array);
        }
        // Only sync_slot can change a slot's liveness. A listed read of
        // bodies alone preserves the count, the salts and the scan start,
        // so even a busy object page costs no walk of the whole pool.
        if recount || high != self.high_water() || next_salt != self.next_salt() || scan != self.free_scan_start() {
            self.pool.sync_state(high, next_salt, scan).map_err(ImportError::Corrupt)?;
        }
        // The guest's array is what the table now agrees with.
        self.graves.get_mut().unwrap().clear();
        self.imported.truncate(high as usize);
        // An unreadable pool header is no pool (an arena without one); a
        // list that disagrees with itself is a bug in what left it so.
        match self.heap.resync(m, unwritten) {
            Ok(()) => {}
            Err(HeapError::Fault(_)) => self.heap = BlockPool::default(),
            Err(HeapError::Corrupt(what)) => return Err(ImportError::Corrupt(what)),
        }
        self.data_addr = data;
        self.clear_dirty();
        *self.shadow.get_mut().unwrap_or_else(|e| e.into_inner()) = shadow;
        Ok(true)
    }

    /// Whether a read with the pages `w` lists can visit only the slots on
    /// them: the index is of this array (data, bitmap and high water as the
    /// last read found them), and the headers, the bitmap and every body
    /// the index holds lie in the listed span.
    fn listable(&self, (data, bitmap, high): (u32, u32, u32), w: &crate::WrittenPages<'_>) -> bool {
        self.bodies.array == Some((data, bitmap, high))
            && high > 0
            && w.covers(data, high * STRIDE)
            && w.covers(bitmap, high.div_ceil(32) * 4)
            && self.bodies.extent.is_none_or(|(lo, hi)| w.covers(lo, hi - lo))
    }

    /// [`Self::read_slots`] for the slots `w`'s pages hold alone: a header
    /// or a bitmap word on a listed page, or a body the index puts on one.
    /// Every other slot's header, bit and body lie on pages the guest did
    /// not write since the last read, which left the table as the guest
    /// had them. The index is rebuilt when a visited slot's body moved.
    /// Returns whether any handle changed and the pool needs a recount.
    #[allow(clippy::too_many_arguments)]
    fn read_listed<M: Mem + ?Sized>(
        &mut self,
        m: &M,
        bufs: &mut ReadBufs,
        shadow: &mut HeaderShadow,
        (data, bitmap, high): (u32, u32, u32),
        unwritten: &dyn crate::Unwritten,
        w: &crate::WrittenPages<'_>,
    ) -> Result<bool, ImportError> {
        let (headers_end, words_len) = (data + high * STRIDE, high.div_ceil(32) * 4);
        let mut visit = std::mem::take(&mut bufs.visit);
        visit.clear();
        // With the shadow of this array, a listed page's headers and words
        // are compared with it and only the slots whose bytes changed are
        // visited; without, every slot on the page.
        let shadowed = shadow.is_of((data, bitmap, high));
        for (a, b) in w.ranges() {
            let (lo, hi) = (a.max(data), b.min(headers_end));
            if lo < hi {
                let slots = (lo - data) / STRIDE..=(hi - 1 - data) / STRIDE;
                if shadowed {
                    self.changed_headers(m, bufs, shadow, data, slots, &mut visit)?;
                } else {
                    visit.extend(slots.map(|s| s as u16));
                }
            }
            let (lo, hi) = (a.max(bitmap), b.min(bitmap + words_len));
            if lo < hi {
                if shadowed {
                    changed_bits(m, &mut bufs.body, shadow, bitmap, ((lo - bitmap) / 4, (hi - 1 - bitmap) / 4), high, &mut visit)?;
                } else {
                    visit.extend(((lo - bitmap) * 8..((hi - bitmap) * 8).min(high)).map(|s| s as u16));
                }
            }
        }
        // No header or bit changed. The indexed bodies can be read
        // directly, without fetching the headers and bitmap again.
        let bodies_only = shadowed && visit.is_empty();
        for page in w.pages {
            visit.extend(self.bodies.on_page(*page));
        }
        visit.sort_unstable();
        visit.dedup();
        LISTED_READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        LISTED_SLOTS.fetch_add(visit.len() as u64, std::sync::atomic::Ordering::Relaxed);
        // Many slots: the two bulk reads; a few: each slot's header and
        // bitmap word on its own.
        let bulk = !bodies_only && visit.len() as u32 * 8 > high;
        if bulk {
            bufs.headers.resize((high * STRIDE) as usize, 0);
            bufs.words.resize(words_len as usize, 0);
            m.read_bytes(data, &mut bufs.headers)?;
            m.read_bytes(bitmap, &mut bufs.words)?;
        }
        let mut moved = false;
        let mut changed = false;
        for &slot in &visit {
            if bodies_only && self.read_watched_body(m, &mut bufs.body, slot, w)? {
                continue;
            }
            let s = u32::from(slot);
            let (mut h, mut word) = ([0u8; STRIDE as usize], [0u8; 4]);
            if bulk {
                let at = (s * STRIDE) as usize;
                h.copy_from_slice(&bufs.headers[at..at + STRIDE as usize]);
                word.copy_from_slice(&bufs.words[(s >> 5) as usize * 4..][..4]);
            } else {
                m.read_bytes(data + s * STRIDE, &mut h)?;
                m.read_bytes(bitmap + (s >> 5) * 4, &mut word)?;
            }
            let old = self.pool.handle_at(slot);
            self.read_slot(m, bufs, slot, &h, u32::from_le_bytes(word), unwritten, false)?;
            changed |= old != self.pool.handle_at(slot);
            shadow.put((data, bitmap), slot, &h, word);
            let now = self
                .pool
                .handle_at(slot)
                .and_then(|h| self.pool.get(h))
                .filter(|r| r.body_addr != 0 && !r.body.is_empty())
                .map_or((0, 0), |r| (r.body_addr, r.body.len() as u32));
            moved |= self.bodies.at.get(usize::from(slot)) != Some(&now);
        }
        bufs.visit = visit;
        if moved {
            self.bodies.rebuild(&self.pool, (data, bitmap, high));
        }
        // No shadow of this array (a whole scatter dropped it): every slot's header and bit now
        // agree with the table, those visited and those on pages no store reached, so the
        // guest's are the shadow. A read that fails leaves none, as before.
        if !shadowed {
            bufs.headers.resize((high * STRIDE) as usize, 0);
            bufs.words.resize(words_len as usize, 0);
            if m.read_bytes(data, &mut bufs.headers).is_ok() && m.read_bytes(bitmap, &mut bufs.words).is_ok() {
                shadow.set((data, bitmap, high), &bufs.headers, &bufs.words);
            }
        }
        Ok(changed)
    }

    /// A body on a listed page, with its header and occupancy unchanged.
    /// A native scatter may have moved or replaced it, or left the record
    /// ahead of the merge baseline. Let the slot reader reconcile those.
    fn read_watched_body<M: Mem + ?Sized>(
        &mut self,
        m: &M,
        scratch: &mut Vec<u8>,
        slot: u16,
        w: &crate::WrittenPages<'_>,
    ) -> Result<bool, Fault> {
        let Some(h) = self.pool.handle_at(slot) else { return Ok(false) };
        let record = self.pool.get(h).expect("indexed live slot");
        let (addr, len) = self.bodies.at[usize::from(slot)];
        if record.body_addr != addr || u32::from(record.body_size) != len || record.body.len() != len as usize {
            return Ok(false);
        }
        let Some(base) = self.imported.0.get_mut(usize::from(slot)).and_then(Option::as_mut) else { return Ok(false) };
        if *base != record.body {
            return Ok(false);
        }

        // The index puts this slot on at least one listed page. Read the
        // intersection with the first through last touched pages in one go.
        let Some(end) = addr.checked_add(len) else { return Ok(false) };
        let (first, last) = (addr >> 12, (end - 1) >> 12);
        let (lo, hi) = if first == last {
            (addr, end)
        } else {
            let from = w.pages.partition_point(|&p| p < first);
            let to = w.pages.partition_point(|&p| p <= last);
            let page_end = (w.pages[to - 1] << 12).saturating_add(crate::unwritten::PAGE_SIZE);
            (addr.max(w.pages[from] << 12), end.min(page_end))
        };
        let n = (hi - lo) as usize;
        if scratch.len() < n {
            scratch.resize(n, 0);
        }
        let guest = &mut scratch[..n];
        m.read_bytes(lo, guest)?;
        let offset = (lo - addr) as usize;
        if let Some(span) = changed_body_span(&base[offset..offset + n], guest) {
            let target = offset + span.start..offset + span.end;
            let bytes = &guest[span];
            self.pool.get_mut(h).expect("indexed live slot").body[target.clone()].copy_from_slice(bytes);
            base[target].copy_from_slice(bytes);
        }
        Ok(true)
    }

    /// The slots of [`Self::read_in`]; `false` when `strict` refuses one.
    fn read_slots<M: Mem + ?Sized>(
        &mut self,
        m: &M,
        bufs: &mut ReadBufs,
        shadow: &mut HeaderShadow,
        (data, bitmap, high): (u32, u32, u32),
        unwritten: &dyn crate::Unwritten,
        strict: bool,
    ) -> Result<bool, ImportError> {
        if strict && high != self.high_water() {
            return Ok(false);
        }
        bufs.headers.resize((high * STRIDE) as usize, 0);
        bufs.words.resize((high.div_ceil(32) * 4) as usize, 0);
        if high > 0 {
            m.read_bytes(data, &mut bufs.headers)?;
            m.read_bytes(bitmap, &mut bufs.words)?;
        }
        let (headers, words) = (std::mem::take(&mut bufs.headers), std::mem::take(&mut bufs.words));
        let mut done = Ok(true);
        for slot in 0..high {
            let at = (slot * STRIDE) as usize;
            let h: &[u8; STRIDE as usize] = headers[at..at + STRIDE as usize].try_into().unwrap();
            let word = u32::from_le_bytes(words[(slot >> 5) as usize * 4..][..4].try_into().unwrap());
            match self.read_slot(m, bufs, slot as u16, h, word, unwritten, strict) {
                Ok(true) => {}
                other => {
                    done = other;
                    break;
                }
            }
        }
        if matches!(done, Ok(true)) {
            shadow.set((data, bitmap, high), &headers, &words);
        }
        (bufs.headers, bufs.words) = (headers, words);
        done
    }

    /// The slots of `slots` whose guest header differs from the shadow's,
    /// or which the table holds live with no body read from the guest yet
    /// (a read visits those to take the guest's body as its baseline),
    /// onto `visit`. The headers are read in one read.
    fn changed_headers<M: Mem + ?Sized>(
        &self,
        m: &M,
        bufs: &mut ReadBufs,
        shadow: &HeaderShadow,
        data: u32,
        slots: std::ops::RangeInclusive<u32>,
        visit: &mut Vec<u16>,
    ) -> Result<(), Fault> {
        let (first, last) = (*slots.start(), *slots.end());
        let page = &mut bufs.body;
        page.resize(((last - first + 1) * STRIDE) as usize, 0);
        m.read_bytes(data + first * STRIDE, page)?;
        for (i, guest) in page.chunks_exact(STRIDE as usize).enumerate() {
            let slot = first + i as u32;
            let at = (slot * STRIDE) as usize;
            let unread = self.pool.handle_at(slot as u16).is_some() && !self.imported.has(slot as u16);
            if guest != &shadow.headers[at..at + STRIDE as usize] || unread {
                visit.push(slot as u16);
            }
        }
        Ok(())
    }

    /// One slot of [`Self::read_slots`], from its guest header `h` and the
    /// bitmap word that holds its bit; `false` when `strict` refuses it.
    #[allow(clippy::too_many_arguments)]
    fn read_slot<M: Mem + ?Sized>(
        &mut self,
        m: &M,
        bufs: &mut ReadBufs,
        slot: u16,
        h: &[u8; STRIDE as usize],
        word: u32,
        unwritten: &dyn crate::Unwritten,
        strict: bool,
    ) -> Result<bool, ImportError> {
        let salt = u16::from_le_bytes([h[0], h[1]]);
        let live = salt != 0 && word & (1 << (slot & 31)) != 0;
        let held = self.pool.handle_at(slot);
        if !live {
            if strict && held.is_some() {
                return Ok(false);
            }
            if held.is_some() || u32::from(slot) >= self.pool.high_water() {
                self.pool.sync_slot(slot, 0, None);
            }
            self.imported.forget(slot);
            return Ok(true);
        }
        let held = held.filter(|h| h.salt() == salt);
        if strict && held.is_none() {
            return Ok(false);
        }
        let (flags, kind) = (h[2], h[3]);
        let cluster = u16::from_le_bytes([h[4], h[5]]);
        let body_size = u16::from_le_bytes([h[6], h[7]]);
        let body_addr = u32::from_le_bytes([h[8], h[9], h[10], h[11]]);
        let fields = (flags, kind, cluster, body_size, body_addr);
        let len = if body_addr == 0 { 0 } else { usize::from(body_size) };
        let same_header = held
            .and_then(|h| self.pool.get(h))
            .is_some_and(|r| (r.flags, r.kind, r.cluster, r.body_size, r.body_addr) == fields);
        if same_header && self.imported.has(slot) && (len == 0 || unwritten.unwritten(body_addr, len as u32)) {
            // The guest left the body as the table last read it.
            return Ok(true);
        }
        // A whole import owns every new body. Read into its final allocation
        // instead of repeatedly shrinking, zero-extending and cloning scratch
        // as large and small objects alternate. A refresh still stages the
        // read so a fault leaves the previous record and baseline intact.
        let mut fresh = Vec::new();
        let body = if held.is_none() {
            fresh = vec![0; len];
            &mut fresh
        } else {
            bufs.body.resize(len, 0);
            &mut bufs.body
        };
        if len != 0 {
            m.read_bytes(body_addr, body)?;
        }
        self.imported.set(slot, body);
        match held {
            Some(h) => {
                if !(same_header && self.pool.get(h).is_some_and(|r| r.body == bufs.body)) {
                    let r = self.pool.get_mut(h).expect("a live handle");
                    (r.flags, r.kind, r.cluster, r.body_size, r.body_addr) = fields;
                    r.body.clone_from(&bufs.body);
                }
            }
            None => {
                let record = ObjectRecord { flags, kind, cluster, body_size, body_addr, body: fresh };
                self.pool.sync_slot(slot, salt, Some(record));
            }
        }
        Ok(true)
    }

    /// Build the body index once when a whole read starts a watch.
    /// Otherwise every clean return walks the entire pool for its extent
    /// until the first written page triggers a listed read.
    pub fn index_for_watch(&mut self) {
        if let Some(array) = self.bodies.stale {
            self.bodies.rebuild(&self.pool, array);
        }
    }

    /// The span a read's write watch should cover for the listed reads
    /// ([`crate::Unwritten::written_pages`]): the headers, the bitmap and
    /// the bodies as the last read found them. `None` before a read.
    pub fn read_span(&self) -> Option<(u32, u32)> {
        let (data, bitmap, high) = self.bodies.array.or(self.bodies.stale)?;
        let extent = if self.bodies.array.is_some() { self.bodies.extent } else { BodyIndex::extent_of(&self.pool) };
        let mut span = (data, data + high * STRIDE);
        let mut take = |lo: u32, hi: u32| {
            if lo < hi {
                span = (span.0.min(lo), span.1.max(hi));
            }
        };
        take(bitmap, bitmap + high.div_ceil(32) * 4);
        if let Some((lo, hi)) = extent {
            take(lo, hi);
        }
        Some(span)
    }

    /// Re-read object `h`'s header fields and body from the guest, for a
    /// system that ran a guest callee which may have written it: the rest
    /// of the table is untouched. `false` when no array is loaded, the
    /// guest's slot no longer carries `h`'s salt, or the table holds no
    /// such object.
    pub fn refresh<M: Mem + ?Sized>(&mut self, m: &M, h: Handle) -> Result<bool, Fault> {
        let Some(addr) = guest_layout::global::OBJECTS.pointer(m)? else {
            return Ok(false);
        };
        self.refresh_at(m, h, &ArrayHead::read(m, addr))
    }

    fn refresh_at<M: Mem + ?Sized>(&mut self, m: &M, h: Handle, head: &ArrayHead<'_, M>) -> Result<bool, Fault> {
        let (data, stride) = (head.get(DatumArray::DATA)?, head.get(DatumArray::ELEMENT_SIZE)? as u32);
        let header = HeaderSpan::read(m, data.wrapping_add(u32::from(h.index()).wrapping_mul(stride)));
        if header.get(ObjectHeader::SALT)? != h.salt() {
            return Ok(false);
        }
        let (body_addr, body_size) = (header.get(ObjectHeader::BODY)?, header.get(ObjectHeader::BODY_SIZE)?);
        // Stage the read until every fallible field has succeeded. The
        // previous slot buffer becomes scratch for the next refresh.
        let body = &mut self.bufs.body;
        body.resize(if body_addr == 0 { 0 } else { usize::from(body_size) }, 0);
        if !body.is_empty() {
            m.read_bytes(body_addr, body)?;
        }
        let flags = header.get(ObjectHeader::FLAGS)?;
        let kind = header.get(ObjectHeader::KIND)?;
        let cluster = header.get(ObjectHeader::CLUSTER)?;
        let Some(slot) = self.pool.get_mut(h) else { return Ok(false) };
        self.imported.set(h.index(), body);
        std::mem::swap(&mut slot.body, body);
        (slot.flags, slot.kind, slot.cluster) = (flags, kind, cluster);
        (slot.body_size, slot.body_addr) = (body_size, body_addr);
        Ok(true)
    }

    /// Reconcile a live unit or biped after a callout, under one guest
    /// memory guard. Unlike admission of an older table in `resync_tree`,
    /// an absent slot ends its branch and a stale salt leaves its copy
    /// alone. A changed allocation state requires a complete import.
    pub fn reload_after_call<M: Mem + ?Sized>(&mut self, m: &M, raw: u32) -> Result<(), ImportError> {
        const NONE: u32 = u32::MAX;
        let addr = guest_layout::global::OBJECTS.pointer(m)?.ok_or(ImportError::Corrupt("callout removed the objects array"))?;
        let head = ArrayHead::read(m, addr);
        if !self.agrees_with_head(m, &head)? {
            *self = Self::import(m)?.ok_or(ImportError::Corrupt("callout removed the objects array"))?;
            return Ok(());
        }
        let link = |table: &Self, object, field: Off<guest_layout::Datum>| {
            table.at_slot_of(object).map_or(NONE, |(_, r)| r.field(field).raw())
        };
        let cap = self.capacity();
        let mut root = raw;
        for _ in 0..cap {
            self.resync_one(m, root, Some(&head))?;
            let parent = link(self, root, crate::ObjectCore::PARENT);
            if parent == NONE {
                break;
            }
            root = parent;
        }
        self.bufs.children.clear();
        self.bufs.children.push(root);
        let mut seen = 0;
        while let Some(o) = self.bufs.children.pop() {
            seen += 1;
            assert!(seen <= cap, "the object tree of {raw:#x} loops");
            let mut child = link(self, o, crate::ObjectCore::FIRST_CHILD);
            while child != NONE {
                self.resync_one(m, child, Some(&head))?;
                self.bufs.children.push(child);
                child = link(self, child, crate::ObjectCore::NEXT_SIBLING);
                seen += 1;
                assert!(seen <= cap, "the siblings of {raw:#x} loop");
            }
        }
        self.clear_dirty();
        Ok(())
    }

    /// Bring a table read at an earlier time up to the guest for the object
    /// tree of `raw`: the object, each parent up to the root it rides in,
    /// and every child below that root, each read again by
    /// [`Self::refresh`]. `false` when the table cannot stand for the guest
    /// and a whole [`Self::import`] is due: no array, another array (its
    /// data address moved), an allocation or a free since
    /// ([`Self::agrees_with`]), a tree slot the table holds no object in or
    /// whose salt is not the guest's, or links that loop. Slots outside the
    /// tree keep what the table read before. The refreshed slots are marked
    /// changed, as [`Self::refresh`] leaves them.
    pub fn resync_tree<M: Mem + ?Sized>(&mut self, m: &M, raw: u32) -> Result<bool, Fault> {
        self.resync_tree_with(m, raw, SHARE_TREE_HEAD.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn resync_tree_with<M: Mem + ?Sized>(&mut self, m: &M, raw: u32, share: bool) -> Result<bool, Fault> {
        const NONE: u32 = u32::MAX;
        let Some(addr) = guest_layout::global::OBJECTS.pointer(m)? else {
            return Ok(false);
        };
        let head = ArrayHead::read(m, addr);
        if head.get(DatumArray::DATA)? != self.data_addr || !self.agrees_with_head(m, &head)? {
            return Ok(false);
        }
        let head = share.then_some(&head);
        let cap = self.capacity();
        let mut root = raw;
        let mut steps = 0u32;
        loop {
            if !self.resync_one(m, root, head)? {
                return Ok(false);
            }
            let parent = self.tree_link(root, crate::ObjectCore::PARENT);
            if parent == NONE {
                break;
            }
            steps += 1;
            if steps > cap {
                return Ok(false);
            }
            root = parent;
        }
        self.bufs.children.clear();
        self.bufs.children.push(root);
        let mut seen = 0u32;
        while let Some(o) = self.bufs.children.pop() {
            let mut child = self.tree_link(o, crate::ObjectCore::FIRST_CHILD);
            while child != NONE {
                seen += 1;
                if seen > cap || !self.resync_one(m, child, head)? {
                    return Ok(false);
                }
                self.bufs.children.push(child);
                child = self.tree_link(child, crate::ObjectCore::NEXT_SIBLING);
            }
        }
        Ok(true)
    }

    /// [`Self::import`] done in place, for a table read at an earlier time:
    /// the array's headers and bitmap come in two bulk reads, and a slot
    /// whose header and body are what the table holds is left alone. The
    /// result is what a whole import would give (`resync_in_place_equals_import`),
    /// without its allocations and per-field reads. `false` when the table
    /// cannot stand for the guest and a whole [`Self::import`] is due: no
    /// array, another array (data address, capacity or stride), an allocation
    /// or a free since ([`Self::agrees_with`]), a slot whose salt or
    /// liveness differs, or a pool that is not well formed. The table is
    /// then in an unspecified state, to be replaced. Leaves the table
    /// clean, as an import does.
    pub fn resync_in_place<M: Mem + ?Sized>(&mut self, m: &M) -> Result<bool, Fault> {
        if !self.agrees_with(m)? {
            return Ok(false);
        }
        self.resync(m, &crate::AnyWritten, true)
    }

    /// [`Self::resync_in_place`] that follows the guest's allocations and
    /// frees in place as well, and reads only what `unwritten` cannot vouch
    /// for (docs/engine/sim-objects/sim-rewrite-objects.md, "Reading the
    /// guest again"): a slot the guest made or gave another salt is read in,
    /// a slot it freed is freed, the allocation state is the guest's, and a
    /// body or block header the guest did not write since the last read is
    /// not read. `false` only for no array, another array (data address,
    /// capacity or stride) or an array or pool that is not well formed: a
    /// whole [`Self::import`] is due, and the table is in an unspecified
    /// state. Leaves the table clean.
    pub fn resync_with<M: Mem + ?Sized>(&mut self, m: &M, unwritten: &dyn crate::Unwritten) -> Result<bool, Fault> {
        self.resync(m, unwritten, false)
    }

    fn resync<M: Mem + ?Sized>(&mut self, m: &M, unwritten: &dyn crate::Unwritten, strict: bool) -> Result<bool, Fault> {
        let Some(addr) = guest_layout::global::OBJECTS.pointer(m)? else {
            return Ok(false);
        };
        let head = ArrayHead::read(m, addr);
        if head.get(DatumArray::DATA)? != self.data_addr || head.get(DatumArray::MAXIMUM_COUNT)?.max(0) as u32 != self.capacity() {
            return Ok(false);
        }
        match self.read_in(m, &head, unwritten, strict) {
            Ok(done) => Ok(done),
            Err(ImportError::Fault(f)) => Err(f),
            Err(ImportError::Corrupt(_)) => Ok(false),
        }
    }

    /// The object in `raw`'s slot read again; `false` when the table holds
    /// none there or the guest's slot carries another salt.
    fn resync_one<M: Mem + ?Sized>(&mut self, m: &M, raw: u32, head: Option<&ArrayHead<'_, M>>) -> Result<bool, Fault> {
        match self.pool.handle_at(raw as u16) {
            Some(h) => match head {
                Some(head) => self.refresh_at(m, h, head),
                None => self.refresh(m, h),
            },
            None => Ok(false),
        }
    }

    /// A link of the object in `raw`'s slot; none when the table holds no
    /// object there or its body ends before the link.
    fn tree_link(&self, raw: u32, field: Off<guest_layout::Datum>) -> u32 {
        match self.at_slot_of(raw) {
            Some((_, r)) if r.body.len() >= field.offset as usize + 4 => r.field(field).raw(),
            _ => u32::MAX,
        }
    }

    /// Write object `h`'s body to the guest at its address, for a system
    /// that changed it before a guest callee reads it. `false` for a stale
    /// handle or an object with no body.
    pub fn scatter_body<M: MemMut + ?Sized>(&self, m: &mut M, h: Handle) -> Result<bool, Fault> {
        match self.pool.get(h) {
            Some(r) if r.body_addr != 0 => {
                m.write_bytes(r.body_addr, &r.body)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// The array's header fields, as retail stores them: `maximum_count`,
    /// element size, `free_scan_start`, `high_water`, `active_count`,
    /// `next_salt`, then the data and bitmap pointers given.
    fn array_image(&self, data: u32, bitmap: u32) -> [u8; 0x4c] {
        let mut a = [0u8; 0x4c];
        let put = |a: &mut [u8; 0x4c], at: usize, v: &[u8]| a[at..at + v.len()].copy_from_slice(v);
        put(&mut a, 0x20, &(self.capacity() as i32).to_le_bytes());
        put(&mut a, 0x24, &(STRIDE as i32).to_le_bytes());
        a[0x29] = 1;
        put(&mut a, 0x2c, &0x6440_7440u32.to_le_bytes());
        put(&mut a, 0x34, &(self.free_scan_start() as i32).to_le_bytes());
        put(&mut a, 0x38, &(self.high_water() as i32).to_le_bytes());
        put(&mut a, 0x3c, &(self.len() as i32).to_le_bytes());
        put(&mut a, 0x40, &self.next_salt().to_le_bytes());
        put(&mut a, 0x44, &data.to_le_bytes());
        put(&mut a, 0x48, &bitmap.to_le_bytes());
        a
    }

    /// `slots` headers, free slots zero.
    fn headers_image(&self, slots: u32) -> Vec<u8> {
        let mut out = vec![0u8; (slots * STRIDE) as usize];
        for (h, r) in self.pool.iter() {
            let at = (u32::from(h.index()) * STRIDE) as usize;
            if at + STRIDE as usize > out.len() {
                continue;
            }
            out[at..at + 2].copy_from_slice(&h.salt().to_le_bytes());
            out[at + 2] = r.flags;
            out[at + 3] = r.kind;
            out[at + 4..at + 6].copy_from_slice(&r.cluster.to_le_bytes());
            out[at + 6..at + 8].copy_from_slice(&r.body_size.to_le_bytes());
            out[at + 8..at + 12].copy_from_slice(&r.body_addr.to_le_bytes());
        }
        out
    }

    /// A free slot's header as retail leaves it: the table's own copy when it
    /// freed the object since the last scatter, else the guest's bytes; the
    /// salt word is clear either way (`datum_delete` writes nothing else).
    fn freed_header<M: Mem + ?Sized>(&self, m: &M, data: u32, slot: u16) -> Result<[u8; STRIDE as usize], Fault> {
        let mut header = [0u8; STRIDE as usize];
        if let Some((_, bytes)) = self.graves.lock().unwrap().iter().find(|(g, _)| *g == slot) {
            header = *bytes;
        } else {
            m.read_bytes(data.wrapping_add(u32::from(slot) * STRIDE), &mut header)?;
        }
        header[..2].fill(0);
        Ok(header)
    }

    /// The occupancy bitmap over `slots` slots, in 32-bit words.
    fn bitmap_image(&self, slots: u32) -> Vec<u8> {
        let mut words = vec![0u32; slots.div_ceil(32) as usize];
        for (h, _) in self.pool.iter() {
            if let Some(w) = words.get_mut(usize::from(h.index()) >> 5) {
                *w |= 1 << (h.index() & 31);
            }
        }
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// Whether the guest provably holds what the table holds, with nothing to read:
    /// the table has no write of its own, the array is the one it read (data
    /// address, capacity) with the allocation state it holds
    /// ([`Self::agrees_with`]), and `unwritten` vouches for every byte a read
    /// of it would visit (the headers, the bitmap, every body and the object
    /// memory pool's region and blocks). Then [`Self::resync_with`] would
    /// leave the table as it is (docs/engine/sim-objects/sim-rewrite-objects.md,
    /// "Reading the guest again"). `false` is no claim: read it.
    pub fn is_current<M: Mem + ?Sized>(&self, m: &M, unwritten: &dyn crate::Unwritten) -> Result<bool, Fault> {
        if self.is_dirty() || !self.graves.lock().unwrap().is_empty() {
            return Ok(false);
        }
        let Some(addr) = guest_layout::global::OBJECTS.pointer(m)? else {
            return Ok(false);
        };
        let head = ArrayHead::read(m, addr);
        if head.get(DatumArray::DATA)? != self.data_addr || head.get(DatumArray::MAXIMUM_COUNT)?.max(0) as u32 != self.capacity() {
            return Ok(false);
        }
        if !self.agrees_with_head(m, &head)? {
            return Ok(false);
        }
        // Each part on its own, not the span around them all: a write to a
        // page between the headers and the bodies (another array) is no
        // write to the table. With the pages listed, a part is answered
        // from the list, which costs the pages written, not the part's.
        let listed = unwritten.written_pages();
        let clear = |addr: u32, len: u32| {
            len == 0
                || match &listed {
                    Some(w) if w.covers(addr, len) => !w.touches(addr, len),
                    _ => unwritten.unwritten(addr, len),
                }
        };
        let Some((data, bitmap, high)) = self.bodies.array.or(self.bodies.stale) else { return Ok(false) };
        if !clear(data, high * STRIDE) || !clear(bitmap, high.div_ceil(32) * 4) {
            return Ok(false);
        }
        let extent = if self.bodies.array.is_some() { self.bodies.extent } else { BodyIndex::extent_of(&self.pool) };
        if extent.is_some_and(|(lo, hi)| !clear(lo, hi - lo)) {
            return Ok(false);
        }
        let (base, size) = self.heap.region();
        if !clear(base, size) {
            return Ok(false);
        }
        let (low, high) = (self.heap.lowest(), self.heap.highest());
        Ok(low == 0 || clear(low, high - low + crate::heap::BLOCK_HEADER))
    }

    /// Whether the guest's array holds this table's allocation state
    /// (`free_scan_start`, `high_water`, `active_count`, `next_salt`) and
    /// its pool the heap's (free bytes, lowest and highest block). A
    /// guest that allocated or deleted outside the writers leaves it
    /// false; no array loaded is false too.
    pub fn agrees_with<M: Mem + ?Sized>(&self, m: &M) -> Result<bool, Fault> {
        let Some(addr) = guest_layout::global::OBJECTS.pointer(m)? else {
            return Ok(false);
        };
        let head = ArrayHead::read(m, addr);
        self.agrees_with_head(m, &head)
    }

    fn agrees_with_head<M: Mem + ?Sized>(&self, m: &M, head: &ArrayHead<'_, M>) -> Result<bool, Fault> {
        let scan = head.get(FREE_SCAN_START)?.max(0) as u32;
        let count = head.get(DatumArray::ACTIVE_COUNT)?.max(0) as u32;
        let next_salt = head.get(NEXT_SALT)?;
        Ok(head.get(DatumArray::HIGH_WATER)?.max(0) as u32 == self.high_water()
            && scan == self.free_scan_start()
            && count == self.len()
            && next_salt == self.next_salt()
            && self.heap.agrees_with(m)?)
    }

    /// Write only `slots` to the guest: each one's header (zero for a free
    /// slot), the bitmap word it sits in, its body when live, and the
    /// array's allocation state. What [`Self::scatter`] writes for the
    /// whole pool, for the few slots a writer changed. A slot past the
    /// guest's capacity is skipped.
    pub fn scatter_slots<M: MemMut + ?Sized>(&self, m: &mut M, slots: &[u16]) -> Result<(), Fault> {
        self.scatter_slots_at(m, slots, "scatter_slots")
    }

    /// [`Self::scatter_slots`], naming the seam that asked for it in the
    /// reallocated-slot diagnostic.
    pub fn scatter_slots_at<M: MemMut + ?Sized>(&self, m: &mut M, slots: &[u16], site: &'static str) -> Result<(), Fault> {
        let Some(addr) = guest_layout::global::OBJECTS.pointer(&*m)? else {
            return Ok(());
        };
        let (data, bitmap, capacity) = {
            let head = ArrayHead::read(&*m, addr);
            (head.get(DatumArray::DATA)?, head.get(DatumArray::BITMAP)?, head.get(DatumArray::MAXIMUM_COUNT)?.max(0) as u32)
        };
        let image = self.array_image(data, bitmap);
        m.write_fields(addr, &image, &ALLOCATION_STATE)?;
        // The bitmap word of the last group of 32 slots: the pool does not
        // change during the call, so a group's word is reckoned once.
        let mut group: Option<(u32, u32)> = None;
        for &slot in slots {
            if u32::from(slot) >= capacity {
                continue;
            }
            let mut header = [0u8; STRIDE as usize];
            let live = self.pool.handle_at(slot).and_then(|h| self.pool.get(h).map(|r| (h, r)));
            // The guest's header once, when the memory allows it: the salt
            // and body address checks below then read the copy (nothing
            // writes the header before them).
            let mut guest = [0u8; STRIDE as usize];
            let guest = (live.is_some() && m.read_plain(data.wrapping_add(u32::from(slot) * STRIDE), &mut guest)).then_some(guest);
            if let Some((h, _)) = live {
                if self.guest_reallocated(&*m, data, h, guest.as_ref())? {
                    // The guest freed this slot and made another object in it
                    // since the table read it: the table's copy is of an
                    // object that is gone, and writing it would clobber the
                    // new one. The next resync imports the new state.
                    logging::log_once!(
                        error,
                        target: "gap",
                        key: site,
                        "objects: {site}: slot {slot} was reallocated by the guest since the table read it; its stale copy is not written"
                    );
                    continue;
                }
            }
            if let Some((h, r)) = live {
                header[..2].copy_from_slice(&h.salt().to_le_bytes());
                header[2] = r.flags;
                header[3] = r.kind;
                header[4..6].copy_from_slice(&r.cluster.to_le_bytes());
                header[6..8].copy_from_slice(&r.body_size.to_le_bytes());
                header[8..12].copy_from_slice(&r.body_addr.to_le_bytes());
                if r.body_addr != 0 {
                    self.write_body(m, data, slot, r, true, guest.as_ref())?;
                }
            }
            if live.is_none() {
                header = self.freed_header(&*m, data, slot)?;
                self.graves.lock().unwrap().retain(|(g, _)| *g != slot);
            }
            store_changed(m, data.wrapping_add(u32::from(slot) * STRIDE), &header)?;
            let first = u32::from(slot) & !31;
            let word = match group {
                Some((at, word)) if at == first => word,
                _ => {
                    let mut word = 0u32;
                    for bit in 0..32u32 {
                        if first + bit < capacity && self.pool.handle_at((first + bit) as u16).is_some() {
                            word |= 1 << bit;
                        }
                    }
                    group = Some((first, word));
                    word
                }
            };
            store_changed(m, bitmap.wrapping_add((first >> 5) * 4), &word.to_le_bytes())?;
            // The guest holds both now: the shadow follows.
            self.shadow.lock().unwrap_or_else(|e| e.into_inner()).put((data, bitmap), slot, &header, word.to_le_bytes());
        }
        self.heap.scatter_dirty(m)
    }

    /// Whether the table read slot `h` from the guest and the guest's header
    /// there now carries another salt (the guest deleted the object and made a
    /// new one, or freed the slot). A slot the table made itself is never
    /// reallocated by the guest this way.
    /// `guest` is the slot's header already read plainly, when it was.
    fn guest_reallocated<M: Mem + ?Sized>(&self, m: &M, data: u32, h: Handle, guest: Option<&[u8; STRIDE as usize]>) -> Result<bool, Fault> {
        if !self.imported.has(h.index()) {
            return Ok(false);
        }
        let salt = match guest {
            Some(g) => u16::from_le_bytes([g[0], g[1]]),
            None => ObjectHeader::at(data.wrapping_add(u32::from(h.index()) * STRIDE)).salt(m)?,
        };
        Ok(salt != h.salt())
    }

    /// Write `r`'s body at its address. A word the guest changed since the
    /// table read the body, and the record did not change, is the guest's
    /// (a writer's flush puts the slots its edits dirtied, whole, over a body
    /// the guest wrote in between): it is left as the guest has it
    /// (`stale_word`). That holds only while the slot's guest header
    /// still names this address; a body a compaction moved, or a record that
    /// is not the one imported, lands whole, as the other bodies at that
    /// address are not this one's. A whole scatter ([`Self::scatter_at`])
    /// writes the headers first, over an arena it makes: it keeps nothing.
    /// `guest` is the slot's header already read plainly, when it was.
    fn write_body<M: MemMut + ?Sized>(
        &self,
        m: &mut M,
        data: u32,
        slot: u16,
        r: &ObjectRecord,
        keep_guest: bool,
        guest: Option<&[u8; STRIDE as usize]>,
    ) -> Result<(), Fault> {
        let header = data.wrapping_add(u32::from(slot) * STRIDE);
        let guest_body = |m: &M| match guest {
            Some(g) => Ok(u32::from_le_bytes([g[8], g[9], g[10], g[11]])),
            None => ObjectHeader::BODY.read(m, header),
        };
        if keep_guest && guest_body(&*m)? == r.body_addr {
            if let Some(base) = self.imported.get(slot).filter(|b| b.len() == r.body.len() && !r.body.is_empty()) {
                let mut buf = self.body_buf.lock().unwrap_or_else(|e| e.into_inner());
                buf.clear();
                buf.resize(r.body.len(), 0);
                m.read_bytes(r.body_addr, &mut buf)?;
                // Each word stored is the guest's where the guest changed it
                // since the read and the record did not, else the record's.
                // A record equal to the guest's body, or to the body read
                // (every word then the guest's), stores the guest's own
                // bytes: nothing is written. A guest body still as read
                // takes the record whole.
                if *buf == r.body || *base == r.body {
                    return Ok(());
                }
                if *buf == *base {
                    return m.write_bytes(r.body_addr, &r.body);
                }
                for ((g, b), c) in buf.chunks_mut(4).zip(base.chunks(4)).zip(r.body.chunks(4)) {
                    if !(*g != *b && c == b) {
                        g.copy_from_slice(c);
                    }
                }
                return m.write_bytes(r.body_addr, &buf);
            }
        }
        m.write_bytes(r.body_addr, &r.body)
    }

    /// The first word (offset, guest's value, copy's value) of `r`'s body
    /// the guest changed since this table read it while the copy did not.
    #[cfg(test)]
    fn stale_word<M: Mem + ?Sized>(&self, m: &M, slot: u16, r: &ObjectRecord) -> Option<(usize, u32, u32)> {
        let base = self.imported.get(slot)?;
        if base.len() != r.body.len() || r.body.is_empty() {
            return None;
        }
        let mut guest = vec![0u8; r.body.len()];
        m.read_bytes(r.body_addr, &mut guest).ok()?;
        let word = |x: &[u8]| x.iter().rev().fold(0u32, |a, &v| a << 8 | u32::from(v));
        guest
            .chunks(4)
            .zip(base.chunks(4))
            .zip(r.body.chunks(4))
            .enumerate()
            .find(|(_, ((g, b), c))| g != b && c == b)
            .map(|(i, ((g, _), c))| (i * 4, word(g), word(c)))
    }

    /// Write the pool to the guest's objects array and bodies: the array's
    /// allocation state, every header and bitmap word up to the larger of
    /// the old and new high water (so a freed slot's salt and bit clear),
    /// and each live body at its address. The array's own storage
    /// (`data`, `bitmap`, `maximum_count`) is the guest's and stays.
    pub fn scatter<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        self.scatter_at(m, "scatter")
    }

    /// [`Self::scatter`], naming the seam that asked for it (kept for the
    /// callers' sake: a whole scatter has nothing to log by it).
    pub fn scatter_at<M: MemMut + ?Sized>(&self, m: &mut M, _site: &'static str) -> Result<(), Fault> {
        // Every header is put: the next read takes the guest's whole.
        self.shadow.lock().unwrap_or_else(|e| e.into_inner()).array = None;
        let Some(addr) = guest_layout::global::OBJECTS.pointer(&*m)? else {
            return Ok(());
        };
        let (data, bitmap, old) = {
            let head = ArrayHead::read(&*m, addr);
            (head.get(DatumArray::DATA)?, head.get(DatumArray::BITMAP)?, head.get(DatumArray::HIGH_WATER)?.max(0) as u32)
        };
        let span = old.max(self.high_water());
        let mut headers = self.headers_image(span);
        for slot in 0..span as usize {
            let at = slot * STRIDE as usize;
            if self.pool.handle_at(slot as u16).is_none() {
                headers[at..at + STRIDE as usize].copy_from_slice(&self.freed_header(&*m, data, slot as u16)?);
            }
        }
        self.graves.lock().unwrap().clear();
        m.write_bytes(data, &headers)?;
        m.write_bytes(bitmap, &self.bitmap_image(span))?;
        let image = self.array_image(data, bitmap);
        m.write_fields(addr, &image, &ALLOCATION_STATE)?;
        for (h, r) in self.pool.iter() {
            if r.body_addr != 0 {
                self.write_body(m, data, h.index(), r, false, None)?;
            }
        }
        self.heap.scatter(m)
    }
}

/// Store `bytes` (at most a header) at `addr` unless a plain read finds them
/// there already: the arena ends the same either way, and a page nothing
/// changed stays out of the write watch. A memory that refuses the plain
/// read gets the store.
fn store_changed<M: MemMut + ?Sized>(m: &mut M, addr: u32, bytes: &[u8]) -> Result<(), Fault> {
    let mut now = [0u8; STRIDE as usize];
    let now = &mut now[..bytes.len()];
    if m.read_plain(addr, now) && *now == *bytes {
        return Ok(());
    }
    m.write_bytes(addr, bytes)
}

/// Where the table's array header appears in [`PoolMem`]: addresses past
/// the guest's 64 MB, so they never collide with a body.
pub const VIRT_ARRAY: u32 = 0x7f00_0000;
const VIRT_BITMAP: u32 = 0x7f08_0000;
const VIRT_DATA: u32 = 0x7f10_0000;

/// The table seen as guest memory: the objects global, the array header,
/// the headers, the bitmap and the bodies (at their real addresses), and
/// nothing else. `view::Objects` and `sim-state` read it as they read the
/// arena. Its shape (the array header, the headers, the bitmap and where
/// each body sits) is the table's when built, so build one per read burst
/// and keep none across a tick; the bodies' bytes are read as they are.
/// The table keeps the shape it last built and hands it to the next
/// `PoolMem` while its pool is unchanged ([`sim_world::Pool::stamp`]):
/// the HUD builds one per question it asks the sim, many a frame.
pub struct PoolMem<'a> {
    table: &'a ObjectTable,
    shape: std::sync::Arc<PoolShape>,
}

/// What [`PoolMem`] shows of the table's slots, as of `stamp`.
struct PoolShape {
    stamp: u64,
    array: [u8; 0x4c],
    headers: Vec<u8>,
    bitmap: Vec<u8>,
    /// `(body_addr, end, slot handle)` sorted by address.
    bodies: Vec<(u32, u32, Handle)>,
}

impl PoolShape {
    fn of(table: &ObjectTable) -> Self {
        let high = table.high_water();
        let mut bodies: Vec<_> = table
            .iter()
            .filter(|(_, r)| r.body_addr != 0 && !r.body.is_empty())
            .map(|(h, r)| (r.body_addr, r.body_addr.wrapping_add(r.body.len() as u32), h))
            .collect();
        bodies.sort_unstable_by_key(|b| b.0);
        Self {
            stamp: table.pool.stamp(),
            array: table.array_image(VIRT_DATA, VIRT_BITMAP),
            headers: table.headers_image(high),
            bitmap: table.bitmap_image(high),
            bodies,
        }
    }
}

impl<'a> PoolMem<'a> {
    pub fn new(table: &'a ObjectTable) -> Self {
        let stamp = table.pool.stamp();
        let mut kept = table.shape.lock().unwrap();
        let shape = match &*kept {
            Some(shape) if shape.stamp == stamp => shape.clone(),
            _ => {
                let shape = std::sync::Arc::new(PoolShape::of(table));
                *kept = Some(shape.clone());
                shape
            }
        };
        Self { table, shape }
    }

    /// Whether the `len` bytes at `addr` touch what this memory shows: its array header, bitmap or
    /// headers, or a live body. A caller that layers it over the guest's memory reads the guest only
    /// for a span this answers `false` for, so a span it cannot serve whole is a fault, never the
    /// guest's older copy of a body.
    pub fn overlaps(&self, addr: u32, len: usize) -> bool {
        let end = u64::from(addr) + len as u64;
        let shape = &*self.shape;
        let hit = |base: u32, n: usize| u64::from(addr) < u64::from(base) + n as u64 && end > u64::from(base);
        if hit(VIRT_ARRAY, shape.array.len()) || hit(VIRT_BITMAP, shape.bitmap.len()) || hit(VIRT_DATA, shape.headers.len()) {
            return true;
        }
        let bodies = &shape.bodies;
        let after = bodies.partition_point(|b| b.0 <= addr);
        let inside = after.checked_sub(1).is_some_and(|i| u64::from(addr) < u64::from(bodies[i].1));
        inside || bodies.get(after).is_some_and(|b| u64::from(b.0) < end)
    }

    fn region(&self, addr: u32, len: usize) -> Option<&[u8]> {
        fn within(addr: u32, len: usize, base: u32, bytes: &[u8]) -> Option<&[u8]> {
            let at = addr.checked_sub(base)? as usize;
            bytes.get(at..at.checked_add(len)?)
        }
        let shape = &*self.shape;
        within(addr, len, VIRT_ARRAY, &shape.array)
            .or_else(|| within(addr, len, VIRT_BITMAP, &shape.bitmap))
            .or_else(|| within(addr, len, VIRT_DATA, &shape.headers))
    }
}

impl Mem for PoolMem<'_> {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let fault = Fault { addr, len: buf.len() as u32, write: false };
        if addr == guest_layout::global::OBJECTS.base && buf.len() == 4 {
            buf.copy_from_slice(&VIRT_ARRAY.to_le_bytes());
            return Ok(());
        }
        if let Some(bytes) = self.region(addr, buf.len()) {
            buf.copy_from_slice(bytes);
            return Ok(());
        }
        let bodies = &self.shape.bodies;
        let i = bodies.partition_point(|b| b.0 <= addr).checked_sub(1).ok_or(fault)?;
        let (start, end, h) = bodies[i];
        let at = (addr - start) as usize;
        let body = &self.table.get(h).ok_or(fault)?.body;
        if addr >= end || at + buf.len() > body.len() {
            return Err(fault);
        }
        buf.copy_from_slice(&body[at..at + buf.len()]);
        Ok(())
    }
}

/// One live slot's header as the guest holds it (`ObjectHeader`).
fn header_bytes(h: Handle, r: &ObjectRecord) -> [u8; STRIDE as usize] {
    let mut out = [0u8; STRIDE as usize];
    out[..2].copy_from_slice(&h.salt().to_le_bytes());
    out[2] = r.flags;
    out[3] = r.kind;
    out[4..6].copy_from_slice(&r.cluster.to_le_bytes());
    out[6..8].copy_from_slice(&r.body_size.to_le_bytes());
    out[8..12].copy_from_slice(&r.body_addr.to_le_bytes());
    out
}

/// [`PoolMem`] with writes: the table seen and changed as guest memory, so
/// a body that edits objects through guest addresses (`object_new`'s
/// header and body stores) edits the store. A read is answered from the
/// table as it is now, not a snapshot. The writes it takes are a live
/// slot's header (flags, type, cluster, body size and address; the salt
/// must be the slot's, and the body follows its size and address) and the
/// bytes of a live body at its address. The array's allocation state and
/// bitmap are the pool's (`ObjectTable::alloc`, `delete`) and the object
/// memory pool's header and blocks are the heap's (`BlockPool`): a write
/// to them faults, so an allocation goes through the writers. The pool's
/// header and blocks read at their real addresses, and `[4de2ec]` names
/// the pool.
pub struct PoolMemMut<'a> {
    table: &'a mut ObjectTable,
}

impl<'a> PoolMemMut<'a> {
    pub fn new(table: &'a mut ObjectTable) -> Self {
        Self { table }
    }

    /// The table as the writes left it.
    pub fn table(&self) -> &ObjectTable {
        self.table
    }

    /// The live object whose body holds `len` bytes at `addr`.
    fn body_at(&self, addr: u32, len: usize) -> Option<Handle> {
        self.table
            .pool
            .iter()
            .find(|(_, r)| {
                r.body_addr != 0 && addr >= r.body_addr && (addr - r.body_addr) as usize + len <= r.body.len()
            })
            .map(|(h, _)| h)
    }

    /// A header image written into `h`'s record; `false` when the salt
    /// is not `h`'s.
    fn apply_header(&mut self, h: Handle, image: &[u8; STRIDE as usize]) -> bool {
        if u16::from_le_bytes([image[0], image[1]]) != h.salt() {
            return false;
        }
        let r = self.table.pool.get(h).expect("a live handle");
        let new = ObjectRecord {
            flags: image[2],
            kind: image[3],
            cluster: u16::from_le_bytes([image[4], image[5]]),
            body_size: u16::from_le_bytes([image[6], image[7]]),
            body_addr: u32::from_le_bytes([image[8], image[9], image[10], image[11]]),
            body: Vec::new(),
        };
        let unchanged = (r.flags, r.kind, r.cluster, r.body_size, r.body_addr)
            == (new.flags, new.kind, new.cluster, new.body_size, new.body_addr);
        if unchanged {
            return true;
        }
        let want = if new.body_addr == 0 { 0 } else { usize::from(new.body_size) };
        let r = self.table.pool.get_mut(h).expect("a live handle");
        (r.flags, r.kind, r.cluster, r.body_size, r.body_addr) =
            (new.flags, new.kind, new.cluster, new.body_size, new.body_addr);
        r.body.resize(want, 0);
        true
    }
}

impl Mem for PoolMemMut<'_> {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let fault = Fault { addr, len: buf.len() as u32, write: false };
        if addr == guest_layout::global::OBJECTS.base && buf.len() == 4 {
            buf.copy_from_slice(&VIRT_ARRAY.to_le_bytes());
            return Ok(());
        }
        if addr == crate::writers::HEAP && buf.len() == 4 && self.table.heap.is_loaded() {
            buf.copy_from_slice(&self.table.heap.addr().to_le_bytes());
            return Ok(());
        }
        let high = self.table.high_water();
        let n = buf.len();
        let within = |base: u32, len: usize| -> Option<usize> {
            let off = addr.checked_sub(base)? as usize;
            (off.checked_add(n)? <= len).then_some(off)
        };
        if let Some(off) = within(VIRT_ARRAY, 0x4c) {
            buf.copy_from_slice(&self.table.array_image(VIRT_DATA, VIRT_BITMAP)[off..off + buf.len()]);
            return Ok(());
        }
        if let Some(off) = within(VIRT_BITMAP, (high.div_ceil(32) * 4) as usize) {
            buf.copy_from_slice(&self.table.bitmap_image(high)[off..off + buf.len()]);
            return Ok(());
        }
        if let Some(off) = within(VIRT_DATA, (high * STRIDE) as usize) {
            for (i, b) in buf.iter_mut().enumerate() {
                let at = off + i;
                let slot = (at / STRIDE as usize) as u16;
                *b = match self.table.pool.handle_at(slot) {
                    Some(h) => header_bytes(h, self.table.pool.get(h).expect("live"))[at % STRIDE as usize],
                    None => 0,
                };
            }
            return Ok(());
        }
        if self.table.heap.read(addr, buf) {
            return Ok(());
        }
        let h = self.body_at(addr, buf.len()).ok_or(fault)?;
        let r = self.table.pool.get(h).expect("live");
        let at = (addr - r.body_addr) as usize;
        buf.copy_from_slice(&r.body[at..at + buf.len()]);
        Ok(())
    }
}

impl MemMut for PoolMemMut<'_> {
    fn write_bytes(&mut self, addr: u32, data: &[u8]) -> Result<(), Fault> {
        let fault = Fault { addr, len: data.len() as u32, write: true };
        if data.is_empty() {
            return Ok(());
        }
        let span = (self.table.capacity() * STRIDE) as usize;
        if addr >= VIRT_DATA && ((addr - VIRT_DATA) as usize) < span {
            let off = (addr - VIRT_DATA) as usize;
            if off + data.len() > span {
                return Err(fault);
            }
            let stride = STRIDE as usize;
            for slot in off / stride..=(off + data.len() - 1) / stride {
                let h = self.table.pool.handle_at(slot as u16).ok_or(fault)?;
                let mut image = header_bytes(h, self.table.pool.get(h).expect("live"));
                for (i, b) in image.iter_mut().enumerate() {
                    let at = slot * stride + i;
                    if at >= off && at < off + data.len() {
                        *b = data[at - off];
                    }
                }
                if !self.apply_header(h, &image) {
                    return Err(fault);
                }
            }
            return Ok(());
        }
        let h = self.body_at(addr, data.len()).ok_or(fault)?;
        let r = self.table.pool.get_mut(h).expect("live");
        let at = (addr - r.body_addr) as usize;
        r.body[at..at + data.len()].copy_from_slice(data);
        Ok(())
    }
}

pub mod lifecycle;

#[cfg(test)]
mod span_tests;

#[cfg(test)]
mod skip_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod frame_copy_tests {
    use super::*;

    #[test]
    fn frame_copy_keeps_canonical_slots_and_resets_transient_state() {
        let mut table = ObjectTable::new(4, OBJECT_NAME);
        let first = table.alloc(ObjectRecord { body: vec![1, 2, 3], body_size: 3, ..Default::default() }).unwrap();
        let removed = table.alloc(ObjectRecord::default()).unwrap();
        let last = table.alloc(ObjectRecord { body: vec![4, 5], body_size: 2, ..Default::default() }).unwrap();
        table.delete(removed).unwrap();
        table.clear_dirty();
        assert_eq!(table.dirty_slots(), Vec::<u16>::new());
        assert_eq!(table.graves.lock().unwrap().len(), 1);

        let mut copy = table.frame_copy();
        assert_eq!(copy.encode(), table.encode());
        assert_eq!(copy.dirty_slots(), vec![0, 1, 2]);
        // A frame reads the copy and never scatters it: no merge baselines.
        assert!(!copy.imported.has(first.index()));
        assert!(!copy.imported.has(removed.index()));
        assert!(!copy.imported.has(last.index()));
        assert!(copy.graves.lock().unwrap().is_empty());
        assert!(copy.bufs.headers.is_empty());
        assert!(copy.bufs.words.is_empty());
        assert!(copy.bufs.body.is_empty());
        assert!(copy.bufs.visit.is_empty());
        assert!(copy.bodies.array.is_none());
        assert!(copy.bodies.stale.is_none());
        assert!(copy.bodies.at.is_empty());
        assert!(copy.bodies.by_page.is_empty());
        assert!(copy.bodies.extent.is_none());
        assert!(copy.read_at.is_none());
        assert!(copy.body_buf.lock().unwrap().is_empty());
        assert!(copy.shape.lock().unwrap().is_none());
        assert_eq!(copy.handle_at(1), None);

        copy.get_mut(first).unwrap().body[0] = 9;
        assert_eq!(table.get(first).unwrap().body, vec![1, 2, 3]);
        assert_eq!(copy.alloc(ObjectRecord::default()).unwrap(), table.alloc(ObjectRecord::default()).unwrap());
    }
}

#[cfg(test)]
mod stale_at_tests {
    use super::*;

    /// Guest bytes from `base`; a read outside them faults.
    struct Bytes {
        base: u32,
        bytes: Vec<u8>,
    }

    impl Mem for Bytes {
        fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
            let fault = Fault { addr, len: buf.len() as u32, write: false };
            let at = addr.checked_sub(self.base).ok_or(fault)? as usize;
            let src = self.bytes.get(at..at + buf.len()).ok_or(fault)?;
            buf.copy_from_slice(src);
            Ok(())
        }
    }

    const BODY: u32 = 0x8000_0100;

    fn guest() -> Bytes {
        Bytes { base: BODY, bytes: vec![7, 8, 9, 10] }
    }

    #[test]
    fn a_slot_freed_since_the_scatter_reads_its_grave_header_and_guest_body() {
        let mut table = ObjectTable::new(4, OBJECT_NAME);
        let h = table.alloc(ObjectRecord { kind: 3, cluster: 5, body_size: 4, body_addr: BODY, body: vec![1; 4], ..Default::default() }).unwrap();
        table.delete(h).unwrap();
        let r = table.stale_at(&guest(), h.raw());
        assert_eq!((r.kind, r.cluster, r.body_size, r.body_addr), (3, 5, 4, BODY));
        assert_eq!(r.body, vec![7, 8, 9, 10], "the body as the guest holds it");
    }

    #[test]
    fn a_slot_with_no_grave_reads_the_guests_header() {
        let mut table = ObjectTable::new(4, OBJECT_NAME);
        table.data_addr = BODY - 0x100;
        let mut bytes = vec![0u8; 0x100];
        // Slot 1's header: salt 0 (free), flags 2, kind 1, cluster 6, body 4 bytes at BODY.
        bytes[12..24].copy_from_slice(&[0, 0, 2, 1, 6, 0, 4, 0, 0x00, 0x01, 0x00, 0x80]);
        bytes.extend_from_slice(&[7, 8, 9, 10]);
        let m = Bytes { base: BODY - 0x100, bytes };
        let r = table.stale_at(&m, 0xe26f_0001);
        assert_eq!((r.flags, r.kind, r.cluster, r.body_addr), (2, 1, 6, BODY));
        assert_eq!(r.body, vec![7, 8, 9, 10]);
    }

    #[test]
    fn no_array_or_a_faulting_read_is_zero() {
        let table = ObjectTable::new(4, OBJECT_NAME);
        assert_eq!(table.stale_at(&guest(), 2), ObjectRecord::default());
        let mut placed = ObjectTable::new(4, OBJECT_NAME);
        placed.data_addr = 0x10;
        assert_eq!(placed.stale_at(&guest(), 2), ObjectRecord::default());
    }
}
