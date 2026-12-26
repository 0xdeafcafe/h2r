//! The six typed entries against their lifted bodies (`crate::lifted_diff`;
//! needs `H2_XBE`, else each differential passes without running), over
//! seeded worlds. Every guest callee is a stub on both sides (`f0760`,
//! `1c6f60`, `badc0`, `1d24a0`, and `112070`'s nine, with the preload
//! `1dd9d0` where the cache bytes `[510c20]` and `[510c21]` are both
//! set); `142a60` runs
//! in the interpreter on the lifted side and as
//! `sim_anim::skeleton::compose` on the typed one, as do `112070`'s
//! `10f890`, `1d9370`, `1d9240`, `1c62f0`, `11df30`, `10ee20`, `1daf30` and `111590`
//! (and `1daea0` inside it; in Rust in `sim_objects::unit_slots`:
//! `interpolation`, the channel reset, `angles`, `block_done` and
//! `tracks`). Where the cache bytes are not both set the lifted preload
//! runs in the interpreter and returns at once, as retail's does, and the
//! typed side has no stub for it, so a call it made there would fail. Each
//! case compares the
//! callee log (target, the registers the typed call
//! sets, the stack words), `eax` where a caller reads it, the bytes
//! popped, the watched memory (the entry's argument slots and the frame
//! retail writes below `E`, the body word the crate writes, the composed
//! matrix, the unit part and `112070`'s frame) and holds the lifted x87
//! stack to its start. Two more tests hold each guest call to retail's
//! `ESP` at the callee.

use super::*;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_balanced, check_masked, put};
use guest_layout::entry::{EntryFn, testing};
use guest_layout::testing::FakeGuest;
use sim_objects::damage::guest::{ONE, SMALL, ZERO};
use sim_objects::poses_crate::{CHANNEL_EVALUATE, COMPONENT_UPDATE, LOOKUP, VEHICLE_POSE_CHANNELS};

const ARRAY: u32 = 0x0060_0000;
const DATA_AT: u32 = 0x0060_0100;
const BODIES: u32 = 0x0060_1000;
const BODY: u32 = 0x400;
const TAGS: u32 = 0x0060_8000;
const DEFS: u32 = 0x0060_9000;
const DEF: u32 = 0x100;
const COMPONENTS: u32 = 0x0060_c000;
const COMPONENT_DATA: u32 = 0x0060_c100;
const TIME: u32 = 0x0060_d000;
const MATRIX: u32 = 0x0060_e000;
const NONE: u32 = u32::MAX;
const JUNK: u32 = 0xdead_beef;

fn handle(slot: u32) -> u32 {
    ((0xe200 + slot) << 16) | slot
}

fn body(slot: u32) -> u32 {
    BODIES + slot * BODY
}

fn def(index: u32) -> u32 {
    DEFS + index * DEF
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

/// The objects array (four slots, each body `BODY` apart) and the tag
/// table (four definitions).
fn world() -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_AT);
    for slot in 0..4 {
        put(&mut w, DATA_AT + slot * 12, handle(slot) >> 16);
        put(&mut w, DATA_AT + slot * 12 + 8, body(slot));
    }
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    for index in 0..4 {
        put(&mut w, TAGS + index * 16 + 8, def(index));
    }
    w
}

fn regs() -> Regs {
    Regs { eax: JUNK, ecx: JUNK ^ 1, edx: JUNK ^ 2, ebx: 0x0b0b_0b0b, ebp: 0x0e0e_0e0e, esi: 0x0505_0505, edi: 0x0d0d_0d0d, ..Default::default() }
}

fn vehicle_fn(cx: Cx) -> EntryFuture {
    Box::pin(vehicle_pose_entry(cx))
}

fn device_fn(cx: Cx) -> EntryFuture {
    Box::pin(device_pose_entry(cx))
}

fn scenery_fn(cx: Cx) -> EntryFuture {
    Box::pin(scenery_after_root_entry(cx))
}

fn crate_fn(cx: Cx) -> EntryFuture {
    Box::pin(crate_update_entry(cx))
}

#[test]
fn the_typed_vehicle_pose_matches_f0f50() {
    let mut r = Rng::new(0x000f_0f50);
    for case_no in 0..300 {
        let w = world();
        let other = r.next();
        let object = r.pick(&[handle(1), handle(2), other]);
        let stack = [object, r.next(), r.next(), r.next()];
        let stubs = [Stub::new(VEHICLE_POSE_CHANNELS, 3, 12, r.next())];
        let case = Case {
            point: points::VEHICLE_POSE.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &stubs,
            // The frame `f0760` reads, and the argument slots.
            watch: &[(STACK - VEHICLE_FRAME, VEHICLE_FRAME), (STACK + 4, 16)],
        };
        if !check_balanced(&format!("f0f50 case {case_no}"), &case, &vehicle_fn, 0) {
            return;
        }
    }
}

/// The device's world: its definition's model (none or tag 2), the model's
/// graph (none or tag 3), the animation block word and the two channels'
/// handles and words. The number of channels `107000` evaluates.
fn device_world(r: &mut Rng) -> (Writes, usize) {
    let mut w = world();
    let b = body(1);
    put(&mut w, b, 0xe100_0001);
    let model = r.pick(&[NONE, 0xe100_0002, 0xe100_0002, 0xe100_0002]);
    let graph = r.pick(&[NONE, 0xe100_0003, 0xe100_0003, 0xe100_0003]);
    let block = r.pick(&[0xffff, 0, 0x180, 0x180]) as u16;
    put(&mut w, def(1) + 0x38, model);
    put(&mut w, def(2) + 4, graph);
    put16(&mut w, b + 0x12a, block);
    let mut live = 0;
    for off in [0x18c, 0x1ac] {
        let other = r.next();
        let h = r.pick(&[NONE, 0x1234_0007, other]);
        let word = r.pick(&[0xffff, 0, 5, 0x8000]) as u16;
        put(&mut w, b + off, h);
        put16(&mut w, b + off + 6, word);
        live += usize::from(h != NONE && word != 0xffff);
    }
    let evaluated = if model == NONE || graph == NONE || block == 0xffff { 0 } else { live };
    (w, evaluated)
}

#[test]
fn the_typed_device_pose_matches_107000() {
    let mut r = Rng::new(0x0010_7000);
    let mut reached = [0usize; 3];
    for case_no in 0..1200 {
        let (w, evaluated) = device_world(&mut r);
        let stack = [handle(1), r.next(), r.next(), r.next()];
        let stubs = [Stub::new(CHANNEL_EVALUATE, 4, 16, r.next())];
        let case = Case {
            point: points::DEVICE_POSE.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &stubs,
            // The graph's definition over `object`.
            watch: &[(STACK + 4, 16)],
        };
        if !check_balanced(&format!("107000 case {case_no}"), &case, &device_fn, 0) {
            return;
        }
        reached[evaluated] += 1;
    }
    assert!(reached.iter().all(|&n| n > 50), "the cases evaluate none, one and both channels ({reached:?})");
}

/// The scenery's world: its parent (none, slot 2, or slot 2 under another
/// salt), the lookup's answer, the parent's root node offset and the two
/// matrices.
fn scenery_world(r: &mut Rng) -> (Writes, u32, bool) {
    let mut w = world();
    let parent = r.pick(&[NONE, handle(2), handle(2), 0x1234_0002]);
    put(&mut w, body(1) + 0x138, parent);
    // Clear of the node word itself (`+116..+118`).
    let node = r.pick(&[0x120, 0x154, 0x188, 0]) as u16;
    put16(&mut w, body(2) + 0x116, node);
    for k in 0..13 {
        put(&mut w, body(2) + u32::from(node) + 4 * k, r.float().to_bits());
        let v = if r.next() % 16 == 0 { f32::NAN.to_bits() } else { r.float().to_bits() };
        put(&mut w, MATRIX + 4 * k, v);
    }
    let found = r.pick(&[0, body(2), body(2), body(3)]);
    (w, found, parent != NONE && found != 0)
}

#[test]
fn the_typed_scenery_after_root_matches_10a390() {
    let mut r = Rng::new(0x0010_a390);
    let mut composed = 0;
    for case_no in 0..800 {
        let (w, found, composes) = scenery_world(&mut r);
        let stack = [handle(1), MATRIX];
        let stubs = [Stub::new(LOOKUP, 1, 4, found)];
        let case = Case {
            point: points::SCENERY_AFTER_ROOT.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &stubs,
            watch: &[(MATRIX, 0x34), (STACK + 4, 8)],
        };
        if !check_balanced(&format!("10a390 case {case_no}"), &case, &scenery_fn, 0) {
            return;
        }
        composed += usize::from(composes);
    }
    assert!(composed > 200 && composed < 600, "the cases compose and do not ({composed} of 800)");
}

/// The crate's world: the flags word `+c0` (bit 12 the component, bit 8
/// the tick store's gate), its component (none or an index under another
/// salt) and the tick count.
fn crate_world(r: &mut Rng) -> (Writes, bool, bool) {
    let mut w = world();
    let b = body(1);
    let flags = r.next() as u16;
    put16(&mut w, b + 0xc0, flags);
    let other = r.next();
    let component = r.pick(&[NONE, 0x7700_0000, 0x7701_0003, other]);
    put(&mut w, b + 0xb4, component);
    put(&mut w, b + 0xbc, JUNK);
    put(&mut w, points::PHYSICS_COMPONENTS.base, COMPONENTS);
    put(&mut w, COMPONENTS + DATA, COMPONENT_DATA);
    put(&mut w, points::GAME_TIME.base, TIME);
    put(&mut w, TIME + 8, r.next());
    let calls = (flags >> 12) & 1 != 0 && component != NONE;
    (w, calls, (flags >> 8) & 1 == 0)
}

#[test]
fn the_typed_crate_update_matches_11bce0() {
    let mut r = Rng::new(0x0011_bce0);
    let mut reached = [[0usize; 2]; 2];
    for case_no in 0..1200 {
        let (w, calls, stores) = crate_world(&mut r);
        let stack = [handle(1)];
        let stubs = [Stub::new(COMPONENT_UPDATE, 2, 8, r.next())];
        let case = Case {
            point: points::CRATE_UPDATE.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &stubs,
            watch: &[(body(1) + 0xbc, 4), (STACK + 4, 4)],
        };
        // The dispatcher ORs `al`.
        if !check_balanced(&format!("11bce0 case {case_no}"), &case, &crate_fn, 0xff) {
            return;
        }
        reached[usize::from(calls)][usize::from(stores)] += 1;
    }
    assert!(reached.iter().flatten().all(|&n| n > 100), "the cases reach every path ({reached:?})");
}

/// Each guest call starts at retail's `ESP`: the entry's less what retail
/// pushed (its frame, the arguments and the return address).
#[test]
fn each_guest_call_starts_at_retails_esp() {
    let mut r = Rng::new(0x5eed);
    let (device, _) = loop {
        let (w, n) = device_world(&mut r);
        if n == 2 {
            break (w, n);
        }
    };
    let (scenery, _, _) = loop {
        let s = scenery_world(&mut r);
        if s.2 {
            break s;
        }
    };
    let (crate_w, _, _) = loop {
        let c = crate_world(&mut r);
        if c.1 {
            break c;
        }
    };
    let found = body(2);
    let cases: [(&str, &EntryFn, Writes, Vec<u32>, u32, usize); 4] = [
        // `sub esp, c`; three arguments.
        ("f0f50", &vehicle_fn, world(), vec![handle(1), 1, 2, 3], STACK - 0xc - 0xc - 4, 1),
        // Four saved registers; four arguments.
        ("107000", &device_fn, device, vec![handle(1), 1, 2, 3], STACK - 0x10 - 0x10 - 4, 2),
        // Two saved registers; one argument.
        ("10a390", &scenery_fn, scenery, vec![handle(1), MATRIX], STACK - 8 - 4 - 4, 1),
        // One saved register; two arguments.
        ("11bce0", &crate_fn, crate_w, vec![handle(1)], STACK - 4 - 8 - 4, 1),
    ];
    for (name, entry, writes, stack, esp, calls) in cases {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x3000, 0x3800);
        g.map(MATRIX, 0x34);
        for (at, bytes) in &writes {
            g.put(*at, bytes);
        }
        for (i, a) in stack.iter().enumerate() {
            g.put_u32(STACK + 4 + 4 * i as u32, *a);
        }
        let run = testing::run(entry, g, Regs { esp: STACK, ..regs() }, |c, _| Regs {
            eax: found,
            ecx: c.ecx.unwrap_or_default(),
            ..Default::default()
        });
        run.result.as_ref().unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(run.calls.len(), calls, "{name}: the calls");
        for c in &run.calls {
            assert_eq!(c.esp(STACK), esp, "{name}: the callee's ESP");
        }
    }
}

fn unit_pose_fn(cx: Cx) -> EntryFuture {
    Box::pin(unit_pose_entry(cx))
}

fn unit_after_root_fn(cx: Cx) -> EntryFuture {
    Box::pin(unit_after_root_entry(cx))
}

/// The unit's part offset (`+33e`): clear of the body's own fields.
const PART: u32 = 0x1000;

/// The unit after-root's world: the part's parent (none, slot 2, or slot 2
/// under another salt), the lookup's answer, the parent's root node offset
/// and the two matrices.
fn unit_after_root_world(r: &mut Rng) -> (Writes, u32, bool) {
    let mut w = world();
    let part = body(1) + PART;
    put16(&mut w, body(1) + 0x33e, PART as u16);
    let parent = r.pick(&[NONE, handle(2), handle(2), 0x1234_0002]);
    put(&mut w, part + 0x28, parent);
    let node = r.pick(&[0x120, 0x154, 0x188, 0]) as u16;
    put16(&mut w, body(2) + 0x116, node);
    for k in 0..13 {
        put(&mut w, body(2) + u32::from(node) + 4 * k, r.float().to_bits());
        let v = if r.next() % 16 == 0 { f32::NAN.to_bits() } else { r.float().to_bits() };
        put(&mut w, MATRIX + 4 * k, v);
    }
    let found = r.pick(&[0, body(2), body(2), body(3)]);
    (w, found, parent != NONE && found != 0)
}

#[test]
fn the_typed_unit_after_root_matches_112dc0() {
    let mut r = Rng::new(0x0011_2dc0);
    let mut composed = 0;
    for case_no in 0..800 {
        let (w, found, composes) = unit_after_root_world(&mut r);
        let stack = [handle(1), MATRIX];
        let stubs = [Stub::new(LOOKUP, 1, 4, found)];
        let case = Case {
            point: points::UNIT_AFTER_ROOT.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &stubs,
            watch: &[(MATRIX, 0x34), (STACK + 4, 8)],
        };
        if !check_balanced(&format!("112dc0 case {case_no}"), &case, &unit_after_root_fn, 0) {
            return;
        }
        composed += usize::from(composes);
    }
    assert!(composed > 200 && composed < 600, "the cases compose and do not ({composed} of 800)");
}

/// `112070`'s frame base `A` for an entry at [`STACK`].
const UNIT_A: u32 = STACK - UNIT_POSE_FRAME;
/// The action animation record `c8fc0` answers (`+1c` its weight).
const RECORD: u32 = 0x0060_d100;
/// The animation graphs' data: for tag `t`, its parent records, blend
/// screens and animations at `GRAPHS + t * GRAPH_SPAN`.
const GRAPHS: u32 = 0x0061_0000;
const GRAPH_SPAN: u32 = 0x800;
/// The two default aim angles `[4687c4]` points at.
const ANGLES: u32 = 0x0060_d300;
/// The animation block's offset in the body (`+12a`).
const BLOCK: u32 = 0x2a0;

fn bits(v: f32) -> u32 {
    v.to_bits()
}

/// A float from a few that cross the kernel's thresholds (`[45dbdc]`,
/// `0.5`, `1.0`) and some at random.
fn weight(r: &mut Rng) -> u32 {
    let other = r.float().to_bits();
    r.pick(&[bits(0.0), bits(0.5), bits(0.50001), bits(1.0), bits(2.0), bits(-1.0), bits(0.99), other])
}

/// A track key: the animation index and the parent graph's index.
fn key(clip: u32, parent: u32) -> u32 {
    clip << 16 | parent
}

/// The animation graphs the unit's tracks and channels name (tags 0 and 3,
/// the two a seeded definition resolves to): each with two parent graphs
/// (a parent index past them names no graph, which reads the null graph
/// and which the typed side cannot read without the low page, so no key
/// holds one), four blend screens with their extents, and four animations
/// with a screen byte and a track mask.
fn graphs(w: &mut Writes, r: &mut Rng) {
    for tag in [0, 3] {
        let at = GRAPHS + tag * GRAPH_SPAN;
        let g = def(tag);
        put(w, g + 0x28, at + 0x200);
        put(w, g + 0x30, at + 0x300);
        put(w, g + 0x4c, 2);
        put(w, g + 0x50, at);
        for parent in 0..2 {
            put(w, at + 0x20 * parent + 4, r.pick(&[0xe100_0000, 0xe100_0003]));
        }
        for screen in 0..4 {
            let s = at + 0x200 + 0x1c * screen + 4;
            for k in [0, 4, 0xc, 0x10] {
                put(w, s + k, r.float().to_bits());
            }
            for k in [8, 0xa, 0x14, 0x16] {
                put16(w, s + k, r.pick(&[0, 1, 0xffff, 0x7fff]) as u16);
            }
        }
        for clip in 0..4 {
            let a = at + 0x300 + 0x6c * clip;
            w.push((a + 0x12, vec![r.pick(&[0xff, 0, 1, 2, 3]) as u8]));
            put16(w, a + 0x18, r.pick(&[0, 0x10, 0x20, 0x30, 0xffff]) as u16);
        }
    }
}

/// The unit's world for `112070`: the constants it reads, the body, its
/// animation block (`+12a`), its unit part `U` (`+33e`), the definitions
/// (unit tag 1, model tag 2, graph tag 3; a none datum resolves to tag
/// 0's), the frame below the entry, and every field the paths read, each
/// picked so the cases split at every branch. Answers the stubs.
fn unit_pose_world(r: &mut Rng) -> (Writes, Vec<Stub>) {
    use sim_objects::unit_slots::interpolation::global as interpolation;
    let mut w = world();
    for index in 0..4 {
        w.push((def(index), vec![0; DEF as usize]));
    }
    put(&mut w, TAGS + 0xffff * 16 + 8, def(0));
    for (at, v) in [
        (ONE, bits(1.0)),
        (ZERO, bits(0.0)),
        (SMALL, bits(1e-4)),
        (unit_slots::global::HALF, bits(0.5)),
        (unit_slots::global::FULL, bits(0.99)),
        (unit_slots::global::RATE_ON, bits(0.25)),
        (unit_slots::global::RATE_OFF, bits(-0.125)),
        (unit_slots::global::DEFAULT_ANGLES, ANGLES),
        (interpolation::EASE_SQUARE, bits(3.0)),
        (interpolation::EASE_CUBE, bits(2.0)),
        (interpolation::HEAVY_CUBE, bits(10.0)),
        (interpolation::HEAVY_FOURTH, bits(15.0)),
        (interpolation::HEAVY_FIFTH, bits(6.0)),
        (points::GAME_TIME.base, TIME),
    ] {
        put(&mut w, at, v);
    }
    // The game time's ticks a second (`1d9240`).
    put16(&mut w, TIME + 2, r.pick(&[30, 30, 60, 1]) as u16);
    put(&mut w, ANGLES, r.float().to_bits());
    put(&mut w, ANGLES + 4, r.float().to_bits());
    // The frame (the saved registers below it too), zeroed.
    w.push((UNIT_A, vec![0; UNIT_POSE_FRAME as usize]));
    // The basis's other two words of each axis (`b9fc0` writes the first).
    for off in [0x78, 0x7c, 0x90, 0x94] {
        put(&mut w, UNIT_A + off, weight(r));
    }

    let b = body(1);
    let u = b + PART;
    w.push((b, vec![0; BODY as usize]));
    w.push((u, vec![0; 0x130]));
    put(&mut w, b, 0xe100_0001);
    put16(&mut w, b + 0x12a, BLOCK as u16);
    put16(&mut w, b + 0x33e, PART as u16);
    let block = b + BLOCK;
    put(&mut w, block + 0x68, r.pick(&[NONE, 0xe100_0003, 0xe100_0003, 0xe100_0003]));
    put(&mut w, block + 0x7c, r.pick(&[0, unit_slots::global::NO_AIM, unit_slots::global::WAIT_A, unit_slots::global::WAIT_B, 0]));
    put(&mut w, def(1) + 0x38, 0xe100_0002);
    put(&mut w, def(1) + 0xbc, r.pick(&[0, 0, 0x400, 0x800, 0xc00]));
    put(&mut w, def(2) + 4, 0xe100_0003);
    for off in [0x168, 0x16c, 0x170, 0x18c, 0x190, 0x194, 0x208, 0x288, 0x28c, 0x290] {
        put(&mut w, b + off, weight(r));
    }
    w.push((b + 0x212, vec![r.pick(&[0, 0xff, 0xff]) as u8, r.pick(&[0, 0xff]) as u8]));
    put(&mut w, b + 0x13c, r.pick(&[NONE, 0x1234_0005]));

    // The part: its flags, each channel's handle and word, the states.
    w.push((u, vec![r.next() as u8]));
    put16(&mut w, u + 0x36, r.pick(&[0xffff, 0]) as u16);
    // Each channel's graph, parent index and animation index (`111590`
    // reads the base channel's, with the block's).
    for at in [0x9c, 0xbc, 0xdc] {
        put(&mut w, u + at, r.pick(&[NONE, 0xe100_0003, 0xe100_0000]));
        put16(&mut w, u + at + 4, r.pick(&[0xffff, 0, 1]) as u16);
        put16(&mut w, u + at + 6, r.pick(&[0xffff, 0, 1, 2, 3]) as u16);
    }
    for at in [0x104, 0x108, 0x10c, 0x110] {
        put(&mut w, u + at, 0x1234_0008 + at);
        put16(&mut w, u + at + 2, r.pick(&[0xffff, 2, 2]) as u16);
    }
    // The aim and look tracks' keys: an animation index and a parent index.
    for at in [0xfc, 0x100, 0x114] {
        put(&mut w, u + at, r.pick(&[NONE, key(1, 0xffff), key(2, 0), key(3, 1), key(0, 0xffff), key(2, 0xffff)]));
    }
    for at in [0x118, 0x11c, 0x120] {
        put(&mut w, u + at, r.pick(&[NONE, 0x0007_0009, 0x0007_0009]));
    }
    // The seat, second blend, look and aim states (`10f890`, `1d9370`, `1d9240`):
    // elapsed, duration (0 idle), curve, flags.
    for at in [0x80, 0x88, 0x8c, 0x90] {
        let duration = r.pick(&[0, 1, 4, 4, 29, 0xfe]) as u8;
        let elapsed = r.pick(&[0, 1, 2, 4, 5, 0xff]) as u8;
        let curve = r.pick(&[0, 1, 2, 3, 4, 5]) as u8;
        let flags = r.pick(&[0, 1, 1, 3]) as u8;
        w.push((u + at, vec![elapsed, duration, curve, flags]));
    }
    // The two channels `10ee20` reads in the block (named, then playing and
    // not stopped or ended), and its flag `+6c`.
    for at in [block, block + 0x40] {
        put(&mut w, at, r.pick(&[NONE, 0xe100_0003, 0xe100_0000]));
        put16(&mut w, at + 4, r.pick(&[0xffff, 0, 1]) as u16);
        put16(&mut w, at + 6, r.pick(&[0xffff, 0, 1, 2, 3]) as u16);
        w.push((at + 0x11, vec![r.pick(&[0, 0, 1, 8]) as u8, r.pick(&[0, 1, 1]) as u8]));
    }
    w.push((block + 0x6c, vec![r.pick(&[0, 0, 1]) as u8]));

    put(&mut w, RECORD + 0x1c, weight(r));
    graphs(&mut w, r);
    // The animation cache's two bytes (`1dd9d0` returns at once unless both
    // are set): both, one, the other, neither.
    let gates = r.pick(&[0x11, 0x11, 0x11, 0x01, 0x10, 0x00]);
    w.push((0x0051_0c20, vec![(gates >> 4) as u8, (gates & 1) as u8]));

    let yes = |r: &mut Rng| r.pick(&[0, 1, 0x100]);
    let mut basis = Stub::new(unit_slots::WORLD_BASIS, 0, 0, r.next());
    basis.effect = Some((UNIT_A + 0x74, weight(r)));
    basis.second = Some((UNIT_A + 0x8c, weight(r)));
    let mut scale = Stub::new(unit_slots::BLOCK_SCALE, 0, 0, r.next());
    scale.effect = Some((UNIT_A + 0x1c, r.pick(&[NONE, 0x0004_0001])));
    // The channel `1cb490` sets, live or not (`A+48`, the word at `A+4e`).
    let mut set = Stub::new(unit_slots::CHANNEL_SET, 2, 8, yes(r));
    set.effect = Some((UNIT_A + 0x48, r.pick(&[NONE, 0x1234_000a, 0x1234_000a])));
    set.second = Some((UNIT_A + 0x4c, r.pick(&[NONE, 0x0003_0000, 0x0003_0000])));
    let other = r.next();
    let record = r.pick(&[0, RECORD, RECORD]);
    // Exercise the real action-channel gate in both arms.
    w.push((u + 0xed, vec![r.pick(&[0, 0, 1, 8]) as u8, r.pick(&[0, 1, 1]) as u8]));
    let mut stubs = vec![
        Stub::new(CHANNEL_EVALUATE, 4, 16, r.next()),
        Stub::new(unit_slots::ACTION_ANIMATION, 0, 0, record),
        Stub::new(unit_slots::CHANNEL_BIND, 5, 0x14, yes(r)),
        scale,
        set,
        Stub::new(unit_slots::CHANNEL_OVERLAY, 4, 16, other),
        basis,
        Stub::new(unit_slots::CHANNEL_AIM, 6, 0x18, r.next()),
        Stub::new(unit_slots::CHANNEL_SET_FLAGS, 6, 0x18, yes(r)),
    ];
    // The preload exists on both sides only where both cache bytes are set.
    if gates == 0x11 {
        let mut preload = Stub::new(unit_slots::tracks::PRELOAD, 1, 4, r.next());
        preload.check_live_in = true;
        stubs.push(preload);
    }
    (w, stubs)
}

#[test]
fn an_empty_final_aim_channel_still_overwrites_the_shared_frame_slot() {
    use guest_layout::memory::GuestMemory;
    use sim_objects::scenery::{AnimationBlock, block_tail};
    use sim_tags::generated::layout::Unit;
    use unit_slots::{Frame, Pose};

    let (mut w, stubs) = unit_pose_world(&mut Rng::new(51));
    let block = body(1) + BLOCK;
    let part = body(1) + PART;
    put(&mut w, AnimationBlock::STATE.at(block), 0xe100_0003);
    put(&mut w, block_tail::OVERLAY_NAME.at(block), 0);
    // Visit all three aim slots, then stop before the look track reuses the slot.
    put(&mut w, Unit::UNIT_FLAGS.at(def(1)), 1 << 10);
    w.push((Pose::FLAGS.at(part), vec![1 << 1]));
    let last = 0xffff_0007;
    for (i, handle) in [NONE, NONE, last].into_iter().enumerate() {
        put(&mut w, Pose::AIM_CHANNELS.at(part) + 4 * i as u32, handle);
    }
    let run = run_unit_pose(&w, &stubs, &[handle(1), 1, 2, 3]);
    run.result.unwrap();
    assert_eq!(run.guest.u32(Frame::AIM_HANDLE.at(UNIT_A)).unwrap(), last);
}

#[test]
fn the_typed_unit_pose_matches_112070() {
    let mut r = Rng::new(0x0011_2070);
    let mut seen = std::collections::BTreeMap::<u32, usize>::new();
    for case_no in 0..3000 {
        let (w, stubs) = unit_pose_world(&mut r);
        let stack = [handle(1), r.next(), r.next(), r.next()];
        let case = Case {
            point: points::SIM_UNIT_POSE.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &stubs,
            // The part (its flags and the extents), the body, the frame
            // above the saved registers, the argument slots.
            watch: &[(body(1) + PART, 0x130), (body(1), BODY), (UNIT_A + 0x10, UNIT_POSE_FRAME - 0x10), (STACK + 4, 16)],
        };
        if !check_balanced(&format!("112070 case {case_no}"), &case, &unit_pose_fn, 0) {
            return;
        }
        // What the typed side reached, for the coverage check below.
        let run = run_unit_pose(&w, &stubs, &stack);
        for c in &run.calls {
            *seen.entry(c.target).or_default() += 1;
        }
    }
    for t in unit_slots::GUEST_CALLS.iter().filter(|&&t| t != LOOKUP) {
        assert!(seen.get(t).copied().unwrap_or(0) > 20, "{t:#x} is reached ({seen:x?})");
    }
}

/// Each of `112070`'s and `112dc0`'s guest calls starts at retail's `ESP`:
/// the entry's less the frame, the callee's arguments and the return
/// address. The preload `1dd9d0` is made from inside `1daf30` and `1daea0`,
/// under their pushes (`A - 0x20`, `A - 0x2c`), and each call after it is
/// back at the frame (`the_preload_starts_at_retails_esp_under_each_leaf`
/// holds each depth to its leaf).
#[test]
fn each_unit_slot_call_starts_at_retails_esp() {
    let mut r = Rng::new(0x5eed_2070);
    for _ in 0..200 {
        let (w, stubs) = unit_pose_world(&mut r);
        let run = run_unit_pose(&w, &stubs, &[handle(1), 1, 2, 3]);
        run.result.as_ref().unwrap_or_else(|e| panic!("112070: {e}"));
        for c in &run.calls {
            let args = stubs.iter().find(|s| s.target == c.target).expect("a stub").args as u32;
            if c.target == unit_slots::tracks::PRELOAD {
                // Under `1daf30` (`A - 0x20`) or under `111590` (`A - 0x2c`).
                let at = [STACK - UNIT_POSE_FRAME - 0x20, STACK - UNIT_POSE_FRAME - 0x2c];
                assert!(at.contains(&c.esp(STACK)), "112070's preload: the callee's ESP {:#x}", c.esp(STACK));
                continue;
            }
            assert_eq!(c.esp(STACK), STACK - UNIT_POSE_FRAME - 4 * args - 4, "112070 {:#x}: the callee's ESP", c.target);
        }
    }
    let (w, found, _) = loop {
        let s = unit_after_root_world(&mut r);
        if s.2 {
            break s;
        }
    };
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    g.map(MATRIX, 0x34);
    for (at, bytes) in &w {
        g.put(*at, bytes);
    }
    g.put_u32(STACK + 4, handle(1));
    g.put_u32(STACK + 8, MATRIX);
    let run = testing::run(&unit_after_root_fn, g, Regs { esp: STACK, ..regs() }, |_, _| Regs { eax: found, ..Default::default() });
    run.result.as_ref().unwrap_or_else(|e| panic!("112dc0: {e}"));
    assert_eq!(run.calls.len(), 1, "112dc0: the lookup");
    // Two saved registers; one argument.
    assert_eq!(run.calls[0].esp(STACK), STACK - UNIT_AFTER_ROOT_FRAME - 4 - 4, "112dc0: the callee's ESP");
}

/// `112070` on the typed side alone, each call answered as
/// [`check_balanced`] answers it (the stub's `eax` or script, its effects,
/// its `xmm0`).
fn run_unit_pose(w: &Writes, stubs: &[Stub], stack: &[u32]) -> testing::Run {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for (at, bytes) in w {
        g.put(*at, bytes);
    }
    for (i, a) in stack.iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *a);
    }
    let mut seen: Vec<u32> = Vec::new();
    testing::run(&unit_pose_fn, g, Regs { esp: STACK, ..regs() }, |c, mem| {
        let s = stubs.iter().find(|s| s.target == c.target).unwrap_or_else(|| panic!("112070 called {:#x}, which is no stub", c.target));
        let n = seen.iter().filter(|&&t| t == c.target).count();
        seen.push(c.target);
        let (eax, effect) = match s.script.len() {
            0 => (s.eax, s.effect),
            len => (s.script[n.min(len - 1)].eax, s.script[n.min(len - 1)].effect),
        };
        for (at, v) in effect.into_iter().chain(s.second) {
            mem.write(at, &v.to_le_bytes()).unwrap_or_else(|e| panic!("112070: effect at {at:#x}: {e:?}"));
        }
        Regs { eax, xmm0: u128::from(s.xmm0), ..Default::default() }
    })
}

/// `1daf30 (eax graph; key) -> eax`; `ret 4`: the kernel's leaf alone. Its
/// frame base `A` is the caller's `ESP` before it pushes the argument: the
/// entry's plus the argument and the return address.
async fn graph_track_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let key = cx.arg(0)?;
    let a = e.esp.wrapping_add(8);
    let mut host = Host::new(&cx, a);
    let eax = unit_slots::tracks::graph_track(&mut host, a, e.eax, key).await;
    Ok(Ret::new(eax, 4))
}

fn graph_track_fn(cx: Cx) -> EntryFuture {
    Box::pin(graph_track_entry(cx))
}

/// `111590 (eax unit; which) -> al`; `ret 4`.
async fn track_gate_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let which = cx.arg(0)?;
    let a = e.esp.wrapping_add(8);
    let mut host = Host::new(&cx, a);
    let al = unit_slots::tracks::track_gate(&mut host, a, e.eax, which).await;
    Ok(Ret::new(u32::from(al), 4))
}

fn track_gate_fn(cx: Cx) -> EntryFuture {
    Box::pin(track_gate_entry(cx))
}

/// The two leaves against their lifted bodies directly (`1daf30` with `1dd9d0`
/// and `111590` with `1daea0` and `1dd9d0` run by the interpreter, the
/// preload a stub only where both cache bytes are set), over the unit pose's
/// worlds: every key the pose seeds and some it does not, both graphs, and
/// each combination of the cache bytes. The preload's registers (`edx`, the
/// whole key on the stack) are compared at every call.
#[test]
fn the_typed_track_lookups_match_1daf30_and_111590() {
    let mut r = Rng::new(0x001d_af30);
    let mut preloaded = 0;
    for case_no in 0..3000 {
        let (w, stubs) = unit_pose_world(&mut r);
        preloaded += usize::from(stubs.iter().any(|s| s.target == unit_slots::tracks::PRELOAD));
        let graph = def(r.pick(&[0, 3]));
        let k = r.pick(&[
            NONE,
            key(0, 0xffff),
            key(1, 0xffff),
            key(2, 0),
            key(3, 1),
            key(3, 0xffff),
            key(0xffff, 0),
            key(1, 1),
            key(2, 0xffff),
        ]);
        let case = Case {
            point: points::ANIM_GRAPH_TRACK.base,
            writes: &w,
            regs: Regs { eax: graph, ..regs() },
            stack: &[k],
            stubs: &stubs,
            watch: &[(STACK + 4, 4)],
        };
        if !check_masked(&format!("1daf30 case {case_no}"), &case, &graph_track_fn, u32::MAX) {
            return;
        }
        // `111590`: only `al` is read, the rest of `eax` is a leftover.
        let which = r.pick(&[0, 4, 5, 6, 31, 36, 37]);
        let case = Case {
            point: points::UNIT_TRACK_GATE.base,
            writes: &w,
            regs: Regs { eax: handle(1), ..regs() },
            stack: &[which],
            stubs: &stubs,
            watch: &[(STACK + 4, 4)],
        };
        if !check_masked(&format!("111590 case {case_no}"), &case, &track_gate_fn, 0xff) {
            return;
        }
    }
    assert!((1000..2000).contains(&preloaded), "the preload's stub is there in a share of the worlds ({preloaded} of 3000)");
}

/// The leaf on the typed side alone, every call answered with nothing.
fn run_leaf(entry: &EntryFn, w: &Writes, regs: Regs, stack: &[u32]) -> testing::Run {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for (at, bytes) in w {
        g.put(*at, bytes);
    }
    for (i, a) in stack.iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *a);
    }
    testing::run(entry, g, Regs { esp: STACK, ..regs }, |_, _| Regs::default())
}

/// The preload starts at retail's `ESP` under each leaf (read from the
/// disassembly): under `1daf30` four saved registers, its return and its
/// argument below the caller's `ESP` `A`, then the preload's argument and
/// return, so its entry `ESP` is `A - 0x20`; under `111590` three saved
/// registers, the key, `1daea0`'s return and two saved registers more, so
/// `A - 0x2c`. The leaf's entry (here `STACK`) is `A - 8`: `STACK - 24` and
/// `STACK - 36`.
#[test]
fn the_preload_starts_at_retails_esp_under_each_leaf() {
    let mut r = Rng::new(0x1dd9_d0);
    let (mut track, mut gate) = (0, 0);
    for _ in 0..300 {
        let (w, stubs) = unit_pose_world(&mut r);
        if !stubs.iter().any(|s| s.target == unit_slots::tracks::PRELOAD) {
            continue;
        }
        let run = run_leaf(&graph_track_fn, &w, Regs { eax: def(3), ..regs() }, &[key(2, 0xffff)]);
        run.result.as_ref().unwrap_or_else(|e| panic!("1daf30: {e}"));
        for c in &run.calls {
            assert_eq!(c.target, unit_slots::tracks::PRELOAD);
            assert_eq!(c.esp(STACK), STACK - 24, "1daf30's preload: the callee's ESP");
            track += 1;
        }
        let run = run_leaf(&track_gate_fn, &w, Regs { eax: handle(1), ..regs() }, &[4]);
        run.result.as_ref().unwrap_or_else(|e| panic!("111590: {e}"));
        for c in &run.calls {
            assert_eq!(c.target, unit_slots::tracks::PRELOAD);
            assert_eq!(c.esp(STACK), STACK - 36, "111590's preload: the callee's ESP");
            gate += 1;
        }
    }
    assert!(track > 50 && gate > 20, "both leaves preload ({track}, {gate})");
}
