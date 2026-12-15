//! The entry and its hooks over guest memory, and against the lifted
//! island (docs/engine/sim-effects/decal-builder-port.md, "The entry and its hooks").
//!
//! The first group runs on a [`FakeGuest`] with no image: the arena's
//! round trip, the hooks' guest writes, the pool, a whole `add_chain` call,
//! and the registry. The second needs the base image (`H2_XBE`) and passes
//! without it: the leaves emit absorbs against their lifted bodies, and
//! the whole entry against the lifted island over seeded worlds.

use guest_layout::entry::{self, Cx, EntryFuture, GuestCall, Regs};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use lifted::Code;
use runtime::CpuAbi;
use sim_effects::decal_build::emit::Shade;
use sim_effects::decal_build::{ClusterId, Fpu};
use sim_effects::decals::{DecalLimits, Decals, NONE, RECORD_SIZE};

use super::entry::{Env, add_chain};
use super::world::{FloodCall, Services, ShadeCall};
use super::*;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Typed, Writes, put};

/// The guest functions emit calls that the entry answers in Rust: the
/// pool's vertex space and the shade.
const VERTEX_SPACE: u32 = 0x0004_39d0;
const SHADE: u32 = 0x000d_47d0;
const FLOOD: u32 = 0x0014_a5b0;

/// A test's flood: the home cluster alone, as a flood that reaches no
/// neighbour answers.
fn home_only(_: &mut dyn GuestMemory, call: &FloodCall) -> Option<Vec<ClusterId>> {
    Some(vec![ClusterId::new(world::widen(call.args[0] as u16))])
}

/// A test's shade: retail's AL, 0.
fn unlit(_: &mut dyn GuestMemory, _: &ShadeCall) -> Shade {
    Shade { colour: [0; 3], lit: false }
}

const TEST: Services = Services { flood: home_only, shade: unlit };
const ENV: Env = Env { mxcsr: 0x1f80, x87_control: 0x027f };

fn add_chain_entry(cx: Cx) -> EntryFuture {
    Box::pin(add_chain(cx, ENV, TEST))
}

// The synthetic world: addresses in the lifted RAM above the image.
const BSP: u32 = 0x0060_0000;
const PLANES: u32 = 0x0060_1000;
const SURFS: u32 = 0x0060_2000;
const EDGES: u32 = 0x0060_3000;
const VERTS: u32 = 0x0060_4000;
const TAG_TABLE: u32 = 0x0061_0000;
const DECA: u32 = 0x0061_1000;
const BITM: u32 = 0x0061_2000;
const SEQS: u32 = 0x0061_3000;
const IMGS: u32 = 0x0061_4000;
const HEADER: u32 = 0x0062_0000;
const BITS: u32 = 0x0062_0100;
const DATA: u32 = 0x0062_1000;
const GROUP_BLOCK: u32 = 0x0063_1000;
const GEO: u32 = 0x0064_0000;
const GEO_ARRAY: u32 = 0x0064_0100;
const ALLOCS: u32 = 0x0064_1000;
const STREAM_HEADER: u32 = 0x0064_8000;
const TIME_RECORD: u32 = 0x0066_0000;
const RNG_RECORD: u32 = 0x0066_1000;
const PLACE: u32 = 0x0066_2000;
const DIRECTION: u32 = 0x0066_3000;
/// The pool's physical base; the entry writes it through its cached alias.
const POOL: u32 = 0x0068_0000;
const POOL_ALIAS: u32 = POOL | 0x8000_0000;

const DECA_DATUM: u32 = 0xe000_0001;
const BITM_DATUM: u32 = 0xe001_0002;
const ALLOCATION: u32 = 0x0001_0005;
const ALLOCATION_START: u32 = 3;
const SHIFT: u32 = 6;
const POOL_STAMP: u32 = 0x1234;

/// Retail's `A` for the harness's entry ESP, and the frame and flood list
/// under it ([`entry`]'s depths).
const A: u32 = (STACK - 4) & !7;
const FRAME: u32 = A - 0x5918;
const FLOOD_LIST: u32 = A - 0x9dbc;

fn bytes_of(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn f(v: f32) -> u32 {
    v.to_bits()
}

/// An empty, valid arena after the map's reset, the owner table, and the
/// vertex pool as `0x43890` makes it with five blocks placed: units 0 to 2
/// and the last two, all of the present stamp and owned by record 0, so a
/// fresh allocation lands at unit [`ALLOCATION_START`] in slot 5.
fn arena_writes(w: &mut Writes) {
    let mut header = vec![0u8; 0x4c];
    header[..6].copy_from_slice(b"decals");
    header[0x20..0x24].copy_from_slice(&0x400u32.to_le_bytes());
    header[0x24..0x28].copy_from_slice(&0x40u32.to_le_bytes());
    header[0x29] = 1;
    header[0x2c..0x30].copy_from_slice(&0x6440_7440u32.to_le_bytes());
    header[0x40..0x42].copy_from_slice(&0xe564u16.to_le_bytes());
    header[0x44..0x48].copy_from_slice(&DATA.to_le_bytes());
    header[0x48..0x4c].copy_from_slice(&BITS.to_le_bytes());
    w.push((HEADER, header));
    w.push((BITS, vec![0; 0x80]));
    w.push((DATA, vec![0; 0x400 * RECORD_SIZE]));
    let mut groups = Decals::new(DecalLimits::RETAIL);
    groups.reset();
    w.push((GROUP_BLOCK, groups.groups_to_guest()));
    let mut owners = vec![0xff; 0x1000];
    owners[..4 * POOL_BLOCKS.len()].fill(0);
    w.push((OWNERS, owners));
    put(w, DECALS, HEADER);
    put(w, GROUPS, GROUP_BLOCK);
    put(w, GEOMETRY, GEO);
    pool_writes(w);
    put(w, STREAM, STREAM_HEADER);
    put(w, STREAM_HEADER + 4, POOL);
}

/// The blocks [`arena_writes`] places: (first unit, units), linked in this
/// order.
const POOL_BLOCKS: [(u32, u32); 5] = [(0, 1), (1, 1), (2, 1), (0x4fe, 1), (0x4ff, 1)];
/// The block array's live bitmap.
const POOL_BITS: u32 = 0x0064_7000;
/// The placed blocks' salt.
const POOL_SALT: u32 = 0xe000;

/// The pool's record at [`GEO`], its block array's header at
/// [`GEO_ARRAY`], the blocks at [`ALLOCS`] and the bitmap at
/// [`POOL_BITS`].
fn pool_writes(w: &mut Writes) {
    use sim_effects::page_pool::{SIGNATURE, STAMP_MAX, block, layout};
    let limits = DecalLimits::RETAIL;
    let n = POOL_BLOCKS.len() as u32;
    let mut geo = vec![0u8; 0x70];
    let mut set = |o: u32, v: u32| geo[o as usize..o as usize + 4].copy_from_slice(&v.to_le_bytes());
    set(layout::RELEASED, ALLOCATION_RELEASED.base);
    set(layout::LOCKED, ALLOCATION_LOCKED.base);
    set(layout::UNITS, limits.pool_units() as u32);
    set(layout::SHIFT, SHIFT);
    set(layout::STAMP, POOL_STAMP);
    set(layout::FIRST, POOL_SALT << 16);
    set(layout::LAST, POOL_SALT << 16 | (n - 1));
    for k in 0..8 {
        set(layout::BOUNDS + 4 * k, STAMP_MAX);
    }
    set(layout::BLOCKS, GEO_ARRAY);
    set(layout::SIGNATURE, SIGNATURE);
    w.push((GEO, geo));
    let mut array = vec![0u8; 0x4c];
    let mut set = |o: usize, v: u32| array[o..o + 4].copy_from_slice(&v.to_le_bytes());
    set(0x20, limits.allocations as u32);
    set(0x24, block::SIZE);
    set(0x2c, 0x6440_7440);
    set(0x34, n);
    set(0x38, n);
    set(0x3c, n);
    set(0x40, 1);
    set(0x44, ALLOCS);
    set(0x48, POOL_BITS);
    array[0x29] = 1;
    w.push((GEO_ARRAY, array));
    let mut allocs = vec![0u8; limits.allocations * block::SIZE as usize];
    for (i, &(start, units)) in POOL_BLOCKS.iter().enumerate() {
        let at = i * block::SIZE as usize;
        let i = i as u32;
        let words = [
            POOL_SALT,
            units,
            start,
            if i + 1 == n { NONE } else { POOL_SALT << 16 | (i + 1) },
            if i == 0 { NONE } else { POOL_SALT << 16 | (i - 1) },
            POOL_STAMP,
        ];
        allocs[at..at + 24].copy_from_slice(&bytes_of(&words));
    }
    w.push((ALLOCS, allocs));
    w.push((POOL_BITS, bytes_of(&[(1 << n) - 1])));
    w.push((POOL_BITS + 4, vec![0; 0x7c]));
}

/// Two unit squares side by side on `z = 0`, sharing the edge `x = 1`.
fn bsp_writes(w: &mut Writes) {
    let mut header = vec![0u32; 16];
    header[2..4].copy_from_slice(&[1, PLANES]);
    header[10..12].copy_from_slice(&[2, SURFS]);
    header[12..14].copy_from_slice(&[7, EDGES]);
    header[14..16].copy_from_slice(&[6, VERTS]);
    w.push((BSP, bytes_of(&header)));
    w.push((PLANES, bytes_of(&[0, 0, f(1.0), 0])));
    let surfaces: [[u16; 4]; 2] = [[0, 0, 0, 0], [0, 4, 0, 0]];
    w.push((SURFS, surfaces.iter().flatten().flat_map(|h| h.to_le_bytes()).collect()));
    const N: u16 = 0xffff;
    let edges: [[u16; 6]; 7] = [
        [0, 1, 1, N, 0, N],
        [1, 2, 2, 4, 0, 1],
        [2, 3, 3, N, 0, N],
        [3, 0, 0, N, 0, N],
        [1, 4, 5, N, 1, N],
        [4, 5, 6, N, 1, N],
        [5, 2, 1, N, 1, N],
    ];
    w.push((EDGES, edges.iter().flatten().flat_map(|h| h.to_le_bytes()).collect()));
    let points = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [2.0, 0.0], [2.0, 1.0]];
    let verts: Vec<u32> = points.iter().flat_map(|[x, y]| [f(*x), f(*y), 0, 0]).collect();
    w.push((VERTS, bytes_of(&verts)));
}

/// What a seeded case varies.
#[derive(Clone, Copy, Debug)]
struct Seeded {
    seed: u32,
    flags: u16,
    kind: u16,
    layer: u16,
    max_overlapping: u16,
    radius: [f32; 2],
    position: [f32; 2],
    scenario: bool,
    sequence: u32,
    skip_overlap: bool,
    allocates: bool,
}

impl Seeded {
    fn new(seed: u32) -> Self {
        let mut r = Rng::new(seed);
        let flags = [0u16, 0x100, 0x8, 0x28, 0x1, 0x103][r.next() as usize % 6];
        let lo = 0.05 + (r.next() % 40) as f32 / 100.0;
        Self {
            seed: r.next(),
            flags,
            kind: (r.next() % 4) as u16,
            layer: [2u16, 0, 3, 1][r.next() as usize % 4],
            max_overlapping: [0u16, 0, 2][r.next() as usize % 3],
            radius: [lo, lo + (r.next() % 30) as f32 / 100.0],
            position: [0.2 + (r.next() % 60) as f32 / 100.0, 0.2 + (r.next() % 60) as f32 / 100.0],
            scenario: r.next() % 5 == 0,
            sequence: [0xffff, 0][r.next() as usize % 2],
            skip_overlap: r.next() % 4 == 0,
            allocates: r.next() % 8 != 0,
        }
    }
}

/// The tags, the clock, the caller words, the stream word, the placement.
fn world_writes(w: &mut Writes, s: &Seeded) {
    bsp_writes(w);
    arena_writes(w);
    put(w, TAGS, TAG_TABLE);
    let mut table = vec![0u32; 12];
    table[4 + 2] = DECA;
    table[8 + 2] = BITM;
    w.push((TAG_TABLE, bytes_of(&table)));
    let mut deca = vec![0u8; 0xa8];
    let mut at = |o: usize, b: &[u8]| deca[o..o + b.len()].copy_from_slice(b);
    at(0, &s.flags.to_le_bytes());
    at(2, &s.kind.to_le_bytes());
    at(4, &s.layer.to_le_bytes());
    at(6, &s.max_overlapping.to_le_bytes());
    at(0xc, &NONE.to_le_bytes());
    at(0x10, &bytes_of(&[f(s.radius[0]), f(s.radius[1]), 0]));
    at(0x1c, &bytes_of(&[f(0.2), f(0.4), f(0.6), f(0.9), f(0.1), f(0.3)]));
    at(0x34, &bytes_of(&[f(5.0), f(10.0), f(1.0), f(2.0)]));
    at(0x8c, &BITM_DATUM.to_le_bytes());
    at(0xa4, &f(16.0).to_le_bytes());
    w.push((DECA, deca));
    let mut bitm = vec![0u8; 0x4c];
    bitm[0x3c..0x40].copy_from_slice(&1u32.to_le_bytes());
    bitm[0x40..0x44].copy_from_slice(&SEQS.to_le_bytes());
    bitm[0x44..0x48].copy_from_slice(&1u32.to_le_bytes());
    bitm[0x48..0x4c].copy_from_slice(&IMGS.to_le_bytes());
    w.push((BITM, bitm));
    w.push((SEQS, vec![0; 0x3c]));
    let mut image = vec![0u8; 0x74];
    image[4..6].copy_from_slice(&64u16.to_le_bytes());
    image[6..8].copy_from_slice(&32u16.to_le_bytes());
    image[0x50..0x54].copy_from_slice(&1u32.to_le_bytes());
    image[0x70..0x74].copy_from_slice(&0x7fff_ffffu32.to_le_bytes());
    w.push((IMGS, image));
    put(w, TEXTURE_STAMP, 5);
    put(w, TIME, TIME_RECORD);
    w.push((TIME_RECORD, bytes_of(&[1, f(1.0 / 30.0), 600])));
    w.push((HIT_WORDS, bytes_of(&[f(0.5), f(0.5), 0])));
    put(w, SITE, 1);
    put(w, STAMP, 77);
    put(w, RNG, RNG_RECORD);
    w.push((RNG_RECORD, bytes_of(&[0, s.seed])));
    let mut place = vec![0u32; 0x58 / 4];
    place[2] = f(s.position[0]);
    place[3] = f(s.position[1]);
    // Cluster 0 (`+0x20`), the plane `(0, 0, 1, 0)` (`+0x28`), surface 0.
    place[8] = 0xffff_0000;
    place[0x30 / 4] = f(1.0);
    place[0x50 / 4] = 0;
    w.push((PLACE, bytes_of(&place)));
    w.push((DIRECTION, bytes_of(&[f(0.6), f(0.8), 0])));
    w.push((FLOOD_EPOCH & !0xf, vec![0; 16]));
}

fn stack_args(s: &Seeded) -> [u32; 7] {
    [BSP, 0, DIRECTION, 0, u32::from(s.scenario), s.sequence, u32::from(s.skip_overlap)]
}

/// The typed side's memory the lifted RAM holds without a write: the pool
/// at its alias, and the stack down to the flood's frame.
fn typed_prepare(g: &mut FakeGuest) {
    g.map(POOL_ALIAS, 0x14000);
    g.map(STACK - 0xa000, 0xa000);
}

fn regs() -> Regs {
    Regs { ecx: DECA_DATUM, ebx: PLACE, ..Regs::default() }
}

/// A FakeGuest holding `w`, the stack and the pool's alias.
fn fake(w: &Writes) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0xa000, 0xa800);
    for (at, b) in w {
        g.put(*at, b);
    }
    typed_prepare(&mut g);
    g
}

/// A guest call's answer: none of these calls makes one.
fn answer(_: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
    Regs::default()
}

#[test]
fn a_gathered_arena_scatters_back_unchanged() {
    let mut w = Writes::new();
    arena_writes(&mut w);
    let mut g = fake(&w);
    let before = g.clone();
    let (arena, decals) = arena::gather(&g, true).unwrap().unwrap();
    arena::scatter(&mut g, &arena, &decals).unwrap();
    for (at, len) in [(HEADER, 0x4c), (BITS, 0x80), (DATA, 0x10000), (GROUP_BLOCK, 0x3c2c), (OWNERS, 0x1000)] {
        assert_eq!(g.bytes(at, len).unwrap(), before.bytes(at, len).unwrap(), "{at:#x}");
    }
}

#[test]
fn a_missing_arena_is_no_store() {
    let mut g = FakeGuest::new();
    g.map(DECALS & !0xfff, 0x1000);
    assert!(arena::gather(&g, false).unwrap().is_none());
}

/// A live record at slot `i` with the given chain word, its bit set.
fn live_record(g: &mut FakeGuest, i: u32, salt: u16, chain: u32) {
    let at = DATA + i * RECORD_SIZE as u32;
    g.put_u16(at, salt);
    g.put_u32(at + 0xa - 2, 0);
    g.put_u16(at + 0xa, 0xffff);
    g.put_u32(at + 0x30, NONE);
    g.put_u32(at + 0x34, NONE);
    g.put_u32(at + 0x3c, chain);
    let bits = g.u32(BITS).unwrap();
    g.put_u32(BITS, bits | 1 << i);
}

#[test]
fn a_deleted_chain_clears_its_salts_bits_and_count() {
    let mut w = Writes::new();
    arena_writes(&mut w);
    let mut g = fake(&w);
    live_record(&mut g, 0, 0xe564, 0xe565_0001);
    live_record(&mut g, 1, 0xe565, NONE);
    g.put_u32(HEADER + 0x38, 2).put_u32(HEADER + 0x3c, 2).put_u16(HEADER + 0x40, 0xe566);
    // Both on the unclustered list: 0 then 1.
    g.put_u32(DATA + 0x34, 0xe565_0001).put_u32(DATA + 0x40 + 0x30, 0xe564_0000);
    let unclustered = GROUP_BLOCK + 7 * 512 * 4;
    g.put_u32(unclustered, 0xe564_0000);
    let mut cpu = CpuAbi { eax: 0xe564_0000, ..CpuAbi::default() };
    assert_eq!(delete_chain(&mut cpu, &mut g).unwrap(), 0);
    assert_eq!(g.u16(DATA).unwrap(), 0);
    assert_eq!(g.u16(DATA + 0x40).unwrap(), 0);
    assert_eq!(g.u32(BITS).unwrap(), 0);
    assert_eq!(g.i32(HEADER + 0x3c).unwrap(), 0, "active");
    assert_eq!(g.i32(HEADER + 0x38).unwrap(), 0, "high water");
    assert_eq!(g.u32(unclustered).unwrap(), NONE);
}

#[test]
fn the_reset_writes_retails_empty_array() {
    let mut w = Writes::new();
    arena_writes(&mut w);
    let mut g = fake(&w);
    live_record(&mut g, 3, 0x9000, NONE);
    g.put_u32(HEADER + 0x38, 4).put_u32(HEADER + 0x3c, 1).put_u8(HEADER + 0x29, 0);
    let mut cpu = CpuAbi::default();
    assert_eq!(reset(&mut cpu, &mut g).unwrap(), 0);
    assert_eq!(g.u8(HEADER + 0x29).unwrap(), 1);
    assert_eq!(g.u16(HEADER + 0x40).unwrap(), 0xe564);
    assert_eq!((g.i32(HEADER + 0x38).unwrap(), g.i32(HEADER + 0x3c).unwrap()), (0, 0));
    assert_eq!(g.u16(DATA + 3 * 0x40).unwrap(), 0);
    assert_eq!(g.u32(BITS).unwrap(), 0);
    assert_eq!(g.u32(GROUP_BLOCK).unwrap(), NONE);
}

#[test]
fn the_eviction_test_reads_the_owners_flags() {
    let mut w = Writes::new();
    arena_writes(&mut w);
    let mut g = fake(&w);
    g.put_u32(OWNERS + 4 * 5, 0xe564_0002);
    g.put_u8(DATA + 2 * 0x40 + 2, 2);
    g.put_u32(STACK + 4, ALLOCATION);
    let mut cpu = CpuAbi { esp: STACK, ..CpuAbi::default() };
    assert_eq!(allocation_locked(&mut cpu, &mut g).unwrap(), 4);
    assert_eq!((cpu.eax, cpu.ecx, cpu.edx), (1, 0x80, HEADER));
    g.put_u8(DATA + 2 * 0x40 + 2, 4);
    allocation_locked(&mut cpu, &mut g).unwrap();
    assert_eq!(cpu.eax, 0);
}

#[test]
fn the_owner_callback_after_the_stores_release_changes_nothing() {
    let mut w = Writes::new();
    arena_writes(&mut w);
    let mut g = fake(&w);
    g.put_u32(STACK + 4, ALLOCATION);
    let before = g.clone();
    let mut cpu = CpuAbi { esp: STACK, ..CpuAbi::default() };
    assert_eq!(allocation_released(&mut cpu, &mut g).unwrap(), 4);
    assert_eq!(cpu.eax, NONE);
    assert_eq!(g.bytes(DATA, 0x10000).unwrap(), before.bytes(DATA, 0x10000).unwrap());
}

#[test]
fn the_pool_places_stamps_and_steps() {
    let mut w = Writes::new();
    arena_writes(&mut w);
    let mut g = fake(&w);
    // Slot 5 at unit 3, linked between the third and fourth block.
    let rec = ALLOCS + (ALLOCATION & 0xffff) * 24;
    let (b2, b3) = (POOL_SALT << 16 | 2, POOL_SALT << 16 | 3);
    g.put_u32(rec, ALLOCATION >> 16).put_u32(rec + 4, 1).put_u32(rec + 8, ALLOCATION_START);
    g.put_u32(rec + 0xc, b3).put_u32(rec + 0x10, b2).put_u32(rec + 0x14, POOL_STAMP - 1);
    g.put_u32(ALLOCS + 2 * 24 + 0xc, ALLOCATION).put_u32(ALLOCS + 3 * 24 + 0x10, ALLOCATION);
    g.put_u32(POOL_BITS, 0x3f).put_u32(GEO_ARRAY + 0x38, 6).put_u32(GEO_ARRAY + 0x3c, 6);
    {
        let m: &mut dyn GuestMemory = &mut g;
        let cell = std::cell::RefCell::new(m);
        let mut pool = world::GuestPool { mem: &cell, made: Some((ALLOCATION, 0x40)), orphans: Vec::new() };
        use sim_effects::decals::Allocator;
        assert_eq!(pool.allocate(0x40), ALLOCATION);
        assert_eq!(pool.allocate(0x40), NONE, "one allocation a step");
        assert_eq!(pool.offset(ALLOCATION), Some((ALLOCATION_START << SHIFT) as usize));
        assert_eq!(pool.vertex_space(ALLOCATION), Some((ALLOCATION_START << SHIFT) as usize));
        assert_eq!(pool.allocations(), [POOL_SALT << 16, POOL_SALT << 16 | 1, b2, b3, POOL_SALT << 16 | 4, ALLOCATION]);
        pool.release(ALLOCATION);
        pool.next_stamp();
        assert!(pool.orphans.is_empty());
        assert_eq!(pool.allocations().len(), 5);
    }
    assert_eq!(g.u32(rec + 0x14).unwrap(), POOL_STAMP, "the stamp before the step");
    assert_eq!(g.u16(rec).unwrap(), 0, "the slot freed");
    assert_eq!(g.u32(ALLOCS + 2 * 24 + 0xc).unwrap(), b3, "unlinked");
    assert_eq!(g.u32(ALLOCS + 3 * 24 + 0x10).unwrap(), b2);
    assert_eq!((g.u32(POOL_BITS).unwrap(), g.i32(GEO_ARRAY + 0x38).unwrap(), g.i32(GEO_ARRAY + 0x3c).unwrap()), (0x1f, 5, 5));
    assert_eq!(g.u32(GEO + 0x38).unwrap(), POOL_STAMP + 1);
    for k in 0..8 {
        assert_eq!(g.u32(GEO + 0x44 + 4 * k).unwrap(), 0x7fff_ffff);
    }
}

/// A whole call on the fake guest: its stack arguments read, no guest
/// call (the pool and its callbacks are Rust), and a decal it keeps whole
/// in the arena: live, a root in its bucket, owning its allocation, which
/// the pool placed in the first gap.
#[test]
fn a_call_builds_a_decal_into_the_arena() {
    let s = Seeded { layer: 2, scenario: false, allocates: true, max_overlapping: 0, flags: 0, ..Seeded::new(7) };
    let mut w = Writes::new();
    world_writes(&mut w, &s);
    let mut g = fake(&w);
    for (i, a) in stack_args(&s).iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *a);
    }
    let run = entry::testing::run(&add_chain_entry, g, Regs { esp: STACK, ..regs() }, answer);
    let ret = run.result.expect("the call returns");
    assert_eq!(ret.pop, 0x1c);
    assert!(run.calls.is_empty(), "{:x?}", run.calls.iter().map(|c| c.target).collect::<Vec<_>>());
    let g = run.guest;
    let rec = ALLOCS + (ALLOCATION & 0xffff) * 24;
    let owner = g.u32(OWNERS + 4 * (ALLOCATION & 0xffff)).unwrap();
    if owner == NONE {
        assert_eq!(g.u16(rec).unwrap(), 0, "an allocation no decal took is released");
        return;
    }
    assert_eq!(ret.eax & 0xff, 1, "emit allocates only for a gather that left polygons");
    assert_eq!(u32::from(g.u16(rec).unwrap()), ALLOCATION >> 16, "the block's salt");
    assert_eq!(g.u32(rec + 8).unwrap(), ALLOCATION_START, "the first gap");
    assert_eq!(g.u32(rec + 0x10).unwrap(), POOL_SALT << 16 | 2, "linked after the third block");
    assert_eq!(g.u32(ALLOCS + 2 * 24 + 0xc).unwrap(), ALLOCATION);
    let at = DATA + (owner & 0xffff) * RECORD_SIZE as u32;
    assert_eq!(u32::from(g.u16(at).unwrap()), owner >> 16, "the owner's salt");
    assert_eq!(g.u32(at + 4).unwrap(), ALLOCATION);
    assert_eq!(g.u32(at + 0x38).unwrap(), owner, "a root");
    assert_eq!(g.u32(BITS).unwrap() >> (owner & 31) & 1, 1, "its bit");
    assert!(g.i32(HEADER + 0x3c).unwrap() >= 1);
    let mode = u32::from(g.u8(at + 3).unwrap());
    let cluster = u32::from(g.u16(at + 0xa).unwrap());
    let mut h = g.u32(GROUP_BLOCK + 4 * (mode * 512 + cluster)).unwrap();
    let mut found = false;
    for _ in 0..0x400 {
        if h == NONE {
            break;
        }
        found |= h == owner;
        h = g.u32(DATA + (h & 0xffff) * RECORD_SIZE as u32 + 0x34).unwrap();
    }
    assert!(found, "the root is in its bucket (mode {mode}, cluster {cluster})");
    assert_eq!(g.u32(rec + 0x14).unwrap(), POOL_STAMP, "vertex space stamped");
}

#[test]
fn a_tag_of_none_builds_nothing() {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x100, 0x200);
    let run = entry::testing::run(&add_chain_entry, g, Regs { esp: STACK, ecx: NONE, ..Regs::default() }, answer);
    let ret = run.result.unwrap();
    assert_eq!((ret.eax & 0xff, ret.pop), (0, 0x1c));
    assert!(run.calls.is_empty());
}

#[test]
fn the_entries_replace_their_guest_bodies() {
    use hooks::{Base, Registry, Switches};
    let mut registry = Registry::new(Switches::defaults());
    registry.add(&crate::sim_native::SimNative::for_tests()).unwrap();
    let plan = registry.build(&Base).unwrap();
    for p in [
        &ADD_CHAIN,
        &REBUILD_OWNERS,
        &RESET,
        &DISPOSE_MAP,
        &PLACE_UNCLUSTERED,
        &UNPLACE_ALL,
        &FLUSH,
        &DROP_FLAGS,
        &UPDATE,
        &RELEASE_PERMANENT,
        &DELETE_CHAIN,
        &ALLOCATION_RELEASED,
        &ALLOCATION_LOCKED,
    ] {
        let implement = plan.chains[&p.base].implement.as_ref().unwrap_or_else(|| panic!("{}", p.name));
        assert_eq!(implement.label, LABEL, "{}", p.name);
        assert!(implement.replaces_guest(), "{}", p.name);
    }
}

// Against the lifted original (`H2_XBE`).

/// The lifted function at `point` from the given registers and memory, to
/// its return; `None` without the image.
fn lifted_leaf(point: u32, gpr: [u32; 8], xmm5: u32, writes: &Writes, stack: &[u32]) -> Option<(ir::interp::Cpu, ir::interp::FlatMemory)> {
    use lifted::code::step;
    let image = lifted::image::Image::get()?;
    let mut code = image.original();
    code.prime(point);
    let mut ram = image.ram.clone();
    for (at, b) in writes {
        assert!(ram.load(*at, b));
    }
    assert!(ram.load(STACK, &runtime::exec::HARNESS_EXIT.to_le_bytes()));
    for (i, a) in stack.iter().enumerate() {
        assert!(ram.load(STACK + 4 + 4 * i as u32, &a.to_le_bytes()));
    }
    let mut cpu = ir::interp::Cpu { eip: point, ..ir::interp::Cpu::default() };
    cpu.x87.control = 0x027f;
    cpu.gpr = gpr;
    cpu.gpr[4] = STACK;
    cpu.xmm[5] = u128::from(xmm5);
    let mut steps = 0;
    while cpu.eip != runtime::exec::HARNESS_EXIT {
        steps += 1;
        assert!(steps < 100_000, "{point:#x} ran past its steps at {:#x}", cpu.eip);
        step(&mut code, &mut cpu, &mut ram).unwrap_or_else(|e| panic!("{point:#x}: {e}"));
    }
    Some((cpu, ram))
}

fn ram_words<const N: usize>(ram: &ir::interp::FlatMemory, at: u32) -> [u32; N] {
    std::array::from_fn(|i| ram.read_u32(at + 4 * i as u32).unwrap())
}

const IN: u32 = 0x0060_0000;
const IN2: u32 = 0x0060_0100;
const OUT: u32 = 0x0060_0200;

fn fpu() -> Fpu {
    Fpu::new(ir::interp::MXCSR_DEFAULT, 0x027f)
}

/// A colour channel: mostly in `[0, 1]`, now and then outside or exact.
fn channel(r: &mut Rng) -> u32 {
    match r.next() % 10 {
        0 => 0,
        1 => f(1.0),
        2 => f(r.float()),
        _ => f((r.next() % 10_001) as f32 / 10_000.0),
    }
}

const CASES: u32 = 300;

#[test]
fn pack_vertex_word_is_the_lifted_leaf() {
    let mut r = Rng::new(1);
    for n in 0..CASES {
        let v = [channel(&mut r), channel(&mut r), channel(&mut r)];
        let w = vec![(IN, bytes_of(&v))];
        let Some((cpu, _)) = lifted_leaf(0x0018_0c60, [0, 0, IN, 0, 0, 0, 0, 0], 0, &w, &[]) else { return };
        let ours = sim_effects::decal_build::emit::pack_vertex_word(&mut fpu(), v);
        assert_eq!(ours, cpu.gpr[0], "case {n}: {v:x?}");
    }
}

#[test]
fn pack_colour_is_the_lifted_leaf() {
    let mut r = Rng::new(2);
    for n in 0..CASES {
        let c = [channel(&mut r), channel(&mut r), channel(&mut r)];
        let w = vec![(IN, bytes_of(&c))];
        let Some((cpu, _)) = lifted_leaf(0x0013_1ed0, [0; 8], 0, &w, &[IN]) else { return };
        let ours = sim_effects::decal_build::emit::pack_colour(&fpu(), c);
        assert_eq!(ours, cpu.gpr[0], "case {n}: {c:x?}");
    }
}

#[test]
fn normalise_is_the_lifted_leaf() {
    let mut r = Rng::new(3);
    for n in 0..CASES {
        let mut v = [f(r.float()), f(r.float()), f(r.float())];
        let w = vec![(IN, bytes_of(&v))];
        let Some((_, ram)) = lifted_leaf(0x0003_0bf0, [IN, 0, 0, 0, 0, 0, 0, 0], 0, &w, &[]) else { return };
        sim_effects::decal_build::emit::normalise(&mut fpu(), &mut v);
        assert_eq!(v, ram_words::<3>(&ram, IN), "case {n}");
    }
}

#[test]
fn rgb_to_hsv_is_the_lifted_leaf() {
    let mut r = Rng::new(4);
    for n in 0..CASES {
        let c = [channel(&mut r), channel(&mut r), channel(&mut r)];
        let w = vec![(IN, bytes_of(&c)), (OUT, vec![0; 12])];
        let Some((_, ram)) = lifted_leaf(0x0013_18d0, [0, IN, OUT, 0, 0, 0, 0, 0], 0, &w, &[]) else { return };
        let ours = sim_effects::decal_build::emit::rgb_to_hsv(&mut fpu().sse, c);
        assert_eq!(ours, ram_words::<3>(&ram, OUT), "case {n}: {c:x?}");
    }
}

#[test]
fn hsv_to_rgb_is_the_lifted_leaf() {
    let mut r = Rng::new(5);
    for n in 0..CASES {
        let hsv = [f((r.next() % 1000) as f32 / 1000.0), channel(&mut r), channel(&mut r)];
        let w = vec![(IN, bytes_of(&hsv)), (OUT, vec![0; 12])];
        let Some((_, ram)) = lifted_leaf(0x0013_1a00, [0, OUT, IN, 0, 0, 0, 0, 0], 0, &w, &[]) else { return };
        let ours = sim_effects::decal_build::emit::hsv_to_rgb(&mut fpu(), hsv);
        assert_eq!(ours, ram_words::<3>(&ram, OUT), "case {n}: {hsv:x?}");
    }
}

#[test]
fn interpolate_colour_is_the_lifted_leaf() {
    let mut r = Rng::new(6);
    for n in 0..CASES {
        let lo = [channel(&mut r), channel(&mut r), channel(&mut r)];
        let hi = [channel(&mut r), channel(&mut r), channel(&mut r)];
        let t = f((r.next() % 1001) as f32 / 1000.0);
        let mode = r.next() % 4;
        let w = vec![(IN, bytes_of(&lo)), (IN2, bytes_of(&hi)), (OUT, vec![0; 12])];
        let Some((_, ram)) = lifted_leaf(0x0013_1c20, [mode, IN, 0, 0, 0, 0, IN2, OUT], t, &w, &[]) else { return };
        let ours = sim_effects::decal_build::emit::interpolate_colour(&mut fpu(), mode, lo, hi, t);
        assert_eq!(ours, ram_words::<3>(&ram, OUT), "case {n}: mode {mode} {lo:x?} {hi:x?} t {t:#x}");
    }
}

/// `engine::sim_native::Memory` over a fake guest, for the
/// lightmap's view.
struct Fake(FakeGuest);

impl engine::sim_native::Memory for Fake {
    fn read_bytes(&self, addr: u32, dst: &mut [u8], _: u32) -> Result<(), runtime::GuestFault> {
        self.0.read(addr, dst).map_err(fault)
    }
    fn write_bytes(&mut self, addr: u32, src: &[u8], _: u32) -> Result<(), runtime::GuestFault> {
        self.0.write(addr, src).map_err(fault)
    }
}

/// An object's hit: the lifted sample answers AL 0 and writes no colour,
/// and the Rust one answers none.
#[test]
fn lightmap_sample_of_an_object_hit_is_the_lifted_leaf() {
    let mut r = Rng::new(7);
    for n in 0..20 {
        let object = (r.next() & 0x7fff_ffff) | 1;
        let hit = bytes_of(&[0, 0, object, 0, 0, 0, 0, 0]);
        let w = vec![(IN, hit.clone()), (OUT, vec![0x5a; 12])];
        let Some((cpu, ram)) = lifted_leaf(0x000d_16d0, [0, 0, 0, 0, 0, 0, IN, 0], 0, &w, &[OUT, 0]) else { return };
        assert_eq!(cpu.gpr[0] & 0xff, 0, "case {n}");
        assert_eq!(ram_words::<3>(&ram, OUT), [0x5a5a_5a5a; 3]);
        let mut g = FakeGuest::new();
        g.put(IN, &hit);
        let fake = Fake(g);
        let store = engine::sim_lightmap::Store::empty();
        let view = engine::sim_lightmap::View::new(&fake, &store);
        let ours = engine::sim_lightmap::sample::lightmap_sample(&view, IN);
        assert!(matches!(ours, Ok(None)), "case {n}: {ours:?}");
    }
}

/// The whole entry against the lifted island over seeded worlds, the
/// lifted side running the pool's `0x13d370`, `0x13d830` and their
/// callbacks: the callouts, AL, the arena, the owners, the pool's record,
/// blocks, bitmap and vertices, the stream word, the flood's epoch and
/// active byte.
#[test]
fn the_entry_is_the_lifted_island() {
    for seed in 0..64 {
        let s = Seeded::new(seed);
        let mut w = Writes::new();
        world_writes(&mut w, &s);
        if !s.allocates {
            // Priority 1's bound: every request fails at once.
            put(&mut w, GEO + 0x48, 1);
        }
        let offset = ALLOCATION_START << SHIFT;
        let space = Stub {
            effect: Some((ALLOCS + 5 * 24 + 0x14, POOL_STAMP)),
            ported_esi: Some(FRAME),
            ..Stub::new(VERTEX_SPACE, 0, 0, POOL + offset)
        };
        let shade = Stub { ported_esi: Some(FRAME), ..Stub::new(SHADE, 1, 4, 0) };
        let flood = Stub { effect: Some((FLOOD_LIST, 0xffff_0000)), ported_esi: Some(NONE), ..Stub::new(FLOOD, 5, 0x14, 1) };
        let stubs = [space, shade, flood];
        let watch = [
            (HEADER, 0x4c),
            (BITS, 0x80),
            (DATA, 0x10000),
            (GROUP_BLOCK, 0x3c2c),
            (OWNERS, 0x1000),
            (GEO, 0x70),
            (GEO_ARRAY, 0x4c),
            (ALLOCS, 6 * 24),
            (POOL_BITS, 0x80),
            (RNG_RECORD, 8),
            (FLOOD_EPOCH & !0xf, 16),
        ];
        let case = Case { point: ADD_CHAIN.base, writes: &w, regs: regs(), stack: &stack_args(&s), stubs: &stubs, watch: &watch };
        let compare = |ram: &ir::interp::FlatMemory, g: &FakeGuest| {
            let at = (POOL - ram.base) as usize;
            let lifted = &ram.bytes[at..at + 0x14000];
            let typed = g.bytes(POOL_ALIAS, 0x14000).unwrap();
            assert!(lifted == &typed[..], "seed {seed} ({s:?}): the pool's vertices");
        };
        let typed = Typed { prepare: &typed_prepare, compare: &compare };
        let name = format!("add_chain seed {seed} ({s:?})");
        if !crate::lifted_diff::check_typed(&name, &case, &add_chain_entry, 0xff, &typed) {
            return;
        }
    }
}

#[test]
fn the_seeded_worlds_vary() {
    let cases: Vec<Seeded> = (0..64).map(Seeded::new).collect();
    assert!(cases.iter().any(|s| s.layer < 2), "a shaded layer");
    assert!(cases.iter().any(|s| s.scenario));
    assert!(cases.iter().any(|s| !s.allocates));
    assert!(cases.iter().any(|s| s.flags & 0x8 != 0), "a turned decal");
    assert!(cases.iter().any(|s| s.radius[1] + s.position[0] > 1.0), "a decal across the shared edge");
}
