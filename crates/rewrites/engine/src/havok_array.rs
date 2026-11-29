//! The base library's array regrowth, `0x002d9160` and `0x002d91d0`, as a stage machine
//! (docs/engine/havok-integrate.md, "The split pass"). An array is `{data, count, capacity}`
//! with the top bit of the capacity set while the storage is borrowed (the inline slots of a stack
//! array, an island's own words).
//!
//! | Retail | Here |
//! |---|---|
//! | `0x002d9160(array, capacity, element)`, cdecl | [`ArrayOp::reserve`] |
//! | `0x002d91d0(array, element)`, cdecl: twice the count, or 1 when it is empty | [`ArrayOp::grow`] |
//!
//! Both take `capacity * element` bytes of class `0x12` from the thread LIFO (`vt[+0x10](bytes,
//! 0x12)`, [`Callee::LifoTake`]), copy `count * element` bytes of the old storage over (`0x002d8db0`:
//! `rep movsd`, then `rep movsb`, forwards), return the old storage through `vt[+0x14](data,
//! (capacity & 0x7fffffff) * element, 0x12)` ([`Callee::LifoGrow`]) unless it was borrowed, and
//! store the new data and capacity. The products are 32-bit. The return value (`eax`) is dead.
//!
//! The stack arrays' constructors and destructors are the same machine ([`ArrayOp::init`],
//! [`ArrayOp::free`]), one per element size:
//!
//! | Retail | Element | Here |
//! |---|---|---|
//! | `0x0030d870(array, n)`, `0x0030d900(array)` | 8 (the pair arrays) | `init(array, n, 8)`, `free(array, 8)` |
//! | `0x0030d9a0(array, n)`, `0x0030da30(array)` | 16 (the agent pass's scratch pairs) | `init(array, n, 16)`, `free(array, 16)` |
//! | `0x00317060(array, n)`, `0x00317100(array)` | 48 (a pair pass's points) | `init(array, n, 48)`, `free(array, 48)` |
//!
//! [`ArrayOp::init`] clears `{0, 0, 0x80000000}`, then a block of `n * element` bytes (16-aligned)
//! from the LIFO (inline, or `vt[+0x24]`) is the storage, borrowed (`+0` and `+0xc` the block, `+8`
//! `n | 0x80000000`, `+0x10` `n`). [`ArrayOp::free`] gives the block back (the cursor steps back, or
//! `vt[+0x28]`), then the storage by `vt[+0x14]` unless the capacity is borrowed. Neither stores
//! anything of the array's afterwards.
//!
//! [`sort_pairs`] is the pair list's sort `0x00372b50`, which the agent pass runs on both of its
//! lists.

use guest_layout::memory::{GuestMemory, MemFault};

use crate::havok_passes::{Block, LIFO, lifo_alloc, lifo_free};
use crate::havok_shell::{Callee, Want};

type R<T> = Result<T, MemFault>;

const CLASS: u32 = 0x12;
const CAPACITY_MASK: u32 = 0x7fff_ffff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The new storage is taken from the LIFO.
    Take,
    /// The storage is here (`eax`): the elements are copied, the old storage returned.
    Copy,
    /// The old storage is back: the words are stored.
    Done,
    /// A stack array is made: its words are cleared and its block taken.
    InitStart,
    /// A stack array's block is taken by `vt[+0x24]` (`eax`).
    InitStore,
    /// A stack array is freed: its block goes back.
    FreeBlock,
    /// The block is back: the storage is released unless it is borrowed.
    FreeStorage,
    /// Nothing is left to do.
    End,
}

/// One regrowth in progress: [`advance`] gives the next call, the first with `eax` 0, then each
/// call's return; `None` is the end.
///
/// [`advance`]: ArrayOp::advance
#[derive(Clone, Debug)]
pub struct ArrayOp {
    array: u32,
    /// The capacity to reach; `None` for the growth, which reads the count.
    capacity: Option<u32>,
    element: u32,
    new: u32,
    stage: Stage,
    /// The element count of a stack array's init.
    n: u32,
}

impl ArrayOp {
    /// `0x002d9160(array, capacity, element)`.
    pub fn reserve(array: u32, capacity: u32, element: u32) -> Self {
        ArrayOp { array, capacity: Some(capacity), element, new: 0, stage: Stage::Take, n: 0 }
    }

    /// `0x002d91d0(array, element)`.
    pub fn grow(array: u32, element: u32) -> Self {
        ArrayOp { array, capacity: None, element, new: 0, stage: Stage::Take, n: 0 }
    }

    /// `0x0030d870(array, n)` (`element` 8), `0x0030d9a0` (16) and `0x00317060` (48): a stack array.
    pub fn init(array: u32, n: u32, element: u32) -> Self {
        ArrayOp { array, capacity: None, element, new: 0, stage: Stage::InitStart, n }
    }

    /// `0x0030d900(array)` (`element` 8), `0x0030da30` (16) and `0x00317100` (48): a stack array freed.
    pub fn free(array: u32, element: u32) -> Self {
        ArrayOp { array, capacity: None, element, new: 0, stage: Stage::FreeBlock, n: 0 }
    }

    /// The next call, or `None` when the array is regrown.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> R<Option<Want>> {
        let array = self.array;
        match self.stage {
            Stage::Take => {
                let capacity = match self.capacity {
                    Some(c) => c,
                    None => {
                        let count = m.u32(array.wrapping_add(4))?;
                        let doubled = count.wrapping_add(count);
                        let c = if count == 0 { 1 } else { doubled };
                        self.capacity = Some(c);
                        c
                    }
                };
                let lifo = m.u32(LIFO)?;
                let table = m.u32(lifo)?;
                let target = m.u32(table.wrapping_add(0x10))?;
                self.stage = Stage::Copy;
                Ok(Some(Want::new(Callee::LifoTake).ecx(lifo).args(&[capacity.wrapping_mul(self.element), CLASS]).at(target)))
            }
            Stage::Copy => {
                self.new = eax;
                let count = m.u32(array.wrapping_add(4))?;
                let old = m.u32(array)?;
                copy_forward(m, eax, old, count.wrapping_mul(self.element))?;
                let word = m.u32(array.wrapping_add(8))?;
                self.stage = Stage::Done;
                if (word as i32) >= 0 {
                    let lifo = m.u32(LIFO)?;
                    let table = m.u32(lifo)?;
                    let target = m.u32(table.wrapping_add(0x14))?;
                    let storage = m.u32(array)?;
                    let bytes = (word & CAPACITY_MASK).wrapping_mul(self.element);
                    return Ok(Some(Want::new(Callee::LifoGrow).ecx(lifo).args(&[storage, bytes, CLASS]).at(target)));
                }
                self.finish(m)
            }
            Stage::Done => self.finish(m),
            Stage::InitStart => {
                m.set_u32(array, 0)?;
                m.set_u32(array.wrapping_add(4), 0)?;
                m.set_u32(array.wrapping_add(8), 0x8000_0000)?;
                let bytes = self.n.wrapping_mul(self.element).wrapping_add(15) & !15;
                self.stage = Stage::End;
                match lifo_alloc(m, bytes)? {
                    Block::Here(block) => {
                        self.store_block(m, block)?;
                        Ok(None)
                    }
                    Block::Virtual(want) => {
                        self.stage = Stage::InitStore;
                        Ok(Some(want))
                    }
                }
            }
            Stage::InitStore => {
                self.stage = Stage::End;
                self.store_block(m, eax)?;
                Ok(None)
            }
            Stage::FreeBlock => {
                let n = m.u32(array.wrapping_add(0x10))?;
                let block = m.u32(array.wrapping_add(0xc))?;
                let bytes = n.wrapping_mul(self.element).wrapping_add(15) & !15;
                self.stage = Stage::FreeStorage;
                match lifo_free(m, block, bytes)? {
                    Some(want) => Ok(Some(want)),
                    None => self.free_storage(m),
                }
            }
            Stage::FreeStorage => self.free_storage(m),
            Stage::End => Ok(None),
        }
    }

    /// The block is the array's borrowed storage.
    fn store_block(&mut self, m: &mut dyn GuestMemory, block: u32) -> R<()> {
        let (array, n) = (self.array, self.n);
        m.set_u32(array, block)?;
        m.set_u32(array.wrapping_add(0xc), block)?;
        m.set_u32(array.wrapping_add(8), n | 0x8000_0000)?;
        m.set_u32(array.wrapping_add(0x10), n)
    }

    /// `vt[+0x14](storage, capacity * element, 0x12)` unless the capacity is borrowed.
    fn free_storage(&mut self, m: &mut dyn GuestMemory) -> R<Option<Want>> {
        self.stage = Stage::End;
        let word = m.u32(self.array.wrapping_add(8))?;
        if (word as i32) < 0 {
            return Ok(None);
        }
        let lifo = m.u32(LIFO)?;
        let table = m.u32(lifo)?;
        let target = m.u32(table.wrapping_add(0x14))?;
        let storage = m.u32(self.array)?;
        let bytes = (word & CAPACITY_MASK).wrapping_mul(self.element);
        Ok(Some(Want::new(Callee::LifoGrow).ecx(lifo).args(&[storage, bytes, CLASS]).at(target)))
    }

    fn finish(&mut self, m: &mut dyn GuestMemory) -> R<Option<Want>> {
        m.set_u32(self.array, self.new)?;
        m.set_u32(self.array.wrapping_add(8), self.capacity.unwrap_or(0))?;
        self.stage = Stage::Done;
        Ok(None)
    }
}

/// The body virtual `vt[+0x14]` of every body class the game builds (`0x4143bc`, `0x41443c`,
/// `0x415144`, `0x4151c4`, `0x415244`, `0x4152c4`): `0x31aac0`, `mov eax, 0x80; ret`, the bytes the
/// body adds to its island's amount. A body whose slot names another function is a named stop.
pub const BODY_BYTES_ENTRY: u32 = 0x0031_aac0;
/// What [`BODY_BYTES_ENTRY`] returns.
pub const BODY_BYTES: u32 = 0x80;

/// `body->vt[+0x14]()`, inline: [`BODY_BYTES`] when the slot is [`BODY_BYTES_ENTRY`].
pub fn entity_bytes(m: &mut dyn GuestMemory, body: u32) -> Result<u32, MemFault> {
    let table = m.u32(body)?;
    let target = m.u32(table.wrapping_add(0x14))?;
    assert_eq!(target, BODY_BYTES_ENTRY, "physics.bodies: a body's bytes virtual is {target:#x}, not {BODY_BYTES_ENTRY:#x}: no lifted fallback");
    Ok(BODY_BYTES)
}

/// `0x00372b50(pairs, n)`: a list of `n` eight-byte entries, each two pointers to records whose
/// key is the word at `+4`. A first pass puts each entry's two pointers in key order (swapped when
/// the first key is above the second, unsigned); then, for `n` above 1, `0x00372a80(pairs, 0, n - 1)`
/// sorts the entries (a quicksort on the middle entry, ordered by the first key, then the second;
/// the left scan, the right scan and the swap in retail's order, indices signed, keys unsigned,
/// the right half looped and the left recursed). The fourth argument retail passes is dead.
pub fn sort_pairs(m: &mut dyn GuestMemory, pairs: u32, n: u32) -> R<()> {
    if n == 0 {
        return Ok(());
    }
    let slot = |i: i32| pairs.wrapping_add((i as u32).wrapping_mul(8));
    let key = |m: &dyn GuestMemory, pointer: u32| m.u32(pointer.wrapping_add(4));
    if (n as i32) > 0 {
        for i in 0..n as i32 {
            let b = m.u32(slot(i).wrapping_add(4))?;
            let a = m.u32(slot(i))?;
            if key(m, a)? > key(m, b)? {
                m.set_u32(slot(i), b)?;
                m.set_u32(slot(i).wrapping_add(4), a)?;
            }
        }
    }
    if (n as i32) <= 1 {
        return Ok(());
    }
    quicksort(m, pairs, 0, n as i32 - 1)
}

/// `0x00372a80(pairs, lo, hi)`.
fn quicksort(m: &mut dyn GuestMemory, pairs: u32, lo: i32, hi: i32) -> R<()> {
    let slot = |i: i32| pairs.wrapping_add((i as u32).wrapping_mul(8));
    let key = |m: &dyn GuestMemory, pointer: u32| m.u32(pointer.wrapping_add(4));
    let mut lo = lo;
    loop {
        let (mut i, mut j) = (lo, hi);
        let mid = (lo.wrapping_add(hi)) >> 1;
        let pivot = (m.u32(slot(mid))?, m.u32(slot(mid).wrapping_add(4))?);
        loop {
            // The left scan: entries below the pivot (first key, then second).
            let pivot_key = key(m, pivot.0)?;
            loop {
                let first = key(m, m.u32(slot(i))?)?;
                if first < pivot_key {
                    i = i.wrapping_add(1);
                } else if first != pivot_key {
                    break;
                } else if key(m, m.u32(slot(i).wrapping_add(4))?)? < key(m, pivot.1)? {
                    i = i.wrapping_add(1);
                } else {
                    break;
                }
            }
            // The right scan: entries above the pivot.
            loop {
                let first = key(m, m.u32(slot(j))?)?;
                if pivot_key < first {
                    j = j.wrapping_sub(1);
                } else if pivot_key != first {
                    break;
                } else if key(m, pivot.1)? < key(m, m.u32(slot(j).wrapping_add(4))?)? {
                    j = j.wrapping_sub(1);
                } else {
                    break;
                }
            }
            if j < i {
                break;
            }
            if j != i {
                let (a0, a1) = (m.u32(slot(i))?, m.u32(slot(i).wrapping_add(4))?);
                let (b0, b1) = (m.u32(slot(j))?, m.u32(slot(j).wrapping_add(4))?);
                m.set_u32(slot(j), a0)?;
                m.set_u32(slot(j).wrapping_add(4), a1)?;
                m.set_u32(slot(i), b0)?;
                m.set_u32(slot(i).wrapping_add(4), b1)?;
            }
            j = j.wrapping_sub(1);
            i = i.wrapping_add(1);
            if i > j {
                break;
            }
        }
        if lo < j {
            quicksort(m, pairs, lo, j)?;
        }
        if i < hi {
            lo = i;
            continue;
        }
        return Ok(());
    }
}

/// `0x002d8db0(dst, src, n)`: `n / 4` words, then `n % 4` bytes, front to back.
fn copy_forward(m: &mut dyn GuestMemory, dst: u32, src: u32, n: u32) -> R<()> {
    let words = n >> 2;
    for i in 0..words {
        let at = i.wrapping_mul(4);
        let v = m.u32(src.wrapping_add(at))?;
        m.set_u32(dst.wrapping_add(at), v)?;
    }
    for i in (words << 2)..n {
        let v = m.u8(src.wrapping_add(i))?;
        m.set_u8(dst.wrapping_add(i), v)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const PAGE: u32 = 0x0061_0000;
    const ARRAY: u32 = PAGE;
    const OLD: u32 = PAGE + 0x100;
    const NEW: u32 = PAGE + 0x400;
    const OBJECT: u32 = PAGE + 0x80;
    const TABLE: u32 = PAGE + 0xc0;
    const TAKE: u32 = 0x0071_0010;
    const GROW: u32 = 0x0071_0014;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(PAGE, 0x1000);
        g.map(LIFO & !0xfff, 0x1000);
        g.put_u32(LIFO, OBJECT).put_u32(OBJECT, TABLE).put_u32(TABLE + 0x10, TAKE).put_u32(TABLE + 0x14, GROW);
        g
    }

    fn drive(g: &mut FakeGuest, mut op: ArrayOp) -> Vec<Want> {
        let (mut calls, mut eax) = (Vec::new(), 0);
        while let Some(want) = op.advance(g, eax).unwrap() {
            eax = NEW;
            calls.push(want);
        }
        calls
    }

    /// A reserve over owned storage takes the block, copies the elements, returns the old
    /// storage by its capacity and stores the new words.
    #[test]
    fn reserve_copies_and_returns_the_old_storage() {
        let mut g = guest();
        g.put_u32(ARRAY, OLD).put_u32(ARRAY + 4, 3).put_u32(ARRAY + 8, 5);
        for k in 0..12 {
            g.put_u8(OLD + k, 0x10 + k as u8);
        }
        let calls = drive(&mut g, ArrayOp::reserve(ARRAY, 8, 4));
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[0].callee, calls[0].target, calls[0].ecx, calls[0].args.clone()), (Callee::LifoTake, TAKE, Some(OBJECT), vec![32, 0x12]));
        assert_eq!((calls[1].callee, calls[1].target, calls[1].args.clone()), (Callee::LifoGrow, GROW, vec![OLD, 20, 0x12]));
        assert_eq!((g.u32(ARRAY).unwrap(), g.u32(ARRAY + 4).unwrap(), g.u32(ARRAY + 8).unwrap()), (NEW, 3, 8));
        assert_eq!(g.u8(NEW + 11).unwrap(), 0x1b);
    }

    /// Borrowed storage is not returned; the growth doubles the count, or makes one slot.
    #[test]
    fn grow_doubles_the_count_and_keeps_borrowed_storage() {
        let mut g = guest();
        g.put_u32(ARRAY, OLD).put_u32(ARRAY + 4, 3).put_u32(ARRAY + 8, 0x8000_0003);
        let calls = drive(&mut g, ArrayOp::grow(ARRAY, 8));
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].args, vec![48, 0x12]);
        assert_eq!((g.u32(ARRAY).unwrap(), g.u32(ARRAY + 8).unwrap()), (NEW, 6));
        g.put_u32(ARRAY + 4, 0);
        let calls = drive(&mut g, ArrayOp::grow(ARRAY, 4));
        assert_eq!(calls[0].args, vec![4, 0x12]);
        assert_eq!(g.u32(ARRAY + 8).unwrap(), 1);
    }

    /// A stack array takes its block from the cursor when it fits, and by `vt[+0x24]` when it
    /// does not; freeing it steps the cursor back (or releases the block), then returns the
    /// storage unless it is borrowed.
    #[test]
    fn stack_array_init_and_free() {
        let mut g = guest();
        g.put_u32(TABLE + 0x24, 0x0071_0024).put_u32(TABLE + 0x28, 0x0071_0028);
        g.put_u32(OBJECT + 8, 0x0062_0000).put_u32(OBJECT + 0xc, 0x100).put_u32(OBJECT + 0x14, 0x1234);
        // Inline: 3 elements of 8 bytes round up to 32.
        let calls = drive(&mut g, ArrayOp::init(ARRAY, 3, 8));
        assert!(calls.is_empty());
        assert_eq!((g.u32(OBJECT + 8).unwrap(), g.u32(OBJECT + 0xc).unwrap()), (0x0062_0020, 0xe0));
        assert_eq!((g.u32(ARRAY).unwrap(), g.u32(ARRAY + 4).unwrap(), g.u32(ARRAY + 8).unwrap()), (0x0062_0000, 0, 0x8000_0003));
        assert_eq!((g.u32(ARRAY + 0xc).unwrap(), g.u32(ARRAY + 0x10).unwrap()), (0x0062_0000, 3));
        // Free: not the cursor's own block, so the cursor steps back; the storage is borrowed.
        let calls = drive(&mut g, ArrayOp::free(ARRAY, 8));
        assert!(calls.is_empty());
        assert_eq!((g.u32(OBJECT + 8).unwrap(), g.u32(OBJECT + 0xc).unwrap()), (0x0062_0000, 0x100));
        // Past the block: `vt[+0x24]` answers (`eax` = NEW), and the block is the storage.
        g.put_u32(OBJECT + 0xc, 8);
        let calls = drive(&mut g, ArrayOp::init(ARRAY, 3, 8));
        assert_eq!(calls.len(), 1);
        assert_eq!((calls[0].callee, calls[0].target, calls[0].args.clone()), (Callee::LifoBlock, 0x0071_0024, vec![32]));
        assert_eq!((g.u32(ARRAY).unwrap(), g.u32(ARRAY + 8).unwrap()), (NEW, 0x8000_0003));
        // The block is the cursor's own (`+0x14`): `vt[+0x28]`; owned storage is then returned.
        g.put_u32(OBJECT + 0x14, NEW).put_u32(ARRAY + 8, 5).put_u32(ARRAY, OLD);
        let calls = drive(&mut g, ArrayOp::free(ARRAY, 8));
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[0].callee, calls[0].target, calls[0].args.clone()), (Callee::LifoRelease, 0x0071_0028, vec![NEW, 32]));
        assert_eq!((calls[1].callee, calls[1].args.clone()), (Callee::LifoGrow, vec![OLD, 40, 0x12]));
        // Nothing for a zero count.
        g.put_u32(ARRAY + 0x10, 0).put_u32(ARRAY + 8, 0x8000_0000);
        assert!(drive(&mut g, ArrayOp::free(ARRAY, 8)).is_empty());
    }

    /// The sort orders each entry's two pointers by key, then the entries by first key and second.
    #[test]
    fn sort_pairs_orders_the_entries() {
        let mut g = guest();
        let (records, list) = (PAGE + 0x600, PAGE + 0x800);
        let keys = [9u32, 3, 7, 3, 3, 8, 1, 0xffff_fff0, 5, 3, 7, 2];
        for (k, key) in keys.into_iter().enumerate() {
            g.put_u32(records + 8 * k as u32 + 4, key);
        }
        // Six entries, each two record pointers.
        for k in 0..12u32 {
            g.put_u32(list + 4 * k, records + 8 * k);
        }
        sort_pairs(&mut g, list, 6).unwrap();
        let key = |g: &FakeGuest, at: u32| g.u32(g.u32(at).unwrap() + 4).unwrap();
        let mut last = (0u32, 0u32);
        for k in 0..6u32 {
            let (a, b) = (key(&g, list + 8 * k), key(&g, list + 8 * k + 4));
            assert!(a <= b, "entry {k}: {a} above {b}");
            assert!(last <= (a, b), "entry {k} out of order");
            last = (a, b);
        }
        // Every record is still there once.
        let mut seen: Vec<u32> = (0..12u32).map(|k| g.u32(list + 4 * k).unwrap()).collect();
        seen.sort();
        assert_eq!(seen, (0..12u32).map(|k| records + 8 * k).collect::<Vec<_>>());
        // Nothing for no entries.
        sort_pairs(&mut g, list, 0).unwrap();
    }
}
