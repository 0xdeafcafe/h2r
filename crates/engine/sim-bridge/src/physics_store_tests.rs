use super::*;
use runtime::{Guest, guest::Permissions};
use sim_havok::heap::{GLOBALS, HEADER, HEAP_SIZE};
use sim_havok::mem::ClassPages;

const BASE: u32 = 0x0080_0000;
const TOTAL: usize = (HEADER + HEAP_SIZE) as usize;
const START: u32 = BASE - 0x1000;
const LEN: u32 = 0x220000;
const RAM: u32 = 0x200000;

fn guest() -> Guest {
    let mut g = Guest::new();
    g.map(0x0040_0000, 0x100000, 0x100000, Permissions::RW)
        .unwrap();
    g.map(START, LEN, RAM, Permissions::RW).unwrap();
    set_base(&mut g, BASE);
    g
}

fn set_base(g: &mut Guest, base: u32) {
    g.write(GLOBALS, base.to_le_bytes()).unwrap();
    if base != 0 {
        g.write(base - HEADER, HEAP_SIZE.to_le_bytes()).unwrap();
    }
}

fn compare(store: &mut PhysicsStore, g: &mut Guest, copied: usize) {
    assert_eq!(store.import(g), copied);
    let full = Heap::import(store.limit, |at, buf| GuestMemory::read(g, at, buf).ok()).unwrap();
    assert_eq!(store.encode(), full.encode());
}

#[test]
fn physics_only_copies_touched_pages_including_aliased_header_and_partial_tail() {
    let mut g = guest();
    const ALIAS: u32 = 0x0100_0000;
    g.map(ALIAS, LEN, RAM, Permissions::RW).unwrap();
    let mut store = PhysicsStore::new(Heap::default());
    compare(&mut store, &mut g, TOTAL);
    g.write(GLOBALS + 4, [42]).unwrap();
    compare(&mut store, &mut g, 0);
    g.write(ALIAS + 0xffc, [8]).unwrap();
    g.write(BASE + 0x1fff, [1, 2, 3]).unwrap();
    g.write(BASE + HEAP_SIZE - 1, [7]).unwrap();
    compare(&mut store, &mut g, 8 + 8192 + (HEAP_SIZE as usize % 4096));
    compare(&mut store, &mut g, 0);
}

#[test]
fn physics_reads_all_after_restore_relocation_release_and_remapping() {
    let mut g = guest();
    let mut store = PhysicsStore::new(Heap::default());
    compare(&mut store, &mut g, TOTAL);
    let saved = store.decode(Heap::VERSION, &store.encode()).unwrap();
    g.write(BASE + 0x1234, [11]).unwrap();
    compare(&mut store, &mut g, 4096);
    store.install(saved);
    compare(&mut store, &mut g, TOTAL);
    set_base(&mut g, BASE + 0x110000);
    compare(&mut store, &mut g, TOTAL);
    g.write(BASE + 0x40, [21]).unwrap();
    compare(&mut store, &mut g, 0);
    assert_eq!(
        store.writes.pages_written(),
        0,
        "the previous allocation is no longer watched"
    );
    set_base(&mut g, 0);
    compare(&mut store, &mut g, 0);
    set_base(&mut g, BASE);
    compare(&mut store, &mut g, TOTAL);
    g.unmap(START, LEN).unwrap();
    g.map(START, LEN, RAM + LEN, Permissions::RW).unwrap();
    set_base(&mut g, BASE);
    compare(&mut store, &mut g, TOTAL);
}

/// A size word neither retail's nor the limit's is refused by name (a gap,
/// no panic): the store keeps its last heap, and the next good header is
/// read whole.
#[test]
fn physics_revalidates_the_size_word_on_dirty_pages() {
    let mut g = guest();
    let mut store = PhysicsStore::new(Heap::default());
    compare(&mut store, &mut g, TOTAL);
    let kept = store.heap.clone();
    g.write(BASE - HEADER, [0; 4]).unwrap();
    assert_eq!(store.import(&mut g), 0);
    assert_eq!(store.heap, kept);
    set_base(&mut g, BASE);
    compare(&mut store, &mut g, TOTAL);
}

#[test]
fn unwatched_reads_invalidate_even_a_matching_base() {
    use guest_layout::memory::FlatMemory;

    let mut g = guest();
    let mut store = PhysicsStore::new(Heap::default());
    compare(&mut store, &mut g, TOTAL);
    let mut flat = FlatMemory::new(0x0040_0000, 0x0060_0000);
    flat.set_u32(GLOBALS, BASE).unwrap();
    flat.set_u32(BASE - HEADER, HEAP_SIZE).unwrap();
    flat.write(BASE, &[99]).unwrap();
    assert_eq!(store.import(&mut flat), TOTAL);
    assert_eq!(store.heap.bytes[HEADER as usize], 99);
    compare(&mut store, &mut g, TOTAL);
    compare(&mut store, &mut g, 0);
}

#[test]
fn disabling_the_heap_watch_copies_every_byte_and_breaks_the_read_chain() {
    let mut g = guest();
    let mut store = PhysicsStore::new(Heap::default());
    compare(&mut store, &mut g, TOTAL);
    compare(&mut store, &mut g, 0);
    g.write(BASE + 17, [42]).unwrap();
    assert_eq!(store.import_with_watch(&mut g, false), TOTAL);
    assert_eq!(store.heap.bytes[HEADER as usize + 17], 42);
    assert_eq!(store.import_with_watch(&mut g, false), TOTAL);
    compare(&mut store, &mut g, TOTAL);
    compare(&mut store, &mut g, 0);
}

/// A heap reserved under a raised limit is taken at its size: imported
/// whole, refreshed page by page, saved and restored. Under retail's
/// limit the same heap is refused and the store keeps its last one.
#[test]
fn a_raised_heap_imports_and_round_trips_at_the_limits_size() {
    let raised = ClassPages::new(0x80);
    let size = raised.heap_bytes();
    let total = (HEADER + size) as usize;
    let mut g = guest();
    g.write(BASE - HEADER, size.to_le_bytes()).unwrap();
    g.write(BASE + size - 1, [0x5a]).unwrap();
    let mut store = PhysicsStore::with_limit(Heap::default(), raised);
    compare(&mut store, &mut g, total);
    assert_eq!(store.heap.bytes.len(), total);
    assert_eq!(*store.heap.bytes.last().unwrap(), 0x5a);
    let raised_body = store.encode();
    compare(&mut store, &mut g, 0);
    g.write(BASE + HEAP_SIZE + 0x10, [3]).unwrap();
    compare(&mut store, &mut g, 4096);
    let saved = store.decode(Heap::VERSION, &store.encode()).unwrap();
    let before = store.heap.clone();
    g.write(BASE + 0x40, [4]).unwrap();
    compare(&mut store, &mut g, 4096);
    store.install(saved);
    assert_eq!(store.heap, before);
    compare(&mut store, &mut g, total);
    // Retail's heap still imports under the raised limit.
    set_base(&mut g, BASE);
    compare(&mut store, &mut g, TOTAL);
    // Under retail's limit the raised heap is refused, not a panic.
    g.write(BASE - HEADER, size.to_le_bytes()).unwrap();
    let mut retail = PhysicsStore::with_limit(Heap::default(), ClassPages::RETAIL);
    assert_eq!(retail.import(&mut g), 0);
    assert_eq!(retail.heap, Heap::default());
    assert!(retail.decode(Heap::VERSION, &raised_body).is_err(), "a raised save under retail's limit");
    assert!(retail.decode(Heap::VERSION, &store.encode()).is_ok(), "retail's own heap still decodes");
}

/// A heap whose pages fault is refused by name (a gap, no panic): the
/// store keeps its last heap, and the heap mapped again is read whole.
#[test]
fn an_unreadable_heap_keeps_the_last_good_one() {
    let mut g = guest();
    let mut store = PhysicsStore::new(Heap::default());
    g.write(BASE + 0x40, [5]).unwrap();
    compare(&mut store, &mut g, TOTAL);
    let kept = store.heap.clone();
    // The block gone, its base still set.
    g.unmap(START, LEN).unwrap();
    assert_eq!(store.import(&mut g), 0);
    assert_eq!(store.heap, kept);
    assert_eq!(store.import_with_watch(&mut g, false), 0, "unwatched too");
    assert_eq!(store.heap, kept);
    // Back, with new bytes: one whole read.
    g.map(START, LEN, RAM + LEN, Permissions::RW).unwrap();
    set_base(&mut g, BASE);
    g.write(BASE + 0x40, [6]).unwrap();
    compare(&mut store, &mut g, TOTAL);
    assert_eq!(store.heap.bytes[HEADER as usize + 0x40], 6);
}
