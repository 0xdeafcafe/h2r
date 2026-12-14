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
        let t = e.take(&mut g);
        assert_eq!(t.len(), 3);
        assert!(t.read_at().is_some());
        e.put(t);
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
    let t = e.take(&mut g);
    e.put(t);
    store_health(&mut g, &p, 1, 0.25);
    let t = e.take(&mut g);
    let h = t.handle_at(1).unwrap();
    assert_eq!(t.get(h).unwrap().field(Object::HEALTH), 0.25);
    assert_eq!(t.encode(), import(&g).encode());
    assert_eq!((e.imports(), e.vouched()), (1, 1));
    e.put(t);

    // What the watch vouches for: the page of slots 0 and 1 is written, the
    // page of slot 4 and the headers are not, and nothing outside the
    // watched span is. The listing names the one page written.
    store_health(&mut g, &p, 0, 0.5);
    let since = e.reads.writes.drain(&mut g);
    assert_eq!(since, e.held.last().unwrap().read_at(), "the held table was read right after the previous drain");
    let pages = Pages { writes: &e.reads.writes, guest: &g };
    assert!(!pages.unwritten(body(0), 0x130));
    assert!(!pages.unwritten(body(1), 0x130));
    assert!(pages.unwritten(body(4), 0x130));
    assert!(pages.unwritten(synth::DATA, 12));
    assert!(!pages.unwritten(synth::TAG_DATA, 4));
    let listed = pages.written_pages().expect("a watched span");
    assert_eq!(listed.pages, &[body(0) >> 12]);
    assert!(listed.covers(synth::DATA, 5 * 12) && listed.covers(body(4), 0x130));
}

/// Entries between guest writes read only the slots on the written pages
/// (`ObjectTable::read_listed`), and still give what an import gives: a
/// body written, a header written, a free and an allocation.
#[test]
fn entries_read_only_the_written_pages_slots() {
    use std::sync::atomic::Ordering::Relaxed;
    let (mut g, p) = guest();
    let mut e = EntryObjects::default();
    let t = e.take(&mut g);
    e.put(t);
    let (reads, slots) = (sim_objects::table::LISTED_READS.load(Relaxed), sim_objects::table::LISTED_SLOTS.load(Relaxed));
    store_health(&mut g, &p, 4, 0.25);
    let t = e.take(&mut g);
    assert_eq!(t.encode(), import(&g).encode());
    assert_eq!(sim_objects::table::LISTED_READS.load(Relaxed), reads + 1);
    assert_eq!(sim_objects::table::LISTED_SLOTS.load(Relaxed), slots + 1, "slot 4 alone");
    e.put(t);
    {
        let m: &mut dyn GuestMemory = &mut g;
        p.header(1).set(m, ObjectHeader::CLUSTER, 9u16).unwrap();
    }
    let t = e.take(&mut g);
    assert_eq!(t.get(t.handle_at(1).unwrap()).unwrap().cluster, 9);
    assert_eq!(t.encode(), import(&g).encode());
    e.put(t);
    let mut q = pool();
    q.free(1);
    guest_layout::MemMut::write_bytes(&mut q.ram, synth::POOL + 0x34, &1i32.to_le_bytes()).unwrap();
    q.add(2, 0xef65, ObjectType::Scenery, header::ACTIVE);
    q.header(2).set(&mut q.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
    guest_layout::MemMut::write_bytes(&mut q.ram, synth::POOL + 0x40, &0xef66u16.to_le_bytes()).unwrap();
    let mut bytes = vec![0u8; LEN as usize];
    guest_layout::Mem::read_bytes(&q.ram, synth::BASE, &mut bytes).unwrap();
    GuestMemory::write(&mut g, synth::BASE, &bytes).unwrap();
    let t = e.take(&mut g);
    assert_eq!(t.encode(), import(&g).encode());
    assert_eq!(e.imports(), 1);
    assert_eq!(sim_objects::table::LISTED_READS.load(Relaxed), reads + 3);
}

/// A nested entry (a callout's guest code calling another entry) drains in
/// between: the outer entry's table is then read whole, never vouched for,
/// and still sees every write.
#[test]
fn a_nested_entry_breaks_the_vouch_but_not_the_read() {
    let (mut g, p) = guest();
    let mut e = EntryObjects::default();
    let t = e.take(&mut g);
    e.put(t);
    let outer = e.take(&mut g);
    // The nested entry finds no table held: an import.
    let inner = e.take(&mut g);
    assert_eq!(e.imports(), 2);
    store_health(&mut g, &p, 4, 0.75);
    e.put(inner);
    e.put(outer);
    let vouched = e.vouched();
    let t = e.take(&mut g);
    assert_eq!(e.vouched(), vouched, "the outer table predates the nested drain");
    assert_eq!(t.get(t.handle_at(4).unwrap()).unwrap().field(Object::HEALTH), 0.75);
    assert_eq!(t.encode(), import(&g).encode());
}

/// The guest frees and makes objects between entries: followed in place.
#[test]
fn an_allocation_between_entries_is_followed_in_place() {
    let (mut g, _) = guest();
    let mut e = EntryObjects::default();
    let t = e.take(&mut g);
    e.put(t);
    let mut p = pool();
    p.free(1);
    guest_layout::MemMut::write_bytes(&mut p.ram, synth::POOL + 0x34, &1i32.to_le_bytes()).unwrap();
    p.add(2, 0xef65, ObjectType::Scenery, header::ACTIVE);
    p.header(2).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
    guest_layout::MemMut::write_bytes(&mut p.ram, synth::POOL + 0x40, &0xef66u16.to_le_bytes()).unwrap();
    let mut bytes = vec![0u8; LEN as usize];
    guest_layout::Mem::read_bytes(&p.ram, synth::BASE, &mut bytes).unwrap();
    GuestMemory::write(&mut g, synth::BASE, &bytes).unwrap();
    let t = e.take(&mut g);
    assert_eq!(e.imports(), 1);
    assert!(t.handle_at(1).is_none());
    assert_eq!(t.handle_at(2).map(|h| h.salt()), Some(0xef65));
    assert_eq!(t.encode(), import(&g).encode());
}

/// A callout inside an entry (`sim_ai_host::take_stores`) reads the entry's
/// table over the same watch: the callee's write is seen, the entry's next
/// take is still vouched for, and nothing is imported again.
#[test]
fn a_callouts_read_keeps_the_entrys_vouch() {
    let (mut g, p) = guest();
    let mut e = EntryObjects::default();
    let t = e.take(&mut g);
    e.put(t);
    let mut t = e.take(&mut g);
    store_health(&mut g, &p, 4, 0.5);
    e.reads.sync(&mut g, &mut t);
    assert_eq!(t.get(t.handle_at(4).unwrap()).unwrap().field(Object::HEALTH), 0.5);
    assert_eq!(t.encode(), import(&g).encode());
    e.put(t);
    let t = e.take(&mut g);
    assert_eq!((e.imports(), e.vouched()), (1, 3));
    assert_eq!(t.encode(), import(&g).encode());
}

/// Two readers over their own watches (the entries' and the world's) do
/// not break each other's vouch: a table carries the drain its last read
/// followed, of whichever reader, and either vouches for a read made since
/// its own last drain.
#[test]
fn two_readers_vouch_for_each_others_reads() {
    let (mut g, p) = guest();
    let mut a = ObjectReads::new("test reader a");
    let mut b = ObjectReads::new("test reader b");
    let (mut ta, mut tb) = (ObjectTable::default(), ObjectTable::default());
    for i in 0..4 {
        a.sync(&mut g, &mut ta);
        store_health(&mut g, &p, 0, i as f32);
        b.sync(&mut g, &mut tb);
        assert_eq!(tb.get(tb.handle_at(0).unwrap()).unwrap().field(Object::HEALTH), i as f32);
    }
    a.sync(&mut g, &mut ta);
    assert_eq!(ta.get(ta.handle_at(0).unwrap()).unwrap().field(Object::HEALTH), 3.0);
    assert_eq!(ta.encode(), import(&g).encode());
    assert_eq!((a.imports(), a.vouched()), (1, 4));
    assert_eq!((b.imports(), b.vouched()), (1, 3));
    // A table the other reader read after b's last drain is vouched for,
    // a guest store between included, and agrees with a whole import.
    store_health(&mut g, &p, 0, 7.0);
    b.sync(&mut g, &mut ta);
    assert_eq!(b.vouched(), 4);
    assert_eq!(ta.get(ta.handle_at(0).unwrap()).unwrap().field(Object::HEALTH), 7.0);
    assert_eq!(ta.encode(), import(&g).encode());
    // tb was read before a's last drain: a compares it whole.
    a.sync(&mut g, &mut tb);
    assert_eq!(a.vouched(), 4);
    assert_eq!(tb.encode(), import(&g).encode());
}

/// A Rust write scattered as dirty slots only (`ObjectTable::scatter_dirty_at`,
/// what the world seam and the row seams write) reaches the changed body's
/// page and no other, so the next watched read keeps the rest unread.
#[test]
fn a_dirty_scatter_writes_only_the_changed_pages() {
    let (mut g, _) = guest();
    let mut r = ObjectReads::new("test dirty scatter");
    let mut t = ObjectTable::default();
    r.sync(&mut g, &mut t);
    let h = t.handle_at(4).unwrap();
    t.get_mut(h).unwrap().set_field(Object::HEALTH, 0.125);
    assert_eq!(t.dirty_slots(), vec![4]);
    t.scatter_dirty_at(&mut g as &mut dyn GuestMemory, "test").unwrap();
    assert!(!t.is_dirty());
    assert!(r.writes.drain(&mut g).is_some());
    let pages = Pages { writes: &r.writes, guest: &g };
    assert!(pages.unwritten(body(0), 0x130), "slot 0's page was not scattered");
    assert!(!pages.unwritten(body(4), 0x130));
    assert_eq!(t.encode(), import(&g).encode());
}

/// A slot a writer borrowed and left as it was is dirty, but its scatter
/// stores nothing (`ObjectTable::scatter_slots_at` writes only bytes that
/// differ from the arena's): its body page stays unwritten for the next
/// watched read, and the arena is what it was.
#[test]
fn a_dirty_slot_left_unchanged_keeps_its_page_unwritten() {
    let (mut g, _) = guest();
    let mut r = ObjectReads::new("test unchanged scatter");
    let mut t = ObjectTable::default();
    r.sync(&mut g, &mut t);
    let before = import(&g).encode();
    for slot in [0, 1, 4] {
        let h = t.handle_at(slot).unwrap();
        t.get_mut(h).unwrap();
    }
    assert_eq!(t.dirty_slots(), vec![0, 1, 4]);
    t.scatter_dirty_at(&mut g as &mut dyn GuestMemory, "test").unwrap();
    assert!(r.writes.drain(&mut g).is_some());
    let pages = Pages { writes: &r.writes, guest: &g };
    for slot in [0, 1, 4] {
        assert!(pages.unwritten(body(slot), 0x130), "slot {slot}'s page was not written");
    }
    assert_eq!(import(&g).encode(), before);
}

/// A drain that found no page written vouches for the whole span at once,
/// and a page is folded once per drain, then answered from the memo.
#[test]
fn the_pages_answer_from_the_drain_once() {
    let (mut g, p) = guest();
    let mut r = ObjectReads::new("test pages");
    let mut t = ObjectTable::default();
    r.sync(&mut g, &mut t);
    r.writes.drain(&mut g);
    assert!(r.writes.clean);
    let pages = Pages { writes: &r.writes, guest: &g };
    assert!(pages.unwritten(body(0), 0x130) && pages.unwritten(body(4), 0x130));
    assert!(pages.unwritten(synth::DATA, 12), "the headers are in the span");
    assert!(!pages.unwritten(synth::TAG_DATA, 4), "outside the span is never vouched for");
    assert_eq!(pages.written_pages().map(|w| w.pages.len()), Some(0));
    store_health(&mut g, &p, 1, 0.5);
    r.writes.drain(&mut g);
    assert!(!r.writes.clean);
    let pages = Pages { writes: &r.writes, guest: &g };
    for _ in 0..2 {
        assert!(!pages.unwritten(body(0), 0x130));
        assert!(pages.unwritten(body(4), 0x130));
    }
    let page = (body(0) >> PAGE_SHIFT) - r.writes.memo_base;
    assert_eq!(r.writes.memo[page as usize].get(), WRITTEN);
    let page = (body(4) >> PAGE_SHIFT) - r.writes.memo_base;
    assert_eq!(r.writes.memo[page as usize].get(), CLEAN);
}

/// The world's callout read (`world::import_object_table_watched`) follows
/// the guest's writes into the shared table. Its reader is the process's,
/// which other tests drain too, so only the result is checked here.
#[test]
fn the_worlds_watched_read_follows_the_guest() {
    let (mut g, p) = guest();
    let shared = std::sync::Mutex::new(ObjectTable::default());
    for i in 0..3 {
        store_health(&mut g, &p, 4, i as f32);
        crate::world::import_object_table_watched(&mut g, &shared);
        let t = shared.lock().unwrap();
        assert_eq!(t.get(t.handle_at(4).unwrap()).unwrap().field(Object::HEALTH), i as f32);
        assert_eq!(t.encode(), import(&g).encode());
    }
}

/// The guest's whole memory, for comparing two runs byte for byte.
fn bytes(g: &Guest) -> Vec<u8> {
    let mut b = vec![0u8; LEN as usize];
    GuestMemory::read(g, synth::BASE, &mut b).unwrap();
    b
}

/// A seeded run of ticks, each a row of entries with the guest's own stores between them: one
/// guest brought up by the held table over the watch (which finds the table current when no page was
/// written), the other by a whole import at every entry. After every entry the two tables encode
/// alike and the two guests hold the same bytes.
#[test]
fn entries_over_the_watch_leave_what_whole_imports_leave() {
    let (mut a, pa) = guest();
    let (mut b, pb) = guest();
    let mut e = EntryObjects::default();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let slots = [0u16, 1, 4];
    let mut entries = 0;
    for tick in 0..30 {
        for _ in 0..(1 + next(6)) {
            // The guest's own store between two entries, one in three.
            if next(3) == 0 {
                let slot = slots[next(3) as usize];
                let v = next(1000) as f32 / 1000.0;
                store_health(&mut a, &pa, slot, v);
                store_health(&mut b, &pb, slot, v);
            }
            let mut ta = e.take(&mut a);
            let mut tb = import(&b);
            assert_eq!(ta.encode(), tb.encode(), "tick {tick}: the held table is the guest's");
            // The entry's own change, one in three, scattered as an entry scatters.
            if next(3) == 0 {
                let slot = slots[next(3) as usize];
                let v = next(1000) as f32 / 1000.0;
                let h = ta.handle_at(slot).unwrap();
                ta.get_mut(h).unwrap().set_field(Object::HEALTH, v);
                ta.scatter_dirty_at(&mut a as &mut dyn GuestMemory, "test").unwrap();
                let h = tb.handle_at(slot).unwrap();
                tb.get_mut(h).unwrap().set_field(Object::HEALTH, v);
                tb.scatter_dirty_at(&mut b as &mut dyn GuestMemory, "test").unwrap();
            }
            e.put(ta);
            entries += 1;
            assert_eq!(bytes(&a), bytes(&b), "tick {tick}: the guests hold the same bytes");
        }
    }
    assert!(e.skipped() > 0, "some of {entries} entries found the table current");
    assert!(e.skipped() < entries, "the entries that followed a store read it");
    assert_eq!(e.imports(), 1);
}

/// A read that finds the table current counts and reads nothing; a store on any watched page is a
/// read.
#[test]
fn a_current_table_is_not_read_and_a_store_is() {
    let (mut g, p) = guest();
    let mut e = EntryObjects::default();
    // The synthetic array's allocation state is not the table's until an entry scatters it: the
    // first entry does, the second reads what it wrote, the third finds nothing written.
    let mut t = e.take(&mut g);
    let h = t.handle_at(4).unwrap();
    t.get_mut(h).unwrap().set_field(Object::HEALTH, 0.5);
    t.scatter_dirty_at(&mut g as &mut dyn GuestMemory, "test").unwrap();
    e.put(t);
    let t = e.take(&mut g);
    e.put(t);
    assert_eq!(e.skipped(), 0);
    let t = e.take(&mut g);
    assert_eq!(e.skipped(), 1);
    e.put(t);
    store_health(&mut g, &p, 4, 0.75);
    let t = e.take(&mut g);
    assert_eq!(e.skipped(), 1, "a store on slot 4's page is read");
    assert_eq!(t.get(t.handle_at(4).unwrap()).unwrap().field(Object::HEALTH), 0.75);
    e.put(t);
    let t = e.take(&mut g);
    assert_eq!(e.skipped(), 2, "and the next entry finds it current again");
    e.put(t);
}

/// A store to a page inside the watched span but in none of the table's parts (another array
/// between the headers and the bodies) leaves the table current: the next entry reads nothing.
#[test]
fn a_store_between_the_tables_parts_leaves_it_current() {
    let (mut g, p) = guest();
    let mut e = EntryObjects::default();
    let mut t = e.take(&mut g);
    let h = t.handle_at(4).unwrap();
    t.get_mut(h).unwrap().set_field(Object::HEALTH, 0.5);
    t.scatter_dirty_at(&mut g as &mut dyn GuestMemory, "test").unwrap();
    e.put(t);
    let t = e.take(&mut g);
    e.put(t);
    let t = e.take(&mut g);
    e.put(t);
    let skipped = e.skipped();
    assert!(skipped > 0);
    let between = 0x0050_5000;
    assert!(synth::DATA + u32::from(synth::CAPACITY) * 12 <= between && between + 0x1000 <= synth::BODIES);
    GuestMemory::write(&mut g, between, &[1, 2, 3, 4]).unwrap();
    let t = e.take(&mut g);
    assert_eq!(e.skipped(), skipped + 1, "the store is in the watched span, not in the table");
    assert_eq!(t.encode(), import(&g).encode());
    e.put(t);
    store_health(&mut g, &p, 4, 0.25);
    let t = e.take(&mut g);
    assert_eq!(e.skipped(), skipped + 1, "a body store is read");
    assert_eq!(t.get(t.handle_at(4).unwrap()).unwrap().field(Object::HEALTH), 0.25);
}

#[test]
fn suspended_entries_keep_independent_tables_and_revalidate_the_next_tree() {
    let cache = Trees::new();
    let raw = 0xef62_0000;
    for (switch, limit) in [("impl.sim.tick-trees", 2), ("-impl.sim.tick-trees", 1)] {
        cache.configure(&hooks::Switches::parse(switch).unwrap());
        let (mut g, p) = guest();
        g.write(synth::POOL + 0x3c, &3i32.to_le_bytes()).unwrap();
        let (outer_epoch, outer) = cache.take(&g, raw);
        let (nested_epoch, nested) = cache.take(&g, raw);
        let outside = |t: &ObjectTable| t.at_slot_of(4).unwrap().1.body.as_ptr();
        let buffers = [outside(&outer), outside(&nested)];
        assert_ne!(buffers[0], buffers[1]);
        cache.put(nested_epoch, nested);
        cache.put(outer_epoch, outer);
        assert_eq!(cache.held.lock().unwrap().len(), limit);
        store_health(&mut g, &p, 0, 0.25);
        let (_, a) = cache.take(&g, raw);
        let (_, b) = cache.take(&g, raw);
        if limit == 2 {
            assert_eq!([outside(&a), outside(&b)], buffers);
        }
        for table in [a, b] {
            assert_eq!(table.encode(), import(&g).encode());
            assert!(!table.is_dirty());
        }
    }
}

#[test]
fn tree_switch_reconciles_free_and_reallocation_but_never_reuses_an_old_level() {
    let raw = 0xef62_0000;
    for (switch, expected) in [("-impl.sim.tick-trees", 0), ("impl.sim.tick-trees", 2)] {
        let cache = Trees::new();
        cache.configure(&hooks::Switches::parse(switch).unwrap());
        let (mut g, mut p) = guest();
        g.write(synth::POOL + 0x3c, &3i32.to_le_bytes()).unwrap();
        let (epoch, initial) = cache.take(&g, raw);
        let old = initial.handle_at(1).unwrap();
        cache.put(epoch, initial);

        // Change a slot outside the current tree. Tree-only refresh would miss it.
        let mut bytes = vec![0; LEN as usize];
        p.free(1);
        guest_layout::Mem::read_bytes(&p.ram, synth::BASE, &mut bytes).unwrap();
        g.write(synth::BASE, &bytes).unwrap();
        g.write(synth::POOL + 0x34, &1i32.to_le_bytes()).unwrap();
        g.write(synth::POOL + 0x3c, &2i32.to_le_bytes()).unwrap();
        let (epoch, freed) = cache.take(&g, raw);
        assert!(freed.handle_at(1).is_none());
        assert_eq!(freed.encode(), import(&g).encode());
        cache.put(epoch, freed);

        p.add(1, 0xef65, ObjectType::Scenery, header::ACTIVE);
        p.header(1).set(&mut p.ram, ObjectHeader::BODY_SIZE, 0x130).unwrap();
        guest_layout::Mem::read_bytes(&p.ram, synth::BASE, &mut bytes).unwrap();
        g.write(synth::BASE, &bytes).unwrap();
        g.write(synth::POOL + 0x3c, &3i32.to_le_bytes()).unwrap();
        g.write(synth::POOL + 0x40, &0xef66u16.to_le_bytes()).unwrap();
        let (epoch, reused) = cache.take(&g, raw);
        assert!(reused.get(old).is_none());
        assert_eq!(reused.handle_at(1).unwrap().salt(), 0xef65);
        assert_eq!(reused.encode(), import(&g).encode());
        assert_eq!(cache.reconciled.load(Ordering::Relaxed), expected);
        cache.put(epoch, reused);

        // Remap the level at identical addresses, even preserving allocation
        // counts and salts. Only an unrelated object's body changes.
        GuestMemory::read(&g, synth::BASE, &mut bytes).unwrap();
        g.unmap(synth::BASE, LEN).unwrap();
        g.map(synth::BASE, LEN, 0x10_0000, Permissions::RW).unwrap();
        g.write(synth::BASE, &bytes).unwrap();
        store_health(&mut g, &p, 4, 0.75);
        let (new_epoch, reloaded) = cache.take(&g, raw);
        assert!(new_epoch != epoch);
        assert_eq!(reloaded.encode(), import(&g).encode());
        assert_eq!(cache.reconciled.load(Ordering::Relaxed), expected);
    }
}
