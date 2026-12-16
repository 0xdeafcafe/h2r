//! The readers against their lifted bodies on retail data
//! (`crate::lifted_diff`, which needs the base XBE), and on wide hits past
//! 65,535 surfaces from `sim_collision::wide_level` (which need nothing).
//! The whole path from J is `a_wide_hit_past_65535_reads_back_after_the_tick`
//! in `crates/engine/engine/tests/sim_collision_differential/query.rs`.

use super::impulse::impulse_entry;
use super::sector::{self, NoBlock, SurfaceRefs, Words, sector_entry, wide_sector};
use super::*;
use crate::lifted_diff::{Case, STACK, Stub, Writes, check, check_masked, put, putf, Rng};
use guest_layout::entry::{Cx, EntryFuture, GuestCall, Regs, f80_from_f32, testing};
use guest_layout::testing::FakeGuest;
use sim_collision::bsp::wide::past_caps;
use sim_collision::synth::CONSTS;
use sim_collision::wide_level::{WideHit, WideLevel};

/// The frame `0x10cf80` keeps below its entry `ESP`.
const F: u32 = STACK - 0xb0;

const OBJS: u32 = 0x0060_0000;
const HEADERS: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const VECTOR: u32 = 0x0060_2000;
const RNG_STATE: u32 = 0x0060_2100;
const UP_VECTOR: u32 = 0x0060_2200;
const GLOBALS: u32 = 0x0060_2300;
const TAGS: u32 = 0x0060_2400;
const DEFINITION: u32 = 0x0060_2500;
const BSP: u32 = 0x0060_3000;
const SURFACES: u32 = 0x0060_3100;
const PLANES: u32 = 0x0060_3400;
const STRUCT: u32 = 0x0060_4000;
const PLACEMENTS: u32 = 0x0060_4200;
const DEFINITIONS: u32 = 0x0060_4800;
const INSTANCE_SURFACES: u32 = 0x0060_5000;
const INSTANCE_PLANES: u32 = 0x0060_5400;
const PATHFINDING: u32 = 0x0060_6000;
const REFS: u32 = 0x0060_6100;
const NODES: u32 = 0x0060_6200;
const RECORDS: u32 = 0x0060_6800;
const LISTS: u32 = 0x0060_6c00;
const INSTANCES: u32 = 0x0060_7000;
const POINT: u32 = 0x0060_7100;
const TIME: u32 = 0x0060_7200;

/// Slot 3, salt `0xe203`.
const OBJECT: u32 = 0xe203_0003;
/// The definition's tag: slot 2.
const TAG: u32 = 0x0005_0002;

/// Tests that install a wide level, one at a time: the level is
/// process-wide, and the decal tests install one too.
use crate::lifted_diff::WIDE_LEVEL as LEVEL;

fn impulse(cx: Cx) -> EntryFuture {
    Box::pin(impulse_entry(cx))
}

fn sector_fn(cx: Cx) -> EntryFuture {
    Box::pin(sector_entry(cx))
}

fn words(w: &mut Writes, at: u32, v: &[u32]) {
    for (i, &x) in v.iter().enumerate() {
        put(w, at + 4 * i as u32, x);
    }
}

fn floats(w: &mut Writes, at: u32, n: u32, rng: &mut Rng) {
    for i in 0..n {
        putf(w, at + 4 * i, rng.float());
    }
}

fn half(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn byte(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

/// The globals and object table both bodies read.
fn objects(w: &mut Writes) {
    put(w, 0x004e_0300, OBJS);
    put(w, OBJS + 0x44, HEADERS);
    put(w, HEADERS + 3 * 12 + 8, BODY);
}

/// One input to `0x10cf80`: the body, its rest record and planes, the
/// marker's block, the generator, the up vector; and its stubs.
fn impulse_case(rng: &mut Rng) -> (Writes, [u32; 2], Vec<Stub>) {
    let mut w = Writes::new();
    // The frame starts zero on both sides.
    w.push((F, vec![0; 0xb0]));
    objects(&mut w);
    put(&mut w, 0x004e_0340, BSP);
    put(&mut w, 0x004e_0348, STRUCT);
    put(&mut w, 0x004e_3b44, TAGS);
    put(&mut w, 0x004e_6948, GLOBALS);
    put(&mut w, 0x004e_7408, RNG_STATE);
    put(&mut w, 0x0046_87b0, UP_VECTOR);

    let flags = rng.pick(&[0x20, 0x20, 0x60, 0x40, 0, 0x21, 0xa0]) as u8;
    byte(&mut w, BODY + 0x12c, flags);
    byte(&mut w, BODY + 0x12d, 0);
    put(&mut w, BODY + 0x14, rng.pick(&[NONE, NONE, NONE, 5]));
    put(&mut w, BODY, TAG);
    put(&mut w, GLOBALS + 8, rng.pick(&[0, 2]));
    put(&mut w, TAGS + 2 * 16 + 8, DEFINITION);
    put(&mut w, DEFINITION + 0xbc, rng.pick(&[0, 1, 2, 3]));
    let vector = rng.pick(&[0, 1, 2]);
    for k in 0..3 {
        let x = match vector {
            0 => rng.float(),
            1 => rng.float() * 0.001,
            _ => 0.0,
        };
        putf(&mut w, VECTOR + 4 * k, x);
    }
    // The rest record: an instance or none, a surface (never none: a
    // retail map's record names one), and the rows and planes it reaches.
    let instance = rng.pick(&[0xffff, 0xffff, 1]) as u16;
    half(&mut w, BODY + 0x132, instance);
    half(&mut w, BODY + 0x134, rng.pick(&[0, 1, 2, 3]) as u16);
    for (surfaces, planes) in [(SURFACES, PLANES), (INSTANCE_SURFACES, INSTANCE_PLANES)] {
        for s in 0..4 {
            let word = rng.pick(&[0, 1, 2, 3]) | rng.pick(&[0, 0x8000]);
            half(&mut w, surfaces + 8 * s, word as u16);
        }
        floats(&mut w, planes, 16, rng);
    }
    put(&mut w, BSP + 0x2c, SURFACES);
    put(&mut w, BSP + 0xc, PLANES);
    put(&mut w, STRUCT + 0x144, PLACEMENTS);
    put(&mut w, STRUCT + 0x13c, DEFINITIONS);
    floats(&mut w, PLACEMENTS + 0x58, 13, rng);
    half(&mut w, PLACEMENTS + 0x58 + 0x34, 1);
    put(&mut w, DEFINITIONS + 0xc8 + 0x70 + 0x2c, INSTANCE_SURFACES);
    put(&mut w, DEFINITIONS + 0xc8 + 0x70 + 0xc, INSTANCE_PLANES);
    // The marker's forward and point, the body's position and velocity.
    floats(&mut w, F + 0x94, 6, rng);
    floats(&mut w, BODY + 0x88, 6, rng);
    put(&mut w, BODY + 0x14c, rng.pick(&[NONE, 0]));
    byte(&mut w, BODY + 0xc1, rng.pick(&[0, 1]) as u8);
    put(&mut w, RNG_STATE, rng.next());
    floats(&mut w, UP_VECTOR, 3, rng);

    let marker = Stub { ecx_low: true, ..Stub::new(0x000b_8d30, 3, 12, rng.pick(&[0, 1, 0x1_0000])) };
    let normal = rng.pick(&[0, 1.0f32.to_bits(), (-0.5f32).to_bits()]);
    let range = Stub { st0: Some(f80_from_f32(rng.float())), ..Stub::new(0x0002_59d0, 2, 8, 0) };
    let stubs = vec![
        Stub::new(0x0010_d4e0, 0, 0, 0),
        marker,
        Stub::new(0x000b_75a0, 3, 12, 0),
        Stub::new(0x0010_c850, 0, 0, 0),
        range,
        Stub { xmm0: normal, ..Stub::new(0x0003_0bf0, 0, 0, 0) },
        Stub::new(0x0014_62e0, 0, 0, 0),
        Stub::new(0x000b_77d0, 1, 4, 0),
        Stub::new(0x0010_d5f0, 0, 0, 0),
    ];
    (w, [OBJECT, rng.pick(&[0, 1, 0x100])], stubs)
}

#[test]
fn the_impulse_matches_the_lifted_body() {
    for seed in 0..400 {
        let mut rng = Rng::new(seed);
        let (writes, stack, stubs) = impulse_case(&mut rng);
        let case = Case {
            point: points::ITEM_IMPULSE.base,
            writes: &writes,
            regs: Regs { eax: VECTOR, ecx: 0x1234_5678, edx: 0x9abc_def0, ..Regs::default() },
            stack: &stack,
            stubs: &stubs,
            // The spin, the point and position, the length, the plane and
            // the angular velocity, the draw; and the generator.
            watch: &[(F + 0x10, 0x30), (RNG_STATE, 4)],
        };
        // Its callers read no register back.
        if !check_masked(&format!("item impulse, seed {seed}"), &case, &impulse, 0) {
            return;
        }
    }
}

/// The pathfinding block: `sectors` sectors, refs for four structure
/// surfaces, a 2D BSP of `nodes` nodes whose children only point forward,
/// four records with object lists, and two instances.
fn pathfinding(w: &mut Writes, rng: &mut Rng) {
    put(w, 0x004e_0348, STRUCT);
    put(w, STRUCT + 0xc4, rng.pick(&[1, 1, 1, 0]));
    put(w, STRUCT + 0xc8, rng.pick(&[PATHFINDING, PATHFINDING, PATHFINDING, 0]));
    put(w, PATHFINDING, rng.pick(&[8, 20]));
    put(w, PATHFINDING + 0x10, rng.pick(&[4, 2]));
    put(w, PATHFINDING + 0x14, REFS);
    let nodes = 6;
    put(w, PATHFINDING + 0x18, rng.pick(&[nodes, 3]));
    put(w, PATHFINDING + 0x1c, NODES);
    let child = |rng: &mut Rng, i: u32| match rng.next() % 4 {
        0 => NONE,
        1 => rng.next() % 24,
        _ if i + 1 < nodes => 0x8000_0000 | (i + 1 + rng.next() % (nodes - i - 1)),
        _ => rng.next() % 12,
    };
    for s in 0..4 {
        let r = match rng.next() % 3 {
            0 => 0x8000_0000 | (rng.next() % nodes),
            1 => rng.next() % 10,
            _ => NONE,
        };
        put(w, REFS + 4 * s, r);
    }
    for i in 0..nodes {
        let n = NODES + 20 * i;
        floats(w, n, 3, rng);
        put(w, n + 0xc, child(rng, i));
        put(w, n + 0x10, child(rng, i));
    }
    put(w, PATHFINDING + 0x30, rng.pick(&[4, 2]));
    put(w, PATHFINDING + 0x34, RECORDS);
    for r in 0..4 {
        let rec = RECORDS + 0x1c * r;
        let first = rng.pick(&[NONE, 0, 3, 6]);
        put(w, rec + 4, first);
        put(w, rec + 8, first.wrapping_add(rng.pick(&[0, 2, 5])));
        put(w, rec + 0xc, rng.pick(&[0, 2, 3]));
        put(w, rec + 0x10, LISTS + 0x40 * r);
        for e in 0..3 {
            let entry = LISTS + 0x40 * r + 16 * e;
            put(w, entry, 0x100 + e);
            let first = rng.pick(&[NONE, 1, 4]);
            put(w, entry + 4, first);
            put(w, entry + 8, first.wrapping_add(rng.pick(&[0, 3])));
        }
    }
    put(w, PATHFINDING + 0x40, 2);
    put(w, PATHFINDING + 0x44, INSTANCES);
    for i in 0..2 {
        half(w, INSTANCES + 4 * i, rng.pick(&[0, 1, 3, 5, 0xffff]) as u16);
    }
    floats(w, POINT, 3, rng);
}

#[test]
fn the_sector_matches_the_lifted_body() {
    for seed in 0..600 {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        pathfinding(&mut w, &mut rng);
        objects(&mut w);
        byte(&mut w, BODY + 0xaa, rng.pick(&[6, 7, 1]) as u8);
        half(&mut w, BODY + 0x130, rng.pick(&[0, 1, 3, 9, 0xffff]) as u16);
        half(&mut w, BODY + 0x1d4, rng.pick(&[0, 2, 0x8000]) as u16);
        put(&mut w, 0x004e_0340, rng.pick(&[BSP, BSP, BSP, 0]));
        put(&mut w, BSP + 0x2c, SURFACES);
        put(&mut w, BSP + 0xc, PLANES);
        for s in 0..4 {
            let word = rng.pick(&[0, 1, 2, 3]) | rng.pick(&[0, 0x8000]);
            half(&mut w, SURFACES + 8 * s, word as u16);
        }
        // Planes that reach each axis and sign, ties and zeros among them.
        for k in 0..16 {
            let x = match rng.next() % 4 {
                0 => rng.pick(&[1.0f32.to_bits(), (-1.0f32).to_bits(), 0, 0x8000_0000]),
                _ => rng.float().to_bits(),
            };
            put(&mut w, PLANES + 4 * k, x);
        }
        let object = rng.pick(&[NONE, NONE, OBJECT]);
        let instance = rng.pick(&[NONE, NONE, 0, 1, 2]);
        let surface = rng.pick(&[NONE, 0, 1, 2, 3, 4, 0x8000_0001]);
        let key = rng.pick(&[0x100, 0x101, 0x102, 7]);
        let case = Case {
            point: points::PATH_SECTOR_OF_HIT.base,
            writes: &w,
            regs: Regs { eax: instance, ecx: object, ..Regs::default() },
            stack: &[surface, key, POINT],
            stubs: &[],
            watch: &[],
        };
        if !check(&format!("path sector, seed {seed}"), &case, &sector_fn) {
            return;
        }
    }
}

/// A surface's ref, the test's block.
struct Refs(u32);

impl SurfaceRefs for Refs {
    fn surface_ref(&self, _bsp: u32, _surface: u32) -> Option<u32> {
        Some(self.0)
    }
}

fn guest(w: &Writes) -> FakeGuest {
    let mut g = FakeGuest::new();
    for (at, bytes) in w {
        g.put(*at, bytes);
    }
    g
}

/// The hit on the wall's surface past 65,535 (`past_caps::HIGH`), written
/// to `record` in `tick`: its plane is the wall's (`x = 0`), flipped.
fn high_hit(record: u32, tick: u32) -> WideHit {
    let hit = sim_collision::Hit {
        fraction: 0.5f32.to_bits(),
        plane_addr: 0,
        crossed: past_caps::WALL,
        leaf: past_caps::FRONT,
        surface: past_caps::HIGH,
        plane: 0,
        surface_plane: past_caps::WALL,
        flip: true,
        flags: 0,
        breakable: 0,
        material: 6,
    };
    WideHit::new(0, &hit, record, tick)
}

#[test]
fn a_wide_surface_past_65535_names_the_sector_a_guest_surface_on_its_plane_does() {
    for seed in 0..200 {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        pathfinding(&mut w, &mut rng);
        put(&mut w, STRUCT + 0xc4, 1);
        put(&mut w, STRUCT + 0xc8, PATHFINDING);
        put(&mut w, PATHFINDING + 0x10, 4);
        put(&mut w, 0x004e_0340, BSP);
        put(&mut w, BSP + 0x2c, SURFACES);
        put(&mut w, BSP + 0xc, PLANES);
        // Guest surface 1 lies on the wall's plane, flipped, as the wide
        // surface does.
        half(&mut w, SURFACES + 8, 0x8000);
        words(&mut w, PLANES, &[1.0f32.to_bits(), 0, 0, 0]);
        let m = guest(&w);
        let retail = sector::sector(
            &m,
            &Words { instance: NONE, object: NONE, surface: 1, key: 0, point: POINT },
        )
        .unwrap();
        let r = m.u32(REFS + 4).unwrap();
        let hit = high_hit(0x00d0_0000, 5);
        let plane = sim_collision::wide_level::WidePlane {
            id: hit.plane,
            plane: [1.0f32.to_bits(), 0, 0, 0],
            flip: true,
        };
        let wide = wide_sector(&m, &hit, &plane, &Refs(r), POINT).unwrap();
        assert_eq!(wide, retail, "seed {seed}");
    }
    assert_eq!(NoBlock.surface_ref(0, past_caps::HIGH), None);
}

/// A level of one BSP, `past_caps::past_caps`, named by `name`.
fn level(name: u32) -> WideLevel {
    let block = sim_collision::bsp::encode_collision(&[past_caps::past_caps()]);
    let mut level = WideLevel::new();
    level.add_block(&block, &past_caps::LIMITS, &CONSTS, &[name]).unwrap();
    level
}

#[test]
fn the_rest_write_holds_a_wide_hit_for_its_item_until_the_item_lets_it_go() {
    const WIDE: u32 = 0x0065_0000;
    const ESP: u32 = 0x0070_0000;
    const TICK: u32 = 41;
    let record = ESP + 0x58;
    let mut w = Writes::new();
    objects(&mut w);
    put(&mut w, ESP + 0x140, OBJECT);
    put(&mut w, 0x004e_0340, WIDE);
    put(&mut w, points::GAME_TIME.base, TIME);
    put(&mut w, TIME + 8, TICK);
    // J's record: a structure hit with no surface word.
    put(&mut w, record, 1);
    put(&mut w, record + 0x3c, NONE);
    put(&mut w, record + 0x50, NONE);
    let mut m = guest(&w);

    let _one = LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    wide_level::install(level(WIDE));
    wide_level::hits().insert(high_hit(record, TICK));
    sites::rest_write(&m, ESP, BODY);
    let held = wide_level::held_surface_of(OBJECT);
    // The tick moves on; the held hit stays.
    m.put_u32(TIME + 8, TICK + 1);
    wide_level::clear_hits(TICK + 1);
    let gone = wide_level::hit_of(record, TICK);
    let still = wide_level::held_plane_of(OBJECT);
    // A copy of a result with no wide hit lets it go.
    sites::rest_write(&m, ESP, BODY);
    let released = wide_level::held_surface_of(OBJECT);
    wide_level::hits().insert(high_hit(record, TICK + 1));
    sites::rest_write(&m, ESP, BODY);
    let deleted = wide_level::release_held(OBJECT);
    wide_level::install(WideLevel::new());

    assert_eq!(held.map(|(b, s)| (b, s.get())), Some((0, past_caps::HIGH)));
    assert_eq!(gone, None);
    assert_eq!(still.map(|p| (p.id.get(), p.flip)), Some((past_caps::WALL, true)));
    assert_eq!(released, None);
    assert!(deleted);
}

#[test]
fn the_impulse_snaps_onto_the_held_wide_plane_after_the_tick_moved_on() {
    const WIDE: u32 = 0x0065_0000;
    const RECORD: u32 = 0x0070_0000;
    let mut w = Writes::new();
    objects(&mut w);
    put(&mut w, 0x004e_0340, WIDE);
    byte(&mut w, BODY + 0x12c, 0x20);
    put(&mut w, BODY + 0x14, NONE);
    half(&mut w, BODY + 0x132, 0xffff);
    half(&mut w, BODY + 0x134, 0xffff);
    put(&mut w, BODY + 0x14c, 0);
    words(&mut w, VECTOR, &[1.0f32.to_bits(), 0, 0]);
    // The marker's point: in front of the wall's flipped plane.
    words(&mut w, F + 0xa0, &[1.0f32.to_bits(), 2.0f32.to_bits(), 3.0f32.to_bits()]);
    put(&mut w, 0x004e_7408, RNG_STATE);
    put(&mut w, 0x0046_87b0, UP_VECTOR);
    // The arguments: the object, no flag.
    put(&mut w, STACK + 4, OBJECT);
    put(&mut w, STACK + 8, 0);
    let mut g = guest(&w);
    g.map(STACK - 0x3000, 0x3800);
    g.map(BODY, 0x200);
    g.map(RNG_STATE, 0x200);

    let _one = LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    wide_level::install(level(WIDE));
    wide_level::hits().insert(high_hit(RECORD, 7));
    wide_level::hits().hold(RECORD, 7, OBJECT);
    wide_level::clear_hits(8);
    let mut placed = None;
    let run = testing::run(&impulse, g, Regs { eax: VECTOR, esp: STACK, ..Regs::default() }, |c: &GuestCall, m| {
        if c.target == 0x000b_75a0 {
            placed = Some([0, 4, 8].map(|o| m.u32(c.eax.unwrap() + o).unwrap()));
        }
        Regs { eax: u32::from(c.target == 0x000b_8d30), xmm0: u128::from(1.0f32.to_bits()), ..Regs::default() }
    });
    wide_level::install(WideLevel::new());
    run.result.unwrap();

    // The plane is `x = 0` flipped: `-1, 0, 0, 0` (`0.0 - 0.0` is `+0`). The point goes to
    // 0.05 in front of it, as `0x10cf80` moves it.
    let k = 0.05f32 - -1.0f32;
    let want = [1.0f32 - k, 2.0, 3.0].map(f32::to_bits);
    assert_eq!(placed, Some(want));
}

/// On a wide map the sector's refs are the installed level's path refs
/// block, one per structure surface, past 16 bits too.
#[test]
fn the_level_refs_answer_from_the_installed_path_refs_block() {
    const WIDE: u32 = 0x0065_0000;
    let mut l = level(WIDE);
    let n = l.bsp(0).unwrap().surfaces.len() as u32;
    let refs: Vec<u32> = (0..n).map(|s| s ^ 0x8000_0000).collect();
    l.set_path_refs(0, refs).unwrap();

    let _one = LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    let before = sector::level_refs().surface_ref(0, past_caps::HIGH);
    wide_level::install(l);
    let high = sector::level_refs().surface_ref(0, past_caps::HIGH);
    let past = sector::level_refs().surface_ref(0, n);
    wide_level::install(WideLevel::new());

    assert_eq!(before, None, "no level installed");
    assert_eq!(high, Some(past_caps::HIGH ^ 0x8000_0000));
    assert_eq!(past, None, "past the structure's surfaces");
}

/// The sector sites take a wide hit only when the record names no object,
/// no instance and no surface.
#[test]
fn a_sector_site_takes_only_a_hit_named_by_its_surface_alone() {
    const WIDE: u32 = 0x0065_0000;
    const RECORD: u32 = 0x0070_0000;
    const TICK: u32 = 9;
    let mut w = Writes::new();
    put(&mut w, 0x004e_0340, WIDE);
    put(&mut w, points::GAME_TIME.base, TIME);
    put(&mut w, TIME + 8, TICK);
    put(&mut w, RECORD, 1);
    put(&mut w, RECORD + 0x3c, NONE);
    put(&mut w, RECORD + 0x50, NONE);
    let m = guest(&w);

    let _one = LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    wide_level::install(level(WIDE));
    wide_level::hits().insert(high_hit(RECORD, TICK));
    let found = record_hit(&m, RECORD);
    let on_object = sites::record_sector(&m, RECORD, [OBJECT, NONE, NONE], POINT);
    let on_instance = sites::record_sector(&m, RECORD, [NONE, 0, NONE], POINT);
    let with_surface = sites::record_sector(&m, RECORD, [NONE, NONE, 3], POINT);
    let other_tick = wide_level::hit_of(RECORD, TICK + 1);
    wide_level::install(WideLevel::new());
    let retail = record_hit(&m, RECORD);

    assert_eq!(found.map(|h| h.surface.get()), Some(past_caps::HIGH));
    assert_eq!((on_object, on_instance, with_surface), (None, None, None));
    assert_eq!(other_tick, None);
    assert_eq!(retail, None, "a retail map has no wide hit");
}
