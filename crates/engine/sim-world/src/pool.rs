//! `Pool<T>`: retail's datum array (docs/hooking/guest-layout/datum_new.md) as a typed
//! slot pool. Handles are `salt << 16 | index`; a slot is live when its
//! salt is non-zero; allocation scans from `free_scan_start`, then takes
//! `high_water`, exactly as `datum_new` does, so handles and iteration order
//! match retail's.

use crate::hash::Fnv64;
use crate::save::{Reader, RestoreError, Writer};

/// A record a pool stores. `write` and `read` carry simulation state only;
/// derived state is rebuilt by `read` and never written.
pub trait Record: Sized {
    fn write(&self, w: &mut Writer);
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Handle(u32);

impl Handle {
    /// `0xffffffff`, retail's "none".
    pub const NONE: Handle = Handle(u32::MAX);

    pub fn new(salt: u16, index: u16) -> Self {
        Self((u32::from(salt) << 16) | u32::from(index))
    }
    pub fn from_raw(raw: u32) -> Self {
        Self(raw)
    }
    pub fn raw(self) -> u32 {
        self.0
    }
    pub fn salt(self) -> u16 {
        (self.0 >> 16) as u16
    }
    pub fn index(self) -> u16 {
        self.0 as u16
    }
}

/// A handle whose slot is free, past the pool's high water, or holds
/// another salt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaleHandle(pub Handle);

/// Where a pool's records live when it does not hold them: retail's array in guest memory
/// (docs/engine/sim-ai/ai-boundary.md, "Two copies, one state"). A pool made with
/// [`Pool::in_place`] knows each slot's salt and reads a live slot's record through its source the
/// first time the slot is touched.
pub trait Source<T>: Send + Sync {
    /// The record in slot `index`, as the source holds it now.
    fn load(&self, index: u16) -> T;
}

/// A slot: free when its salt is 0. A live slot's record is empty until it is loaded from the
/// pool's [`Source`]; a pool without one holds every live record.
struct Slot<T> {
    salt: u16,
    value: std::sync::OnceLock<T>,
}

impl<T> Slot<T> {
    fn new(salt: u16, value: Option<T>) -> Self {
        let cell = std::sync::OnceLock::new();
        if let Some(v) = value {
            let _ = cell.set(v);
        }
        Self { salt, value: cell }
    }
}

pub struct Pool<T> {
    capacity: u32,
    /// Slots `0..high_water`; free slots carry salt 0.
    slots: Vec<Slot<T>>,
    free_scan_start: u32,
    next_salt: u16,
    active: u32,
    /// The datum header's valid byte (`+0x29`): set by `data_make_valid`,
    /// cleared when the system disposes the array. Not state: never saved
    /// or hashed.
    valid: bool,
    /// Section hash, cleared by every `&mut` access.
    /// A `OnceLock`, not a `Cell`, so a pool is `Sync`: a system may hold
    /// `&` stores across a seam's await.
    hash: std::sync::OnceLock<u64>,
    /// This pool in its present state ([`Pool::stamp`]): taken afresh
    /// with the hash's clear, by every `&mut` access.
    stamp: u64,
    /// Slots changed since the last scatter or import, one bit per slot
    /// index (docs/engine/sim-world/sim-world.md, "Dirty slots"). Interior (a mutex, so the pool
    /// stays `Sync`), so a scatter that takes `&self` can clear it. Not state: never saved or
    /// hashed.
    dirty: std::sync::Mutex<Vec<u64>>,
    /// Where a live slot's record is read from the first time it is touched ([`Pool::in_place`]);
    /// `None` for a pool that holds every record.
    source: Option<std::sync::Arc<dyn Source<T>>>,
}

const SALT_FLOOR: u16 = 0x8000;
const SALT_END: u16 = 0xffff;

/// The first salt of a pool named `name`: `name | 0x8000`, with `0xffff`
/// moved to `0x8000`.
fn seed_salt(name: u16) -> u16 {
    let seed = name | SALT_FLOOR;
    if seed == SALT_END { SALT_FLOOR } else { seed }
}

/// A stamp no pool state has had: one counter for every pool, so two
/// pools, or one pool before and after a change, never share one.
fn next_stamp() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl<T> Pool<T> {
    /// A `&mut` access may change any slot: the hash and the stamp go.
    fn touched(&mut self) {
        self.hash = std::sync::OnceLock::new();
        self.stamp = next_stamp();
    }

    /// Names this pool as it is now: any `&mut` access (an alloc, a free,
    /// a `get_mut`, a reset or a resync) takes a new one, and no other
    /// pool ever has it. A reader that keeps something built from the
    /// pool's slots keeps the stamp with it, and builds again when they
    /// differ.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// An empty pool of `capacity` slots whose first salt is
    /// `name | 0x8000`. A seed of `0xffff` is moved to `0x8000`: the
    /// next salt would wrap to 0, which marks a free slot.
    pub fn new(capacity: u32, name: u16) -> Self {
        Self {
            capacity,
            slots: Vec::new(),
            free_scan_start: 0,
            next_salt: seed_salt(name),
            active: 0,
            valid: true,
            hash: std::sync::OnceLock::new(),
            stamp: next_stamp(),
            dirty: std::sync::Mutex::new(Vec::new()),
            source: None,
        }
    }

    /// The record of the live slot `i`, read from the source the first time.
    fn value(&self, i: usize) -> &T {
        self.slots[i].value.get_or_init(|| match &self.source {
            Some(src) => src.load(i as u16),
            None => panic!("pool: live slot {i} holds no record and the pool has no source"),
        })
    }

    /// As [`Self::value`], mutably.
    fn value_mut(&mut self, i: usize) -> &mut T {
        self.value(i);
        self.slots[i].value.get_mut().expect("loaded above")
    }

    fn mark(&self, index: usize) {
        let mut bits = self.dirty.lock().unwrap();
        let word = index >> 6;
        if bits.len() <= word {
            bits.resize(word + 1, 0);
        }
        bits[word] |= 1 << (index & 63);
    }

    /// Whether any slot changed since the last [`Pool::clear_dirty`].
    pub fn is_dirty(&self) -> bool {
        self.dirty.lock().unwrap().iter().any(|w| *w != 0)
    }

    /// The slot indices changed since the last [`Pool::clear_dirty`], in
    /// order: an alloc, a free (the slot's salt and bit clear in the
    /// guest) or a `&mut` borrow of a record marks its slot. A scatter
    /// writes these and nothing else.
    pub fn dirty_slots(&self) -> Vec<u16> {
        let bits = self.dirty.lock().unwrap();
        let mut out = Vec::new();
        for (w, word) in bits.iter().enumerate() {
            for b in 0..64 {
                if word >> b & 1 != 0 {
                    out.push((w * 64 + b) as u16);
                }
            }
        }
        out
    }

    /// The pool and the guest agree: after a scatter, or after an import.
    pub fn clear_dirty(&self) {
        self.dirty.lock().unwrap().clear();
    }

    /// Every slot below the high water counts as changed, for a pool whose
    /// guest copy is not known to agree (a restore).
    pub fn mark_all_dirty(&self) {
        let high = self.slots.len();
        if high == 0 {
            return;
        }
        // A frame copy can span thousands of slots. Mark the prefix under
        // one lock, retaining any pending frees above the new high water.
        let mut bits = self.dirty.lock().unwrap();
        let words = high.div_ceil(64);
        if bits.len() < words {
            bits.resize(words, 0);
        }
        bits[..high / 64].fill(u64::MAX);
        if high % 64 != 0 {
            bits[high / 64] |= (1u64 << (high % 64)) - 1;
        }
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }
    pub fn len(&self) -> u32 {
        self.active
    }
    pub fn is_empty(&self) -> bool {
        self.active == 0
    }
    /// One past the highest live slot.
    pub fn high_water(&self) -> u32 {
        self.slots.len() as u32
    }

    /// Take a slot as `datum_new` does. `None` when the pool is full.
    pub fn alloc(&mut self, value: T) -> Option<Handle> {
        self.touched();
        let high = self.slots.len() as u32;
        let mut i = self.free_scan_start;
        let slot = loop {
            if i >= high {
                if high >= self.capacity {
                    return None;
                }
                break high;
            }
            if self.slots[i as usize].salt == 0 {
                break i;
            }
            i += 1;
        };
        let salt = self.next_salt;
        self.next_salt = salt.wrapping_add(1);
        if self.next_salt == SALT_END {
            self.next_salt = SALT_FLOOR;
        }
        if slot == high {
            self.slots.push(Slot::new(salt, Some(value)));
        } else {
            self.slots[slot as usize] = Slot::new(salt, Some(value));
        }
        self.active += 1;
        self.free_scan_start = slot + 1;
        self.mark(slot as usize);
        Some(Handle::new(salt, slot as u16))
    }

    /// `data_delete_all` (`0x16b7a0`): every slot free, the scan start and
    /// the live count zero, the high water back to zero, and the next salt
    /// seeded again from the pool's `name` (so salts repeat across clears
    /// of one array). The capacity and the valid byte stay. Every slot that
    /// was below the high water is marked dirty, as a `free` of each would.
    pub fn reset(&mut self, name: u16) {
        self.touched();
        self.mark_all_dirty();
        self.slots.clear();
        self.free_scan_start = 0;
        self.active = 0;
        self.next_salt = seed_salt(name);
    }

    /// The datum header's valid byte (`+0x29`).
    pub fn is_valid(&self) -> bool {
        self.valid
    }

    /// Sets the valid byte. It is neither state nor hashed, so no dirty bit
    /// and no hash change.
    pub fn set_valid(&mut self, valid: bool) {
        self.valid = valid;
    }

    /// Free a slot as `datum_delete` does, but refusing a handle whose salt
    /// does not match (retail frees whatever is in the slot).
    pub fn free(&mut self, h: Handle) -> Result<T, StaleHandle> {
        self.live(h).ok_or(StaleHandle(h))?;
        self.touched();
        let i = u32::from(h.index());
        self.mark(i as usize);
        self.value(i as usize);
        let slot = &mut self.slots[i as usize];
        slot.salt = 0;
        let value = slot.value.take().ok_or(StaleHandle(h))?;
        self.free_scan_start = self.free_scan_start.min(i);
        while self.slots.last().is_some_and(|s| s.salt == 0) {
            self.slots.pop();
        }
        self.active -= 1;
        Ok(value)
    }

    fn live(&self, h: Handle) -> Option<usize> {
        let i = usize::from(h.index());
        let s = self.slots.get(i)?;
        (s.salt != 0 && s.salt == h.salt()).then_some(i)
    }

    /// The live record `h` names; a pool made [`in place`](Self::in_place) reads it from its
    /// source the first time.
    pub fn get(&self, h: Handle) -> Option<&T> {
        Some(self.value(self.live(h)?))
    }

    /// Borrowing mutably clears the cached section hash.
    pub fn get_mut(&mut self, h: Handle) -> Option<&mut T> {
        let i = self.live(h)?;
        self.touched();
        self.mark(i);
        Some(self.value_mut(i))
    }

    /// The live record `h` names if the pool holds it, without reading the source: what a
    /// scatter writes (a slot never loaded is the source's already).
    pub fn get_loaded(&self, h: Handle) -> Option<&T> {
        self.slots[self.live(h)?].value.get()
    }

    /// The record in slot `index` as the source holds it now, live or free and whatever the
    /// high water: what retail's unchecked datum read finds at `data + index * size`. `None` for
    /// a pool without a source.
    pub fn load_slot(&self, index: u16) -> Option<T> {
        self.source.as_ref().map(|s| s.load(index))
    }

    /// The live slots whose records the pool holds.
    pub fn loaded_count(&self) -> usize {
        self.slots.iter().filter(|s| s.salt != 0 && s.value.get().is_some()).count()
    }

    /// The handle of a live slot by index, for walks that hold an absolute
    /// index.
    pub fn handle_at(&self, index: u16) -> Option<Handle> {
        let s = self.slots.get(usize::from(index))?;
        (s.salt != 0).then(|| Handle::new(s.salt, index))
    }

    /// Live records in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (Handle, &T)> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.salt != 0)
            .map(|(i, s)| (Handle::new(s.salt, i as u16), self.value(i)))
    }

    /// The salt the next `alloc` takes (the header's `next_salt`).
    pub fn next_salt(&self) -> u16 {
        self.next_salt
    }

    /// Where `alloc` starts its scan (the header's `free_scan_start`).
    pub fn free_scan_start(&self) -> u32 {
        self.free_scan_start
    }

    /// A pool in the state `parts` describes: the slots below the high
    /// water as `(salt, record)`, a free slot being `(0, None)`. For a
    /// pool read out of retail's datum array, whose allocation state
    /// (`next_salt`, `free_scan_start`) is part of the truth.
    pub fn from_parts(
        capacity: u32,
        next_salt: u16,
        free_scan_start: u32,
        parts: Vec<(u16, Option<T>)>,
    ) -> Result<Self, &'static str> {
        if next_salt < SALT_FLOOR || next_salt == SALT_END {
            return Err("next salt out of range");
        }
        if parts.len() as u32 > capacity || free_scan_start as usize > parts.len() {
            return Err("counts exceed the pool");
        }
        if parts.iter().any(|(salt, v)| (*salt == 0) != v.is_none()) {
            return Err("a slot's salt and record disagree");
        }
        if parts.last().is_some_and(|(salt, _)| *salt == 0) {
            return Err("high water sits on a free slot");
        }
        if parts[..free_scan_start as usize].iter().any(|(salt, _)| *salt == 0) {
            return Err("free slot below the scan start");
        }
        let active = parts.iter().filter(|(salt, _)| *salt != 0).count() as u32;
        Ok(Self {
            capacity,
            slots: parts.into_iter().map(|(salt, value)| Slot::new(salt, value)).collect(),
            free_scan_start,
            next_salt,
            active,
            valid: true,
            hash: std::sync::OnceLock::new(),
            stamp: next_stamp(),
            dirty: std::sync::Mutex::new(Vec::new()),
            source: None,
        })
    }

    /// A pool over records that stay where `source` holds them (retail's array in guest memory):
    /// `salts` are the slots below the high water, 0 for a free one. No record is read here; a
    /// live slot's record is loaded the first time it is touched, and a slot never touched is
    /// never read. The same checks as [`Self::from_parts`].
    pub fn in_place(
        capacity: u32,
        next_salt: u16,
        free_scan_start: u32,
        salts: Vec<u16>,
        source: std::sync::Arc<dyn Source<T>>,
    ) -> Result<Self, &'static str> {
        if next_salt < SALT_FLOOR || next_salt == SALT_END {
            return Err("next salt out of range");
        }
        if salts.len() as u32 > capacity || free_scan_start as usize > salts.len() {
            return Err("counts exceed the pool");
        }
        if salts.last().is_some_and(|salt| *salt == 0) {
            return Err("high water sits on a free slot");
        }
        if salts[..free_scan_start as usize].contains(&0) {
            return Err("free slot below the scan start");
        }
        let active = salts.iter().filter(|salt| **salt != 0).count() as u32;
        Ok(Self {
            capacity,
            slots: salts.into_iter().map(|salt| Slot::new(salt, None)).collect(),
            free_scan_start,
            next_salt,
            active,
            valid: true,
            hash: std::sync::OnceLock::new(),
            stamp: next_stamp(),
            dirty: std::sync::Mutex::new(Vec::new()),
            source: Some(source),
        })
    }

    /// Moves into this pool, made [`in place`](Self::in_place) from the source again, the records
    /// `held` (the same array read before) had loaded for the slots `keep` vouches for: a live
    /// slot here whose salt is `held`'s and whose record `keep` says the source still holds as
    /// `held` loaded it (docs/engine/sim-ai/ai-boundary.md, "Two copies, one state"). The other
    /// slots load from the source when first touched, as before. Marks nothing changed. The
    /// records kept.
    pub fn keep_loaded(&mut self, held: &mut Self, keep: impl Fn(u16) -> bool) -> usize {
        let mut kept = 0;
        for (i, (now, was)) in self.slots.iter_mut().zip(held.slots.iter_mut()).enumerate() {
            if now.salt == 0 || now.salt != was.salt || now.value.get().is_some() || was.value.get().is_none() {
                continue;
            }
            if keep(i as u16) {
                now.value = std::mem::take(&mut was.value);
                kept += 1;
            }
        }
        if kept != 0 {
            held.touched();
        }
        kept
    }

    /// Put slot `index` as the guest's array holds it, for a pool read again
    /// in place (`ObjectTable::resync_in_place`): `salt` 0 frees it, any
    /// other salt makes it live with `value`. Slots below `index` that the
    /// pool did not have come in free. Marks nothing changed: the guest is
    /// the source. [`Self::sync_state`] must follow, before any other use.
    pub fn sync_slot(&mut self, index: u16, salt: u16, value: Option<T>) {
        self.touched();
        let i = usize::from(index);
        while self.slots.len() <= i {
            self.slots.push(Slot::new(0, None));
        }
        self.slots[i] = Slot::new(salt, if salt == 0 { None } else { value });
    }

    /// The allocation state a resync read with its slots
    /// ([`Self::sync_slot`]): the high water, the next salt and the scan
    /// start, checked as [`Self::from_parts`] checks them. The live count
    /// is counted again. An `Err` leaves the pool to be replaced.
    pub fn sync_state(&mut self, high: u32, next_salt: u16, free_scan_start: u32) -> Result<(), &'static str> {
        self.touched();
        if next_salt < SALT_FLOOR || next_salt == SALT_END {
            return Err("next salt out of range");
        }
        if high > self.capacity || free_scan_start > high {
            return Err("counts exceed the pool");
        }
        if (self.slots.len() as u32) < high {
            return Err("a slot below the high water was not read");
        }
        self.slots.truncate(high as usize);
        if self.slots.last().is_some_and(|s| s.salt == 0) {
            return Err("high water sits on a free slot");
        }
        if self.slots[..free_scan_start as usize].iter().any(|s| s.salt == 0) {
            return Err("free slot below the scan start");
        }
        self.next_salt = next_salt;
        self.free_scan_start = free_scan_start;
        self.active = self.slots.iter().filter(|s| s.salt != 0).count() as u32;
        Ok(())
    }

    /// Live handles in slot order; collect to mutate while walking.
    pub fn handles(&self) -> Vec<Handle> {
        self.iter().map(|(h, _)| h).collect()
    }
}

impl<T: Clone> Pool<T> {
    /// An independent pool with the same canonical slots and allocation
    /// state. Like `decode`, a frame copy starts with fresh derived state
    /// and every slot below high water marked dirty.
    pub fn frame_copy(&self) -> Self {
        let slots = self
            .slots
            .iter()
            .enumerate()
            .map(|(i, slot)| Slot::new(slot.salt, (slot.salt != 0).then(|| self.value(i).clone())))
            .collect();
        let copy = Self {
            capacity: self.capacity,
            slots,
            free_scan_start: self.free_scan_start,
            next_salt: self.next_salt,
            active: self.active,
            valid: true,
            hash: std::sync::OnceLock::new(),
            stamp: next_stamp(),
            dirty: std::sync::Mutex::new(Vec::new()),
            source: None,
        };
        copy.mark_all_dirty();
        copy
    }
}

impl<T: Record> Pool<T> {
    /// Section version. One record layout per build, so a constant.
    pub fn version(&self) -> u16 {
        1
    }

    /// Header (`capacity, next_salt, free_scan_start, high_water,
    /// active`), then per slot below high water its salt and, when live,
    /// its record. Free slots keep their place: allocation order is state.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(self.capacity);
        w.u16(self.next_salt);
        w.u32(self.free_scan_start);
        w.u32(self.slots.len() as u32);
        w.u32(self.active);
        for (i, s) in self.slots.iter().enumerate() {
            w.u16(s.salt);
            if s.salt != 0 {
                self.value(i).write(&mut w);
            }
        }
        w.finish()
    }

    /// The fnv64 of `encode`, cached until the next `&mut` access.
    pub fn section_hash(&self) -> u64 {
        *self.hash.get_or_init(|| Fnv64::of(&self.encode()))
    }

    pub fn decode(kind: u16, capacity: u32, name: u16, version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        let bad = |what| RestoreError::Corrupt { kind, what };
        let fresh = Self::new(capacity, name);
        if version != fresh.version() {
            return Err(RestoreError::SectionVersion { kind, version });
        }
        let mut r = Reader::new(body);
        if r.u32()? != capacity {
            return Err(bad("capacity differs from this build"));
        }
        let next_salt = r.u16()?;
        let free_scan_start = r.u32()?;
        let high = r.u32()?;
        let active = r.u32()?;
        if next_salt < SALT_FLOOR || next_salt == SALT_END {
            return Err(bad("next salt out of range"));
        }
        if high > capacity || free_scan_start > high || active > high {
            return Err(bad("counts exceed the pool"));
        }
        let mut slots = Vec::with_capacity(high as usize);
        let mut live = 0;
        for _ in 0..high {
            let salt = r.u16()?;
            let value = if salt == 0 {
                None
            } else {
                live += 1;
                Some(T::read(&mut r)?)
            };
            slots.push(Slot::new(salt, value));
        }
        if live != active {
            return Err(bad("active count disagrees with live slots"));
        }
        if slots.last().is_some_and(|s| s.salt == 0) {
            return Err(bad("high water sits on a free slot"));
        }
        if slots[..free_scan_start as usize].iter().any(|s| s.salt == 0) {
            return Err(bad("free slot below the scan start"));
        }
        r.end(kind)?;
        let pool = Self {
            capacity,
            slots,
            free_scan_start,
            next_salt,
            active,
            valid: true,
            hash: std::sync::OnceLock::new(),
            stamp: next_stamp(),
            dirty: std::sync::Mutex::new(Vec::new()),
            source: None,
        };
        pool.mark_all_dirty();
        Ok(pool)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct V(u32);

    impl Record for V {
        fn write(&self, w: &mut Writer) {
            w.u32(self.0);
        }
        fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
            Ok(V(r.u32()?))
        }
    }

    /// Slot `i` holds `i * 10`; every load is counted.
    struct Counted(AtomicUsize);

    impl Source<V> for Counted {
        fn load(&self, index: u16) -> V {
            self.0.fetch_add(1, Ordering::Relaxed);
            V(u32::from(index) * 10)
        }
    }

    fn lazy() -> (Pool<V>, Arc<Counted>) {
        let src = Arc::new(Counted(AtomicUsize::new(0)));
        let pool = Pool::in_place(8, 0x8001, 1, vec![0x8000, 0, 0x8002], src.clone()).expect("a pool");
        (pool, src)
    }

    fn loads(src: &Counted) -> usize {
        src.0.load(Ordering::Relaxed)
    }

    #[test]
    fn an_in_place_pool_reads_a_slot_once_and_only_when_touched() {
        let (mut pool, src) = lazy();
        assert_eq!((pool.len(), pool.high_water(), pool.loaded_count()), (2, 3, 0));
        let h = pool.handle_at(2).expect("slot 2 is live");
        assert_eq!(pool.get(h), Some(&V(20)));
        assert_eq!(pool.get(h), Some(&V(20)));
        assert_eq!(loads(&src), 1);
        assert_eq!(pool.get_loaded(pool.handle_at(0).unwrap()), None, "slot 0 was never touched");
        pool.get_mut(h).unwrap().0 = 7;
        assert_eq!(pool.dirty_slots(), vec![2]);
        assert_eq!(pool.get_loaded(h), Some(&V(7)));
        assert_eq!(loads(&src), 1);
    }

    #[test]
    fn an_in_place_pool_allocates_and_frees_as_a_held_one() {
        let (mut pool, src) = lazy();
        let h = pool.alloc(V(5)).expect("room");
        assert_eq!(h.index(), 1);
        assert_eq!(pool.get(h), Some(&V(5)));
        assert_eq!(loads(&src), 0, "an allocated slot is the pool's own");
        let last = pool.handle_at(2).unwrap();
        assert_eq!(pool.free(last), Ok(V(20)), "a free hands back the record, read in");
        assert_eq!(pool.high_water(), 2);
        let all: Vec<u32> = pool.iter().map(|(_, v)| v.0).collect();
        assert_eq!(all, vec![0, 5]);
    }

    #[test]
    fn an_in_place_pool_encodes_as_the_held_pool_of_the_same_records() {
        let (lazy, _) = lazy();
        let held = Pool::from_parts(8, 0x8001, 1, vec![(0x8000, Some(V(0))), (0, None), (0x8002, Some(V(20)))]).unwrap();
        assert_eq!(lazy.encode(), held.encode());
    }

    /// The same array read again keeps the records the old pool loaded where `keep` vouches for
    /// them and the salt is the same: a slot with another salt, one `keep` refuses and one never
    /// loaded load from the source when touched; nothing is marked changed.
    #[test]
    fn keep_loaded_moves_the_vouched_records_alone() {
        let src = Arc::new(Counted(AtomicUsize::new(0)));
        let mut held = Pool::in_place(8, 0x8004, 0, vec![0x8000, 0x8001, 0x8002, 0x8003], src.clone()).expect("a pool");
        for slot in 0..3 {
            let h = held.handle_at(slot).unwrap();
            held.get(h).unwrap();
        }
        // Slot 0's record was changed by the Rust side and scattered: the held copy is what stays.
        held.get_mut(held.handle_at(0).unwrap()).unwrap().0 = 99;
        held.clear_dirty();
        assert_eq!(loads(&src), 3);
        // Read again: slot 1 got another salt, slot 2 is refused, slot 3 was never loaded.
        let mut now = Pool::in_place(8, 0x8005, 0, vec![0x8000, 0x8004, 0x8002, 0x8003], src.clone()).expect("a pool");
        assert_eq!(now.keep_loaded(&mut held, |slot| slot != 2), 1);
        assert!(!now.is_dirty());
        assert_eq!(now.get(now.handle_at(0).unwrap()), Some(&V(99)), "kept, not loaded again");
        assert_eq!(loads(&src), 3);
        assert_eq!(now.get_loaded(now.handle_at(1).unwrap()), None);
        assert_eq!(now.get_loaded(now.handle_at(2).unwrap()), None);
        assert_eq!(now.get(now.handle_at(2).unwrap()), Some(&V(20)));
        assert_eq!(now.get(now.handle_at(3).unwrap()), Some(&V(30)));
        assert_eq!(loads(&src), 5);
    }

    #[test]
    fn an_in_place_pool_checks_its_salts_as_from_parts_does() {
        let src: Arc<dyn Source<V>> = Arc::new(Counted(AtomicUsize::new(0)));
        assert!(Pool::in_place(8, 0x8001, 0, vec![0x8000, 0], src.clone()).is_err());
        assert!(Pool::in_place(8, 0x8001, 2, vec![0x8000, 0, 0x8001], src.clone()).is_err());
        assert!(Pool::in_place(2, 0x8001, 0, vec![0x8000; 3], src).is_err());
    }

    #[test]
    fn marking_all_dirty_covers_the_prefix_and_keeps_pending_frees_above_it() {
        for high in [0u16, 1, 63, 64, 65, 127, 128, 129, 2048] {
            // Two pending frees with gaps: one close to the high water, one
            // two words or more past it.
            let (near, far) = (high + 2, high + 130);
            let mut pool = Pool::new(u32::from(far) + 1, 1);
            for i in 0..=far {
                pool.alloc(V(u32::from(i))).unwrap();
            }
            for i in (high..far).filter(|&i| i != near) {
                pool.free(pool.handle_at(i).unwrap()).unwrap();
            }
            pool.clear_dirty();
            pool.free(pool.handle_at(near).unwrap()).unwrap();
            pool.free(pool.handle_at(far).unwrap()).unwrap();
            assert_eq!(pool.high_water(), u32::from(high));
            assert_eq!(pool.dirty_slots(), [near, far]);

            assert_eq!(pool.frame_copy().dirty_slots(), (0..high).collect::<Vec<_>>());
            assert_eq!(pool.dirty_slots(), [near, far]);

            let marked: Vec<u16> = (0..high).chain([near, far]).collect();
            pool.mark_all_dirty();
            assert_eq!(pool.dirty_slots(), marked);
            pool.reset(1);
            assert_eq!(pool.dirty_slots(), marked);
        }
    }

    #[test]
    fn frame_copy_preserves_slots_and_starts_independent_and_dirty() {
        let mut original =
            Pool::from_parts(4, 0x8003, 1, vec![(0x8000, Some(V(10))), (0, None), (0x8002, Some(V(30)))])
                .unwrap();
        original.clear_dirty();
        original.set_valid(false);
        let original_stamp = original.stamp();

        let mut copy = original.frame_copy();
        assert_eq!(copy.encode(), original.encode());
        assert_eq!(copy.dirty_slots(), vec![0, 1, 2]);
        assert!(copy.is_valid(), "decode starts with a valid pool");
        assert_ne!(copy.stamp(), original_stamp);
        assert_eq!(copy.handle_at(1), None);
        assert_eq!(copy.handle_at(2).unwrap().raw(), 0x8002_0002);
        assert_eq!(copy.alloc(V(40)).unwrap().raw(), original.alloc(V(40)).unwrap().raw());

        copy.get_mut(Handle::new(0x8000, 0)).unwrap().0 = 99;
        assert_eq!(original.get(Handle::new(0x8000, 0)), Some(&V(10)));
    }
}
