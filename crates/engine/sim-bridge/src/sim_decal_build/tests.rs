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
use guest_layout::tags::{TAG_ENTRIES_GLOBAL, entry_layout};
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
    let blocks: Vec<(u32, u32, u32)> = POOL_BLOCKS.iter().map(|&(start, units)| (start, units, POOL_STAMP)).collect();
    pool_writes(w, &blocks);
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
/// [`POOL_BITS`]: `blocks` (first unit, units, stamp) in slots from 0,
/// linked in that order.
fn pool_writes(w: &mut Writes, blocks: &[(u32, u32, u32)]) {
    use sim_effects::page_pool::{SIGNATURE, STAMP_MAX, block, layout};
    let limits = DecalLimits::RETAIL;
    let n = blocks.len() as u32;
    let mut geo = vec![0u8; 0x70];
    let mut set = |o: u32, v: u32| geo[o as usize..o as usize + 4].copy_from_slice(&v.to_le_bytes());
    set(layout::RELEASED, ALLOCATION_RELEASED.base);
    set(layout::LOCKED, ALLOCATION_LOCKED.base);
    set(layout::UNITS, limits.pool_units() as u32);
    set(layout::SHIFT, SHIFT);
    set(layout::STAMP, POOL_STAMP);
    set(layout::FIRST, if n == 0 { NONE } else { POOL_SALT << 16 });
    set(layout::LAST, if n == 0 { NONE } else { POOL_SALT << 16 | (n - 1) });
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
    for (i, &(start, units, stamp)) in blocks.iter().enumerate() {
        let at = i * block::SIZE as usize;
        let i = i as u32;
        let words = [
            POOL_SALT,
            units,
            start,
            if i + 1 == n { NONE } else { POOL_SALT << 16 | (i + 1) },
            if i == 0 { NONE } else { POOL_SALT << 16 | (i - 1) },
            stamp,
        ];
        allocs[at..at + 24].copy_from_slice(&bytes_of(&words));
    }
    w.push((ALLOCS, allocs));
    w.push((POOL_BITS, bytes_of(&[(1 << n) - 1])));
    w.push((POOL_BITS + 4, vec![0; 0x7c]));
}

/// Two unit squares side by side on `z = 0`, sharing the edge `x = 1`.
fn bsp_writes(w: &mut Writes) {
    // The empty blocks point at the header: `wide_floor`'s image starts
    // there, and a read at 0 faults in it even for no bytes.
    let mut header: Vec<u32> = (0..16).map(|k| if k % 2 == 1 { BSP } else { 0 }).collect();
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
    put(w, TAG_ENTRIES_GLOBAL, TAG_TABLE);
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
fn decal_and_bitmap_lookups_preserve_absent_tags_and_word_faults() {
    let mut g = FakeGuest::new();
    let fault = |addr| Some(MemFault { addr, len: 4, write: false });
    assert!(matches!(world::read_decal_tag(&g, NONE), Ok(None)));
    assert!(matches!(world::read_bitmap(&g, NONE), Ok(None)));
    assert_eq!(world::read_decal_tag(&g, DECA_DATUM).err(), fault(TAG_ENTRIES_GLOBAL));

    g.put_u32(TAG_ENTRIES_GLOBAL, TAG_TABLE);
    let decal = entry_layout::data_field(TAG_TABLE, DECA_DATUM);
    let bitmap = entry_layout::data_field(TAG_TABLE, BITM_DATUM);
    assert_eq!(world::read_bitmap(&g, BITM_DATUM).err(), fault(bitmap));
    g.put_u32(decal, 0).put_u32(bitmap, 0);
    assert!(matches!(world::read_decal_tag(&g, DECA_DATUM), Ok(None)));
    assert!(matches!(world::read_bitmap(&g, BITM_DATUM), Ok(None)));

    // Only the second radius word is off the page. A single array read
    // would fault at +0x10 with length 8 instead of +0x14 with length 4.
    let end = DECA + 0x1000;
    g.map(DECA, 0x1000).put_u32(decal, end - 0x14);
    assert_eq!(world::read_decal_tag(&g, DECA_DATUM).err(), fault(end));
}

#[test]
fn bitmap_sprites_read_the_registration_words_before_the_images() {
    let mut g = FakeGuest::new();
    let end = SEQS + 0x1000;
    let sprite = end - 0x1c;
    let images = end + 0x1000;
    g.put_u32(TAG_ENTRIES_GLOBAL, TAG_TABLE)
        .put_u32(entry_layout::data_field(TAG_TABLE, BITM_DATUM), BITM)
        .put_u32(BITM + 0x3c, 1)
        .put_u32(BITM + 0x40, SEQS)
        .put_u32(BITM + 0x44, 1)
        .put_u32(BITM + 0x48, images)
        .put_u32(SEQS + 0x34, 1)
        .put_u32(SEQS + 0x38, sprite)
        .put_u16(sprite, u16::MAX)
        .put_u32(sprite + 0x18, f(0.25));
    let fault = |addr, len| Some(MemFault { addr, len, write: false });
    assert_eq!(world::read_bitmap(&g, BITM_DATUM).err(), fault(end, 4));
    g.put_u32(end, f(0.75));
    assert_eq!(world::read_bitmap(&g, BITM_DATUM).err(), fault(images + 4, 2));
    g.put_u32(images + 4, 64 | 32 << 16);
    let bitmap = world::read_bitmap(&g, BITM_DATUM).unwrap().unwrap();
    let sprite = &bitmap.sequences[0].sprites[0];
    assert_eq!(sprite.image, -1);
    assert_eq!(sprite.registration, [f(0.25), f(0.75)]);
    assert_eq!((bitmap.images[0].width, bitmap.images[0].height), (64, 32));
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
    assert!(logging::gap::carry_on(|| arena::gather(&g, false)).unwrap().is_none(), "a gap, carried on from");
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
        assert_eq!(logging::gap::carry_on(|| pool.allocate(0x40)), NONE, "one allocation a step: a gap");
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
        &points::DECALS_INITIALIZE,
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
        if !island(&format!("add_chain seed {seed} ({s:?})"), &s, &w, ALLOCATION, ALLOCATION_START) {
            return;
        }
    }
}

/// The island over a full pool: four old roots own every unit, so the
/// allocation evicts the first block (its root's chain deleted by
/// `0x43820`) and takes its units. Deleting slot 0 lowers the scan cursor
/// from 4 to 0 (`0x16baa4`), so `0x16b843` reuses slot 0 with salt 1.
#[test]
fn an_allocation_from_a_full_pool_evicts_as_the_lifted_island() {
    for seed in 0..16 {
        let s = Seeded { allocates: true, ..Seeded::new(seed) };
        let mut w = Writes::new();
        world_writes(&mut w, &s);
        let roots: Vec<Root> = (0..4)
            .map(|k| Root { units: 0x140, stale: true, pieces: (k % 2) as u8, ..Root::plain(k as u32) })
            .collect();
        store_writes(&mut w, &roots, POOL_STAMP);
        if !island(&format!("add_chain full pool seed {seed} ({s:?})"), &s, &w, 0x0001_0000, 0) {
            return;
        }
    }
}

/// One `add_chain` call against the lifted island; the allocation the
/// pool makes, if any, is `allocation` at unit `start`. False without the
/// image.
fn island(name: &str, s: &Seeded, w: &Writes, allocation: u32, start: u32) -> bool {
    use guest_layout::datum::layout::NEXT_SALT;
    use sim_effects::page_pool::block;

    // 0x439dc..0x43a01 stamps the block indexed by the low half of EAX.
    let rec = ALLOCS + (allocation & 0xffff) * block::SIZE;
    let space = Stub {
        effect: Some((rec + block::STAMP, POOL_STAMP)),
        ported_esi: Some(FRAME),
        ..Stub::new(VERTEX_SPACE, 0, 0, POOL + (start << SHIFT))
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
    let case = Case { point: ADD_CHAIN.base, writes: w, regs: regs(), stack: &stack_args(s), stubs: &stubs, watch: &watch };
    let compare = |ram: &ir::interp::FlatMemory, g: &FakeGuest| {
        // Check the stub's placement against the actual block when setup
        // and the pool accepted the request. Both sides compare all six slots.
        let salt = (allocation >> 16) as u16;
        if g.u16(GEO_ARRAY + NEXT_SALT).unwrap() != salt {
            assert_eq!(g.u16(rec).unwrap(), salt, "{name}: vertex-space slot");
            assert_eq!(g.u32(rec + block::START).unwrap(), start, "{name}: vertex-space unit");
        }
        let at = (POOL - ram.base) as usize;
        let lifted = &ram.bytes[at..at + 0x14000];
        let typed = g.bytes(POOL_ALIAS, 0x14000).unwrap();
        assert!(lifted == &typed[..], "{name}: the pool's vertices");
    };
    let typed = Typed { prepare: &typed_prepare, compare: &compare };
    crate::lifted_diff::check_typed(name, &case, &add_chain_entry, 0xff, &typed)
}

/// An arena that gathers for setup but not for emit (the pool's units are
/// not retail's, which only emit's gather checks): the allocation the
/// entry made goes back through the pool, its owner callback answered in
/// Rust, with no guest call.
#[test]
fn an_allocation_emit_cannot_take_goes_back_to_the_pool() {
    let s = Seeded { layer: 2, scenario: false, allocates: true, max_overlapping: 0, flags: 0, ..Seeded::new(7) };
    let mut w = Writes::new();
    world_writes(&mut w, &s);
    let mut g = fake(&w);
    g.put_u32(GEO + 0x30, 0x4ff);
    for (i, a) in stack_args(&s).iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *a);
    }
    // The pool not retail's shape is a gap: the gather carries on without the vertices.
    let run = logging::gap::carry_on(|| entry::testing::run(&add_chain_entry, g, Regs { esp: STACK, ..regs() }, answer));
    let ret = run.result.expect("the call returns");
    assert_eq!((ret.eax & 0xff, ret.pop), (1, 0x1c), "the gather left polygons");
    assert!(run.calls.is_empty());
    let g = run.guest;
    assert_eq!(g.u16(GEO_ARRAY + 0x40).unwrap(), 2, "a salt taken: the allocation was made");
    assert_eq!(g.u16(ALLOCS + 5 * 24).unwrap(), 0, "and released");
    assert_eq!(g.u32(POOL_BITS).unwrap(), 0x1f);
    assert_eq!(g.u32(ALLOCS + 2 * 24 + 0xc).unwrap(), POOL_SALT << 16 | 3, "unlinked");
    assert_eq!(g.u32(OWNERS + 4 * 5).unwrap(), NONE);
    assert_eq!(g.i32(HEADER + 0x3c).unwrap(), 0, "no record made");
}

// The lifecycle entries against the lifted ones, over seeded stores.

const KEPT: u8 = 1;
const PERMANENT: u8 = 2;
/// The present tick, and the salt of the slot-0 record.
const NOW: u32 = 600;
const STORE_SALT: u32 = 0x9000;

/// One root of a seeded store: its record, its pieces (each on the root's
/// chain, in the root's bucket) and its block of the pool.
#[derive(Clone, Copy, Debug)]
struct Root {
    flags: u8,
    pieces: u8,
    units: u32,
    /// Ticks since it was made.
    age: u32,
    lifetime: f32,
    decay: f32,
    colour: u32,
    /// Its block's stamp is older than the pool's.
    stale: bool,
    mode: u8,
    cluster: u16,
}

impl Root {
    fn plain(k: u32) -> Self {
        Root { flags: 0, pieces: 0, units: 1, age: 10, lifetime: 0.0, decay: 0.0, colour: 0x80ff_ffff ^ k, stale: false, mode: 0, cluster: 0xffff }
    }

    fn seeded(r: &mut Rng) -> Self {
        Root {
            flags: [0, 0, KEPT, PERMANENT, KEPT | PERMANENT][r.next() as usize % 5],
            pieces: (r.next() % 3) as u8,
            units: 1 + r.next() % 0x40,
            age: r.next() % 400,
            lifetime: [0.0, 1.0, 5.0, 10.0, f32::NAN, 20.0][r.next() as usize % 6],
            decay: [0.0, 0.5, 2.0, 8.0][r.next() as usize % 4],
            colour: r.next(),
            stale: r.next() % 2 == 0,
            mode: (r.next() % 4) as u8,
            cluster: [0xffff, 0, 3, 0x1ff][r.next() as usize % 4],
        }
    }
}

fn store_handle(slot: u32) -> u32 {
    (STORE_SALT + slot) << 16 | slot
}

/// The arena, the owners, the pool and the clock for `roots`: each root
/// then its pieces in consecutive slots, each bucket linked in slot order,
/// root `k` owning block `k`.
fn store_writes(w: &mut Writes, roots: &[Root], pool_stamp: u32) {
    // Every record: (root index, is a piece).
    let mut slots: Vec<(usize, bool)> = Vec::new();
    let mut root_slot = Vec::new();
    for (k, r) in roots.iter().enumerate() {
        root_slot.push(slots.len() as u32);
        slots.push((k, false));
        for _ in 0..r.pieces {
            slots.push((k, true));
        }
    }
    let n = slots.len() as u32;
    assert!(n <= 32);
    let mut data = vec![0u8; 0x400 * RECORD_SIZE];
    let (mut kept, mut permanent) = (0u32, 0u32);
    let mut heads: std::collections::BTreeMap<usize, Vec<u32>> = std::collections::BTreeMap::new();
    for (s, &(k, piece)) in slots.iter().enumerate() {
        let s = s as u32;
        let r = roots[k];
        let flags = if piece { 0 } else { r.flags };
        kept += u32::from(flags & KEPT != 0);
        permanent += u32::from(flags & PERMANENT != 0);
        let chain = match slots.get(s as usize + 1) {
            Some(&(k2, true)) if k2 == k => store_handle(s + 1),
            _ => NONE,
        };
        let at = s as usize * RECORD_SIZE;
        let rec = &mut data[at..at + RECORD_SIZE];
        rec[0..2].copy_from_slice(&((STORE_SALT + s) as u16).to_le_bytes());
        rec[2] = flags;
        rec[3] = r.mode;
        rec[4..8].copy_from_slice(&(POOL_SALT << 16 | k as u32).to_le_bytes());
        rec[0xa..0xc].copy_from_slice(&r.cluster.to_le_bytes());
        rec[0x18..0x1c].copy_from_slice(&NOW.wrapping_sub(r.age).to_le_bytes());
        rec[0x1c..0x20].copy_from_slice(&r.lifetime.to_bits().to_le_bytes());
        rec[0x20..0x24].copy_from_slice(&r.decay.to_bits().to_le_bytes());
        rec[0x24..0x28].copy_from_slice(&(r.colour ^ s).to_le_bytes());
        rec[0x2a..0x2c].copy_from_slice(&1u16.to_le_bytes());
        rec[0x38..0x3c].copy_from_slice(&store_handle(root_slot[k]).to_le_bytes());
        rec[0x3c..0x40].copy_from_slice(&chain.to_le_bytes());
        let bucket = if r.cluster == 0xffff { 0xe00 } else { usize::from(r.mode) * 512 + usize::from(r.cluster) };
        heads.entry(bucket).or_default().push(s);
    }
    let mut groups = Decals::new(DecalLimits::RETAIL);
    groups.reset();
    let mut groups = groups.groups_to_guest();
    for (&bucket, list) in &heads {
        groups[bucket * 4..bucket * 4 + 4].copy_from_slice(&store_handle(list[0]).to_le_bytes());
        for (i, &s) in list.iter().enumerate() {
            let at = s as usize * RECORD_SIZE;
            let prev = if i == 0 { NONE } else { store_handle(list[i - 1]) };
            let next = list.get(i + 1).map_or(NONE, |&t| store_handle(t));
            data[at + 0x30..at + 0x34].copy_from_slice(&prev.to_le_bytes());
            data[at + 0x34..at + 0x38].copy_from_slice(&next.to_le_bytes());
        }
    }
    groups[0x3804..0x3808].copy_from_slice(&kept.to_le_bytes());
    groups[0x3808..0x380c].copy_from_slice(&permanent.to_le_bytes());
    let mut header = vec![0u8; 0x4c];
    header[..6].copy_from_slice(b"decals");
    header[0x20..0x24].copy_from_slice(&0x400u32.to_le_bytes());
    header[0x24..0x28].copy_from_slice(&0x40u32.to_le_bytes());
    header[0x29] = 1;
    header[0x2c..0x30].copy_from_slice(&0x6440_7440u32.to_le_bytes());
    for o in [0x34, 0x38, 0x3c] {
        header[o..o + 4].copy_from_slice(&n.to_le_bytes());
    }
    header[0x40..0x42].copy_from_slice(&((STORE_SALT + n) as u16).to_le_bytes());
    header[0x44..0x48].copy_from_slice(&DATA.to_le_bytes());
    header[0x48..0x4c].copy_from_slice(&BITS.to_le_bytes());
    w.push((HEADER, header));
    let mut bits = vec![0u8; 0x80];
    bits[..4].copy_from_slice(&((1u64 << n) - 1).to_le_bytes()[..4]);
    w.push((BITS, bits));
    w.push((DATA, data));
    w.push((GROUP_BLOCK, groups));
    let mut owners = vec![0xffu8; 0x1000];
    for (k, &s) in root_slot.iter().enumerate() {
        owners[4 * k..4 * k + 4].copy_from_slice(&store_handle(s).to_le_bytes());
    }
    w.push((OWNERS, owners));
    put(w, DECALS, HEADER);
    put(w, GROUPS, GROUP_BLOCK);
    put(w, GEOMETRY, GEO);
    let mut start = 0;
    let blocks: Vec<(u32, u32, u32)> = roots
        .iter()
        .map(|r| {
            let b = (start, r.units, if r.stale { POOL_STAMP - 3 } else { POOL_STAMP });
            start += r.units;
            b
        })
        .collect();
    assert!(start <= 0x500);
    pool_writes(w, &blocks);
    put(w, GEO + sim_effects::page_pool::layout::STAMP, pool_stamp);
    put(w, STREAM, STREAM_HEADER);
    put(w, STREAM_HEADER + 4, POOL);
    put(w, TIME, TIME_RECORD);
    w.push((TIME_RECORD, bytes_of(&[1, f(1.0 / 30.0), NOW])));
}

fn update_entry(cx: Cx) -> EntryFuture {
    Box::pin(super::entry::update(cx, ENV))
}
fn flush_entry(cx: Cx) -> EntryFuture {
    Box::pin(super::entry::flush(cx))
}
fn dispose_entry(cx: Cx) -> EntryFuture {
    Box::pin(super::entry::dispose_map(cx))
}

/// The tick update `0x17d690`, the flush `0x17d520` and the map's end
/// `0x17d330` against the lifted ones (their stamp step, root update,
/// lifetime step, the pool's releases, the owner callback `0x43820` and the
/// chain delete `0x17d810` all lifted) over seeded stores: the arena, the
/// owners, the pool's record, blocks and bitmap. A seed in four takes the
/// pool's stamp to its ceiling, so the step renumbers.
#[test]
fn the_lifecycle_entries_are_the_lifted_ones() {
    let entries: [(&str, u32, &entry::EntryFn); 3] =
        [("update", UPDATE.base, &update_entry), ("flush", FLUSH.base, &flush_entry), ("map end", DISPOSE_MAP.base, &dispose_entry)];
    for seed in 0..48u32 {
        let mut r = Rng::new(seed);
        let roots: Vec<Root> = (0..1 + r.next() % 7).map(|_| Root::seeded(&mut r)).collect();
        let stamp = if seed % 4 == 3 { sim_effects::page_pool::STAMP_MAX } else { POOL_STAMP };
        let mut w = Writes::new();
        store_writes(&mut w, &roots, stamp);
        let watch = [
            (HEADER, 0x4c),
            (BITS, 0x80),
            (DATA, 0x10000),
            (GROUP_BLOCK, 0x3c2c),
            (OWNERS, 0x1000),
            (GEO, 0x70),
            (GEO_ARRAY, 0x4c),
            (ALLOCS, 8 * 24),
            (POOL_BITS, 0x80),
        ];
        let (what, point, entry) = entries[seed as usize % 3];
        let case = Case { point, writes: &w, regs: Regs::default(), stack: &[], stubs: &[], watch: &watch };
        let compare = |_: &ir::interp::FlatMemory, _: &FakeGuest| {};
        let typed = Typed { prepare: &typed_prepare, compare: &compare };
        let name = format!("{what} seed {seed} ({roots:?})");
        if !crate::lifted_diff::check_typed(&name, &case, entry, 0, &typed) {
            return;
        }
    }
}

/// The seeded stores reach what the lifecycle is for.
#[test]
fn the_seeded_stores_vary() {
    let mut r = Rng::new(1);
    let roots: Vec<Root> = (0..200).map(|_| Root::seeded(&mut r)).collect();
    assert!(roots.iter().any(|x| x.flags & PERMANENT != 0));
    assert!(roots.iter().any(|x| x.flags == KEPT && x.pieces > 0));
    assert!(roots.iter().any(|x| x.lifetime > 0.0 && x.age as f32 / 30.0 >= x.lifetime), "one past its lifetime");
    assert!(roots.iter().any(|x| x.decay > 0.0 && x.lifetime > x.age as f32 / 30.0 && x.lifetime - x.age as f32 / 30.0 < x.decay), "one fading");
    let mut w = Writes::new();
    store_writes(&mut w, &roots[..7], POOL_STAMP);
    let g = fake(&w);
    let (_, decals) = arena::gather(&g, true).unwrap().expect("the seeded store gathers");
    assert_eq!(decals.records().iter().filter(|r| r.live()).count(), 7 + roots[..7].iter().map(|x| x.pieces as usize).sum::<usize>());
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

// Init `0x17d220` against the lifted one, which runs `0x124700` and
// `0x163ba0` for real where the typed entry takes the game-state arena in
// Rust (`guest_layout::game_state::allocate`): the arena words, the CRC
// register and its table are compared at the end. `0x43890` is a stub, and
// so is another allocator's function, which the typed entry still calls.
// `0x16b5f0` is lifted on one side and `DatumArray::initialize_contiguous`
// on the other.

const INIT_ALLOCATOR: u32 = 0x006a_0000;
const INIT_VTABLE: u32 = 0x006a_0010;
/// The record array another allocator answers, and the idle block the
/// null case watches.
const INIT_ARRAY: u32 = 0x006b_0000;
const INIT_ARENA: u32 = 0x006d_0000;
const INIT_USED: u32 = 0x124;
const INIT_CRC: u32 = 0x5a5a_1234;
/// A slot-0 function that is not the game-state allocator's.
const INIT_OTHER_ALLOCATOR: u32 = 0x0012_4a00;
const JUNK: u32 = 0xdead_beef;

/// Whose function the allocator's vtable names, and what the arena holds.
#[derive(Clone, Copy)]
enum InitArena {
    /// The game-state allocator over the arena at `INIT_ARENA + INIT_USED`.
    Game,
    /// The same with an arena at address 0, so the first block is null.
    GameNull,
    /// Another allocator, which answers `INIT_ARRAY`; the groups still come
    /// from the game-state arena.
    Other,
}

fn init_entry(cx: Cx) -> EntryFuture {
    Box::pin(super::init::initialize(cx))
}

fn init_case(name: &str, arena: InitArena) {
    use guest_layout::game_state::{ALLOCATE_ENTRY, CRC_TABLE, CRC_TABLE_READY};
    use guest_layout::global::{GAME_STATE_BASE, GAME_STATE_CRC, GAME_STATE_USED};

    use super::init::{POOL_MAKE, RECORDS};
    let (base, used) = if matches!(arena, InitArena::GameNull) { (0, 0) } else { (INIT_ARENA, INIT_USED) };
    let array = match arena {
        InitArena::Game => INIT_ARENA + INIT_USED,
        InitArena::GameNull | InitArena::Other => INIT_ARRAY,
    };
    let slot_zero = if matches!(arena, InitArena::Other) { INIT_OTHER_ALLOCATOR } else { ALLOCATE_ENTRY };
    let mut w = Writes::new();
    put(&mut w, sim_objects::pool_setup::ALLOCATOR, INIT_ALLOCATOR);
    put(&mut w, INIT_ALLOCATOR, INIT_VTABLE);
    put(&mut w, INIT_VTABLE, slot_zero);
    w.push((RECORDS.name, b"decals\0\0".to_vec()));
    w.push((array, (0..RECORDS.arena_bytes()).map(|i| i.wrapping_mul(7).wrapping_add(3) as u8).collect()));
    put(&mut w, DECALS, JUNK);
    put(&mut w, GROUPS, JUNK);
    put(&mut w, GAME_STATE_BASE.base, base);
    put(&mut w, GAME_STATE_USED.base, used);
    put(&mut w, GAME_STATE_CRC.base, INIT_CRC);
    // The checksum's table, not yet built: both sides build it.
    w.push((CRC_TABLE_READY, vec![0]));
    w.push((CRC_TABLE, vec![0; 0x400]));
    let other = Stub::new(INIT_OTHER_ALLOCATOR, 1, 4, INIT_ARRAY);
    let pool = Stub::new(POOL_MAKE, 0, 0, 0x4389);
    let stubs: Vec<Stub> = if matches!(arena, InitArena::Other) { vec![other, pool] } else { vec![pool] };
    let watch = [
        (array, RECORDS.arena_bytes()),
        (DECALS, 4),
        (GROUPS, 4),
        (GAME_STATE_USED.base, 4),
        (GAME_STATE_CRC.base, 4),
        // The size word the group block's checksum is fed from.
        (STACK - 4, 4),
        (CRC_TABLE_READY, 1),
        (CRC_TABLE, 0x400),
    ];
    let regs = Regs { eax: JUNK, ecx: JUNK, edx: JUNK, ebx: JUNK, esi: JUNK, edi: JUNK, ebp: JUNK, ..Regs::default() };
    let case = Case { point: points::DECALS_INITIALIZE.base, writes: &w, regs, stack: &[], stubs: &stubs, watch: &watch };
    crate::lifted_diff::check(name, &case, &init_entry);
}

#[test]
fn init_makes_what_the_lifted_one_makes() {
    init_case("17d220", InitArena::Game);
}

/// No array: `[0x4ea950]` 0, and the group block and the pool still made.
#[test]
fn init_with_no_array_is_the_lifted_one() {
    init_case("17d220 null allocation", InitArena::GameNull);
}

/// An allocator whose slot 0 is not the game-state one is called, with the
/// registers retail passes; the group block still comes from the arena.
#[test]
fn init_calls_an_allocator_that_is_not_the_game_states() {
    init_case("17d220 other allocator", InitArena::Other);
}

/// Init calls the vertex pool's maker by name; the arena's allocator and
/// checksum are Rust's.
#[test]
fn init_declares_only_the_vertex_pool() {
    assert_eq!(super::init::GUEST_CALLS, [super::init::POOL_MAKE]);
}

/// Init's record array is retail's: `0x100cc` bytes, as `0x17d22b` pushes.
#[test]
fn init_asks_for_retails_bytes() {
    assert_eq!(super::init::RECORDS.arena_bytes(), 0x100cc);
    assert_eq!(DecalLimits::RETAIL.groups_bytes(), 0x3c2c);
}

// The builder's world on a wide map: the two-square floor of `bsp_writes`
// as a wide level (decoded from its guest records, widened, encoded as a
// `wgeo` collision block and added as the loader adds one), so every read
// can be held against the guest BSP it came from.

/// The pointer of the wide BSP's empty header: unmapped, so a guest read of
/// it faults.
const BSP_WIDE: u32 = 0x0077_0000;

/// The floor as a level of one wide BSP named [`BSP_WIDE`].
fn wide_floor() -> sim_collision::wide_level::WideLevel {
    use sim_collision::Bsp;
    use sim_collision::synth::{CONSTS, Image};
    let mut w = Writes::new();
    bsp_writes(&mut w);
    let mut img = Image::new(BSP, 0x5000);
    for (at, b) in &w {
        img.put(*at, b);
    }
    let header = Bsp::read_header(&img, BSP).expect("the floor's header");
    let bsp = Bsp::decode(&img, BSP, header, &CONSTS).expect("the floor decodes");
    let wide = bsp.wide(&img).expect("the floor widens");
    let block = sim_collision::bsp::encode_collision(&[wide]);
    let mut level = sim_collision::wide_level::WideLevel::new();
    let limits = sim_collision::bsp::wide::past_caps::LIMITS;
    level.add_block(&block, &limits, &CONSTS, &[BSP_WIDE]).expect("the block adds");
    level
}

fn world_over<'c, 'm>(mem: &'c std::cell::RefCell<&'m mut dyn GuestMemory>, wide: Option<world::Wide>) -> world::GuestWorld<'c, 'm> {
    world::GuestWorld {
        mem,
        bsp: BSP,
        bitmaps: HashMap::new(),
        asked: std::cell::Cell::new(None),
        services: TEST,
        flood_esp: 0,
        shade_esp: 0,
        placement_at: PLACE,
        mxcsr: ENV.mxcsr,
        x87_control: ENV.x87_control,
        flood_declined: std::cell::Cell::new(false),
        wide,
    }
}

/// Every surface, edge, vertex and plane the builder reads, and each
/// surface's ring, are the same from the wide BSP as from the guest's.
#[test]
fn the_wide_world_reads_what_the_guest_bsp_holds() {
    use sim_effects::decal_build::{DecalWorld, EdgeId, PlaneId, SurfaceId, VertexId};
    let level = wide_floor();
    let wide = world::Wide { id: 0, bsp: level.bsp(0).unwrap().clone(), edges: level.edges(0).unwrap().clone() };
    let mut w = Writes::new();
    bsp_writes(&mut w);
    let mut g = fake(&w);
    let mut empty = FakeGuest::new();
    let guest_mem = std::cell::RefCell::new(&mut g as &mut dyn GuestMemory);
    let wide_mem = std::cell::RefCell::new(&mut empty as &mut dyn GuestMemory);
    let guest = world_over(&guest_mem, None);
    let wide = world_over(&wide_mem, Some(wide));
    assert_eq!((guest.edge_count(), wide.edge_count()), (7, 7));
    for i in 0..3 {
        assert_eq!(wide.surface(SurfaceId::new(i)), guest.surface(SurfaceId::new(i)), "surface {i}");
        let (mut a, mut b) = (Vec::new(), Vec::new());
        assert_eq!(wide.surface_vertices(SurfaceId::new(i), &mut a), guest.surface_vertices(SurfaceId::new(i), &mut b));
        assert_eq!(a, b, "surface {i}'s ring");
    }
    for i in 0..8 {
        assert_eq!(wide.edge(EdgeId::new(i)), guest.edge(EdgeId::new(i)), "edge {i}");
    }
    for i in 0..7 {
        assert_eq!(wide.vertex(VertexId::new(i)), guest.vertex(VertexId::new(i)), "vertex {i}");
    }
    for i in 0..2 {
        assert_eq!(wide.plane(PlaneId::new(i)), guest.plane(PlaneId::new(i)), "plane {i}");
    }
    assert!(wide.surface(SurfaceId::new(1)).is_some());
    assert!(wide.surface(SurfaceId::new(2)).is_none(), "past the BSP");
}

/// The whole call twice from one memory: over the guest BSP, and on a wide
/// map, where the call names the wide BSP's empty header, the placement
/// holds no surface word, and its seed is the hit J kept for the record.
/// Both build the same decal: the arena, the owners, the pool's blocks and
/// vertices match. With no hit kept, the wide call builds nothing.
#[test]
fn a_decal_lands_on_a_wide_surface_as_on_the_guest_one() {
    use sim_collision::wide_level::{self, WideHit, WideLevel};
    let s = Seeded { layer: 2, scenario: false, allocates: true, max_overlapping: 0, flags: 0, ..Seeded::new(7) };
    let mut w = Writes::new();
    world_writes(&mut w, &s);
    let run = |bsp: u32, surface: u32| {
        let mut g = fake(&w);
        g.put_u32(PLACE + 0x50, surface);
        for (i, a) in stack_args(&s).iter().enumerate() {
            g.put_u32(STACK + 4 + 4 * i as u32, if i == 0 { bsp } else { *a });
        }
        let before = g.clone();
        let r = entry::testing::run(&add_chain_entry, g, Regs { esp: STACK, ..regs() }, answer);
        (before, r)
    };
    let guest = run(BSP, 0).1;

    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    wide_level::install(wide_floor());
    // No hit kept and nothing under the placement: a gap, carried on from.
    let (before_missing, missing) = logging::gap::carry_on(|| run(BSP_WIDE, NONE));
    let hit = sim_collision::Hit {
        fraction: 0.5f32.to_bits(),
        plane_addr: 0,
        crossed: 0,
        leaf: 0,
        surface: 0,
        plane: 0,
        surface_plane: 0,
        flip: false,
        flags: 0,
        breakable: 0,
        material: 0,
    };
    wide_level::hits().insert(WideHit::new(0, &hit, PLACE, 600));
    let wide = run(BSP_WIDE, NONE).1;
    wide_level::install(WideLevel::new());

    let (a, b) = (guest.result.expect("the guest call returns"), wide.result.expect("the wide call returns"));
    assert_eq!((b.eax & 0xff, b.pop), (a.eax & 0xff, a.pop));
    assert!(wide.calls.is_empty());
    for (at, len) in [(HEADER, 0x4c), (BITS, 0x80), (DATA, 0x10000), (GROUP_BLOCK, 0x3c2c), (OWNERS, 0x1000), (ALLOCS, 6 * 24), (POOL_BITS, 4)] {
        assert_eq!(wide.guest.bytes(at, len).unwrap(), guest.guest.bytes(at, len).unwrap(), "{at:#x}");
    }
    assert_eq!(wide.guest.bytes(POOL_ALIAS, 0x14000).unwrap(), guest.guest.bytes(POOL_ALIAS, 0x14000).unwrap(), "the vertices");

    let m = missing.result.expect("the call returns");
    assert_eq!((m.eax & 0xff, m.pop), (0, 0x1c), "no hit kept: no decal");
    for (at, len) in [(HEADER, 0x4c), (DATA, 0x10000), (GROUP_BLOCK, 0x3c2c), (ALLOCS, 6 * 24)] {
        assert_eq!(missing.guest.bytes(at, len).unwrap(), before_missing.bytes(at, len).unwrap(), "{at:#x}");
    }
}

/// A copied placement (the effect part's record, the instance route's
/// copy) has no wide hit at its address: its seed is the surface under its
/// position along its plane, past 65,535 on `past_caps`'s wall.
#[test]
fn a_copied_placement_finds_its_wide_surface_by_position_and_plane() {
    use sim_collision::bsp::wide::past_caps;
    use sim_collision::synth::CONSTS;
    use sim_effects::decal_build::{Placement, SurfaceId};
    let block = sim_collision::bsp::encode_collision(&[past_caps::past_caps()]);
    let mut level = sim_collision::wide_level::WideLevel::new();
    level.add_block(&block, &past_caps::LIMITS, &CONSTS, &[BSP_WIDE]).expect("the block adds");
    let wide = world::Wide { id: 0, bsp: level.bsp(0).unwrap().clone(), edges: level.edges(0).unwrap().clone() };
    let at = |x: f32, y: f32, z: f32| Placement {
        position: [x, y, z].map(f32::to_bits),
        cluster: ClusterId::new(0),
        plane: [1.0f32.to_bits(), 0, 0, 0],
        surface: SurfaceId::new(NONE),
    };
    // No hit is kept at this record in this tick.
    const COPY: u32 = 0x0077_1000;
    assert_eq!(wide.seed(COPY, 9, &at(0.0, 2.0, 2.0)).map(|s| s.get()), Some(past_caps::HIGH));
    assert_eq!(wide.seed(COPY, 9, &at(0.0, -2.0, 2.0)).map(|s| s.get()), Some(past_caps::LOW));
    assert_eq!(wide.probe(&at(0.0, 2.0, 2.0)).map(|s| s.get()), Some(past_caps::HIGH));
    let missed = logging::gap::carry_on(|| wide.seed(COPY, 9, &at(5.0, 2.0, 2.0)));
    assert_eq!(missed, None, "nothing under it: no decal, a gap");
}

/// `0x17d350`'s clusters from entry A's Rust walk, over a runtime guest:
/// each random BSP from guest memory, and its wide twin named by an
/// unmapped header with the guest BSP's bytes absent, place every position
/// in the same cluster, the leaf's word in the structure's leaf table.
#[test]
fn records_place_by_the_wide_bsp_as_by_the_guest_one() {
    use runtime::Guest;
    use runtime::guest::Permissions;
    use sim_collision::bsp::encode_collision;
    use sim_collision::bsp::wide::past_caps;
    use sim_collision::synth::{self, CONSTS, Image, Rng as BspRng};
    use sim_collision::wide_level::{self, WideLevel};
    use sim_collision::{Bsp, CollisionWorld, layout};
    static EPOCH: sim_core::Epoch = sim_core::Epoch::new();
    const GUEST_BSP: u32 = 0x0070_0000;
    const STRUCT: u32 = 0x0072_0000;
    const TABLE: u32 = STRUCT + 0x100;
    const POINTS: u32 = 0x0074_0000;
    // Entry A's Rust over the runtime guest, as the game's `runtime_leaf`, on
    // the case's own world.
    fn runtime_walk(world: &CollisionWorld) -> impl FnMut(&mut dyn GuestMemory, u32, u32) -> Result<u32, &'static str> + '_ {
        move |m: &mut dyn GuestMemory, bsp: u32, at: u32| {
            let g = m.machine_mut().expect("a runtime guest");
            sim_collision_bridge::bsp::leaf_at(g, world, bsp, at, ENV.mxcsr).map_err(sim_collision::Bail::name)
        }
    }
    let _level = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    let guest = |bsp: u32, bytes: Option<&Image>, leaves: u32, list: &[([u32; 3], u32)]| -> Guest {
        let mut g = Guest::new();
        let pages = [
            (layout::PROJECTION & !0xfff, 0x1000),
            (layout::ZERO & !0xfff, 0x1000),
            (BSP_INDEX & !0xfff, 0x1000),
            (STRUCTURE_BSP & !0xfff, 0x1000),
            (STRUCT, 0x2000),
            (POINTS, 0x1000),
            (GUEST_BSP, 0x1_0000),
        ];
        let mut physical = 0x10_0000;
        for (va, len) in pages {
            g.map(va, len, physical, Permissions::RW).unwrap();
            physical += len;
        }
        let put = |g: &mut Guest, at: u32, v: &[u8]| GuestMemory::write(g, at, v).unwrap();
        put(&mut g, layout::ZERO, &CONSTS.zero.to_le_bytes());
        let projection: Vec<u8> = CONSTS.projection.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        put(&mut g, layout::PROJECTION, &projection);
        put(&mut g, BSP_INDEX, &0u16.to_le_bytes());
        put(&mut g, STRUCTURE_BSP, &bsp.to_le_bytes());
        put(&mut g, STRUCTURE, &STRUCT.to_le_bytes());
        put(&mut g, STRUCT + layout::STRUCTURE_LEAF_COUNT, &leaves.to_le_bytes());
        put(&mut g, STRUCT + layout::STRUCTURE_LEAVES, &TABLE.to_le_bytes());
        for leaf in 0..leaves {
            put(&mut g, TABLE + 8 * leaf, &(leaf as u16 * 3 + 1).to_le_bytes());
        }
        for &(p, at) in list {
            put(&mut g, at, &p.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        }
        if let Some(img) = bytes {
            put(&mut g, img.base, &img.bytes);
        }
        g
    };
    let mut ran = 0;
    let mut placed = 0;
    for case in 0..64u64 {
        let mut rng = BspRng(0x9e37_79b9_7f4a_7c15 ^ case.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
        let b = synth::random(&mut rng, 4);
        assert!(b.size() <= 0x1_0000, "case {case}: the BSP fits its mapping");
        let mut img = Image::new(GUEST_BSP, b.size() as usize);
        b.write(GUEST_BSP, |a, d| img.put(a, d));
        let Ok(header) = Bsp::read_header(&img, GUEST_BSP) else { continue };
        let Ok(decoded) = Bsp::decode(&img, GUEST_BSP, header, &CONSTS) else { continue };
        let Ok(wide) = decoded.wide(&img) else { continue };
        let mut level = WideLevel::new();
        level.add_block(&encode_collision(&[wide]), &past_caps::LIMITS, &CONSTS, &[BSP_WIDE]).expect("the twin adds");
        let leaves = b.leaves.len() as u32;
        let list: Vec<([u32; 3], u32)> = (0..24u32)
            .map(|i| ([rng.eighths(8), rng.eighths(8), rng.eighths(8)].map(f32::to_bits), POINTS + 12 * i))
            .collect();

        let world = CollisionWorld::new(&EPOCH);
        let mut g = guest(GUEST_BSP, Some(&img), leaves, &list);
        let on_guest = super::entry::place_clusters(&mut g, &list, &mut runtime_walk(&world)).unwrap();

        wide_level::install(level);
        let world = CollisionWorld::new(&EPOCH);
        let mut g = guest(BSP_WIDE, None, leaves, &list);
        let on_wide = super::entry::place_clusters(&mut g, &list, &mut runtime_walk(&world));
        wide_level::install(WideLevel::new());

        assert_eq!(on_wide.unwrap(), on_guest, "case {case}");
        ran += 1;
        placed += on_guest.len();
    }
    assert!(ran >= 16, "{ran} of 64 random BSPs had a wide twin");
    assert!(placed > 0, "no position landed in a leaf");
}

/// The cluster flood on a wide map: the portal planes come from the wide
/// BSP the structure's collision BSP pointer names, the guest's plane
/// block unread (its pointer is cleared). Over random portal graphs it
/// floods the clusters the guest planes flood, in the same order.
#[test]
fn the_flood_over_a_wide_bsp_floods_as_over_the_guest_planes() {
    use sim_collision::bsp::wide::past_caps;
    use sim_collision::clusters::flood::layout::BSP_PLANES;
    use sim_collision::synth::{CONSTS, Image, Rng as BspRng, random_portals};
    use sim_collision::wide_level::{self, WideLevel};
    use sim_collision::{Bsp, FloodQuery, Topology, TopologyKey};
    const BASE: u32 = 0x0078_0000;
    const MARKS: u32 = BASE + 0x1_8000;
    let _level = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    let mut compared = 0;
    for n in 0..64u64 {
        let mut rng = BspRng(0x2545_f491_4f6c_dd1d ^ n.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let clusters = 2 + rng.below(9);
        let p = random_portals(&mut rng, clusters);
        let mut img = Image::new(BASE, 0x2_0000);
        let (end, bsp) = p.write(BASE, |a, d| img.put(a, d));
        assert!(end < MARKS);
        let key = TopologyKey { structure: BASE, bsp };
        let cluster = rng.below(clusters) as u16;
        let centre = [rng.eighths(8), rng.eighths(4), rng.eighths(4)].map(f32::to_bits);
        let radius = [0.5f32, 1.0, 2.5, 6.0][rng.below(4) as usize].to_bits();
        let q = FloodQuery { cluster, centre, radius, capacity: 16, control: 0x027f, marks: MARKS, epoch: 7 };
        let guest = Topology::decode(&img, key, &CONSTS.projection).and_then(|t| t.cluster_flood(&img, &q));

        // The twin: a wide BSP whose first planes are the guest's, named
        // by the guest's BSP header.
        let mut wide = past_caps::past_caps();
        for (i, plane) in p.planes.iter().enumerate() {
            wide.planes[i] = plane.map(f32::to_bits);
            // Each plane's projection axis, as the guest picks it: z over
            // y and x, then y over x.
            let [x, y, z] = [plane[0].abs(), plane[1].abs(), plane[2].abs()];
            wide.axis[i] = if z >= y && z >= x {
                2
            } else if y >= x {
                1
            } else {
                0
            };
        }
        let mut level = WideLevel::new();
        level.add(Bsp::from_wide(&wide, &CONSTS, Some(bsp)).expect("the twin builds")).expect("the twin adds");
        img.word(bsp + BSP_PLANES, 0);
        wide_level::install(level);
        let on_wide = Topology::decode(&img, key, &CONSTS.projection).and_then(|t| t.cluster_flood(&img, &q));
        wide_level::install(WideLevel::new());

        assert_eq!(on_wide, guest, "case {n}");
        compared += usize::from(guest.is_ok());
    }
    assert!(compared >= 16, "{compared} of 64 floods ran");
}

/// `0x23aa70` in Rust: with the structure's `+0xf4` word set, the clusters
/// whose `+0x7c` word is not `0xffff` and whose `+0x7e` count is above
/// zero, in index order; none with `+0xf4` clear or no clusters.
#[test]
fn the_scenario_clusters_are_those_with_decals() {
    const STRUCT: u32 = 0x0072_0000;
    const CLUSTERS: u32 = STRUCT + 0x200;
    let rows: [(u16, u16); 5] = [(0, 1), (0xffff, 3), (2, 0), (7, 2), (0xfffe, 0x8000)];
    let writes = |flag: u32, count: u32| {
        let mut w = Writes::new();
        put(&mut w, STRUCTURE, STRUCT);
        put(&mut w, STRUCT + 0xf4, flag);
        put(&mut w, STRUCT + 0x9c, count);
        put(&mut w, STRUCT + 0xa0, CLUSTERS);
        for (i, (word, n)) in rows.iter().enumerate() {
            let at = CLUSTERS + 0xb0 * i as u32;
            w.push((at + 0x7c, [word.to_le_bytes(), n.to_le_bytes()].concat()));
        }
        w
    };
    let clusters = |flag: u32, count: u32| -> Vec<u32> {
        let g = fake(&writes(flag, count));
        super::entry::scenario_clusters(&g).unwrap().iter().map(|c| c.get()).collect()
    };
    assert_eq!(clusters(1, 5), [0, 3, 4]);
    assert_eq!(clusters(1, 2), [0], "the count bounds the walk");
    assert_eq!(clusters(0, 5), Vec::<u32>::new(), "+0xf4 clear");
    assert_eq!(clusters(1, 0), Vec::<u32>::new());
    assert_eq!(clusters(1, u32::MAX), Vec::<u32>::new(), "a negative count");
}

/// The differentials' collision BSP, structure, leaf table and cluster
/// records, in the image's RAM clear of the store's blocks and the stack.
const DIFF_BSP: u32 = 0x0074_0000;
const DIFF_STRUCT: u32 = 0x0076_0000;
const DIFF_TABLE: u32 = DIFF_STRUCT + 0x100;
const DIFF_CLUSTERS: u32 = 0x0078_0000;

/// The store's blocks both lifecycle differentials compare: the arena,
/// the owners, the pool's record, blocks and bitmap.
const STORE_WATCH: [(u32, u32); 9] = [
    (HEADER, 0x4c),
    (BITS, 0x80),
    (DATA, 0x10000),
    (GROUP_BLOCK, 0x3c2c),
    (OWNERS, 0x1000),
    (GEO, 0x70),
    (GEO_ARRAY, 0x4c),
    (ALLOCS, 8 * 24),
    (POOL_BITS, 0x80),
];

/// Compares `ranges` word by word and panics at the first byte that
/// differs, naming the case (its seed), the address, the range and both
/// bytes.
fn first_difference(name: &str, ram: &ir::interp::FlatMemory, g: &FakeGuest, ranges: &[(u32, u32)]) {
    for &(at, len) in ranges {
        let typed = g.bytes(at, len as usize).unwrap_or_else(|e| panic!("{name}: typed read {at:#x}: {e:?}"));
        for (i, t) in typed.chunks(4).enumerate() {
            let a = at + 4 * i as u32;
            let lifted = ram.read_u32(a).unwrap_or_else(|| panic!("{name}: lifted read {a:#x}")).to_le_bytes();
            if let Some(k) = (0..t.len()).find(|&k| t[k] != lifted[k]) {
                let b = a + k as u32;
                panic!(
                    "{name}: first differing byte at {b:#x} (range {at:#x}+{len:#x}, offset {:#x}): lifted {:#04x}, typed {:#04x}",
                    b - at,
                    lifted[k],
                    t[k]
                );
            }
        }
    }
}

/// Guest memory as the collision kernel's, so entry A's Rust
/// (`sim_collision_bridge::bsp::leaf_at`) walks over the fake guest as it
/// does over the runtime's. Every byte is its own physical byte.
struct Collide<'a>(&'a mut dyn GuestMemory);

impl sim_collision_bridge::glue::Memory for Collide<'_> {
    fn read_bytes(&self, addr: u32, dst: &mut [u8], _: u32) -> Result<(), runtime::GuestFault> {
        self.0.read(addr, dst).map_err(super::fault)
    }

    fn write_bytes(&mut self, addr: u32, src: &[u8], _: u32) -> Result<(), runtime::GuestFault> {
        self.0.write(addr, src).map_err(super::fault)
    }
}

impl sim_collision_bridge::preflight::CollisionMemory for Collide<'_> {
    fn physical_range(&self, addr: u32, len: u32) -> Option<u32> {
        self.0.bytes(addr, len.max(1) as usize).ok().map(|_| addr)
    }

    fn writable(&self, _: u32, _: u32) -> bool {
        true
    }
}

/// `runtime_leaf` over the fake guest: entry A's Rust on a fresh world
/// each walk, so no decode is kept from an earlier case.
fn fake_leaf(m: &mut dyn GuestMemory, bsp: u32, at: u32, mxcsr: u32) -> Result<u32, &'static str> {
    static EPOCH: sim_core::Epoch = sim_core::Epoch::new();
    let world = sim_collision::CollisionWorld::new(&EPOCH);
    sim_collision_bridge::bsp::leaf_at(&mut Collide(m), &world, bsp, at, mxcsr).map_err(sim_collision::Bail::name)
}

fn place_entry(cx: Cx) -> EntryFuture {
    Box::pin(super::entry::place_unclustered_with(cx, ENV, fake_leaf))
}

fn unplace_entry(cx: Cx) -> EntryFuture {
    Box::pin(super::entry::unplace_all(cx))
}

/// The decode constants at their guest addresses, on both sides: the
/// typed walk decodes the BSP with them; `0x14a280` reads neither.
fn consts_writes(w: &mut Writes) {
    use sim_collision::layout;
    use sim_collision::synth::CONSTS;
    put(w, layout::ZERO, CONSTS.zero);
    w.push((layout::PROJECTION, CONSTS.projection.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()));
}

#[test]
fn placement_skips_solid_leaves_and_reads_the_cluster_before_the_next_walk() {
    use sim_collision::layout::{STRUCTURE_LEAF_COUNT, STRUCTURE_LEAVES};

    let mut g = FakeGuest::new();
    g.put_u16(BSP_INDEX, 0).put_u32(STRUCTURE_BSP, DIFF_BSP);
    let list = [([0; 3], 0), ([1; 3], 1)];
    // A solid leaf never needs the structure, even when it is absent.
    assert!(super::entry::place_clusters(&mut g, &list, &mut |_, _, _| Ok(NONE)).unwrap().is_empty());

    let table = DIFF_STRUCT + 0x1000; // A separate, unmapped page.
    g.put_u32(STRUCTURE, DIFF_STRUCT)
        .put_u32(DIFF_STRUCT + STRUCTURE_LEAF_COUNT, 5)
        .put_u32(DIFF_STRUCT + STRUCTURE_LEAVES, table);
    let word = table + 8 * 8;
    let err = super::entry::place_clusters(&mut g, &list, &mut |_, _, at| {
        assert_eq!(at, 0, "the first cluster read faults before the second walk");
        Ok(8)
    });
    assert_eq!(err, Err(MemFault { addr: word, len: 2, write: false }));
    g.put_u16(word, 3).put_u16(word + 8, 0xffff);
    let placed = super::entry::place_clusters(&mut g, &list, &mut |_, _, at| Ok(8 + at)).unwrap();
    assert_eq!(placed[&[0; 3]], ClusterId::new(3));
    assert_eq!(placed[&[1; 3]], ClusterId::NONE);
}

/// `0x17d350` against the lifted one, with the lifted `0x14a280` walking
/// the same random BSP the typed side walks with entry A's Rust
/// (`leaf_at` over the fake guest), and the lifted link `0x17ce00`: random
/// stores whose records are mostly unclustered at random points, a random
/// leaf table of clusters below `0x200` or none. The arena, owners and
/// pool must match byte for byte.
///
/// A seed in five gives the structure fewer leaves than the BSP has.
/// Beyond the published count, place both real clusters and the unplaced
/// sentinel to check the indexed read at `0x17d3c6`. A seed in seven has
/// no structure loaded (`[0x4686c4]` `0xffff`).
#[test]
fn the_cluster_placement_is_the_lifted_one() {
    use sim_collision::synth::{self, Rng as BspRng};
    for seed in 0..64u32 {
        let mut r = Rng::new(seed);
        let mut roots: Vec<Root> = (0..1 + r.next() % 7).map(|_| Root::seeded(&mut r)).collect();
        for root in &mut roots {
            if r.next() % 4 != 0 {
                root.cluster = 0xffff;
            }
        }
        let mut w = Writes::new();
        store_writes(&mut w, &roots, POOL_STAMP);
        let slots: u32 = roots.iter().map(|x| 1 + u32::from(x.pieces)).sum();
        for s in 0..slots {
            let p = [r.next() % 129, r.next() % 129, r.next() % 129].map(|v| (v as f32 / 8.0 - 8.0).to_bits());
            w.push((DATA + s * RECORD_SIZE as u32 + 0xc, bytes_of(&p)));
        }

        let mut bsp_rng = BspRng(0x9e37_79b9_7f4a_7c15 ^ u64::from(seed).wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
        let b = synth::random(&mut bsp_rng, 4);
        assert!(b.size() <= 0x1_0000, "seed {seed}: the BSP fits below the structure");
        b.write(DIFF_BSP, |a, d| w.push((a, d.to_vec())));
        consts_writes(&mut w);

        let leaves = b.leaves.len() as u32;
        let count = if seed % 5 == 4 { leaves / 2 } else { leaves };
        let mut table = vec![0u8; 8 * leaves as usize];
        for leaf in 0..leaves {
            let cluster: u16 = if leaf >= count {
                if leaf % 2 == 0 { 3 } else { 0xffff }
            } else {
                [0xffff, 0, 3, 0x1ff, (r.next() % 0x200) as u16][r.next() as usize % 5]
            };
            table[8 * leaf as usize..][..2].copy_from_slice(&cluster.to_le_bytes());
        }
        w.push((DIFF_TABLE, table));
        put(&mut w, DIFF_STRUCT + sim_collision::layout::STRUCTURE_LEAF_COUNT, count);
        put(&mut w, DIFF_STRUCT + sim_collision::layout::STRUCTURE_LEAVES, DIFF_TABLE);
        put(&mut w, STRUCTURE, DIFF_STRUCT);
        put(&mut w, STRUCTURE_BSP, DIFF_BSP);
        let index: u16 = if seed % 7 == 6 { 0xffff } else { 0 };
        w.push((BSP_INDEX, index.to_le_bytes().to_vec()));

        let name = format!("place seed {seed} ({leaves} leaves, {count} in the table, {roots:?})");
        let case = Case { point: PLACE_UNCLUSTERED.base, writes: &w, regs: Regs::default(), stack: &[], stubs: &[], watch: &[] };
        let compare = |ram: &ir::interp::FlatMemory, g: &FakeGuest| first_difference(&name, ram, g, &STORE_WATCH);
        let typed = Typed { prepare: &typed_prepare, compare: &compare };
        if !crate::lifted_diff::check_typed(&name, &case, &place_entry, 0, &typed) {
            return;
        }
    }
}

/// `0x17d440` against the lifted one, which calls the lifted `0x23aa70`
/// and through it the lifted `0x17d710` with the pool's releases: random
/// stores with permanent roots in clusters 0, 3 and `0x1ff`, random
/// cluster tables of up to `0x200` clusters whose `+0x7c` word and `+0x7e`
/// count pick the clusters released. A seed in six clears the structure's
/// `+0xf4` word. The arena, owners and pool must match byte for byte.
#[test]
fn the_unplace_is_the_lifted_one() {
    for seed in 0..64u32 {
        let mut r = Rng::new(seed);
        let roots: Vec<Root> = (0..1 + r.next() % 7).map(|_| Root::seeded(&mut r)).collect();
        let mut w = Writes::new();
        store_writes(&mut w, &roots, POOL_STAMP);
        let count = [0, 1, 4, 0x1ff, 0x200, r.next() % 0x201][r.next() as usize % 6];
        let mut rows = vec![0u8; 0xb0 * count as usize];
        for c in 0..count as usize {
            let word: u16 = if r.next() % 3 == 0 { 0xffff } else { r.next() as u16 };
            let n: u16 = [0, 1, 0x8000, r.next() as u16][r.next() as usize % 4];
            rows[0xb0 * c + 0x7c..][..2].copy_from_slice(&word.to_le_bytes());
            rows[0xb0 * c + 0x7e..][..2].copy_from_slice(&n.to_le_bytes());
        }
        if !rows.is_empty() {
            w.push((DIFF_CLUSTERS, rows));
        }
        put(&mut w, STRUCTURE, DIFF_STRUCT);
        put(&mut w, DIFF_STRUCT + 0xf4, u32::from(seed % 6 != 5));
        put(&mut w, DIFF_STRUCT + 0x9c, count);
        put(&mut w, DIFF_STRUCT + 0xa0, DIFF_CLUSTERS);

        let name = format!("unplace seed {seed} ({count} clusters, {roots:?})");
        let case = Case { point: UNPLACE_ALL.base, writes: &w, regs: Regs::default(), stack: &[], stubs: &[], watch: &[] };
        let compare = |ram: &ir::interp::FlatMemory, g: &FakeGuest| first_difference(&name, ram, g, &STORE_WATCH);
        let typed = Typed { prepare: &typed_prepare, compare: &compare };
        if !crate::lifted_diff::check_typed(&name, &case, &unplace_entry, 0, &typed) {
            return;
        }
    }
}
