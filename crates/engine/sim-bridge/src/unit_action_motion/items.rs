//! What a unit does with what it carries: the throw (`ec380`), the grenade's
//! timer (`ed600`) and the feedback a player's unit gets (`ee7f0`).

use super::cpu::{Exit, GAME_TIME, NONE, OBJECTS, Op, at, ix, low8, low16, sx8, sx16};

const BADC0: u32 = 0x000b_adc0;
const SEND: u32 = 0x0011_3e90;
const SECONDS: u32 = 0x001c_6ee0;
const PLAYERS: u32 = 0x004e_8c24;
const ZERO: u32 = 0x0045_dbd8;

// ---- 0ec380 ----

pub(super) fn throw(s: &mut Op) -> Exit {
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(at(s.c.ecx, 0x44))?;
    s.push(s.c.ebx)?;
    s.c.ebx = s.r32(s.sp(8))?;
    s.c.eax = s.c.ebx;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.eax = s.r32(ix(s.c.edx, s.c.eax, 4, 8))?;
    s.push(s.c.ebp)?;
    s.c.ebp = s.r32(s.sp(0x10))?;
    s.push(s.c.esi)?;
    s.c.esi = sx16(s.r16(at(s.c.eax, 0x346))?);
    s.c.esi = s.add(s.c.esi, s.c.eax);
    s.c.eax = sx16(s.r16(at(s.c.ebp, 4))?);
    s.test(s.c.eax, 32);
    if s.sign() {
        return throw_refused(s);
    }
    s.cmp(s.c.eax, 1, 32);
    let message = if !s.greater() {
        0x0a00_022d
    } else {
        s.cmp(s.c.eax, 2, 32);
        if !s.zero() {
            return throw_refused(s);
        }
        0x0b00_022e
    };
    s.w32(s.sp(0x10), message)?;
    s.push(s.c.edi)?;
    s.c.edi = 8;
    s.c.ecx = s.c.ebx;
    s.w32(s.sp(0x18), 0)?;
    s.call(0x000e_69c0, 0x000e_c3e6)
}

fn throw_refused(s: &mut Op) -> Exit {
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.eax = low8(s.c.eax, s.test(0, 8));
    s.c.ebx = s.pop()?;
    s.ret(8)
}

pub(super) fn throw_resume(s: &mut Op, pc: u32) -> Exit {
    let unit = s.c.ebx;
    match pc {
        0x000e_c3e6 => s.stop_action(0x12, unit, 0x000e_c3f2),
        0x000e_c3f2 => s.stop_action(0, unit, 0x000e_c3fb),
        0x000e_c3fb => s.stop_action(0x0a, unit, 0x000e_c407),
        0x000e_c407 => {
            s.c.ecx = s.r32(s.sp(0x14))?;
            s.c.eax = s.sp(0x18);
            s.pushes(&[s.c.eax, 0x3e88_b439, s.c.ecx, s.c.ebx])?;
            s.c.ecx = s.logic(0);
            s.call(SEND, 0x000e_c41e)
        }
        0x000e_c41e => {
            s.test(s.c.eax, 8);
            let sent = !s.zero();
            s.c.edi = s.pop()?;
            if !sent {
                s.c.eax = s.c.ebx;
                return s.call(0x000e_dff0, 0x000e_c4cb);
            }
            s.c.eax = s.r32(s.sp(0x14))?;
            s.call(SECONDS, 0x000e_c430)
        }
        0x000e_c430 => throw_timed(s),
        _ => {
            s.c.ecx = low8(s.c.ecx, s.r8(at(s.c.ebp, 4))?);
            s.w8(at(s.c.esi, 0x16), s.c.ecx)?;
            s.c.edx = s.r32(at(s.c.ebp, 8))?;
            s.w32(at(s.c.esi, 0x18), s.c.edx)?;
            s.w16(at(s.c.esi, 0x1c), 2)?;
            throw_started(s)
        }
    }
}

/// `0ec430`: the throw lasts as long as its animation, or a default.
fn throw_timed(s: &mut Op) -> Exit {
    let zero = s.r32(ZERO)?;
    s.comiss(0x000e_c430, 0, zero)?;
    let none = s.below();
    s.c.edx = low8(s.c.edx, s.r8(at(s.c.ebp, 4))?);
    s.c.ecx = s.r32(GAME_TIME)?;
    s.w8(at(s.c.esi, 0x16), s.c.edx)?;
    s.c.eax = s.r32(at(s.c.ebp, 8))?;
    s.w32(at(s.c.esi, 0x18), s.c.eax)?;
    s.c.edx = sx16(s.r16(at(s.c.ecx, 2))?);
    if none {
        s.ss(0x000e_c492, simd::cvtsi2ss, 0, s.c.edx)?;
        let third = s.r32(0x0044_ae88)?;
        s.ss(0x000e_c496, simd::mulss, 0, third)?;
        s.round_through(0x000e_c4a4, 0, s.sp(0x10), s.sp(0x14))?;
    } else {
        s.ss(0x000e_c44f, simd::cvtsi2ss, 1, s.c.edx)?;
        s.ss(0x000e_c453, simd::mulss, 1, s.low(0))?;
        s.round_through(0x000e_c45d, 1, s.sp(0x10), s.sp(0x14))?;
    }
    s.c.eax = low16(s.c.eax, s.r16(s.sp(0x14))?);
    s.w16(at(s.c.esi, 0x1c), s.c.eax)?;
    throw_started(s)
}

fn throw_started(s: &mut Op) -> Exit {
    s.modify32(at(s.c.esi, 8), |v| v | 0x200)?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.eax = low8(s.c.eax, 1);
    s.c.ebx = s.pop()?;
    s.ret(8)
}

// ---- 0ed600 ----

pub(super) fn cook(s: &mut Op) -> Exit {
    s.reserve(8);
    s.push(s.c.ebx)?;
    s.c.eax = s.sp(4);
    s.push(s.c.eax)?;
    s.c.ebx = s.logic(0);
    s.pushes(&[s.c.ebx, 0x0800_061e, s.c.ecx])?;
    s.c.ecx = s.logic(0);
    s.w32(s.sp(0x14), s.c.ebx)?;
    s.call(SEND, 0x000e_d61d)
}

fn cooked(s: &mut Op) -> Exit {
    s.c.ebx = s.pop()?;
    s.release(8);
    s.ret(0)
}

pub(super) fn cook_resume(s: &mut Op, pc: u32) -> Exit {
    if pc == 0x000e_d61d {
        s.test(s.c.eax, 8);
        if s.zero() {
            s.c.eax = low8(s.c.eax, s.c.ebx);
            return cooked(s);
        }
        s.c.eax = s.r32(s.sp(4))?;
        return s.call(SECONDS, 0x000e_d62a);
    }
    let zero = s.r32(ZERO)?;
    s.comiss(0x000e_d62a, 0, zero)?;
    let none = s.below();
    s.c.edx = s.r32(GAME_TIME)?;
    if none {
        s.c.eax = low16(s.c.eax, s.r16(at(s.c.edx, 2))?);
        s.c.eax = low16(s.c.eax, s.imul16(s.c.eax, 3));
        s.w16(at(s.c.esi, 0x38), s.c.eax)?;
    } else {
        s.c.eax = sx16(s.r16(at(s.c.edx, 2))?);
        s.ss(0x000e_d63d, simd::cvtsi2ss, 1, s.c.eax)?;
        s.ss(0x000e_d641, simd::mulss, 1, s.low(0))?;
        s.round_through(0x000e_d64b, 1, s.sp(4), s.sp(8))?;
        s.c.ecx = low16(s.c.ecx, s.r16(s.sp(8))?);
        s.w16(at(s.c.esi, 0x38), s.c.ecx)?;
    }
    s.c.eax = low8(s.c.eax, 1);
    cooked(s)
}

// ---- 0ee7f0 ----

pub(super) fn feedback(s: &mut Op) -> Exit {
    s.pushes(&[s.c.ebx, s.c.ebp, s.c.esi, s.c.edi])?;
    s.c.esi = s.c.ecx;
    s.c.ebx = s.c.eax;
    s.push(3)?;
    s.c.eax = s.c.esi;
    s.call(BADC0, 0x000e_e801)
}

pub(super) fn feedback_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_e801 => {
            s.test(s.c.eax, 32);
            let mut owned = !s.zero();
            if owned {
                let owner = s.r32(at(s.c.eax, 0x13c))?;
                s.cmp(owner, NONE, 32);
                owned = !s.zero();
            }
            if !owned {
                s.c.ebp = s.logic(NONE);
                return feedback_send(s);
            }
            s.push(3)?;
            s.c.eax = s.c.esi;
            s.call(BADC0, 0x000e_e81c)
        }
        0x000e_e81c => {
            s.c.ecx = s.logic(NONE);
            s.test(s.c.eax, 32);
            if !s.zero() {
                s.c.ecx = s.r32(at(s.c.eax, 0x13c))?;
            }
            s.c.eax = s.r32(PLAYERS)?;
            s.c.edx = s.r32(at(s.c.eax, 0x44))?;
            s.c.ecx = s.logic(s.c.ecx & 0xffff);
            s.c.ecx = s.imul(s.c.ecx, 0x21c);
            s.c.ebp = sx16(s.r16(ix(s.c.ecx, s.c.edx, 1, 0x28))?);
            feedback_send(s)
        }
        _ => {
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.c.ebx = s.pop()?;
            s.ret(0)
        }
    }
}

/// `0ee842`.
fn feedback_send(s: &mut Op) -> Exit {
    s.c.eax = s.c.ebx;
    let mut second = false;
    for take in [0x13, 2, 4] {
        s.c.eax = s.sub(s.c.eax, take);
        if s.zero() {
            second = true;
            break;
        }
    }
    s.c.edi = if second { 1 } else { s.logic(0) };
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(at(s.c.ecx, 0x44))?;
    s.c.esi = s.logic(s.c.esi & 0xffff);
    s.c.eax = ix(s.c.esi, s.c.esi, 2, 0);
    s.c.eax = s.r32(ix(s.c.edx, s.c.eax, 4, 8))?;
    s.c.ecx = low16(s.c.ecx, sx8(s.r8(ix(s.c.eax, s.c.edi, 1, 0x212))?));
    s.c.edx = s.logic(NONE);
    s.cmp(s.c.ecx, NONE, 16);
    if !s.zero() {
        s.c.ecx = sx16(s.c.ecx);
        s.c.edx = s.r32(ix(s.c.eax, s.c.ecx, 4, 0x218))?;
    }
    s.pushes(&[s.c.edi, s.c.edx, s.c.ebp])?;
    s.call(0x0016_8896, 0x000e_e896)
}
