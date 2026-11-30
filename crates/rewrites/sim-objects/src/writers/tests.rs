use super::*;
use crate::synth::{self, Pool as Synth};
use guest_layout::object::header;
use guest_layout::{Datum, FlatRam, ObjectHeader, ObjectType};

/// The heap header, and the pool blocks around the bodies.
const HEAP_AT: u32 = 0x004d_f000;
const BASE: u32 = 0x004d_0000;

fn word(ram: &FlatRam, at: u32) -> u32 {
    let mut b = [0u8; 4];
    Mem::read_bytes(ram, at, &mut b).unwrap();
    u32::from_le_bytes(b)
}

fn put(ram: &mut FlatRam, at: u32, v: u32) {
    ram.write_bytes(at, &v.to_le_bytes()).unwrap();
}

/// The synthetic arena inside a larger RAM that holds the heap global, with
/// bodies 0, 1 and 3 as one pool block list (head 0, 1, 3 tail): each
/// block's header sits `0x10` before its body.
fn guest() -> FlatRam {
    let mut p = Synth::new();
    p.add(0, 0xef62, ObjectType::Biped, header::ACTIVE | header::CHILD);
    p.add(1, 0xef63, ObjectType::Scenery, header::ACTIVE | header::CHILD);
    p.add(2, 0xef64, ObjectType::Scenery, header::ACTIVE);
    p.add(3, 0xef65, ObjectType::Weapon, header::ACTIVE);
    for slot in 0..4 {
        p.header(slot).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
    }
    // 0 is the parent of 1 and 3 (in that order); 2 stands alone.
    p.attach(Datum(0xef63_0001), Datum(0xef62_0000));
    p.attach(Datum(0xef65_0003), Datum(0xef62_0000));
    let mut bytes = vec![0u8; (synth::BASE - BASE) as usize];
    bytes.extend_from_slice(p.ram.bytes());
    let mut ram = FlatRam::from_bytes(BASE, bytes);
    put(&mut ram, HEAP, HEAP_AT);
    put(&mut ram, HEAP_AT + 0x30, 1000);
    // `+34` the lowest block, `+38` the highest; a block's `+8` links up, `+c` down (18e4f0).
    put(&mut ram, HEAP_AT + 0x34, block(0));
    put(&mut ram, HEAP_AT + 0x38, block(3));
    for (slot, size) in [(0u32, 0x140u32), (1, 0x150), (2, 0x160), (3, 0x170)] {
        let b = block(slot);
        put(&mut ram, b, size);
        put(&mut ram, b + 8, if slot == 3 { 0 } else { block(slot + 1) });
        put(&mut ram, b + 0x0c, if slot == 0 { 0 } else { block(slot - 1) });
    }
    ram
}

fn block(slot: u32) -> u32 {
    synth::BODIES + slot * synth::BODY_SIZE - BLOCK_HEADER
}

fn handle(slot: u16, salt: u16) -> Handle {
    Handle::new(salt, slot)
}

fn table(ram: &FlatRam) -> ObjectTable {
    ObjectTable::import(ram).unwrap().unwrap()
}

#[test]
fn detach_cuts_the_first_child_out_of_its_parents_list() {
    let ram = guest();
    let mut t = table(&ram);
    detach_from_parent(&mut t, handle(1, 0xef63)).unwrap();
    let body = |slot| t.get(t.handle_at(slot).unwrap()).unwrap();
    // The parent's head is now 3; 1 has no sibling, no parent, no flag.
    assert_eq!(u32_at(&body(0).body, 0x10), 0xef65_0003);
    assert_eq!(u32_at(&body(1).body, 0x0c), NONE);
    assert_eq!(u32_at(&body(1).body, 0x14), NONE);
    assert_eq!(body(1).body[0x18], 0xff);
    assert_eq!(body(1).flags, header::ACTIVE);
    assert_eq!(body(3).flags, header::ACTIVE | header::CHILD);
}

#[test]
fn detach_cuts_a_later_child_and_closes_the_gap() {
    let ram = guest();
    let mut t = table(&ram);
    detach_from_parent(&mut t, handle(3, 0xef65)).unwrap();
    let body = |slot| t.get(t.handle_at(slot).unwrap()).unwrap();
    assert_eq!(u32_at(&body(0).body, 0x10), 0xef63_0001);
    assert_eq!(u32_at(&body(1).body, 0x0c), NONE);
    assert_eq!(u32_at(&body(3).body, 0x14), NONE);
}

#[test]
fn detach_through_the_arena_scatters() {
    let mut ram = guest();
    detach_in_guest(&mut ram, handle(1, 0xef63)).unwrap();
    let t = table(&ram);
    assert_eq!(u32_at(&t.get(t.handle_at(0).unwrap()).unwrap().body, 0x10), 0xef65_0003);
    assert_eq!(t.get(t.handle_at(1).unwrap()).unwrap().flags, header::ACTIVE);
}

#[test]
fn free_a_middle_block_relinks_its_neighbours_and_returns_its_size() {
    let mut ram = guest();
    free_in_guest(&mut ram, handle(1, 0xef63)).unwrap();
    assert_eq!(word(&ram, HEAP_AT + 0x30), 1000 + 0x150);
    assert_eq!(word(&ram, block(0) + 8), block(2));
    assert_eq!(word(&ram, block(2) + 0x0c), block(0));
    assert_eq!((word(&ram, HEAP_AT + 0x34), word(&ram, HEAP_AT + 0x38)), (block(0), block(3)));
    // The datum is gone: slot 1 free, three live.
    let t = table(&ram);
    assert_eq!(t.len(), 3);
    assert!(t.handle_at(1).is_none());
}

#[test]
fn free_the_head_and_the_tail_move_the_pool_ends() {
    let mut ram = guest();
    free_in_guest(&mut ram, handle(0, 0xef62)).unwrap();
    assert_eq!(word(&ram, HEAP_AT + 0x34), block(1));
    assert_eq!(word(&ram, block(1) + 0x0c), 0);
    free_in_guest(&mut ram, handle(3, 0xef65)).unwrap();
    assert_eq!(word(&ram, HEAP_AT + 0x38), block(2));
    assert_eq!(word(&ram, block(2) + 8), 0);
    assert_eq!(word(&ram, HEAP_AT + 0x30), 1000 + 0x140 + 0x170);
}

#[test]
fn free_a_bodiless_object_only_deletes_the_datum() {
    let mut ram = guest();
    let mut t = table(&ram);
    t.get_mut(handle(2, 0xef64)).unwrap().body_addr = 0;
    t.get_mut(handle(2, 0xef64)).unwrap().body.clear();
    t.scatter(&mut ram).unwrap();
    free_in_guest(&mut ram, handle(2, 0xef64)).unwrap();
    assert_eq!(word(&ram, HEAP_AT + 0x30), 1000);
    assert_eq!(table(&ram).len(), 3);
}

#[test]
fn an_unlive_slot_is_a_named_error() {
    let ram = guest();
    let mut t = table(&ram);
    let e = free_object(&mut t, handle(9, 0xef70)).unwrap_err();
    assert_eq!(e, WriterError::Stale(handle(9, 0xef70)));
}

#[test]
fn alloc_places_the_body_above_the_highest_block_and_names_the_datum() {
    let mut ram = guest();
    put(&mut ram, HEAP_AT + 0x28, block(0));
    put(&mut ram, HEAP_AT + 0x2c, 0x2000);
    let h = alloc_in_guest(&mut ram, 0x40).unwrap().unwrap();
    assert_eq!(h.index(), 4);
    // 0x40 + the 0x10 header is 0x50, above block 3's 0x170.
    let new = block(3) + 0x170;
    assert_eq!(word(&ram, new), 0x50);
    assert_eq!(word(&ram, new + 4), synth::DATA + 4 * 12 + 8);
    assert_eq!((word(&ram, new + 8), word(&ram, new + 0x0c)), (0, block(3)));
    assert_eq!(word(&ram, block(3) + 8), new);
    assert_eq!((word(&ram, HEAP_AT + 0x30), word(&ram, HEAP_AT + 0x38)), (1000 - 0x50, new));
    assert_eq!(word(&ram, synth::DATA + 4 * 12 + 8), new + 0x10);
    // The table sees the datum with its zeroed body.
    let t = table(&ram);
    let r = t.get(h).unwrap();
    assert_eq!((r.body_addr, r.body_size, r.body.clone()), (new + 0x10, 0x40, vec![0; 0x40]));
    assert_eq!(t.len(), 5);
}

#[test]
fn alloc_then_free_restores_the_pool_and_the_table() {
    let mut ram = guest();
    put(&mut ram, HEAP_AT + 0x28, block(0));
    put(&mut ram, HEAP_AT + 0x2c, 0x2000);
    let before = (word(&ram, HEAP_AT + 0x30), word(&ram, HEAP_AT + 0x34), word(&ram, HEAP_AT + 0x38));
    let h = alloc_in_guest(&mut ram, 0x40).unwrap().unwrap();
    free_in_guest(&mut ram, h).unwrap();
    assert_eq!((word(&ram, HEAP_AT + 0x30), word(&ram, HEAP_AT + 0x34), word(&ram, HEAP_AT + 0x38)), before);
    assert_eq!(table(&ram).len(), 4);
}

#[test]
fn alloc_in_a_full_pool_deletes_the_datum_again() {
    let mut ram = guest();
    // The region ends where the last block does.
    put(&mut ram, HEAP_AT + 0x28, block(0));
    put(&mut ram, HEAP_AT + 0x2c, block(3) + 0x170 - block(0));
    assert_eq!(alloc_in_guest(&mut ram, 0x40).unwrap(), None);
    assert_eq!(table(&ram).len(), 4);
    assert_eq!(word(&ram, HEAP_AT + 0x30), 1000);
    assert_eq!(table(&ram).high_water(), 4);
}

/// The bytes the writers own: headers, bitmap, array state, heap header and
/// the bodies with their block headers.
fn arena(ram: &FlatRam) -> Vec<u8> {
    let mut out = Vec::new();
    for (at, len) in [
        (synth::DATA, 8 * 12),
        (synth::BITMAP, 4),
        (synth::POOL + 0x30, 0x14),
        (HEAP_AT, 0x40),
        (block(0), 6 * synth::BODY_SIZE as usize),
    ] {
        let mut b = vec![0u8; len];
        Mem::read_bytes(ram, at, &mut b).unwrap();
        out.extend(b);
    }
    out
}

/// A writer on the World's table, kept across calls, leaves the arena the
/// per-call import and scatter left.
#[test]
fn the_synced_writers_leave_the_arena_as_the_per_call_ones_do() {
    let mut a = guest();
    let mut b = guest();
    for ram in [&mut a, &mut b] {
        put(ram, HEAP_AT + 0x28, block(0));
        put(ram, HEAP_AT + 0x2c, 0x2000);
    }
    let mut t = table(&b);
    detach_in_guest(&mut a, handle(1, 0xef63)).unwrap();
    detach_synced(&mut b, &mut t, handle(1, 0xef63)).unwrap();
    let h = alloc_in_guest(&mut a, 0x40).unwrap().unwrap();
    assert_eq!(alloc_synced(&mut b, &mut t, 0x40).unwrap(), Some(h));
    free_in_guest(&mut a, handle(0, 0xef62)).unwrap();
    free_synced(&mut b, &mut t, handle(0, 0xef62)).unwrap();
    assert_eq!(arena(&a), arena(&b));
    assert!(!t.is_dirty());
    assert_eq!(t.encode(), table(&b).encode());
}

/// What the guest wrote to a body since the last seam survives a writer
/// that touches other objects, and a writer that reads an object sees it.
#[test]
fn a_synced_writer_keeps_the_guests_own_writes() {
    let mut ram = guest();
    let mut t = table(&ram);
    let far = synth::BODIES + 2 * synth::BODY_SIZE;
    ram.write_bytes(far, &[7, 7, 7, 7]).unwrap();
    // The guest set object 0's child head to 3 directly.
    put(&mut ram, synth::BODIES + 0x10, 0xef65_0003);
    detach_synced(&mut ram, &mut t, handle(3, 0xef65)).unwrap();
    let mut seen = [0u8; 4];
    Mem::read_bytes(&ram, far, &mut seen).unwrap();
    assert_eq!(seen, [7, 7, 7, 7]);
    let t2 = table(&ram);
    assert_eq!(u32_at(&t2.get(t2.handle_at(0).unwrap()).unwrap().body, 0x10), NONE);
}

#[test]
fn a_table_that_disagrees_with_the_arena_is_imported_first() {
    let mut ram = guest();
    let mut t = ObjectTable::default();
    free_synced(&mut ram, &mut t, handle(2, 0xef64)).unwrap();
    assert_eq!(table(&ram).len(), 3);
}

/// A writer on the store leaves the guest's pool as the guest-memory form
/// of the allocator would: the arena's pool imports to the table's own.
#[test]
fn the_pool_in_the_arena_is_the_pool_in_the_table_after_each_writer() {
    let mut ram = guest();
    put(&mut ram, HEAP_AT + 0x28, block(0));
    put(&mut ram, HEAP_AT + 0x2c, 0x2000);
    let mut t = table(&ram);
    let a = alloc_synced(&mut ram, &mut t, 0x40).unwrap().unwrap();
    assert_eq!(table(&ram).heap(), t.heap());
    let b = alloc_synced(&mut ram, &mut t, 0x30).unwrap().unwrap();
    assert_eq!(table(&ram).heap(), t.heap());
    free_synced(&mut ram, &mut t, a).unwrap();
    assert_eq!(table(&ram).heap(), t.heap());
    detach_synced(&mut ram, &mut t, handle(1, 0xef63)).unwrap();
    free_synced(&mut ram, &mut t, b).unwrap();
    assert_eq!(table(&ram).heap(), t.heap());
    assert_eq!(table(&ram).encode(), t.encode());
}

/// Compaction on the store slides the bodies down, names each moved body in
/// its header, carries its bytes, and leaves the arena importing to the
/// table.
#[test]
fn compaction_on_the_store_moves_bodies_and_their_headers() {
    let mut ram = guest();
    put(&mut ram, HEAP_AT + 0x28, block(0));
    put(&mut ram, HEAP_AT + 0x2c, 0x2000);
    let mut t = table(&ram);
    let b = alloc_synced(&mut ram, &mut t, 0x40).unwrap().unwrap();
    let c = alloc_synced(&mut ram, &mut t, 0x40).unwrap().unwrap();
    t.get_mut(b).unwrap().body[0] = 0xb1;
    t.get_mut(c).unwrap().body[0] = 0xc2;
    // The four fixture objects go, so the two new bodies are all that is left.
    for (slot, salt) in [(0, 0xef62), (1, 0xef63), (2, 0xef64), (3, 0xef65)] {
        free_synced(&mut ram, &mut t, handle(slot, salt)).unwrap();
    }
    compact_synced(&mut ram, &mut t).unwrap();
    let body = |h: Handle| t.get(h).unwrap().body_addr;
    assert_eq!((body(b), body(c)), (block(0) + 0x10, block(0) + 0x50 + 0x10));
    assert_eq!(word(&ram, synth::DATA + u32::from(b.index()) * 12 + 8), body(b));
    assert_eq!(word(&ram, synth::DATA + u32::from(c.index()) * 12 + 8), body(c));
    let mut seen = [0u8; 1];
    Mem::read_bytes(&ram, body(b), &mut seen).unwrap();
    assert_eq!(seen, [0xb1]);
    Mem::read_bytes(&ram, body(c), &mut seen).unwrap();
    assert_eq!(seen, [0xc2]);
    assert_eq!(t.heap().lowest(), block(0));
    assert_eq!(table(&ram).heap(), t.heap());
    assert_eq!(table(&ram).encode(), t.encode());
    assert!(!t.is_dirty());
}

/// The pool's header and blocks are part of the section: a save of one
/// table restores to the same bytes in another.
#[test]
fn the_section_carries_the_pool_and_restores_it() {
    let mut ram = guest();
    put(&mut ram, HEAP_AT + 0x28, block(0));
    put(&mut ram, HEAP_AT + 0x2c, 0x2000);
    let mut t = table(&ram);
    alloc_synced(&mut ram, &mut t, 0x40).unwrap().unwrap();
    let back = ObjectTable::new(t.capacity(), crate::table::OBJECT_NAME).decode(ObjectTable::VERSION, &t.encode()).unwrap();
    assert_eq!(back.encode(), t.encode());
    assert_eq!(back.heap(), t.heap());
    assert_eq!(back.section_hash(), t.section_hash());
    assert!(back.is_dirty());
}

/// Words the guest wrote into a body after `bc280` returned (the animation
/// manager's `-1`, `1cafc0`) survive the writers that run next: a nested
/// allocation, a compaction that moves the body, and a free of another
/// object. The writers keep the World's table across calls, so the body the
/// table holds is as old as the allocation; none of them may write it back.
#[test]
fn a_body_word_the_guest_set_after_alloc_survives_alloc_compact_and_free() {
    const MGR: u32 = 0x20;
    let mut ram = guest();
    put(&mut ram, HEAP_AT + 0x28, block(0));
    put(&mut ram, HEAP_AT + 0x2c, 0x2000);
    let mut t = table(&ram);
    // object_new: the body comes zeroed, then the guest initialises it.
    let x = alloc_synced(&mut ram, &mut t, 0x80).unwrap().unwrap();
    let at = |ram: &FlatRam| word(ram, synth::DATA + u32::from(x.index()) * 12 + 8);
    let first = at(&ram);
    put(&mut ram, first + MGR, NONE);
    // A nested object_new (a child), the fixture objects freed, then the
    // pool compacted: X's body moves down to the pool's base.
    let y = alloc_synced(&mut ram, &mut t, 0x40).unwrap().unwrap();
    assert_eq!(word(&ram, first + MGR), NONE);
    for (slot, salt) in [(0, 0xef62), (1, 0xef63), (2, 0xef64), (3, 0xef65)] {
        free_synced(&mut ram, &mut t, handle(slot, salt)).unwrap();
        assert_eq!(word(&ram, first + MGR), NONE);
    }
    compact_synced(&mut ram, &mut t).unwrap();
    let moved = at(&ram);
    assert_ne!(moved, first, "the compaction moved the body");
    assert_eq!(word(&ram, moved + MGR), NONE);
    free_synced(&mut ram, &mut t, y).unwrap();
    assert_eq!(word(&ram, at(&ram) + MGR), NONE);
    assert_eq!(table(&ram).encode(), t.encode());
}
