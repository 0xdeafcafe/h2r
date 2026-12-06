//! The table's guest reads and writes through a memory that allows plain
//! spans against one that refuses them (`guest_layout::testing::Logged`):
//! the same table, the same bytes in the guest, the same faults
//! (docs/hooking/guest-layout/guest-layout.md, "Span accesses"). The access
//! counts the tests print are the per-call counts before (field by field)
//! and after (spans).

use super::*;
use crate::synth::{self, Pool as Synth};
use guest_layout::object::header;
use guest_layout::testing::Logged;
use guest_layout::{Datum, FlatRam, Object, ObjectType};

/// The synthetic arena of `table/tests.rs`: four objects, a free slot.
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
    p.ram.write_bytes(synth::POOL + 0x34, &2i32.to_le_bytes()).unwrap();
    p.ram.write_bytes(synth::POOL + 0x40, &0xef67u16.to_le_bytes()).unwrap();
    p
}

fn both(ram: &FlatRam) -> (Logged<FlatRam>, Logged<FlatRam>) {
    (Logged::new(ram.clone(), true), Logged::new(ram.clone(), false))
}

/// `ram` cut short `keep` bytes past the array header's start: the
/// header's later fields fault.
fn cut(ram: &FlatRam, keep: u32) -> FlatRam {
    let end = (synth::POOL + keep - ram.base()) as usize;
    FlatRam::from_bytes(ram.base(), ram.bytes()[..end].to_vec())
}

#[test]
fn an_import_reads_the_same_table_with_spans() {
    let p = guest();
    let (plain, each) = both(&p.ram);
    let a = ObjectTable::import(&plain).unwrap().unwrap();
    let b = ObjectTable::import(&each).unwrap().unwrap();
    assert_eq!(a.encode(), b.encode());
    assert!(plain.count() < each.count(), "import: {} accesses with spans, {} field by field", plain.count(), each.count());
    // The header's data pointer past the end of memory: the same fault.
    let short = cut(&p.ram, 0x42);
    let (plain, each) = both(&short);
    let (fa, fb) = (ObjectTable::import(&plain).err().expect("a fault"), ObjectTable::import(&each).err().expect("a fault"));
    assert_eq!(fa, fb);
    assert_eq!(fa, ImportError::Fault(Fault { addr: synth::POOL + 0x44, len: 4, write: false }));
    assert_eq!(*plain.log.borrow(), *each.log.borrow());
}

#[test]
fn a_resync_and_a_refresh_read_the_same_with_spans() {
    let mut p = guest();
    let t = ObjectTable::import(&p.ram).unwrap().unwrap();
    let (mut a, mut b) = (ObjectTable::import(&p.ram).unwrap().unwrap(), ObjectTable::import(&p.ram).unwrap().unwrap());
    // The guest changes a body behind the tables.
    p.body(3).set(&mut p.ram, Object::HEALTH, 0.25).unwrap();
    let (plain, each) = both(&p.ram);
    assert_eq!(a.agrees_with(&plain), b.agrees_with(&each));
    assert_eq!(a.resync_in_place(&plain), b.resync_in_place(&each));
    assert_eq!(a.encode(), b.encode());
    let h = a.pool.handle_at(3).unwrap();
    assert_eq!(a.refresh(&plain, h), b.refresh(&each, h));
    assert_eq!(a.encode(), b.encode());
    assert!(plain.count() < each.count(), "resync and refresh: {} with spans, {} field by field", plain.count(), each.count());
    // A header cut before `next_salt`: agrees_with faults alike.
    let short = cut(&p.ram, 0x3e);
    let (plain, each) = both(&short);
    let (fa, fb) = (t.agrees_with(&plain), t.agrees_with(&each));
    assert_eq!(fa, fb);
    assert!(fa.is_err());
    assert_eq!(*plain.log.borrow(), *each.log.borrow());
}

#[test]
fn a_scatter_writes_the_same_bytes_with_spans() {
    let p = guest();
    // The same edits on a fresh import each time: a scatter forgets the
    // slots it freed, so a table is scattered once.
    let changed = || {
        let mut t = ObjectTable::import(&p.ram).unwrap().unwrap();
        let h = t.pool.handle_at(1).unwrap();
        t.get_mut(h).unwrap().body[0x10] ^= 0xff;
        let body_addr = synth::BODIES + 2 * synth::BODY_SIZE;
        let fresh = t.alloc(ObjectRecord { flags: 1, kind: 0, cluster: 2, body_size: 4, body_addr, body: vec![9; 4] }).unwrap();
        let gone = t.pool.handle_at(4).unwrap();
        t.delete(gone).unwrap();
        (t, [1u16, fresh.index(), 4])
    };
    let (mut plain, mut each) = both(&p.ram);
    let ((a, slots), (b, _)) = (changed(), changed());
    a.scatter_slots(&mut plain, &slots).unwrap();
    b.scatter_slots(&mut each, &slots).unwrap();
    assert_eq!(plain.inner.bytes(), each.inner.bytes());
    assert!(plain.count() < each.count(), "scatter_slots: {} with spans, {} field by field", plain.count(), each.count());
    let (mut plain, mut each) = both(&p.ram);
    let ((a, _), (b, _)) = (changed(), changed());
    a.scatter(&mut plain).unwrap();
    b.scatter(&mut each).unwrap();
    assert_eq!(plain.inner.bytes(), each.inner.bytes());
    assert!(plain.count() < each.count(), "scatter: {} with spans, {} field by field", plain.count(), each.count());
    // The allocation state cut at `next_salt`: the words before it land,
    // then the same fault.
    let short = cut(&p.ram, 0x41);
    let (mut plain, mut each) = both(&short);
    let ((a, _), (b, _)) = (changed(), changed());
    let fa = a.scatter_slots(&mut plain, &slots);
    let fb = b.scatter_slots(&mut each, &slots);
    assert_eq!(fa, fb);
    assert!(fa.is_err());
    assert_eq!(plain.inner.bytes(), each.inner.bytes());
}
