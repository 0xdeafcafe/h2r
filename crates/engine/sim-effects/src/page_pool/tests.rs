//! The kernel on a fake guest: the constructor's bytes, allocation in
//! address order, the window picks, eviction, the bounds, the callbacks
//! (in Rust and as guest calls at retail's `ESP`), the renumber, the
//! release of every block and the resize. The lifted comparison is
//! `sim_bridge::sim_page_pool`'s.

use guest_layout::entry::{self, Cx, EntryFuture, GuestCall, Regs, Ret};
use guest_layout::testing::FakeGuest;

use super::*;

const POOL: u32 = 0x0010_0000;
const NAME: u32 = 0x0020_0000;
const STACK: u32 = 0x0030_0800;
const BLOCKS: u32 = 16;

/// A pool of `units` 64-byte units and [`BLOCKS`] blocks, made by
/// [`create`], with the given callbacks.
fn guest(units: u32, released: u32, locked: u32) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x2000, 0x2800);
    g.put(NAME, b"test pool\0");
    g.put_u32(ARRAY_HEAP, 0x1234);
    g.map(POOL, record_bytes(BLOCKS));
    let c = Create { name: NAME, units, shift: 6, blocks: BLOCKS, released, locked, context: 0, heap: 0x99 };
    create(&mut g, POOL, &c).unwrap();
    g
}

#[derive(Clone, Copy)]
enum Op {
    Allocate { bytes: u32, priority: u32 },
    Release(u32),
    ReleaseAll,
    Resize(u32),
}

/// Runs `op` as an entry at [`STACK`]; each guest call answers `answer`.
fn drive(g: FakeGuest, natives: &'static [(u32, Native)], op: Op, answer: u32) -> (u32, FakeGuest, Vec<GuestCall>) {
    let f = move |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            let eax = match op {
                Op::Allocate { bytes, priority } => allocate(&cx, natives, POOL, bytes, priority, 0).await?,
                Op::Release(h) => release(&cx, natives, POOL, h, 0).await?,
                Op::ReleaseAll => release_all(&cx, natives, POOL, 0).await?,
                Op::Resize(units) => resize(&cx, natives, POOL, units, 0).await?,
            };
            Ok(Ret::new(eax, 0))
        })
    };
    let regs = Regs { esp: STACK, ..Regs::default() };
    let run = entry::testing::run(&f, g, regs, |_, _| Regs { eax: answer, ..Regs::default() });
    (run.result.expect("returns").eax, run.guest, run.calls)
}

/// `units` whole units at `priority`, with no guest call.
fn alloc(g: FakeGuest, units: u32, priority: u32) -> (u32, FakeGuest) {
    let (h, g, calls) = drive(g, &[], Op::Allocate { bytes: units << 6, priority }, 0);
    assert!(calls.is_empty(), "{calls:?}");
    (h, g)
}

fn word(g: &FakeGuest, at: u32) -> u32 {
    g.u32(at).unwrap()
}

/// A block's `(start, units, next, prev, stamp)`.
fn blk(g: &FakeGuest, handle: u32) -> (u32, u32, u32, u32, u32) {
    let rec = PagePool::at(POOL).block_at(g, handle).unwrap();
    (word(g, rec + 8), word(g, rec + 4), word(g, rec + 0xc), word(g, rec + 0x10), word(g, rec + 0x14))
}

fn first_last(g: &FakeGuest) -> (u32, u32) {
    (word(g, POOL + layout::FIRST), word(g, POOL + layout::LAST))
}

#[test]
fn the_constructor_writes_retails_record() {
    let g = guest(0x500, 0x43820, 0x43850);
    assert_eq!(g.bytes(POOL, 10).unwrap(), b"test pool\0");
    assert_eq!(word(&g, POOL + layout::RELEASED), 0x43820);
    assert_eq!(word(&g, POOL + layout::LOCKED), 0x43850);
    assert_eq!(word(&g, POOL + layout::POLICY), 0);
    assert_eq!((word(&g, POOL + layout::UNITS), word(&g, POOL + layout::SHIFT)), (0x500, 6));
    assert_eq!(word(&g, POOL + layout::STAMP), 1);
    assert_eq!(first_last(&g), (NONE, NONE));
    for k in 0..8 {
        assert_eq!(word(&g, POOL + layout::BOUNDS + 4 * k), STAMP_MAX);
    }
    let array = POOL + layout::ARRAY;
    assert_eq!(word(&g, POOL + layout::BLOCKS), array);
    assert_eq!(word(&g, POOL + layout::SIGNATURE), SIGNATURE);
    assert_eq!(word(&g, POOL + layout::HEAP), 0x99);
    assert_eq!((word(&g, array + 0x20), word(&g, array + 0x24)), (BLOCKS, 0x18));
    assert_eq!(g.u8(array + 0x29).unwrap(), 1, "valid");
    assert_eq!(word(&g, array + 0x30), 0x1234, "the array's heap");
    assert_eq!(word(&g, array + 0x44), array + 0x4c);
    assert_eq!(word(&g, array + 0x48), array + 0x4c + BLOCKS * 0x18);
    assert_eq!(record_bytes(0x400), 0x613c);
}

#[test]
fn allocations_go_in_address_order_rounded_to_units() {
    let g = guest(16, 0, 0);
    let (a, g) = alloc(g, 2, 0);
    let (b, g, _) = drive(g, &[], Op::Allocate { bytes: 2 * 64 + 1, priority: 0 }, 0);
    let (c, g) = alloc(g, 1, 0);
    assert_eq!([a & 0xffff, b & 0xffff, c & 0xffff], [0, 1, 2]);
    assert_eq!(blk(&g, a), (0, 2, b, NONE, 1));
    assert_eq!(blk(&g, b), (2, 3, c, a, 1), "a byte past two units takes three");
    assert_eq!(blk(&g, c), (5, 1, NONE, b, 1));
    assert_eq!(first_last(&g), (a, c));
}

#[test]
fn a_released_block_leaves_a_gap_the_next_request_fills() {
    let g = guest(16, 0, 0);
    let (a, g) = alloc(g, 2, 0);
    let (b, g) = alloc(g, 3, 0);
    let (c, g) = alloc(g, 1, 0);
    let (live, g, _) = drive(g, &[], Op::Release(b), 0);
    assert_eq!(live, 2, "the live count");
    assert_eq!(blk(&g, a).2, c);
    assert_eq!(blk(&g, c).3, a);
    // Blocks at the present stamp are locked to priority 0: the gap is
    // the only window that fits before the free tail, and the first.
    let (d, g) = alloc(g, 2, 0);
    assert_eq!(d & 0xffff, 1, "the freed slot");
    assert_ne!(d, b, "a new salt");
    assert_eq!(blk(&g, d), (2, 2, c, a, 1));
    assert_eq!(blk(&g, a).2, d);
    assert_eq!(blk(&g, c).3, d);
}

#[test]
fn a_full_pool_evicts_the_window_over_old_blocks() {
    let g = guest(8, 0, 0);
    let (a, g) = alloc(g, 4, 0);
    let (b, mut g) = alloc(g, 4, 0);
    next_stamp(&mut g, POOL).unwrap();
    next_stamp(&mut g, POOL).unwrap();
    assert_eq!(word(&g, POOL + layout::STAMP), 3);
    let (n, g) = alloc(g, 4, 0);
    // Both windows fit with the same age and length: the first stays.
    assert_eq!(n & 0xffff, a & 0xffff, "the evicted block's slot");
    assert_eq!(blk(&g, n), (0, 4, b, NONE, 3));
    assert_eq!(first_last(&g), (n, b));
    assert_eq!(blk(&g, b).3, n);
}

#[test]
fn a_failed_request_lowers_its_bound_and_the_next_fails_at_once() {
    let g = guest(4, 0, 0);
    let (_, g) = alloc(g, 4, 0);
    let (h, g) = alloc(g, 3, 2);
    assert_eq!(h, NONE, "every block is at the present stamp");
    assert_eq!(word(&g, POOL + layout::BOUNDS + 8), 3);
    assert_eq!(word(&g, POOL + layout::BOUNDS + 4), STAMP_MAX);
    let mut later = g.clone();
    later.put_u32(POOL + layout::STAMP, 50);
    // A request as large fails at once whatever the pool holds now.
    let (h, _) = alloc(later.clone(), 3, 2);
    assert_eq!(h, NONE);
    // Priority 9 clamps to 8, whose bound is the word after the eight:
    // the block array's pointer, which no request reaches. The old block
    // is evicted.
    let (h, g) = alloc(later, 3, 9);
    assert_eq!(h & 0xffff, 0);
    assert_eq!(word(&g, POOL + layout::BLOCKS), POOL + layout::ARRAY);
}

fn locked_all(_: &mut dyn GuestMemory, _: u32) -> R<u32> {
    Ok(1)
}

const LOCKED_TEST: u32 = 0x0004_3850;

#[test]
fn the_locked_test_answered_in_rust_keeps_old_blocks() {
    static NATIVES: [(u32, Native); 1] = [(LOCKED_TEST, locked_all)];
    let g = guest(4, 0, LOCKED_TEST);
    let (_, mut g, _) = drive(g, &NATIVES, Op::Allocate { bytes: 4 << 6, priority: 0 }, 0);
    next_stamp(&mut g, POOL).unwrap();
    next_stamp(&mut g, POOL).unwrap();
    let (h, _, calls) = drive(g, &NATIVES, Op::Allocate { bytes: 64, priority: 0 }, 0);
    assert_eq!(h, NONE);
    assert!(calls.is_empty(), "the owner's Rust answered");
}

#[test]
fn a_guest_locked_test_is_called_at_retails_depth() {
    let g = guest(4, 0, 0x0005_0000);
    let (a, mut g, _) = drive(g, &[], Op::Allocate { bytes: 4 << 6, priority: 0 }, 1);
    next_stamp(&mut g, POOL).unwrap();
    next_stamp(&mut g, POOL).unwrap();
    let (h, _, calls) = drive(g, &[], Op::Allocate { bytes: 64, priority: 0 }, 1);
    assert_eq!(h, NONE, "the test said locked");
    assert_eq!(calls.len(), 1);
    let c = &calls[0];
    assert_eq!(c.target, 0x0005_0000);
    assert_eq!(c.args, [a]);
    assert_eq!((c.eax, c.edi, c.ebx), (Some(0x0005_0000), Some(a), Some(0)));
    assert_eq!(c.esp(STACK), STACK - 0x1054 - 16 - 8, "below the frame, the four saves, the argument and the return");
}

#[test]
fn the_released_callback_is_called_before_the_block_goes() {
    let g = guest(8, 0x0005_1000, 0);
    let (a, g, _) = drive(g, &[], Op::Allocate { bytes: 64, priority: 0 }, 0);
    let rec = PagePool::at(POOL).block_at(&g, a).unwrap();
    let (_, g, calls) = drive(g, &[], Op::Release(a), 0);
    assert_eq!(calls.len(), 1);
    let c = &calls[0];
    assert_eq!((c.target, c.args.as_slice()), (0x0005_1000, &[a][..]));
    assert_eq!((c.ebx, c.edi, c.esi), (Some(a), Some(POOL), Some(rec)));
    assert_eq!(c.esp(STACK), STACK - 0xc);
    assert_eq!(first_last(&g), (NONE, NONE));
    assert_eq!(g.u16(rec).unwrap(), 0, "the datum is free");
}

#[test]
fn every_block_is_released_in_index_order() {
    let g = guest(8, 0x0005_1000, 0);
    let (a, g) = alloc(g, 1, 0);
    let (b, g) = alloc(g, 1, 0);
    let (c, g) = alloc(g, 1, 0);
    static QUIET: [(u32, Native); 1] = [(0x0005_1000, quiet)];
    let (_, g, calls) = drive(g, &QUIET, Op::Release(b), 0);
    assert!(calls.is_empty(), "the owner's Rust answered");
    let (d, g) = alloc(g, 1, 0);
    assert_eq!(d & 0xffff, 1);
    assert_eq!(PagePool::at(POOL).live(&g).unwrap(), [a, d, c]);
    let (eax, g, calls) = drive(g, &[], Op::ReleaseAll, 0);
    let order: Vec<u32> = calls.iter().map(|c| c.args[0]).collect();
    assert_eq!(order, [a, d, c]);
    assert!(calls.iter().all(|c| c.esp(STACK) == STACK - 0x20), "0x13d830 at 0x14 below, its callback 0xc below that");
    assert_eq!(eax, 3, "the walk stops at the slot after the last, past the emptied high water");
    assert_eq!(first_last(&g), (NONE, NONE));
    assert!(PagePool::at(POOL).live(&g).unwrap().is_empty());
}

fn quiet(_: &mut dyn GuestMemory, _: u32) -> R<u32> {
    Ok(0)
}

#[test]
fn the_renumber_keeps_recent_distances() {
    let mut g = guest(8, 0, 0);
    g.put_u32(POOL + layout::STAMP, STAMP_MAX - 4);
    let (a, g) = alloc(g, 1, 0);
    let (b, mut g) = alloc(g, 1, 0);
    let rec = PagePool::at(POOL).block_at(&g, b).unwrap();
    g.put_u32(rec + block::STAMP, 5);
    let eax = renumber(&mut g, POOL).unwrap();
    assert_eq!(word(&g, POOL + layout::STAMP), STAMP_AFTER_RENUMBER);
    assert_eq!(blk(&g, a).4, 0x100 - 4);
    assert_eq!(blk(&g, b).4, 0, "far from the ceiling");
    assert_eq!(eax, 2, "the high water");
}

#[test]
fn the_stamp_step_renumbers_at_the_ceiling() {
    let mut g = guest(8, 0, 0);
    g.put_u32(POOL + layout::BOUNDS, 3);
    next_stamp(&mut g, POOL).unwrap();
    assert_eq!(word(&g, POOL + layout::STAMP), 2);
    assert_eq!(word(&g, POOL + layout::BOUNDS), STAMP_MAX);
    g.put_u32(POOL + layout::STAMP, STAMP_MAX);
    next_stamp(&mut g, POOL).unwrap();
    assert_eq!(word(&g, POOL + layout::STAMP), STAMP_AFTER_RENUMBER);
}

#[test]
fn the_policies_pick_as_retail_compares() {
    let w = |age, length| Window { prev: NONE, age, start: 0, length };
    assert!(better(Policy::Youngest, 10, &w(1, 9), &w(2, 3)));
    assert!(better(Policy::Youngest, 10, &w(2, 2), &w(2, 3)));
    assert!(!better(Policy::Youngest, 10, &w(2, 3), &w(2, 3)));
    // Banded: 400 and 100 stamps ago cap at 300 and 100; 300 > 100 + 150.
    assert!(better(Policy::Banded, 500, &w(100, 9), &w(400, 3)));
    assert!(!better(Policy::Banded, 500, &w(400, 3), &w(100, 9)));
    assert!(better(Policy::Banded, 500, &w(450, 2), &w(400, 3)), "within the band, the shorter");
    // Weighted: 3 * (10 - 1) > 4 * (10 - 5).
    assert!(better(Policy::Weighted, 10, &w(1, 4), &w(5, 3)));
    assert!(!better(Policy::Weighted, 10, &w(5, 3), &w(1, 4)));
    assert_eq!(Policy::from_word(7), Policy::Weighted);
}

#[test]
fn a_resize_releases_the_blocks_past_the_new_end() {
    let g = guest(8, 0x0005_1000, 0);
    let (a, g) = alloc(g, 2, 0);
    let (b, g) = alloc(g, 3, 0);
    let (c, g) = alloc(g, 2, 0);
    // a ends at 2, b at 5, c at 7: down to 5 units, only c goes.
    let (eax, g, calls) = drive(g, &[], Op::Resize(5), 0);
    assert_eq!(calls.iter().map(|c| c.args[0]).collect::<Vec<_>>(), [c]);
    assert_eq!(calls[0].esp(STACK), STACK - 0x20, "0x13d830 at 0x14 below, its callback 0xc below that");
    assert_eq!(eax, 3, "the walk stops at the old high water");
    assert_eq!(word(&g, POOL + layout::UNITS), 5);
    assert_eq!(PagePool::at(POOL).live(&g).unwrap(), [a, b]);
    assert_eq!(first_last(&g), (a, b));
    // Down to 1: a and b go, in index order, and the high water falls to
    // 0 with b, so the walk stops at slot 2.
    let (eax, g, calls) = drive(g, &[], Op::Resize(1), 0);
    assert_eq!(calls.iter().map(|c| c.args[0]).collect::<Vec<_>>(), [a, b]);
    assert_eq!(eax, 2);
    assert_eq!(first_last(&g), (NONE, NONE));
    // Growing releases nothing.
    let (eax, g, calls) = drive(g, &[], Op::Resize(16), 0);
    assert!(calls.is_empty());
    assert_eq!((eax, word(&g, POOL + layout::UNITS)), (0, 16), "an empty array: the walk stops at slot 0, the high water");
}
