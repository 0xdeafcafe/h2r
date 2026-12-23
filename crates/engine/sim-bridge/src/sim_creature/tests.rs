//! The creature leaves against the lifted `119380`, `1197b0`, `119bc0`,
//! `119500`, `1195c0` (with `119650`) and `11a140`, on one memory and one
//! set of stub callees (`crate::lifted_diff`). `d6660` runs on both sides
//! (lifted, and Rust's `damage_record`).

use super::*;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check, check_masked, fill, put, putf};
use guest_layout::entry::Regs;
use sim_objects::creature::leaves::NO_STATE;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const PARENT_BODY: u32 = 0x0060_1800;
const TAGS: u32 = 0x0060_2000;
const DEFINITION: u32 = 0x0060_2800;
const BLOCK: u32 = 0x0060_3000;
const ZERO: u32 = 0x0060_3100;
const TICK: u32 = 0x0060_3200;
const OBJECT: u32 = 0xe200_0001;
const PARENT: u32 = 0xe300_0002;
/// The animation block, at the manager word `+12a` from the body.
const MANAGER: u16 = 0x200;
const ANIM: u32 = BODY + MANAGER as u32;
/// `.rdata` the leaves read.
const MOVING_AT: u32 = 0x0045_dbd8;
const RATE_FLOOR: u32 = 0x0044_54e4;
const ZERO_VECTOR: u32 = 0x0046_87a4;
const TICK_AT: u32 = 0x0051_0c54;
const TURN_SCALE: u32 = 0x0045_dc0c;
const FACING_LIMIT: u32 = 0x0045_dc78;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// The objects array (the creature and its parent), the tag table and
/// the creature's definition, and the frame under the entry filled the
/// same on both sides.
fn world(parent: u32) -> Writes {
    let mut w = vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + 0x44, le(DATA_PTR)),
        (DATA_PTR + 12 + 8, le(BODY)),
        (DATA_PTR + 2 * 12 + 8, le(PARENT_BODY)),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (TAGS + 7 * 16 + 8, le(DEFINITION)),
        (BODY, le(0x1234_0007)),
        (BODY + 0x14, le(parent)),
        (BODY + 0x12a, MANAGER.to_le_bytes().to_vec()),
        (STACK - 0x100, vec![0xa5; 0x100]),
    ];
    // An index none reads the header at `0xffff`.
    w.push((DATA_PTR + 0xffff * 12 + 8, le(PARENT_BODY)));
    w
}

#[test]
fn settle_matches_the_lifted_one() {
    for (name, held, flags) in [
        ("held", 4u8, 0x30u8),
        ("bit 5", 0, 0x20),
        ("bit 4", 0, 0x10),
        ("neither", 0, 0xcf),
        ("held, neither", 0xff, 0),
    ] {
        let mut w = world(u32::MAX);
        w.push((BODY + 0x10a, vec![held]));
        w.push((BODY + 0x12c, vec![flags, 0x5a]));
        let case = Case {
            point: points::CREATURE_SETTLE.base,
            writes: &w,
            regs: Regs { eax: OBJECT, ..Default::default() },
            stack: &[],
            stubs: &[],
            watch: &[],
        };
        let entry = |cx: Cx| -> EntryFuture { Box::pin(settle_entry(cx)) };
        if !check(name, &case, &entry) {
            return;
        }
    }
}

#[test]
fn query_matches_the_lifted_one() {
    for seed in 0..64u32 {
        let mut r = Rng::new(seed);
        let parent = r.pick(&[u32::MAX, u32::MAX, PARENT]);
        let mut w = world(parent);
        w.push((BLOCK, vec![0x11; 0xc]));
        w.push((BLOCK + 8, vec![r.pick(&[0, 1, 1, 1]) as u8]));
        w.push((BODY + 0x12c, vec![r.pick(&[0x20, 0x20, 0, 0xff]) as u8]));
        w.push((BODY + 0x17c, vec![r.pick(&[1, 3, 0, 2]) as u8]));
        putf(&mut w, BODY + 0x90, r.float());
        put(&mut w, MOVING_AT, r.pick(&[0, 0x3f00_0000]));
        let action = r.pick(&[0, 1, 2, 3, 4, 5, 6, 0xffff_ffff]);
        let case = Case {
            point: points::CREATURE_QUERY.base,
            writes: &w,
            regs: Regs { eax: OBJECT, edx: BLOCK, ..Default::default() },
            stack: &[action],
            stubs: &[],
            watch: &[(BLOCK, 0xc)],
        };
        let entry = |cx: Cx| -> EntryFuture { Box::pin(query_entry(cx)) };
        if !check(&format!("query seed {seed}"), &case, &entry) {
            return;
        }
    }
}

#[test]
fn query_after_matches_the_lifted_one() {
    for seed in 0..128u32 {
        let mut r = Rng::new(seed);
        let mut w = world(u32::MAX);
        let states = [NO_STATE, 0x0400_000c, 0x0a00_0017, 0x0123_4567];
        let (old_first, old_state) = (r.pick(&states), r.pick(&states));
        put(&mut w, ANIM, r.pick(&[0, 0, u32::MAX]));
        w.push((ANIM + 6, (r.pick(&[0, 0, 0xffff]) as u16).to_le_bytes().to_vec()));
        put(&mut w, ANIM + 0x70, old_first);
        put(&mut w, ANIM + 0x7c, old_state);
        let first = if r.next() % 2 == 0 { old_first } else { r.pick(&states) };
        let state = if r.next() % 2 == 0 { old_state } else { r.pick(&states) };
        put(&mut w, BLOCK, first);
        put(&mut w, BLOCK + 4, state);
        w.push((BLOCK + 8, vec![0, 0, 0, r.pick(&[0, 0, 0, 1]) as u8]));
        put(&mut w, RATE_FLOOR, r.pick(&[0x3e80_0000, 0, 0xbf80_0000]));
        put(&mut w, MOVING_AT, r.pick(&[0, 0xbf00_0000]));
        let stubs = [
            Stub::new(0x001c_d070, 5, 20, r.pick(&[0x1111_1100, 0x1111_1101, 0x2222_22ff])),
            Stub::new(0x000b_a350, 1, 4, 0x3333_3333),
            Stub::new(0x001c_cba0, 0, 0, 0x4444_4444),
        ];
        let case = Case {
            point: points::CREATURE_QUERY_AFTER.base,
            writes: &w,
            regs: Regs { eax: 0x5555_5555, edx: OBJECT, ebx: BLOCK, esi: 0x66, edi: 0x77, ..Default::default() },
            stack: &[],
            stubs: &stubs,
            watch: &[(BLOCK, 0xc)],
        };
        let entry = |cx: Cx| -> EntryFuture { Box::pin(query_after_entry(cx)) };
        if !check(&format!("query after seed {seed}"), &case, &entry) {
            return;
        }
    }
}

#[test]
fn attachments_match_the_lifted_one() {
    const OUT: u32 = 0x0060_3400;
    for seed in 0..128u32 {
        let mut r = Rng::new(seed);
        let mut w = world(u32::MAX);
        w.push((OUT, vec![0x77; 0xc]));
        put(&mut w, ANIM, r.pick(&[0, 0, 0, u32::MAX]));
        w.push((ANIM + 6, (r.pick(&[0, 0, 0, 0xffff]) as u16).to_le_bytes().to_vec()));
        w.push((ANIM + 0x11, vec![r.pick(&[2, 2, 3, 0xa, 0]) as u8, r.pick(&[1, 1, 0]) as u8]));
        w.push((ANIM + 0x6c, vec![r.next() as u8]));
        put(&mut w, ANIM + 0x70, r.next());
        put(&mut w, ANIM + 0x7c, r.pick(&[0x0c00_0043, 0x0c00_0043, 0x0400_000c]));
        for (at, v) in [(0x10e, 0x20), (0x110, r.pick(&[0x40, 0xffe0, 0x7fff])), (0x112, 0xfff0)] {
            w.push((BODY + at, (v as u16).to_le_bytes().to_vec()));
        }
        w.push((BODY + 0x10a, vec![r.pick(&[0, 0, 0, 4]) as u8]));
        w.push((BODY + 0x12c, vec![r.pick(&[2, 2, 6, 0, 0xff]) as u8, 0x5a]));
        put(&mut w, BODY + 0x134, r.pick(&[u32::MAX, 7]));
        put(&mut w, BODY + 0x13c, r.next());
        put(&mut w, BODY + 0x140, r.next());
        w.push((BODY + 0x144, vec![r.pick(&[1, 3, 0, 4, 6]) as u8, 0x5a]));
        let stubs = [Stub::new(0x001c_b710, 5, 20, 0x1111_1111), Stub::new(0x0021_16c0, 2, 8, 0x2222_2222)];
        let case = Case {
            point: points::CREATURE_ATTACHMENTS.base,
            writes: &w,
            regs: Regs { eax: 0x3333_3333, ecx: 0x4444, ..Default::default() },
            stack: &[OBJECT, OUT],
            stubs: &stubs,
            watch: &[(OUT, 0xc), (BODY + 0x12c, 2), (ANIM + 0x6c, 1), (STACK + 8, 4)],
        };
        let entry = |cx: Cx| -> EntryFuture { Box::pin(attachments_entry(cx)) };
        // Above `al` retail leaves what its last read left.
        if !check_masked(&format!("attachments seed {seed}"), &case, &entry, 0xff) {
            return;
        }
    }
}

#[test]
fn countdown_end_matches_the_lifted_one() {
    for (name, link, alt, parent_f0) in [
        ("the link", 0x0005_0005, u32::MAX, 1.0f32),
        ("the alternative", 0x0005_0005, 0x0006_0006, 1.0),
        ("the alternative, the parent still", 0x0005_0005, 0x0006_0006, 0.0),
        ("no link", u32::MAX, u32::MAX, 1.0),
        ("only the alternative", u32::MAX, 0x0006_0006, 1.0),
    ] {
        let mut w = world(PARENT);
        let mut r = Rng::new(7);
        fill(&mut w, BODY + 0x30, 0xc, &mut r);
        put(&mut w, DEFINITION + 0x16c, link);
        put(&mut w, DEFINITION + 0x174, alt);
        putf(&mut w, PARENT_BODY + 0xf0, parent_f0);
        put(&mut w, MOVING_AT, 0);
        w.push((sim_effects::damage::INIT_WORD_7C, vec![0x34, 0x12]));
        w.push((sim_effects::damage::INIT_WORD_22, vec![0x78, 0x56]));
        put(&mut w, sim_effects::damage::INIT_ONE, 0x3f80_0000);
        let stubs = [
            Stub::new(DAMAGE_FILL, 2, 8, 0x1111_1111),
            Stub { check_live_in: true, ..Stub::new(CHILD_APPLY, 6, 24, 0x2222_2222) },
        ];
        let case = Case {
            point: points::CREATURE_COUNTDOWN_END.base,
            writes: &w,
            regs: Regs { ebx: OBJECT, ..Default::default() },
            stack: &[],
            stubs: &stubs,
            watch: &[(STACK - 0x88, 0x88)],
        };
        let entry = |cx: Cx| -> EntryFuture { Box::pin(countdown_end_entry(cx)) };
        // No caller reads its `eax`.
        if !check_masked(name, &case, &entry, 0) {
            return;
        }
    }
}

#[test]
fn unparented_matches_the_lifted_one() {
    let p = STACK - 0x7c;
    for seed in 0..160u32 {
        let mut r = Rng::new(seed);
        let parent = r.pick(&[u32::MAX, PARENT]);
        let mut w = world(parent);
        fill(&mut w, BODY + 0x60, 0x120, &mut r);
        put(&mut w, BODY, 0x1234_0007);
        put(&mut w, BODY + 0x14, parent);
        w.push((BODY + 0x18, vec![r.pick(&[0, 1, 2, 0xff]) as u8]));
        w.push((BODY + 0x146, vec![r.pick(&[1, 0, 2]) as u8]));
        put(&mut w, DEFINITION + 0xd4, r.pick(&[0, 0, 0, 0x10, 0xef]));
        let rate = |r: &mut Rng| r.pick(&[0, 0, 0x3f00_0000, 0x8000_0000, 0x4000_0000]);
        put(&mut w, DEFINITION + 0xc4, rate(&mut r));
        put(&mut w, DEFINITION + 0xc8, rate(&mut r));
        putf(&mut w, DEFINITION + 0xcc, r.float());
        // The parent's node matrices.
        w.push((PARENT_BODY + 0x116, 0x40u16.to_le_bytes().to_vec()));
        fill(&mut w, PARENT_BODY + 0x40 - 0x34, 0x34 * 4 + 0x30, &mut r);
        put(&mut w, ZERO_VECTOR, ZERO);
        fill(&mut w, ZERO, 0xc, &mut r);
        put(&mut w, TICK_AT, TICK);
        put(&mut w, TICK + 4, r.pick(&[0x3d08_8889, 0x3f80_0000]));
        putf(&mut w, TURN_SCALE, r.float());
        put(&mut w, FACING_LIMIT, r.pick(&[0x4120_0000, 0xc120_0000, 0x3f00_0000]));
        let stubs = [
            Stub::new(AI_FRAME, 4, 16, 0x1111_1111),
            Stub { effect: Some((p + 0x34, r.next())), second: Some((p + 0x38, r.next())), ..Stub::new(NODE_POSITION, 0, 0, 0x2222_2222) },
            Stub::new(TURN, 3, 12, 0x3333_3333),
            Stub::new(ORIENT, 1, 4, 0x4444_4444),
            Stub { xmm0: r.pick(&[0, 0x3f80_0000, 0x4120_0000]), ..Stub::new(ANGLE, 0, 0, 0x5555_5555) },
            Stub { effect: Some((p + 0x1c, r.next())), ..Stub::new(TYPE_VECTORS, 2, 8, 0x6666_6666) },
            Stub::new(points::OBJECT_WAKE_FOR_POST.base, 0, 0, 0x7777_7777),
        ];
        let case = Case {
            point: points::CREATURE_UNPARENTED.base,
            writes: &w,
            regs: Regs { eax: 0x8888_8888, ecx: 0x99, ..Default::default() },
            stack: &[OBJECT],
            stubs: &stubs,
            watch: &[(BODY + 0x70, 0x18), (BODY + 0x16c, 0xc), (p + 0x1c, 0x24), (p + 0x58, 0xc)],
        };
        let entry = |cx: Cx| -> EntryFuture { Box::pin(unparented_entry(cx)) };
        if !check(&format!("unparented seed {seed}"), &case, &entry) {
            return;
        }
    }
}
