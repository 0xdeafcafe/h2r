use super::*;
use guest_layout::object::header;
use guest_layout::{Object, ObjectHeader, ObjectType};
use runtime::guest::Permissions;
use sim_objects::synth;

/// The synthetic pool's memory (`synth::Pool::new`).
const LEN: u32 = 0x0008_0000;

/// Objects in slots 0, 1 and 4: 0 and 1 share a body page, 4 is on its own.
fn pool() -> synth::Pool {
    let mut p = synth::Pool::new();
    p.add(0, 0xef62, ObjectType::Biped, header::ACTIVE);
    p.add(1, 0xef63, ObjectType::Scenery, header::ACTIVE);
    p.add(4, 0xef64, ObjectType::Weapon, header::ACTIVE);
    guest_layout::MemMut::write_bytes(&mut p.ram, synth::POOL + 0x40, &0xef65u16.to_le_bytes()).unwrap();
    guest_layout::MemMut::write_bytes(&mut p.ram, synth::POOL + 0x34, &2i32.to_le_bytes()).unwrap();
    for slot in [0, 1, 4] {
        p.header(slot).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
    }
    p
}

/// The pool in a runtime guest, whose stores the write watch sees.
fn guest() -> (Guest, synth::Pool) {
    let p = pool();
    let mut g = Guest::new();
    g.map(synth::BASE, LEN, 0x10_0000, Permissions::RW).unwrap();
    let mut bytes = vec![0u8; LEN as usize];
    guest_layout::Mem::read_bytes(&p.ram, synth::BASE, &mut bytes).unwrap();
    GuestMemory::write(&mut g, synth::BASE, &bytes).unwrap();
    (g, p)
}

fn body(slot: u16) -> u32 {
    synth::BODIES + u32::from(slot) * synth::BODY_SIZE
}

/// A guest store, as lifted code makes it.
fn store_health(g: &mut Guest, p: &synth::Pool, slot: u16, v: f32) {
    let m: &mut dyn GuestMemory = g;
    p.body(slot).set(m, Object::HEALTH, v).unwrap();
}

fn import(g: &Guest) -> ObjectTable {
    ObjectTable::import(g as &dyn GuestMemory).unwrap().unwrap()
}

/// One entry after another (a tick's many calls): one import, then each
/// entry reads the held table again in place, vouched for by the watch.
#[test]
fn an_entry_called_n_times_in_one_tick_imports_once() {
    let (mut g, _) = guest();
    let mut e = EntryObjects::default();
    for _ in 0..5 {
        let (t, at) = e.take(&mut g);
        assert_eq!(t.len(), 3);
        assert!(at.is_some());
        e.put(t, at);
    }
    assert_eq!(e.imports(), 1);
    assert_eq!(e.vouched(), 4);
}

/// A guest write between two entries is in the second entry's table, and
/// only the written page is read again.
#[test]
fn a_guest_write_between_two_entries_is_seen_by_the_second() {
    let (mut g, p) = guest();
    let mut e = EntryObjects::default();
    let (t, at) = e.take(&mut g);
    e.put(t, at);
    store_health(&mut g, &p, 1, 0.25);
    let (t, at) = e.take(&mut g);
    let h = t.handle_at(1).unwrap();
    assert_eq!(t.get(h).unwrap().field(Object::HEALTH), 0.25);
    assert_eq!(t.encode(), import(&g).encode());
    assert_eq!((e.imports(), e.vouched()), (1, 1));
    e.put(t, at);

    // What the watch vouches for: the page of slots 0 and 1 is written, the
    // page of slot 4 is not, and nothing outside the watched span is.
    store_health(&mut g, &p, 0, 0.5);
    let since = e.writes.drain(&mut g);
    assert_eq!(since, e.held.last().unwrap().at);
    let pages = Pages { writes: &e.writes, guest: &g };
    assert!(!pages.unwritten(body(0), 0x130));
    assert!(!pages.unwritten(body(1), 0x130));
    assert!(pages.unwritten(body(4), 0x130));
    assert!(!pages.unwritten(synth::DATA, 12));
}

/// A nested entry (a callout's guest code calling another entry) drains in
/// between: the outer entry's table is then read whole, never vouched for,
/// and still sees every write.
#[test]
fn a_nested_entry_breaks_the_vouch_but_not_the_read() {
    let (mut g, p) = guest();
    let mut e = EntryObjects::default();
    let (t, at) = e.take(&mut g);
    e.put(t, at);
    let (outer, outer_at) = e.take(&mut g);
    // The nested entry finds no table held: an import.
    let (inner, inner_at) = e.take(&mut g);
    assert_eq!(e.imports(), 2);
    store_health(&mut g, &p, 4, 0.75);
    e.put(inner, inner_at);
    e.put(outer, outer_at);
    let vouched = e.vouched();
    let (t, _) = e.take(&mut g);
    assert_eq!(e.vouched(), vouched, "the outer table predates the nested drain");
    assert_eq!(t.get(t.handle_at(4).unwrap()).unwrap().field(Object::HEALTH), 0.75);
    assert_eq!(t.encode(), import(&g).encode());
}

/// The guest frees and makes objects between entries: followed in place.
#[test]
fn an_allocation_between_entries_is_followed_in_place() {
    let (mut g, _) = guest();
    let mut e = EntryObjects::default();
    let (t, at) = e.take(&mut g);
    e.put(t, at);
    let mut p = pool();
    p.free(1);
    guest_layout::MemMut::write_bytes(&mut p.ram, synth::POOL + 0x34, &1i32.to_le_bytes()).unwrap();
    p.add(2, 0xef65, ObjectType::Scenery, header::ACTIVE);
    p.header(2).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
    guest_layout::MemMut::write_bytes(&mut p.ram, synth::POOL + 0x40, &0xef66u16.to_le_bytes()).unwrap();
    let mut bytes = vec![0u8; LEN as usize];
    guest_layout::Mem::read_bytes(&p.ram, synth::BASE, &mut bytes).unwrap();
    GuestMemory::write(&mut g, synth::BASE, &bytes).unwrap();
    let (t, _) = e.take(&mut g);
    assert_eq!(e.imports(), 1);
    assert!(t.handle_at(1).is_none());
    assert_eq!(t.handle_at(2).map(|h| h.salt()), Some(0xef65));
    assert_eq!(t.encode(), import(&g).encode());
}
