//! `1027b0`, `102100` and `fdd50` against the lifted bodies, over seeded
//! random worlds. Their guest callees (`a7cd0`, `102b90`, `1008f0`,
//! `105a80`, `102540`, `102cc0`, and below the tick's Rust `fdc70` and
//! `102c60` the unit action `e68c0` and the feedback `105fa0`) are stubs;
//! the `_ftol2` of the input gap runs as the lifted runtime has it.

use super::*;
use crate::lifted_diff::STACK;
use sim_objects::damage::guest::{ONE, SMALL};
use sim_objects::weapon_fire::{gate, inputs, magazine};

const OUT: u32 = 0x0062_c000;
const CLOCK_REC: u32 = 0x0062_c100;
const TRIGGERS: u32 = 0x0062_c200;
const BLOCKS: u32 = 0x0062_c600;
const SLOTS: u32 = 0x0062_ca00;

fn inputs_fn(cx: Cx) -> EntryFuture {
    Box::pin(weapon_inputs(cx))
}

fn gate_fn(cx: Cx) -> EntryFuture {
    Box::pin(barrel_gate(cx))
}

fn tick_fn(cx: Cx) -> EntryFuture {
    Box::pin(magazine_tick(cx))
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

fn constants(w: &mut Writes, rate: u16) {
    put(w, ONE, fl(1.0));
    put(w, SMALL, 0x38d1_b717);
    put(w, inputs::global::CLOCK, CLOCK_REC);
    put16(w, CLOCK_REC + 2, rate);
}

#[test]
fn inputs_match() {
    let mut r = Lcg(0x0010_27b0);
    for case_no in 0..8000 {
        let mut w = world([0; 3]);
        constants(&mut w, r.pick(&[30u16, 1, 0xffff]));
        put(&mut w, inputs::global::GAP_SCALE, fl(r.pick(&[0.5f32, 30.0, 1.0e12, -3.0])));
        put(&mut w, def(1) + 0x2cc, TRIGGERS);
        let trigger = r.pick(&[0u32, 1, 2]);
        for t in 0..3u32 {
            put(&mut w, TRIGGERS + (t << 6) + 0x10, fl(r.pick(&[0.0f32, 0.1, 0.5, 2.0, 1.0e12])));
            put(&mut w, TRIGGERS + (t << 6) + 0x14, fl(r.pick(&[0.0f32, 0.1, 1.0, 5.0])));
            put8(&mut w, TRIGGERS + (t << 6), r.pick(&[0u8, 1]));
            put(&mut w, body(1) + 0x20c + 12 * t + 4, r.pick(&[0u32, 8, 0x10, 0x18, 0xffff_ffff]));
        }
        let (a, c) = (r.pick(&[0u8, 1, 5, 0xf9, 0xfa, 0xff]), r.pick(&[0u8, 1, 5, 0xf9, 0xff]));
        put8(&mut w, body(1) + 0x170, a);
        put8(&mut w, body(1) + 0x171, c);
        put8(&mut w, body(1) + 0x172, r.pick(&[0u8, 3, 100, 0xff]));
        put8(&mut w, body(1) + 0x173, r.pick(&[0u8, 1, 0xff, 2]));
        put8(&mut w, body(1) + 0x174, r.pick(&[0u8, 1, 2, 0x7f, 0x80, 0xff]));
        let case = Case {
            point: points::WEAPON_INPUTS.base,
            writes: &w,
            regs: Regs { ecx: WEAPON, ..regs(trigger) },
            stack: &[OUT, OUT + 1, OUT + 2],
            stubs: &[],
            watch: &[(OUT, 3), (body(1) + 0x170, 5)],
        };
        if !check_masked(&format!("1027b0 case {case_no} trigger {trigger}"), &case, &inputs_fn, 0) {
            return;
        }
    }
}

#[test]
fn gate_matches() {
    let mut r = Lcg(0x0010_2100);
    for case_no in 0..8000 {
        let mut w = world([0, 1, 1]);
        constants(&mut w, r.pick(&[30u16, 1]));
        let barrel = r.pick(&[0u32, 1, 0xffff_0000, 0xffff_0001]);
        let index = u32::from(barrel as u16);
        put(&mut w, def(1) + 0x2d4, BLOCKS);
        put(&mut w, def(1) + 0x2d0, r.pick(&[1u32, 2]));
        put(&mut w, def(1) + 0x258, fl(r.pick(&[0.0f32, 0.5, -1.0, f32::NAN])));
        for i in 0..2u32 {
            let rec = BLOCKS + 0xec * i;
            put(&mut w, rec, r.pick(&[0u32, 0x200, 0x400, 0x600]));
            put(&mut w, rec + 4, fl(r.pick(&[0.0f32, 0.5, 1.0])));
            put(&mut w, rec + 8, fl(r.pick(&[0.0f32, 1.0, 3.0])));
            put16(&mut w, rec + 0x1c, r.pick(&[0u16, 2, 0xffff]));
            put16(&mut w, rec + 0x1e, r.pick(&[0u16, 2, 5]));
            for body_slot in [1u32, 2] {
                let at = body(body_slot) + 0x34 * i;
                put8(&mut w, at + 0x1a4, r.pick(&[0u8, 1, 2, 0x80]));
                put8(&mut w, at + 0x1a5, r.pick(&[0u8, 1, 2, 3]));
                put16(&mut w, at + 0x1aa, r.pick(&[0u16, 1, 2, 3, 6]));
                put8(&mut w, at + 0x1a8, r.pick(&[0u8, 0x40]));
                put(&mut w, at + 0x1b4, fl(r.pick(&[0.0f32, 0.5, 1.0])));
                put(&mut w, at + 0x1c8, fl(r.pick(&[0.0f32, 0.25])));
            }
        }
        put(&mut w, body(1) + 0x184, fl(r.pick(&[0.0f32, 0.5, 1.0])));
        put8(&mut w, body(1) + 0x12c, r.pick(&[0u8, 1]));
        put(&mut w, body(1) + 0x154, r.pick(&[GRAND, NONE]));
        if r.pick(&[true, false]) {
            put(&mut w, body(2), tag(1));
        }
        put8(&mut w, body(3) + 0x212, r.pick(&[0u8, 1, 0xff]));
        put8(&mut w, body(3) + 0x213, r.pick(&[0u8, 1, 0xff]));
        for k in 0..2u32 {
            put(&mut w, body(3) + 0x218 + 4 * k, r.pick(&[WEAPON, PARENT, NONE]));
        }
        let _ = index;
        let case = Case {
            point: points::WEAPON_BARREL_GATE.base,
            writes: &w,
            regs: regs(barrel),
            stack: &[WEAPON, OUT, OUT + 1],
            stubs: &[],
            watch: &[(OUT, 2), (body(1) + 0x1a4, 0x70), (body(2) + 0x1a4, 0x70)],
        };
        if !check_masked(&format!("102100 case {case_no} barrel {barrel:#x}"), &case, &gate_fn, 0xff) {
            return;
        }
    }
    let _ = (STACK, gate::global::CLOCK);
}

#[test]
fn magazine_tick_matches() {
    let mut r = Lcg(0x000f_dd50);
    for case_no in 0..8000 {
        let mut w = world([0; 3]);
        constants(&mut w, r.pick(&[30u16, 1, 7]));
        let slot = r.pick(&[0u32, 1]);
        put(&mut w, def(1) + 0x2c4, SLOTS);
        put(&mut w, def(1) + 0x2d4, BLOCKS);
        for s in 0..2u32 {
            let rec = SLOTS + 0x5c * s;
            put8(&mut w, rec, r.pick(&[0u8, 1]));
            put16(&mut w, rec + 4, r.pick(&[0u16, 1, 15, 100, 0xffff]));
            put16(&mut w, rec + 0xa, r.pick(&[0u16, 5, 10, 0xffff]));
            let at = body(1) + 0x224 + (s << 4);
            put16(&mut w, at, r.pick(&[0u16, 1, 2, 3, 4, 5, 6, 7, 0xffff]));
            put16(&mut w, at + 2, r.pick(&[0u16, 1, 5, 0xffff]));
            put16(&mut w, at + 8, r.pick(&[0u16, 3, 9, 10, 0xffff]));
            put16(&mut w, at + 0xa, r.pick(&[0u16, 3, 29, 30]));
            put16(&mut w, at + 0xc, r.pick(&[0u16, 1, 8, 0xffff]));
        }
        put8(&mut w, body(1) + 0x16e, r.pick(&[0u8, 2, 4, 6]));
        // The holder the notice `fdc70` tells (slot 3), and its two hands.
        put8(&mut w, body(1) + 0x12c, r.pick(&[0u8, 1]));
        put(&mut w, body(1) + 0x154, r.pick(&[GRAND, NONE]));
        put8(&mut w, body(3) + 0x212, r.pick(&[0u8, 1, 0xff]));
        put8(&mut w, body(3) + 0x213, r.pick(&[0u8, 1, 0xff]));
        put(&mut w, body(3) + 0x218, r.pick(&[WEAPON, PARENT, NONE]));
        put(&mut w, body(3) + 0x21c, r.pick(&[WEAPON, PARENT, NONE]));
        let stubs = [
            Stub::new(magazine::callee::MARK, 0, 0, 0),
            Stub::new(magazine::callee::FILL, 1, 4, 0),
            Stub::new(magazine::callee::TOTAL, 2, 8, r.pick(&[0u32, 5, 0xffff_fffe])),
            Stub::new(magazine::callee::INSTALL, 2, 8, 0),
            Stub::new(magazine::callee::START, 3, 12, r.pick(&[0u32, 1])),
            Stub::new(magazine::callee::UNIT_ACTION, 1, 4, r.pick(&[0u32, 1, 0x100])),
            Stub::new(magazine::callee::FEEDBACK, 1, 4, 0),
            Stub::new(magazine::callee::BEGIN, 1, 4, 0),
        ];
        let case = Case {
            point: points::WEAPON_MAGAZINE_TICK.base,
            writes: &w,
            regs: regs(JUNK),
            stack: &[WEAPON, slot],
            stubs: &stubs,
            watch: &[(body(1) + 0x224, 0x20)],
        };
        if !check_masked(&format!("fdd50 case {case_no} slot {slot}"), &case, &tick_fn, 0xff) {
            return;
        }
    }
}
