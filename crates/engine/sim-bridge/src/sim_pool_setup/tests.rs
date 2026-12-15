//! The typed initialisers against the lifted `0x175b50` (with its tail jump
//! into `0x173de0`), `0x173de0` and `0xbffa0` on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running), at retail's counts: the allocator, `0x163ba0` and `0x1cabc0`
//! are stubs, `0x16b5f0` runs lifted on one side and as
//! `DatumArray::initialize_contiguous` on the other, and every array's
//! bytes, its global and the lights' arena words must match. The arrays
//! start full of junk, so a byte either side writes and the other does not
//! shows.
//!
//! The counts over retail's, which no lifted body makes, run on the typed
//! side alone: the allocator still gets retail's bytes and the array is
//! laid out outside.

use super::*;
use crate::lifted_diff::{Answer, Case, STACK, Stub, Writes, check, put};
use guest_layout::datum::{flags, layout};
use guest_layout::entry::{Regs, testing};
use guest_layout::memory::GuestMemory as _;
use guest_layout::testing::FakeGuest;
use sim_objects::pool_setup::{ALLOCATOR, Array, bytes};

const JUNK: u32 = 0xdead_beef;
/// The allocator object and its vtable.
const OBJECT: u32 = 0x0068_0000;
const VTABLE: u32 = 0x0068_0010;

const fn next(at: u32, a: &Array) -> u32 {
    (at + a.arena_bytes() + 3) & !3
}

/// Where the stub allocator puts each array, as the arena would: back to
/// back, each rounded up to 4.
const E0: u32 = 0x0060_0000;
const E1: u32 = next(E0, &fx::EFFECT_ARRAYS[0]);
const P0: u32 = next(E1, &fx::EFFECT_ARRAYS[1]);
const P1: u32 = next(P0, &fx::PARTICLE_ARRAYS[0]);
const P2: u32 = next(P1, &fx::PARTICLE_ARRAYS[1]);
const P3: u32 = next(P2, &fx::PARTICLE_ARRAYS[2]);
const L0: u32 = 0x0064_0000;
/// The light entry's arena: its base and bytes taken.
const ARENA: u32 = 0x0066_0000;
const USED: u32 = 0x123;

const fn at(eax: u32) -> Answer {
    Answer { eax, effect: None }
}

const EFFECTS_ALLOCS: &[Answer] = &[at(E0), at(E1), at(P0), at(P1), at(P2), at(P3)];
/// The second allocation answers 0: its global is 0 and nothing is laid out.
const EFFECTS_ALLOCS_NULL: &[Answer] = &[at(E0), at(0), at(P0), at(P1), at(P2), at(0)];
const PARTICLE_ALLOCS: &[Answer] = &[at(P0), at(P1), at(P2), at(P3)];
const LIGHT_ALLOC: &[Answer] = &[at(L0)];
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

/// The allocator, the names and junk over each array's bytes.
fn world(arrays: &[(Array, u32)]) -> Writes {
    let mut w = Writes::new();
    put(&mut w, ALLOCATOR, OBJECT);
    put(&mut w, OBJECT, VTABLE);
    put(&mut w, VTABLE, fx::ALLOCATE);
    for (at, name) in NAMES {
        w.push((at, name.to_vec()));
    }
    for (i, (a, at)) in arrays.iter().enumerate() {
        junk(&mut w, *at, a.arena_bytes(), i as u32 * 13 + 1);
        put(&mut w, a.global, JUNK);
    }
    w
}

/// Each array's bytes and its global.
fn watch(arrays: &[(Array, u32)]) -> Vec<(u32, u32)> {
    arrays.iter().flat_map(|(a, at)| [(*at, a.arena_bytes()), (a.global, 4)]).collect()
}

fn allocator(script: &'static [Answer]) -> Stub {
    Stub { script, ..Stub::new(fx::ALLOCATE, 1, 4, 0) }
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
    let w = world(&arrays);
    let stubs = [allocator(EFFECTS_ALLOCS)];
    let watch = watch(&arrays);
    let case = Case { point: points::EFFECTS_INITIALIZE.base, writes: &w, regs: regs(), stack: &[], stubs: &stubs, watch: &watch };
    check("175b50 retail", &case, &effects);
}

#[test]
fn an_allocation_of_0_leaves_its_global_0_as_the_lifted_one_does() {
    let arrays = effect_arrays();
    let w = world(&arrays);
    let stubs = [allocator(EFFECTS_ALLOCS_NULL)];
    let watch = watch(&arrays);
    let case = Case { point: points::EFFECTS_INITIALIZE.base, writes: &w, regs: regs(), stack: &[], stubs: &stubs, watch: &watch };
    check("175b50 null allocations", &case, &effects);
}

#[test]
fn the_particle_initialiser_makes_what_the_lifted_one_makes() {
    let arrays: Vec<_> = fx::PARTICLE_ARRAYS.into_iter().zip([P0, P1, P2, P3]).collect();
    let w = world(&arrays);
    let stubs = [allocator(PARTICLE_ALLOCS)];
    let watch = watch(&arrays);
    let case = Case { point: points::PARTICLES_INITIALIZE.base, writes: &w, regs: regs(), stack: &[], stubs: &stubs, watch: &watch };
    check("173de0 retail", &case, &particles);
}

fn light_case(name: &str, array: u32) {
    let arrays = [(lights::LIGHTS, L0)];
    let mut w = world(&arrays);
    put(&mut w, lights::ARENA_BASE, ARENA);
    put(&mut w, lights::ARENA_USED, USED);
    put(&mut w, lights::GLOBALS, JUNK);
    junk(&mut w, ARENA + USED, lights::GLOBALS_SIZE, 99);
    let alloc = if array == 0 { LIGHT_ALLOC_NULL } else { LIGHT_ALLOC };
    let stubs = [allocator(alloc), Stub::new(lights::SIZE_CRC, 1, 4, 0x5150), Stub::new(lights::CLUSTERS_CREATE, 3, 0xc, 0x5151)];
    let mut watch = watch(&arrays);
    watch.extend([(lights::ARENA_USED, 4), (lights::GLOBALS, 4), (ARENA + USED, lights::GLOBALS_SIZE)]);
    let case = Case { point: points::LIGHTS_INITIALIZE.base, writes: &w, regs: regs(), stack: &[], stubs: &stubs, watch: &watch };
    check(name, &case, &lights_retail);
}

#[test]
fn the_light_initialiser_makes_what_the_lifted_one_makes() {
    light_case("bffa0 retail", L0);
}

/// No array: no cluster table, and `eax` is `0x163ba0`'s.
#[test]
fn a_light_allocation_of_0_skips_the_cluster_table_as_the_lifted_one_does() {
    light_case("bffa0 null allocation", 0);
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
    g.map(OUTSIDE, asked);
    for (at, bytes) in world(&arrays) {
        g.put(at, &bytes);
    }
    let entry = move |cx: Cx| -> EntryFuture { Box::pin(effects_entry(cx, fx_places)) };
    let mut n = 0;
    let run = testing::run(&entry, g, Regs { esp: STACK, ..regs() }, |c, _| {
        assert_eq!(c.target, fx::ALLOCATE);
        assert_eq!(c.ecx, Some(OBJECT));
        let (a, at) = arrays[n];
        assert_eq!(c.args, [a.arena_bytes()], "allocation {n}: retail's bytes");
        n += 1;
        Regs { eax: at, ..Default::default() }
    });
    assert_eq!(run.result.clone().unwrap().eax, 0);
    let m = &run.guest;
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
