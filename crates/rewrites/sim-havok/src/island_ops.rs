//! The island bookkeeping the integrate phase calls (docs/rewrites/sim-havok/havok-integrate.md,
//! "Island bookkeeping"): the release of a pending entity `0x0030d400`,
//! the deactivation of an island `0x0030cc60` and its listener walk
//! `0x00318620`, the islands to deactivate first `0x0030ce20`, the removal
//! of an island with no entity from the split pass `0x0030e720` (its
//! destructor `0x00317fe0`), and the listener arrays' null compaction
//! (`0x00318830`, `0x00318700`). All run on a [`Journal`].
//!
//! A listener that is not null is guest code: the walks decline with
//! [`Fallback::Listener`] before anything is applied. A released object
//! whose reference count reaches zero goes to `0x00279740` and its
//! virtual destructor, which the model does not cover: [`Fallback::Pending`].
use crate::array::Header;
use crate::integrate_phase::{Fallback, MAX_ISLANDS};
use crate::mem::{Journal, System};

/// The memory system's dispatcher slots `0x002d91d0` and the island
/// destructor call (allocate with class `0x12`, free), and the bodies the
/// model transcribes.
const ALLOCATE_SLOT: u32 = 0x10;
const ALLOCATE: u32 = 0x0014_72c0;
const FREE_SLOT: u32 = 0x14;
const FREE: u32 = 0x0014_7320;
const MEMORY_SYSTEM: u32 = crate::layout::MEMORY_SYSTEM;
const CAPACITY_MASK: u32 = 0x7fff_ffff;

/// The world's active and inactive island arrays (data, count, capacity).
pub const WORLD_ACTIVE: u32 = 0x08;
pub const WORLD_INACTIVE: u32 = 0x14;
/// The world's island deactivation listeners (`0x00318620`): data, count.
pub const WORLD_DEACTIVATION_LISTENERS: u32 = 0x78;
/// The world's per-island listeners (`0x00318830`) and step listeners
/// (`0x00318700`): data, count.
pub const WORLD_ISLAND_LISTENERS_DATA: u32 = 0x9c;
pub const WORLD_STEP_LISTENERS_DATA: u32 = 0x84;
/// The islands to deactivate first: data, count.
pub const WORLD_DEACTIVATE_LIST: u32 = 0x108;
/// The entities to release: data, count.
pub const WORLD_RELEASE_LIST: u32 = 0x114;

/// An island's index in its array, and its active byte.
pub const ISLAND_INDEX: u32 = 0x24;
pub const ISLAND_ACTIVE: u32 = 0x29;
/// An entity's island, and its listener array (data, count).
pub const ENTITY_ISLAND: u32 = 0x44;
pub const ENTITY_LISTENERS: u32 = 0x70;
/// An entity's three arrays the release compacts (data, count, capacity).
pub const ENTITY_RELEASE_ARRAYS: [u32; 3] = [0x7c, 0x88, 0x94];
/// The reference count of any of the objects above: a word at `+6`.
pub const REFERENCE_COUNT: u32 = 6;

/// The island vtable, its destructor, and the base vtable the destructor
/// leaves behind.
pub const ISLAND_VTABLE: u32 = 0x0041_4fd0;
pub const ISLAND_DESTRUCTOR: u32 = 0x0031_7fe0;
const ISLAND_BASE_VTABLE: u32 = 0x0045_2c30;
const ISLAND_SUBOBJECT_VTABLE: u32 = 0x0041_387c;
/// The island's size word and the arrays its destructor frees, as
/// (capacity, data, element shift) in the destructor's order.
const ISLAND_SIZE: u32 = 0x04;
const ISLAND_SUBOBJECT: u32 = 0x1c;
const ISLAND_FREES: [(u32, u32, u32); 7] =
    [(0x94, 0x8c, 3), (0x88, 0x80, 3), (0x7c, 0x74, 3), (0x70, 0x68, 4), (0x60, 0x58, 2), (0x54, 0x4c, 2), (0x44, 0x3c, 2)];

fn word(j: &Journal, at: u32) -> Result<u32, Fallback> {
    j.get(at).ok_or(Fallback::Memory)
}

fn put(j: &mut Journal, at: u32, v: u32) -> Result<(), Fallback> {
    j.put(at, v).ok_or(Fallback::Memory)
}

/// The signed count of an array a loop walks, bounded like the island
/// count.
fn count(j: &Journal, at: u32) -> Result<i32, Fallback> {
    let n = word(j, at)? as i32;
    if n > MAX_ISLANDS as i32 { Err(Fallback::Memory) } else { Ok(n) }
}

/// The dispatcher with the two slots the model transcribes, and its pools.
fn memory(j: &Journal) -> Result<System, Fallback> {
    let system = word(j, MEMORY_SYSTEM)?;
    let table = word(j, system)?;
    if word(j, table.wrapping_add(ALLOCATE_SLOT))? != ALLOCATE || word(j, table.wrapping_add(FREE_SLOT))? != FREE {
        return Err(Fallback::Memory);
    }
    System::read(j).ok_or(Fallback::Memory)
}

/// `0x002d91d0(array, 4)` on the journal: twice the count (one when
/// empty), the old words copied, the old data freed when owned, then the
/// header's data and capacity.
fn expand(j: &mut Journal, array: u32) -> Result<(), Fallback> {
    let pools = memory(j)?;
    let header = Header { data: word(j, array)?, count: word(j, array + 4)?, capacity: word(j, array + 8)? };
    let grow = header.grow(4);
    let block = pools.allocate(j, grow.allocate).ok_or(Fallback::Memory)?;
    if block == 0 {
        return Err(Fallback::Memory);
    }
    for at in (0..grow.copy).step_by(4) {
        let w = word(j, header.data.wrapping_add(at))?;
        put(j, block.wrapping_add(at), w)?;
    }
    if let Some((old, bytes)) = grow.free {
        pools.free(j, old, bytes).ok_or(Fallback::Memory)?;
    }
    put(j, array, block)?;
    put(j, array + 8, grow.capacity)
}

/// The append every caller inlines: grow when the count equals the
/// capacity, store, count up.
fn append(j: &mut Journal, array: u32, value: u32) -> Result<(), Fallback> {
    if word(j, array + 4)? == word(j, array + 8)? & CAPACITY_MASK {
        expand(j, array)?;
    }
    let (n, data) = (word(j, array + 4)?, word(j, array)?);
    put(j, data.wrapping_add(n.wrapping_mul(4)), value)?;
    put(j, array + 4, n.wrapping_add(1))
}

/// The null compaction every listener walk ends with (`0x00318700`,
/// `0x00318830`, `0x00318620`): from the last entry, a null one shifts the
/// ones above it down and the count falls.
pub fn drop_nulls(j: &mut Journal, data_at: u32, count_at: u32) -> Result<(), Fallback> {
    let mut at = count(j, count_at)?.wrapping_sub(1);
    while at >= 0 {
        if word(j, word(j, data_at)?.wrapping_add(4 * at as u32))? == 0 {
            let n = (word(j, count_at)? as i32).wrapping_sub(1);
            put(j, count_at, n as u32)?;
            let mut k = at;
            if at < n {
                loop {
                    let data = word(j, data_at)?;
                    let next = word(j, data.wrapping_add(4 * k as u32 + 4))?;
                    put(j, data.wrapping_add(4 * k as u32), next)?;
                    k += 1;
                    if k >= word(j, count_at)? as i32 {
                        break;
                    }
                }
            }
        }
        at -= 1;
    }
    Ok(())
}

/// A listener walk: every entry from the last must be null, since a
/// non-null one is a guest call; then the compaction.
pub fn walk_listeners(j: &mut Journal, data_at: u32, count_at: u32) -> Result<(), Fallback> {
    let mut at = count(j, count_at)?.wrapping_sub(1);
    while at >= 0 {
        if word(j, word(j, data_at)?.wrapping_add(4 * at as u32))? != 0 {
            return Err(Fallback::Listener);
        }
        at -= 1;
    }
    drop_nulls(j, data_at, count_at)
}

/// `0x00318620(world, island)`: the deactivation listeners, then each
/// entity's own.
pub fn island_deactivated(j: &mut Journal, world: u32, island: u32) -> Result<(), Fallback> {
    walk_listeners(j, world + WORLD_DEACTIVATION_LISTENERS, world + WORLD_DEACTIVATION_LISTENERS + 4)?;
    let mut i = 0;
    while i < word(j, island + crate::deactivation::ISLAND_ENTITY_COUNT)? as i32 {
        let entity = word(j, word(j, island + crate::deactivation::ISLAND_ENTITIES)?.wrapping_add(4 * i as u32))?;
        walk_listeners(j, entity + ENTITY_LISTENERS, entity + ENTITY_LISTENERS + 4)?;
        i += 1;
    }
    Ok(())
}

/// `0x0030cc60(world, island)`: the island joins the inactive array, the
/// last active island takes its slot, and its listeners hear of it.
pub fn deactivate(j: &mut Journal, world: u32, island: u32) -> Result<(), Fallback> {
    append(j, world + WORLD_INACTIVE, island)?;
    let active = word(j, world + 8)?;
    let n = word(j, world + 0xc)?;
    let last = word(j, active.wrapping_add(n.wrapping_mul(4)).wrapping_sub(4))?;
    let slot = word(j, island + ISLAND_INDEX)?;
    put(j, active.wrapping_add(slot.wrapping_mul(4)), last)?;
    let slot = word(j, island + ISLAND_INDEX)?;
    let moved = word(j, word(j, world + 8)?.wrapping_add(slot.wrapping_mul(4)))?;
    put(j, moved.wrapping_add(ISLAND_INDEX), slot)?;
    let left = word(j, world + 0xc)?.wrapping_sub(1);
    put(j, world + 0xc, left)?;
    let index =word(j, world + WORLD_INACTIVE + 4)?.wrapping_sub(1);
    put(j, island + ISLAND_INDEX, index)?;
    crate::deactivation::put_byte(j, island + ISLAND_ACTIVE, 0).ok_or(Fallback::Memory)?;
    // A listener to call is the deactivation's, not the walk's.
    island_deactivated(j, world, island).map_err(|e| if e == Fallback::Listener { Fallback::Deactivate } else { e })
}

/// `dec word ptr [object+6]`; a count that reaches zero goes to the
/// keep test and the virtual destructor, which stay the guest's.
pub fn release_reference(j: &mut Journal, object: u32) -> Result<(), Fallback> {
    let at = object.wrapping_add(REFERENCE_COUNT & !3);
    let shift = 8 * (REFERENCE_COUNT & 3);
    let w = word(j, at)?;
    let count = ((w >> shift) as u16).wrapping_sub(1);
    put(j, at, (w & !(0xffff << shift)) | u32::from(count) << shift)?;
    if count == 0 { Err(Fallback::Pending) } else { Ok(()) }
}

/// `0x0030ce20`: each pending island is deactivated when it is active,
/// then its reference is released; the count is cleared by the caller.
pub fn deactivate_first(j: &mut Journal, world: u32) -> Result<(), Fallback> {
    let mut i = 0;
    while i < word(j, world + WORLD_DEACTIVATE_LIST + 4)? as i32 {
        let item = word(j, word(j, world + WORLD_DEACTIVATE_LIST)?.wrapping_add(4 * i as u32))?;
        let island = word(j, item.wrapping_add(ENTITY_ISLAND))?;
        if island != 0 && j.byte(island.wrapping_add(ISLAND_ACTIVE)).ok_or(Fallback::Memory)? != 0 {
            deactivate(j, world, island)?;
        }
        let item = word(j, word(j, world + WORLD_DEACTIVATE_LIST)?.wrapping_add(4 * i as u32))?;
        release_reference(j, item)?;
        i += 1;
    }
    Ok(())
}

/// `0x0030d320`, `0x0030d390` and the first third of `0x0030d400`: the
/// array's non-null words packed to the front.
fn pack(j: &mut Journal, array: u32) -> Result<(), Fallback> {
    let n = count(j, array + 4)?;
    let data = |j: &Journal| word(j, array);
    let mut at = 0i32;
    while at < n && word(j, data(j)?.wrapping_add(4 * at as u32))? != 0 {
        at += 1;
    }
    let mut kept = at;
    at += 1;
    while at < n {
        let v = word(j, data(j)?.wrapping_add(4 * at as u32))?;
        if v != 0 {
            let to = data(j)?.wrapping_add(4 * kept as u32);
            put(j, to, v)?;
            kept += 1;
        }
        at += 1;
    }
    // Retail grows the array here when the kept count passes the
    // capacity, which a consistent array never does.
    if (word(j, array + 8)? & CAPACITY_MASK) as i32 >= kept {
        put(j, array + 4, kept as u32)
    } else {
        Err(Fallback::Memory)
    }
}

/// `0x0030d400(entity)`: its three arrays packed.
pub fn release(j: &mut Journal, entity: u32) -> Result<(), Fallback> {
    for off in ENTITY_RELEASE_ARRAYS {
        pack(j, entity.wrapping_add(off))?;
    }
    Ok(())
}

/// The releases: each entity's arrays, then its reference.
pub fn release_all(j: &mut Journal, world: u32) -> Result<(), Fallback> {
    let mut i = 0;
    while i < word(j, world + WORLD_RELEASE_LIST + 4)? as i32 {
        let entity = word(j, word(j, world + WORLD_RELEASE_LIST)?.wrapping_add(4 * i as u32))?;
        release(j, entity)?;
        let entity = word(j, word(j, world + WORLD_RELEASE_LIST)?.wrapping_add(4 * i as u32))?;
        release_reference(j, entity)?;
        i += 1;
    }
    Ok(())
}

/// `vt[0](island, 1)` for an island of the known class: the destructor
/// `0x00317fe0` frees the island's own arrays (class `0x12`) and then
/// the island (class `0x2d`) through the memory system.
pub fn delete_island(j: &mut Journal, island: u32) -> Result<(), Fallback> {
    if word(j, island)? != ISLAND_VTABLE || word(j, ISLAND_VTABLE)? != ISLAND_DESTRUCTOR {
        return Err(Fallback::Memory);
    }
    let pools = memory(j)?;
    put(j, island, ISLAND_VTABLE)?;
    put(j, island + ISLAND_SUBOBJECT, 0x0041_4fc4)?;
    for (capacity, data, shift) in ISLAND_FREES {
        let capacity = word(j, island + capacity)?;
        if (capacity as i32) >= 0 {
            let (ptr, bytes) = (word(j, island + data)?, (capacity & CAPACITY_MASK) << shift);
            pools.free(j, ptr, bytes).ok_or(Fallback::Memory)?;
        }
    }
    put(j, island + ISLAND_SUBOBJECT, ISLAND_SUBOBJECT_VTABLE)?;
    put(j, island, ISLAND_BASE_VTABLE)?;
    let size = word(j, island + ISLAND_SIZE)? & 0xffff;
    pools.free(j, island, size).ok_or(Fallback::Memory)
}

/// The split pass over an island with no entity (`0x0030e72e..0x0030e783`):
/// the last island takes its slot, the count falls, the island is deleted.
pub fn remove_empty(j: &mut Journal, world: u32, at: u32, island: u32) -> Result<(), Fallback> {
    let active = word(j, world + 8)?;
    let n = word(j, world + 0xc)?;
    let last = word(j, active.wrapping_add(n.wrapping_mul(4)).wrapping_sub(4))?;
    put(j, active.wrapping_add(at.wrapping_mul(4)), last)?;
    let moved = word(j, word(j, world + 8)?.wrapping_add(at.wrapping_mul(4)))?;
    put(j, moved.wrapping_add(ISLAND_INDEX), at)?;
    let left = word(j, world + 0xc)?.wrapping_sub(1);
    put(j, world + 0xc, left)?;
    delete_island(j, island)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Words;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Heap(HashMap<u32, u32>);

    impl Words for Heap {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied().or(Some(0))
        }
    }

    fn array(h: &mut Heap, at: u32, data: u32, words: &[u32], capacity: u32) {
        h.0.insert(at, data);
        h.0.insert(at + 4, words.len() as u32);
        h.0.insert(at + 8, capacity);
        for (i, w) in words.iter().enumerate() {
            h.0.insert(data + 4 * i as u32, *w);
        }
    }

    fn words(j: &Journal, at: u32) -> Vec<u32> {
        (0..j.get(at + 4).unwrap()).map(|i| j.get(j.get(at).unwrap() + 4 * i).unwrap()).collect()
    }

    #[test]
    fn listener_walks_drop_null_slots_and_decline_on_a_listener() {
        let mut h = Heap::default();
        array(&mut h, 0x100, 0x200, &[0, 0, 0], 4);
        let mut j = Journal::new(&h);
        assert_eq!(walk_listeners(&mut j, 0x100, 0x104), Ok(()));
        assert_eq!(words(&j, 0x100), Vec::<u32>::new());
        array(&mut h, 0x100, 0x200, &[0, 5, 0], 4);
        assert_eq!(walk_listeners(&mut Journal::new(&h), 0x100, 0x104), Err(Fallback::Listener));
    }

    #[test]
    fn drop_nulls_shifts_the_rest_down_from_the_last_null() {
        let mut h = Heap::default();
        array(&mut h, 0x100, 0x200, &[1, 0, 2, 0, 3], 8);
        let mut j = Journal::new(&h);
        assert_eq!(drop_nulls(&mut j, 0x100, 0x104), Ok(()));
        assert_eq!(words(&j, 0x100), [1, 2, 3]);
    }

    #[test]
    fn release_packs_non_null_words_to_the_front() {
        let mut h = Heap::default();
        array(&mut h, 0x1000 + 0x7c, 0x2000, &[0, 7, 0, 8], 4);
        array(&mut h, 0x1000 + 0x88, 0x2100, &[1, 2], 2);
        array(&mut h, 0x1000 + 0x94, 0x2200, &[], 0);
        let mut j = Journal::new(&h);
        assert_eq!(release(&mut j, 0x1000), Ok(()));
        assert_eq!(words(&j, 0x1000 + 0x7c), [7, 8]);
        assert_eq!(words(&j, 0x1000 + 0x88), [1, 2]);
    }

    #[test]
    fn a_reference_that_reaches_zero_declines() {
        let mut h = Heap::default();
        h.0.insert(0x304, 2 << 16 | 0x40);
        let mut j = Journal::new(&h);
        assert_eq!(release_reference(&mut j, 0x300), Ok(()));
        assert_eq!(j.get(0x304), Some(1 << 16 | 0x40));
        assert_eq!(release_reference(&mut j, 0x300), Err(Fallback::Pending));
    }

    #[test]
    fn deactivation_moves_the_island_to_the_inactive_array() {
        let mut h = Heap::default();
        let (world, a, b) = (0x1000, 0x5000, 0x5100);
        array(&mut h, world + 8, 0x2000, &[a, b], 2);
        array(&mut h, world + WORLD_INACTIVE, 0x2100, &[], 4);
        h.0.insert(a + ISLAND_INDEX, 0);
        h.0.insert(b + ISLAND_INDEX, 1);
        h.0.insert(a + 0x28, 0x0100_0000);
        let mut j = Journal::new(&h);
        assert_eq!(deactivate(&mut j, world, a), Ok(()));
        assert_eq!(words(&j, world + 8), [b]);
        assert_eq!(words(&j, world + WORLD_INACTIVE), [a]);
        assert_eq!(j.get(b + ISLAND_INDEX), Some(0));
        assert_eq!(j.get(a + ISLAND_INDEX), Some(0));
        assert_eq!(j.byte(a + ISLAND_ACTIVE), Some(0));
    }
}
