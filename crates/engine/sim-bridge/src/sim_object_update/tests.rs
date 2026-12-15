//! The five typed entries against their lifted bodies (`crate::lifted_diff`;
//! needs `H2_XBE`, else each differential passes without running), over
//! seeded worlds: an object tree under slot 1 (children and siblings, so
//! `bc470` and `bc820` recurse on both sides, the lifted side in the
//! interpreter), each object's header and body fields drawn from the
//! values the branches test, the network mode, the physics components and
//! four type descriptors whose ancestry lists hold zero to three levels.
//! Every guest callee is a stub on both sides, the type slots too. Each
//! case compares the callee log (target, the registers the typed call
//! sets, the stack words), all of `eax`, the bytes popped, the watched
//! memory (the headers, the bodies, `bc470`'s argument slot, `bc820`'s
//! node mask) and holds the lifted x87 stack to its start. One more test
//! holds each guest call to retail's `ESP` at the callee, recursion
//! included.

use super::*;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_balanced, put};
use guest_layout::entry::{EntryFn, testing};
use guest_layout::testing::FakeGuest;
use sim_objects::object_update::{
    ATTACHMENTS, BOUNDS, CHANGE_COLORS, COMPONENT_NODES, COMPONENT_PRE_UPDATE, COMPONENT_TRANSFORM, DAMAGE_UPDATE,
    NODE_MATRICES, NODES_NOTIFY, POST_MASK, REPLICATED_TRANSFORM, ANIMATION_TICK, TYPE_UPDATE, WAKE_FOR_POST,
};
use sim_objects::kind_state::{Kind, Level};
use sim_objects::object_update::{DISPATCH_FRAME, RETAIL_SLOTS, RustSlot, rust_slot};
use sim_objects::object_walks::DESCRIPTORS;
use sim_objects::poses_crate::{CHANNEL_EVALUATE, LOOKUP, VEHICLE_FRAME, VEHICLE_POSE_CHANNELS};

const ARRAY: u32 = 0x0060_0000;
const DATA_AT: u32 = 0x0060_0100;
const BODIES: u32 = 0x0060_1000;
const BODY: u32 = 0x400;
const GLOBALS: u32 = 0x0060_4000;
const COMPONENTS: u32 = 0x0060_5000;
const COMPONENT_DATA: u32 = 0x0060_5100;
const DESCS: u32 = 0x0060_6000;
const LEVELS: u32 = 0x0060_7000;
/// The type slots' functions: stubs on both sides.
const SLOTS: [u32; 3] = [0x0010_0010, 0x0010_0020, 0x0010_0030];
/// The object slots the worlds lay out.
const OBJECTS_N: u32 = 5;
const NONE: u32 = u32::MAX;
const JUNK: u32 = 0xdead_beef;
const TAGS: u32 = 0x0060_8000;
const DEFS: u32 = 0x0060_9000;
const DEF: u32 = 0x100;
/// The after-root's matrix argument.
const MATRIX: u32 = 0x0060_e000;
/// The slot offsets the three dispatchers read, and the dispatchers.
const POST_SLOT_OFF: u32 = 0x44;
const POSE_SLOT_OFF: u32 = 0x6c;
const AFTER_ROOT_SLOT_OFF: u32 = 0x70;
const DISPATCHERS: [u32; 3] =
    [points::OBJECT_TYPE_POST_UPDATE.base, points::OBJECT_TYPE_POSE.base, points::OBJECT_TYPE_AFTER_ROOT.base];

fn handle(slot: u32) -> u32 {
    ((0xe200 + slot) << 16) | slot
}

fn body(slot: u32) -> u32 {
    BODIES + slot * BODY
}

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn regs() -> Regs {
    Regs { eax: JUNK, ecx: JUNK ^ 1, edx: JUNK ^ 2, ebx: 0x0b0b_0b0b, ebp: 0x0e0e_0e0e, esi: 0x0505_0505, edi: 0x0d0d_0d0d, ..Default::default() }
}

/// Each slot's children, by tree shape: slot 1 is the root.
fn shape(n: u32) -> [Vec<u32>; OBJECTS_N as usize] {
    match n % 5 {
        0 => [vec![], vec![], vec![], vec![], vec![]],
        1 => [vec![], vec![2], vec![], vec![], vec![]],
        2 => [vec![], vec![2, 3], vec![], vec![], vec![]],
        3 => [vec![], vec![2, 3], vec![], vec![4], vec![]],
        _ => [vec![], vec![2], vec![3, 4], vec![], vec![]],
    }
}

/// The objects array (each header's flags and kind 0, its body zeroed),
/// the tree's links (first child `+10`, next sibling `+c`), the game
/// globals (mode 0) and the physics components (four zeroed records).
fn base(kids: &[Vec<u32>; OBJECTS_N as usize]) -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x44, DATA_AT);
    for slot in 0..OBJECTS_N {
        let mut h = vec![0u8; 12];
        h[..2].copy_from_slice(&((handle(slot) >> 16) as u16).to_le_bytes());
        h[8..].copy_from_slice(&body(slot).to_le_bytes());
        w.push((DATA_AT + 12 * slot, h));
        w.push((body(slot), vec![0; BODY as usize]));
    }
    for (parent, children) in kids.iter().enumerate() {
        put(&mut w, body(parent as u32) + 0x10, children.first().map_or(NONE, |&c| handle(c)));
        for (i, &c) in children.iter().enumerate() {
            put(&mut w, body(c) + 0xc, children.get(i + 1).map_or(NONE, |&n| handle(n)));
        }
    }
    put(&mut w, points::GAME_GLOBALS.base, GLOBALS);
    w.push((GLOBALS, vec![0; 16]));
    put(&mut w, points::PHYSICS_COMPONENTS.base, COMPONENTS);
    put(&mut w, COMPONENTS + 0x44, COMPONENT_DATA);
    w.push((COMPONENT_DATA, vec![0; 4 * 0xa0]));
    w
}

/// The objects of the tree (the root first).
fn members(kids: &[Vec<u32>; OBJECTS_N as usize]) -> Vec<u32> {
    let mut out = vec![1];
    out.extend(kids.iter().flatten());
    out
}

fn set_flags(w: &mut Writes, slot: u32, flags: u8) {
    put8(w, DATA_AT + 12 * slot + 2, flags);
}

fn set_kind(w: &mut Writes, slot: u32, kind: u8) {
    put8(w, DATA_AT + 12 * slot + 3, kind);
}

/// Type `t`'s descriptor at `desc`, its ancestry the levels whose slot at
/// `off` holds each of `slots` (0 is none).
fn descriptor(w: &mut Writes, t: i32, desc: u32, slots: &[u32], off: u32, first_level: u32) {
    put(w, DESCRIPTORS.wrapping_add((t as u32).wrapping_mul(4)), desc);
    w.push((desc, vec![0; 0x100]));
    for (i, &slot) in slots.iter().enumerate() {
        let level = LEVELS + 0x100 * (first_level + i as u32);
        w.push((level, vec![0; 0x100]));
        put(w, desc + 0x84 + 4 * i as u32, level);
        put(w, level + off, slot);
    }
    put(w, desc + 0x84 + 4 * slots.len() as u32, 0);
}

/// Types 0, 1, 2 and -1, each with zero to three levels of random slots.
fn descriptors(w: &mut Writes, r: &mut Rng, off: u32) {
    for (k, t) in [0, 1, 2, -1].into_iter().enumerate() {
        let n = r.next() % 4;
        let slots: Vec<u32> = (0..n).map(|_| r.pick(&[0, SLOTS[0], SLOTS[1], SLOTS[2]])).collect();
        descriptor(w, t, DESCS + 0x100 * k as u32, &slots, off, 4 * k as u32);
    }
}

fn answer(r: &mut Rng) -> u32 {
    let other = r.next();
    r.pick(&[0, 0, 1, 0x100, other])
}

fn pre_fn(cx: Cx) -> EntryFuture {
    Box::pin(pre_entry(cx))
}

fn post_fn(cx: Cx) -> EntryFuture {
    Box::pin(post_entry(cx))
}

fn type_post_fn(cx: Cx) -> EntryFuture {
    Box::pin(type_post_update_entry(cx))
}

fn type_pose_fn(cx: Cx) -> EntryFuture {
    Box::pin(type_pose_entry(cx))
}

fn type_after_root_fn(cx: Cx) -> EntryFuture {
    Box::pin(type_after_root_entry(cx))
}

/// The pre-update's world: per object its header flags (bit 1 active, 2
/// cleared, 5 attached), body `+c0` (bit 2 the wake, 6 the component),
/// `+d8`, the animation block (none, or at `+200` with its `+68` word),
/// the component, the stun timer; the network mode. Answers the root's
/// header flags.
fn pre_world(r: &mut Rng, kids: &[Vec<u32>; OBJECTS_N as usize]) -> (Writes, u8) {
    let mut w = base(kids);
    let mut root = 0;
    for slot in members(kids) {
        let other = r.next() as u8 | 2;
        let flags = r.pick(&[0x02, 0x06, 0x02, 0x22, 0x00, 0x46, u32::from(other)]) as u8;
        if slot == 1 {
            root = flags;
        }
        set_flags(&mut w, slot, flags);
        let b = body(slot);
        put8(&mut w, b + 0xc0, r.next() as u8);
        put8(&mut w, b + 0xd8, r.next() as u8);
        let animation = r.pick(&[0xffff, 0x200, 0x200]) as u16;
        put16(&mut w, b + 0x12a, animation);
        let other = r.next();
        put(&mut w, b + 0x268, r.pick(&[NONE, other]));
        put(&mut w, b + 0xb4, r.pick(&[NONE, 0xe400_0001, 0xe400_0003]));
        put8(&mut w, b + 0xb3, r.pick(&[0, 0, 0, 1, 7]) as u8);
    }
    put8(&mut w, GLOBALS + 0xc, r.pick(&[0, 1, 4, 5, 0x84]) as u8);
    (w, root)
}

#[test]
fn the_typed_pre_update_matches_bc470() {
    let mut r = Rng::new(0x000b_c470);
    let mut reached = [0usize; 4];
    for case_no in 0..1500 {
        let kids = shape(r.next());
        let (w, root) = pre_world(&mut r, &kids);
        let stubs = [
            Stub::new(WAKE_FOR_POST, 0, 0, answer(&mut r)),
            Stub::new(REPLICATED_TRANSFORM, 0, 0, answer(&mut r)),
            Stub::new(ANIMATION_TICK, 0, 0, answer(&mut r)),
            Stub::new(TYPE_UPDATE, 1, 4, answer(&mut r)),
            Stub::new(DAMAGE_UPDATE, 1, 4, answer(&mut r)),
            Stub::new(CHANGE_COLORS, 1, 4, answer(&mut r)),
            Stub::new(COMPONENT_PRE_UPDATE, 0, 0, answer(&mut r)),
        ];
        let stack = [handle(1)];
        let case = Case {
            point: points::OBJECT_PRE_UPDATE.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &stubs,
            watch: &[(DATA_AT, 12 * OBJECTS_N), (BODIES, BODY * OBJECTS_N), (STACK + 4, 4)],
        };
        if !check_balanced(&format!("bc470 case {case_no}"), &case, &pre_fn, u32::MAX) {
            return;
        }
        let path = match (root & 2 != 0, root & 0x20 != 0) {
            (false, _) => 0,
            (true, true) => 1,
            (true, false) if kids[1].is_empty() => 2,
            _ => 3,
        };
        reached[path] += 1;
    }
    assert!(reached.iter().all(|&n| n > 100), "inactive, attached, active alone and with children ({reached:?})");
}

/// The post-update's world: per object its header flags (bit 6 the
/// attachments) and kind (7, or 39 with the same low five bits, takes the
/// component branch), the component and body `+c0`, the node bytes
/// (`+114`), its type (`+aa`); the records' `+4` (bit 15); the descriptors'
/// slot `+44`; the node mask's bytes. Answers whether the root takes the
/// component branch.
fn post_world(r: &mut Rng, kids: &[Vec<u32>; OBJECTS_N as usize]) -> (Writes, bool) {
    let mut w = base(kids);
    let mut machine = false;
    for slot in members(kids) {
        set_flags(&mut w, slot, r.next() as u8);
        let kind = r.pick(&[7, 7, 0, 1, 6, 11, 39]) as u8;
        set_kind(&mut w, slot, kind);
        if slot == 1 {
            machine = kind & 31 == 7;
        }
        let b = body(slot);
        put(&mut w, b + 0xb4, r.pick(&[NONE, 0xe400_0001, 0xe400_0002]));
        put8(&mut w, b + 0xc0, r.next() as u8);
        put16(&mut w, b + 0x114, r.pick(&[0, 52, 520, 1664, 1716, 13312]) as u16);
        put8(&mut w, b + 0xaa, r.pick(&[0, 1, 2, 0xff]) as u8);
    }
    for index in 1..3 {
        put(&mut w, COMPONENT_DATA + 0xa0 * index + 4, r.next());
    }
    descriptors(&mut w, r, 0x44);
    w.push((STACK - POST_MASK, vec![0xa5; POST_MASK as usize]));
    (w, machine)
}

fn post_stubs(r: &mut Rng) -> [Stub; 9] {
    [
        Stub::new(COMPONENT_TRANSFORM, 1, 4, answer(r)),
        Stub::new(NODE_MATRICES, 1, 4, answer(r)),
        Stub::new(COMPONENT_NODES, 3, 12, answer(r)),
        Stub::new(BOUNDS, 1, 4, answer(r)),
        Stub::new(ATTACHMENTS, 5, 20, answer(r)),
        Stub::new(NODES_NOTIFY, 0, 0, answer(r)),
        Stub::new(SLOTS[0], 1, 4, answer(r)),
        Stub::new(SLOTS[1], 1, 4, answer(r)),
        Stub::new(SLOTS[2], 1, 4, answer(r)),
    ]
}

#[test]
fn the_typed_post_update_matches_bc820() {
    let mut r = Rng::new(0x000b_c820);
    let mut reached = [[0usize; 2]; 2];
    for case_no in 0..1500 {
        let kids = shape(r.next());
        let (w, machine) = post_world(&mut r, &kids);
        let stubs = post_stubs(&mut r);
        let stack = [handle(1)];
        let case = Case {
            point: points::OBJECT_POST_UPDATE.base,
            writes: &w,
            regs: regs(),
            stack: &stack,
            stubs: &stubs,
            watch: &[(DATA_AT, 12 * OBJECTS_N), (BODIES, BODY * OBJECTS_N), (STACK - POST_MASK, POST_MASK), (STACK + 4, 4)],
        };
        if !check_balanced(&format!("bc820 case {case_no}"), &case, &post_fn, u32::MAX) {
            return;
        }
        reached[usize::from(machine)][usize::from(!kids[1].is_empty())] += 1;
    }
    assert!(reached.iter().flatten().all(|&n| n > 100), "machines and not, with children and without ({reached:?})");
}

/// One object (slot 1) of type 0, 1, 2 or -1 (body `+aa`), with the four
/// types' descriptors over the slot at `off`.
fn dispatch_world(r: &mut Rng, off: u32) -> Writes {
    let mut w = base(&shape(0));
    put8(&mut w, body(1) + 0xaa, r.pick(&[0, 1, 2, 0xff]) as u8);
    descriptors(&mut w, r, off);
    w
}

fn slot_stubs(r: &mut Rng, args: usize) -> [Stub; 3] {
    let pop = 4 * args as u32;
    [Stub::new(SLOTS[0], args, pop, answer(r)), Stub::new(SLOTS[1], args, pop, answer(r)), Stub::new(SLOTS[2], args, pop, answer(r))]
}

#[test]
fn the_typed_type_post_update_matches_108cd0() {
    let mut r = Rng::new(0x0010_8cd0);
    for case_no in 0..400 {
        let w = dispatch_world(&mut r, 0x44);
        let stubs = slot_stubs(&mut r, 1);
        let case = Case {
            point: points::OBJECT_TYPE_POST_UPDATE.base,
            writes: &w,
            regs: Regs { edi: handle(1), ..regs() },
            stack: &[],
            stubs: &stubs,
            watch: &[(BODIES, BODY * OBJECTS_N)],
        };
        if !check_balanced(&format!("108cd0 case {case_no}"), &case, &type_post_fn, u32::MAX) {
            return;
        }
    }
}

#[test]
fn the_typed_type_pose_matches_109050() {
    let mut r = Rng::new(0x0010_9050);
    for case_no in 0..400 {
        let w = dispatch_world(&mut r, 0x6c);
        let stubs = slot_stubs(&mut r, 4);
        let stack = [r.next(), r.next(), r.next()];
        let case = Case {
            point: points::OBJECT_TYPE_POSE.base,
            writes: &w,
            regs: Regs { ebx: handle(1), ..regs() },
            stack: &stack,
            stubs: &stubs,
            watch: &[(STACK + 4, 12)],
        };
        if !check_balanced(&format!("109050 case {case_no}"), &case, &type_pose_fn, u32::MAX) {
            return;
        }
    }
}

#[test]
fn the_typed_type_after_root_matches_1090d0() {
    let mut r = Rng::new(0x0010_90d0);
    for case_no in 0..400 {
        let w = dispatch_world(&mut r, 0x70);
        let stubs = slot_stubs(&mut r, 2);
        let stack = [r.next()];
        let case = Case {
            point: points::OBJECT_TYPE_AFTER_ROOT.base,
            writes: &w,
            regs: Regs { ebx: handle(1), ..regs() },
            stack: &stack,
            stubs: &stubs,
            watch: &[(STACK + 4, 4)],
        };
        if !check_balanced(&format!("1090d0 case {case_no}"), &case, &type_after_root_fn, u32::MAX) {
            return;
        }
    }
}

/// The retail function at `off` of `level`, if retail has one there.
fn retail_slot(level: Level, off: u32) -> Option<(u32, Option<RustSlot>)> {
    RETAIL_SLOTS.iter().find(|s| s.0 == level && s.1 == off).map(|s| (s.2, s.3))
}

/// The tag table (four definitions) and a device's definition chain: its
/// model (none or tag 2), the model's graph (none or tag 3), the animation
/// block word and the two channels' handles and words (`107000`).
fn device_parts(w: &mut Writes, r: &mut Rng) {
    put(w, points::TAG_ENTRIES.base, TAGS);
    for index in 0..4 {
        put(w, TAGS + index * 16 + 8, DEFS + index * DEF);
        w.push((DEFS + index * DEF, vec![0; DEF as usize]));
    }
    let b = body(1);
    put(w, b, 0xe100_0001);
    put(w, DEFS + DEF + 0x38, r.pick(&[NONE, 0xe100_0002, 0xe100_0002]));
    put(w, DEFS + 2 * DEF + 4, r.pick(&[NONE, 0xe100_0003, 0xe100_0003]));
    put16(w, b + 0x12a, r.pick(&[0xffff, 0x180, 0x180]) as u16);
    for off in [0x18c, 0x1ac] {
        let other = r.next();
        put(w, b + off, r.pick(&[NONE, 0x1234_0007, other]));
        put16(w, b + off + 6, r.pick(&[0xffff, 0, 5]) as u16);
    }
}

/// A scenery's parent (none or slot 2, `+138`), the parent's root node
/// offset and matrix, and the matrix at [`MATRIX`] (`10a390`). Answers
/// what the lookup `badc0` finds.
fn scenery_parts(w: &mut Writes, r: &mut Rng) -> u32 {
    put(w, body(1) + 0x138, r.pick(&[NONE, handle(2), handle(2)]));
    let node = r.pick(&[0x120, 0x154, 0x188]);
    put16(w, body(2) + 0x116, node as u16);
    for k in 0..13 {
        put(w, body(2) + node + 4 * k, r.float().to_bits());
        put(w, MATRIX + 4 * k, r.float().to_bits());
    }
    r.pick(&[0, body(2), body(2)])
}

/// One object (slot 1) of kind `k` under a descriptor laid out as
/// retail's: one level per ancestry level, each holding at `off` the
/// retail function there or none, one retail function in five swapped for
/// a mod's (`SLOTS[0]`, a guest call). The unit kernels (`dd990`,
/// `112070`, `112dc0`) are always swapped: their own diffs and the
/// dispatcher test in sim-objects cover them, and their callees are past
/// this world. The creature has no component (`118b80` returns at once).
/// Answers the world, what `badc0` finds, and how many slots run as Rust
/// on the typed side.
fn kind_world(r: &mut Rng, k: Kind, off: u32) -> (Writes, u32, usize) {
    let mut w = base(&shape(0));
    put8(&mut w, body(1) + 0xaa, k.type_byte());
    put(&mut w, body(1) + 0xb4, NONE);
    device_parts(&mut w, r);
    let found = scenery_parts(&mut w, r);
    let mut rust = 0;
    let slots: Vec<u32> = k
        .ancestry()
        .iter()
        .map(|&level| match retail_slot(level, off) {
            Some(_) if r.next() % 5 == 0 => SLOTS[0],
            Some((_, Some(RustSlot::BipedPostUpdate | RustSlot::UnitPose | RustSlot::UnitAfterRoot))) => SLOTS[0],
            Some((at, kernel)) => {
                rust += usize::from(kernel.is_some());
                at
            }
            None => 0,
        })
        .collect();
    descriptor(&mut w, i32::from(k.type_byte()), DESCS, &slots, off, 0);
    (w, found, rust)
}

/// Every guest callee a retail descriptor's slots reach: the Rust slots'
/// own callees and the mod's slot.
fn kind_stubs(r: &mut Rng, found: u32, args: usize) -> [Stub; 4] {
    [
        Stub::new(VEHICLE_POSE_CHANNELS, 3, 12, r.next()),
        Stub::new(CHANNEL_EVALUATE, 4, 16, r.next()),
        Stub::new(LOOKUP, 1, 4, found),
        Stub::new(SLOTS[0], args, 4 * args as u32, answer(r)),
    ]
}

/// Each dispatcher over each kind's retail ancestry and slot functions:
/// the slots with a typed kernel (`f0f50`, `107000`, `10a390`, `118b80`)
/// run as Rust on the typed side and as their lifted bodies on the other;
/// the rest, a mod's function in a retail slot, and the unit kernels
/// (swapped for a mod's, [`kind_world`]) are guest calls.
#[test]
fn the_dispatchers_match_over_each_kinds_retail_slots() {
    let mut r = Rng::new(0x0004_6863);
    let mut rust = [[0usize; 13]; 3];
    for (d, off) in [POST_SLOT_OFF, POSE_SLOT_OFF, AFTER_ROOT_SLOT_OFF].into_iter().enumerate() {
        for k in Kind::ALL {
            for case_no in 0..60 {
                let (w, found, n) = kind_world(&mut r, k, off);
                let name = format!("{off:#x} {k:?} case {case_no}");
                let (entry, regs, stack, args): (&EntryFn, Regs, Vec<u32>, usize) = match off {
                    POST_SLOT_OFF => (&type_post_fn as &EntryFn, Regs { edi: handle(1), ..regs() }, vec![], 1),
                    POSE_SLOT_OFF => (&type_pose_fn as &EntryFn, Regs { ebx: handle(1), ..regs() }, vec![r.next(), r.next(), r.next()], 4),
                    _ => (&type_after_root_fn as &EntryFn, Regs { ebx: handle(1), ..regs() }, vec![MATRIX], 2),
                };
                let stubs = kind_stubs(&mut r, found, args);
                // `f0f50`'s frame for `f0760` (`{s1, s2, s0}` at the slot's
                // entry less `c`), clear of every other callee's pushes.
                let frame = (STACK - DISPATCH_FRAME - 0x14 - VEHICLE_FRAME, VEHICLE_FRAME);
                let mut watch = vec![(BODIES, BODY * OBJECTS_N), (MATRIX, 0x34), (STACK + 4, 4 * stack.len() as u32)];
                if k == Kind::Vehicle && off == POSE_SLOT_OFF {
                    watch.push(frame);
                }
                let case = Case { point: DISPATCHERS[d], writes: &w, regs, stack: &stack, stubs: &stubs, watch: &watch };
                if !check_balanced(&name, &case, entry, u32::MAX) {
                    return;
                }
                rust[d][usize::from(k.type_byte())] += n;
            }
        }
    }
    // Each kernel ran for its kinds: the creature's post update, the
    // vehicle's and the devices' pose, the scenery's after-root.
    for (d, k) in [
        (0, Kind::Creature),
        (1, Kind::Vehicle),
        (1, Kind::Machine),
        (1, Kind::Control),
        (1, Kind::LightFixture),
        (2, Kind::Scenery),
    ] {
        assert!(rust[d][usize::from(k.type_byte())] > 30, "{k:?} through dispatcher {d}: {rust:?}");
    }
    assert!(rust[0][0] == 0 && rust[1][0] == 0 && rust[2][0] == 0, "the biped's unit kernels are swapped here: {rust:?}");
}

/// [`rust_slot`] takes a kernel only for its kind's level and retail
/// address: a mod's function, another kind's level and a type byte past
/// the table stay guest calls.
#[test]
fn a_rust_slot_needs_the_kind_level_and_retail_address() {
    let pose = points::VEHICLE_POSE.base;
    assert_eq!(rust_slot(Kind::from_type(1), 2, POSE_SLOT_OFF, pose), Some(RustSlot::VehiclePose));
    assert_eq!(rust_slot(Kind::from_type(1), 2, POSE_SLOT_OFF, SLOTS[0]), None, "a mod's function");
    assert_eq!(rust_slot(Kind::from_type(1), 1, POSE_SLOT_OFF, pose), None, "the unit level");
    assert_eq!(rust_slot(Kind::from_type(0), 2, POSE_SLOT_OFF, pose), None, "the biped");
    assert_eq!(rust_slot(Kind::from_type(0xff), 2, POSE_SLOT_OFF, pose), None, "type -1");
    let device = points::DEVICE_POSE.base;
    for t in [7, 8, 9] {
        assert_eq!(rust_slot(Kind::from_type(t), 1, POSE_SLOT_OFF, device), Some(RustSlot::DevicePose), "type {t}");
    }
    assert_eq!(rust_slot(Kind::from_type(7), 1, AFTER_ROOT_SLOT_OFF, device), None, "another slot");
    assert_eq!(
        rust_slot(Kind::from_type(6), 1, AFTER_ROOT_SLOT_OFF, points::SCENERY_AFTER_ROOT.base),
        Some(RustSlot::SceneryAfterRoot)
    );
    assert_eq!(
        rust_slot(Kind::from_type(12), 1, POST_SLOT_OFF, points::CREATURE_POST_UPDATE.base),
        Some(RustSlot::CreaturePostUpdate)
    );
    let biped = Kind::from_type(0);
    assert_eq!(rust_slot(biped, 2, POST_SLOT_OFF, points::BIPED_POST_UPDATE.base), Some(RustSlot::BipedPostUpdate));
    for t in [0, 1] {
        let k = Kind::from_type(t);
        assert_eq!(rust_slot(k, 1, POSE_SLOT_OFF, points::SIM_UNIT_POSE.base), Some(RustSlot::UnitPose), "type {t}");
        assert_eq!(rust_slot(k, 1, AFTER_ROOT_SLOT_OFF, points::UNIT_AFTER_ROOT.base), Some(RustSlot::UnitAfterRoot), "type {t}");
        assert_eq!(rust_slot(k, 1, POSE_SLOT_OFF, SLOTS[0]), None, "a mod's unit pose, type {t}");
    }
    for (level, off, at, kernel) in RETAIL_SLOTS {
        let owners: Vec<Kind> = Kind::ALL.into_iter().filter(|k| k.ancestry().contains(&level)).collect();
        assert!(!owners.is_empty(), "{level:?} is some kind's level");
        for k in owners {
            let n = k.ancestry().iter().position(|&l| l == level).expect("listed") as u32;
            assert_eq!(rust_slot(Some(k), n, off, at), kernel, "{k:?} {level:?} {off:#x}");
        }
    }
}

/// Each guest call starts at retail's `ESP`: the entry's less what retail
/// pushed (its frame, the arguments and the return address), a child's
/// entry `ESP` being its parent's call's.
#[test]
fn each_guest_call_starts_at_retails_esp() {
    const S: u32 = STACK;
    // bc470: an active root and one active child, nothing but the three
    // updates each; the child is entered at S-18.
    let mut pre = base(&shape(1));
    set_flags(&mut pre, 1, 2);
    set_flags(&mut pre, 2, 2);
    for slot in [1, 2] {
        put16(&mut pre, body(slot) + 0x12a, 0xffff);
        put(&mut pre, body(slot) + 0xb4, NONE);
    }
    // bc820 of a type 0 object: no component, the node matrices, one slot
    // `+44` level (108cd0 entered at S-30), the attachments (header bit 6).
    let mut node = base(&shape(0));
    set_flags(&mut node, 1, 0x40);
    put(&mut node, body(1) + 0xb4, NONE);
    descriptor(&mut node, 0, DESCS, &[SLOTS[0]], 0x44, 0);
    // bc820 of a machine with a component whose record's bit 15 is set.
    let mut machine = base(&shape(0));
    set_flags(&mut machine, 1, 0x40);
    set_kind(&mut machine, 1, 7);
    put(&mut machine, body(1) + 0xb4, 0xe400_0001);
    put8(&mut machine, body(1) + 0xc0, 0x40);
    put16(&mut machine, body(1) + 0x114, 520);
    put(&mut machine, COMPONENT_DATA + 0xa0 + 4, 0x8000);
    descriptor(&mut machine, 0, DESCS, &[SLOTS[0]], 0x44, 0);
    let dispatch = |off| {
        let mut w = base(&shape(0));
        descriptor(&mut w, 0, DESCS, &[SLOTS[0]], off, 0);
        w
    };
    let one = vec![handle(1)];
    let cases: [(&str, &EntryFn, Writes, Regs, Vec<u32>, Vec<u32>); 6] = [
        // Four saved registers, one argument; the child's the same below S-18.
        ("bc470", &pre_fn, pre, regs(), one.clone(), vec![S - 0x18, S - 0x18, S - 0x18, S - 0x30, S - 0x30, S - 0x30]),
        // `sub esp, 20` and three saved registers: bd090, the slot (108cd0's
        // `esi` and argument under S-30), bdef0, bef30, be1d0.
        ("bc820", &post_fn, node, regs(), one.clone(), vec![S - 0x34, S - 0x3c, S - 0x34, S - 0x44, S - 0x30]),
        // bc5e0, 1d3920 (`ebx` saved too, three arguments), then as above.
        ("bc820 machine", &post_fn, machine, regs(), one.clone(), vec![S - 0x34, S - 0x40, S - 0x3c, S - 0x34, S - 0x44, S - 0x30]),
        ("108cd0", &type_post_fn, dispatch(0x44), Regs { edi: handle(1), ..regs() }, vec![], vec![S - 0xc]),
        ("109050", &type_pose_fn, dispatch(0x6c), Regs { ebx: handle(1), ..regs() }, vec![1, 2, 3], vec![S - 0x20]),
        ("1090d0", &type_after_root_fn, dispatch(0x70), Regs { ebx: handle(1), ..regs() }, vec![4], vec![S - 0x18]),
    ];
    for (name, entry, writes, regs, stack, esps) in cases {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x3000, 0x3800);
        for (at, bytes) in &writes {
            g.put(*at, bytes);
        }
        for (i, a) in stack.iter().enumerate() {
            g.put_u32(STACK + 4 + 4 * i as u32, *a);
        }
        let run = testing::run(entry, g, Regs { esp: STACK, ..regs }, |c, _| Regs {
            eax: 0,
            ecx: c.ecx.unwrap_or_default(),
            ..Default::default()
        });
        run.result.as_ref().unwrap_or_else(|e| panic!("{name}: {e}"));
        let seen: Vec<u32> = run.calls.iter().map(|c| c.esp(STACK)).collect();
        assert_eq!(seen, esps, "{name}: the callees' ESP");
    }
}

/// A slot run as Rust makes its guest calls at retail's `ESP`: the slot's
/// entry is the dispatcher's `low` less the slot's arguments and return
/// address, and each callee is below the slot's own frame from there.
#[test]
fn each_rust_slots_guest_call_starts_at_retails_esp() {
    const S: u32 = STACK;
    // The vehicle's pose at level 2.
    let mut vehicle = base(&shape(0));
    put8(&mut vehicle, body(1) + 0xaa, 1);
    descriptor(&mut vehicle, 1, DESCS, &[0, 0, points::VEHICLE_POSE.base], POSE_SLOT_OFF, 0);
    // A machine's device pose at level 1, both channels live.
    let mut machine = base(&shape(0));
    put8(&mut machine, body(1) + 0xaa, 7);
    put(&mut machine, points::TAG_ENTRIES.base, TAGS);
    for index in 0..4 {
        put(&mut machine, TAGS + index * 16 + 8, DEFS + index * DEF);
        machine.push((DEFS + index * DEF, vec![0; DEF as usize]));
    }
    put(&mut machine, body(1), 0xe100_0001);
    put(&mut machine, DEFS + DEF + 0x38, 0xe100_0002);
    put(&mut machine, DEFS + 2 * DEF + 4, 0xe100_0003);
    put16(&mut machine, body(1) + 0x12a, 0x180);
    for off in [0x18c, 0x1ac] {
        put(&mut machine, body(1) + off, 0x1234_0007);
        put16(&mut machine, body(1) + off + 6, 5);
    }
    descriptor(&mut machine, 7, DESCS, &[0, points::DEVICE_POSE.base, 0], POSE_SLOT_OFF, 0);
    // The scenery's after-root at level 1, with a parent; the lookup finds
    // nothing, so `142a60` is not reached.
    let mut scenery = base(&shape(0));
    put8(&mut scenery, body(1) + 0xaa, 6);
    put(&mut scenery, body(1) + 0x138, handle(2));
    descriptor(&mut scenery, 6, DESCS, &[0, points::SCENERY_AFTER_ROOT.base], AFTER_ROOT_SLOT_OFF, 0);
    // The biped's unit after-root at level 1, with a parent; the lookup
    // finds nothing, so `142a60` is not reached.
    let mut biped = base(&shape(0));
    put8(&mut biped, body(1) + 0xaa, 0);
    put(&mut biped, body(1) + 0x28, handle(2));
    descriptor(&mut biped, 0, DESCS, &[0, points::UNIT_AFTER_ROOT.base, 0], AFTER_ROOT_SLOT_OFF, 0);
    let pose = Regs { ebx: handle(1), ..regs() };
    let cases: [(&str, &EntryFn, Writes, Vec<u32>, Vec<u32>); 4] = [
        // Slot entry S-20 (`c` saved, four arguments); `sub esp, c`, three arguments.
        ("109050 f0f50", &type_pose_fn, vehicle, vec![1, 2, 3], vec![S - 0x3c]),
        // Slot entry S-20; four saved registers, four arguments, per channel.
        ("109050 107000", &type_pose_fn, machine, vec![1, 2, 3], vec![S - 0x44, S - 0x44]),
        // Slot entry S-18 (`c` saved, two arguments); two saved registers, one argument.
        ("1090d0 10a390", &type_after_root_fn, scenery, vec![MATRIX], vec![S - 0x28]),
        // Slot entry S-18; two saved registers, one argument.
        ("1090d0 112dc0", &type_after_root_fn, biped, vec![MATRIX], vec![S - 0x28]),
    ];
    for (name, entry, writes, stack, esps) in cases {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x3000, 0x3800);
        for (at, bytes) in &writes {
            g.put(*at, bytes);
        }
        for (i, a) in stack.iter().enumerate() {
            g.put_u32(STACK + 4 + 4 * i as u32, *a);
        }
        let run = testing::run(entry, g, Regs { esp: STACK, ..pose }, |c, _| Regs {
            eax: 0,
            ecx: c.ecx.unwrap_or_default(),
            ..Default::default()
        });
        run.result.as_ref().unwrap_or_else(|e| panic!("{name}: {e}"));
        let seen: Vec<u32> = run.calls.iter().map(|c| c.esp(STACK)).collect();
        assert_eq!(seen, esps, "{name}: the callees' ESP");
    }
}
