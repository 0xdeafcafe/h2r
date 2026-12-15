//! The page pool (docs/engine/sim-effects/page-pool.md): retail's
//! allocator of runs of fixed-size units, its record made by `0x13d170`,
//! shared by seven owners, among them the decal vertices (`[0x509448]`)
//! and the resource cache (`[0x4e3b54]`).
//!
//! The record and its block array stay guest memory, so checkpoints and
//! the lifted readers keep working: [`PagePool`] is a view over a guest
//! address, as `guest_layout::datum::DatumArray` is, and every function
//! here writes the bytes the retail one writes.
//!
//! | Retail | Here | Owner callback |
//! |---|---|---|
//! | `0x13d170` constructor | [`create`] | none |
//! | `0x13d230` renumber | [`renumber`] | none |
//! | `0x13d2b0` release of every block | [`release_all`] | per block, through [`release`] |
//! | `0x13d370` allocate | [`allocate`] | the locked test per block; the released callback per block it evicts |
//! | `0x13d830` release | [`release`]; [`unlink`] past the callback | the released callback (`+0x20`) |
//! | `0x13d8b0` resize | [`resize`] | per block past the new end, through [`release`] |
//!
//! A callback whose address an owner answers in Rust ([`Native`]) runs
//! over guest memory; any other is a guest call at retail's `ESP` with
//! the registers retail holds at its `call eax`. The functions that may
//! call back are `async` over [`Cx`]; `base` is how far the retail
//! function's entry `ESP` lies below the [`Cx`]'s (0 when the entry is
//! the retail function itself).
//!
//! Departure: `0x13d370` keeps its 256-entry window ring and its locals in
//! its `0x1054`-byte frame; here they are Rust locals, so the frame's dead
//! bytes differ.

use guest_layout::datum::DatumArray;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::handle::{DatumHandle, raw_or_none};
use guest_layout::memory::{GuestMemory, MemFault, strncpy};

#[cfg(test)]
mod tests;

type R<T> = Result<T, MemFault>;

/// The record's fields.
pub mod layout {
    /// `char[32]`, the name (`strncpy` of 32, `+0x1f` zeroed).
    pub const NAME: u32 = 0x00;
    /// The released callback, `stdcall (handle)`, called by `0x13d830`
    /// before a block goes; 0 for none.
    pub const RELEASED: u32 = 0x20;
    /// The locked test, `stdcall (handle) -> al`, called by `0x13d370` for
    /// each block it walks past; 0 for none.
    pub const LOCKED: u32 = 0x24;
    /// The constructor's seventh argument; none of the five reads it.
    pub const CONTEXT: u32 = 0x28;
    /// How `0x13d370` picks between windows that fit: 0, 1 or any other
    /// ([`Policy`]). The constructor writes 0; owners set it.
    pub const POLICY: u32 = 0x2c;
    /// Units in the pool.
    pub const UNITS: u32 = 0x30;
    /// `log2` of a unit's bytes.
    pub const SHIFT: u32 = 0x34;
    /// The present stamp, which each allocation takes and a block's age is
    /// measured against.
    pub const STAMP: u32 = 0x38;
    /// The first and last block in address order, none when empty.
    pub const FIRST: u32 = 0x3c;
    pub const LAST: u32 = 0x40;
    /// Per priority 0 to 7, the least units known not to fit; a request of
    /// as many or more fails at once. Priority 8 reads and writes the word
    /// after them, [`BLOCKS`], as retail does.
    pub const BOUNDS: u32 = 0x44;
    /// The block array's header (a datum array of [`super::block::SIZE`]
    /// elements, normally at [`ARRAY`]).
    pub const BLOCKS: u32 = 0x64;
    /// [`super::SIGNATURE`].
    pub const SIGNATURE: u32 = 0x68;
    /// The constructor's last argument (the decal pool passes its heap).
    pub const HEAP: u32 = 0x6c;
    /// Where the constructor lays out the block array, header first.
    pub const ARRAY: u32 = 0x70;
}

/// A block: one datum of the block array.
pub mod block {
    pub const SIZE: u32 = 0x18;
    /// Its units.
    pub const UNITS: u32 = 0x04;
    /// Its first unit.
    pub const START: u32 = 0x08;
    /// The next and previous block in address order.
    pub const NEXT: u32 = 0x0c;
    pub const PREV: u32 = 0x10;
    /// The stamp of its allocation or its owner's last use.
    pub const STAMP: u32 = 0x14;
}

/// `'eeew'` as a little-endian word.
pub const SIGNATURE: u32 = 0x7765_6565;
/// The stamp's ceiling, and what the bounds reset to.
pub const STAMP_MAX: u32 = 0x7fff_ffff;
/// The stamp after a renumber.
pub const STAMP_AFTER_RENUMBER: u32 = 0x101;
/// The bounds the constructor and a stamp step reset.
pub const BOUND_COUNT: u32 = 8;
/// The highest priority a request is clamped to.
pub const PRIORITY_MAX: u32 = 8;
/// `[0x46875c]`: the heap the constructor gives the block array.
pub const ARRAY_HEAP: u32 = 0x0046_875c;
/// Entries of `0x13d370`'s window ring.
const RING: usize = 256;
const NONE: u32 = u32::MAX;

/// The record's bytes for `blocks` blocks: the header, the block array's
/// header, the blocks and the bitmap (`0x613c` for the decal pool's
/// `0x400`).
pub const fn record_bytes(blocks: u32) -> u32 {
    layout::ARRAY + 0x4c + blocks * block::SIZE + blocks.div_ceil(32) * 4
}

/// A callback an owner answers in Rust: guest memory and the handle, the
/// callback's `EAX` back.
pub type Native = fn(&mut dyn GuestMemory, u32) -> R<u32>;

/// The callback at `target` if an owner answers it in Rust.
fn native(natives: &[(u32, Native)], target: u32) -> Option<Native> {
    natives.iter().find(|(at, _)| *at == target).map(|&(_, f)| f)
}

/// The record at a guest address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagePool {
    pub at: u32,
}

impl PagePool {
    pub const fn at(at: u32) -> Self {
        Self { at }
    }

    fn f(self, off: u32) -> u32 {
        self.at.wrapping_add(off)
    }

    /// The block array's header (`[+0x64]`).
    pub fn blocks(self, m: &dyn GuestMemory) -> R<u32> {
        m.u32(self.f(layout::BLOCKS))
    }

    /// A block's address: the array's data plus 24 bytes an index, as
    /// every one of the first five computes it (not through the element size; the resize uses it).
    pub fn block_at(self, m: &dyn GuestMemory, handle: u32) -> R<u32> {
        let data = m.u32(self.blocks(m)?.wrapping_add(0x44))?;
        Ok(block_in(data, handle))
    }

    /// The live blocks' handles in index order, which `0x13d2b0` releases
    /// them in.
    pub fn live(self, m: &dyn GuestMemory) -> R<Vec<u32>> {
        let array = self.blocks(m)?;
        let mut out = Vec::new();
        let mut i = -1i32;
        while let Some(at) = next_live(m, array, i.wrapping_add(1))? {
            out.push(handle_at(m, array, at)?);
            i = at;
        }
        Ok(out)
    }
}

fn block_in(data: u32, handle: u32) -> u32 {
    data.wrapping_add((handle & 0xffff) * block::SIZE)
}

/// The first slot at or after `from` whose bitmap bit is set, below the
/// array's high water (`0x13d2c0`'s and `0x13d6a0`'s scans).
fn next_live(m: &dyn GuestMemory, array: u32, from: i32) -> R<Option<i32>> {
    if from < 0 {
        return Ok(None);
    }
    let hw = m.i32(array + 0x38)?;
    if from >= hw {
        return Ok(None);
    }
    let bitmap = m.u32(array + 0x48)?;
    let mut i = from;
    while i < hw {
        let word = bitmap.wrapping_add(((i >> 5) as u32).wrapping_mul(4));
        if m.u32(word)? & (1u32 << (i & 31)) != 0 {
            return Ok(Some(i));
        }
        i += 1;
    }
    Ok(None)
}

/// The handle of slot `i`: its salt (`movsx`, then `shl 16`) over the index.
fn handle_at(m: &dyn GuestMemory, array: u32, i: i32) -> R<u32> {
    let size = m.i32(array + 0x24)?;
    let data = m.u32(array + 0x44)?;
    let elem = (size.wrapping_mul(i) as u32).wrapping_add(data);
    Ok(u32::from(m.u16(elem)?) << 16 | i as u32)
}

/// The constructor's arguments after the record (`0x13d170`, stack 1 to 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Create {
    pub name: u32,
    pub units: u32,
    pub shift: u32,
    pub blocks: u32,
    pub released: u32,
    pub locked: u32,
    pub context: u32,
    pub heap: u32,
}

/// `0x13d170` (`ret 0x24`): the block array laid out at `+0x70` (`0x16b5f0`
/// with `[0x46875c]`'s heap, 24-byte elements, no alignment), made valid
/// and emptied (`0x16b7a0`), then the header zeroed and filled. `EAX` is
/// [`STAMP_MAX`] after it.
pub fn create(m: &mut dyn GuestMemory, at: u32, c: &Create) -> R<()> {
    let p = PagePool::at(at);
    let array = DatumArray::at(p.f(layout::ARRAY));
    let heap = m.u32(ARRAY_HEAP)?;
    array.initialize_contiguous(m, c.name, c.blocks as i32, block::SIZE as i32, 0, heap)?;
    m.set_u8(array.addr + 0x29, 1)?;
    array.delete_all(m)?;
    m.fill(at, layout::ARRAY, 0)?;
    strncpy(m, at, c.name, 0x20)?;
    m.set_u32(p.f(layout::RELEASED), c.released)?;
    m.set_u32(p.f(layout::CONTEXT), c.context)?;
    m.set_u32(p.f(layout::SHIFT), c.shift)?;
    m.set_u32(p.f(layout::LOCKED), c.locked)?;
    m.set_u32(p.f(layout::BLOCKS), array.addr)?;
    m.set_u32(p.f(layout::STAMP), 1)?;
    m.set_u32(p.f(layout::UNITS), c.units)?;
    m.set_u32(p.f(layout::SIGNATURE), SIGNATURE)?;
    m.set_u8(p.f(0x1f), 0)?;
    m.set_u32(p.f(layout::POLICY), 0)?;
    m.set_u32(p.f(layout::HEAP), c.heap)?;
    m.set_u32(p.f(layout::FIRST), NONE)?;
    m.set_u32(p.f(layout::LAST), NONE)?;
    for k in 0..BOUND_COUNT {
        m.set_u32(p.f(layout::BOUNDS + 4 * k), STAMP_MAX)?;
    }
    Ok(())
}

/// `0x13d230` (`eax` the record): the stamp restarts at
/// [`STAMP_AFTER_RENUMBER`] and each live block's stamp within `0x100` of
/// [`STAMP_MAX`] keeps its distance under the new one; every other goes to
/// 0. A block whose address is 0 ends the walk. The `EAX` retail leaves:
/// the slot the walk stopped at.
pub fn renumber(m: &mut dyn GuestMemory, at: u32) -> R<u32> {
    let p = PagePool::at(at);
    let array = p.blocks(m)?;
    m.set_u32(p.f(layout::STAMP), STAMP_AFTER_RENUMBER)?;
    let mut i = -1i32;
    loop {
        i = i.wrapping_add(1);
        let Some(at) = next_live(m, array, i)? else {
            return Ok(stop(m, array, i)?);
        };
        i = at;
        let size = m.i32(array + 0x24)?;
        let data = m.u32(array + 0x44)?;
        let rec = (size.wrapping_mul(i) as u32).wrapping_add(data);
        if rec == 0 {
            return Ok(i as u32);
        }
        let d = STAMP_MAX.wrapping_sub(m.u32(rec + block::STAMP)?);
        m.set_u32(rec + block::STAMP, if d > 0x100 { 0 } else { 0x100 - d })?;
    }
}

/// Where a bitmap walk from `from` that found nothing leaves its index:
/// `from` itself when it is negative or past the high water, the high
/// water otherwise.
fn stop(m: &dyn GuestMemory, array: u32, from: i32) -> R<u32> {
    if from < 0 {
        return Ok(from as u32);
    }
    Ok(from.max(m.i32(array + 0x38)?) as u32)
}

/// `0x13d830` past its callback (`0x13d84e`): the block out of the address
/// list (the first and last words when it ends it), then its datum
/// deleted (`0x16ba40`). `rec` is the block's address as the entry
/// computed it before the callback. The live count back, `EAX`.
pub fn unlink_at(m: &mut dyn GuestMemory, at: u32, handle: u32, rec: u32) -> R<u32> {
    let p = PagePool::at(at);
    let prev = m.u32(rec + block::PREV)?;
    if prev != NONE {
        let data = m.u32(p.blocks(m)? + 0x44)?;
        let next = m.u32(rec + block::NEXT)?;
        m.set_u32(block_in(data, prev) + block::NEXT, next)?;
    } else {
        let next = m.u32(rec + block::NEXT)?;
        m.set_u32(p.f(layout::FIRST), next)?;
    }
    let next = m.u32(rec + block::NEXT)?;
    if next != NONE {
        let data = m.u32(p.blocks(m)? + 0x44)?;
        let prev = m.u32(rec + block::PREV)?;
        m.set_u32(block_in(data, next) + block::PREV, prev)?;
    } else {
        let prev = m.u32(rec + block::PREV)?;
        m.set_u32(p.f(layout::LAST), prev)?;
    }
    let array = p.blocks(m)?;
    Ok(DatumArray::at(array).delete(m, DatumHandle(handle))? as u32)
}

/// [`unlink_at`] for a handle: `0x13d830` for an owner that ran its half
/// of the released callback itself (the decal store's `Decals::release`).
pub fn unlink(m: &mut dyn GuestMemory, at: u32, handle: u32) -> R<u32> {
    let rec = PagePool::at(at).block_at(m, handle)?;
    unlink_at(m, at, handle, rec)
}

/// The decal pool's stamp step `0x43990` (inlined again by `0x17d520`)
/// over any record: the stamp renumbered ([`renumber`]) at [`STAMP_MAX`]
/// or else stepped, then the bounds reset.
pub fn next_stamp(m: &mut dyn GuestMemory, at: u32) -> R<()> {
    let p = PagePool::at(at);
    let stamp = m.u32(p.f(layout::STAMP))?;
    if stamp == STAMP_MAX {
        renumber(m, at)?;
    } else {
        m.set_u32(p.f(layout::STAMP), stamp.wrapping_add(1))?;
    }
    for k in 0..BOUND_COUNT {
        m.set_u32(p.f(layout::BOUNDS + 4 * k), STAMP_MAX)?;
    }
    Ok(())
}

/// `0x13d830` (`ebx` the handle, `edi` the record): the released callback
/// with the handle (`push ebx; call eax`, the callee entered 12 bytes
/// below the entry with `eax` the callback, `ecx` the block array, `edx`
/// its data, `esi` the block), then [`unlink_at`]. The live count back.
pub async fn release(cx: &Cx, natives: &[(u32, Native)], at: u32, handle: u32, base: u32) -> Result<u32, EntryError> {
    let (callback, array, data) = cx.read(|m: &dyn GuestMemory| -> R<(u32, u32, u32)> {
        let array = m.u32(at + layout::BLOCKS)?;
        let data = m.u32(array + 0x44)?;
        Ok((m.u32(at + layout::RELEASED)?, array, data))
    })?;
    let rec = block_in(data, handle);
    if callback != 0 {
        let call = GuestCall::new(callback)
            .eax(callback)
            .ecx(array)
            .edx(data)
            .ebx(handle)
            .esi(rec)
            .edi(at)
            .args([handle])
            .reserve(base + 4);
        call_back(cx, natives, call, handle).await?;
    }
    Ok(cx.write(|m: &mut dyn GuestMemory| unlink_at(m, at, handle, rec))?)
}

/// `0x13d2b0` (`eax` the record): each live block, in index order, through
/// [`release`] (`0x13d830` entered 0x14 bytes below the entry), the walk
/// read again after each. The `EAX` retail leaves: the slot the walk
/// stopped at.
pub async fn release_all(cx: &Cx, natives: &[(u32, Native)], at: u32, base: u32) -> Result<u32, EntryError> {
    let array = cx.read(|m: &dyn GuestMemory| m.u32(at + layout::BLOCKS))?;
    let mut i = -1i32;
    loop {
        let from = i.wrapping_add(1);
        let next = cx.read(|m: &dyn GuestMemory| -> R<Result<(i32, u32), u32>> {
            Ok(match next_live(m, array, from)? {
                Some(at) => Ok((at, handle_at(m, array, at)?)),
                None => Err(stop(m, array, from)?),
            })
        })?;
        match next {
            Ok((slot, handle)) => {
                i = slot;
                release(cx, natives, at, handle, base + 0x14).await?;
            }
            Err(eax) => return Ok(eax),
        }
    }
}

/// `0x13d8b0` (`eax` the record, stack 0 the units, `ret 4`): each live
/// block, in index order, whose end (first unit plus units, signed) lies
/// past `units` goes through [`release`] (`0x13d830` entered 0x14 bytes
/// below the entry), the walk going on from the next slot; then the
/// record's units are `units`. The `EAX` retail leaves: `units` when a
/// bitmap scan runs out below the high water, else the slot the walk
/// stopped at.
pub async fn resize(cx: &Cx, natives: &[(u32, Native)], at: u32, units: u32, base: u32) -> Result<u32, EntryError> {
    let array = cx.read(|m: &dyn GuestMemory| m.u32(at + layout::BLOCKS))?;
    let mut i = -1i32;
    let eax = loop {
        let from = i.wrapping_add(1);
        let next = cx.read(|m: &dyn GuestMemory| -> R<Result<(i32, u32, bool), u32>> {
            if from < 0 || from >= m.i32(array + 0x38)? {
                return Ok(Err(from as u32));
            }
            let Some(slot) = next_live(m, array, from)? else { return Ok(Err(units)) };
            let size = m.i32(array + 0x24)?;
            let data = m.u32(array + 0x44)?;
            let elem = (size.wrapping_mul(slot) as u32).wrapping_add(data);
            let handle = u32::from(m.u16(elem)?) << 16 | slot as u32;
            let end = m.u32(elem + block::START)?.wrapping_add(m.u32(elem + block::UNITS)?);
            Ok(Ok((slot, handle, (end as i32) > (units as i32))))
        })?;
        match next {
            Ok((slot, handle, past)) => {
                i = slot;
                if past {
                    release(cx, natives, at, handle, base + 0x14).await?;
                }
            }
            Err(eax) => break eax,
        }
    };
    cx.write(|m: &mut dyn GuestMemory| m.set_u32(at + layout::UNITS, units))?;
    Ok(eax)
}

/// How `0x13d370` picks between two windows that both fit
/// ([`layout::POLICY`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// 0: the window with the youngest block, then the shorter.
    Youngest,
    /// 1: `0x13d320`: ages capped at 300 stamps, more than 150 apart
    /// decide; within that, the shorter.
    Banded,
    /// Any other: the least length times age.
    Weighted,
}

impl Policy {
    pub fn from_word(w: u32) -> Self {
        match w {
            0 => Self::Youngest,
            1 => Self::Banded,
            _ => Self::Weighted,
        }
    }
}

/// A run of spans from one start: the block before it, the greatest
/// stamp in it, its first unit and its length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Window {
    prev: u32,
    age: u32,
    start: i32,
    length: i32,
}

/// Whether `w` beats `best` under `policy` (`0x13d5c4..0x13d624`).
fn better(policy: Policy, stamp: u32, w: &Window, best: &Window) -> bool {
    match policy {
        Policy::Youngest => w.age < best.age || (w.age == best.age && w.length < best.length),
        Policy::Banded => {
            let c = stamp.wrapping_sub(w.age).min(300) as i32;
            let b = stamp.wrapping_sub(best.age).min(300) as i32;
            if c + 150 < b {
                false
            } else if c > b + 150 {
                true
            } else {
                w.length < best.length
            }
        }
        Policy::Weighted => {
            let c = stamp.wrapping_sub(w.age) as i32;
            let b = stamp.wrapping_sub(best.age) as i32;
            best.length.wrapping_mul(c) > w.length.wrapping_mul(b)
        }
    }
}

/// One span of the address walk: a gap, or a block.
enum Span {
    /// The free units before the next block or the end: the walk moves to
    /// `to`.
    Gap { length: i32, to: i32 },
    /// A block at the walk's position.
    Block { handle: u32, rec: u32, length: i32, age: u32, data: u32 },
}

/// What a fail leaves: the bound of the priority asked lowered to the
/// request when the priority was not clamped (`0x13d40c`).
fn fail(m: &mut dyn GuestMemory, at: u32, priority: u32, clamped: u32, units: i32) -> R<u32> {
    if priority == clamped {
        let bound = at + layout::BOUNDS + 4 * clamped;
        let b = m.i32(bound)?;
        m.set_i32(bound, b.min(units))?;
    }
    Ok(NONE)
}

/// `0x13d370` (`stdcall (record, bytes, priority)`, `ret 0xc`): a block of
/// `bytes` rounded up to whole units, its handle or none.
///
/// A request at or past its priority's bound fails at once (priority 0
/// always searches). The walk goes through the blocks in address order
/// and keeps up to 255 windows, one opened at each span; a span extends
/// every open window, a window that reaches the request is closed and
/// offered as the best (the first always, then by [`Policy`]), and a
/// locked block (the locked test said so, or its stamp plus the priority
/// reaches the present stamp) closes them all. The oldest block not
/// locked is kept for eviction. The best window's blocks are released
/// in index order; when the array is full the oldest is released too;
/// then a new datum is linked after the window's block before, with the
/// request's units and the present stamp. No window, or no datum: the
/// fail.
pub async fn allocate(
    cx: &Cx,
    natives: &[(u32, Native)],
    at: u32,
    bytes: u32,
    priority: u32,
    base: u32,
) -> Result<u32, EntryError> {
    let clamped = if (priority as i32) < 0 { 0 } else { priority.min(PRIORITY_MAX) };
    let (units, bound) = cx.read(|m: &dyn GuestMemory| -> R<(i32, i32)> {
        let shift = m.u32(at + layout::SHIFT)? & 31;
        let mut units = (bytes as i32) >> shift;
        if bytes & ((1u32 << shift).wrapping_sub(1)) != 0 {
            units = units.wrapping_add(1);
        }
        Ok((units, m.i32(at + layout::BOUNDS + 4 * clamped)?))
    })?;
    if units >= bound && clamped > 0 {
        return Ok(NONE);
    }
    let (total, mut cur) = cx.read(|m: &dyn GuestMemory| -> R<(i32, u32)> { Ok((m.i32(at + layout::UNITS)?, m.u32(at + layout::FIRST)?)) })?;

    let mut ring = [Window::default(); RING];
    let (mut head, mut tail) = (0usize, 0usize);
    let mut best = Window::default();
    let mut found = false;
    let mut evict = NONE;
    let mut evict_stamp = 0u32;
    let mut prev = NONE;
    let mut pos = 0i32;
    let mut walking = total > 0;
    while walking {
        let next = (tail + 1) % RING;
        if next != head {
            ring[tail] = Window { prev, age: 0, start: pos, length: 0 };
            tail = next;
        }
        let span = if cur == NONE {
            Span::Gap { length: total.wrapping_sub(pos), to: total }
        } else {
            cx.read(|m: &dyn GuestMemory| -> R<Span> {
                let data = m.u32(m.u32(at + layout::BLOCKS)? + 0x44)?;
                let rec = block_in(data, cur);
                let start = m.i32(rec + block::START)?;
                Ok(if start != pos {
                    Span::Gap { length: start.wrapping_sub(pos), to: start }
                } else {
                    Span::Block { handle: cur, rec, length: m.i32(rec + block::UNITS)?, age: m.u32(rec + block::STAMP)?, data }
                })
            })?
        };
        let (length, age) = match span {
            Span::Gap { length, to } => {
                pos = to;
                (length, 0)
            }
            Span::Block { handle, rec, length, age, data } => {
                let test = cx.read(|m: &dyn GuestMemory| m.u32(at + layout::LOCKED))?;
                let mut locked = false;
                if test != 0 {
                    let call = GuestCall::new(test)
                        .eax(test)
                        .ecx(data)
                        .edx(age)
                        .ebx(pos as u32)
                        .esi(rec)
                        .edi(handle)
                        .args([handle])
                        .reserve(base + 0x1064);
                    locked = call_back(cx, natives, call, handle).await? as u8 != 0;
                }
                let (stamp, present, after, units_now, start_now) = cx.read(|m: &dyn GuestMemory| -> R<(u32, u32, u32, i32, i32)> {
                    Ok((
                        m.u32(rec + block::STAMP)?,
                        m.u32(at + layout::STAMP)?,
                        m.u32(rec + block::NEXT)?,
                        m.i32(rec + block::UNITS)?,
                        m.i32(rec + block::START)?,
                    ))
                })?;
                if priority.wrapping_add(stamp) >= present {
                    locked = true;
                } else if !locked && (evict == NONE || stamp < evict_stamp) {
                    evict = handle;
                    evict_stamp = stamp;
                }
                prev = handle;
                pos = units_now.wrapping_add(start_now);
                cur = after;
                if locked {
                    head = tail;
                    walking = pos < total;
                    continue;
                }
                (length, age)
            }
        };
        if head != tail {
            let (policy, present) = cx.read(|m: &dyn GuestMemory| -> R<(Policy, u32)> {
                Ok((Policy::from_word(m.u32(at + layout::POLICY)?), m.u32(at + layout::STAMP)?))
            })?;
            let mut i = head;
            loop {
                let w = &mut ring[i];
                if age > w.age {
                    w.age = age;
                }
                w.length = w.length.wrapping_add(length);
                if w.length >= units {
                    if !found || better(policy, present, w, &best) {
                        best = *w;
                        found = true;
                    }
                    head = (head + 1) % RING;
                }
                i = (i + 1) % RING;
                if i == tail {
                    break;
                }
            }
        }
        walking = pos < total;
    }
    if !found {
        return Ok(cx.write(|m: &mut dyn GuestMemory| fail(m, at, priority, clamped, units))?);
    }

    // `0x13d68e`: every block over the window released, in index order.
    let array = cx.read(|m: &dyn GuestMemory| m.u32(at + layout::BLOCKS))?;
    let end = units.wrapping_add(best.start);
    let mut i = -1i32;
    loop {
        let from = i.wrapping_add(1);
        let next = cx.read(|m: &dyn GuestMemory| -> R<Option<(i32, u32, i32, i32)>> {
            let Some(slot) = next_live(m, array, from)? else { return Ok(None) };
            let size = m.i32(array + 0x24)?;
            let data = m.u32(array + 0x44)?;
            let rec = (size.wrapping_mul(slot) as u32).wrapping_add(data);
            let handle = u32::from(m.u16(rec)?) << 16 | slot as u32;
            Ok(Some((slot, handle, m.i32(rec + block::START)?, m.i32(rec + block::UNITS)?)))
        })?;
        let Some((slot, handle, start, length)) = next else { break };
        i = slot;
        if start >= end || length.wrapping_add(start) <= best.start {
            continue;
        }
        release(cx, natives, at, handle, base + 0x1068).await?;
    }

    // `0x13d6cc`: a full array gives up its oldest block, the window's
    // block before moving back past it when it is that block.
    let full = cx.read(|m: &dyn GuestMemory| -> R<bool> {
        let array = m.u32(at + layout::BLOCKS)?;
        if m.i32(array + 0x3c)? != m.i32(array + 0x20)? || evict == NONE {
            return Ok(false);
        }
        if best.prev == evict {
            let data = m.u32(array + 0x44)?;
            best.prev = m.u32(block_in(data, evict) + block::PREV)?;
        }
        Ok(true)
    })?;
    if full {
        release(cx, natives, at, evict, base + 0x1068).await?;
    }

    // `0x13d75f`: the new block, linked after the window's block before.
    Ok(cx.write(|m: &mut dyn GuestMemory| -> R<u32> {
        let p = PagePool::at(at);
        let array = p.blocks(m)?;
        let handle = raw_or_none(DatumArray::at(array).new_datum(m)?);
        if handle == NONE {
            return fail(m, at, priority, clamped, units);
        }
        let data = m.u32(p.blocks(m)? + 0x44)?;
        let rec = block_in(data, handle);
        let before = best.prev;
        if before == NONE {
            let first = m.u32(p.f(layout::FIRST))?;
            m.set_u32(rec + block::PREV, NONE)?;
            if first == NONE {
                m.set_u32(p.f(layout::LAST), handle)?;
            } else {
                m.set_u32(block_in(data, first) + block::PREV, handle)?;
            }
            let first = m.u32(p.f(layout::FIRST))?;
            m.set_u32(rec + block::NEXT, first)?;
            m.set_u32(p.f(layout::FIRST), handle)?;
        } else {
            let after = m.u32(block_in(data, before) + block::NEXT)?;
            if after == NONE {
                let last = m.u32(p.f(layout::LAST))?;
                m.set_u32(rec + block::PREV, last)?;
                m.set_u32(p.f(layout::LAST), handle)?;
            } else {
                let next = block_in(data, after);
                let back = m.u32(next + block::PREV)?;
                m.set_u32(rec + block::PREV, back)?;
                m.set_u32(next + block::PREV, handle)?;
            }
            let data = m.u32(p.blocks(m)? + 0x44)?;
            let before = block_in(data, before);
            let after = m.u32(before + block::NEXT)?;
            m.set_u32(rec + block::NEXT, after)?;
            m.set_u32(before + block::NEXT, handle)?;
        }
        m.set_i32(rec + block::START, best.start)?;
        m.set_i32(rec + block::UNITS, units)?;
        let stamp = m.u32(p.f(layout::STAMP))?;
        m.set_u32(rec + block::STAMP, stamp)?;
        Ok(handle)
    })?)
}

/// A callback: in Rust when an owner answers it, else the guest call.
async fn call_back(cx: &Cx, natives: &[(u32, Native)], call: GuestCall, handle: u32) -> Result<u32, EntryError> {
    if let Some(f) = native(natives, call.target) {
        return Ok(cx.write(|m: &mut dyn GuestMemory| f(m, handle))?);
    }
    Ok(cx.call(call).await?.eax)
}
