//! The typed `0x22c830` and `0x147320` against the lifted ones on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each differential passes
//! without running), at retail's page limit: a class pool as `0x22c3e0`
//! builds it, seeded by earlier allocations through the model, the first
//! pages full of junk, and the pool's tables, counters, free lists and
//! pages compared after one call. A limit past retail's, which no lifted
//! body has, runs on the typed side alone.

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, Writes, check, put};
use guest_layout::entry::{Regs, testing};
use guest_layout::memory::GuestMemory as _;
use guest_layout::testing::FakeGuest;
use sim_havok::heap::{BASE_GLOBAL, HEADER};
use std::collections::BTreeMap;

/// The heap's base and the class pool `0x146a20` puts above it.
const BASE: u32 = 0x0100_0000;
const POOL: u32 = BASE + l::CLASS_POOL_AT;
const JUNK: u32 = 0xdead_beef;
/// Pages the cases touch, from the first.
const PAGES_SEEN: u32 = 3;
/// The class allocate's and free's vtable slots, as the model checks them.
const CLASS_FREE: u32 = 0x0022_ca00;

/// Guest words; unwritten ones read 0.
#[derive(Default)]
struct Map(BTreeMap<u32, u32>);

impl Words for Map {
    fn get(&self, addr: u32) -> Option<u32> {
        Some(self.0.get(&addr).copied().unwrap_or(0))
    }
}

impl Map {
    fn run<T>(&mut self, f: impl FnOnce(&mut Journal) -> Option<T>) -> T {
        let mut j = Journal::new(&*self);
        let r = f(&mut j).expect("the model covers the seed");
        let w = j.finish();
        self.0.extend(w);
        r
    }
}

/// A class pool under `pages`: built, its page count set to `page_count`
/// when given, then `prior` allocations made through the model.
fn seed(pages: ClassPages, page_count: Option<u32>, prior: &[u32]) -> Map {
    let mut m = Map::default();
    m.0.insert(l::CLASS_VTABLE + 0x10, points::HAVOK_CLASS_ALLOC.base);
    m.0.insert(l::CLASS_VTABLE + 0x14, CLASS_FREE);
    m.0.insert(BASE_GLOBAL, BASE);
    m.0.insert(BASE - HEADER, pages.heap_bytes());
    m.0.insert(BASE - 4, 0x1000);
    m.run(|j| mem::class_construct(j, POOL));
    if let Some(n) = page_count {
        m.0.insert(POOL + l::CLASS_PAGE_COUNT, n);
    }
    for &size in prior {
        m.run(|j| mem::class_allocate_in(j, POOL, size, pages));
    }
    m
}

fn junk(w: &mut Writes, at: u32, len: u32, seed: u32) {
    w.push((at, (0..len).map(|i| (i.wrapping_mul(13).wrapping_add(seed)) as u8).collect()));
}

/// Zeros over the pool's tables and counters, junk over its first pages,
/// then the seed's words on top.
fn writes(m: &Map) -> Writes {
    let mut w = Writes::new();
    w.push((POOL, vec![0; 0x340]));
    w.push((POOL + l::CLASS_PAGE_COUNT, vec![0; 0x90]));
    junk(&mut w, POOL + l::CLASS_PAGES, PAGES_SEEN * l::CLASS_PAGE_BYTES, 7);
    for (&at, &v) in &m.0 {
        put(&mut w, at, v);
    }
    w
}

const WATCH: [(u32, u32); 3] = [
    (POOL, 0x340),
    (POOL + l::CLASS_PAGE_COUNT, 0x90),
    (POOL + l::CLASS_PAGES, PAGES_SEEN * l::CLASS_PAGE_BYTES),
];

fn regs() -> Regs {
    Regs { eax: JUNK, ecx: POOL, edx: JUNK, ebx: JUNK, esi: JUNK, edi: JUNK, ebp: JUNK, ..Default::default() }
}

fn allocate(cx: Cx) -> EntryFuture {
    Box::pin(class_allocate_entry(cx))
}

fn case(name: &str, m: &Map, size: u32) {
    let w = writes(m);
    let case = Case {
        point: points::HAVOK_CLASS_ALLOC.base,
        writes: &w,
        regs: regs(),
        stack: &[size, 0x1234],
        stubs: &[],
        watch: &WATCH,
    };
    check(name, &case, &allocate);
}

#[test]
fn a_fresh_page_is_carved_as_the_lifted_one_carves_it() {
    case("22c830 small, fresh page", &seed(ClassPages::RETAIL, None, &[]), 40);
}

#[test]
fn a_free_list_head_is_popped_as_the_lifted_one_pops_it() {
    case("22c830 small, free list", &seed(ClassPages::RETAIL, None, &[40]), 40);
}

#[test]
fn a_bump_cut_on_a_used_page_matches() {
    // One call carves eight 0x20 blocks, seven more pop the free list
    // empty: the ninth cuts from the bump page again.
    let m = seed(ClassPages::RETAIL, None, &[0x20; 8]);
    case("22c830 small, bump", &m, 0x20);
}

#[test]
fn the_large_classes_match() {
    case("22c830 0x300", &seed(ClassPages::RETAIL, None, &[]), 0x300);
    case("22c830 whole page", &seed(ClassPages::RETAIL, None, &[0x40]), 0x2000);
}

#[test]
fn a_size_over_a_page_is_null_with_no_write() {
    case("22c830 0x2001", &seed(ClassPages::RETAIL, None, &[]), 0x2001);
}

#[test]
fn retails_last_page_and_its_limit_match() {
    case("22c830 page 0x75", &seed(ClassPages::RETAIL, Some(0x75), &[]), 0x2000);
    case("22c830 page limit", &seed(ClassPages::RETAIL, Some(0x76), &[]), 0x2000);
    case("22c830 page limit small", &seed(ClassPages::RETAIL, Some(0x76), &[]), 40);
}

/// Runs the typed entry alone over `m`, every page the limit allows mapped.
fn run_typed(m: &Map, pages: ClassPages, size: u32) -> testing::Run {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    g.map(POOL, pages.page(POOL, pages.max) - POOL);
    for (&at, &v) in &m.0 {
        g.put_u32(at, v);
    }
    g.put_u32(STACK + 4, size).put_u32(STACK + 8, 0x1234);
    testing::run(&allocate, g, Regs { esp: STACK, ..regs() }, |c, _| panic!("22c830 called {:#x}", c.target))
}

/// Under a raised limit the page after `0x75` starts one page past the
/// counters; the counters' page keeps every word but the page count and
/// the class's two counters.
#[test]
fn a_raised_limit_carves_past_page_0x75_and_skips_the_counters() {
    let pages = ClassPages::new(0x78);
    let m = seed(pages, Some(0x76), &[]);
    let run = run_typed(&m, pages, 40);
    let page = POOL + l::CLASS_PAGE_COUNT + l::CLASS_PAGE_BYTES;
    assert_eq!(run.result.clone().unwrap().eax, page);
    let g = &run.guest;
    assert_eq!(g.u32(POOL + l::CLASS_PAGE_COUNT).unwrap(), 0x77);
    assert_eq!(g.u32(POOL + l::CLASS_PAGE_LIMIT).unwrap(), page + 0x1fc0);
    let w = 4 * 4;
    assert_eq!(g.u32(POOL + l::CLASS_FREE_HEADS + w).unwrap(), page + 0xf0);
    for at in (POOL + l::CLASS_PAGE_COUNT..page).step_by(4) {
        let want = m.0.get(&at).copied().unwrap_or(0);
        let ok = [POOL + l::CLASS_PAGE_COUNT, POOL + l::CLASS_CHARGED + w, POOL + l::CLASS_FREE + w];
        if !ok.contains(&at) {
            assert_eq!(g.u32(at).unwrap(), want, "word {at:#x} on the counters' page");
        }
    }
    // The limit holds at 0x78 pages.
    let m = seed(pages, Some(0x78), &[]);
    assert_eq!(run_typed(&m, pages, 0x2000).result.unwrap().eax, 0);
    // And retail's header gives retail's limit, whatever the heap's room.
    let m = seed(ClassPages::RETAIL, Some(0x76), &[]);
    assert_eq!(run_typed(&m, pages, 0x2000).result.unwrap().eax, 0);
}

// ---- the dispatcher's free 0x147320 ----------------------------------------

/// The directory pool, the borrowed pool and its block, and the overflow
/// pool `0x146e30` answers.
const DIRECTORY: u32 = BASE;
const BORROWED: u32 = BASE + 0x10_5410;
const BORROWED_BLOCK: u32 = 0x0200_0000;
const BORROWED_BYTES: u32 = 0x4_52e8;
const OVERFLOW: u32 = 0x0300_0000;
/// The directory pool's free, which the borrowed and overflow pools share
/// here.
const DIRECTORY_FREE: u32 = 0x0022_c320;
/// What each pool's free answers, so the log shows the route.
const FREED: u32 = 0x0000_f4ee;

/// The dispatcher's pools and the heap's header for `pages`.
fn free_world(pages: ClassPages) -> Writes {
    let mut w = Writes::new();
    put(&mut w, BASE_GLOBAL, BASE);
    put(&mut w, BASE - HEADER, pages.heap_bytes());
    put(&mut w, l::CLASS_POOL, POOL);
    put(&mut w, l::DIRECTORY_POOL, DIRECTORY);
    put(&mut w, l::BORROWED_POOL, BORROWED);
    put(&mut w, POOL, l::CLASS_VTABLE);
    put(&mut w, DIRECTORY, l::DIRECTORY_VTABLE);
    put(&mut w, BORROWED, l::DIRECTORY_VTABLE);
    put(&mut w, BORROWED + l::DIR_BASE, BORROWED_BLOCK);
    put(&mut w, BORROWED + l::DIR_BYTES, BORROWED_BYTES);
    put(&mut w, OVERFLOW, l::DIRECTORY_VTABLE);
    for (slot, class, directory) in SLOTS {
        put(&mut w, l::CLASS_VTABLE + slot, class);
        put(&mut w, l::DIRECTORY_VTABLE + slot, directory);
    }
    w
}

/// The pools' frees the dispatcher's three frees forward to: (slot, the
/// class pool's, the directory pool's), retail's vtables.
const SLOTS: [(u32, u32, u32); 3] = [(0x4, 0x0022_c780, 0x0022_c0c0), (0xc, 0x0022_c800, 0x0022_c280), (0x14, CLASS_FREE, DIRECTORY_FREE)];

fn free(cx: Cx) -> EntryFuture {
    Box::pin(dispatcher_free_entry(cx))
}

const DISPATCHER: u32 = 0x0047_98b0;

fn free_case(name: &str, ptr: u32) {
    free_case_at(name, ptr, &FREES[2]);
}

/// One of the dispatcher's frees: its point, entry, slot index in [`SLOTS`]
/// and stack arguments after the block.
struct DispatchFree {
    point: u32,
    entry: fn(Cx) -> EntryFuture,
    slot: usize,
    rest: &'static [u32],
}

const FREES: [DispatchFree; 3] = [
    DispatchFree { point: points::HAVOK_DISPATCH_FREE_HEADED.base, entry: free_headed, slot: 0, rest: &[] },
    DispatchFree { point: points::HAVOK_DISPATCH_FREE_ALIGNED.base, entry: free_aligned, slot: 1, rest: &[] },
    DispatchFree { point: points::HAVOK_DISPATCH_FREE.base, entry: free, slot: 2, rest: &[0x40, 0x1234] },
];

fn free_headed(cx: Cx) -> EntryFuture {
    Box::pin(dispatcher_free_headed_entry(cx))
}

fn free_aligned(cx: Cx) -> EntryFuture {
    Box::pin(dispatcher_free_aligned_entry(cx))
}

fn free_case_at(name: &str, ptr: u32, f: &DispatchFree) {
    let w = free_world(ClassPages::RETAIL);
    let (_, class, directory) = SLOTS[f.slot];
    let args = 1 + f.rest.len();
    let pop = 4 * args as u32;
    let stubs = [
        Stub::new(class, args, pop, FREED),
        Stub::new(directory, args, pop, FREED + 1),
        Stub::new(points::HAVOK_OVERFLOW_POOL.base, 0, 0, OVERFLOW),
    ];
    let stack: Vec<u32> = std::iter::once(ptr).chain(f.rest.iter().copied()).collect();
    let case = Case {
        point: f.point,
        writes: &w,
        regs: Regs { ecx: DISPATCHER, ..regs() },
        stack: &stack,
        stubs: &stubs,
        watch: &[(BASE_GLOBAL, 4)],
    };
    check(name, &case, &f.entry);
}

#[test]
fn each_route_matches_the_lifted_free() {
    free_case("147320 null", 0);
    free_case("147320 class, first page", POOL + l::CLASS_PAGES);
    free_case("147320 class, at the counters", POOL + l::CLASS_PAGE_COUNT);
    free_case("147320 past the counters", POOL + l::CLASS_PAGE_COUNT + 4);
    free_case("147320 directory", DIRECTORY + 0x30);
    free_case("147320 directory end", DIRECTORY + 0x15030);
    free_case("147320 borrowed", BORROWED_BLOCK + 0x100);
    free_case("147320 borrowed end", BORROWED_BLOCK + BORROWED_BYTES);
    free_case("147320 below everything", 0x10);
    free_case("147320 high half", 0x8000_0000);
}

/// Under a raised limit a block on a page past the counters goes back to
/// the class pool; the class free (the model's, standing in for
/// `0x22ca00`) puts it on its size's free list.
#[test]
fn a_raised_limit_frees_a_block_past_the_counters_into_the_class_pool() {
    let pages = ClassPages::new(0x78);
    let m = seed(pages, Some(0x76), &[]);
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    g.map(POOL, pages.page(POOL, pages.max) - POOL);
    for (&at, &v) in &m.0 {
        g.put_u32(at, v);
    }
    for (at, bytes) in free_world(pages) {
        g.put(at, &bytes);
    }
    let block = pages.page(POOL, 0x76) + 0x40;
    g.put_u32(STACK + 4, block).put_u32(STACK + 8, 0x40).put_u32(STACK + 12, 0x1234);
    let run = testing::run(&free, g, Regs { esp: STACK, ..regs() }, |c, m| {
        assert_eq!(c.args.len(), 3);
        assert_eq!((c.target, c.ecx, c.edx), (CLASS_FREE, Some(POOL), Some(0x40)));
        let [ptr, size] = [c.args[0], c.args[1]];
        let view = View(&*m);
        let mut j = Journal::new(&view);
        mem::class_free(&mut j, POOL, ptr, size).expect("the model frees it");
        let w = j.finish();
        for (at, v) in w {
            m.set_u32(at, v).unwrap();
        }
        Regs { eax: FREED, ..Default::default() }
    });
    assert_eq!(run.result.clone().unwrap().eax, FREED);
    let w = 4 * u32::from(run.guest.u8(POOL + l::CLASS_BY_SIZE + 0x40).unwrap());
    assert_eq!(run.guest.u32(POOL + l::CLASS_FREE_HEADS + w).unwrap(), block);
    assert_eq!(run.guest.u32(POOL + l::CLASS_FREE + w).unwrap(), 1);
    // Retail's ranges send the same block to the overflow pool.
    let mut g = FakeGuest::new();
    for (at, bytes) in free_world(ClassPages::RETAIL) {
        g.put(at, &bytes);
    }
    assert_eq!(route(&g, block).unwrap(), Route::Overflow);
    // And a block at the raised limit's end is past it.
    let mut g = FakeGuest::new();
    for (at, bytes) in free_world(pages) {
        g.put(at, &bytes);
    }
    assert_eq!(route(&g, block).unwrap(), Route::Class(POOL));
    assert_eq!(route(&g, pages.page(POOL, pages.max)).unwrap(), Route::Overflow);
}

/// The one-argument frees `0x147160` and `0x147240` route as `0x147320`
/// does, with the registers each route leaves.
#[test]
fn the_one_argument_frees_match_the_lifted_ones() {
    for f in &FREES[..2] {
        let at = |p: &str| format!("{:x} {p}", f.point);
        free_case_at(&at("null"), 0, f);
        free_case_at(&at("class, first page"), POOL + l::CLASS_PAGES, f);
        free_case_at(&at("class, at the counters"), POOL + l::CLASS_PAGE_COUNT, f);
        free_case_at(&at("past the counters"), POOL + l::CLASS_PAGE_COUNT + 4, f);
        free_case_at(&at("directory"), DIRECTORY + 0x30, f);
        free_case_at(&at("directory end"), DIRECTORY + 0x15030, f);
        free_case_at(&at("borrowed"), BORROWED_BLOCK + 0x100, f);
        free_case_at(&at("borrowed end"), BORROWED_BLOCK + BORROWED_BYTES, f);
        free_case_at(&at("below everything"), 0x10, f);
    }
}

/// Under a raised limit each of the three frees sends a block on a page
/// past the counters to the class pool's slot, as retail sends one on
/// its own pages.
#[test]
fn a_raised_limit_routes_every_free_past_the_counters_to_the_class_pool() {
    let pages = ClassPages::new(0x78);
    let block = pages.page(POOL, 0x77) + 0x100;
    for f in &FREES {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x3000, 0x3800);
        for (at, bytes) in free_world(pages) {
            g.put(at, &bytes);
        }
        g.put_u32(STACK + 4, block);
        for (i, &v) in f.rest.iter().enumerate() {
            g.put_u32(STACK + 8 + 4 * i as u32, v);
        }
        let (_, class, _) = SLOTS[f.slot];
        let run = testing::run(&f.entry, g, Regs { esp: STACK, ..regs() }, |_, _| Regs { eax: FREED, ..Default::default() });
        assert_eq!(run.result.unwrap().eax, FREED, "{:#x}", f.point);
        assert_eq!(run.calls.len(), 1, "{:#x}: no overflow pool", f.point);
        let c = &run.calls[0];
        assert_eq!((c.target, c.ecx, c.eax), (class, Some(POOL), Some(l::CLASS_VTABLE)), "{:#x}", f.point);
        assert_eq!(c.args[0], block);
    }
}

// ---- the pressure level 0x146fd0 -------------------------------------------

/// Retail's thresholds: the page count's scale 1/118 and limit 0.8, the
/// usage's scale 1/(118 * 0x2000) and its limits 0.85, 0.75, 0.65.
fn pressure_world(pages: ClassPages, page_count: u32, charged_pages: u32) -> FakeGuest {
    let m = seed(pages, Some(page_count), &[]);
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    g.map(POOL, l::CLASS_PAGE_COUNT + 0x1000);
    for (&at, &v) in &m.0 {
        g.put_u32(at, v);
    }
    g.put_u32(l::CLASS_POOL, POOL).put_u32(l::DIRECTORY_POOL, 0).put_u32(l::BORROWED_POOL, 0).put_u32(0x0047_98a0, 0);
    g.put_f32(0x0045_dc34, 1.0 / 118.0).put_f32(0x0044_ae88, 0.8);
    g.put_f32(0x0045_dc24, 1.0 / (118.0 * 8192.0));
    g.put_f32(0x0045_dc30, 0.85).put_f32(0x0045_dc2c, 0.75).put_f32(0x0045_dc28, 0.65);
    // The largest class (the one `0xf0384` over): `charged_pages` whole pages out.
    g.put_u32(POOL + 0xf0384, charged_pages).put_u32(POOL + 0xf0384 + 0x44, 0);
    g.put_u32(POOL + 0xf0384 - 0xf02dc, 0x2000);
    g
}

fn pressure(cx: Cx) -> EntryFuture {
    Box::pin(pressure_level_entry(cx))
}

fn level_of(g: FakeGuest) -> u32 {
    let run = testing::run(&pressure, g, Regs { esp: STACK, ..regs() }, |c, _| panic!("146fd0 called {:#x}", c.target));
    run.result.unwrap().eax
}

/// At retail's limit the entry answers retail's levels; under a raised
/// one the same counts are a smaller share of the heap and the level
/// falls with them.
#[test]
fn the_pressure_level_scales_to_the_heaps_limit() {
    let retail = ClassPages::RETAIL;
    assert_eq!(level_of(pressure_world(retail, 0x60, 0)), 3, "0x60 pages is past 0.8 of 0x76");
    assert_eq!(level_of(pressure_world(retail, 0x50, 0)), 0);
    assert_eq!(level_of(pressure_world(retail, 0x50, 80)), 1);
    assert_eq!(level_of(pressure_world(retail, 0x50, 90)), 2);
    assert_eq!(level_of(pressure_world(retail, 0x50, 101)), 3);
    let raised = ClassPages::new(0x100);
    assert_eq!(level_of(pressure_world(raised, 0x60, 0)), 0);
    assert_eq!(level_of(pressure_world(raised, 0x60, 90)), 0);
    assert_eq!(level_of(pressure_world(raised, 0xd0, 0)), 3, "past 0.8 of 0x100");
}

// ---- the class report 0x22cb00 ---------------------------------------------

const REPORT: u32 = 0x0068_0000;
const REPORT_LEN: u32 = 0x120;

fn report(cx: Cx) -> EntryFuture {
    Box::pin(class_report_entry(cx))
}

/// A pool a few allocations in, the usage scale, and a report full of junk.
fn report_writes(m: &Map) -> Writes {
    let mut w = writes(m);
    put(&mut w, 0x0045_dc24, (1.0f32 / (118.0 * 8192.0)).to_bits());
    junk(&mut w, REPORT, REPORT_LEN, 3);
    w
}

#[test]
fn the_class_report_matches_the_lifted_one() {
    for (name, m) in [
        ("22cb00 fresh pool", seed(ClassPages::RETAIL, None, &[])),
        ("22cb00 used pool", seed(ClassPages::RETAIL, Some(0x40), &[40, 0x300, 0x2000, 0x20])),
    ] {
        let w = report_writes(&m);
        let case = Case {
            point: points::HAVOK_CLASS_REPORT.base,
            writes: &w,
            regs: Regs { eax: POOL, edx: REPORT, ..regs() },
            stack: &[],
            stubs: &[],
            watch: &[(REPORT, REPORT_LEN)],
        };
        check(name, &case, &report);
    }
}

/// Under a raised limit the report names the limit's pages and the pool's
/// bytes to the end of its last page, and the usage is the same share of
/// the larger heap the pressure level uses.
#[test]
fn a_raised_report_names_the_limit() {
    let pages = ClassPages::new(0x78);
    let m = seed(pages, Some(0x77), &[0x2000, 0x2000]);
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    g.map(POOL, l::CLASS_PAGE_COUNT + 0x1000);
    g.map(REPORT, REPORT_LEN);
    for (&at, &v) in &m.0 {
        g.put_u32(at, v);
    }
    g.put_f32(0x0045_dc24, 1.0 / (118.0 * 8192.0));
    let run = testing::run(&report, g, Regs { esp: STACK, eax: POOL, edx: REPORT, ..regs() }, |c, _| panic!("22cb00 called {:#x}", c.target));
    assert_eq!(run.result.unwrap().eax, 0);
    let w = |at: u32| run.guest.u32(REPORT + at).unwrap();
    assert_eq!(w(0), l::CLASS_PAGES + 0x79 * l::CLASS_PAGE_BYTES);
    // The first whole-page allocation took page 0x77, the last below the
    // limit: the count the report copies is 0x78.
    assert_eq!((w(4), w(8), w(0xc)), (0x78, 0x78, 0x2000));
    let used = engine::havok_pressure::bytes_used(&run.guest, POOL).unwrap() as f32;
    let scale: f32 = 1.0 / (118.0 * 8192.0);
    let want = used * (scale * (0x76 as f32 / 0x78 as f32));
    assert_eq!(f32::from_bits(w(0x14)), want);
    assert_eq!((w(0x118), w(0x11c)), (0, 0x10));
    assert!((0..0x40).all(|i| w(0x18 + 4 * i) == 0));
}
