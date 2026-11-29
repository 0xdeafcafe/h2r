//! The lights datum array as a Rust pool (docs/engine/sim-world.md "Store
//! slots"; contracts: docs/engine/object-update.md, "Slice 5 bodies"), and
//! the tick's light walk `c1400` and the expiry `c3260` / unlink `c3220`
//! over it. The global `[4e030c]` points at retail's array of `0x110`-byte
//! elements; this table holds the same elements, [`LightTable::scatter`]
//! writes them back for the guest readers that remain, and
//! [`LightTable::import`] reads them in.
//!
//! The walk's callees that are not light data stay behind [`LightHost`]:
//! the record update `c0c80`, the link `c2d00` and the list removal
//! `1cae40`. They read and write elements, so each is handed the table.
//!
//! | Function | Rust |
//! |---|---|
//! | `c1400` | [`walk`] |
//! | `c3260` | [`expire`] |
//! | `c3220` | [`unlink`] |
//! | `16ba40` on the array | [`LightTable::delete`] |

use guest_layout::{DatumArray, Fault, Mem, MemMut, Off, RecordImage};
use sim_world::{Fnv64, Handle, Pool, Record, RestoreError, StaleHandle, Writer, kind};

use std::future::Future;

use crate::table::{ImportError, ObjectTable};

/// Slots in retail's lights array.
pub const LIGHT_CAPACITY: u32 = 0x80;
/// Bytes per element.
pub const STRIDE: u32 = 0x110;
/// The section kind this table is saved under.
pub const KIND: u16 = kind::LIGHTS;
/// The "none" handle.
const NONE: u32 = u32::MAX;

/// Element offsets (`lights/mod.rs` in the engine: flags `+02`).
pub mod field {
    pub const FLAGS: usize = 0x02;
    pub const DEFINITION: usize = 0x04;
    /// The list record `1cae40` and `1cac60` keep.
    pub const LIST: usize = 0x10;
    pub const CREATED: usize = 0x14;
    pub const OWNER: usize = 0x4c;
    pub const PARENT: usize = 0x58;
}

/// Flag bits at [`field::FLAGS`].
pub mod flag {
    pub const ACTIVE: u8 = 2;
    pub const LINKED: u8 = 8;
    pub const TIMED: u8 = 0x10;
}

/// An object header's POST flag (`guest_layout::object::header`, bit 2).
const OBJECT_POST: u8 = 4;
/// The bit of a marker parent's body flags (`+4`) that says a light is
/// still attached to it.
const PARENT_LIGHT: u32 = 0x40;
/// Offset of the lifetime in a light definition (seconds, `f32`).
pub const DEFINITION_LIFETIME: u32 = 0xb0;

guest_layout::record! {
    /// One light element, `0x110` bytes with the salt word (`+0`) left to
    /// the pool: bytes `0..2` are zero here and not saved. The named
    /// fields are the ones the walk reads; the rest is the untyped
    /// remainder `sim-bridge/untyped-bytes.toml` bounds, which the record
    /// update (`record.rs`) still reads and writes by offset.
    pub struct LightRecord: 0x110, storage = bytes, salt_bytes = 2 {
        /// [`flag`] bits: 2 active, 8 linked, 0x10 timed.
        flags @ (field::FLAGS): u8,
        /// The light definition's tag datum.
        definition @ (field::DEFINITION): u32,
        /// The list record `1cae40` and `1cac60` keep.
        list @ (field::LIST): u32,
        /// The game tick it was created on.
        created @ (field::CREATED): u32,
        /// The owning object's handle.
        owner @ (field::OWNER): u32,
        /// The marker parent's object handle.
        parent @ (field::PARENT): u32,
    }
}

impl LightRecord {
    pub fn u8(&self, at: usize) -> u8 {
        self.bytes[at]
    }
    pub fn u16(&self, at: usize) -> u16 {
        u16::from_le_bytes(self.bytes[at..at + 2].try_into().expect("two bytes"))
    }
    pub fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.bytes[at..at + 4].try_into().expect("four bytes"))
    }
    pub fn set_u32(&mut self, at: usize, v: u32) {
        self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// The lights pool.
pub struct LightTable {
    pool: Pool<LightRecord>,
    name: u16,
}

impl Default for LightTable {
    fn default() -> Self {
        Self::new(LIGHT_CAPACITY, 0)
    }
}

impl LightTable {
    pub const VERSION: u16 = 1;

    /// An empty table of `capacity` slots whose first salt is
    /// `name | 0x8000`. A table read from the guest takes `name` from the
    /// array header's name string (the first two bytes, as
    /// `data_initialize` ORs them into `next_salt`).
    pub fn new(capacity: u32, name: u16) -> Self {
        Self { pool: Pool::new(capacity, name), name }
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

    /// `datum_new`.
    pub fn alloc(&mut self, record: LightRecord) -> Option<Handle> {
        self.pool.alloc(record)
    }
    /// `datum_delete` (`16ba40`).
    pub fn delete(&mut self, h: Handle) -> Result<LightRecord, StaleHandle> {
        self.pool.free(h)
    }
    pub fn get(&self, h: Handle) -> Option<&LightRecord> {
        self.pool.get(h)
    }
    pub fn get_mut(&mut self, h: Handle) -> Option<&mut LightRecord> {
        self.pool.get_mut(h)
    }
    pub fn handle_at(&self, slot: u16) -> Option<Handle> {
        self.pool.handle_at(slot)
    }
    pub fn iter(&self) -> impl Iterator<Item = (Handle, &LightRecord)> {
        self.pool.iter()
    }

    /// The first live light at or after slot `from` (`16bc00` and the
    /// walk's inline bitmap scan), reading the high water as it stands.
    pub fn next_live(&self, from: u32) -> Option<Handle> {
        (from..self.high_water()).find_map(|slot| self.handle_at(slot as u16))
    }

    pub fn encode(&self) -> Vec<u8> {
        self.pool.encode()
    }
    pub fn section_hash(&self) -> u64 {
        self.pool.section_hash()
    }
    pub fn record_hash(r: &LightRecord) -> u64 {
        let mut w = Writer::new();
        r.write(&mut w);
        Fnv64::of(&w.finish())
    }
    pub fn decode(&self, version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        Ok(Self {
            pool: Pool::decode(KIND, self.pool.capacity(), self.name, version, body)?,
            name: self.name,
        })
    }

    /// The table the guest's lights array holds now (`global::LIGHTS`),
    /// with its allocation state. `None` while no map is loaded.
    pub fn import<M: Mem + ?Sized>(m: &M) -> Result<Option<Self>, ImportError> {
        let Some(addr) = guest_layout::global::LIGHTS.pointer(m)? else {
            return Ok(None);
        };
        let array = DatumArray::at(addr);
        let capacity = array.maximum_count(m)?.max(0) as u32;
        let high = array.high_water(m)?.max(0) as u32;
        let scan = Off::<i32>::new(0x34).read(m, addr)?.max(0) as u32;
        let next_salt = Off::<u16>::new(0x40).read(m, addr)?;
        let name = Off::<u16>::new(0).read(m, addr)?;
        let (data, bitmap) = (array.data(m)?, array.bitmap(m)?);
        if array.element_size(m)? as u32 != STRIDE {
            return Err(ImportError::Corrupt("element size is not a light's"));
        }
        let mut parts = Vec::with_capacity(high as usize);
        for slot in 0..high {
            let at = data.wrapping_add(slot * STRIDE);
            let word = Off::<u32>::new(0).read(m, bitmap.wrapping_add((slot >> 5) * 4))?;
            let salt = Off::<u16>::new(0).read(m, at)?;
            if salt == 0 || word & (1 << (slot & 31)) == 0 {
                parts.push((0, None));
                continue;
            }
            let mut bytes = [0u8; STRIDE as usize];
            m.read_bytes(at, &mut bytes)?;
            parts.push((salt, Some(LightRecord::from_retail(&bytes))));
        }
        let pool = Pool::from_parts(capacity, next_salt, scan, parts).map_err(ImportError::Corrupt)?;
        Ok(Some(Self { pool, name }))
    }

    /// Write the pool to the guest's lights array: the allocation state,
    /// every element and bitmap word up to the larger of the old and new
    /// high water (a freed slot's salt and bit clear). The array's storage
    /// (`data`, `bitmap`, `maximum_count`) is the guest's and stays.
    pub fn scatter<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        let Some(addr) = guest_layout::global::LIGHTS.pointer(&*m)? else {
            return Ok(());
        };
        let array = DatumArray::at(addr);
        let (data, bitmap) = (array.data(&*m)?, array.bitmap(&*m)?);
        let span = (array.high_water(&*m)?.max(0) as u32).max(self.high_water());
        let mut elements = vec![0u8; (span * STRIDE) as usize];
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
        put(m, 0x40, &self.next_salt().to_le_bytes())
    }
}

/// The objects a light walk reads and writes: header flags and body words
/// by object slot. [`ObjectTable`] answers from the pool; [`GuestObjects`]
/// reads and writes the guest's array in place, which is what a walk in
/// the middle of a tick needs (the pool is imported at the tick's edges).
pub trait ObjectAccess {
    /// The header flags of the live object in `slot`.
    fn flags(&self, slot: u16) -> Option<u8>;
    /// A body byte of the live object in `slot`; `None` when it is not
    /// live or has no body.
    fn body_u8(&self, slot: u16, at: usize) -> Option<u8>;
    /// A body word of the live object in `slot`.
    fn body_u32(&self, slot: u16, at: usize) -> Option<u32>;
    /// Write a body word; `false` when the object is not live or has no
    /// body.
    fn set_body_u32(&mut self, slot: u16, at: usize, v: u32) -> bool;
}

impl ObjectAccess for ObjectTable {
    fn flags(&self, slot: u16) -> Option<u8> {
        self.get(self.handle_at(slot)?).map(|r| r.flags)
    }
    fn body_u8(&self, slot: u16, at: usize) -> Option<u8> {
        self.get(self.handle_at(slot)?)?.body.get(at).copied()
    }
    fn body_u32(&self, slot: u16, at: usize) -> Option<u32> {
        let body = &self.get(self.handle_at(slot)?)?.body;
        Some(u32::from_le_bytes(body.get(at..at + 4)?.try_into().ok()?))
    }
    fn set_body_u32(&mut self, slot: u16, at: usize, v: u32) -> bool {
        let Some(h) = self.handle_at(slot) else { return false };
        let Some(body) = self.get_mut(h).map(|r| &mut r.body) else { return false };
        match body.get_mut(at..at + 4) {
            Some(w) => {
                w.copy_from_slice(&v.to_le_bytes());
                true
            }
            None => false,
        }
    }
}

/// [`ObjectAccess`] over the guest's objects array, read at each call.
/// A fault reads as "not live": the array is mapped whenever a light walk
/// runs, and the walk's own element reads fault first.
pub struct GuestObjects<'a, M: ?Sized> {
    pub mem: &'a mut M,
}

impl<M: Mem + MemMut + ?Sized> GuestObjects<'_, M> {
    fn body(&self, slot: u16) -> Option<(u8, u32)> {
        let pool = crate::view::Objects::read(&*self.mem).ok()??;
        let object = pool.slot(&*self.mem, slot).ok()??;
        Some((object.flags(&*self.mem).ok()?, object.body.addr))
    }
}

impl<M: Mem + MemMut + ?Sized> ObjectAccess for GuestObjects<'_, M> {
    fn flags(&self, slot: u16) -> Option<u8> {
        self.body(slot).map(|(flags, _)| flags)
    }
    fn body_u8(&self, slot: u16, at: usize) -> Option<u8> {
        let (_, body) = self.body(slot).filter(|&(_, b)| b != 0)?;
        Off::<u8>::new(at as u32).read(&*self.mem, body).ok()
    }
    fn body_u32(&self, slot: u16, at: usize) -> Option<u32> {
        let (_, body) = self.body(slot).filter(|&(_, b)| b != 0)?;
        Off::<u32>::new(at as u32).read(&*self.mem, body).ok()
    }
    fn set_body_u32(&mut self, slot: u16, at: usize, v: u32) -> bool {
        let Some((_, body)) = self.body(slot).filter(|&(_, b)| b != 0) else { return false };
        self.mem.write_bytes(body.wrapping_add(at as u32), &v.to_le_bytes()).is_ok()
    }
}

/// The walk's callees that are not light data, and the reads it makes of
/// the rest of the game. Each light callee gets the table. The callees are
/// guest calls in the live host, so each is awaited
/// (docs/engine/object-update.md, "Typed guest callouts").
pub trait LightHost {
    /// The record update `c0c80(handle)`.
    fn record_update(&mut self, lights: &mut LightTable, light: Handle) -> impl Future<Output = ()> + Send;
    /// The link `c2d00(handle)`.
    fn link(&mut self, lights: &mut LightTable, light: Handle) -> impl Future<Output = ()> + Send;
    /// The list removal `1cae40(handle, element +10)`.
    fn list_remove(&mut self, lights: &mut LightTable, light: Handle, record: u32) -> impl Future<Output = ()> + Send;
    /// The light definition's lifetime word (`f32` bits at `+b0`) for the
    /// tag datum at element `+04`.
    fn lifetime(&self, definition: u32) -> u32;
}

/// The game clock a walk reads once at entry: game time `+8` (the tick)
/// and `+2` (ticks per second, a signed 16 bit word).
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    pub tick: i32,
    pub ticks_per_second: i16,
}

/// `c3220 (light: eax)`: an active light is removed from the lists, then
/// loses its linked bit.
pub async fn unlink<H: LightHost>(lights: &mut LightTable, host: &mut H, light: Handle) {
    let Some(r) = lights.get_mut(light) else { return };
    if r.flags() & flag::ACTIVE == 0 {
        return;
    }
    let record = r.u32(field::LIST);
    host.list_remove(lights, light, record).await;
    let r = lights.get_mut(light).expect("a host callee frees no light");
    r.set_flags(r.flags() & !flag::LINKED);
}

/// `c3260 (light, notify)`: a linked, active light leaves the lists first.
/// With a marker parent and `notify`, the parent's body flags (`+4`) bit 6
/// is set when another live light has the same parent and cleared when
/// none has. Then the light is deleted.
pub async fn expire<H: LightHost, O: ObjectAccess>(
    lights: &mut LightTable,
    objects: &mut O,
    host: &mut H,
    light: Handle,
    notify: bool,
) {
    let Some(r) = lights.get(light) else { return };
    let (flags, record, parent) = (r.flags(), r.u32(field::LIST), r.u32(field::PARENT));
    if flags & flag::LINKED != 0 && flags & flag::ACTIVE != 0 {
        host.list_remove(lights, light, record).await;
        let r = lights.get_mut(light).expect("a host callee frees no light");
        r.set_flags(r.flags() & !flag::LINKED);
    }
    if parent != NONE && notify {
        let shared = lights
            .iter()
            .any(|(h, r)| h != light && r.u32(field::PARENT) == parent);
        let slot = (parent & 0xffff) as u16;
        let Some(flags) = objects.body_u32(slot, 4) else {
            unimplemented!("lights: expire: marker parent {parent:#x} is no live object with body flags")
        };
        let flags = if shared { flags | PARENT_LIGHT } else { flags & !PARENT_LIGHT };
        objects.set_body_u32(slot, 4, flags);
    }
    lights.delete(light).expect("a host callee frees no light");
}

/// `c1400`: every live light, in slot order, the next slot read from the
/// table as it stands after each light (so a light a callee created or
/// deleted is seen). Per light:
///
/// 1. the record update;
/// 2. a linked light whose owner, else marker parent, is a live object
///    with POST set: an active one leaves the lists (and loses the linked
///    bit), then the light is linked again;
/// 3. a timed light older than ticks-per-second times its definition's
///    lifetime expires with `notify` set.
///
/// The age and the limit are `f32` (`cvtsi2ss`, `mulss`, `comiss`); an
/// unordered compare does not expire.
pub async fn walk<H: LightHost, O: ObjectAccess>(
    lights: &mut LightTable,
    objects: &mut O,
    host: &mut H,
    clock: Clock,
) {
    let mut next = lights.next_live(0);
    while let Some(light) = next {
        let slot = u32::from(light.index());
        let definition = lights.get(light).expect("live").u32(field::DEFINITION);
        host.record_update(lights, light).await;
        // The callee may have deleted the light; retail reads the element
        // in place, a freed element keeping its bytes. The Rust pool has
        // none, so a light the update deleted ends its own turn.
        if let Some(r) = lights.get(light) {
            let (flags, owner, parent) = (r.flags(), r.u32(field::OWNER), r.u32(field::PARENT));
            if flags & flag::LINKED != 0 {
                let anchor = if owner != NONE { owner } else { parent };
                if anchor != NONE && is_post(&*objects, anchor) {
                    if flags & flag::ACTIVE != 0 {
                        let record = r.u32(field::LIST);
                        host.list_remove(lights, light, record).await;
                        if let Some(r) = lights.get_mut(light) {
                            r.set_flags(r.flags() & !flag::LINKED);
                        }
                    }
                    host.link(lights, light).await;
                }
            }
            if let Some(r) = lights.get(light) {
                if r.flags() & flag::TIMED != 0 {
                    let age = clock.tick.wrapping_sub(r.u32(field::CREATED) as i32) as f32;
                    let life = f32::from_bits(host.lifetime(definition));
                    let limit = f32::from(clock.ticks_per_second) * life;
                    if age > limit {
                        expire(lights, objects, host, light, true).await;
                    }
                }
            }
        }
        next = lights.next_live(slot + 1);
    }
}

fn is_post<O: ObjectAccess>(objects: &O, handle: u32) -> bool {
    objects.flags((handle & 0xffff) as u16).is_some_and(|f| f & OBJECT_POST != 0)
}

pub mod record;

/// Runs a future that never waits (the tests' hosts answer at once).
#[cfg(test)]
pub(crate) fn block_on<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("a test host awaited something that never answers"),
    }
}

#[cfg(test)]
mod tests;
