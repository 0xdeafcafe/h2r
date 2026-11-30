//! Writers on the object table, ported from the lifted functions they
//! replace (docs/rewrites/sim-objects/sim-rewrite-objects.md, section 4): each takes the
//! table, the truth, which holds the object memory pool's header and block
//! headers too ([`crate::heap::BlockPool`]), so a writer touches no guest
//! memory. The `*_synced` forms run on the World's table kept across calls:
//! they bring the slots a writer reads level with the arena first and
//! scatter what changed after, so the guest's own readers see it. The
//! `*_in_guest` forms import and scatter the whole arena around one call.
//!
//! | Function | Writer |
//! |---|---|
//! | `b9890` | [`detach_from_parent`] |
//! | `bc300` | [`free_object`] over [`crate::heap::BlockPool::free_body`] |
//! | `bc280` | [`alloc_object`] over [`crate::heap::BlockPool::alloc`] (`18e2b0`) |
//! | `18e470` | [`ObjectTable::compact_pool`] over [`crate::heap::BlockPool::compact`] |
//!
//! The object memory pool's header is at `[4de2ec]` ([`HEAP`]): free bytes
//! at `+30`, the lowest block at `+34` and the highest at `+38`. A block
//! has a `0x10` byte header before its body: the size at `+0`, the owner at
//! `+4`, the next block up at `+8` and the next down at `+c`.

use guest_layout::{Fault, Mem, MemMut};
use sim_world::Handle;

use crate::table::{ObjectRecord, ObjectTable};

/// The global holding the object memory pool's header address.
pub const HEAP: u32 = 0x004d_e2ec;
pub use crate::heap::BLOCK_HEADER;
/// The "none" handle.
const NONE: u32 = u32::MAX;

/// Body offsets `b9890` and `be650` use.
mod body {
    /// The next sibling's handle.
    pub const SIBLING: u32 = 0x0c;
    /// The first child's handle.
    pub const CHILD: u32 = 0x10;
    /// The parent's handle.
    pub const PARENT: u32 = 0x14;
    /// The attachment byte cleared with the parent.
    pub const PARENT_BYTE: u32 = 0x18;
}

/// Why a writer could not run.
#[derive(Debug, PartialEq, Eq)]
pub enum WriterError {
    Fault(Fault),
    /// A handle the writer was given, or follows, names no live object.
    Stale(Handle),
    /// A body to free is no block of the object memory pool.
    NoBlock(u32),
    /// A block compaction moved has an owner word that is no live object's
    /// body pointer.
    Owner(u32),
}

impl From<Fault> for WriterError {
    fn from(f: Fault) -> Self {
        WriterError::Fault(f)
    }
}

fn u32_at(body: &[u8], off: u32) -> u32 {
    let at = off as usize;
    u32::from_le_bytes(body[at..at + 4].try_into().expect("four bytes"))
}

fn put_u32(body: &mut [u8], off: u32, v: u32) {
    body[off as usize..off as usize + 4].copy_from_slice(&v.to_le_bytes());
}

/// The live object in `h`'s slot: retail indexes by the low word and never
/// checks the salt.
fn at(table: &ObjectTable, h: u32) -> Result<Handle, WriterError> {
    let raw = Handle::from_raw(h);
    table.handle_at(raw.index()).ok_or(WriterError::Stale(raw))
}

/// `b9890 (eax = object)`: detach `object` from its parent. The parent's
/// child list (`+10`, linked through `+c`) is walked from its head and
/// `object` is cut out (`be650`: its `+c` is set to none); the header
/// flags lose bit 7; `object`'s parent (`+14`) is none and byte `+18`
/// is `0xff`.
pub fn detach_from_parent(table: &mut ObjectTable, object: Handle) -> Result<(), WriterError> {
    let me = at(table, object.raw())?;
    let parent = u32_at(&table.get(me).expect("live").body, body::PARENT);
    let parent = at(table, parent)?;
    // be650: `edx` addresses the link to test, starting at the parent's
    // child head; a none link ends the walk.
    let mut link: (Handle, u32) = (parent, body::CHILD);
    loop {
        let next = u32_at(&table.get(link.0).expect("live").body, link.1);
        if next == NONE {
            break;
        }
        let cur = at(table, next)?;
        if next == object.raw() {
            let after = u32_at(&table.get(cur).expect("live").body, body::SIBLING);
            put_u32(&mut table.get_mut(link.0).expect("live").body, link.1, after);
            put_u32(&mut table.get_mut(cur).expect("live").body, body::SIBLING, NONE);
            break;
        }
        link = (cur, body::SIBLING);
    }
    let r = table.get_mut(me).expect("live");
    r.flags &= 0x7f;
    put_u32(&mut r.body, body::PARENT, NONE);
    r.body[body::PARENT_BYTE as usize] = 0xff;
    Ok(())
}

/// `bc300 (object: stack 0)`: free `object`'s body from the object memory
/// pool and delete its datum. The header's flags byte is cleared first; a
/// body (non-zero `+8`) is cut out of the pool's block list and its size
/// returned to the pool's free count; then `datum_delete`
/// (`ObjectTable::delete`).
pub fn free_object(table: &mut ObjectTable, object: Handle) -> Result<(), WriterError> {
    let me = at(table, object.raw())?;
    let record = table.get_mut(me).expect("live");
    record.flags = 0;
    let body_addr = std::mem::take(&mut record.body_addr);
    if body_addr != 0 {
        table.heap_mut().free_body(body_addr).map_err(WriterError::NoBlock)?;
    }
    table.delete(me).map_err(|e| WriterError::Stale(e.0))?;
    Ok(())
}

/// `bc280 (size: stack 0)`: a datum and a zeroed body of `size` bytes from
/// the object memory pool. The datum comes first (`datum_new`) with the
/// size in its header; the body's block is placed by
/// [`crate::heap::BlockPool::alloc`] with the address of the datum's body
/// pointer (`+8`) as its owner. A full pool deletes the datum again. `None`
/// answers `-1`, for the table full or the pool.
pub fn alloc_object(table: &mut ObjectTable, size: i16) -> Result<Option<Handle>, WriterError> {
    if size < 0 {
        unimplemented!("objects: alloc: a negative body size {size}");
    }
    if table.data_addr() == 0 || !table.heap().is_loaded() {
        panic!("objects: a writer ran with no objects array or no object memory pool");
    }
    let record = ObjectRecord { body_size: size as u16, ..ObjectRecord::default() };
    let Some(h) = table.alloc(record) else { return Ok(None) };
    let owner = table.owner_of(h.index());
    let Some(body_addr) = table.heap_mut().alloc(owner, size as u32) else {
        table.delete(h).map_err(|e| WriterError::Stale(e.0))?;
        return Ok(None);
    };
    let r = table.get_mut(h).expect("just allocated");
    r.body_addr = body_addr;
    r.body = vec![0; size as usize];
    Ok(Some(h))
}

/// A whole `bc280` over the guest's arena: import, allocate, scatter.
pub fn alloc_in_guest<M: MemMut + ?Sized>(m: &mut M, size: i16) -> Result<Option<Handle>, WriterError> {
    let mut table = import_live(&*m)?;
    let h = alloc_object(&mut table, size)?;
    table.scatter(m)?;
    Ok(h)
}

/// A whole `b9890` over the guest's arena: import, detach, scatter.
pub fn detach_in_guest<M: MemMut + ?Sized>(m: &mut M, object: Handle) -> Result<(), WriterError> {
    let mut table = import_live(&*m)?;
    detach_from_parent(&mut table, object)?;
    table.scatter(m)?;
    Ok(())
}

/// A whole `bc300` over the guest's arena: import, free, scatter.
pub fn free_in_guest<M: MemMut + ?Sized>(m: &mut M, object: Handle) -> Result<(), WriterError> {
    let mut table = import_live(&*m)?;
    free_object(&mut table, object)?;
    table.scatter(m)?;
    Ok(())
}

/// Bring the table level with the arena before a writer reads it: a table
/// that disagrees on allocation state is replaced by an import, else the
/// slots in `touch` are re-read (the guest may have written them since the
/// last seam).
fn resync<M: Mem + ?Sized>(m: &M, table: &mut ObjectTable, touch: &[Handle]) -> Result<(), WriterError> {
    if !table.agrees_with(m)? {
        *table = import_live(m)?;
        return Ok(());
    }
    for &h in touch {
        table.refresh(m, h)?;
    }
    Ok(())
}

/// Write the slots the writer (and earlier Rust edits) changed, and mark
/// the table level with the arena.
fn flush<M: MemMut + ?Sized>(m: &mut M, table: &ObjectTable) -> Result<(), WriterError> {
    table.scatter_slots_at(m, &table.dirty_slots(), "writers flush")?;
    table.clear_dirty();
    Ok(())
}

/// `bc280` on the World's table: [`alloc_object`] with no whole-arena
/// import or scatter, only the allocation-state check and the changed slots.
pub fn alloc_synced<M: MemMut + ?Sized>(
    m: &mut M,
    table: &mut ObjectTable,
    size: i16,
) -> Result<Option<Handle>, WriterError> {
    resync(&*m, table, &[])?;
    let h = alloc_object(table, size)?;
    flush(m, table)?;
    Ok(h)
}

/// `bc300` on the World's table: the object is re-read, freed, and the
/// changed slots written.
pub fn free_synced<M: MemMut + ?Sized>(m: &mut M, table: &mut ObjectTable, object: Handle) -> Result<(), WriterError> {
    resync(&*m, table, &[object])?;
    free_object(table, object)?;
    flush(m, table)
}

/// `b9890` on the World's table: the object, its parent and the parent's
/// child list up to the object are re-read, then the detach, then the
/// changed slots are written.
pub fn detach_synced<M: MemMut + ?Sized>(m: &mut M, table: &mut ObjectTable, object: Handle) -> Result<(), WriterError> {
    resync(&*m, table, &[object])?;
    let me = at(table, object.raw())?;
    let parent = u32_at(&table.get(me).expect("live").body, body::PARENT);
    let parent = at(table, parent)?;
    table.refresh(&*m, parent)?;
    let mut next = u32_at(&table.get(parent).expect("live").body, body::CHILD);
    for _ in 0..table.capacity() {
        if next == NONE || next == object.raw() {
            break;
        }
        let cur = at(table, next)?;
        table.refresh(&*m, cur)?;
        next = u32_at(&table.get(cur).expect("live").body, body::SIBLING);
    }
    detach_from_parent(table, object)?;
    flush(m, table)
}

/// `18e470` on the World's table: the table reads the arena in whole (a
/// compaction moves every body, and the guest may have written any of them
/// since the last seam), the blocks slide down on the store, and the moved
/// bodies and block headers are written.
pub fn compact_synced<M: MemMut + ?Sized>(m: &mut M, table: &mut ObjectTable) -> Result<(), WriterError> {
    *table = import_live(&*m)?;
    table.compact_pool().map_err(WriterError::Owner)?;
    flush(m, table)
}

fn import_live<M: Mem + ?Sized>(m: &M) -> Result<ObjectTable, WriterError> {
    match ObjectTable::import(m) {
        Ok(Some(t)) => Ok(t),
        Ok(None) => panic!("objects: a writer ran with no objects array"),
        Err(crate::table::ImportError::Fault(f)) => Err(WriterError::Fault(f)),
        Err(e) => panic!("objects: the guest's objects array is corrupt: {e:?}"),
    }
}

#[cfg(test)]
mod tests;
