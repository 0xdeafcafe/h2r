//! The follow, the spin, the attached move and the contact against their
//! lifted bodies over seeded worlds (`crate::lifted_diff`, which needs the
//! base XBE). The follow's guest callees are stubs; the spin, the contact
//! and the attached move it calls run as themselves on both sides (the
//! lifted bodies and the Rust kernels), so the cases check the follow's
//! calls of them too.

use super::*;
use crate::lifted_diff::{Case, Pointee, Rng, STACK, Stub, Writes, check_balanced, fill, put, putf};

/// The frame `0x10b850` keeps below its entry `ESP`.
const F: u32 = STACK - follow::FRAME;

const OBJS: u32 = 0x0060_0000;
const HEADERS: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const OTHER_BODY: u32 = 0x0060_1400;
const TAGS: u32 = 0x0060_2400;
const DEFINITION: u32 = 0x0060_2500;
const OTHER_DEFINITION: u32 = 0x0060_2600;
const TIME: u32 = 0x0060_2700;
const GRAVITY: u32 = 0x0060_2780;
const ZERO: u32 = 0x0060_27c0;
const BSP: u32 = 0x0060_2800;
const SURFACES: u32 = 0x0060_2900;
const MATRICES: u32 = 0x0060_3000;

/// Slot 3, salt `0xe203`; the object the hit names is slot 5.
const OBJECT: u32 = 0xe203_0003;
const OTHER: u32 = 0x1111_0005;
/// The definitions' tags: slots 2 and 6.
const TAG: u32 = 0x0005_0002;
const OTHER_TAG: u32 = 0x0007_0006;
/// The body's bytes the cases fill.
const BODY_BYTES: u32 = 0x170;
/// What `1201a0` answers the contact: below 0, inside, above 3 (clamped to
/// 1) and NaN.
const WEIGHTS: [u32; 6] = [0, 0x3fc0_0000, 0x40c0_0000, 0xc040_0000, 0x7fc0_0000, 0x4000_0000];

fn follow_fn(cx: Cx) -> EntryFuture {
    Box::pin(follow_entry(cx))
}

fn spin_fn(cx: Cx) -> EntryFuture {
    Box::pin(spin_entry(cx))
}

fn half(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn byte(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

/// A vector that reaches the branches: random, tiny, or zero.
fn vector(w: &mut Writes, at: u32, rng: &mut Rng) {
    let mode = rng.next() % 4;
    for k in 0..3 {
        let x = match mode {
            0 | 1 => rng.float(),
            2 => rng.float() * 0.0004,
            _ => 0.0,
        };
        putf(w, at + 4 * k, x);
    }
}

/// The object table, the tags and the game time both bodies read.
fn world(w: &mut Writes, rng: &mut Rng) {
    put(w, 0x004e_0300, OBJS);
    put(w, OBJS + 0x44, HEADERS);
    byte(w, HEADERS + 3 * 12 + 3, rng.pick(&[0, 1, 3, 6]) as u8);
    put(w, HEADERS + 3 * 12 + 8, BODY);
    byte(w, HEADERS + 5 * 12 + 3, rng.pick(&[0, 1, 3, 6, 7, 9]) as u8);
    put(w, HEADERS + 5 * 12 + 8, OTHER_BODY);
    put(w, OTHER_BODY, OTHER_TAG);
    put(w, 0x004e_3b44, TAGS);
    put(w, TAGS + 2 * 16 + 8, DEFINITION);
    put(w, TAGS + 6 * 16 + 8, OTHER_DEFINITION);
    put(w, DEFINITION + 0xbc, rng.pick(&[0, 4, 1, 5]));
    byte(w, DEFINITION + 2, rng.pick(&[0, 0x40]) as u8);
    byte(w, OTHER_DEFINITION + 2, rng.pick(&[0, 0x40]) as u8);
    put(w, 0x0051_0c54, TIME);
    half(w, TIME + 2, (rng.next() % 300) as u16);
    put(w, TIME + 4, rng.pick(&[1.0f32 / 30.0, 1.0 / 60.0, 0.5].map(f32::to_bits)));
}

/// The body both kernels start from.
fn body(w: &mut Writes, rng: &mut Rng) {
    fill(w, BODY, BODY_BYTES, rng);
    put(w, BODY, TAG);
    put(w, BODY + 4, rng.pick(&[0x100, 0x100, 0x2000_0100, 0x4100, 0, 0x2000_4100]));
    half(w, BODY + 0x112, rng.pick(&[0xffff, 1]) as u16);
    byte(w, BODY + 0xc1, rng.pick(&[0, 0, 1]) as u8);
    byte(w, BODY + 0x12c, rng.pick(&[0, 0x10, 0x20, 0x40, 0x30, 0x50]) as u8);
    byte(w, BODY + 0x13a, rng.pick(&[0, 3, 4, 0xfe, 0xff]) as u8);
    put(w, BODY + 0x14c, rng.pick(&[NONE, 7]));
    vector(w, BODY + 0x94, rng);
    // A unit axis and an angle's sine and cosine, or what the body holds.
    if rng.next() % 2 == 0 {
        putf(w, BODY + 0x158, 0.0);
        putf(w, BODY + 0x15c, 0.6);
        putf(w, BODY + 0x160, 0.8);
        putf(w, BODY + 0x164, 0.25);
        putf(w, BODY + 0x168, 0.968_245_8);
    }
}

/// One input to `0x10b850`: the world, the body, J's record and the
/// marker block in the frame as the callees leave them; and its stubs.
fn follow_case(rng: &mut Rng, f: u32) -> (Writes, Vec<Stub>) {
    let mut w = Writes::new();
    world(&mut w, rng);
    body(&mut w, rng);
    put(&mut w, 0x0051_e9c4, GRAVITY);
    put(&mut w, GRAVITY, rng.pick(&[0, 4.17f32.to_bits()]));
    put(&mut w, 0x0046_87a4, ZERO);
    fill(&mut w, ZERO, 12, rng);
    half(&mut w, 0x0046_86c4, rng.next() as u16);
    put(&mut w, 0x004e_0340, BSP);
    put(&mut w, BSP + 0x2c, SURFACES);
    for s in 0..4 {
        half(&mut w, SURFACES + 8 * s + 6, rng.pick(&[0, 1, 0xffff]) as u16);
    }

    // The parent none, so the attached move runs.
    put(&mut w, BODY + 0x14, rng.pick(&[NONE, NONE, 0]));
    // The contact's words: the weighed vector, the definitions' effect,
    // byte and sound.
    put(&mut w, 0x0046_87bc, ZERO + 0x10);
    put(&mut w, DEFINITION + 0x58, rng.pick(&[NONE, 7]));
    byte(&mut w, DEFINITION + 0x1a, rng.next() as u8);
    byte(&mut w, OTHER_DEFINITION + 0x1a, rng.next() as u8);
    put(&mut w, DEFINITION + 0x100, rng.pick(&[NONE, 9]));

    // The contact's and the attached move's frames below the follow's (the
    // marker block as `b8d30` leaves it), then the frame (the four saved
    // registers below it are not compared).
    fill(&mut w, f - 0x100, 0xe0, rng);
    w.push((f - 0x20, vec![0; 0x30]));
    fill(&mut w, f + 0x10, follow::FRAME - 0x10, rng);
    let record = f + follow::Frame::RECORD.offset;
    put(&mut w, record, rng.pick(&[0, 1, 1, 2, 3, 3, 4, 4]));
    match rng.next() % 3 {
        0 => {
            putf(&mut w, f + follow::Frame::NORMAL.offset, 0.0);
            putf(&mut w, f + follow::Frame::NORMAL.offset + 4, 0.0);
            putf(&mut w, f + follow::Frame::NORMAL.offset + 8, 1.0);
        }
        1 => {
            putf(&mut w, f + follow::Frame::NORMAL.offset, 0.6);
            putf(&mut w, f + follow::Frame::NORMAL.offset + 4, 0.0);
            putf(&mut w, f + follow::Frame::NORMAL.offset + 8, 0.8);
        }
        _ => {}
    }
    put(&mut w, f + follow::Frame::OBJECT.offset, rng.pick(&[OTHER, OBJECT]));
    put(&mut w, f + follow::Frame::SURFACE.offset, rng.next() % 4);
    byte(&mut w, f + follow::Frame::HIT_FLAGS.offset, rng.pick(&[0, 0x20, 0x21]) as u8);
    if rng.next() % 2 == 0 {
        // A slow approach, so the hit slides or rests.
        fill(&mut w, f + follow::Frame::OLD_VELOCITY.offset, 12, rng);
        putf(&mut w, f + follow::Frame::OLD_VELOCITY.offset + 8, -0.25);
    }

    let marker = Stub { ecx_low: true, ..Stub::new(follow::callee::MARKER, 3, 12, rng.pick(&[0, 1, 0x1_0000])) };
    let length = rng.pick(&[0, 1.0f32.to_bits(), 0.5f32.to_bits()]);
    let stubs = vec![
        Stub::new(follow::callee::SETTLE, 1, 4, rng.next()),
        // `109a00` stores the velocity through `ebx`, which it never sets.
        Stub { reads: &[(Pointee::Ebx, 12)], ..Stub::new(follow::callee::MOVE, 3, 12, rng.pick(&[0, 1, 0x100])) },
        Stub::new(follow::callee::QUERY, 6, 0x18, rng.pick(&[0, 1, 1, 1, 0x100])),
        Stub { xmm0: rng.pick(&WEIGHTS), ..Stub::new(contact::callee::WEIGH_VELOCITY, 0, 0, rng.next()) },
        Stub::new(contact::callee::PLAY_EFFECT, 8, 0x20, rng.next()),
        Stub::new(contact::callee::SURFACE_MATERIAL, 0, 0, rng.next()),
        Stub::new(contact::callee::START_SOUND, 1, 4, rng.next()),
        Stub::new(attached::callee::MAKE_MATRIX, 0, 0, rng.next()),
        Stub::new(follow::callee::SET_ANGULAR, 1, 4, 0),
        Stub::new(follow::callee::NODE_MATRICES, 1, 4, MATRICES),
        Stub::new(follow::callee::TO_LOCAL, 0, 0, 0),
        Stub::new(follow::callee::SURFACE_DIRECTION, 0, 0, rng.pick(&[0, 1, 0x100])),
        Stub { xmm0: length, ..Stub::new(follow::callee::NORMALIZE, 0, 0, rng.next()) },
        Stub::new(follow::callee::POINT_CLEAR, 4, 16, rng.pick(&[0, 1])),
        Stub::new(follow::callee::PLACE, 3, 12, 0),
        Stub::new(follow::callee::SET_VELOCITY, 1, 4, 0),
        Stub::new(follow::callee::PHYSICS, 2, 8, 0),
        Stub::new(follow::callee::WAKE, 2, 8, rng.next()),
        marker,
        Stub::new(follow::callee::MARKER_PLACE, 2, 8, 0),
    ];
    (w, stubs)
}

#[test]
fn the_follow_matches_the_lifted_body() {
    for seed in 0..600 {
        let mut rng = Rng::new(seed);
        let (writes, stubs) = follow_case(&mut rng, F);
        let case = Case {
            point: points::ITEM_FOLLOW.base,
            writes: &writes,
            regs: Regs { eax: 0x1357_9bdf, ecx: 0x1234_5678, edx: 0x9abc_def0, ebx: 0x0bad_f00d, ..Regs::default() },
            stack: &[OBJECT],
            stubs: &stubs,
            // The frame above the saved registers, and the body.
            watch: &[(F + 0x10, follow::FRAME - 0x10), (BODY, BODY_BYTES)],
        };
        // The update keeps the whole `eax` under its own byte.
        if !check_balanced(&format!("item follow, seed {seed}"), &case, &follow_fn, u32::MAX) {
            return;
        }
    }
}

#[test]
fn the_spin_matches_the_lifted_body() {
    for seed in 0..400 {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        world(&mut w, &mut rng);
        body(&mut w, &mut rng);
        w.push((STACK - spin::FRAME, vec![0; spin::FRAME as usize]));
        let case = Case {
            point: points::ITEM_SPIN.base,
            writes: &w,
            regs: Regs { eax: OBJECT, ecx: 0x1234_5678, edx: 0x9abc_def0, ..Regs::default() },
            stack: &[],
            stubs: &[],
            // The frame and the turn the body keeps.
            watch: &[(STACK - spin::FRAME, spin::FRAME), (BODY + 0x12c, 1), (BODY + 0x158, 0x14)],
        };
        // No caller reads its `eax`.
        if !check_balanced(&format!("item spin, seed {seed}"), &case, &spin_fn, 0) {
            return;
        }
    }
}

fn attached_fn(cx: Cx) -> EntryFuture {
    Box::pin(attached_move_entry(cx))
}

fn contact_fn(cx: Cx) -> EntryFuture {
    Box::pin(contact_entry(cx))
}

/// The axis, the point and the out vector `0x10d710` is handed.
const AXIS: u32 = 0x0060_2a00;
const POINT: u32 = 0x0060_2a20;
const OUT: u32 = 0x0060_2a40;

#[test]
fn the_attached_move_matches_the_lifted_body() {
    let f = STACK - attached::FRAME;
    for seed in 0..500 {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        world(&mut w, &mut rng);
        body(&mut w, &mut rng);
        put(&mut w, BODY + 0x14, rng.pick(&[NONE, NONE, NONE, 0]));
        byte(&mut w, BODY + 0x12c, rng.pick(&[0, 0, 0x10, 1]) as u8);
        // The marker block as `b8d30` leaves it, and the frame.
        fill(&mut w, f, attached::FRAME, &mut rng);
        let up = STACK - attached::FRAME + attached::Frame::MARKER_UP.offset;
        match rng.next() % 4 {
            // The axis opposite the marker's up: the square branch.
            0 => {
                for (k, v) in [0.6f32, 0.0, 0.8].into_iter().enumerate() {
                    putf(&mut w, up + 4 * k as u32, v);
                    putf(&mut w, AXIS + 4 * k as u32, -v);
                }
            }
            // Unit vectors that turn.
            1 => {
                for (k, (u, a)) in [(0.0f32, 0.6f32), (0.0, 0.0), (1.0, 0.8)].into_iter().enumerate() {
                    putf(&mut w, up + 4 * k as u32, u);
                    putf(&mut w, AXIS + 4 * k as u32, a);
                }
            }
            _ => fill(&mut w, AXIS, 12, &mut rng),
        }
        fill(&mut w, POINT, 12, &mut rng);
        w.push((OUT, vec![0; 12]));
        let point = rng.pick(&[POINT, POINT, 0]);
        let out = rng.pick(&[OUT, OUT, 0]);
        let stubs = [
            Stub { ecx_low: true, ..Stub::new(attached::callee::FIND_MARKER, 3, 12, rng.pick(&[0, 1, 1, 0x1_0000])) },
            Stub { xmm0: 1.0f32.to_bits(), ..Stub::new(attached::callee::NORMALIZE, 0, 0, rng.next()) },
            Stub::new(attached::callee::MAKE_MATRIX, 0, 0, rng.next()),
            Stub::new(attached::callee::MARKER_PLACE, 2, 8, rng.next()),
        ];
        let case = Case {
            point: points::ITEM_ATTACHED_MOVE.base,
            writes: &w,
            regs: Regs { eax: point, ecx: 0x1234_5678, edx: 0x9abc_def0, ebx: 0x0bad_f00d, edi: AXIS, ..Regs::default() },
            stack: &[OBJECT, out],
            stubs: &stubs,
            // The frame above the three saved registers, the out slot and
            // vector, and the body.
            watch: &[(f + 0xc, attached::FRAME - 0xc), (STACK + 4, 8), (OUT, 12), (BODY, BODY_BYTES)],
        };
        if !check_balanced(&format!("item attached move, seed {seed}"), &case, &attached_fn, u32::MAX) {
            return;
        }
    }
}

/// The velocity, J's record and the next position `0x10c880` is handed.
const VELOCITY: u32 = 0x0060_2b00;
const RECORD: u32 = 0x0060_2c00;
const NEXT: u32 = 0x0060_2d00;

#[test]
fn the_contact_matches_the_lifted_body() {
    let f = STACK - contact::FRAME;
    for seed in 0..500 {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        world(&mut w, &mut rng);
        body(&mut w, &mut rng);
        put(&mut w, 0x0046_87bc, ZERO + 0x10);
        put(&mut w, 0x0046_87a4, ZERO);
        fill(&mut w, ZERO, 12, &mut rng);
        put(&mut w, DEFINITION + 0x58, rng.pick(&[NONE, 7]));
        byte(&mut w, DEFINITION + 0x1a, rng.next() as u8);
        byte(&mut w, OTHER_DEFINITION + 0x1a, rng.next() as u8);
        put(&mut w, DEFINITION + 0x100, rng.pick(&[NONE, 9, 9]));
        fill(&mut w, VELOCITY, 12, &mut rng);
        fill(&mut w, NEXT, 12, &mut rng);
        fill(&mut w, RECORD, 0x50, &mut rng);
        put(&mut w, RECORD, rng.pick(&[0, 1, 3, 4, 4]));
        put(&mut w, RECORD + 0x40, rng.pick(&[OTHER, OBJECT]));
        half(&mut w, RECORD + 0x24, rng.next() as u16);
        fill(&mut w, f, contact::FRAME, &mut rng);
        let stubs = [
            Stub { xmm0: rng.pick(&WEIGHTS), ..Stub::new(contact::callee::WEIGH_VELOCITY, 0, 0, rng.next()) },
            Stub::new(contact::callee::PLAY_EFFECT, 8, 0x20, rng.next()),
            Stub::new(contact::callee::SURFACE_MATERIAL, 0, 0, rng.next()),
            Stub::new(contact::callee::START_SOUND, 1, 4, rng.next()),
        ];
        let case = Case {
            point: points::ITEM_CONTACT.base,
            writes: &w,
            regs: Regs { eax: 0x1357_9bdf, ecx: VELOCITY, edx: 0x9abc_def0, ebx: 0x0bad_f00d, esi: RECORD, ..Regs::default() },
            stack: &[OBJECT, NEXT],
            stubs: &stubs,
            // The frame above the three saved registers.
            watch: &[(f + 0xc, contact::FRAME - 0xc), (BODY, BODY_BYTES)],
        };
        if !check_balanced(&format!("item contact, seed {seed}"), &case, &contact_fn, u32::MAX) {
            return;
        }
    }
}

fn update_fn(cx: Cx) -> EntryFuture {
    Box::pin(update_entry(cx))
}

/// The network mode's record `GAME_GLOBALS` points at.
const GLOBALS: u32 = 0x0060_2e00;

/// The update `10b4d0` over the follow's world, with the update's own
/// callees stubbed: the fall or the holder's attached move, the spin, the
/// wake, the timer's delete with its effect, the definition call and the
/// follow. The follow, the spin and the attached move run as themselves on
/// both sides, at the frames `10b4d0`'s calls give them; the typed side
/// reads the image's RAM besides the case's writes
/// ([`crate::lifted_diff::check_image`]), for the constants the update
/// reads (`4687bc`, `45dc84`, the damage record's initial words).
#[test]
fn the_update_matches_the_lifted_body() {
    for seed in 0..400 {
        let mut rng = Rng::new(seed);
        let (mut w, mut stubs) = follow_case(&mut rng, STACK - CALL_ESP - follow::FRAME);
        // The slot's header in full: the record reads its flags, cluster
        // and body size.
        byte(&mut w, HEADERS + 3 * 12 + 2, 1);
        half(&mut w, HEADERS + 3 * 12 + 4, 0);
        half(&mut w, HEADERS + 3 * 12 + 6, BODY_BYTES as u16);
        put(&mut w, points::GAME_GLOBALS.base, GLOBALS);
        byte(&mut w, GLOBALS + 0xc, rng.pick(&[0, 4]) as u8);
        // The update's own fields: the special word against the image's,
        // the ground mode, the timer, the holder and node, the follow.
        let special = rng.next() as u16;
        half(&mut w, 0x0046_86c4, special);
        half(&mut w, BODY + 0x130, rng.pick(&[u32::from(special), u32::from(special ^ 1)]) as u16);
        byte(&mut w, BODY + 0x136, rng.pick(&[0, 8]) as u8);
        half(&mut w, BODY + 0x12e, rng.pick(&[0, 0, 1, 2, 0xffff]) as u16);
        put(&mut w, BODY + 0x13c, rng.pick(&[NONE, OTHER]));
        byte(&mut w, BODY + 0x13b, (rng.next() % 4) as u8);
        put(&mut w, BODY + 0xc8, rng.pick(&[NONE, OBJECT]));
        // Not attached: the delete's origin walks no parent chain.
        put(&mut w, BODY + 0x14, NONE);
        put(&mut w, DEFINITION + 0x104, rng.pick(&[0, 1, NONE]));
        put(&mut w, DEFINITION + 0x110, rng.pick(&[NONE, 7]));
        put(&mut w, DEFINITION + 0x128, rng.pick(&[NONE, 9]));
        // Include the return slot below the frame in the seeded stack.
        fill(&mut w, STACK - CALL_ESP, CALL_ESP, &mut rng);
        stubs.extend([
            Stub { eax_low: true, ..Stub::new(GROUND_TEST, 0, 0, rng.pick(&[0, 1, 0x100])) },
            Stub::new(points::OBJECT_GET_TYPED.base, 1, 4, rng.pick(&[0, OTHER])),
            Stub::new(TRANSFORM, 1, 4, rng.next()),
            Stub::new(FALL, 2, 8, rng.next()),
            Stub::new(points::OBJECT_WAKE_FOR_POST.base, 0, 0, rng.next()),
            Stub::new(BEFORE_DELETE, 0, 0, rng.next()),
            Stub::new(LOCATION_CALL, 0, 0, rng.next()),
            Stub::new(EFFECT_NEW, 2, 8, rng.next()),
            Stub::new(DELETE_EFFECT, 4, 16, rng.next()),
            Stub::new(points::OBJECT_DELETE.base, 1, 4, rng.next()),
            Stub::new(DEFINITION_CALL, 1, 4, rng.next()),
        ]);
        let case = Case {
            point: points::ITEM_UPDATE.base,
            writes: &w,
            regs: Regs { eax: 0x1357_9bdf, ecx: 0x1234_5678, edx: 0x9abc_def0, ebx: 0x0bad_f00d, ..Regs::default() },
            stack: &[OBJECT],
            stubs: &stubs,
            watch: &[(BODY, BODY_BYTES)],
        };
        if !crate::lifted_diff::check_image(&format!("item update, seed {seed}"), &case, &update_fn, u32::MAX) {
            return;
        }
    }
}
