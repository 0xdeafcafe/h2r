//! The pane break and its shatter against the lifted `0x184060` and
//! `0x184440` on retail data (`crate::lifted_diff`, which needs the base
//! XBE): every guest call with its registers, arguments and the blocks it
//! reads (each shard's position and velocity, the sound's record), the
//! glass mask, the random stream and the monitor byte. Then the same break
//! on a wide map, whose header is empty and whose seed is none, against
//! the guest one.

use super::*;
use crate::lifted_diff::{Case, Pointee, STACK, Stub, Writes, check_image, put, putf};
use guest_layout::entry::{EntryFn, Regs, f80_from_f32, testing};
use guest_layout::testing::FakeGuest;

const W: u32 = 0x0068_0000;
const SBSP: u32 = W;
const HEADER: u32 = W + 0x400;
const PLANES_AT: u32 = W + 0x800;
const SURFACES_AT: u32 = W + 0x900;
const EDGES_AT: u32 = W + 0xa00;
const VERTICES_AT: u32 = W + 0xb00;
const MATERIALS: u32 = W + 0xc00;
const GLOBALS_BLOCK: u32 = W + 0xd00;
const DEFS_AT: u32 = W + 0xe00;
const TAG_TABLE: u32 = W + 0x1000;
/// The tag index header `[0x547f00]` points at: the typed store reads the tag count there.
const TAG_INDEX_AT: u32 = W + 0x1300;
const PANE_DATA: u32 = W + 0x1400;
const ENTRIES: u32 = W + 0x1500;
const DAMAGE_DATA: u32 = W + 0x1800;
const PACKET: u32 = W + 0x1c00;
const MASK: u32 = W + 0x2000;
const STREAM: u32 = W + 0x3400;
const SYSTEM_ARRAY: u32 = W + 0x3500;
const SYSTEM_RECORDS: u32 = W + 0x3600;
const START: u32 = W + 0x3800;
const PLACEMENT_ROWS: u32 = W + 0x3900;
const DEFINITIONS_AT: u32 = W + 0x3a00;
const KEY_ROWS: u32 = W + 0x3c00;
/// A wide map's empty header.
pub(super) const WIDE_HEADER: u32 = W + 0x4000;

/// The material definition `0x188690` answers (global material 2).
const DEFINITION: u32 = DEFS_AT + 2 * 0xb4;
/// Tag handles: the pane's effect, the damage, two particle tags and one
/// of another class.
const EFFECT: u32 = 0xe001_0001;
const DAMAGE: u32 = 0xe002_0002;
const PRT3_TAG: u32 = 0xe003_0003;
const PRTM_TAG: u32 = 0xe004_0004;
const OTHER_TAG: u32 = 0xe005_0005;
const SOUND_TAG: u32 = 0xe006_0006;
/// The particle tag objects' method `+0x50` (both tables name it).
const VIRTUAL: u32 = 0x0022_43a0;
const PANE: u32 = 3;
const NONE16: u16 = 0xffff;

fn h(w: &mut Writes, at: u32, v: &[u16]) {
    w.push((at, v.iter().flat_map(|x| x.to_le_bytes()).collect()));
}

fn words(w: &mut Writes, at: u32, v: &[u32]) {
    w.push((at, v.iter().flat_map(|x| x.to_le_bytes()).collect()));
}

fn f(v: f32) -> u32 {
    v.to_bits()
}

/// The BSP: a pane of two triangles (surfaces 0 and 1, the second flipped)
/// sharing the diagonal, and a third surface of another pane across an
/// edge, which the flood leaves.
fn bsp_writes(w: &mut Writes, header: u32) {
    // The empty blocks point at the header: `wide_level`'s image starts
    // there, and a read at 0 faults in it even for no bytes.
    let mut words16: Vec<u32> = (0..16).map(|k| if k % 2 == 1 { header } else { 0 }).collect();
    words16[2..4].copy_from_slice(&[1, PLANES_AT]);
    words16[10..12].copy_from_slice(&[3, SURFACES_AT]);
    words16[12..14].copy_from_slice(&[7, EDGES_AT]);
    words16[14..16].copy_from_slice(&[5, VERTICES_AT]);
    words(w, header, &words16);
    words(w, PLANES_AT, &[f(0.28), f(0.96), f(0.0), f(0.125)]);
    // plane, first edge, flags | breakable << 8, material.
    h(w, SURFACES_AT, &[0, 0, 8 | (PANE as u16) << 8, 0, 0x8000, 2, 8 | (PANE as u16) << 8, 0, 0, 1, 8 | 4 << 8, 0]);
    h(
        w,
        EDGES_AT,
        &[
            0, 1, 1, NONE16, 0, NONE16, // 0: v0 -> v1
            1, 2, 2, 5, 0, 2, //            1: v1 -> v2, right surface 2
            2, 0, 0, 3, 0, 1, //            2: v2 -> v0, right surface 1
            2, 3, 4, NONE16, 1, NONE16, // 3: v2 -> v3
            3, 0, 2, NONE16, 1, NONE16, // 4: v3 -> v0
            1, 4, 6, NONE16, 2, NONE16, // 5: v1 -> v4
            4, 2, 1, NONE16, 2, NONE16, // 6: v4 -> v2
        ],
    );
    let points = [[0.0, 0.0, 0.0], [2.0, -0.5, 0.0], [2.0, -0.5, 1.5], [0.0, 0.0, 1.5], [3.0, -0.75, 0.5]];
    let v: Vec<u32> = points.iter().flat_map(|p: &[f32; 3]| [f(p[0]), f(p[1]), f(p[2]), 0]).collect();
    words(w, VERTICES_AT, &v);
}

/// What a case varies.
#[derive(Clone, Copy)]
struct Scene {
    instance: u32,
    pane: u32,
    flags: u32,
    seed: u32,
    stream: u32,
    spacing: f32,
    exponent: f32,
    sound: u32,
    glass_on: bool,
    whole: bool,
}

const SCENE: Scene = Scene {
    instance: NONE,
    pane: PANE,
    flags: 0x100,
    seed: 0,
    stream: 0x1234_5678,
    spacing: 0.5,
    exponent: 0.5,
    sound: SOUND_TAG,
    glass_on: true,
    whole: true,
};

fn writes(s: &Scene, structure_header: u32) -> Writes {
    let mut w = Writes::new();
    bsp_writes(&mut w, HEADER);
    // The structure.
    put(&mut w, SBSP + 0x10, MATERIALS);
    put(&mut w, SBSP + 0x18, structure_header);
    put(&mut w, SBSP + 0x13c, DEFINITIONS_AT);
    put(&mut w, SBSP + 0x144, PLACEMENT_ROWS);
    put(&mut w, SBSP + 0x20c, 2);
    put(&mut w, SBSP + 0x210, KEY_ROWS);
    h(&mut w, KEY_ROWS, &[5, PANE as u16]);
    h(&mut w, KEY_ROWS + 0x20, &[s.instance as u16, PANE as u16]);
    h(&mut w, MATERIALS + 8, &[2]);
    put(&mut w, GLOBALS_BLOCK + 0x150, 5);
    put(&mut w, GLOBALS_BLOCK + 0x154, DEFS_AT);
    words(&mut w, DEFINITION + 0x10, &[f(1.0), f(2.0)]);
    put(&mut w, DEFINITION + 0x34, EFFECT);
    // Placement 1 (scaled, turned, moved) of definition 0, whose header is
    // the same geometry.
    let p = PLACEMENT_ROWS + 0x58;
    words(
        &mut w,
        p,
        &[1.5, 0.8, 0.6, 0.0, -0.6, 0.8, 0.0, 0.0, 0.0, 1.0, 10.0, 20.0, 30.0].map(f),
    );
    h(&mut w, p + 0x34, &[0]);
    bsp_writes(&mut w, DEFINITIONS_AT + 0x70);
    // Tags.
    for (i, class, data) in [
        (1, 0x6762_6c73, PANE_DATA),
        (2, 0x6a70_7421, DAMAGE_DATA),
        (3, 0x7072_7433, 0),
        (4, 0x5052_544d, 0),
        (5, 0x736e_6421, 0),
    ] {
        // The damage's entry holds its datum: the typed store matches it whole.
        let datum = if i == 2 { DAMAGE } else { 0 };
        words(&mut w, TAG_TABLE + 16 * i, &[class, datum, data, 0]);
    }
    put(&mut w, TAG_INDEX_AT + 0x18, 6);
    putf(&mut w, PANE_DATA, 5.0);
    words(&mut w, PANE_DATA + 0x10, &[s.sound, 4, ENTRIES]);
    putf(&mut w, PANE_DATA + 0x1c, s.spacing);
    // Keep the particle LOD widths distinct from the pane's spacing.
    let entry = |w: &mut Writes, i: u32, tag: u32, fade: f32, count: u32| {
        put(w, ENTRIES + 0x38 * i + 4, tag);
        putf(w, ENTRIES + 0x38 * i + 0x1c, fade);
        put(w, ENTRIES + 0x38 * i + 0x30, count);
    };
    entry(&mut w, 0, NONE, 1.0, 1);
    entry(&mut w, 1, PRT3_TAG, 0.75, 1);
    entry(&mut w, 2, OTHER_TAG, 1.0, 1);
    entry(&mut w, 3, PRTM_TAG, 1e-6, 2);
    words(&mut w, DAMAGE_DATA + 0x1c, &[f(2.0), f(0.5), f(1.5)]);
    words(&mut w, DAMAGE_DATA + 0x50, &[7, 9]);
    words(&mut w, DAMAGE_DATA + 0xb0, &[f(3.0), f(4.0), f(2.0), f(1.5), f(3.0), f(s.exponent)]);
    words(&mut w, PACKET, &[DAMAGE, s.flags]);
    words(&mut w, PACKET + 0x1c, &[0x11, 0x22]);
    words(&mut w, PACKET + 0x30, &[f(1.0), f(0.1), f(0.7), f(0.0), f(-1.0), f(0.25)]);
    putf(&mut w, PACKET + 0x54, 1.0);
    // The mask: on, pane 3 whole for the structure and instance 1.
    let mut mask = vec![0u8; 0x300];
    mask[0] = u8::from(s.glass_on);
    if s.whole {
        mask[1..5].fill(0xff);
        mask[0x202..0x206].fill(0xff);
    }
    w.push((MASK, mask));
    words(&mut w, STREAM, &[s.stream, s.stream ^ 0x9e37_79b9]);
    put(&mut w, SYSTEM_ARRAY + 0x44, SYSTEM_RECORDS);
    words(&mut w, START, &[f(0.0), f(0.0), f(0.5)]);
    // The globals.
    put(&mut w, GLASS, MASK);
    h(&mut w, BSP_INDEX, &[0]);
    put(&mut w, STRUCTURE, SBSP);
    put(&mut w, STRUCTURE_BSP, structure_header);
    put(&mut w, GLOBALS, GLOBALS_BLOCK);
    put(&mut w, TAGS, TAG_TABLE);
    put(&mut w, guest_layout::global::TAG_INDEX.base, TAG_INDEX_AT);
    put(&mut w, RANDOM, STREAM);
    put(&mut w, SYSTEMS, SYSTEM_ARRAY);
    put(&mut w, START_VELOCITY, START);
    put(&mut w, SOUND_WORD, 0x0000_1234);
    w.push((MONITOR_BYTE, vec![1, 0, 0, 0]));
    w
}

fn stubs() -> Vec<Stub> {
    vec![
    Stub { xmm0: 0x4040_0000, ..Stub::new(MATERIAL, 1, 4, DEFINITION) },
    Stub { xmm0: 0x4040_0000, ..Stub::new(DAMAGE_SCALE, 2, 8, 0) },
    Stub { ecx_out: Some(0x1357_9bdf), ..Stub::new(MESSAGE, 3, 12, 0) },
    Stub { check_live_in: true, ..Stub::new(NOTIFY, 0, 0, 0) },
    Stub::new(KEY_ROW, 0, 0, 0),
    Stub::new(VIRTUAL, 1, 4, 0),
    Stub::new(SYSTEM_NEW, 4, 16, 0xe007_0007),
    Stub::new(SYSTEM_PLACE, 1, 4, 0),
    Stub {
        check_live_in: true,
        reads: &[(Pointee::Arg(1), 12), (Pointee::Arg(2), 12)],
        ..Stub::new(PARTICLE, 3, 12, 0)
    },
    // `pow` answers 0.37 whatever it takes.
    Stub { st_pops: 2, st0: Some(f80_from_f32(0.37)), ..Stub::new(POW, 0, 0, 0) },
    Stub::new(SOUND_PICK, 0, 0, 0x55),
    Stub { reads: &[(Pointee::Edx, 0x24)], ..Stub::new(SOUND, 1, 4, 0) },
    ]
}

const WATCH: &[(u32, u32)] = &[(MASK, 0x300), (STREAM, 8), (MONITOR_BYTE, 4)];

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(pane_break_entry(cx))
}

fn case_of(name: &str, s: &Scene) -> bool {
    // A new image: the store's damage record is decoded from it.
    crate::tag_store::reset();
    let w = writes(s, HEADER);
    let stubs = stubs();
    let case = Case {
        point: points::PANE_BREAK.base,
        writes: &w,
        regs: Regs { eax: s.instance, ..Regs::default() },
        stack: &[s.pane, PACKET, s.seed],
        stubs: &stubs,
        watch: WATCH,
    };
    check_image(name, &case, &entry, 0)
}

#[test]
fn a_forced_break_shatters_the_pane_as_retail_does() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    case_of("structure, forced", &SCENE);
    case_of("structure, seed on the second triangle", &Scene { seed: 1, ..SCENE });
    case_of("structure, no falloff power, no sound", &Scene { exponent: 0.0, sound: NONE, ..SCENE });
    case_of("structure, fallback spacing", &Scene { spacing: 1e-6, ..SCENE });
    case_of("structure, fine cells", &Scene { spacing: 0.3, ..SCENE });
    case_of("instance 1, placed", &Scene { instance: 1, ..SCENE });
}

#[test]
fn an_unforced_break_draws_as_retail_does() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    for i in 0..8u32 {
        let stream = 0x0100_0000u32.wrapping_mul(i).wrapping_add(0x1357_9bdf);
        case_of(&format!("unforced, stream {stream:#x}"), &Scene { flags: 0, stream, ..SCENE });
    }
}

#[test]
fn a_call_that_breaks_nothing_returns_as_retail_does() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    case_of("glass off", &Scene { glass_on: false, ..SCENE });
    case_of("pane already broken", &Scene { whole: false, ..SCENE });
}

/// The calls a typed run made, each with the blocks a shard's spawn and
/// the sound read.
fn run_typed(s: &Scene, structure_header: u32, wide: bool) -> (Vec<(u32, Vec<u32>, Vec<u8>)>, FakeGuest) {
    let stack = [s.pane, PACKET, if wide { NONE } else { s.seed }];
    run_with(s, structure_header, &entry, &stack, &Writes::new(), &stubs())
}

/// A typed run of `run` from `STACK` with `stack`'s arguments, over the
/// scene and then `extra`.
fn run_with(
    s: &Scene,
    structure_header: u32,
    run: &EntryFn,
    stack: &[u32],
    extra: &Writes,
    stubs: &[Stub],
) -> (Vec<(u32, Vec<u32>, Vec<u8>)>, FakeGuest) {
    // A new image: the store's damage record is decoded from it.
    crate::tag_store::reset();
    let mut g = FakeGuest::new();
    g.map(W, 0x5000).map(STACK - 0x3000, 0x3800).map(0x0043_0000, 0x10_0000).map(0x0051_0000, 0x1000);
    for (at, bytes) in writes(s, structure_header) {
        g.put(at, &bytes);
    }
    for (at, bytes) in extra {
        g.put(*at, bytes);
    }
    // The image words the bodies read.
    for (at, v) in [
        (0x0045_dbd8, 0),
        (0x0045_dbc0, f(1.0)),
        (0x0045_dbbc, f(0.5)),
        (0x0045_dbdc, 0x38d1_b717),
        (0x0044_aed4, 0x7f7f_ffff),
        (0x0044_09d4, 0xff7f_ffff),
        (0x0045_dc20, f(0.25)),
        (0x0045_df28, f(-1000.0)),
        (0x0045_dccc, f(1000.0)),
        (0x0045_dc00, f(10.0)),
        (0x0045_dc50, 0x3780_0080),
        (0x0043_ff08, f(1.5)),
        (0x0045_dc2c, f(0.75)),
        (0x0044_0b94, 0x0001_0002),
        (0x0044_0b98, 0x0001_0000),
        (0x0044_0b9c, 0x0000_0002),
        (0x0044_0ba0, 0x0002_0000),
        (0x0044_0ba4, 0x0002_0001),
        (0x0044_0ba8, 0x0001_0000),
        (PRT3_OBJECT, 0x0045_35f0),
        (PRTM_OBJECT, 0x0045_3598),
        (0x0045_35f0 + 0x50, VIRTUAL),
        (0x0045_3598 + 0x50, VIRTUAL),
    ] {
        g.put_u32(at, v);
    }
    g.put_u8(SHATTER_ON, 1);
    for (i, a) in stack.iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *a);
    }
    let mut seen = Vec::new();
    let run = testing::run(run, g, Regs { esp: STACK, eax: s.instance, ..Regs::default() }, |c, mem| {
        let stub = stubs.iter().find(|st| st.target == c.target).unwrap_or_else(|| panic!("no stub {:#x}", c.target));
        let block = match c.target {
            PARTICLE => [mem.bytes(c.args[1], 12).unwrap(), mem.bytes(c.args[2], 12).unwrap()].concat(),
            SOUND => mem.bytes(c.edx.unwrap(), 0x24).unwrap(),
            _ => Vec::new(),
        };
        seen.push((c.target, c.args.clone(), block));
        Regs { eax: stub.eax, ecx: stub.ecx_out.unwrap_or_default(), xmm0: u128::from(stub.xmm0), st0: stub.st0, ..Regs::default() }
    });
    run.result.expect("the break returns");
    (seen, run.guest)
}

/// The geometry in a wide level named by `WIDE_HEADER`, from the guest
/// BSP's words.
pub(super) fn wide_level() -> sim_collision::wide_level::WideLevel {
    use sim_collision::Bsp;
    use sim_collision::synth::{CONSTS, Image};
    let mut w = Writes::new();
    bsp_writes(&mut w, HEADER);
    let mut img = Image::new(HEADER, 0x800);
    for (at, b) in &w {
        img.put(*at, b);
    }
    let header = Bsp::read_header(&img, HEADER).expect("the pane's header");
    let bsp = Bsp::decode(&img, HEADER, header, &CONSTS).expect("the pane decodes");
    let wide = bsp.wide(&img).expect("the pane widens");
    let block = sim_collision::bsp::encode_collision(&[wide]);
    let mut level = sim_collision::wide_level::WideLevel::new();
    let limits = sim_collision::bsp::wide::past_caps::LIMITS;
    level.add_block(&block, &limits, &CONSTS, &[WIDE_HEADER]).expect("the block adds");
    level
}

/// On a wide map the structure's header is empty and the caller passes no
/// seed: the break floods the wide BSP from the pane's first surface and
/// makes the guest map's calls, shards and mask.
#[test]
fn on_a_wide_map_the_pane_breaks_as_on_the_guest_bsp() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    let (guest_calls, guest) = run_typed(&SCENE, HEADER, false);
    sim_collision::wide_level::install(wide_level());
    let wide = std::panic::catch_unwind(|| run_typed(&SCENE, WIDE_HEADER, true));
    sim_collision::wide_level::install(sim_collision::wide_level::WideLevel::new());
    let (wide_calls, wide_guest) = wide.unwrap_or_else(|e| std::panic::resume_unwind(e));

    assert!(guest_calls.iter().filter(|c| c.0 == PARTICLE).count() > 4, "the pane shatters: {guest_calls:x?}");
    assert_eq!(guest_calls.len(), wide_calls.len());
    for (a, b) in guest_calls.iter().zip(&wide_calls) {
        if a.0 == MESSAGE {
            // The caller's seed word goes to peers as it came.
            assert_eq!((b.1[0], b.1[1], b.1[2]), (a.1[0], a.1[1], NONE));
        } else {
            assert_eq!(a, b);
        }
    }
    for (at, len) in WATCH {
        assert_eq!(wide_guest.bytes(*at, *len as usize).unwrap(), guest.bytes(*at, *len as usize).unwrap(), "{at:#x}");
    }
    assert_eq!(guest.bytes(MASK + 1, 1).unwrap(), [!(1u8 << PANE)], "the pane's bit is clear, the others set");
}

/// A wide BSP with no surface of the pane breaks nothing: a gap, and the
/// mask stays as it was.
#[test]
fn on_a_wide_map_a_pane_with_no_surface_is_a_gap() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    sim_collision::wide_level::install(wide_level());
    let r = std::panic::catch_unwind(|| logging::gap::probe(|| run_typed(&Scene { pane: 9, ..SCENE }, WIDE_HEADER, true)));
    sim_collision::wide_level::install(sim_collision::wide_level::WideLevel::new());
    if let Some((calls, guest)) = r.unwrap_or_else(|e| std::panic::resume_unwind(e)) {
        assert_eq!(calls.iter().map(|c| c.0).collect::<Vec<_>>(), [0u32; 0], "no call");
        assert_eq!(guest.bytes(MASK + 1, 4).unwrap(), [0xff; 4], "every bit still set");
    }
}

// Area damage, `0x184250`.

/// Area damage's frame below `STACK`: the hits' array and its store.
const AREA_F: u32 = ((STACK - 4) & !15) - 0x840;
const HITS_COUNT: u32 = AREA_F + 0x34;
const HITS_CAPACITY: u32 = AREA_F + 0x38;
const HITS_ITEMS: u32 = AREA_F + 0x3c;
/// The shape, the allocator and their tables; the shape's query and the
/// allocator's free (any address: both are stubs).
const SHAPE_AT: u32 = W + 0x4100;
const ALLOCATOR_AT: u32 = W + 0x4180;
const QUERY: u32 = 0x0030_1000;
const FREE: u32 = 0x0030_2000;

/// What an area case varies.
#[derive(Clone, Copy)]
struct Area {
    shape: bool,
    radius: f32,
    /// The damage's `+0x20`, `+0x24`.
    area: [f32; 2],
    /// The key rows the query lists.
    items: &'static [u32],
    /// The query grew its list: the capacity word it leaves.
    grown: Option<u32>,
}

const AREA: Area = Area { shape: true, radius: 2.5, area: [0.5, 1.5], items: &[0, 1], grown: None };

fn area_writes(a: &Area) -> Writes {
    let mut w = Writes::new();
    put(&mut w, AREA_SHAPE, if a.shape { SHAPE_AT } else { 0 });
    words(&mut w, SHAPE_AT, &[SHAPE_AT + 0x10]);
    put(&mut w, SHAPE_AT + 0x10 + 0x28, QUERY);
    put(&mut w, ALLOCATOR, ALLOCATOR_AT);
    words(&mut w, ALLOCATOR_AT, &[ALLOCATOR_AT + 0x10]);
    put(&mut w, ALLOCATOR_AT + 0x10 + 0x14, FREE);
    putf(&mut w, DAMAGE_DATA + 4, a.radius);
    words(&mut w, DAMAGE_DATA + 0x20, &a.area.map(f));
    // Row 1's seed is the second triangle.
    put(&mut w, KEY_ROWS + 0x24, 1);
    if !a.items.is_empty() {
        words(&mut w, HITS_ITEMS, a.items);
    }
    w
}

fn area_stubs(a: &Area) -> Vec<Stub> {
    let mut s = stubs();
    s.push(Stub::new(FPU_SAVE, 0, 0, 0));
    s.push(Stub::new(FPU_RESTORE, 0, 0, 0));
    s.push(Stub {
        effect: Some((HITS_COUNT, a.items.len() as u32)),
        second: a.grown.map(|c| (HITS_CAPACITY, c)),
        reads: &[(Pointee::Arg(0), 16), (Pointee::Arg(1), 12)],
        ..Stub::new(QUERY, 2, 8, 0)
    });
    s.push(Stub::new(FREE, 3, 12, 0));
    s
}

fn area_entry(cx: Cx) -> EntryFuture {
    Box::pin(pane_area_entry(cx))
}

fn area_case(name: &str, s: &Scene, a: &Area) -> bool {
    crate::tag_store::reset();
    let mut w = writes(s, HEADER);
    w.extend(area_writes(a));
    let stubs = area_stubs(a);
    let case = Case {
        point: points::PANE_AREA.base,
        writes: &w,
        regs: Regs::default(),
        stack: &[PACKET],
        stubs: &stubs,
        watch: WATCH,
    };
    check_image(name, &case, &area_entry, 0)
}

/// The query's rows each break their pane if it is whole (row 0's
/// instance 5 is not), with the seed of the row; the list is freed only
/// when the query grew it.
#[test]
fn area_damage_breaks_the_panes_the_query_lists_as_retail_does() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    area_case("two rows, the second whole", &SCENE, &AREA);
    area_case("instance 1, a grown list", &Scene { instance: 1, ..SCENE }, &Area { items: &[1], grown: Some(4), ..AREA });
    area_case("unforced", &Scene { flags: 0, ..SCENE }, &AREA);
    area_case("a negative radius queries 0", &SCENE, &Area { radius: -1.0, ..AREA });
    area_case("only the area's second word", &SCENE, &Area { area: [0.0, 1.5], ..AREA });
}

#[test]
fn area_damage_that_breaks_nothing_returns_as_retail_does() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    area_case("no rows", &SCENE, &Area { items: &[], ..AREA });
    area_case("no row whole", &Scene { whole: false, ..SCENE }, &AREA);
    area_case("glass off", &Scene { glass_on: false, ..SCENE }, &AREA);
    area_case("no area", &SCENE, &Area { area: [0.0, -0.0], ..AREA });
    area_case("no shape on a retail map", &SCENE, &Area { shape: false, ..AREA });
}

/// A typed area run on the wide map (no shape), and the extra words.
fn run_area_wide(extra: &Writes) -> (Vec<(u32, Vec<u32>, Vec<u8>)>, FakeGuest) {
    let mut w = area_writes(&Area { shape: false, ..AREA });
    w.extend(extra.iter().cloned());
    run_with(&SCENE, WIDE_HEADER, &area_entry, &[PACKET], &w, &area_stubs(&AREA))
}

/// On a wide map, which has no shape, the sphere finds the pane on the
/// wide BSP and breaks it from its first surface the sphere meets: the
/// break's calls, shards and mask are those of the direct break on the
/// same pane.
#[test]
fn on_a_wide_map_area_damage_breaks_the_pane_the_sphere_meets() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    sim_collision::wide_level::install(wide_level());
    // A sphere that meets pane 3 and not pane 4.
    let mut small = Writes::new();
    putf(&mut small, DAMAGE_DATA + 4, 0.5);
    let r = std::panic::catch_unwind(|| (run_typed(&SCENE, WIDE_HEADER, true), run_area_wide(&small)));
    sim_collision::wide_level::install(sim_collision::wide_level::WideLevel::new());
    let ((direct, direct_guest), (area, area_guest)) = r.unwrap_or_else(|e| std::panic::resume_unwind(e));

    assert!(direct.iter().filter(|c| c.0 == PARTICLE).count() > 4, "the pane shatters: {direct:x?}");
    let targets = |c: &[(u32, Vec<u32>, Vec<u8>)]| c.iter().map(|c| c.0).collect::<Vec<_>>();
    assert_eq!(targets(&area), targets(&direct), "the same calls, none to a shape");
    for (a, d) in area.iter().zip(&direct) {
        assert_eq!(a.2, d.2, "{:#x}: the blocks read", a.0);
    }
    for (at, len) in WATCH {
        assert_eq!(area_guest.bytes(*at, *len as usize).unwrap(), direct_guest.bytes(*at, *len as usize).unwrap(), "{at:#x}");
    }
    assert_eq!(area_guest.bytes(MASK + 1, 1).unwrap(), [!(1u8 << PANE)], "the pane's bit is clear, the others set");
}

/// A sphere that meets no pane breaks nothing on a wide map.
#[test]
fn on_a_wide_map_area_damage_away_from_the_panes_breaks_nothing() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    sim_collision::wide_level::install(wide_level());
    let mut far = Writes::new();
    words(&mut far, PACKET + 0x30, &[f(100.0), f(0.0), f(0.0)]);
    let r = std::panic::catch_unwind(|| run_area_wide(&far));
    sim_collision::wide_level::install(sim_collision::wide_level::WideLevel::new());
    let (calls, guest) = r.unwrap_or_else(|e| std::panic::resume_unwind(e));
    assert_eq!(calls.iter().map(|c| c.0).collect::<Vec<_>>(), [0u32; 0], "no call");
    assert_eq!(guest.bytes(MASK + 1, 4).unwrap(), [0xff; 4], "every bit still set");
    assert_eq!(guest.bytes(MONITOR_BYTE, 1).unwrap(), [1], "the monitor byte as it was");
}

/// `panes_near` on a placed BSP: the sphere is tested against the placed
/// ring, so the same sphere misses the pane once the placement moves it.
#[test]
fn a_placed_pane_is_met_where_its_placement_puts_it() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    let level = wide_level();
    let (id, bsp) = level.named(WIDE_HEADER).expect("the wide BSP");
    let edges = level.edges(id).expect("its edges");
    let geo = sim_collision_bridge::glass::WideView {
        surfaces: &bsp.surfaces,
        planes: &bsp.planes,
        edges: &edges.edges,
        vertices: &edges.vertices,
    };
    let near = |placement: Option<&Placement>, centre| panes_near(&geo, placement, centre, 0.5).ok().expect("the rings read");
    assert_eq!(near(None, [1.0, 0.1, 0.7]), [(PANE, 0)], "pane 3 from its first surface; pane 4 is past the sphere");
    let moved = Placement([1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 10.0, 20.0, 30.0]);
    assert_eq!(near(Some(&moved), [1.0, 0.1, 0.7]), Vec::<(u32, u32)>::new(), "moved away");
    assert_eq!(near(Some(&moved), [11.0, 20.1, 30.7]), [(PANE, 0)], "met where it was moved");
}

/// A sphere inside pane 3's box but 0.485 from its polygon (the pane
/// runs from (0, 0) to (2, -0.5) in x, y): radius 0.3 meets the box corner
/// and not the polygon, so nothing; radius 0.5 meets the second triangle,
/// its seed.
#[test]
fn a_sphere_at_a_pane_s_box_corner_but_off_its_polygon_breaks_nothing() {
    let level = wide_level();
    let (id, bsp) = level.named(WIDE_HEADER).expect("the wide BSP");
    let edges = level.edges(id).expect("its edges");
    let geo = sim_collision_bridge::glass::WideView {
        surfaces: &bsp.surfaces,
        planes: &bsp.planes,
        edges: &edges.edges,
        vertices: &edges.vertices,
    };
    let near = |radius| panes_near(&geo, None, [0.0, -0.5, 0.7], radius).ok().expect("the rings read");
    assert_eq!(near(0.3), Vec::<(u32, u32)>::new(), "in the box, 0.485 from the polygon");
    assert_eq!(near(0.5), [(PANE, 1)], "the second triangle holds the foot");
}
