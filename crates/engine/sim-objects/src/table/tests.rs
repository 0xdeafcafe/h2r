use super::*;
use crate::synth::{self, Pool as Synth};
use crate::view::{ObjRef, Objects};
use guest_layout::object::header;
use guest_layout::{Datum, FlatRam, Object, ObjectType};

fn rec(flags: u8, body_addr: u32) -> ObjectRecord {
    ObjectRecord {
        flags,
        kind: ObjectType::Scenery as u8,
        cluster: 7,
        body_size: 4,
        body_addr,
        body: vec![1, 2, 3, 4],
    }
}

fn small() -> ObjectTable {
    ObjectTable::new(8, OBJECT_NAME)
}

/// `datum_new`'s order: the first free slot from the scan start, the salt
/// from `next_salt` (`"ob" | 0x8000`), and a delete lowers the scan start
/// and walks the high water down past free slots.
#[test]
fn slots_and_salts_follow_datum_new() {
    let mut t = small();
    let salt = OBJECT_NAME | 0x8000;
    let a = t.alloc(rec(0, 0x100)).unwrap();
    let b = t.alloc(rec(0, 0x200)).unwrap();
    let c = t.alloc(rec(0, 0x300)).unwrap();
    assert_eq!([a.raw(), b.raw(), c.raw()], [
        u32::from(salt) << 16,
        u32::from(salt + 1) << 16 | 1,
        u32::from(salt + 2) << 16 | 2,
    ]);
    assert_eq!((t.high_water(), t.len(), t.free_scan_start()), (3, 3, 3));
    t.delete(a).unwrap();
    assert_eq!(t.free_scan_start(), 0);
    let d = t.alloc(rec(0, 0x400)).unwrap();
    assert_eq!((d.index(), d.salt()), (0, salt + 3));
    // The top slots go: the high water follows the highest live one.
    t.delete(c).unwrap();
    t.delete(b).unwrap();
    assert_eq!(t.high_water(), 1);
    assert_eq!(t.delete(c), Err(StaleHandle(c)));
}

#[test]
fn a_full_table_refuses_and_a_stale_handle_reads_nothing() {
    let mut t = ObjectTable::new(2, OBJECT_NAME);
    let a = t.alloc(rec(0, 0x100)).unwrap();
    t.alloc(rec(0, 0x200)).unwrap();
    assert!(t.alloc(rec(0, 0x300)).is_none());
    t.delete(a).unwrap();
    assert!(t.get(a).is_none());
    assert!(!t.set_flags(a, header::ACTIVE));
}

#[test]
fn the_section_round_trips_with_its_free_slots_in_place() {
    let mut t = small();
    let hs: Vec<_> = (0..4).map(|i| t.alloc(rec(header::ACTIVE, 0x100 * (i + 1))).unwrap()).collect();
    t.delete(hs[1]).unwrap();
    assert!(t.set_flags(hs[2], header::ACTIVE | header::AWAKE));
    let bytes = t.encode();
    let back = small().decode(ObjectTable::VERSION, &bytes).unwrap();
    assert_eq!(back.encode(), bytes);
    assert_eq!(back.section_hash(), t.section_hash());
    // The next handle is the one the original would hand out.
    let (mut a, mut b) = (t, back);
    assert_eq!(a.alloc(rec(0, 0x900)), b.alloc(rec(0, 0x900)));
    assert_eq!(small().decode(9, &bytes).err(), Some(RestoreError::SectionVersion { kind: KIND, version: 9 }));
    assert!(ObjectTable::new(16, OBJECT_NAME).decode(ObjectTable::VERSION, &bytes).is_err());
}

#[test]
fn a_change_changes_the_hash() {
    let mut t = small();
    let h = t.alloc(rec(0, 0x100)).unwrap();
    let before = t.section_hash();
    t.get_mut(h).unwrap().body[0] = 9;
    assert_ne!(t.section_hash(), before);
}

/// A synthetic guest pool with allocation state the importer needs.
fn guest() -> Synth {
    let mut p = Synth::new();
    p.add(0, 0xef62, ObjectType::Biped, header::ACTIVE | header::AWAKE);
    p.add(1, 0xef63, ObjectType::Scenery, header::ACTIVE);
    p.add(3, 0xef65, ObjectType::Weapon, header::ACTIVE | header::POST);
    p.add(4, 0xef66, ObjectType::Scenery, header::ACTIVE);
    p.attach(Datum(0xef66_0004), Datum(0xef62_0000));
    for slot in [0, 1, 3, 4] {
        let h = p.header(slot);
        h.set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
        let b = p.body(slot);
        b.set(&mut p.ram, Object::POSITION, [slot as f32, 2.0, 3.0]).unwrap();
        b.set(&mut p.ram, Object::HEALTH, 0.5).unwrap();
    }
    p.free(2);
    let w = |ram: &mut FlatRam, at: u32, v: &[u8]| ram.write_bytes(synth::POOL + at, v).unwrap();
    w(&mut p.ram, 0x34, &2i32.to_le_bytes());
    w(&mut p.ram, 0x40, &0xef67u16.to_le_bytes());
    p
}

#[test]
fn same_state_matches_encoded_equality_through_edits_and_reuse() {
    let p = guest();
    let original = ObjectTable::import(&p.ram).unwrap().unwrap();
    let check = |t: &ObjectTable| {
        assert_eq!(original.same_state(t), original.encode() == t.encode());
        assert_eq!(t.matches_import(&p.ram).unwrap(), original.same_state(t));
    };
    let mut t = original.frame_copy();
    check(&t);
    t.clear_dirty();
    check(&t);
    let h = t.handle_at(4).unwrap();
    t.get_mut(h).unwrap().body[3] ^= 1;
    check(&t);
    t.get_mut(h).unwrap().body[3] ^= 1;
    check(&t);
    t.data_addr += 4;
    check(&t);
    t.data_addr -= 4;
    let prior = t.get(h).unwrap().clone();
    t.delete(h).unwrap();
    check(&t);
    t.alloc(prior).unwrap();
    check(&t);
    for (offset, value) in [(0x34, 1u32), (0x40, 0xef68)] {
        let mut ram = p.ram.clone();
        ram.write_bytes(synth::POOL + offset, &value.to_le_bytes()).unwrap();
        let other = ObjectTable::import(&ram).unwrap().unwrap();
        assert_ne!(other.encode(), original.encode());
        check(&other);
    }
}

#[test]
fn import_owns_mixed_size_bodies_and_keeps_their_merge_baselines() {
    let mut p = guest();
    let sizes = [(0, 0x400), (1, 3), (3, 0x3ff), (4, 0)];
    for (slot, size) in sizes {
        p.header(slot).set(&mut p.ram, ObjectHeader::BODY_SIZE, size).unwrap();
        let addr = synth::BODIES + u32::from(slot) * synth::BODY_SIZE;
        p.ram.write_bytes(addr, &vec![slot as u8 + 1; usize::from(size)]).unwrap();
    }
    let t = ObjectTable::import(&p.ram).unwrap().unwrap();
    assert!(t.matches_import(&p.ram).unwrap());
    assert!(t.bufs.body.is_empty());
    for (slot, size) in sizes {
        let expected = vec![slot as u8 + 1; usize::from(size)];
        assert_eq!(t.pool.get(t.handle_at(slot).unwrap()).unwrap().body, expected);
        assert_eq!(t.imported.get(slot), Some(&expected));
    }
}

#[test]
fn streamed_import_checks_every_live_byte_and_ignores_free_slots() {
    let mut p = counted();
    // Include a second bitmap word and an allocated header without a body.
    p.add(32, 0xee30, ObjectType::Scenery, 0);
    p.add(33, 0xee31, ObjectType::Scenery, 0);
    p.header(33).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
    p.ram.write_bytes(synth::DATA + 33 * STRIDE + 8, &[0; 4]).unwrap();
    let t = ObjectTable::import(&p.ram).unwrap().unwrap();
    assert_eq!(t.high_water(), 34);
    assert!(t.matches_import(&p.ram).unwrap());
    for at in [
        synth::POOL + 0x40, synth::BITMAP + 4,
        synth::DATA + STRIDE, synth::DATA + 3 * STRIDE + 4, synth::DATA + 33 * STRIDE + 3,
        synth::BODIES, synth::BODIES + 4 * synth::BODY_SIZE + 0x12f,
        synth::BODIES + 2 * synth::BODY_SIZE, synth::DATA + 2 * STRIDE + 3,
    ] {
        let mut byte = [0];
        Mem::read_bytes(&p.ram, at, &mut byte).unwrap();
        p.ram.write_bytes(at, &[byte[0] ^ 1]).unwrap();
        let full = ObjectTable::import(&p.ram).unwrap().unwrap();
        assert_eq!(t.matches_import(&p.ram).unwrap(), t.same_state(&full), "byte at {at:#x}");
        p.ram.write_bytes(at, &byte).unwrap();
        assert!(t.matches_import(&p.ram).unwrap());
    }
}

#[test]
fn import_reads_the_arena_and_scatter_writes_it_back_bit_for_bit() {
    let p = guest();
    let t = ObjectTable::import(&p.ram).unwrap().unwrap();
    assert_eq!((t.len(), t.high_water(), t.free_scan_start(), t.next_salt()), (4, 5, 2, 0xef67));
    assert_eq!(t.capacity(), u32::from(synth::CAPACITY));
    // The hole at slot 2 is the next allocation, as `datum_new` would.
    let mut u = ObjectTable::import(&p.ram).unwrap().unwrap();
    assert_eq!(u.alloc(rec(0, 0x100)).unwrap().raw(), 0xef67_0002);

    // Scatter over a zeroed copy of the same arena reproduces every byte
    // the table owns: headers, bitmap, allocation state and bodies.
    let mut q = Synth::new();
    t.scatter(&mut q.ram).unwrap();
    for slot in [0u16, 1, 3, 4] {
        let (mut a, mut b) = ([0u8; 0x130], [0u8; 0x130]);
        Mem::read_bytes(&p.ram, synth::BODIES + u32::from(slot) * synth::BODY_SIZE, &mut a).unwrap();
        Mem::read_bytes(&q.ram, synth::BODIES + u32::from(slot) * synth::BODY_SIZE, &mut b).unwrap();
        assert_eq!(a, b, "body {slot}");
    }
    let (mut a, mut b) = (vec![0u8; 5 * 12], vec![0u8; 5 * 12]);
    Mem::read_bytes(&p.ram, synth::DATA, &mut a).unwrap();
    Mem::read_bytes(&q.ram, synth::DATA, &mut b).unwrap();
    assert_eq!(a, b);
    let (mut a, mut b) = ([0u8; 4], [0u8; 4]);
    Mem::read_bytes(&p.ram, synth::BITMAP, &mut a).unwrap();
    Mem::read_bytes(&q.ram, synth::BITMAP, &mut b).unwrap();
    assert_eq!(a, b);
    let re = ObjectTable::import(&q.ram).unwrap().unwrap();
    assert_eq!(re.encode(), t.encode());
}

#[test]
fn scatter_clears_what_a_delete_freed() {
    let p = guest();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let mut ram = p.ram.clone();
    let h = t.handle_at(4).unwrap();
    t.delete(h).unwrap();
    t.scatter(&mut ram).unwrap();
    let o = Objects::read(&ram).unwrap().unwrap();
    assert_eq!(o.high_water(&ram).unwrap(), 4);
    assert!(!o.is_live(&ram, 4).unwrap());
    assert_eq!(o.header(4).salt(&ram).unwrap(), 0);
}

/// `datum_delete` clears the salt word only: a freed header keeps its flags,
/// type, cluster, body size and body address, whichever scatter writes it.
#[test]
fn a_freed_header_keeps_its_bytes_and_only_its_salt_clears() {
    for by_slots in [false, true] {
        let p = guest();
        let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
        let mut ram = p.ram.clone();
        let h = t.handle_at(4).unwrap();
        let at = synth::DATA + 4 * STRIDE;
        let mut before = [0u8; STRIDE as usize];
        ram.read_bytes(at, &mut before).unwrap();
        assert_ne!(&before[3..8], &[0u8; 5], "the fixture's header has a body");
        // An edit before the free stays too.
        assert!(t.set_flags(h, 0x5a));
        t.delete(h).unwrap();
        if by_slots {
            t.scatter_slots(&mut ram, &[4]).unwrap();
        } else {
            t.scatter(&mut ram).unwrap();
        }
        let mut after = [0u8; STRIDE as usize];
        ram.read_bytes(at, &mut after).unwrap();
        assert_eq!(&after[..2], &[0, 0], "the salt clears");
        assert_eq!(after[2], 0x5a, "the flags the free left stay");
        assert_eq!(&after[3..], &before[3..], "the rest of the header is not zeroed");
    }
}

#[test]
fn the_views_read_the_pool_as_they_read_the_arena() {
    let mut p = guest();
    p.attach(Datum(0xef63_0001), Datum(0xef62_0000));
    let t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let mem = PoolMem::new(&t);
    let (g, r) = (Objects::read(&p.ram).unwrap().unwrap(), Objects::read(&mem).unwrap().unwrap());
    let key = |o: &ObjRef, m: &dyn Fn(&ObjRef) -> (u8, f32, [f32; 3])| (o.handle, m(o));
    let guest_side: Vec<_> = g
        .iter(&p.ram)
        .map(|o| {
            let o = o.unwrap();
            key(&o, &|o| (o.flags(&p.ram).unwrap(), o.body.health(&p.ram).unwrap(), o.body.position(&p.ram).unwrap()))
        })
        .collect();
    let pool_side: Vec<_> = r
        .iter(&mem)
        .map(|o| {
            let o = o.unwrap();
            key(&o, &|o| (o.flags(&mem).unwrap(), o.body.health(&mem).unwrap(), o.body.position(&mem).unwrap()))
        })
        .collect();
    assert_eq!(guest_side.len(), 4);
    assert_eq!(guest_side, pool_side);
    // Handles resolve, stale ones do not, and the child links walk.
    let parent = r.resolve(&mem, Datum(0xef62_0000)).unwrap().unwrap();
    let kids: Vec<_> = r.children(&mem, parent).map(|c| c.unwrap().handle.raw()).collect();
    let want: Vec<_> = g
        .children(&p.ram, g.resolve(&p.ram, Datum(0xef62_0000)).unwrap().unwrap())
        .map(|c| c.unwrap().handle.raw())
        .collect();
    assert_eq!(kids, want);
    assert!(r.resolve(&mem, Datum(0xdead_0000)).unwrap().is_none());
    // An address the pool does not hold is a fault, not zeros.
    assert!(mem.read_bytes(0x1234, &mut [0u8; 4]).is_err());
}

#[test]
fn no_pool_while_the_global_is_null() {
    let ram = FlatRam::new(synth::BASE, 0x10_0000);
    assert!(ObjectTable::import(&ram).unwrap().is_none());
}

#[test]
fn an_array_whose_allocation_state_disagrees_is_refused_by_name() {
    let mut p = guest();
    p.ram.write_bytes(synth::POOL + 0x40, &0x1234u16.to_le_bytes()).unwrap();
    assert_eq!(ObjectTable::import(&p.ram).err(), Some(ImportError::Corrupt("next salt out of range")));
}

#[test]
fn the_writable_view_edits_headers_and_bodies_and_refuses_the_rest() {
    let p = guest();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let h = t.handle_at(1).unwrap();
    let old = t.get(h).unwrap().body_addr;
    let before = t.get(h).unwrap().body.clone();
    {
        let mut m = PoolMemMut::new(&mut t);
        // It reads as PoolMem does.
        let (mut a, mut b) = ([0u8; 12], [0u8; 12]);
        Mem::read_bytes(&m, VIRT_DATA + 12, &mut a).unwrap();
        Mem::read_bytes(&PoolMem::new(m.table()), VIRT_DATA + 12, &mut b).unwrap();
        assert_eq!(a, b);
        m.write_bytes(VIRT_DATA + 12 + 2, &[0x44]).unwrap();
        m.write_bytes(old + 4, &[9, 9]).unwrap();
        // The salt is the slot's, the bitmap and the array's state are the
        // pool's, and an address in no body is no memory.
        assert!(m.write_bytes(VIRT_DATA + 12, &[0, 0]).is_err());
        assert!(m.write_bytes(VIRT_BITMAP, &[0; 4]).is_err());
        assert!(m.write_bytes(VIRT_ARRAY + 0x34, &[0; 4]).is_err());
        assert!(m.write_bytes(0x1234, &[1]).is_err());
        // The header names a new address: the body follows it.
        let new = old + 0x10_0000;
        m.write_bytes(VIRT_DATA + 12 + 8, &new.to_le_bytes()).unwrap();
        let mut seen = [0u8; 2];
        Mem::read_bytes(&m, new + 4, &mut seen).unwrap();
        assert_eq!(seen, [9, 9]);
    }
    let r = t.get(h).unwrap();
    assert_eq!((r.flags, r.body_addr, r.body.len()), (0x44, old + 0x10_0000, before.len()));
    assert!(t.dirty_slots().contains(&1));
}

/// The guest's body of `slot`, as an import reads it.
fn guest_body(p: &Synth, slot: u16) -> Vec<u8> {
    let mut b = vec![0u8; 0x130];
    Mem::read_bytes(&p.ram, synth::BODIES + u32::from(slot) * synth::BODY_SIZE, &mut b).unwrap();
    b
}

/// [`guest`] with the array's live count set, which `agrees_with` compares.
fn counted() -> Synth {
    let mut p = guest();
    p.ram.write_bytes(synth::POOL + 0x3c, &4i32.to_le_bytes()).unwrap();
    p
}

#[test]
fn callout_reload_reuses_storage_and_tracks_allocations() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let raw = 0xef66_0004;
    t.reload_after_call(&p.ram, raw).unwrap();
    let buffers = |t: &ObjectTable| {
        let mut ptrs = [0, 4].map(|slot| t.at_slot_of(slot).unwrap().1.body.as_ptr()).to_vec();
        ptrs.push(t.bufs.body.as_ptr());
        ptrs.sort_unstable();
        ptrs
    };
    let initial = buffers(&t);
    for slot in [0, 1, 4] {
        p.body(slot).set(&mut p.ram, Object::HEALTH, 0.25).unwrap();
    }
    t.reload_after_call(&p.ram, raw).unwrap();
    assert_eq!(buffers(&t), initial);
    for slot in [0, 4] {
        assert_eq!(t.at_slot_of(slot).unwrap().1.body, guest_body(&p, slot as u16));
    }
    assert_ne!(t.at_slot_of(1).unwrap().1.body, guest_body(&p, 1));
    assert!(t.dirty_slots().is_empty());
    p.ram.write_bytes(synth::POOL + 0x40, &0xef68u16.to_le_bytes()).unwrap();
    t.reload_after_call(&p.ram, raw).unwrap();
    assert_eq!(t.next_salt(), 0xef68);
    assert_eq!(t.at_slot_of(1).unwrap().1.body, guest_body(&p, 1));
}

#[test]
fn failed_refresh_keeps_record_baseline_and_dirty_set() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let h = t.handle_at(1).unwrap();
    let before = t.get(h).unwrap().clone();
    let baseline = t.imported.get(1).cloned();
    let dirty = t.dirty_slots();
    p.header(1).set(&mut p.ram, ObjectHeader::BODY, 0xffff_0000).unwrap();
    assert!(t.refresh(&p.ram, h).is_err());
    assert_eq!(t.get(h).unwrap(), &before);
    assert_eq!(t.imported.get(1), baseline.as_ref());
    assert_eq!(t.dirty_slots(), dirty);
}

/// A table read earlier follows the guest for one object's tree (slot 4
/// rides in slot 0) and leaves the slots outside it as they were read.
#[test]
fn resync_tree_reads_the_tree_again_and_nothing_else() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let outside = t.get(t.handle_at(1).unwrap()).unwrap().body.clone();
    for slot in [0u16, 1, 4] {
        let b = p.body(slot);
        b.set(&mut p.ram, Object::HEALTH, 0.25).unwrap();
        b.set(&mut p.ram, Object::POSITION, [9.0, f32::from(slot), 7.0]).unwrap();
    }
    assert!(t.resync_tree(&p.ram, 0xef66_0004).unwrap());
    for slot in [0u16, 4] {
        assert_eq!(t.get(t.handle_at(slot).unwrap()).unwrap().body, guest_body(&p, slot), "slot {slot}");
    }
    assert_eq!(t.get(t.handle_at(1).unwrap()).unwrap().body, outside);
    assert_ne!(outside, guest_body(&p, 1));
    // From the root, the same tree.
    let b = p.body(4);
    b.set(&mut p.ram, Object::HEALTH, 0.75).unwrap();
    assert!(t.resync_tree(&p.ram, 0xef62_0000).unwrap());
    assert_eq!(t.get(t.handle_at(4).unwrap()).unwrap().body, guest_body(&p, 4));
}

/// The table cannot stand for the guest after an allocation or a free, for
/// a tree slot whose salt changed, or for a slot it holds no object in.
#[test]
fn resync_tree_refuses_a_table_the_guest_left_behind() {
    let p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    assert!(t.resync_tree(&p.ram, 0xef66_0004).unwrap());
    // No object in the slot.
    assert!(!t.resync_tree(&p.ram, 0xef64_0002).unwrap());
    // The live count moved: something was freed.
    let mut q = counted();
    q.ram.write_bytes(synth::POOL + 0x3c, &3i32.to_le_bytes()).unwrap();
    assert!(!t.resync_tree(&q.ram, 0xef66_0004).unwrap());
    // The next salt moved: something was allocated.
    let mut q = counted();
    q.ram.write_bytes(synth::POOL + 0x40, &0xef68u16.to_le_bytes()).unwrap();
    assert!(!t.resync_tree(&q.ram, 0xef66_0004).unwrap());
    // The parent's slot carries another salt.
    let mut q = counted();
    let h = q.header(0);
    h.set(&mut q.ram, ObjectHeader::SALT, 0xef70u16).unwrap();
    assert!(!t.resync_tree(&q.ram, 0xef66_0004).unwrap());
    // No array.
    let empty = FlatRam::new(synth::BASE, 0x10_0000);
    assert!(!t.resync_tree(&empty, 0xef66_0004).unwrap());
}

/// An in-place resync of a table read earlier gives what a whole import of
/// the guest gives, for guest writes to bodies and header fields anywhere in
/// the array, and leaves the table clean.
#[test]
fn resync_in_place_equals_import() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    // Nothing changed: the same table.
    assert!(t.resync_in_place(&p.ram).unwrap());
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
    // A body in a slot no tree names, a header field, and a tree member.
    for slot in [1u16, 3, 4] {
        let b = p.body(slot);
        b.set(&mut p.ram, Object::HEALTH, 0.125 * f32::from(slot)).unwrap();
    }
    let h = p.header(3);
    h.set(&mut p.ram, ObjectHeader::CLUSTER, 9u16).unwrap();
    // A table with a Rust write pending is replaced like an import does.
    let live = t.handle_at(0).unwrap();
    t.set_flags(live, header::ACTIVE);
    assert!(t.is_dirty());
    assert!(t.resync_in_place(&p.ram).unwrap());
    let full = ObjectTable::import(&p.ram).unwrap().unwrap();
    assert_eq!(t.encode(), full.encode());
    assert!(t.differences(&full).is_empty());
    assert!(!t.is_dirty());
}

/// The in-place resync refuses what a whole import is due for: an
/// allocation or a free, a slot whose salt changed, another array, no array.
#[test]
fn resync_in_place_refuses_a_table_the_guest_left_behind() {
    let p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let mut q = counted();
    q.ram.write_bytes(synth::POOL + 0x3c, &3i32.to_le_bytes()).unwrap();
    assert!(!t.resync_in_place(&q.ram).unwrap());
    let mut q = counted();
    q.ram.write_bytes(synth::POOL + 0x40, &0xef68u16.to_le_bytes()).unwrap();
    assert!(!t.resync_in_place(&q.ram).unwrap());
    let mut q = counted();
    let h = q.header(1);
    h.set(&mut q.ram, ObjectHeader::SALT, 0xef70u16).unwrap();
    assert!(!t.resync_in_place(&q.ram).unwrap());
    let empty = FlatRam::new(synth::BASE, 0x10_0000);
    assert!(!t.resync_in_place(&empty).unwrap());
}

/// A body the guest moved on in, while the table's copy is as it was read,
/// is named by [`ObjectTable::stale_word`]; a word the record changed itself
/// is not.
#[test]
fn a_stale_copy_of_a_guest_word_is_named() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let h = t.handle_at(1).unwrap();
    assert_eq!(t.stale_word(&p.ram, 1, t.get(h).unwrap()), None);
    let b = p.body(1);
    b.set(&mut p.ram, Object::HEALTH, 0.25).unwrap();
    let (offset, guest, copy) = t.stale_word(&p.ram, 1, t.get(h).unwrap()).expect("the guest moved on");
    assert_eq!((guest, copy), (0.25f32.to_bits(), 0.5f32.to_bits()));
    // The table changed that word too: a write, not a stale copy.
    t.get_mut(h).unwrap().body[offset..offset + 4].copy_from_slice(&0.75f32.to_bits().to_le_bytes());
    assert_eq!(t.stale_word(&p.ram, 1, t.get(h).unwrap()), None);
    // Read again, the copy is the guest's.
    assert!(t.refresh(&p.ram, h).unwrap());
    assert_eq!(t.stale_word(&p.ram, 1, t.get(h).unwrap()), None);
}

/// A dirty slot's flush keeps a word the guest wrote after the table read
/// the body (the table's copy of it is unchanged), and still writes the word
/// the table changed.
#[test]
fn a_flush_keeps_the_words_the_guest_wrote_since_the_read() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let h = t.handle_at(1).unwrap();
    // The table edits the flags and one body word (`+0x14`), so the slot is dirty.
    t.get_mut(h).unwrap().body[0x14..0x18].copy_from_slice(&0xabcd_u32.to_le_bytes());
    // The guest writes the health after the read.
    p.body(1).set(&mut p.ram, Object::HEALTH, 0.25).unwrap();
    t.scatter_slots_at(&mut p.ram, &t.dirty_slots(), "test").unwrap();
    let body = guest_body(&p, 1);
    assert_eq!(body[0x14..0x18], 0xabcd_u32.to_le_bytes(), "the table's word is written");
    assert_eq!(p.body(1).get(&p.ram, Object::HEALTH).unwrap(), 0.25, "the guest's word stays");
}

/// The guest deleted slot 1's object and made another in it after the table
/// read it; a scatter of the slot (a dirty slot at a writers flush) leaves
/// the new object's header and body alone.
#[test]
fn a_slot_the_guest_reallocated_is_not_overwritten() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let h = t.handle_at(1).unwrap();
    t.get_mut(h).unwrap().flags ^= 0x80; // a Rust edit marks the slot dirty
    p.free(1);
    p.add(1, 0xef70, ObjectType::Weapon, header::ACTIVE);
    p.header(1).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
    p.body(1).set(&mut p.ram, Object::HEALTH, 0.125).unwrap();
    let (before, body) = (p.header(1).salt(&p.ram).unwrap(), guest_body(&p, 1));
    t.scatter_slots_at(&mut p.ram, &t.dirty_slots(), "test").unwrap();
    assert_eq!(p.header(1).salt(&p.ram).unwrap(), before);
    assert_eq!(guest_body(&p, 1), body);
}


/// Vouches for every range but the ones listed: a test's stand-in for the
/// runtime's write watch.
struct WrittenOnly(Vec<(u32, u32)>);

impl crate::Unwritten for WrittenOnly {
    fn unwritten(&self, addr: u32, len: u32) -> bool {
        !self.0.iter().any(|&(a, l)| addr < a + l && a < addr + len)
    }
}

/// `resync_with` follows the guest's frees and allocations in place, and
/// gives what a whole import gives.
#[test]
fn resync_with_follows_allocations_in_place() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    // A free of slot 1 (the scan start drops to it) and a new object in
    // slot 2, the old hole.
    p.free(1);
    p.ram.write_bytes(synth::POOL + 0x34, &1i32.to_le_bytes()).unwrap();
    p.add(2, 0xef67, ObjectType::Scenery, header::ACTIVE);
    p.header(2).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
    p.body(2).set(&mut p.ram, Object::HEALTH, 0.375).unwrap();
    p.ram.write_bytes(synth::POOL + 0x40, &0xef68u16.to_le_bytes()).unwrap();
    assert!(!t.resync_in_place(&p.ram).unwrap(), "the strict read refuses an allocation");
    let mut t = ObjectTable::import(&counted().ram).unwrap().unwrap();
    assert!(t.resync_with(&p.ram, &crate::AnyWritten).unwrap());
    let full = ObjectTable::import(&p.ram).unwrap().unwrap();
    assert_eq!(t.encode(), full.encode());
    assert!(!t.is_dirty());
    // The high water drops when the top slot is freed.
    p.free(4);
    p.set_high_water(4);
    assert!(t.resync_with(&p.ram, &crate::AnyWritten).unwrap());
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
    // Another array: a whole import is due.
    let empty = FlatRam::new(synth::BASE, 0x10_0000);
    assert!(!t.resync_with(&empty, &crate::AnyWritten).unwrap());
}

/// A body the guest wrote is read when the source names its range; a body
/// it vouches for is not read; a table with a Rust write pending is read
/// whole, whatever the source says.
#[test]
fn resync_with_reads_only_what_was_written() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let body = |slot: u16| synth::BODIES + u32::from(slot) * synth::BODY_SIZE;
    for slot in [1u16, 3] {
        p.body(slot).set(&mut p.ram, Object::HEALTH, 0.25).unwrap();
    }
    // Only slot 1's write is reported: slot 3 is vouched for and kept.
    assert!(t.resync_with(&p.ram, &WrittenOnly(vec![(body(1), 0x130)])).unwrap());
    assert_eq!(t.get(t.handle_at(1).unwrap()).unwrap().body, guest_body(&p, 1));
    assert_ne!(t.get(t.handle_at(3).unwrap()).unwrap().body, guest_body(&p, 3));
    // Reported, it is read.
    assert!(t.resync_with(&p.ram, &WrittenOnly(vec![(body(3), 4)])).unwrap());
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
    // A header change is always seen: the headers are read every time.
    p.header(4).set(&mut p.ram, ObjectHeader::CLUSTER, 5u16).unwrap();
    assert!(t.resync_with(&p.ram, &WrittenOnly(Vec::new())).unwrap());
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
    // A Rust write pending: the guest's copy replaces it, vouch or not.
    let h = t.handle_at(0).unwrap();
    t.get_mut(h).unwrap().body[0] ^= 0xff;
    assert!(t.resync_with(&p.ram, &WrittenOnly(Vec::new())).unwrap());
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
}

/// The pages whose bytes differ between two copies of the same memory:
/// the least a write watch reports for the writes between them.
fn changed_pages(before: &FlatRam, after: &FlatRam) -> Vec<u32> {
    let base = before.base();
    let mut pages: Vec<u32> = before
        .bytes()
        .iter()
        .zip(after.bytes())
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, _)| (base + i as u32) >> 12)
        .collect();
    pages.dedup();
    pages
}

/// The span the synthetic pool's array, bitmap and bodies lie in.
const LISTED_SPAN: (u32, u32) = (synth::POOL, synth::BODIES + synth::CAPACITY as u32 * synth::BODY_SIZE);

#[test]
fn watched_body_updates_touch_only_the_changed_region() {
    use guest_layout::testing::Logged;

    let mut p = counted();
    // One body spans the tail of a page, a full page and a short final page.
    let start = synth::BODIES + 0x3fc0;
    p.header(0).set(&mut p.ram, ObjectHeader::BODY, start).unwrap();
    p.header(0).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x1053).unwrap();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let h = t.handle_at(0).unwrap();
    let mut m = Logged::new(p.ram, true);
    for offset in [0, 63, 0x40, 0x412, 0x1052] {
        t.get_mut(h).unwrap().body[offset] ^= 1;
        m.log.borrow_mut().clear();
        assert!(t.publish_bodies(&mut m).unwrap());
        let accesses = m.log.borrow();
        assert_eq!(accesses.len(), 1);
        let a = &accesses[0];
        assert!(a.write && a.len <= 64);
        assert!((a.addr..a.addr + a.len).contains(&(start + offset as u32)));
        assert!(!t.is_dirty());
        assert_eq!(t.imported.get(0), Some(&t.get(h).unwrap().body));
        assert_eq!(t.encode(), ObjectTable::import(&m.inner).unwrap().unwrap().encode());
    }

    for (addr, bytes) in [(start, 0x40), (start + 0x40, 0x1000), (start + 0x1040, 0x13)] {
        m.inner.write_bytes(addr, &[0x77]).unwrap();
        m.log.borrow_mut().clear();
        let listed = crate::ListedPages { span: LISTED_SPAN, pages: vec![addr >> 12] };
        assert!(t.resync_with(&m, &listed).unwrap());
        let reads: Vec<_> = m
            .log
            .borrow()
            .iter()
            .filter(|a| (synth::BITMAP..LISTED_SPAN.1).contains(&a.addr))
            .map(|a| (a.addr, a.len))
            .collect();
        assert_eq!(reads, [(addr, bytes)]);
        assert_eq!(t.imported.get(0), Some(&t.get(h).unwrap().body));
        assert_eq!(t.encode(), ObjectTable::import(&m.inner).unwrap().unwrap().encode());
    }
}

#[test]
fn watched_body_updates_preserve_separated_edits_and_merge_later_guest_writes() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let h = t.handle_at(1).unwrap();
    let addr = t.get(h).unwrap().body_addr;
    let record = t.get_mut(h).unwrap();
    record.body[3] ^= 4;
    record.body[0x128] ^= 2;
    assert!(t.publish_bodies(&mut p.ram).unwrap());
    assert_eq!(t.get(h).unwrap().body, guest_body(&p, 1));
    // After a publish the next merge must compare to the new baseline.
    p.ram.write_bytes(addr + 3, &[0xaa]).unwrap();
    t.get_mut(h).unwrap().body[0x128] ^= 1;
    t.scatter_dirty_at(&mut p.ram, "test").unwrap();
    assert_eq!(guest_body(&p, 1)[3], 0xaa);
    let listed = crate::ListedPages { span: LISTED_SPAN, pages: vec![addr >> 12] };
    assert!(t.resync_with(&p.ram, &listed).unwrap());
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
    assert_eq!(t.imported.get(1), Some(&t.get(h).unwrap().body));
}

/// A read with the written pages listed visits only the slots on them: a
/// body written on a page not listed is kept as held, a header written on
/// one not listed too (the caller's promise), and a listed page's slots
/// are read.
#[test]
fn a_listed_read_visits_only_the_listed_pages() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    assert_eq!(t.read_span(), Some((synth::BITMAP, synth::BODIES + 4 * synth::BODY_SIZE + 0x130)));
    let page = |a: u32| a >> 12;
    let body = |slot: u16| synth::BODIES + u32::from(slot) * synth::BODY_SIZE;
    for slot in [1u16, 4] {
        p.body(slot).set(&mut p.ram, Object::HEALTH, 0.25).unwrap();
    }
    // Slots 0 to 3 share a page; slot 4 has one of its own.
    let listed = |pages: Vec<u32>| crate::ListedPages { span: LISTED_SPAN, pages };
    let reads = LISTED_READS.load(std::sync::atomic::Ordering::Relaxed);
    assert!(t.resync_with(&p.ram, &listed(vec![page(body(1))])).unwrap());
    assert!(LISTED_READS.load(std::sync::atomic::Ordering::Relaxed) > reads);
    assert_eq!(t.get(t.handle_at(1).unwrap()).unwrap().body, guest_body(&p, 1));
    assert_ne!(t.get(t.handle_at(4).unwrap()).unwrap().body, guest_body(&p, 4));
    assert!(t.resync_with(&p.ram, &listed(vec![page(body(4))])).unwrap());
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
    // A header the listing leaves out is kept; listed, it is read.
    p.header(3).set(&mut p.ram, ObjectHeader::CLUSTER, 5u16).unwrap();
    assert!(t.resync_with(&p.ram, &listed(Vec::new())).unwrap());
    assert_ne!(t.get(t.handle_at(3).unwrap()).unwrap().cluster, 5);
    assert!(t.resync_with(&p.ram, &listed(vec![page(synth::DATA)])).unwrap());
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
}

/// Every guest change a listed read can meet (a body written, a header
/// field, a free, an allocation into a hole, a body moved to another page,
/// the high water moving), each followed by a read with the pages the
/// change wrote listed: the table is what a whole import gives, and a
/// moved body is found on its new page afterwards.
#[test]
fn a_listed_read_equals_an_import() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let steps: Vec<Box<dyn Fn(&mut Synth)>> = vec![
        Box::new(|p| p.body(0).set(&mut p.ram, Object::HEALTH, 0.125).unwrap()),
        Box::new(|p| p.header(4).set(&mut p.ram, ObjectHeader::FLAGS, header::ACTIVE | header::AWAKE).unwrap()),
        // A free lowers the scan start to the slot.
        Box::new(|p| {
            p.free(1);
            p.ram.write_bytes(synth::POOL + 0x34, &1i32.to_le_bytes()).unwrap();
        }),
        Box::new(|p| {
            p.add(2, 0xef67, ObjectType::Weapon, header::ACTIVE);
            p.ram.write_bytes(synth::POOL + 0x40, &0xef68u16.to_le_bytes()).unwrap();
            p.header(2).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
            p.body(2).set(&mut p.ram, Object::HEALTH, 0.75).unwrap();
        }),
        // Slot 3's body moves to slot 9's place, a page of its own.
        Box::new(|p| {
            let mut b = vec![0u8; 0x130];
            guest_layout::Mem::read_bytes(&p.ram, synth::BODIES + 3 * synth::BODY_SIZE, &mut b).unwrap();
            p.ram.write_bytes(synth::BODIES + 9 * synth::BODY_SIZE, &b).unwrap();
            p.header(3).set(&mut p.ram, ObjectHeader::BODY, synth::BODIES + 9 * synth::BODY_SIZE).unwrap();
        }),
        Box::new(|p| p.body(3).set(&mut p.ram, Object::HEALTH, 0.0625).unwrap()),
        Box::new(|p| {
            p.ram.write_bytes(synth::BODIES + 9 * synth::BODY_SIZE + 0x20, &[7; 4]).unwrap();
        }),
        Box::new(|p| {
            p.free(4);
            p.set_high_water(4);
        }),
        Box::new(|_| {}),
    ];
    for (i, step) in steps.iter().enumerate() {
        let before = p.ram.clone();
        step(&mut p);
        let listed = crate::ListedPages { span: LISTED_SPAN, pages: changed_pages(&before, &p.ram) };
        assert!(t.resync_with(&p.ram, &listed).unwrap(), "step {i}");
        assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode(), "step {i}");
        assert_eq!(t.differences(&ObjectTable::import(&p.ram).unwrap().unwrap()), Vec::<String>::new(), "step {i}");
        assert!(!t.is_dirty());
    }
}

/// A span that leaves a body out, or a table with a Rust write pending,
/// reads whole: what the listing does not cover is compared.
#[test]
fn a_listing_that_does_not_cover_the_table_reads_whole() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    p.header(3).set(&mut p.ram, ObjectHeader::CLUSTER, 5u16).unwrap();
    let short = crate::ListedPages { span: (synth::POOL, synth::BODIES + synth::BODY_SIZE), pages: Vec::new() };
    assert!(t.resync_with(&p.ram, &short).unwrap());
    assert_eq!(t.get(t.handle_at(3).unwrap()).unwrap().cluster, 5);
    p.header(3).set(&mut p.ram, ObjectHeader::CLUSTER, 6u16).unwrap();
    let h = t.handle_at(0).unwrap();
    t.get_mut(h).unwrap().body[0] ^= 0xff;
    let all = crate::ListedPages { span: LISTED_SPAN, pages: Vec::new() };
    assert!(t.resync_with(&p.ram, &all).unwrap());
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
}

/// The HUD asks the sim many questions a frame, each through a new
/// `PoolMem`: while the pool is unchanged they share one shape, and any
/// change (an alloc, a moved body, a new flag, a delete) shows in the next.
#[test]
fn a_pool_view_reuses_the_shape_until_the_pool_changes() {
    let mut t = small();
    let a = t.alloc(rec(0, 0x200)).unwrap();
    let shape = |t: &ObjectTable| PoolMem::new(t).shape.clone();
    let first = shape(&t);
    assert!(std::sync::Arc::ptr_eq(&first, &shape(&t)), "an unchanged pool built its shape again");
    let header = |t: &ObjectTable, slot: u32| {
        let mut h = [0u8; STRIDE as usize];
        Mem::read_bytes(&PoolMem::new(t), VIRT_DATA + slot * STRIDE, &mut h).unwrap();
        h
    };
    let body = |t: &ObjectTable, addr: u32| {
        let mut b = [0u8; 4];
        Mem::read_bytes(&PoolMem::new(t), addr, &mut b).map(|()| b)
    };
    let b = t.alloc(rec(0, 0x100)).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&first, &shape(&t)));
    assert_eq!(header(&t, 1)[8..12], 0x100u32.to_le_bytes());
    assert_eq!(body(&t, 0x100), Ok([1, 2, 3, 4]));
    t.get_mut(b).unwrap().body_addr = 0x300;
    assert!(body(&t, 0x100).is_err(), "the moved body still shows where it was");
    assert_eq!(body(&t, 0x300), Ok([1, 2, 3, 4]));
    assert!(t.set_flags(a, 5));
    assert_eq!(header(&t, 0)[2], 5);
    t.delete(a).unwrap();
    assert!(body(&t, 0x200).is_err(), "the deleted body still shows");
    assert_eq!(header(&t, 0), [0; STRIDE as usize]);
}

/// A Rust write to a header, scattered, then the guest storing the old value
/// back: the listed read sees the guest's store. The headers' shadow follows
/// the scatter, so a guest header equal to what the table read before the
/// scatter is still a change.
#[test]
fn a_listed_read_sees_a_header_the_guest_put_back_after_a_scatter() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let before = p.ram.clone();
    let h = t.handle_at(3).unwrap();
    let old = t.get(h).unwrap().cluster;
    t.get_mut(h).unwrap().cluster = old + 5;
    t.scatter_slots_at(&mut p.ram, &t.dirty_slots(), "test").unwrap();
    t.clear_dirty();
    // The guest's store puts the cluster back.
    p.header(3).set(&mut p.ram, ObjectHeader::CLUSTER, old).unwrap();
    let mut pages = changed_pages(&before, &p.ram);
    pages.push(synth::DATA >> 12);
    pages.sort_unstable();
    pages.dedup();
    assert!(t.resync_with(&p.ram, &crate::ListedPages { span: LISTED_SPAN, pages }).unwrap());
    assert_eq!(t.get(h).unwrap().cluster, old);
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
    // A whole scatter drops the shadow; the next listed read visits the page's slots and makes
    // it again, and the same put-back is seen after it.
    t.scatter(&mut p.ram).unwrap();
    t.clear_dirty();
    let headers = crate::ListedPages { span: LISTED_SPAN, pages: vec![synth::DATA >> 12, synth::BITMAP >> 12] };
    p.header(1).set(&mut p.ram, ObjectHeader::CLUSTER, 3u16).unwrap();
    assert!(t.resync_with(&p.ram, &headers).unwrap());
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
    let h = t.handle_at(1).unwrap();
    t.get_mut(h).unwrap().cluster = 4;
    t.scatter_slots_at(&mut p.ram, &t.dirty_slots(), "test").unwrap();
    t.clear_dirty();
    p.header(1).set(&mut p.ram, ObjectHeader::CLUSTER, 3u16).unwrap();
    assert!(t.resync_with(&p.ram, &headers).unwrap());
    assert_eq!(t.get(h).unwrap().cluster, 3);
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
}

/// The Rust side scatters a header change, then the guest stores the old value back, in one step:
/// the header page's bytes end as they began, but both stores wrote it, so a watch lists it and
/// the listed read finds the guest's value. A listing of the pages whose bytes changed over the
/// step would leave the page out and the table stale: the seeded run below lists each store's
/// pages for that reason.
#[test]
fn a_scatter_and_a_guest_put_back_in_one_step_list_the_page() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let start = p.ram.clone();
    let h = t.handle_at(1).unwrap();
    let old = t.get(h).unwrap().cluster;
    let before = p.ram.clone();
    t.get_mut(h).unwrap().cluster = old + 2;
    t.scatter_slots_at(&mut p.ram, &t.dirty_slots(), "test").unwrap();
    t.clear_dirty();
    let mut written = changed_pages(&before, &p.ram);
    let before = p.ram.clone();
    p.header(1).set(&mut p.ram, ObjectHeader::CLUSTER, old).unwrap();
    written.extend(changed_pages(&before, &p.ram));
    written.sort_unstable();
    written.dedup();
    assert!(!changed_pages(&start, &p.ram).contains(&(synth::DATA >> 12)), "the page's bytes end as they began");
    assert!(written.contains(&(synth::DATA >> 12)));
    assert!(t.resync_with(&p.ram, &crate::ListedPages { span: LISTED_SPAN, pages: written }).unwrap());
    assert_eq!(t.get(h).unwrap().cluster, old);
    assert_eq!(t.encode(), ObjectTable::import(&p.ram).unwrap().unwrap().encode());
}

/// A seeded run of Rust header writes (scattered, the table then clean),
/// guest header stores (often putting back a value the table read) and body
/// stores, each step followed by a listed read with the pages changed since
/// the table last read the guest: after every read the table is what a
/// whole import gives. The listed reads compare the header pages with the
/// shadow and visit the changed slots alone.
#[test]
fn listed_reads_over_the_headers_shadow_equal_imports() {
    let mut p = counted();
    let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let live = [0u16, 1, 3, 4];
    for step in 0..200 {
        // The pages written this step, as a write watch lists them: each store's pages, not the
        // pages whose bytes differ at the end (a header the Rust side scattered and the guest put
        // back is on a written page whose bytes end as they began).
        let mut written = Vec::new();
        for _ in 0..1 + next(3) {
            let before = p.ram.clone();
            let slot = live[next(live.len() as u64) as usize];
            let h = p.header(slot);
            match next(4) {
                // The Rust side changes a header field and scatters it.
                0 => {
                    if let Some(h) = t.handle_at(slot) {
                        t.get_mut(h).unwrap().cluster = next(3) as u16;
                        t.scatter_slots_at(&mut p.ram, &t.dirty_slots(), "test").unwrap();
                        t.clear_dirty();
                    }
                }
                // The guest stores a header field, often a value the table holds.
                1 => h.set(&mut p.ram, ObjectHeader::CLUSTER, next(3) as u16).unwrap(),
                2 => {
                    let flags = if next(2) == 0 { header::ACTIVE } else { header::ACTIVE | header::AWAKE };
                    h.set(&mut p.ram, ObjectHeader::FLAGS, flags).unwrap();
                }
                // A body word.
                _ => p.body(slot).set(&mut p.ram, Object::HEALTH, next(4) as f32 / 4.0).unwrap(),
            }
            written.extend(changed_pages(&before, &p.ram));
        }
        written.sort_unstable();
        written.dedup();
        let listed = crate::ListedPages { span: LISTED_SPAN, pages: written };
        assert!(t.resync_with(&p.ram, &listed).unwrap(), "step {step}");
        let full = ObjectTable::import(&p.ram).unwrap().unwrap();
        assert_eq!(t.differences(&full), Vec::<String>::new(), "step {step}");
        assert_eq!(t.encode(), full.encode(), "step {step}");
    }
}

/// `is_current` asks of the table's own parts (the headers, the bitmap, the
/// bodies, the pool): a write to a page between them, another array's, is
/// no write to the table, while one on a header, bitmap or body page is.
#[test]
fn is_current_ignores_a_page_between_the_tables_parts() {
    let p = counted();
    let t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let listed = |pages: Vec<u32>| crate::ListedPages { span: LISTED_SPAN, pages };
    let logged = guest_layout::testing::Logged::new(&p.ram, true);
    assert!(t.is_current(&logged, &listed(Vec::new())).unwrap());
    assert_eq!(logged.log.borrow().iter().filter(|a| a.addr == synth::POOL).count(), 1);
    let between = 0x0050_5000u32 >> 12;
    assert!(synth::DATA + u32::from(synth::CAPACITY) * STRIDE <= between << 12 && (between + 1) << 12 <= synth::BODIES);
    assert!(t.is_current(&p.ram, &listed(vec![between])).unwrap());
    assert!(!t.is_current(&p.ram, &listed(vec![synth::DATA >> 12])).unwrap());
    assert!(!t.is_current(&p.ram, &listed(vec![synth::BITMAP >> 12])).unwrap());
    assert!(!t.is_current(&p.ram, &listed(vec![(synth::BODIES + 3 * synth::BODY_SIZE) >> 12])).unwrap());
}

#[test]
fn each_tree_pass_resolves_the_objects_array_once_and_the_next_pass_resolves_it_again() {
    struct Reads<'a>(&'a FlatRam, std::cell::Cell<usize>);
    impl Mem for Reads<'_> {
        fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
            if addr == guest_layout::global::OBJECTS.base {
                self.1.set(self.1.get() + 1);
            }
            self.0.read_bytes(addr, buf)
        }
    }
    let p = counted();
    let mut table = ObjectTable::import(&p.ram).unwrap().unwrap();
    let memory = Reads(&p.ram, std::cell::Cell::new(0));
    assert!(table.resync_tree_with(&memory, 0xef66_0004, false).unwrap());
    assert!(memory.1.replace(0) > 1);
    assert!(table.resync_tree_with(&memory, 0xef66_0004, true).unwrap());
    assert_eq!(memory.1.get(), 1);
    table.reload_after_call(&memory, 0xef66_0004).unwrap();
    assert_eq!(memory.1.get(), 2);
}
