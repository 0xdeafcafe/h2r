//! The four typed entries against their lifted bodies (`crate::lifted_diff`;
//! needs `H2_XBE`, else each differential passes without running), over
//! seeded worlds. Every guest callee is a stub on both sides (`f0760`,
//! `1c6f60`, `badc0`, `1d24a0`); `142a60` runs in the interpreter on the
//! lifted side and as `sim_anim::skeleton::compose` on the typed one. Each
//! case compares the callee log (target, the registers the typed call
//! sets, the stack words), `eax` where a caller reads it, the bytes
//! popped, the watched memory (the entry's argument slots and the frame
//! retail writes below `E`, the body word the crate writes, the composed
//! matrix) and holds the lifted x87 stack to its start. One more test
//! holds each guest call to retail's `ESP` at the callee.

use super::*;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_balanced, put};
use guest_layout::entry::{EntryFn, testing};
use guest_layout::testing::FakeGuest;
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
