//! The typed `0x1cec30` and `0x146b30` against the lifted ones on one
//! memory (`crate::lifted_diff`; needs `H2_XBE`, else each differential
//! passes without running), at retail's sizes. For `0x1cec30` the
//! allocator is a stub, `0x16b5f0` runs lifted on one side and as
//! `DatumArray::initialize_contiguous` on the other, and the block's bytes
//! and the global must match; the block starts full of junk, so a byte
//! either side writes and the other does not shows. For `0x146b30`
//! `VirtualAlloc` and `GetLastError` are stubs, and the base and the
//! header words must match.
//!
//! Sizes over retail's, which no lifted body makes, run on the typed side
//! alone.

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, Writes, check, put};
use guest_layout::datum::{SIGNATURE, flags, layout};
use guest_layout::entry::{Regs, testing};
use guest_layout::testing::FakeGuest;

const JUNK: u32 = 0xdead_beef;
/// The allocator object and its vtable.
const OBJECT: u32 = 0x0068_0000;
const VTABLE: u32 = 0x0068_0010;
/// Where the stub allocator puts the block.
const BLOCK: u32 = 0x0060_0000;
/// The name as the image holds it, to its NUL's dword (`strncpy` reads by
/// dwords).
const NAME: &[u8] = b"havok components\0\0\0\0";

fn junk(w: &mut Writes, at: u32, len: u32) {
    w.push((at, (0..len).map(|i| (i.wrapping_mul(7).wrapping_add(5)) as u8).collect()));
}

/// The allocator, the name, junk over `len` bytes at `block` and in the
/// global.
fn world(block: u32, len: u32) -> Writes {
    let mut w = Writes::new();
    put(&mut w, pc::ALLOCATOR, OBJECT);
    put(&mut w, OBJECT, VTABLE);
    put(&mut w, VTABLE, pc::ALLOCATE);
    w.push((pc::NAME, NAME.to_vec()));
    junk(&mut w, block, len);
    put(&mut w, pc::ARRAY, JUNK);
    w
}

fn regs() -> Regs {
    Regs { eax: JUNK, ecx: JUNK, edx: JUNK, ebx: JUNK, esi: JUNK, edi: JUNK, ebp: JUNK, ..Default::default() }
}

fn retail(cx: Cx) -> EntryFuture {
    Box::pin(components_entry(cx, PhysicsLimits::RETAIL))
}

fn case(name: &str, answer: u32) {
    let len = pc::bytes(PhysicsLimits::RETAIL.components);
    let w = world(BLOCK, len);
    let stubs = [Stub::new(pc::ALLOCATE, 1, 4, answer)];
    let watch = [(BLOCK, len), (pc::ARRAY, 4)];
    let case = Case {
        point: points::PHYSICS_COMPONENTS_INITIALIZE.base,
        writes: &w,
        regs: regs(),
        stack: &[],
        stubs: &stubs,
        watch: &watch,
    };
    check(name, &case, &retail);
}

#[test]
fn the_component_setup_makes_what_the_lifted_one_makes() {
    case("1cec30 retail", BLOCK);
}

/// No block: no layout, and the global is 0.
#[test]
fn an_allocation_of_0_leaves_the_global_0_as_the_lifted_one_does() {
    case("1cec30 null allocation", 0);
}

/// Runs the typed entry at `limits` over a block at `block`; the run and
/// the bytes the allocator was asked for.
fn run_typed(limits: PhysicsLimits, block: u32) -> (testing::Run, Vec<u32>) {
    run_answered(limits, block, &[block])
}

/// [`run_typed`] with the allocator answering each call from `answers` in
/// turn (the last repeats); the block mapped at `block`.
fn run_answered(limits: PhysicsLimits, block: u32, answers: &[u32]) -> (testing::Run, Vec<u32>) {
    let len = pc::bytes(limits.components);
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for (at, bytes) in world(block, len) {
        g.put(at, &bytes);
    }
    let entry = move |cx: Cx| -> EntryFuture { Box::pin(components_entry(cx, limits)) };
    let mut asked = Vec::new();
    let run = testing::run(&entry, g, Regs { esp: STACK, ..regs() }, |c, _| {
        assert_eq!(c.target, pc::ALLOCATE);
        assert_eq!(c.ecx, Some(OBJECT));
        asked.extend_from_slice(&c.args);
        let eax = answers[(asked.len() - 1).min(answers.len() - 1)];
        Regs { eax, ..Default::default() }
    });
    (run, asked)
}

/// The typed side alone, at 2048 components: the allocator is asked for
/// the larger block, and the header holds the count, the element size,
/// the 16-byte aligned data and the bitmap after 2048 elements.
#[test]
fn a_raised_count_asks_for_its_bytes_and_lays_out_2048() {
    // Off a 16-byte boundary, so the data's alignment shows.
    const AT: u32 = 0x0060_0008;
    let limits = PhysicsLimits::scaled(0x800);
    let (run, asked) = run_typed(limits, AT);
    assert_eq!(asked, [pc::bytes(0x800)]);
    assert_eq!(asked[0], 0x5015b);
    assert_eq!(run.result.clone().unwrap().eax, 0);
    let m = &run.guest;
    assert_eq!(m.u32(pc::ARRAY).unwrap(), AT);
    assert_eq!(m.u32(AT + layout::MAXIMUM_COUNT).unwrap(), 0x800);
    assert_eq!(m.u32(AT + layout::ELEMENT_SIZE).unwrap(), pc::SIZE);
    assert_eq!(m.u32(AT + layout::SIGNATURE).unwrap(), SIGNATURE);
    assert_eq!(m.u32(AT + layout::ALLOCATOR).unwrap(), OBJECT);
    assert_eq!(m.u8(AT + layout::ALIGNMENT_BITS).unwrap(), pc::ALIGNMENT_BITS);
    let data = m.u32(AT + layout::DATA).unwrap();
    assert_eq!(data, 0x0060_0060, "header end rounded up to 16");
    let bitmap = m.u32(AT + layout::BITMAP).unwrap();
    assert_eq!(bitmap, data + 0x800 * pc::SIZE);
    assert!(bitmap + 0x100 <= AT + asked[0], "the bitmap ends inside the block");
    assert!((0..0x100).all(|i| m.u8(bitmap + i).unwrap() == 0), "the bitmap is clear");
    assert_ne!(m.u8(AT + layout::FLAGS).unwrap() & flags::CONTIGUOUS, 0);
    let mut name = [0u8; 16];
    for (i, b) in name.iter_mut().enumerate() {
        *b = m.u8(AT + i as u32).unwrap();
    }
    assert_eq!(&name, b"havok components");
}

/// At retail's count the typed side asks for retail's `0x1409b` bytes.
#[test]
fn retail_asks_for_retails_bytes() {
    let (run, asked) = run_typed(PhysicsLimits::RETAIL, BLOCK);
    assert_eq!(asked, [0x1409b]);
    assert_eq!(run.guest.u32(BLOCK + layout::MAXIMUM_COUNT).unwrap(), 0x200);
}

/// A count the array may not hold is refused: retail's count, a gap
/// logged once.
#[test]
fn a_count_past_a_handles_index_stays_retail() {
    assert_eq!(limits(PhysicsLimits::scaled(0x8000)), PhysicsLimits::RETAIL);
    assert_eq!(limits(PhysicsLimits::scaled(0)), PhysicsLimits::RETAIL);
    assert_eq!(limits(PhysicsLimits::scaled(0x800)), PhysicsLimits::scaled(0x800));
}

/// The game's own heap is the table's four times retail's, a limit the
/// heap may have; the component array stays retail's.
#[test]
fn the_game_runs_a_heap_four_times_retails() {
    let here = pool_sizes::Sizes::Here.of(pool_sizes::Pool::PhysicsPages);
    let asked = PHYSICS_LIMITS.with_heap_pages(here);
    assert_eq!(here, 4 * PhysicsLimits::RETAIL.heap_pages);
    assert_eq!(limits(asked), asked);
    assert_eq!(asked.components, PhysicsLimits::RETAIL.components);
    assert_eq!(pool_sizes::Sizes::Original.of(pool_sizes::Pool::PhysicsPages), PhysicsLimits::RETAIL.heap_pages);
}

// ---- the Havok heap's reservation 0x146b30 --------------------------------

/// Where the stub `VirtualAlloc` puts the heap: page-aligned, as it does.
const HEAP_BLOCK: u32 = 0x0060_0000;
/// `GetLastError`'s answer.
const LAST_ERROR: u32 = 0x57;

fn heap_retail(cx: Cx) -> EntryFuture {
    Box::pin(heap_entry(cx, ClassPages::RETAIL))
}

fn heap_case(name: &str, block: u32) {
    let mut w = Writes::new();
    put(&mut w, BASE_GLOBAL, JUNK);
    // The header words below the base, and either side of them.
    junk(&mut w, HEAP_BLOCK + 0xff0, 0x20);
    let stubs = [
        Stub::new(points::VIRTUAL_ALLOC.base, 4, 0x10, block),
        Stub::new(points::FREE_FAILED.base, 0, 0, LAST_ERROR),
    ];
    let watch = [(BASE_GLOBAL, 4), (HEAP_BLOCK + 0xff0, 0x20)];
    let case = Case {
        point: points::HAVOK_HEAP_RESERVE.base,
        writes: &w,
        regs: regs(),
        stack: &[],
        stubs: &stubs,
        watch: &watch,
    };
    check(name, &case, &heap_retail);
}

#[test]
fn the_heap_reservation_makes_what_the_lifted_one_makes() {
    heap_case("146b30 retail", HEAP_BLOCK);
}

/// No block: the base is 0 and `eax` is `GetLastError`'s.
#[test]
fn a_failed_heap_reservation_leaves_the_base_0_as_the_lifted_one_does() {
    heap_case("146b30 failed", 0);
}

/// Runs the heap entry at `pages`, `VirtualAlloc` answering each call
/// from `answers` in turn; the run and the sizes asked.
fn run_heap(pages: ClassPages, answers: &[u32]) -> (testing::Run, Vec<u32>) {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    g.put_u32(BASE_GLOBAL, JUNK);
    g.map(HEAP_BLOCK, 0x2000);
    let entry = move |cx: Cx| -> EntryFuture { Box::pin(heap_entry(cx, pages)) };
    let mut asked = Vec::new();
    let mut n = 0;
    let run = testing::run(&entry, g, Regs { esp: STACK, ..regs() }, |c, _| {
        if c.target == points::FREE_FAILED.base {
            return Regs { eax: LAST_ERROR, ..Default::default() };
        }
        assert_eq!(c.target, points::VIRTUAL_ALLOC.base);
        assert_eq!((c.args[0], c.args[2], c.args[3]), (0, 0x10_1000, 4));
        asked.push(c.args[1]);
        let eax = answers[n.min(answers.len() - 1)];
        n += 1;
        Regs { eax, ..Default::default() }
    });
    (run, asked)
}

#[test]
fn retail_reserves_0x106470_and_stores_0x105470() {
    let (run, asked) = run_heap(ClassPages::RETAIL, &[HEAP_BLOCK]);
    assert_eq!(asked, [0x10_6470]);
    assert_eq!(run.result.clone().unwrap().eax, HEAP_BLOCK);
    let base = HEAP_BLOCK + 0x1000;
    let m = &run.guest;
    assert_eq!(m.u32(BASE_GLOBAL).unwrap(), base);
    assert_eq!(m.u32(base - 8).unwrap(), 0x10_5470);
    assert_eq!(m.u32(base - 4).unwrap(), 0x1000);
}

/// A raised page limit reserves the grown heap and stores its size,
/// which `ClassPages::of_heap` reads back as the limit.
#[test]
fn a_raised_page_limit_reserves_the_grown_heap() {
    let pages = ClassPages::new(0xf0);
    let (run, asked) = run_heap(pages, &[HEAP_BLOCK]);
    assert_eq!(asked, [pages.reservation()]);
    let base = HEAP_BLOCK + 0x1000;
    let size = run.guest.u32(base - 8).unwrap();
    assert_eq!(size, pages.heap_bytes());
    assert_eq!(ClassPages::of_heap(size), Some(pages));
}

/// A raised reservation the guest refuses: once more at retail's size,
/// and the heap is retail's.
#[test]
fn a_refused_raised_reservation_falls_to_retails_heap() {
    let pages = ClassPages::new(0xf0);
    let (run, asked) = run_heap(pages, &[0, HEAP_BLOCK]);
    assert_eq!(asked, [pages.reservation(), 0x10_6470]);
    let base = HEAP_BLOCK + 0x1000;
    assert_eq!(run.guest.u32(BASE_GLOBAL).unwrap(), base);
    assert_eq!(run.guest.u32(base - 8).unwrap(), 0x10_5470);
    // Refused both times: no heap, GetLastError's eax.
    let (run, asked) = run_heap(pages, &[0]);
    assert_eq!(asked, [pages.reservation(), 0x10_6470]);
    assert_eq!(run.guest.u32(BASE_GLOBAL).unwrap(), 0);
    assert_eq!(run.result.clone().unwrap().eax, LAST_ERROR);
}

#[test]
fn a_page_limit_outside_the_bounds_stays_retail() {
    let r = PhysicsLimits::RETAIL;
    assert_eq!(limits(r.with_heap_pages(0x75)), r);
    assert_eq!(limits(r.with_heap_pages(PhysicsLimits::MAX_HEAP_PAGES + 1)), r);
    assert_eq!(limits(r.with_heap_pages(0xf0)), r.with_heap_pages(0xf0));
    // Each part on its own: a bad count leaves a good page limit.
    assert_eq!(limits(PhysicsLimits::scaled(0).with_heap_pages(0xf0)), r.with_heap_pages(0xf0));
}

// ---- 0x11ca20 refusing a raised count --------------------------------------

/// The allocator refuses the raised block (`0x11ca20` answers 0 when its
/// `VirtualAlloc` fails): one refusal counted, one gap line (logged once),
/// and the array is made at retail's count from a second call.
#[test]
fn a_refused_raised_count_makes_the_array_at_retails_count() {
    const COUNT: u32 = 0x801;
    let before = pc::REFUSED.load(std::sync::atomic::Ordering::Relaxed);
    let (run, asked) = run_answered(PhysicsLimits::scaled(COUNT), BLOCK, &[0, BLOCK]);
    assert_eq!(asked, [pc::bytes(COUNT), 0x1409b]);
    assert_eq!(pc::REFUSED.load(std::sync::atomic::Ordering::Relaxed) - before, 1);
    assert_eq!(run.result.clone().unwrap().eax, 0);
    let m = &run.guest;
    assert_eq!(m.u32(pc::ARRAY).unwrap(), BLOCK);
    assert_eq!(m.u32(BLOCK + layout::MAXIMUM_COUNT).unwrap(), 0x200);
    assert_eq!(m.u32(BLOCK + layout::BITMAP).unwrap(), m.u32(BLOCK + layout::DATA).unwrap() + 0x200 * pc::SIZE);

    // Refused both times: the global is 0, as retail leaves it. One test
    // holds every raised refusal, so the count moves by exactly these.
    let (run, asked) = run_answered(PhysicsLimits::scaled(COUNT), BLOCK, &[0]);
    assert_eq!(asked, [pc::bytes(COUNT), 0x1409b]);
    assert_eq!(run.guest.u32(pc::ARRAY).unwrap(), 0);
    assert_eq!(pc::REFUSED.load(std::sync::atomic::Ordering::Relaxed) - before, 2);
}

/// At retail's count a refusal is retail's: one call, no retry, nothing
/// counted.
#[test]
fn a_refused_retail_count_is_not_retried() {
    let (run, asked) = run_answered(PhysicsLimits::RETAIL, BLOCK, &[0]);
    assert_eq!(asked, [0x1409b]);
    assert_eq!(run.guest.u32(pc::ARRAY).unwrap(), 0);
}

// ---- the room check 0x1c3930 -----------------------------------------------

const TAGS: u32 = 0x0062_0000;
const RECORD: u32 = 0x0063_0000;
const ARRAY_AT: u32 = 0x0064_0000;
const COUNTER_AT: u32 = 0x0065_0000;
/// A tag index with junk in its high half (`and ecx, 0xffff`).
const TAG: u32 = 0xabcd_0003;

/// A tag of `group`, the components live or not, the array at `max` with
/// `count` live, and `marked` objects marked.
fn room_world(group: u8, live: bool, max: u32, count: u32, marked: u32) -> Writes {
    let mut w = Writes::new();
    put(&mut w, TAG_TABLE, TAGS);
    put(&mut w, TAGS + ((TAG & 0xffff) << 4) + 8, RECORD);
    put(&mut w, RECORD, u32::from(group) | 0x5a5a_5a00);
    put(&mut w, COMPONENTS_LIVE, u32::from(live));
    put(&mut w, pc::ARRAY, ARRAY_AT);
    put(&mut w, ARRAY_AT + ARRAY_MAX, max);
    put(&mut w, ARRAY_AT + ARRAY_COUNT, count);
    put(&mut w, MARKED, COUNTER_AT);
    put(&mut w, COUNTER_AT, marked);
    w
}

fn room(cx: Cx) -> EntryFuture {
    Box::pin(tag_ready_entry(cx, PhysicsLimits::RETAIL.components))
}

fn room_case(name: &str, w: &Writes) {
    let case = Case {
        point: points::OBJECT_NEW_TAG_READY.base,
        writes: w,
        regs: Regs { ecx: TAG, ..regs() },
        stack: &[],
        stubs: &[],
        watch: &[],
    };
    check(name, &case, &room);
}

/// Retail's answers: a group outside the physics ones, the live array
/// below and at its maximum, the marked count below and at `0x200`.
#[test]
fn the_room_check_matches_the_lifted_one() {
    room_case("1c3930 not physics", &room_world(2, false, 0x200, 0, 0x200));
    room_case("1c3930 live, room", &room_world(0, true, 0x200, 0x1ff, 0));
    room_case("1c3930 live, full", &room_world(7, true, 0x200, 0x200, 0));
    room_case("1c3930 marked, room", &room_world(11, false, 0x200, 0, 0x1ff));
    room_case("1c3930 marked, full", &room_world(12, false, 0x200, 0, 0x200));
    room_case("1c3930 marked, negative", &room_world(1, false, 0x200, 0, 0xffff_fff0));
}

/// A raised array: the marked count is compared with its maximum, so 768
/// marked objects still have room in 1,024 components where retail's
/// `0x200` refuses them; with no array yet, with the limit's count.
#[test]
fn a_raised_array_has_room_past_512() {
    let ask = |w: Writes, components: u32| {
        let mut g = FakeGuest::new();
        for (at, bytes) in w {
            g.put(at, &bytes);
        }
        tag_ready(&g, JUNK, TAG, components).unwrap() & 0xff
    };
    assert_eq!(ask(room_world(0, false, 0x400, 0, 0x300), 0x200), 1);
    assert_eq!(ask(room_world(0, false, 0x400, 0, 0x400), 0x200), 0);
    let mut none = room_world(0, false, 0x400, 0, 0x300);
    put(&mut none, pc::ARRAY, 0);
    assert_eq!(ask(none.clone(), 0x400), 1);
    assert_eq!(ask(none, 0x200), 0);
}
