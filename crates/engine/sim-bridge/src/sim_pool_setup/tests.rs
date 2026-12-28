//! The typed initialisers against the lifted `0x175b50` (with its tail jump
//! into `0x173de0`), `0x173de0` and `0xbffa0` on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running), at retail's counts. The game-state allocator `0x124700` and
//! the size checksum `0x163ba0` run lifted on one side and as
//! `guest_layout::game_state` on the other, over the same block cursor,
//! checksum register and CRC table; an allocator of another vtable is
//! a stub; `0x1cabc0` (with `0x11c9c0` and `0x296270`) runs lifted on one
//! side and as `guest_layout::game_state::cluster` on the other, over the
//! image's strings; `0x16b5f0` runs lifted on one side and as
//! `DatumArray::initialize_contiguous` on the other. Every array's bytes,
//! its global, the block's cursor and checksum and the lights' globals
//! must match. The arrays start full of junk, so a byte either side
//! writes and the other does not shows.
//!
//! The counts over retail's, which no lifted body makes, run on the typed
//! side alone: the allocator still takes retail's bytes and the array is
//! laid out outside.

use super::*;
use crate::lifted_diff::{Answer, Case, STACK, Stub, Writes, check, check_image, put};
use guest_layout::datum::{flags, layout};
use guest_layout::entry::{Regs, testing};
use guest_layout::game_state::cluster::{self, HEADS_BYTES};
use guest_layout::game_state::{ALLOCATE_ENTRY, CRC_TABLE, CRC_TABLE_READY, crc_table_entry};
use guest_layout::global::{GAME_STATE_BASE, GAME_STATE_CRC, GAME_STATE_USED};
use guest_layout::testing::FakeGuest;
use sim_objects::pool_setup::{ALLOCATOR, Array, bytes};

const JUNK: u32 = 0xdead_beef;
/// The allocator object and its vtable.
const OBJECT: u32 = 0x0068_0000;
const VTABLE: u32 = 0x0068_0010;
/// An allocator's slot 0 that is not the game-state one: called through
/// the vtable on both sides.
const OTHER_ALLOCATOR: u32 = 0x0012_4750;

/// The game-state block, and the checksum register's value before the
/// entry.
const BLOCK: u32 = 0x0060_0000;
const CRC_SEED: u32 = 0x1357_9bdf;

/// `size` rounded up to a word, as `0x124700` takes it.
const fn word_rounded(size: u32) -> u32 {
    (size + 3) & !3
}

const fn next(at: u32, a: &Array) -> u32 {
    at + word_rounded(a.arena_bytes())
}

/// Where the game-state allocator puts each array: back to back from the
/// block's cursor, each size rounded up to a word.
const E0: u32 = BLOCK;
const E1: u32 = next(E0, &fx::EFFECT_ARRAYS[0]);
const P0: u32 = next(E1, &fx::EFFECT_ARRAYS[1]);
const P1: u32 = next(P0, &fx::PARTICLE_ARRAYS[0]);
const P2: u32 = next(P1, &fx::PARTICLE_ARRAYS[1]);
const P3: u32 = next(P2, &fx::PARTICLE_ARRAYS[2]);
/// The light entry's cursor at the entry, its array and the globals after
/// it.
const LIGHTS_USED: u32 = 0x0004_0120;
const L0: u32 = BLOCK + LIGHTS_USED;
const LIGHT_GLOBALS: u32 = next(L0, &lights::LIGHTS);

const fn at(eax: u32) -> Answer {
    Answer { eax, effect: None }
}

/// Another allocator's answers: the second allocation is 0, so its global
/// is 0 and nothing is laid out.
const EFFECTS_ALLOCS_NULL: &[Answer] = &[at(E0), at(0), at(P0), at(P1), at(P2), at(0)];
const LIGHT_ALLOC_NULL: &[Answer] = &[at(0)];

/// Each name string as the image holds it, to its NUL's dword
/// (`strncpy` reads by dwords).
const NAMES: [(u32, &[u8]); 7] = [
    (0x0045_3b44, b"effect\0\0"),
    (0x0045_3b34, b"effect location\0"),
    (0x0045_323c, b"lights\0\0"),
    (0x0045_3b24, b"particle_system\0"),
    (0x0045_9e50, b"particles\0\0\0"),
    (0x0045_9e5c, b"particle_emitter\0\0\0\0"),
    (0x0045_9e70, b"particle_location\0\0\0"),
];

fn junk(w: &mut Writes, at: u32, len: u32, seed: u32) {
    w.push((at, (0..len).map(|i| (i.wrapping_mul(7).wrapping_add(seed)) as u8).collect()));
}

/// The allocator with `slot` as its vtable's slot 0, the game-state block
/// with `used` bytes taken, its checksum register and built CRC table, the
/// names, and junk over each array's bytes.
fn world(slot: u32, used: u32, arrays: &[(Array, u32)]) -> Writes {
    let mut w = Writes::new();
    put(&mut w, ALLOCATOR, OBJECT);
    put(&mut w, OBJECT, VTABLE);
    put(&mut w, VTABLE, slot);
    put(&mut w, GAME_STATE_BASE.base, BLOCK);
    put(&mut w, GAME_STATE_USED.base, used);
    put(&mut w, GAME_STATE_CRC.base, CRC_SEED);
    w.push((CRC_TABLE_READY, vec![1]));
    w.push((CRC_TABLE, (0..256).flat_map(|i| crc_table_entry(i).to_le_bytes()).collect()));
    for (at, name) in NAMES {
        w.push((at, name.to_vec()));
    }
    for (i, (a, at)) in arrays.iter().enumerate() {
        junk(&mut w, *at, a.arena_bytes(), i as u32 * 13 + 1);
        put(&mut w, a.global, JUNK);
    }
    w
}

/// Each array's bytes and its global, and the block's cursor and checksum.
fn watch(arrays: &[(Array, u32)]) -> Vec<(u32, u32)> {
    let block = [(GAME_STATE_USED.base, 4), (GAME_STATE_CRC.base, 4)];
    arrays.iter().flat_map(|(a, at)| [(*at, a.arena_bytes()), (a.global, 4)]).chain(block).collect()
}

/// An allocator of another vtable, answering `script`.
fn other_allocator(script: &'static [Answer]) -> Stub {
    Stub { script, ..Stub::new(OTHER_ALLOCATOR, 1, 4, 0) }
}

fn regs() -> Regs {
    Regs { eax: JUNK, ecx: JUNK, edx: JUNK, ebx: JUNK, esi: JUNK, edi: JUNK, ebp: JUNK, ..Default::default() }
}

fn effects(cx: Cx) -> EntryFuture {
    Box::pin(effects_entry(cx, Places::retail()))
}

fn particles(cx: Cx) -> EntryFuture {
    Box::pin(particles_entry(cx, Places::retail().particles))
}

fn lights_retail(cx: Cx) -> EntryFuture {
    Box::pin(lights_entry(cx, Place { count: LightLimits::RETAIL.lights, outside: None }))
}

fn effect_arrays() -> Vec<(Array, u32)> {
    fx::EFFECT_ARRAYS.into_iter().chain(fx::PARTICLE_ARRAYS).zip([E0, E1, P0, P1, P2, P3]).collect()
}

#[test]
fn the_effect_initialiser_makes_what_the_lifted_one_makes() {
    let arrays = effect_arrays();
    let w = world(ALLOCATE_ENTRY, 0, &arrays);
    let watch = watch(&arrays);
    let case = Case { point: points::EFFECTS_INITIALIZE.base, writes: &w, regs: regs(), stack: &[], stubs: &[], watch: &watch };
    check("175b50 retail", &case, &effects);
}

/// Another vtable's allocator is called through its slot, on both sides,
/// and its 0 leaves the global 0.
#[test]
fn another_allocators_0_leaves_its_global_0_as_the_lifted_one_does() {
    let arrays = effect_arrays();
    let w = world(OTHER_ALLOCATOR, 0, &arrays);
    let stubs = [other_allocator(EFFECTS_ALLOCS_NULL)];
    let watch = watch(&arrays);
    let case = Case { point: points::EFFECTS_INITIALIZE.base, writes: &w, regs: regs(), stack: &[], stubs: &stubs, watch: &watch };
    check("175b50 another allocator, null allocations", &case, &effects);
}

#[test]
fn the_particle_initialiser_makes_what_the_lifted_one_makes() {
    // The block's cursor where the effect arrays leave it.
    let arrays: Vec<_> = fx::PARTICLE_ARRAYS.into_iter().zip([P0, P1, P2, P3]).collect();
    let w = world(ALLOCATE_ENTRY, P0 - BLOCK, &arrays);
    let watch = watch(&arrays);
    let case = Case { point: points::PARTICLES_INITIALIZE.base, writes: &w, regs: regs(), stack: &[], stubs: &[], watch: &watch };
    check("173de0 retail", &case, &particles);
}

/// The lights through an allocator that answers 0 (so no cluster table is
/// made), then the globals from the block's cursor at `L0`, its size word in
/// the entry's frame (`[esp-4]`) and its checksum.
#[test]
fn a_light_allocation_of_0_skips_the_cluster_table_as_the_lifted_one_does() {
    let arrays = [(lights::LIGHTS, L0)];
    let mut w = world(OTHER_ALLOCATOR, LIGHTS_USED, &arrays);
    put(&mut w, lights::GLOBALS, JUNK);
    junk(&mut w, L0, lights::GLOBALS_SIZE, 99);
    let stubs = [other_allocator(LIGHT_ALLOC_NULL)];
    let mut watch = watch(&arrays);
    watch.extend([(lights::GLOBALS, 4), (L0, lights::GLOBALS_SIZE), (STACK - 4, 4), (lights::CLUSTERS, 0xc)]);
    let case = Case { point: points::LIGHTS_INITIALIZE.base, writes: &w, regs: regs(), stack: &[], stubs: &stubs, watch: &watch };
    check("bffa0 another allocator, null allocation", &case, &lights_retail);
}

/// What the cluster table's watch covers: the heads, then both lists'
/// arrays, from the block's cursor after the globals.
const CLUSTER_SPAN: u32 = 0x1_0000;

/// The stack below the entry that `0x1cabc0` and its callees' buffers use.
const FRAME: u32 = STACK - lights::CLUSTERS_ENTRY_BELOW;

/// The lights with an array: the cluster table runs lifted (`1cabc0`, `11c9c0`, `296270`
/// and the allocator) on one side and as `cluster::partition_new` on the other,
/// over the image's strings. The record, the heads and both arrays, the
/// size words in the frames and the names each buffer holds must match, as
/// must the call words the lifted `0xbffa0` pushed.
#[test]
fn the_light_cluster_table_is_what_the_lifted_one_makes() {
    let arrays = [(lights::LIGHTS, L0)];
    let mut r = crate::lifted_diff::Rng(0x000b_ffa0);
    let (cluster_buffer, named_buffer) = (FRAME - 0x100, FRAME - 0x114 - 8 - 0x100);
    for case_no in 0..8 {
        let mut w = world(ALLOCATE_ENTRY, LIGHTS_USED, &arrays);
        put(&mut w, lights::GLOBALS, JUNK);
        // The block after the lights' arena is zeroed, so both sides own the pages; the first
        // bytes are junk.
        w.push((LIGHT_GLOBALS, vec![0; (lights::GLOBALS_SIZE + CLUSTER_SPAN) as usize]));
        junk(&mut w, LIGHT_GLOBALS, lights::GLOBALS_SIZE + 0x400, case_no * 5 + 3);
        junk(&mut w, STACK - 0x240, 0x240, case_no * 11 + 7);
        put(&mut w, GAME_STATE_CRC.base, r.next());
        let mut watch = watch(&arrays);
        watch.extend([
            (lights::GLOBALS, 4),
            (LIGHT_GLOBALS, lights::GLOBALS_SIZE + CLUSTER_SPAN),
            (STACK - 4, 4),
            (lights::CLUSTERS, 0xc),
            (FRAME, 0x10),
            (cluster::Frame::at(FRAME).heads_size(), 4),
            // The strings through their NULs, and each buffer's last byte.
            (cluster_buffer, "light cluster".len() as u32 + 1),
            (cluster_buffer + 0xff, 1),
            (named_buffer, "light cluster reference".len() as u32 + 1),
            (named_buffer + 0xff, 1),
        ]);
        let case = Case { point: points::LIGHTS_INITIALIZE.base, writes: &w, regs: regs(), stack: &[], stubs: &[], watch: &watch };
        check_image(&format!("bffa0 clusters case {case_no}"), &case, &lights_retail, u32::MAX);
    }
}


/// The typed side alone, at counts over retail's: every allocator call
/// still asks for retail's bytes, and the arrays over retail's count are
/// laid out in the outside block at their counts.
#[test]
fn counts_over_retail_go_outside_and_the_arena_keeps_retail_bytes() {
    const OUTSIDE: u32 = 0x0080_0000;
    let limits = Limits {
        effects: EffectLimits { effects: 0x180, locations: 0x200 },
        lights: LightLimits { lights: 0x200 },
        particles: ParticleLimits { particles: 0x800, ..ParticleLimits::RETAIL },
    };
    let mut asked = 0;
    let (fx_places, light) = places(limits, |n| {
        asked = n;
        Some(OUTSIDE)
    });
    let (e, p) = Places::outside_bytes(limits.effects, limits.particles);
    assert_eq!(asked, e + p + lights::outside_bytes(limits.lights));
    assert_eq!(light.outside, Some(OUTSIDE + e + p));
    assert_eq!(fx_places.effects[1], Place { count: 0x200, outside: None });
    assert_eq!(fx_places.effects[0].outside, Some(OUTSIDE));
    assert!(fx_places.particles[1].outside.is_some() && light.outside.is_some());

    let arrays = effect_arrays();
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    g.map(OUTSIDE, asked).map(outside::REGION.start, 0x1000);
    for (at, bytes) in world(ALLOCATE_ENTRY, 0, &arrays) {
        g.put(at, &bytes);
    }
    let entry = move |cx: Cx| -> EntryFuture { Box::pin(effects_entry(cx, fx_places)) };
    let run = testing::run(&entry, g, Regs { esp: STACK, ..regs() }, |c, _| panic!("a guest call of {:#x}: the game-state allocator runs in Rust", c.target));
    assert_eq!(run.result.clone().unwrap().eax, 0);
    let m = &run.guest;
    // The block gave every array retail's bytes, whatever its count.
    let taken: u32 = arrays.iter().map(|(a, _)| word_rounded(a.arena_bytes())).sum();
    assert_eq!(m.u32(GAME_STATE_USED.base).unwrap(), taken);
    let sizes: Vec<u8> = arrays.iter().flat_map(|(a, _)| word_rounded(a.arena_bytes()).to_le_bytes()).collect();
    assert_eq!(m.u32(GAME_STATE_CRC.base).unwrap(), crc(CRC_SEED, &sizes));
    let placed = fx_places.effects.iter().chain(&fx_places.particles);
    for (((a, arena), place), pool) in arrays.iter().zip(placed).zip(EFFECT_POOLS.into_iter().chain(PARTICLE_POOLS)) {
        let at = place.outside.unwrap_or(*arena);
        assert_eq!(m.u32(a.global).unwrap(), at, "{pool:?}: the global");
        assert_eq!(m.u32(at + layout::MAXIMUM_COUNT).unwrap(), place.count, "{pool:?}: the count");
        assert_eq!(m.u32(at + layout::ELEMENT_SIZE).unwrap(), a.size);
        assert_eq!(m.u32(at + layout::BITMAP).unwrap(), m.u32(at + layout::DATA).unwrap() + place.count * a.size);
        assert_ne!(m.u8(at + layout::FLAGS).unwrap() & flags::CONTIGUOUS, 0);
        if place.outside.is_some() {
            assert!(at + bytes(place.count, a.size) <= OUTSIDE + asked, "{pool:?}: inside the outside block");
            // The arena's bytes stay as they were: nothing laid out there.
            assert_ne!(m.u32(*arena + layout::SIGNATURE).unwrap(), guest_layout::datum::SIGNATURE, "{pool:?}: the arena slot");
        }
    }
    // Each is noted with the bytes the block keeps for it.
    let noted: Vec<_> = outside::entries(m).iter().map(|e| (e.pool, e.at, e.idle)).collect();
    let placed_at = |i: usize| (arrays[i].0.pool, fx_places.effects.iter().chain(&fx_places.particles).nth(i).unwrap().outside.unwrap(), arrays[i].1);
    assert_eq!(noted, [placed_at(0), placed_at(3)]);
    // The particles' count over retail's.
    assert_eq!(m.u32(fx_places.particles[1].outside.unwrap() + layout::MAXIMUM_COUNT).unwrap(), 0x800);
}

/// With no room outside, every array stays at retail's count.
#[test]
fn no_room_outside_keeps_retail_counts() {
    let limits = Limits { lights: LightLimits::RAISED, ..Limits::RETAIL };
    let (fx_places, light) = places(limits, |_| None);
    assert_eq!(fx_places, Places::retail());
    assert_eq!(light, Place { count: LightLimits::RETAIL.lights, outside: None });
    // Retail's limits ask for no outside memory at all.
    let (fx_places, light) = places(Limits::RETAIL, |_| panic!("retail asked for outside memory"));
    assert_eq!(fx_places, Places::retail());
    assert_eq!(light.outside, None);
}

/// The reflected CRC-32 `0x163ba0` folds, from `register`.
fn crc(register: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(register, |c, &b| (c >> 8) ^ crc_table_entry((u32::from(b) ^ c) & 0xff))
}

/// The typed side alone: an allocator whose slot 0 is not the game-state
/// one is called through it, `ecx` the allocator and retail's bytes
/// pushed, and the block is left alone.
#[test]
fn another_allocator_is_called_through_its_slot() {
    let arrays = effect_arrays();
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for (at, bytes) in world(OTHER_ALLOCATOR, 0, &arrays) {
        g.put(at, &bytes);
    }
    let mut n = 0;
    let run = testing::run(&effects, g, Regs { esp: STACK, ..regs() }, |c, _| {
        assert_eq!(c.target, OTHER_ALLOCATOR);
        assert_eq!(c.ecx, Some(OBJECT));
        let (a, at) = arrays[n];
        assert_eq!(c.args, [a.arena_bytes()], "allocation {n}: retail's bytes");
        n += 1;
        Regs { eax: at, ..Default::default() }
    });
    assert_eq!(run.result.clone().unwrap().eax, 0);
    assert_eq!(n, arrays.len());
    let m = &run.guest;
    for (a, at) in &arrays {
        assert_eq!(m.u32(a.global).unwrap(), *at);
    }
    assert_eq!(m.u32(GAME_STATE_USED.base).unwrap(), 0);
    assert_eq!(m.u32(GAME_STATE_CRC.base).unwrap(), CRC_SEED);
}

/// The strings `0x1cabc0`'s callees read, as the image holds them.
fn cluster_strings(g: &mut FakeGuest) {
    g.put(lights::CLUSTERS_NAME, b"light\0\0\0")
        .put(cluster::CLUSTER_FORMAT, b"cluster %s\0\0")
        .put(cluster::REFERENCE_FORMAT, b"%s cluster\0\0")
        .put(guest_layout::game_state::REFERENCE_FORMAT, b"%s reference\0\0\0\0");
    g.map(LIGHT_GLOBALS, lights::GLOBALS_SIZE + CLUSTER_SPAN);
}

/// The typed side alone: the lights array and globals come from the block
/// in Rust, the size word is in the entry's frame, and the cluster table
/// is made without a guest call: the heads, then both lists, the checksum
/// folding every size in order.
#[test]
fn the_lights_take_the_block_and_its_checksum_in_rust() {
    let arrays = [(lights::LIGHTS, L0)];
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for (at, bytes) in world(ALLOCATE_ENTRY, LIGHTS_USED, &arrays) {
        g.put(at, &bytes);
    }
    g.put_u32(lights::GLOBALS, JUNK).put(LIGHT_GLOBALS, &[0xaa; lights::GLOBALS_SIZE as usize]);
    cluster_strings(&mut g);
    let run = testing::run(&lights_retail, g, Regs { esp: STACK, ..regs() }, |c, _| panic!("a guest call of {:#x}: the cluster table runs in Rust", c.target));
    let m = &run.guest;
    let array = word_rounded(lights::LIGHTS.arena_bytes());
    assert_eq!(m.u32(lights::LIGHTS.global).unwrap(), L0);
    assert_eq!(m.u32(lights::GLOBALS).unwrap(), LIGHT_GLOBALS);
    assert_eq!(m.u8(LIGHT_GLOBALS + lights::GLOBALS_ON).unwrap(), 1);
    assert_eq!(m.u32(STACK - 4).unwrap(), lights::GLOBALS_SIZE, "the size word in the frame");

    // The record: the heads right after the globals, then the two lists.
    let heads = LIGHT_GLOBALS + lights::GLOBALS_SIZE;
    let (first, second) = (m.u32(lights::CLUSTERS + 4).unwrap(), m.u32(lights::CLUSTERS + 8).unwrap());
    assert_eq!(m.u32(lights::CLUSTERS).unwrap(), heads);
    assert_eq!(first, heads + HEADS_BYTES);
    assert_eq!(run.result.clone().unwrap().eax, second, "eax is the last array");
    for list in [first, second] {
        assert_eq!(m.u32(list + layout::MAXIMUM_COUNT).unwrap(), cluster::LIST_COUNT);
        assert_eq!(m.u32(list + layout::ELEMENT_SIZE).unwrap(), 0xc);
    }
    assert_eq!(m.bytes(first, 24).unwrap(), b"cluster light reference\0");
    assert_eq!(m.bytes(second, 24).unwrap(), b"light cluster reference\0");

    // Every size the block gave out, in order, is what the checksum folded.
    let (first_bytes, second_bytes) = (second - first, m.u32(GAME_STATE_USED.base).unwrap() - (second - BLOCK));
    assert_eq!(m.u32(GAME_STATE_USED.base).unwrap(), LIGHTS_USED + array + lights::GLOBALS_SIZE + HEADS_BYTES + first_bytes + second_bytes);
    let sizes: Vec<u8> = [array, lights::GLOBALS_SIZE, HEADS_BYTES, first_bytes, second_bytes].into_iter().flat_map(u32::to_le_bytes).collect();
    assert_eq!(m.u32(GAME_STATE_CRC.base).unwrap(), crc(CRC_SEED, &sizes));
    // `1cabc0`'s frame: the return, its arguments, and the size word of the heads.
    let at = cluster::Frame::at(FRAME);
    assert_eq!([0, 4, 8, 12].map(|k| m.u32(FRAME + k).unwrap()), [lights::CLUSTERS_RETURN, lights::CLUSTERS, lights::CLUSTERS_NAME, 0]);
    assert_eq!(m.u32(at.heads_size()).unwrap(), HEADS_BYTES);
}

/// The typed side alone: an allocator that is not the game-state one has
/// no model, so both lists' arrays are made by `0x296270` in the guest, called
/// at `1cabc0`'s own frame, and stored in the record.
#[test]
fn another_allocator_leaves_the_cluster_arrays_to_the_guest() {
    let arrays = [(lights::LIGHTS, L0)];
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for (at, bytes) in world(OTHER_ALLOCATOR, LIGHTS_USED, &arrays) {
        g.put(at, &bytes);
    }
    cluster_strings(&mut g);
    let mut calls = Vec::new();
    let run = testing::run(&lights_retail, g, Regs { esp: STACK, ..regs() }, |c, _| {
        calls.push((c.target, c.eax, c.ebx, c.args.clone(), c.esp(STACK)));
        Regs { eax: if c.target == OTHER_ALLOCATOR { L0 } else { 0x5151_0000 + calls.len() as u32 }, ..Default::default() }
    });
    let named = FRAME - 0x100;
    let at = |target| (target, Some(named), Some(cluster::LIST_COUNT));
    let seen: Vec<_> = calls.iter().map(|(t, eax, ebx, args, _)| ((*t, *eax, *ebx), args.clone())).collect();
    assert_eq!(seen[0].0.0, OTHER_ALLOCATOR);
    assert!(calls[1..].iter().all(|c| c.4 == cluster::Frame::at(FRAME).calls() - 8), "made on 1cabc0's own frame: ESP below the call's return and argument");
    assert_eq!(&seen[1..], [(at(cluster::DATA_NEW_NAMED), vec![0]), (at(cluster::DATA_NEW_NAMED), vec![0])]);
    let m = &run.guest;
    assert_eq!((m.u32(lights::CLUSTERS + 4).unwrap(), m.u32(lights::CLUSTERS + 8).unwrap()), (0x5151_0002, 0x5151_0003));
    assert_eq!(run.result.clone().unwrap().eax, 0x5151_0003);
    // The other allocator's array is not in the block, so the cursor is where the entry found it: the
    // globals are taken at it, and the heads right after them.
    assert_eq!(m.u32(lights::GLOBALS).unwrap(), L0);
    assert_eq!(m.u32(lights::CLUSTERS).unwrap(), L0 + lights::GLOBALS_SIZE, "the heads are Rust's");
}

/// What the game makes fits its memory, at the table's counts, and the
/// original's sizes take none.
#[test]
fn the_games_counts_are_the_tables_and_fit_their_room() {
    use pool_sizes::Pool as P;
    let limits = Limits::at(Sizes::Here);
    let (fx_places, light) = places(limits, outside::room(outside::EFFECTS));
    let made = arrays_and_places(&fx_places);
    for (array, place) in made.into_iter().chain([(lights::LIGHTS, light)]) {
        assert_eq!(place.count, array.pool.here(), "{:?}", array.pool);
        assert_eq!(array.retail, array.pool.original(), "{:?}", array.pool);
        assert_eq!(place.outside.is_some(), array.pool.here() > array.pool.original());
    }
    assert_eq!(lights::LIGHTS.pool, P::Lights);
    let (fx_places, light) = places(Limits::at(Sizes::Original), |_| panic!("the original's sizes need no memory outside"));
    assert_eq!((fx_places, light.outside), (Places::retail(), None));
}

fn arrays_and_places(p: &Places) -> Vec<(Array, Place)> {
    fx::EFFECT_ARRAYS.into_iter().zip(p.effects).chain(fx::PARTICLE_ARRAYS.into_iter().zip(p.particles)).collect()
}
