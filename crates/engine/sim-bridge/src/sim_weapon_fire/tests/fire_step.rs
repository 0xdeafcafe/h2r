//! `102fb0` and `ba7f0` against the lifted bodies, over seeded random
//! worlds. Their guest callees (the notices, the effect starts, the marker
//! transforms `b8d30`, the fade curve `17ca10`) are stubs; the `floor` and
//! `_ftol2` of the block's fraction run as the lifted runtime has them.
//! The frame is `S = STACK - 0x1c70`; the marker records the stub leaves are
//! seeded at `S + 0x70`.

use super::*;
use crate::lifted_diff::STACK;
use sim_objects::damage::guest::{MODE_RECORD, ONE};
use sim_objects::weapon_fire::callee;
use sim_objects::weapon_fire::detach::global::{DRAW_SCALE, RNG};
use sim_objects::weapon_fire::overheat::callee::{EFFECT_FLAG, EFFECT_SEND, EFFECT_START};
use sim_objects::weapon_fire::step::callee::*;
use sim_objects::weapon_fire::step::global::*;
use sim_objects::weapon_fire::step::*;

const REC: u32 = 0x0063_0000;
const PATTERN: u32 = 0x0063_1000;
const MAGS: u32 = 0x0063_2000;
const PLAYER_ROOT: u32 = 0x0063_3000;
const MODE_REC: u32 = 0x0063_3100;
const CLOCK_REC: u32 = 0x0063_3200;
const RNG_CELL: u32 = 0x0063_3300;
const PLAYER_ARR: u32 = 0x0063_4000;
/// The slot-2 body, which the typed lookup stub answers.
const BODY2: u32 = 0x0060_1800;
const S: u32 = STACK - FRAME;

fn step_fn(cx: Cx) -> EntryFuture {
    Box::pin(trigger_step(cx))
}

fn overheat_fn(cx: Cx) -> EntryFuture {
    Box::pin(overheat_effect(cx))
}

fn fl(v: f32) -> u32 {
    v.to_bits()
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.next() as usize % of.len()]
    }
}

const LOOKUP_BOTH: &[Answer] = &[Answer { eax: BODY2, effect: None }];
const LOOKUP_NONE: &[Answer] = &[Answer { eax: 0, effect: None }];

#[test]
fn step_matches() {
    let mut r = Lcg(0x0010_2fb0);
    for case_no in 0..4000 {
        let mut w = world([0, r.pick(&[0u8, 1, 3]), r.pick(&[0u8, 1, 3])]);
        put(&mut w, ONE, fl(1.0));
        put(&mut w, DRAW_SCALE, 0x3780_0000);
        put(&mut w, RNG, RNG_CELL);
        put(&mut w, RNG_CELL, r.next().wrapping_mul(0x9e37_79b9));
        put(&mut w, MODE_RECORD, MODE_REC);
        put(&mut w, MODE_REC + 8, r.pick(&[2u32, 0]));
        put(&mut w, CLOCK, CLOCK_REC);
        put(&mut w, CLOCK_REC + 8, r.next());
        put(&mut w, PLAYERS, PLAYER_ROOT);
        put(&mut w, PLAYER_ROOT + 0x44, PLAYER_ARR);
        for p in 0..4u32 {
            put16(&mut w, PLAYER_ARR + 0x21c * p + 0x28, r.pick(&[0xffffu16, 3]));
        }
        for slot in 2..=3u32 {
            put(&mut w, body(slot) + 0x13c, r.pick(&[NONE, 1, 2]));
        }
        // The weapon.
        let b = body(1);
        let d = def(1);
        put8(&mut w, b + 0x12c, r.pick(&[0u8, 1, 8, 9]));
        put(&mut w, b + 0x154, r.pick(&[NONE, PARENT, GRAND]));
        put(&mut w, b + 0x180, fl(r.pick(&[0.0f32, 0.3, 0.9, 2.0])));
        put(&mut w, b + 0x184, fl(r.pick(&[0.5f32, 1.0, 2.0])));
        put8(&mut w, b + 0x16c, r.pick(&[0u8, 2, 4]));
        put(&mut w, b + 0x248, 0);
        put(&mut w, d + 0x12c, r.next() & (0x800 | 0x80000 | 0x400_0000));
        put(&mut w, d + 0x154, fl(r.pick(&[0.0f32, 0.5, 2.0])));
        put(&mut w, d + 0x158, fl(r.pick(&[0.2f32, 1.5])));
        put(&mut w, d + 0x15c, fl(r.pick(&[0.0f32, 0.5, 1.0])));
        put(&mut w, d + 0x25c, fl(r.pick(&[0.0f32, 0.25, 0.5, 1.0])));
        put(&mut w, d + 0x260, fl(r.pick(&[0.5f32, 2.0])));
        put(&mut w, d + 0x27c, r.next());
        put(&mut w, d + 0x280, r.next());
        put16(&mut w, d + 0x292, r.pick(&[3u16, 0]));
        put(&mut w, d + 0x2c4, MAGS);
        put(&mut w, d + 0x2d4, REC);
        for m in 0..2u32 {
            put8(&mut w, MAGS + 0x5c * m, r.pick(&[0u8, 2]));
            put16(&mut w, b + 0x224 + (m << 4) + 8, r.pick(&[0u16, 1, 2, 5, 8, 0xffff]));
        }
        for i in 0..2u32 {
            let rec = REC + 0xec * i;
            let count = r.pick(&[0u32, 1, 2, 3]);
            put(&mut w, rec, r.next() & 0x1016);
            put16(&mut w, rec + 0x28, r.pick(&[0xffffu16, 0, 1]));
            put16(&mut w, rec + 0x2a, r.pick(&[0u16, 1, 3, 5]));
            put16(&mut w, rec + 0x2c, r.pick(&[0u16, 1, 4]));
            put16(&mut w, rec + 0x36, r.next() as u16);
            for off in [0x9cu32, 0xa0] {
                put(&mut w, rec + off, fl(r.pick(&[0.0f32, 0.5])));
            }
            put(&mut w, rec + 0xa4, fl(r.pick(&[0.1f32, 0.6, 1.2])));
            put(&mut w, rec + 0xa8, r.next());
            put(&mut w, rec + 0xb0, fl(r.pick(&[0.0f32, 2.0])));
            put(&mut w, rec + 0xb4, fl(r.pick(&[1.0f32, 3.0])));
            put16(&mut w, rec + 0xc0, r.next() as u16);
            put(&mut w, rec + 0xe4, count);
            put(&mut w, rec + 0xe8, PATTERN);
            let block = b + 0x1a4 + 0x34 * i;
            put8(&mut w, block, r.next() as u8);
            put8(&mut w, block + 4, r.pick(&[0u8, 4, 0x40]));
            put16(&mut w, block + 6, r.next() as u16);
            put16(&mut w, block + 8, (r.next() & ((1u32 << count) - 1)) as u16);
            put16(&mut w, block + 0xa, (r.next() % count.max(1)) as u16);
            put16(&mut w, block + 0xc, r.pick(&[0u16, 1, 2, 0xffff]));
            for off in [0x10u32, 0x14, 0x18, 0x20] {
                put(&mut w, block + off, fl(r.pick(&[0.0f32, 0.5, 1.0])));
            }
            put(&mut w, block + 0x24, fl(r.pick(&[0.0f32, 0.5, 1.0, 2.5, 3.0])));
            put16(&mut w, block + 0x2c, r.next() as u16);
            put8(&mut w, block + 0x2e, r.pick(&[0u8, 1, 2, 5, 255]));
            put(&mut w, block + 0x30, r.next());
        }
        for e in 0..3u32 {
            let at = PATTERN + 0x34 * e;
            put16(&mut w, at, r.pick(&[0u16, 1, 2, 5]));
            put16(&mut w, at + 2, r.pick(&[0u16, 1, 2, 5]));
            for off in [8u32, 0x10, 0x18, 0x20, 0x28, 0x30] {
                put(&mut w, at + off, r.pick(&[NONE, 0x4000_0000 + off + e, 0x2000_0000]));
            }
        }
        // The frame: the marker records and the words the typed side writes.
        for off in (0x40..0x70u32).step_by(4) {
            put(&mut w, S + off, 0);
        }
        for k in 0..3u32 {
            let at = S + 0x70 + 0x70 * k;
            put16(&mut w, at, r.pick(&[0x1234u16, 0xfff0]));
            for i in 0..3u32 {
                put(&mut w, at + 0x3c + 4 * i, r.next());
                put(&mut w, at + 0x60 + 4 * i, r.next());
            }
        }
        let barrel = r.pick(&[0u32, 1, 0x7_0001, 0x7_0000]);
        let lookup = if r.next() % 4 == 0 { LOOKUP_NONE } else { LOOKUP_BOTH };
        let stubs = [
            Stub::new(callee::MARK_CHANGED, 0, 0, 0),
            Stub::new(MODE_GATE, 0, 0, r.pick(&[0u32, 1])),
            Stub { xmm0: fl(r.pick(&[0.0f32, 1.0])), ..Stub::new(IMPORT_FRACTION, 0, 0, 0) },
            Stub::new(SLOT_INSTALL, 2, 8, 0),
            Stub::new(MARK, 0, 0, 0),
            Stub::new(FEEDBACK, 1, 4, 0),
            Stub::new(OWNER, 0, 0, r.pick(&[NONE, PARENT, GRAND])),
            Stub::new(OWNER_NOTICE, 0, 0, 0),
            Stub::new(HOLDER_NOTICE, 2, 8, 0),
            Stub::new(HEAT_CUE, 0, 0, 0),
            Stub::new(SET_STATE, 3, 12, 0),
            Stub::new(HOLDER_CUE, 1, 4, 0),
            Stub::new(HOLDER_UNIT, 0, 0, r.pick(&[NONE, GRAND])),
            Stub::new(UNIT_EFFECT, 1, 4, 0),
            Stub { script: lookup, ..Stub::new(callee::GET_TYPED, 1, 4, 0) },
            Stub { xmm0: fl(r.pick(&[0.0f32, 0.5, 1.0])), ..Stub::new(FADE_CURVE, 0, 0, 0) },
            Stub::new(PLAYER_LOOK, 2, 8, 0),
            Stub::new(TRIGGER_NOTICE, 1, 4, 0),
            Stub::new(DESTROY, 0, 0, 0),
            Stub::new(BARREL_EFFECT, 0, 0, r.pick(&[0x55u32, NONE])),
            Stub::new(HOLDER_EFFECT, 0, 0, r.pick(&[0x66u32, NONE])),
            Stub::new(MARKERS, 3, 12, r.pick(&[0u32, 1, 2, 3, 0xffff_ffff])),
            Stub::new(MARKER_EFFECT, 9, 0x24, 0),
            Stub::new(EFFECT_INSTANCE, 3, 12, r.pick(&[NONE, 0x77])),
        ];
        // The frame's watched locals start as zeros on both sides: the typed
        // side's memory is empty, the lifted side's is the image's RAM, which
        // holds whatever the stack held there.
        w.push((S + 0x40, vec![0; 0x30]));
        let case = Case {
            point: points::WEAPON_TRIGGER_STEP.base,
            writes: &w,
            regs: regs(JUNK),
            stack: &[WEAPON, barrel],
            stubs: &stubs,
            watch: &[(b + 0x160, 0x100), (RNG_CELL, 4), (S + 0x40, 0x30)],
        };
        let name = format!("102fb0 case {case_no} barrel {barrel:#x}");
        if !check_masked(&name, &case, &step_fn, 0) {
            return;
        }
    }
}

#[test]
fn overheat_matches() {
    let mut r = Lcg(0x000b_a7f0);
    for case_no in 0..600 {
        let mut w = world([0; 3]);
        let b = body(1);
        let list = r.pick(&[0x300u16, 0xffe0]);
        put(&mut w, def(1) + 0x38, r.pick(&[NONE, 0x77, 0x1234_5678]));
        put16(&mut w, b + 0x118, r.pick(&[0u16, 5, 9, 10, 25, 40, 100, 160]));
        put16(&mut w, b + 0x11a, list);
        put8(&mut w, b + 0xb1, r.pick(&[0x80u8, 0x7f, 3]));
        let at = b.wrapping_add(i32::from(list as i16) as u32);
        for i in 0..4u32 {
            put(&mut w, at + 4 * i, r.next().wrapping_mul(0x9e37_79b9));
        }
        for off in (0..0x10u32).step_by(4) {
            put(&mut w, STACK - 0x10 + off, 0);
        }
        let stubs = [
            Stub::new(EFFECT_START, 10, 0x28, 0),
            Stub::new(EFFECT_FLAG, 0, 0, 0),
            Stub::new(EFFECT_SEND, 1, 4, r.pick(&[0u32, 0x99, NONE])),
        ];
        let args = [WEAPON, r.next(), r.pick(&[NONE, 0, 2]), r.next()];
        let case = Case {
            point: points::WEAPON_OVERHEAT_EFFECT.base,
            writes: &w,
            regs: regs(JUNK),
            stack: &args,
            stubs: &stubs,
            watch: &[(STACK - 0x10, 0x10)],
        };
        let name = format!("ba7f0 case {case_no}");
        if !check(&name, &case, &overheat_fn) {
            return;
        }
    }
}
