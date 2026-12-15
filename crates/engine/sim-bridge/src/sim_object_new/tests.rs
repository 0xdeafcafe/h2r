//! The typed object creation against the lifted `b7b40` (`crate::lifted_diff`;
//! needs `H2_XBE`, else the differential passes without running), over
//! seeded worlds. Every one of the 35 guest callees is a stub on both sides.
//! Each case compares `eax`, the bytes popped, the callee log (target, the
//! registers the typed call sets, the stack words) and the watched memory:
//! the frame below `E`, the argument slot, the placement, the header, the
//! two bodies a callee may move the object between, and the creation
//! counter. The same cases run on the typed side alone too: every callee is
//! reached by some seed, and each call is made at retail's `ESP`.

use super::*;
use crate::lifted_diff::{Answer, Case, Rng, STACK, Stub, Writes, check_balanced, put};
use guest_layout::entry::testing;
use guest_layout::testing::FakeGuest;
use sim_objects::object_new::addr::*;
use sim_objects::object_new::{BSP_INDEX, FRAME, OBJECT_GLOBALS, ONE, TYPES};

const PLACEMENT: u32 = 0x0060_0000;
const PLACEMENT_BYTES: u32 = 0xc0;
const ARRAY: u32 = 0x0060_1000;
const DATA_AT: u32 = 0x0060_1100;
const BODIES: u32 = 0x0060_2000;
const BODY: u32 = 0x400;
const TAGS: u32 = 0x0060_8000;
const DEFS: u32 = 0x0060_9000;
const DEF: u32 = 0x100;
const DESCS: u32 = 0x0060_c000;
const GLOBALS: u32 = 0x0060_d000;
const TIME: u32 = 0x0060_d100;
const RECORD: u32 = 0x0060_d200;
const NONE: u32 = u32::MAX;
const JUNK: u32 = 0xdead_beef;
/// The definition's tag (index 0) and the model's (index 1).
const TAG: u32 = 0xe100_0000;
const MODEL_TAG: u32 = 0xe100_0001;

fn handle(slot: u32) -> u32 {
    ((0xe200 + slot) << 16) | slot
}

fn body(slot: u32) -> u32 {
    BODIES + slot * BODY
}

fn def(index: u32) -> u32 {
    DEFS + index * DEF
}

fn header(slot: u32) -> u32 {
    DATA_AT + slot * 12
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn random(w: &mut Writes, at: u32, bytes: u32, r: &mut Rng) {
    let v: Vec<u8> = (0..bytes).map(|_| r.next() as u8).collect();
    w.push((at, v));
}

const OK: Answer = Answer { eax: 1, effect: None };
const NO: Answer = Answer { eax: 0x100, effect: None };
/// `bc380`'s answers: the sizing that fails (0 to 7), or none (8).
const RESERVES: [&[Answer]; 9] = [
    &[NO],
    &[OK, NO],
    &[OK, OK, NO],
    &[OK, OK, OK, NO],
    &[OK, OK, OK, OK, NO],
    &[OK, OK, OK, OK, OK, NO],
    &[OK, OK, OK, OK, OK, OK, NO],
    &[OK, OK, OK, OK, OK, OK, OK, NO],
    &[OK],
];

/// One seeded world: the memory, the stubs and the regs.
struct World {
    writes: Writes,
    stubs: Vec<Stub>,
}

fn world(r: &mut Rng) -> World {
    let mut w = Writes::new();
    // The frame starts zero on both sides.
    w.push((STACK - 0x100, vec![0; 0x100]));
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x44, DATA_AT);
    for slot in 0..4 {
        random(&mut w, header(slot), 8, r);
        put(&mut w, header(slot) + 8, body(slot));
    }
    for slot in [1, 2] {
        random(&mut w, body(slot), BODY, r);
        put16(&mut w, body(slot) + 0x11c, r.pick(&[0, 8, 0x10, 0x18]) as u16);
        put16(&mut w, body(slot) + 0x11e, r.pick(&[0x140, 0x200, 0x300]) as u16);
        put16(&mut w, body(slot) + 0x12a, r.pick(&[0xffff, 0x100, 0x180]) as u16);
        put16(&mut w, body(slot) + 0x2c, r.pick(&[0xffff, 3]) as u16);
    }
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    for index in 0..4 {
        put(&mut w, TAGS + index * 16 + 8, def(index));
        random(&mut w, def(index), DEF, r);
    }
    // The definition: its type (each of the 13, the 1883 and 7e0 ones
    // often), model, effect, node count, `+ac` and `+bc`.
    let d = def(0);
    let ty = r.pick(&[0, 1, 2, 3, 4, 5, 6, 7, 7, 8, 8, 9, 9, 10, 11, 12]);
    put16(&mut w, d, ty as u16);
    put(&mut w, d + 0x38, r.pick(&[NONE, MODEL_TAG, MODEL_TAG, MODEL_TAG]));
    let effect = r.next();
    put(&mut w, d + 0x50, r.pick(&[NONE, effect]));
    put(&mut w, d + 0x94, r.pick(&[0, 3, 8, 0x8000_0003]));
    put16(&mut w, d + 0xac, r.pick(&[0, 2, 0xfffe]) as u16);
    // The model: its record, graph, regions and counts.
    let m = def(1);
    let other = r.next();
    put(&mut w, m + 0xc, r.pick(&[NONE, other]));
    put(&mut w, m + 0x14, r.pick(&[NONE, 0xe100_0003, 0xe100_0003]));
    put(&mut w, m + 0x60, r.pick(&[0, 1, NONE]));
    put(&mut w, m + 0x64, def(2));
    put(&mut w, m + 0x70, r.pick(&[0, 1, 5, NONE]));
    put(&mut w, m + 0x78, r.pick(&[0, 2, 7, 0x8000_0000]));
    put(&mut w, def(2) + 0xbc, r.pick(&[0, 1, 4]));
    // The descriptors' datum sizes.
    for t in 0..13 {
        put(&mut w, TYPES + 4 * t, DESCS + 0x10 * t);
        random(&mut w, DESCS + 0x10 * t, 0x10, r);
    }
    // The globals (sometimes none, or inactive), the BSP, the clock, 1.0.
    let globals = r.pick(&[GLOBALS, GLOBALS, GLOBALS, 0]);
    put(&mut w, OBJECT_GLOBALS, globals);
    random(&mut w, GLOBALS, 0x20, r);
    put8(&mut w, GLOBALS, r.pick(&[0, 1, 1]) as u8);
    put16(&mut w, BSP_INDEX, r.next() as u16);
    put(&mut w, ONE, 1.0f32.to_bits());
    put(&mut w, points::GAME_TIME.base, TIME);
    put(&mut w, TIME + 8, r.pick(&[0, 5, 6, 1000, 0x8000_0000]));
    for at in [RECORD + 0x28, RECORD + 0x8c] {
        let v = if r.next() % 8 == 0 { f32::NAN.to_bits() } else { r.float().to_bits() };
        put(&mut w, at, v);
    }
    // The placement.
    random(&mut w, PLACEMENT, PLACEMENT_BYTES, r);
    put(&mut w, PLACEMENT, r.pick(&[TAG, TAG, TAG, TAG, TAG, TAG, TAG, NONE]));
    // A fresh identity reads the globals' counter, so not with none.
    let identity = if globals == 0 { 3 } else { r.pick(&[0xff, 3]) };
    put8(&mut w, PLACEMENT + 0xb, identity as u8);
    put8(&mut w, PLACEMENT + 0xb8, r.pick(&[0, 1]) as u8);

    let moved = (header(1) + 8, body(2));
    let mut flag = Stub::new(FLAG_QUERY, 2, 8, r.pick(&[0, 1, 0x100]));
    let mut type_new = Stub::new(TYPE_NEW, 2, 8, r.pick(&[1, 1, 1, 1, 0, 0x100]));
    match r.next() % 6 {
        0 => flag.effect = Some(moved),
        1 => type_new.effect = Some(moved),
        _ => {}
    }
    let mut reserve = Stub::new(BLOCK_RESERVE, 3, 12, 1);
    reserve.script = RESERVES[r.pick(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 8, 8, 8, 8, 8, 8, 8]) as usize];
    let stubs = vec![
        Stub::new(FIXUP, 0, 0, r.next()),
        Stub::new(KIND_PREPARE, 0, 0, r.next()),
        Stub::new(ALLOC, 1, 4, r.pick(&[handle(1), handle(1), handle(1), handle(1), NONE])),
        flag,
        Stub::new(ROOT_FLAG, 0, 0, r.pick(&[0, 1, 0x200])),
        Stub::new(ATTACHMENTS, 5, 20, r.next()),
        Stub::new(ANNOUNCE, 0, 0, r.next()),
        Stub::new(RECORDS_INIT, 0, 0, r.next()),
        Stub::new(GRAPH_FIND, 1, 4, r.pick(&[0, 1, 1, 0x100])),
        Stub::new(RECORDS_RELEASE, 0, 0, r.next()),
        reserve,
        Stub::new(TAG_READY, 0, 0, r.pick(&[1, 1, 1, 1, 1, 0x100])),
        Stub::new(RECORD_INIT, 0, 0, r.next()),
        type_new,
        Stub::new(TYPE_DELETE, 0, 0, r.next()),
        Stub::new(BODY_FREE, 1, 4, r.next()),
        Stub::new(PLACEMENT_C, 0, 0, r.next()),
        Stub::new(PLACEMENT_AC, 2, 8, r.next()),
        Stub::new(PLACEMENT_74, 3, 12, r.next()),
        Stub::new(DAMAGE_INFO, 0, 0, r.pick(&[0, RECORD, RECORD])),
        Stub::new(CHANGE_COLORS, 1, 4, r.next()),
        Stub::new(ANIMATION_NEW, 0, 0, r.next()),
        Stub::new(REFRESH, 1, 4, r.next()),
        Stub::new(LOCATE, 1, 4, r.pick(&[0, 1, 0x100])),
        Stub::new(CONNECT, 2, 8, r.next()),
        Stub::new(NODES_NOTIFY, 0, 0, r.next()),
        Stub::new(WAKE, 0, 0, r.next()),
        Stub::new(NOTIFY_A, 1, 4, r.next()),
        Stub::new(NOTIFY_B, 0, 0, r.next()),
        Stub::new(TYPE_NEW_NOTIFY, 0, 0, r.next()),
        Stub::new(EFFECT_AT, 4, 16, r.next()),
        Stub::new(RASTER_FREE, 0, 0, r.next()),
        Stub::new(NOTIFY_C, 0, 0, r.next()),
        Stub::new(DELETE_GATE, 0, 0, r.pick(&[0, 1, 1, 0x200])),
        Stub::new(DELETE, 1, 4, r.next()),
    ];
    World { writes: w, stubs }
}

fn regs() -> Regs {
    Regs { eax: JUNK, ecx: JUNK ^ 1, edx: JUNK ^ 2, ebx: 0x0b0b_0b0b, ebp: 0x0e0e_0e0e, esi: 0x0505_0505, edi: 0x0d0d_0d0d, ..Default::default() }
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(object_new_entry(cx))
}

/// What the `n`th call of `stub` answers (`lifted_diff`'s rule).
fn answer(stub: &Stub, n: usize) -> (u32, Option<(u32, u32)>) {
    match stub.script.len() {
        0 => (stub.eax, stub.effect),
        len => {
            let a = stub.script[n.min(len - 1)];
            (a.eax, a.effect)
        }
    }
}

/// The bytes retail has pushed below `E` when it calls `target`: `ebx`
/// and `ebp` saved before the fixup, `esi` before the kind preparation
/// and the allocation, `edi` before everything after.
fn pushed(target: u32) -> u32 {
    if target == FIXUP {
        FRAME - 8
    } else if target == KIND_PREPARE || target == ALLOC {
        FRAME - 4
    } else {
        FRAME
    }
}

/// The typed side alone: the callees' targets in order, each call held to
/// retail's `ESP`, and the result.
fn typed(w: &World) -> (Vec<u32>, u32) {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x3000, 0x3800);
    for (at, bytes) in &w.writes {
        g.put(*at, bytes);
    }
    g.put_u32(STACK + 4, PLACEMENT);
    let mut seen: Vec<u32> = Vec::new();
    let run = testing::run(&entry_fn, g, Regs { esp: STACK, ..regs() }, |c, mem| {
        let stub = w.stubs.iter().find(|s| s.target == c.target).unwrap_or_else(|| panic!("{:#x} is no stub", c.target));
        let n = seen.iter().filter(|&&t| t == c.target).count();
        seen.push(c.target);
        let (eax, effect) = answer(stub, n);
        for (at, v) in effect.into_iter().chain(stub.second) {
            mem.write(at, &v.to_le_bytes()).unwrap();
        }
        Regs { eax, ..Default::default() }
    });
    let ret = run.result.unwrap_or_else(|e| panic!("the typed entry: {e}"));
    assert_eq!(ret.pop, 4);
    for c in &run.calls {
        assert_eq!(c.reserve, pushed(c.target), "the call to {:#x}: the frame above it", c.target);
        assert_eq!(c.esp(STACK), STACK - pushed(c.target) - 4 * c.args.len() as u32 - 4, "{:#x}: ESP", c.target);
    }
    (run.calls.iter().map(|c| c.target).collect(), ret.eax)
}

#[test]
fn the_typed_object_new_matches_b7b40() {
    let mut r = Rng::new(0x000b_7b40);
    let mut reached = std::collections::BTreeMap::<u32, usize>::new();
    let mut made = [0usize; 2];
    let mut lifted = true;
    for case_no in 0..4000 {
        let w = world(&mut r);
        let (calls, eax) = typed(&w);
        for t in calls {
            *reached.entry(t).or_default() += 1;
        }
        made[usize::from(eax != NONE)] += 1;
        if !lifted {
            continue;
        }
        let watch = [
            (STACK - FRAME, FRAME),
            (STACK + 4, 4),
            (PLACEMENT, PLACEMENT_BYTES),
            (header(1), 12),
            (body(1), BODY),
            (body(2), BODY),
            (GLOBALS + 0x18, 4),
        ];
        let case = Case { point: points::CREATURE_PROBE_OBJECT_NEW.base, writes: &w.writes, regs: regs(), stack: &[PLACEMENT], stubs: &w.stubs, watch: &watch };
        lifted = check_balanced(&format!("b7b40 case {case_no}"), &case, &entry_fn, u32::MAX);
    }
    let missed: Vec<String> = GUEST_CALLS.iter().filter(|t| !reached.contains_key(t)).map(|t| format!("{t:#x}")).collect();
    assert!(missed.is_empty(), "callees no seed reaches: {missed:?} (reached {reached:x?})");
    assert!(made.iter().all(|&n| n > 200), "the cases make objects and fail to ({made:?})");
}

/// A type past the descriptor table is a gap, and the creation fails
/// before the allocation.
#[test]
fn a_type_past_the_table_fails_before_the_allocation() {
    let mut r = Rng::new(7);
    let mut w = world(&mut r);
    put16(&mut w.writes, def(0), 13);
    put(&mut w.writes, PLACEMENT, TAG);
    let (calls, eax) = logging::gap::carry_on(|| typed(&w));
    assert_eq!(eax, NONE);
    assert!(!calls.contains(&ALLOC), "{calls:x?}");
}

/// A negative node block size (retail's fill would run off the body) is a
/// gap: the datum is freed and the creation fails, before the type new.
#[test]
fn a_negative_node_block_frees_the_datum() {
    let mut r = Rng::new(11);
    let mut w = world(&mut r);
    put(&mut w.writes, PLACEMENT, TAG);
    put(&mut w.writes, def(0) + 0x94, 3);
    put16(&mut w.writes, body(1) + 0x11c, 0x8000);
    put16(&mut w.writes, body(2) + 0x11c, 0x8000);
    w.stubs.retain(|s| s.target != ALLOC && s.target != BLOCK_RESERVE && s.target != TAG_READY);
    w.stubs.push(Stub::new(ALLOC, 1, 4, handle(1)));
    w.stubs.push(Stub::new(BLOCK_RESERVE, 3, 12, 1));
    w.stubs.push(Stub::new(TAG_READY, 0, 0, 1));
    let (calls, eax) = logging::gap::carry_on(|| typed(&w));
    assert_eq!(eax, NONE);
    assert_eq!(calls.last(), Some(&BODY_FREE), "{calls:x?}");
    assert!(!calls.contains(&TYPE_NEW), "{calls:x?}");
}
