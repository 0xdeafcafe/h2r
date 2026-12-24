use super::*;
use crate::pool;
use guest_layout::FlatRam;

/// The pool header, the region and the owner words, as in `pool/tests.rs`.
const P: u32 = 0x004f_0000;
const R: u32 = 0x0050_0000;
const SIZE: u32 = 0x1000;
const OWNERS: u32 = 0x0042_0000;

fn put(ram: &mut FlatRam, at: u32, v: u32) {
    wr(ram, at, v).unwrap();
}

fn word(ram: &FlatRam, at: u32) -> u32 {
    rd(ram, at).unwrap()
}

/// A pool over `[R, R + SIZE)`, named by the global.
fn guest(gaps: bool, fixed: bool, stamped: bool) -> FlatRam {
    let mut ram = FlatRam::new(0x0041_0000, 0x0020_0000);
    put(&mut ram, HEAP, P);
    put(&mut ram, P + field::BASE, R);
    put(&mut ram, P + field::SIZE, SIZE);
    put(&mut ram, P + field::FREE, SIZE);
    for (off, on) in [(field::FIXED, fixed), (field::FILL_GAPS, gaps), (field::STAMPED, stamped)] {
        ram.write_bytes(P + off, &[u8::from(on)]).unwrap();
    }
    ram
}

/// `bc300`'s cut of one block out of the guest's list.
fn cut(ram: &mut FlatRam, body: u32) {
    let block = body - 0x10;
    let free = word(ram, P + field::FREE) + word(ram, block);
    put(ram, P + field::FREE, free);
    let (below, above) = (word(ram, block + 0x0c), word(ram, block + 8));
    put(ram, if below != 0 { below + 8 } else { P + field::LOWEST }, above);
    put(ram, if above != 0 { above + 0x0c } else { P + field::HIGHEST }, below);
}

fn imported(ram: &FlatRam) -> BlockPool {
    BlockPool::import(ram).unwrap()
}

/// Every allocation, free and compaction, in the guest form and on the
/// store, leaves the same pool: the header's counts, each block's size,
/// owner and links, and the moved bodies' owners.
#[test]
fn the_store_allocator_follows_the_guest_form() {
    for gaps in [false, true] {
        let mut ram = guest(gaps, false, false);
        let mut store = imported(&ram);
        // (owner word, body address) of each live body.
        let mut live: Vec<(u32, u32)> = Vec::new();
        let mut next_owner = 0u32;
        for step in 0..60u32 {
            match step % 5 {
                0..=2 => {
                    let (owner, size) = (OWNERS + 4 * next_owner, 0x20 + (step * 0x10) % 0x90);
                    next_owner += 1;
                    let ok = pool::alloc(&mut ram, P, owner, size, 0).unwrap();
                    let body = store.alloc(owner, size);
                    assert_eq!(body.is_some(), ok, "step {step}");
                    if let Some(body) = body {
                        assert_eq!(word(&ram, owner), body, "step {step}");
                        live.push((owner, body));
                    }
                }
                3 if !live.is_empty() => {
                    let (_, body) = live.remove((step as usize / 2) % live.len());
                    cut(&mut ram, body);
                    store.free_body(body).unwrap();
                }
                4 => {
                    pool::compact(&mut ram, P).unwrap();
                    for m in store.compact() {
                        live.iter_mut().find(|l| l.0 == m.owner).expect("a moved body is live").1 = m.body;
                    }
                    for (owner, body) in &live {
                        assert_eq!(word(&ram, *owner), *body, "step {step}");
                    }
                }
                _ => {}
            }
            assert_eq!(imported(&ram), store, "gaps {gaps}, step {step}");
        }
    }
}

#[test]
fn a_fixed_pool_keeps_no_owner_and_does_not_compact() {
    let ram = guest(false, true, false);
    let mut store = imported(&ram);
    let body = store.alloc(OWNERS, 0x20).unwrap();
    assert_eq!(body, R + 0x10);
    assert_eq!(store.block(R).unwrap().owner, 0);
    store.free_body(body).unwrap();
    store.alloc(OWNERS, 0x20).unwrap();
    store.alloc(OWNERS + 4, 0x20).unwrap();
    assert!(store.compact().is_empty());
}

#[test]
fn freeing_a_body_that_is_no_block_is_named() {
    let mut store = imported(&guest(false, false, false));
    assert_eq!(store.free_body(R + 0x10), Err(R + 0x10));
}

/// The scatter of a pool reproduces it in a fresh guest, and the dirty
/// scatter writes only what changed.
#[test]
fn the_scatter_writes_the_pool_the_guest_would_hold() {
    let mut ram = guest(true, false, false);
    let mut store = imported(&ram);
    let a = store.alloc(OWNERS, 0x30).unwrap();
    store.alloc(OWNERS + 4, 0x30).unwrap();
    store.alloc(OWNERS + 8, 0x30).unwrap();
    store.free_body(a).unwrap();
    store.scatter(&mut ram).unwrap();
    assert_eq!(imported(&ram), store);
    store.clear_dirty();
    assert!(!store.is_dirty());
    let c = store.alloc(OWNERS + 12, 0x20).unwrap();
    assert!(store.is_dirty());
    // Only the new block, its neighbours and the header are written: a
    // block elsewhere that the guest changed is left alone.
    let far = store.highest();
    put(&mut ram, far + 4, 0xdead);
    store.scatter_dirty(&mut ram).unwrap();
    store.clear_dirty();
    assert_eq!(c, R + 0x10);
    assert_eq!(word(&ram, far + 4), 0xdead);
    assert_eq!(word(&ram, R), 0x30);
}

/// A pool marked dirty whole scatters the blocks it holds by then, those
/// placed since included and those freed since left alone.
#[test]
fn marking_all_dirty_scatters_the_blocks_as_they_stand() {
    let mut ram = guest(false, false, false);
    let mut store = imported(&ram);
    store.alloc(OWNERS, 0x30).unwrap();
    let middle = store.alloc(OWNERS + 4, 0x30).unwrap();
    store.alloc(OWNERS + 8, 0x30).unwrap();
    store.mark_all_dirty();
    store.alloc(OWNERS + 12, 0x20).unwrap();
    store.free_body(middle).unwrap();
    assert!(store.is_dirty());
    let freed = middle - BLOCK_HEADER;
    put(&mut ram, freed, 0xdead);
    store.scatter_dirty(&mut ram).unwrap();
    assert_eq!(imported(&ram), store);
    assert_eq!(word(&ram, freed), 0xdead);
    store.clear_dirty();
    assert!(!store.is_dirty());
    // Clean again: nothing is written over what the guest changed.
    put(&mut ram, R, 0xbeef);
    store.scatter_dirty(&mut ram).unwrap();
    assert_eq!(word(&ram, R), 0xbeef);
}

#[test]
fn the_pool_reads_as_the_guest_holds_it() {
    let mut ram = guest(false, false, false);
    let mut store = imported(&ram);
    store.alloc(OWNERS, 0x20).unwrap();
    store.alloc(OWNERS + 4, 0x20).unwrap();
    store.scatter(&mut ram).unwrap();
    for (at, len) in [(P + 0x28, 0x18usize), (P + 0x3c, 4), (R, 0x10), (R + 0x30, 0x10), (R + 4, 4)] {
        let (mut mine, mut theirs) = (vec![0u8; len], vec![0u8; len]);
        assert!(store.read(at, &mut mine), "{at:#x}");
        Mem::read_bytes(&ram, at, &mut theirs).unwrap();
        assert_eq!(mine, theirs, "{at:#x}");
    }
    assert!(!store.read(R + 0x100, &mut [0u8; 4]));
}

#[test]
fn a_saved_pool_decodes_to_itself() {
    let mut store = imported(&guest(true, false, false));
    store.alloc(OWNERS, 0x30).unwrap();
    store.alloc(OWNERS + 4, 0x50).unwrap();
    let mut w = Writer::new();
    store.encode(&mut w);
    let bytes = w.finish();
    let back = BlockPool::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(back, store);
    assert!(back.is_dirty());
}

#[test]
fn streamed_heap_comparison_keeps_mismatches_distinct_from_corrupt_lists_and_faults() {
    let mut ram = guest(false, false, false);
    let mut store = imported(&ram);
    store.alloc(OWNERS, 0x20).unwrap();
    store.alloc(OWNERS + 4, 0x20).unwrap();
    store.scatter(&mut ram).unwrap();
    assert_eq!(store.matches_import(&ram), Ok(true));

    // Same list and same owner count, but a different owner. A bad link
    // later in that list still has to report the original import error.
    let first = store.lowest();
    let last = store.highest();
    put(&mut ram, first + 4, OWNERS + 8);
    assert_eq!(store.matches_import(&ram), Ok(false));
    put(&mut ram, last + 12, 0);
    assert_eq!(store.matches_import(&ram).unwrap_err(), BlockPool::import(&ram).unwrap_err());
    put(&mut ram, last + 12, first);
    put(&mut ram, last + 8, 0x0080_0000);
    let fault = store.matches_import(&ram).unwrap_err();
    assert!(matches!(fault, HeapError::Fault(_)));
    assert_eq!(fault, BlockPool::import(&ram).unwrap_err());
    put(&mut ram, HEAP, 0);
    assert_eq!(store.matches_import(&ram), Ok(false));
    assert_eq!(BlockPool::default().matches_import(&ram), Ok(true));
}

#[test]
fn no_global_is_no_pool_and_a_broken_list_is_named() {
    let ram = FlatRam::new(0x0041_0000, 0x0020_0000);
    assert!(!BlockPool::import(&ram).unwrap().is_loaded());
    let mut ram = guest(false, false, false);
    let mut store = imported(&ram);
    store.alloc(OWNERS, 0x20).unwrap();
    store.alloc(OWNERS + 4, 0x20).unwrap();
    store.scatter(&mut ram).unwrap();
    put(&mut ram, R + 0x30 + 0x0c, 0);
    assert!(matches!(BlockPool::import(&ram), Err(HeapError::Corrupt(_))));
}

#[test]
#[should_panic(expected = "stamped")]
fn a_stamped_pool_is_a_named_gap() {
    imported(&guest(false, false, true)).alloc(OWNERS, 0x20);
}

/// A pool read once and resynced after each guest allocation, free and
/// compaction equals a fresh import, with and without a vouch for the
/// block headers the guest left alone; a size change in place is taken.
#[test]
fn a_resync_in_place_equals_an_import() {
    struct Only(Vec<u32>);
    impl crate::Unwritten for Only {
        // Vouches for every block header but the ones listed.
        fn unwritten(&self, addr: u32, _len: u32) -> bool {
            !self.0.contains(&addr)
        }
    }
    let mut ram = guest(true, false, false);
    let mut held = imported(&ram);
    // The same pool read with the pages each step wrote listed.
    let mut listed = imported(&ram);
    let mut live: Vec<u32> = Vec::new();
    for step in 0..40u32 {
        let before = ram.clone();
        match step % 4 {
            0 | 1 => {
                let owner = OWNERS + 4 * step;
                if pool::alloc(&mut ram, P, owner, 0x20 + (step * 0x10) % 0x60, 0).unwrap() {
                    live.push(word(&ram, owner));
                }
            }
            2 if !live.is_empty() => cut(&mut ram, live.remove(step as usize % live.len())),
            3 => {
                pool::compact(&mut ram, P).unwrap();
                live = imported(&ram).blocks().map(|(at, _)| at + 0x10).collect();
            }
            _ => {}
        }
        assert_eq!(held.matches_import(&ram).unwrap(), held == imported(&ram), "before step {step}");
        held.resync(&ram, &crate::AnyWritten).unwrap();
        assert_eq!(held, imported(&ram), "step {step}");
        assert!(held.matches_import(&ram).unwrap(), "after step {step}");
        assert!(!held.is_dirty());
        let base = before.base();
        let mut pages: Vec<u32> = (before.bytes().iter().zip(ram.bytes()).enumerate())
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| (base + i as u32) >> 12)
            .collect();
        pages.dedup();
        listed.resync(&ram, &crate::ListedPages { span: (R, R + SIZE), pages }).unwrap();
        assert_eq!(listed, imported(&ram), "listed, step {step}");
    }
    // A block header off the listed pages is kept as held; on one, read.
    let at = listed.lowest();
    let size = word(&ram, at);
    put(&mut ram, at, size + 0x10);
    listed.resync(&ram, &crate::ListedPages { span: (R, R + SIZE), pages: Vec::new() }).unwrap();
    assert_eq!(listed.block(at).unwrap().size, size);
    listed.resync(&ram, &crate::ListedPages { span: (R, R + SIZE), pages: vec![at >> 12] }).unwrap();
    assert_eq!(listed.block(at).unwrap().size, size + 0x10);
    put(&mut ram, at, size);
    // An owner word the guest rewrote in place: read when not vouched for,
    // kept as held when vouched for (the vouch is the caller's promise).
    let at = held.lowest();
    assert_ne!(at, 0);
    put(&mut ram, at + 4, 0x1234);
    held.resync(&ram, &Only(Vec::new())).unwrap();
    assert_ne!(held.block(at).unwrap().owner, 0x1234);
    held.resync(&ram, &Only(vec![at])).unwrap();
    assert_eq!(held.block(at).unwrap().owner, 0x1234);
    assert_eq!(held, imported(&ram));
}

/// The header and block stores and the allocation-state compare through a
/// memory that allows plain spans against one that refuses them
/// (`guest_layout::testing::Logged`): the same bytes, the same answer, the
/// same fault (docs/hooking/guest-layout/guest-layout.md, "Span accesses").
#[test]
fn the_pool_scatters_and_compares_the_same_with_spans() {
    use guest_layout::testing::Logged;
    let mut ram = guest(true, false, false);
    for i in 0..3 {
        assert!(pool::alloc(&mut ram, P, OWNERS + 4 * i, 0x40, 0).unwrap());
    }
    let store = imported(&ram);
    let both = |m: &FlatRam| (Logged::new(m.clone(), true), Logged::new(m.clone(), false));
    let (mut plain, mut each) = both(&guest(false, true, true));
    store.scatter(&mut plain).unwrap();
    store.scatter(&mut each).unwrap();
    assert_eq!(plain.inner.bytes(), each.inner.bytes());
    // Header: two stores in place of eight; each block one in place of four.
    assert_eq!((plain.count(), each.count()), (2 + 3, 8 + 3 * 4));
    assert_eq!(imported(&plain.inner), store);
    let (plain, each) = both(&ram);
    assert_eq!(store.agrees_with(&plain), Ok(true));
    assert_eq!(store.agrees_with(&each), Ok(true));
    // A header cut inside its words: the words before the cut land, then
    // the same fault.
    let cut = |keep: u32| FlatRam::from_bytes(ram.base(), ram.bytes()[..(P + keep - ram.base()) as usize].to_vec());
    let (mut plain, mut each) = both(&cut(0x3a));
    let (fa, fb) = (store.scatter(&mut plain), store.scatter(&mut each));
    assert_eq!(fa, fb);
    assert_eq!(fa, Err(Fault { addr: P + field::HIGHEST, len: 4, write: true }));
    assert_eq!(plain.inner.bytes(), each.inner.bytes());
    assert_eq!(*plain.log.borrow(), *each.log.borrow());
    let (plain, each) = both(&cut(0x36));
    assert_eq!(store.agrees_with(&plain), store.agrees_with(&each));
    assert!(store.agrees_with(&each).is_err());
}

/// Listed pages over a pool of several pages: a block header on a listed
/// page is read, every other is kept as held, and with every page listed
/// the pool is the import.
#[test]
fn listed_pages_read_the_block_headers_on_them_alone() {
    const BIG: u32 = 0x4000;
    let mut ram = guest(true, false, false);
    put(&mut ram, P + field::SIZE, BIG);
    put(&mut ram, P + field::FREE, BIG);
    for i in 0..64u32 {
        if !pool::alloc(&mut ram, P, OWNERS + 4 * i, 0x1f0 + 0x10 * (i % 3), 0).unwrap() {
            break;
        }
    }
    let mut held = imported(&ram);
    let blocks: Vec<u32> = held.blocks().map(|(at, _)| at).collect();
    let pages: Vec<u32> = (R >> 12..(R + BIG) >> 12).collect();
    assert!(blocks.len() > 16 && pages.iter().all(|p| blocks.iter().any(|at| at >> 12 == *p)));
    // Every owner word rewritten in place; the links stay.
    for &at in &blocks {
        let owner = word(&ram, at + 4);
        put(&mut ram, at + 4, owner ^ 0x10);
    }
    let some = vec![pages[1], pages[3]];
    held.resync(&ram, &crate::ListedPages { span: (R, R + BIG), pages: some.clone() }).unwrap();
    for &at in &blocks {
        let read = some.contains(&(at >> 12));
        assert_eq!(held.block(at).unwrap().owner == word(&ram, at + 4), read, "block {at:#x}");
    }
    held.resync(&ram, &crate::ListedPages { span: (R, R + BIG), pages }).unwrap();
    assert_eq!(held, imported(&ram));
}
