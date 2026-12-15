//! The cache's carve `0x123230` at retail limits: no allocator, both
//! modes, a carve that crosses the low cursor, one that lands on zero, and
//! a negative mode (docs/engine/sim-anim/animation-cache.md). Then the
//! lifted page allocator (`0x13d170`, `0x13d8b0`, `0x13d370`, run whole on
//! the interpreter) under the cache's sizes: a resource larger than 4 MiB
//! is refused at retail's pages and placed in the store `fit_to_map`
//! carves, and a full retail cache evicts its oldest entry.
use super::*;
use engine::sim_anim::manager::resource_size::{self, Fit};

const CACHE: u32 = DATA + 0x1000;
const DEPTH: u32 = 0x4e6420;
const LOW: u32 = 0x4e642c;
const HIGH: u32 = 0x4e6440;

/// `(seed, allocator, mode, depth, low, high)`.
const ROWS: [(u32, u32, u32, u32, u32, u32); 6] = [
    (0, 0, 1, 1, 0x0100_0000, 0x0300_0000),
    (1, CACHE, 1, 1, 0x0100_0000, 0x0300_0000),
    (2, CACHE, 3, 2, 0x0100_0000, 0x0280_0000),
    (3, CACHE, 2, 1, 0x0100_0000, 0x0120_0000),
    (4, CACHE, 0, 0, 0, 0x0040_0000),
    (5, CACHE, u32::MAX, 3, 0x0006_1000, 0x0514_5000),
];

pub(super) fn cases(h: &mut Harness<'_>) {
    carves(h);
    large_graph_fits_content_sized_limits(h);
    full_retail_cache_evicts_the_oldest(h);
}

fn carves(h: &mut Harness<'_>) {
    for (seed, cache, mode, depth, low, high) in ROWS {
        h.case(
            0x123230,
            seed,
            |_, m| {
                word(m, 0x4e3b54, cache);
                word(m, STACK + 4, mode);
                word(m, DEPTH, depth);
                word(m, LOW + 4 * depth, low);
                word(m, HIGH + 4 * depth, high);
                word(m, 0x4e3b50, 0xdead_0000);
            },
            |target, site, c, _| match target {
                0x2d15da => {
                    assert_eq!(site, 0x1232b5);
                    c.eax = 1;
                    c.ecx = 0x1111;
                    c.edx = 0x2222;
                    12
                }
                _ => panic!("the carve called {target:#x}"),
            },
        );
    }
}

/// The allocator record, `0x30fc` bytes as `0x123180` allocates it.
const ALLOCATOR: u32 = DATA + 0x10000;
/// `"xbox animation cache"`, the name `0x123180` passes.
const NAME: u32 = 0x453454;
const TAG_INDEX: u32 = DATA + 0x20000;
const TAG_ENTRIES: u32 = DATA + 0x21000;
const GRAPH: u32 = DATA + 0x22000;
const RESOURCES: u32 = DATA + 0x23000;
const NONE: u32 = u32::MAX;

/// Run the lifted function `f` whole, `args` on the stack, and return the
/// registers it left.
fn guest_call(
    h: &mut Harness<'_>, m: &mut FlatMemory, f: u32, regs: impl FnOnce(&mut CpuAbi), args: &[u32],
) -> CpuAbi {
    let mut c = cpu(f, 0);
    word(m, STACK, EXIT);
    for (i, &a) in args.iter().enumerate() {
        word(m, STACK + 4 + 4 * i as u32, a);
    }
    regs(&mut c);
    h.code.prime(f);
    let mut interp = to_interp(&c);
    lifted::code::run_until(&mut h.code, &mut interp, m, 50_000_000, |c| c.eip == EXIT)
        .unwrap_or_else(|e| panic!("{f:#x}: {e}"));
    from_interp(&interp)
}

/// A fresh allocator: `0x13d170(record, name, 0 pages, shift 0xb, 0x200
/// entries, no callbacks)`, then `0x13d8b0` to `pages`.
fn allocator(h: &mut Harness<'_>, pages: u32) -> FlatMemory {
    let mut m = h.template.clone();
    guest_call(h, &mut m, 0x13d170, |_| {}, &[ALLOCATOR, NAME, 0, 0xb, 0x200, 0, 0, 0, 0]);
    guest_call(h, &mut m, 0x13d8b0, |c| c.eax = ALLOCATOR, &[pages]);
    assert_eq!(m.read_u32(ALLOCATOR + 0x30), Some(pages));
    m
}

/// `0x13d370(allocator, bytes, 0)`: the entry handle, or none.
fn allocate(h: &mut Harness<'_>, m: &mut FlatMemory, bytes: u32) -> u32 {
    guest_call(h, m, 0x13d370, |_| {}, &[ALLOCATOR, bytes, 0]).eax
}

fn read(m: &FlatMemory, at: u32) -> u32 {
    m.read_u32(at).unwrap_or_else(|| panic!("read at {at:#x}"))
}

/// The allocator's entry for `handle`: `0x18` bytes, `+4` pages, `+8` first page.
fn entry(m: &FlatMemory, handle: u32) -> u32 {
    let header = read(m, ALLOCATOR + 0x64);
    read(m, header + 0x44) + (handle & 0xffff) * 0x18
}

fn large_graph_fits_content_sized_limits(h: &mut Harness<'_>) {
    // The Spartan's one resource.
    const LARGE: u32 = 0x40_75d0;

    // Retail's 4 MiB: no room for it however empty the cache is.
    let mut m = allocator(h, 0x800);
    assert_eq!(allocate(h, &mut m, LARGE), NONE, "a 4 MiB cache placed {LARGE:#x} bytes");

    // A map naming it: the mode store is retail's, the map depth has room.
    let mut m = allocator(h, 0x800);
    let (depth, low, high) = (2u32, 0x0100_0000u32, 0x0300_0000u32);
    word(&mut m, 0x4e3b54, ALLOCATOR);
    word(&mut m, 0x4e3b58, 0x40_0000);
    word(&mut m, 0x4e3b5c, 0x800);
    word(&mut m, 0x4e3b50, 0x8350_0000);
    word(&mut m, DEPTH, depth);
    word(&mut m, LOW + 4 * depth, low);
    word(&mut m, HIGH + 4 * depth, high);
    word(&mut m, guest_layout::points::TAG_INDEX.base, TAG_INDEX);
    word(&mut m, TAG_INDEX + guest_layout::tags::index_layout::TAG_COUNT, 1);
    word(&mut m, guest_layout::points::TAG_ENTRIES.base, TAG_ENTRIES);
    word(&mut m, TAG_ENTRIES, u32::from_be_bytes(*b"jmad"));
    word(&mut m, TAG_ENTRIES + 8, GRAPH);
    word(&mut m, GRAPH + 0xac, 2);
    word(&mut m, GRAPH + 0xb0, RESOURCES);
    word(&mut m, RESOURCES + 4, 0x7ff0);
    word(&mut m, RESOURCES + 0x14 + 4, LARGE);
    h.native.write_bytes(0, &m.bytes, 1).unwrap();
    let fit = resource_size::fit_to_map(&mut h.native).unwrap();
    let bytes = 0x40_0000 + 0x40_8000;
    let top = high - bytes;
    assert_eq!(fit, Fit::Grown { base: 0x8000_0000 | top, bytes });
    m.bytes.copy_from_slice(&h.native.physical_ram()[h.physical..h.physical + RAM]);
    assert_eq!(read(&m, HIGH + 4 * depth), top, "the store comes off the map depth");
    assert_eq!(read(&m, 0x4e3b50), 0x8000_0000 | top);
    assert_eq!(read(&m, ALLOCATOR + 0x30), bytes >> 11);
    // The mode store's record stays the mode's.
    assert_eq!(read(&m, 0x4e3b58), 0x40_0000);
    assert_eq!(read(&m, 0x4e3b5c), 0x800);

    // The lifted allocator places it, inside the store and above the tags.
    let handle = allocate(h, &mut m, LARGE);
    assert_ne!(handle, NONE, "the content-sized cache refused {LARGE:#x} bytes");
    let e = entry(&m, handle);
    let (pages, first) = (read(&m, e + 4), read(&m, e + 8));
    assert_eq!(pages, LARGE.div_ceil(0x800));
    assert!(first + pages <= bytes >> 11, "pages {first:#x}+{pages:#x} past the store");
    let data = top + (first << 11);
    assert!(data >= low && data + LARGE <= high, "data {data:#x} outside the map depth's store");
}

fn full_retail_cache_evicts_the_oldest(h: &mut Harness<'_>) {
    const QUARTER: u32 = 0x10_0000;
    let mut m = allocator(h, 0x800);
    let mut held = Vec::new();
    for k in 0..4u32 {
        let age = 10 * (k + 1);
        word(&mut m, ALLOCATOR + 0x38, age);
        let handle = allocate(h, &mut m, QUARTER);
        assert_ne!(handle, NONE, "quarter {k} refused");
        let e = entry(&m, handle);
        word(&mut m, e + 0x14, age);
        held.push((handle, read(&m, e + 8)));
    }
    let mut firsts: Vec<_> = held.iter().map(|&(_, first)| first).collect();
    firsts.sort_unstable();
    assert_eq!(firsts, [0, 0x200, 0x400, 0x600], "four quarters fill the 0x800 pages");

    word(&mut m, ALLOCATOR + 0x38, 100);
    let fifth = allocate(h, &mut m, QUARTER);
    assert_ne!(fifth, NONE, "a full cache evicted nothing");
    let lost: Vec<usize> = held
        .iter()
        .enumerate()
        .filter(|&(_, &(handle, first))| {
            let e = entry(&m, handle);
            let salt = read(&m, e) & 0xffff;
            fifth == handle || salt != handle >> 16 || read(&m, e + 8) != first
        })
        .map(|(k, _)| k)
        .collect();
    assert_eq!(lost, [0], "the oldest entry, and only it, is evicted");
    assert_eq!(read(&m, entry(&m, fifth) + 8), held[0].1, "the new entry takes its pages");
}
