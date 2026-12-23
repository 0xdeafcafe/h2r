//! `fdc70`, `102c60`, `105be0` and `105dd0` against the lifted bodies, over
//! seeded random worlds. Their guest callees (the unit action `e68c0`, the
//! feedback `105fa0`, the slot installer `105a80`, the marker lookup
//! `b8d30` and the sound start `189060`) are stubs. Every `eax` is
//! compared whole.

use super::*;
use crate::lifted_diff::{Rng, STACK};
use sim_objects::weapon_fire::{callee, global, magazine, ready};

const EVENT: u32 = 0x0062_d000;
const VEC_A: u32 = 0x0062_d100;
const VEC_B: u32 = 0x0062_d200;

fn notice_fn(cx: Cx) -> EntryFuture {
    Box::pin(magazine_notice(cx))
}

fn finish_fn(cx: Cx) -> EntryFuture {
    Box::pin(magazine_finish(cx))
}

fn reset_fn(cx: Cx) -> EntryFuture {
    Box::pin(ready_reset(cx))
}

fn sound_fn(cx: Cx) -> EntryFuture {
    Box::pin(ready_sound(cx))
}

/// A unit's two hand bytes and the words a hand index can name: `+218` and
/// `+21c` by index 0 and 1, `+210` by `0xfe` (over the hand bytes
/// themselves) and `+18` by `0x80`.
fn hands(w: &mut Writes, r: &mut Rng, unit: u32) {
    put(w, unit + 0x210, r.next());
    let junk = r.next();
    put(w, unit + 0x18, r.pick(&[WEAPON, NONE, junk]));
    for at in [0x212u32, 0x213] {
        put8(w, unit + at, r.pick(&[0, 1, 0xff, 0xff, 0xfe, 0x80]) as u8);
    }
    for at in [0x218u32, 0x21c] {
        put(w, unit + at, r.pick(&[WEAPON, WEAPON, 0x5678_0001, PARENT, NONE]));
    }
}

#[test]
fn magazine_notice_matches() {
    let mut r = Rng::new(0x000f_dc70);
    for case_no in 0..6000 {
        let mut w = world([0, 0, 1]);
        put8(&mut w, body(1) + 0x12c, r.pick(&[0, 1, 0xfe, 0xff]) as u8);
        put(&mut w, body(1) + 0x154, r.pick(&[GRAND, PARENT, NONE]));
        hands(&mut w, &mut r, body(2));
        hands(&mut w, &mut r, body(3));
        // The object's own salt or another (the hands compare all 32 bits).
        let object = r.pick(&[WEAPON, WEAPON, 0x5678_0001]);
        let slot = r.pick(&[0, 1, 0, 1, 2, 0xffff, 0x0001_0000, 0x0001_0001, 0xabcd_0000]);
        let stubs = [Stub::new(magazine::callee::UNIT_ACTION, 1, 4, r.next())];
        let case = Case {
            point: points::WEAPON_MAGAZINE_NOTICE.base,
            writes: &w,
            regs: regs(JUNK),
            stack: &[object, slot],
            stubs: &stubs,
            watch: &[(body(1) + 0x12c, 4)],
        };
        if !check(&format!("fdc70 case {case_no} object {object:#x} slot {slot:#x}"), &case, &notice_fn) {
            return;
        }
    }
}

#[test]
fn magazine_finish_matches() {
    let mut r = Rng::new(0x0010_2c60);
    for case_no in 0..4000 {
        let mut w = world([0; 3]);
        let magazine = r.pick(&[0, 1, 2, 0xffff, 0x0001_0001, 0xffff_0000]);
        let at = body(1).wrapping_add((i32::from(magazine as u16 as i16) as u32) << 4).wrapping_add(0x224);
        put16(&mut w, at, r.pick(&[0, 1, 2, 3, 3, 4, 4, 5, 0xffff, 0x103]) as u16);
        let flag = r.pick(&[0, 0, 1, 0x100, 0xff, 0xdead_be00]);
        let stubs = [Stub::new(magazine::callee::FEEDBACK, 1, 4, r.next()), Stub::new(magazine::callee::INSTALL, 2, 8, r.next())];
        let case = Case {
            point: points::WEAPON_MAGAZINE_FINISH.base,
            writes: &w,
            regs: Regs { esi: magazine, ..regs(WEAPON) },
            stack: &[flag],
            stubs: &stubs,
            watch: &[(at, 2)],
        };
        if !check(&format!("102c60 case {case_no} magazine {magazine:#x} flag {flag:#x}"), &case, &finish_fn) {
            return;
        }
    }
}

#[test]
fn ready_reset_matches() {
    let mut r = Rng::new(0x0010_5be0);
    for object in [WEAPON, 0x9999_0001, PARENT] {
        let mut w = world([0; 3]);
        for slot in 1..=2u32 {
            for i in 0..5u32 {
                put(&mut w, body(slot) + 0x24c + 4 * i, r.next());
            }
        }
        let case = Case {
            point: points::WEAPON_READY_RESET.base,
            writes: &w,
            regs: regs(object),
            stack: &[],
            stubs: &[],
            watch: &[(body(1) + 0x24c, 0x14), (body(2) + 0x24c, 0x14)],
        };
        if !check(&format!("105be0 object {object:#x}"), &case, &reset_fn) {
            return;
        }
    }
}

#[test]
fn ready_sound_matches() {
    let mut r = Rng::new(0x0010_5dd0);
    let s = STACK - 0x70;
    for case_no in 0..6000 {
        let mut w = world([0; 3]);
        // The frame's record, stale words included (the word above the zero is read).
        for i in 0..0x70 / 4 {
            put(&mut w, s + 4 * i, r.next());
        }
        put16(&mut w, EVENT, r.pick(&[1, 1, 1, 0, 2, 0x101]) as u16);
        put16(&mut w, EVENT + 2, r.next() as u16);
        put(&mut w, EVENT + 4, r.pick(&[0x1234_5678, 0x1234_5678, 0, NONE]));
        put(&mut w, EVENT + 0x10, r.pick(&[NONE, ready::NO_MARKER, 0x0400_0095, 0, 0x0600_008b]));
        put(&mut w, global::SOUND_ARG_A, VEC_A);
        put(&mut w, global::SOUND_ARG_B, VEC_B);
        for i in 0..3u32 {
            put(&mut w, VEC_A + 4 * i, r.next());
            put(&mut w, VEC_B + 4 * i, r.next());
        }
        let marker = Stub {
            effect: Some((s, r.next())),
            second: Some((s + 8, r.next())),
            ..Stub::new(ready::callee::SOUND_MARKER, 3, 12, r.pick(&[0, 1, 2, 0xffff, 0x0001_0000, 0x8000, 0x7fff]))
        };
        let stubs = [marker, Stub::new(callee::SOUND_START, 3, 12, r.next())];
        let frame = r.next();
        let case = Case {
            point: points::WEAPON_READY_SOUND.base,
            writes: &w,
            regs: Regs { ecx: r.next(), ebx: points::WEAPON_READY_SOUND.base, ..regs(r.next()) },
            stack: &[WEAPON, frame, EVENT],
            stubs: &stubs,
            watch: &[(s, 0x70), (EVENT, 0x14)],
        };
        if !check(&format!("105dd0 case {case_no}"), &case, &sound_fn) {
            return;
        }
    }
}
