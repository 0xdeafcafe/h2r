//! The effects datum array as a Rust pool, and the world's effects store
//! (docs/rewrites/sim-world/sim-world.md "Store slots"; docs/rewrites/sim-effects/effects-parts.md).
//! The global `[4ea93c]` points at retail's array of `0x190`-byte
//! elements; [`EffectTable`] holds the same elements as [`Effect`] records,
//! [`EffectTable::scatter`] writes them back for the guest functions that
//! remain (the effect update and the callees of the effect walk), and
//! [`EffectTable::import`] reads them in. The walk (`crate::rows`) reads and
//! writes the pool; nothing else holds the effects.

use std::any::Any;
use std::sync::{Arc, Mutex, MutexGuard};

use guest_layout::{DatumArray, Fault, Mem, MemMut, Off, RecordImage};
use sim_world::{Fnv64, Handle, Pool, Record, RestoreError, StaleHandle, Store, Writer, kind};

/// Slots in retail's effects array.
pub const EFFECT_CAPACITY: u32 = 0x100;
/// Bytes per element.
pub const STRIDE: u32 = 0x190;
/// The section kind this table is saved under.
pub const KIND: u16 = kind::EFFECTS;
/// The effects array's pointer.
pub const ARRAY: u32 = 0x004e_a93c;
/// The attachments array's pointer (`[4ed28c]`): 24-byte records whose
/// byte `+4` bit 1 an effect's delete sets.
pub const ATTACHMENTS: u32 = 0x004e_d28c;
/// The attachment record's size, and the bit its byte `+4` gains.
pub const ATTACHMENT_SIZE: u32 = 24;
pub const ATTACHMENT_RELEASED: u8 = 2;
/// "No handle", "no object".
pub const NONE: u32 = u32::MAX;

/// Bits of an effect's flags word `+2`.
pub mod flag {
    /// Either keeps a newly culled effect from asking `177610`; either also
    /// makes the effect follow its object's function values.
    pub const KEEP_A: u16 = 1 << 1;
    pub const KEEP_B: u16 = 1 << 9;
    /// Set while the effect is seen (the cull keeps it equal to its answer).
    pub const SEEN: u16 = 1 << 3;
    /// Stopped (`177310`).
    pub const STOPPED: u16 = 1 << 2;
    /// Ending (`177610` has been asked).
    pub const ENDING: u16 = 1 << 4;
    /// With a lifetime of -1 the walk deletes the effect.
    pub const RETIRES: u16 = 1 << 6;
}

guest_layout::record! {
    /// One effect element, `0x190` bytes with the salt word (`+0`) left to
    /// the pool: bytes `0..2` are zero here and not saved. The named fields
    /// are the ones the walk and its three callees read and write; the rest
    /// is the untyped remainder `sim-bridge/untyped-bytes.toml` bounds,
    /// which the effect update (`engine::sim_effects::events`) still reads
    /// and writes by offset in the guest's copy.
    pub struct Effect: 0x190, storage = bytes, salt_bytes = 2 {
        /// [`flag`] bits.
        flags @ 0x02: u16,
        /// The effect definition's tag datum (its index selects the tag).
        definition @ 0x04: u32,
        /// The attachment record's handle, -1 for none.
        attachment @ 0x08: u32,
        /// The object function indices of the two values.
        function_a @ 0x10: u32,
        function_b @ 0x14: u32,
        /// The change-colour function, 0 for none.
        colour_function @ 0x18: u16,
        /// The structure location the effect sits in, from its object:
        /// `+1c` the first word, `+20` the cluster, `+22` the second.
        location @ 0x1c: u32,
        cluster @ 0x20: u16,
        marker @ 0x22: u16,
        colour @ 0x24: [f32; 3],
        /// The object's velocity the effect is carried by.
        offset @ 0x30: [f32; 3],
        /// The object the effect follows, -1 for none.
        object @ 0x48: u32,
        /// The two function values.
        value_a @ 0x6c: u32,
        value_b @ 0x70: u32,
        /// -1 for no lifetime.
        lifetime @ 0xfc: u32,
        /// The head of the effect's second system list (the particle
        /// systems of `[510c74]`, chained by each system's `+3c`; `+fc`
        /// heads the event list, chained by `+38`), -1 for none.
        systems @ 0x100: u32,
        /// The object's render-state record's two words.
        light_a @ 0x104: u32,
        light_b @ 0x108: u32,
    }
}

impl Effect {
    /// The effect's location chain heads: `LOCATION_SLOTS` words from
    /// `+7c` up to the event list head `+fc`, each a handle into the effect
    /// locations' array (`[4ea938]`) or -1.
    pub const LOCATION_HEADS: usize = 0x7c;
    pub const LOCATION_SLOTS: usize = 32;

    /// Chain head number `slot`. A slot past the block panics by name: the
    /// words after it are other fields, which retail would read as heads
    /// from a definition that names more chains than the effect holds.
    pub fn location_head(&self, slot: usize) -> u32 {
        let at = Self::location_head_at(slot);
        u32::from_le_bytes(self.bytes[at..at + 4].try_into().expect("four bytes"))
    }

    pub fn set_location_head(&mut self, slot: usize, v: u32) {
        let at = Self::location_head_at(slot);
        self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// The untyped remainder, by byte offset, for the event clock's fields
    /// (`+5c` the event, `+5e` the previous one, `+60` the time, `+64` the
    /// duration) that the typed kernels read and write. An offset past the
    /// element panics.
    pub fn raw_u16(&self, at: usize) -> u16 {
        u16::from_le_bytes(self.bytes[at..at + 2].try_into().expect("two bytes"))
    }

    pub fn set_raw_u16(&mut self, at: usize, v: u16) {
        self.bytes[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    pub fn raw_u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.bytes[at..at + 4].try_into().expect("four bytes"))
    }

    pub fn set_raw_u32(&mut self, at: usize, v: u32) {
        self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn location_head_at(slot: usize) -> usize {
        assert!(slot < Self::LOCATION_SLOTS, "effects: location chain {slot} is past the effect's {} heads", Self::LOCATION_SLOTS);
        Self::LOCATION_HEADS + slot * 4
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

/// The effects pool.
pub struct EffectTable {
    pool: Pool<Effect>,
    name: u16,
    /// The guest array's header and data addresses, which the callees'
    /// registers hold; 0 until an import reads them.
    header: u32,
    data: u32,
    /// Attachment records whose released bit the next scatter sets: a
    /// delete's `detach`, which the guest's record keeps outside the
    /// pool. Derived, never saved.
    released: Mutex<Vec<u32>>,
    /// The elements freed since the last scatter, as they stood when
    /// freed: `datum_delete` clears only the salt word, so the body stays
    /// in the guest's array. Derived, never saved.
    graves: Mutex<Vec<(u16, Vec<u8>)>>,
    /// The buffers [`EffectTable::resync_in_place`] reads the guest's
    /// array into, kept between reads. Not state.
    bufs: ReadBufs,
}

/// [`EffectTable::resync_in_place`]'s buffers.
#[derive(Default)]
struct ReadBufs {
    elements: Vec<u8>,
    words: Vec<u8>,
}

impl Default for EffectTable {
    fn default() -> Self {
        Self::new(EFFECT_CAPACITY, 0)
    }
}

impl EffectTable {
    pub const VERSION: u16 = 1;

    /// An empty table of `capacity` slots whose first salt is
    /// `name | 0x8000`. A table read from the guest takes `name` from the
    /// array header's name string (the first two bytes, as
    /// `data_initialize` ORs them into `next_salt`).
    pub fn new(capacity: u32, name: u16) -> Self {
        Self {
            pool: Pool::new(capacity, name),
            name,
            header: 0,
            data: 0,
            released: Mutex::new(Vec::new()),
            graves: Mutex::new(Vec::new()),
            bufs: ReadBufs::default(),
        }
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
    /// Whether a slot changed since the table last agreed with the guest
    /// ([`sim_world::Pool::dirty_slots`]).
    pub fn is_dirty(&self) -> bool {
        self.pool.is_dirty()
    }
    /// The slots changed since the table last agreed with the guest.
    pub fn dirty_slots(&self) -> Vec<u16> {
        self.pool.dirty_slots()
    }
    /// The table and the guest agree: after a scatter.
    pub fn clear_dirty(&self) {
        self.pool.clear_dirty()
    }
    pub fn high_water(&self) -> u32 {
        self.pool.high_water()
    }
    pub fn free_scan_start(&self) -> u32 {
        self.pool.free_scan_start()
    }
    pub fn next_salt(&self) -> u16 {
        self.pool.next_salt()
    }
    /// The guest array header's address (`[4ea93c]` at the last import).
    pub fn header_addr(&self) -> u32 {
        self.header
    }
    /// Slot `slot`'s element in the guest's array, as the last import saw
    /// it laid out.
    pub fn datum_addr(&self, slot: u32) -> u32 {
        self.data.wrapping_add(slot.wrapping_mul(STRIDE))
    }

    /// `datum_new`.
    pub fn alloc(&mut self, record: Effect) -> Option<Handle> {
        self.pool.alloc(record)
    }
    /// `datum_delete` (`16ba40`).
    pub fn delete(&mut self, h: Handle) -> Result<Effect, StaleHandle> {
        let record = self.pool.free(h)?;
        let mut graves = self.graves.lock().unwrap_or_else(|e| e.into_inner());
        graves.retain(|(slot, _)| *slot != h.index());
        graves.push((h.index(), record.bytes.to_vec()));
        Ok(record)
    }
    pub fn get(&self, h: Handle) -> Option<&Effect> {
        self.pool.get(h)
    }
    pub fn get_mut(&mut self, h: Handle) -> Option<&mut Effect> {
        self.pool.get_mut(h)
    }
    pub fn handle_at(&self, slot: u16) -> Option<Handle> {
        self.pool.handle_at(slot)
    }
    pub fn iter(&self) -> impl Iterator<Item = (Handle, &Effect)> {
        self.pool.iter()
    }

    /// The first live effect at or after slot `from` (`16bc00` and the
    /// walk's inline bitmap scan), reading the high water as it stands.
    pub fn next_live(&self, from: u32) -> Option<Handle> {
        (from..self.high_water()).find_map(|slot| self.handle_at(slot as u16))
    }

    /// An effect's delete releases its attachment: the effect's `+8` goes
    /// to -1 and the attachment record's released bit is set at the next
    /// scatter. Panics when `slot` is not live.
    pub fn detach(&mut self, slot: u16, attachment: u32) {
        let Some(h) = self.handle_at(slot) else {
            panic!("effects: detach of slot {slot}, which is not live");
        };
        self.get_mut(h).expect("a live handle").set_attachment(NONE);
        self.released.lock().unwrap_or_else(|e| e.into_inner()).push(attachment);
    }

    pub fn encode(&self) -> Vec<u8> {
        self.pool.encode()
    }
    pub fn section_hash(&self) -> u64 {
        self.pool.section_hash()
    }
    pub fn record_hash(r: &Effect) -> u64 {
        let mut w = Writer::new();
        r.write(&mut w);
        Fnv64::of(&w.finish())
    }
    pub fn decode(&self, version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        Ok(Self {
            pool: Pool::decode(KIND, self.pool.capacity(), self.name, version, body)?,
            name: self.name,
            header: self.header,
            data: self.data,
            released: Mutex::new(Vec::new()),
            graves: Mutex::new(Vec::new()),
            bufs: ReadBufs::default(),
        })
    }

    /// The table the guest's effects array holds now, with its allocation
    /// state. `None` while no map is loaded.
    pub fn import<M: Mem + ?Sized>(m: &M) -> Result<Option<Self>, ImportError> {
        let Some(addr) = pointer(m)? else {
            return Ok(None);
        };
        // The header in one read and each element in one read when the memory allows it, else
        // the reads one field at a time, in this order (`guest_layout::Span`,
        // `guest_layout::datum_array::each_slot`).
        let head = guest_layout::Span::<M, { DatumArray::SIZE as usize }>::read(m, addr);
        let capacity = head.get(DatumArray::MAXIMUM_COUNT)?.max(0) as u32;
        let high = head.get(DatumArray::HIGH_WATER)?.max(0) as u32;
        let scan = head.get(Off::<i32>::new(0x34))?.max(0) as u32;
        let next_salt = head.get(Off::<u16>::new(0x40))?;
        let name = head.get(Off::<u16>::new(0))?;
        let (data, bitmap) = (head.get(DatumArray::DATA)?, head.get(DatumArray::BITMAP)?);
        if head.get(DatumArray::ELEMENT_SIZE)? as u32 != STRIDE {
            return Err(ImportError::Corrupt("element size is not an effect's"));
        }
        let mut parts = Vec::with_capacity(high as usize);
        guest_layout::datum_array::each_slot::<M, { STRIDE as usize }>(m, data, bitmap, high, |_, salt, element| {
            parts.push(match element {
                Some(bytes) => (salt, Some(Effect::from_retail(bytes))),
                None => (0, None),
            });
        })?;
        let pool = Pool::from_parts(capacity, next_salt, scan, parts).map_err(ImportError::Corrupt)?;
        Ok(Some(Self {
            pool,
            name,
            header: addr,
            data,
            released: Mutex::new(Vec::new()),
            graves: Mutex::new(Vec::new()),
            bufs: ReadBufs::default(),
        }))
    }

    /// [`Self::import`] done in place, for a table read at an earlier time:
    /// the array header in one read and the elements and the bitmap in two
    /// bulk reads, into buffers the table keeps. An element the table holds
    /// with the guest's salt is compared where it lies and copied over only
    /// when it differs; a slot the guest made, freed or gave another salt is
    /// put as the guest has it (`Pool::sync_slot`), and the allocation state
    /// is the guest's (`Pool::sync_state`). The result is a whole import's
    /// (`resync_in_place_equals_import`). `false` when a whole import is
    /// due: no array, another array (header, data address, name, capacity or
    /// stride), or one that is not well formed; the table is then in an
    /// unspecified state, to be replaced. Leaves the table clean and the
    /// released attachments forgotten, as an import does.
    pub fn resync_in_place<M: Mem + ?Sized>(&mut self, m: &M) -> Result<bool, Fault> {
        let Some(addr) = pointer(m)? else {
            return Ok(false);
        };
        let head = guest_layout::Span::<M, { DatumArray::SIZE as usize }>::read(m, addr);
        let capacity = head.get(DatumArray::MAXIMUM_COUNT)?.max(0) as u32;
        let high = head.get(DatumArray::HIGH_WATER)?.max(0) as u32;
        let scan = head.get(Off::<i32>::new(0x34))?.max(0) as u32;
        let next_salt = head.get(Off::<u16>::new(0x40))?;
        let name = head.get(Off::<u16>::new(0))?;
        let (data, bitmap) = (head.get(DatumArray::DATA)?, head.get(DatumArray::BITMAP)?);
        if addr != self.header
            || data != self.data
            || name != self.name
            || capacity != self.capacity()
            || head.get(DatumArray::ELEMENT_SIZE)? as u32 != STRIDE
            || high > capacity
        {
            return Ok(false);
        }
        let mut bufs = std::mem::take(&mut self.bufs);
        let read = self.read_slots(m, &mut bufs, data, bitmap, high);
        self.bufs = bufs;
        read?;
        if self.pool.sync_state(high, next_salt, scan).is_err() {
            return Ok(false);
        }
        self.released.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.graves.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.pool.clear_dirty();
        Ok(true)
    }

    /// The slots of [`Self::resync_in_place`]: slot `n` is live when its
    /// salt is not 0 and its bitmap bit is set, as `each_slot` reads it.
    fn read_slots<M: Mem + ?Sized>(&mut self, m: &M, bufs: &mut ReadBufs, data: u32, bitmap: u32, high: u32) -> Result<(), Fault> {
        bufs.elements.resize((high * STRIDE) as usize, 0);
        bufs.words.resize((high.div_ceil(32) * 4) as usize, 0);
        if high > 0 {
            m.read_bytes(data, &mut bufs.elements)?;
            m.read_bytes(bitmap, &mut bufs.words)?;
        }
        for slot in 0..high {
            let element = &bufs.elements[(slot * STRIDE) as usize..][..STRIDE as usize];
            let salt = u16::from_le_bytes([element[0], element[1]]);
            let word = u32::from_le_bytes(bufs.words[(slot >> 5) as usize * 4..][..4].try_into().unwrap());
            let live = salt != 0 && word & (1 << (slot & 31)) != 0;
            let held = self.pool.handle_at(slot as u16);
            if !live {
                if held.is_some() || slot >= self.pool.high_water() {
                    self.pool.sync_slot(slot as u16, 0, None);
                }
                continue;
            }
            match held.filter(|h| h.salt() == salt) {
                Some(h) => {
                    // The held element is the guest's with the salt word
                    // zero (`Effect::from_retail`): compared in place, and
                    // copied only where it differs.
                    let same = self.pool.get(h).is_some_and(|e| e.bytes[..2] == [0, 0] && e.bytes[2..] == element[2..]);
                    if !same {
                        let e = self.pool.get_mut(h).expect("a live handle");
                        e.bytes[..2].fill(0);
                        e.bytes[2..].copy_from_slice(&element[2..]);
                    }
                }
                None => self.pool.sync_slot(slot as u16, salt, Some(Effect::from_retail(element))),
            }
        }
        Ok(())
    }

    /// Write the pool to the guest's effects array: the allocation state,
    /// every element and bitmap word up to the larger of the old and new
    /// high water (a freed slot's salt and bit clear), then the released
    /// attachments' bits. The array's storage (`data`, `bitmap`,
    /// `maximum_count`) is the guest's and stays.
    pub fn scatter<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        let Some(addr) = pointer(&*m)? else {
            self.released.lock().unwrap_or_else(|e| e.into_inner()).clear();
            self.graves.lock().unwrap_or_else(|e| e.into_inner()).clear();
            return Ok(());
        };
        let array = DatumArray::at(addr);
        let (data, bitmap) = (array.data(&*m)?, array.bitmap(&*m)?);
        let span = (array.high_water(&*m)?.max(0) as u32).max(self.high_water());
        // A freed slot keeps its body (`datum_delete` clears the salt word only):
        // the guest's bytes, or the element as it stood when this table freed it.
        let mut elements = vec![0u8; (span * STRIDE) as usize];
        m.read_bytes(data, &mut elements)?;
        for slot in 0..span as usize {
            elements[slot * STRIDE as usize..][..2].fill(0);
        }
        for (slot, bytes) in self.graves.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            let at = usize::from(slot) * STRIDE as usize;
            if at + STRIDE as usize <= elements.len() {
                elements[at + 2..at + STRIDE as usize].copy_from_slice(&bytes[2..]);
            }
        }
        let mut words = vec![0u32; span.div_ceil(32) as usize];
        for (h, r) in self.pool.iter() {
            let at = (u32::from(h.index()) * STRIDE) as usize;
            elements[at..at + STRIDE as usize].copy_from_slice(&r.bytes);
            elements[at..at + 2].copy_from_slice(&h.salt().to_le_bytes());
            words[usize::from(h.index()) >> 5] |= 1 << (h.index() & 31);
        }
        m.write_bytes(data, &elements)?;
        m.write_bytes(bitmap, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>())?;
        let put = |m: &mut M, at: u32, v: &[u8]| m.write_bytes(addr.wrapping_add(at), v);
        put(m, 0x34, &(self.free_scan_start() as i32).to_le_bytes())?;
        put(m, 0x38, &(self.high_water() as i32).to_le_bytes())?;
        put(m, 0x3c, &(self.len() as i32).to_le_bytes())?;
        put(m, 0x40, &self.next_salt().to_le_bytes())?;
        let mut released = self.released.lock().unwrap_or_else(|e| e.into_inner());
        if !released.is_empty() {
            let records = Off::<u32>::new(0).read(&*m, ATTACHMENTS)?;
            let records = Off::<u32>::new(0x44).read(&*m, records)?;
            for &attachment in released.iter() {
                let at = records.wrapping_add((attachment & 0xffff) * ATTACHMENT_SIZE).wrapping_add(4);
                let byte = Off::<u8>::new(0).read(&*m, at)?;
                m.write_bytes(at, &[byte | ATTACHMENT_RELEASED])?;
            }
            released.clear();
        }
        Ok(())
    }
}

fn pointer<M: Mem + ?Sized>(m: &M) -> Result<Option<u32>, Fault> {
    let at = Off::<u32>::new(0).read(m, ARRAY)?;
    Ok((at != 0).then_some(at))
}

/// The shared effect table: the pool is the truth for the effects array
/// (`[4ea93c]`), and the world saves it in its effects section. The
/// process's table is the one its `World` holds (`World::held`).
pub type Shared = Arc<Mutex<EffectTable>>;

pub fn lock(t: &Mutex<EffectTable>) -> MutexGuard<'_, EffectTable> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// Read the guest's effects array into `effects`: the table the world holds
/// is the arena's live effects. No map loaded, or the global unreadable,
/// leaves an empty table. An array that disagrees with itself is a bug in
/// the writer that left it so.
///
/// The held table is read in place ([`EffectTable::resync_in_place`]) while
/// the guest's array is the one it read before; a debug build checks the
/// result against a whole import.
pub fn import(m: &(impl Mem + ?Sized), effects: &Mutex<EffectTable>) {
    {
        let mut held = lock(effects);
        if matches!(held.resync_in_place(m), Ok(true)) {
            if cfg!(debug_assertions) {
                let full = EffectTable::import(m).ok().flatten().expect("effects: the arena imports after an in-place read");
                assert!(held.encode() == full.encode(), "effects: an in-place read differs from a whole import");
            }
            return;
        }
    }
    let table = match EffectTable::import(m) {
        Ok(Some(t)) => t,
        Ok(None) | Err(ImportError::Fault(_)) => EffectTable::default(),
        Err(e) => panic!("effects: the guest's effects array is corrupt: {e:?}"),
    };
    *lock(effects) = table;
}

/// The effect table as the world's effects store. A restore puts the
/// decoded pool in the table; the guest arena comes back with the machine
/// snapshot it was taken with, so the two halves are one checkpoint.
pub struct EffectsStore(pub Shared);

impl Store for EffectsStore {
    fn kind(&self) -> u16 {
        kind::EFFECTS
    }
    fn version(&self) -> u16 {
        EffectTable::VERSION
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
        if let Ok(table) = state.downcast::<EffectTable>() {
            *lock(&self.0) = *table;
        }
    }
    fn handle(&self) -> Option<&dyn Any> {
        Some(&self.0)
    }
}

#[cfg(test)]
mod tests;
