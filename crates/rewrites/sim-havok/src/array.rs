//! Havok's array header: data pointer, count, then capacity with bit 31
//! set when the array does not own its data (docs/rewrites/sim-havok/havok-runtime.md).
//! `grow` is `0x002d91d0` (cdecl: header, element size).

use crate::layout::{ARRAY_CAPACITY, ARRAY_COUNT, ARRAY_DATA, ARRAY_NOT_OWNED, MEMORY_SYSTEM};
use crate::mem::{Journal, System};
use crate::view::{Fault, GuestRead};

/// The memory system's dispatcher slots `0x002d9160` and `0x002d91d0` call
/// (allocate with class `0x12`, free), and the bodies the allocator model
/// transcribes (`mem::System`).
const ALLOCATE_SLOT: u32 = 0x10;
const ALLOCATE: u32 = 0x0014_72c0;
const FREE_SLOT: u32 = 0x14;
const FREE: u32 = 0x0014_7320;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub data: u32,
    pub count: u32,
    /// The raw word, flag included.
    pub capacity: u32,
}

impl Header {
    pub fn read(m: &impl GuestRead, at: u32) -> Result<Self, Fault> {
        Ok(Self {
            data: m.u32(at + ARRAY_DATA)?,
            count: m.u32(at + ARRAY_COUNT)?,
            capacity: m.u32(at + ARRAY_CAPACITY)?,
        })
    }

    /// The array frees its data when it grows.
    pub fn owned(&self) -> bool {
        self.capacity & ARRAY_NOT_OWNED == 0
    }

    pub fn slots(&self) -> u32 {
        self.capacity & !ARRAY_NOT_OWNED
    }

    /// What `0x002d91d0` does: allocate twice the *count* (one when it is
    /// empty) elements, copy `count` of them, free the old data if owned
    /// (sized by its capacity), then store the new pointer and capacity,
    /// which clears the flag. The allocation and the free go through the
    /// memory system with class `0x12`.
    pub fn grow(&self, element: u32) -> Grow {
        let capacity = if self.count == 0 { 1 } else { self.count.wrapping_mul(2) };
        Grow {
            capacity,
            allocate: capacity.wrapping_mul(element),
            copy: self.count.wrapping_mul(element),
            free: self.owned().then(|| (self.data, self.slots().wrapping_mul(element))),
        }
    }
}

impl Header {
    /// What `0x002d9160` does: allocate `capacity` elements, copy `count`
    /// of them, free the old data if owned, then store the new pointer
    /// and capacity (the flag cleared).
    pub fn reserve(&self, capacity: u32, element: u32) -> Grow {
        Grow {
            capacity,
            allocate: capacity.wrapping_mul(element),
            copy: self.count.wrapping_mul(element),
            free: self.owned().then(|| (self.data, self.slots().wrapping_mul(element))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grow {
    pub capacity: u32,
    pub allocate: u32,
    pub copy: u32,
    /// The old (pointer, bytes), freed after the copy.
    pub free: Option<(u32, u32)>,
}

fn header(j: &Journal, array: u32) -> Option<Header> {
    Some(Header {
        data: j.get(array.wrapping_add(ARRAY_DATA))?,
        count: j.get(array.wrapping_add(ARRAY_COUNT))?,
        capacity: j.get(array.wrapping_add(ARRAY_CAPACITY))?,
    })
}

/// `rep movsd` then `rep movsb`, forward, between blocks that do not
/// overlap.
fn copy(j: &mut Journal, from: u32, to: u32, bytes: u32) -> Option<()> {
    let words = bytes / 4;
    for i in 0..words {
        let w = j.get(from.wrapping_add(4 * i))?;
        j.put(to.wrapping_add(4 * i), w)?;
    }
    for i in 4 * words..bytes {
        let b = j.byte(from.wrapping_add(i))?;
        crate::deactivation::put_byte(j, to.wrapping_add(i), b)?;
    }
    Some(())
}

/// `grow` on a journal: the block from the allocator model, the data
/// copied, the old data freed when owned, then the header's pointer and
/// capacity. `None` off the allocator model: the memory system's
/// dispatcher is not the one transcribed, or the pool has no room.
fn apply(j: &mut Journal, array: u32, h: Header, grow: Grow) -> Option<u32> {
    let system = j.get(MEMORY_SYSTEM)?;
    let table = j.get(system)?;
    if j.get(table.wrapping_add(ALLOCATE_SLOT))? != ALLOCATE || j.get(table.wrapping_add(FREE_SLOT))? != FREE {
        return None;
    }
    let pools = System::read(j)?;
    let block = pools.allocate(j, grow.allocate)?;
    if block == 0 {
        return None;
    }
    copy(j, h.data, block, grow.copy)?;
    if let Some((old, bytes)) = grow.free {
        pools.free(j, old, bytes)?;
    }
    j.put(array.wrapping_add(ARRAY_DATA), block)?;
    j.put(array.wrapping_add(ARRAY_CAPACITY), grow.capacity)?;
    Some(block)
}

/// `0x002d91d0(array, element)` on a journal, the array's count current:
/// twice the count (one when empty) elements. The new block.
pub fn expand(j: &mut Journal, array: u32, element: u32) -> Option<u32> {
    let h = header(j, array)?;
    apply(j, array, h, h.grow(element))
}

/// `0x002d9160(array, capacity, element)` on a journal: the array grown
/// to `capacity` elements. The new block.
pub fn reserve(j: &mut Journal, array: u32, capacity: u32, element: u32) -> Option<u32> {
    let h = header(j, array)?;
    apply(j, array, h, h.reserve(capacity, element))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::Bytes;

    #[test]
    fn grow_doubles_the_count_and_frees_only_owned_data() {
        let mut m = Bytes::default();
        m.put_u32(0x10, 0x5000);
        m.put_u32(0x14, 3);
        m.put_u32(0x18, 4);
        let h = Header::read(&m, 0x10).unwrap();
        assert_eq!(
            h.grow(8),
            Grow { capacity: 6, allocate: 48, copy: 24, free: Some((0x5000, 32)) }
        );
        m.put_u32(0x18, 4 | ARRAY_NOT_OWNED);
        let h = Header::read(&m, 0x10).unwrap();
        assert!(!h.owned());
        assert_eq!(h.grow(8).free, None);
        m.put_u32(0x14, 0);
        assert_eq!(Header::read(&m, 0x10).unwrap().grow(4).capacity, 1);
    }

    #[test]
    fn reserve_takes_the_requested_capacity_and_frees_only_owned_data() {
        let mut m = Bytes::default();
        m.put_u32(0x10, 0x5000);
        m.put_u32(0x14, 3);
        m.put_u32(0x18, 4);
        let h = Header::read(&m, 0x10).unwrap();
        assert_eq!(h.reserve(9, 0x20), Grow { capacity: 9, allocate: 0x120, copy: 0x60, free: Some((0x5000, 0x80)) });
        m.put_u32(0x18, 4 | ARRAY_NOT_OWNED);
        assert_eq!(Header::read(&m, 0x10).unwrap().reserve(9, 0x20).free, None);
    }
}
