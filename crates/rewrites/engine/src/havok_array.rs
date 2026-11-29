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
//! The stack array's two functions are the same machine ([`ArrayOp::init`], [`ArrayOp::free`]):
//!
//! | Retail | Here |
//! |---|---|
//! | `0x0030d870(array, n)`, thiscall, a stack array of eight-byte elements | [`ArrayOp::init`]: `{0, 0, 0x80000000}`, then a block of `n * 8` bytes (16-aligned) from the LIFO (inline, or `vt[+0x24]`) is the storage, borrowed (`+0` and `+0xc` the block, `+8` `n \| 0x80000000`, `+0x10` `n`) |
//! | `0x0030d900(array)`, thiscall | [`ArrayOp::free`]: the block goes back (the cursor steps back, or `vt[+0x28]`), then the storage by `vt[+0x14]` unless the capacity is borrowed |
//!
//! Neither stores anything of the array's afterwards.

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

    /// `0x0030d870(array, n)`: a stack array of eight-byte elements.
    pub fn init(array: u32, n: u32) -> Self {
        ArrayOp { array, capacity: None, element: 8, new: 0, stage: Stage::InitStart, n }
    }

    /// `0x0030d900(array)`: the stack array of eight-byte elements is freed.
    pub fn free(array: u32) -> Self {
        ArrayOp { array, capacity: None, element: 8, new: 0, stage: Stage::FreeBlock, n: 0 }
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
        let calls = drive(&mut g, ArrayOp::init(ARRAY, 3));
        assert!(calls.is_empty());
        assert_eq!((g.u32(OBJECT + 8).unwrap(), g.u32(OBJECT + 0xc).unwrap()), (0x0062_0020, 0xe0));
        assert_eq!((g.u32(ARRAY).unwrap(), g.u32(ARRAY + 4).unwrap(), g.u32(ARRAY + 8).unwrap()), (0x0062_0000, 0, 0x8000_0003));
        assert_eq!((g.u32(ARRAY + 0xc).unwrap(), g.u32(ARRAY + 0x10).unwrap()), (0x0062_0000, 3));
        // Free: not the cursor's own block, so the cursor steps back; the storage is borrowed.
        let calls = drive(&mut g, ArrayOp::free(ARRAY));
        assert!(calls.is_empty());
        assert_eq!((g.u32(OBJECT + 8).unwrap(), g.u32(OBJECT + 0xc).unwrap()), (0x0062_0000, 0x100));
        // Past the block: `vt[+0x24]` answers (`eax` = NEW), and the block is the storage.
        g.put_u32(OBJECT + 0xc, 8);
        let calls = drive(&mut g, ArrayOp::init(ARRAY, 3));
        assert_eq!(calls.len(), 1);
        assert_eq!((calls[0].callee, calls[0].target, calls[0].args.clone()), (Callee::LifoBlock, 0x0071_0024, vec![32]));
        assert_eq!((g.u32(ARRAY).unwrap(), g.u32(ARRAY + 8).unwrap()), (NEW, 0x8000_0003));
        // The block is the cursor's own (`+0x14`): `vt[+0x28]`; owned storage is then returned.
        g.put_u32(OBJECT + 0x14, NEW).put_u32(ARRAY + 8, 5).put_u32(ARRAY, OLD);
        let calls = drive(&mut g, ArrayOp::free(ARRAY));
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[0].callee, calls[0].target, calls[0].args.clone()), (Callee::LifoRelease, 0x0071_0028, vec![NEW, 32]));
        assert_eq!((calls[1].callee, calls[1].args.clone()), (Callee::LifoGrow, vec![OLD, 40, 0x12]));
        // Nothing for a zero count.
        g.put_u32(ARRAY + 0x10, 0).put_u32(ARRAY + 8, 0x8000_0000);
        assert!(drive(&mut g, ArrayOp::free(ARRAY)).is_empty());
    }
}
