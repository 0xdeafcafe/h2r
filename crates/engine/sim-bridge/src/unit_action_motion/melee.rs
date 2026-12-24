//! Melee: the lunge (`e7110`), the message a melee hit selects (`e7440`),
//! the grip on a target (`e8980`), the leap (`e9830`) and the request that
//! starts one (`e9ed0`).

use super::cpu::{Exit, NONE, OBJECTS, Op, TAGS, at, ix, low8, low16, sx8, sx16};
use runtime::TransferAbi;

const C86E0: u32 = 0x000c_86e0;
const CBD50: u32 = 0x000c_bd50;
const E6FE0: u32 = 0x000e_6fe0;
const IS_LOCAL: u32 = 0x0011_0ab0;
const SEND: u32 = 0x0011_3e90;

// ---- 0e7110 ----

pub(super) fn lunge(s: &mut Op) -> Exit {
    s.c.eax = s.r32(s.sp(4))?;
    s.c.edx = s.r32(s.sp(8))?;
    s.reserve(8);
    s.test(s.c.eax, 32);
    let other = !s.zero();
    s.push(s.c.ebx)?;
    if !other {
        s.c.eax = s.logic(0);
        s.test(s.c.edx, 32);
        s.c.eax = low8(s.c.eax, u32::from(!s.zero()));
        s.c.ebx = 8;
        s.w32(s.sp(8), 0)?;
        s.c.eax = s.add(s.c.eax, 0x0800_0002);
        s.w32(s.sp(4), s.c.eax)?;
    } else {
        s.c.ecx = s.logic(0);
        s.test(s.c.edx, 32);
        s.c.ecx = low8(s.c.ecx, u32::from(!s.zero()));
        s.c.ebx = 0x12;
        s.w32(s.sp(8), 3)?;
        s.c.ecx = s.add(s.c.ecx, 0x0d00_053a);
        s.w32(s.sp(4), s.c.ecx)?;
    }
    s.push(s.c.esi)?;
    s.call(IS_LOCAL, 0x000e_7163)
}

fn lunge_end(s: &mut Op, al: u32) -> Exit {
    s.c.eax = low8(s.c.eax, al);
    s.c.ebx = s.pop()?;
    s.release(8);
    s.ret(8)
}

/// `0e7264` and `0e7259`: the pops after `edi` and `ebp` were pushed.
fn lunge_leave(s: &mut Op, done: bool) -> Exit {
    s.c.edi = s.pop()?;
    s.c.ebp = s.pop()?;
    let al = if done { 1 } else { s.test(0, 8) };
    lunge_end(s, al)
}

pub(super) fn lunge_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_7163 => lunge_check(s),
        0x000e_71b8 => {
            s.test(s.c.eax, 8);
            if s.zero() {
                return s.stop_action(0x1a, s.c.esi, 0x000e_71ea);
            }
            s.c.ecx = s.r32(s.sp(0x18))?;
            s.c.ecx = low16(s.c.ecx, sx8(s.r8(ix(s.c.edi, s.c.ecx, 1, 0x216))?));
            s.c.eax = s.c.esi;
            s.call(CBD50, 0x000e_71d0)
        }
        0x000e_71d0 => {
            s.cmp(s.c.eax, NONE, 32);
            if s.zero() {
                return s.stop_action(0x1a, s.c.esi, 0x000e_71ea);
            }
            s.stop_action(s.c.ebx, s.c.esi, 0x000e_71de)
        }
        0x000e_71de => s.stop_action(0x1a, s.c.esi, 0x000e_71ea),
        0x000e_71ea => s.stop_action(0x1b, s.c.esi, 0x000e_71f6),
        0x000e_71f6 => {
            s.c.edx = s.r32(OBJECTS)?;
            s.c.eax = s.r32(at(s.c.edx, 0x44))?;
            s.c.ecx = s.r32(ix(s.c.eax, s.c.ebp, 1, 8))?;
            s.c.edx = s.r32(s.sp(0x18))?;
            s.c.ecx = low16(s.c.ecx, sx8(s.r8(ix(s.c.ecx, s.c.edx, 1, 0x212))?));
            s.c.eax = s.c.esi;
            s.call(CBD50, 0x000e_7217)
        }
        0x000e_7217 => {
            s.c.edi = s.c.eax;
            s.cmp(s.c.edi, NONE, 32);
            if s.zero() {
                return lunge_leave(s, false);
            }
            s.c.ebx = s.r32(s.sp(0x1c))?;
            s.push(s.c.edi)?;
            s.c.ecx = s.c.ebx;
            s.call(0x0010_1490, 0x000e_722a)
        }
        0x000e_722a => {
            s.test(s.c.eax, 8);
            if s.zero() {
                return lunge_leave(s, false);
            }
            s.push(0)?;
            s.c.eax = s.c.esi;
            s.call(C86E0, 0x000e_7237)
        }
        0x000e_7237 => {
            s.push(s.c.ebx)?;
            s.c.eax = s.c.edi;
            s.call(0x0010_29d0, 0x000e_723f)
        }
        0x000e_723f => {
            s.test(s.c.eax, 8);
            if !s.zero() {
                return lunge_leave(s, true);
            }
            s.c.eax = s.r32(s.sp(0x0c))?;
            s.c.ecx = s.r32(s.sp(0x10))?;
            s.pushes(&[0, 0x3e88_b439, s.c.eax, s.c.esi])?;
            s.call(SEND, 0x000e_7259)
        }
        _ => lunge_leave(s, true),
    }
}

/// `0e7163`: the lunge itself, for a unit that is not local.
fn lunge_check(s: &mut Op) -> Exit {
    s.test(s.c.eax, 8);
    if !s.zero() {
        let al = s.test(0, 8);
        return lunge_end(s, al);
    }
    s.c.edx = s.r32(OBJECTS)?;
    s.c.eax = s.c.esi;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.push(s.c.ebp)?;
    s.c.ebp = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.eax = s.r32(at(s.c.edx, 0x44))?;
    s.c.ebp = s.shl(s.c.ebp, 2);
    s.push(s.c.edi)?;
    s.c.edi = s.r32(ix(s.c.eax, s.c.ebp, 1, 8))?;
    s.c.ecx = s.r32(at(s.c.edi, 0x134))?;
    s.c.ecx = s.shr(s.c.ecx, 0x19, 32);
    s.test(s.c.ecx & 1, 8);
    if !s.zero() {
        return lunge_leave(s, false);
    }
    s.c.edx = sx16(s.r16(at(s.c.edi, 0x346))?);
    s.c.eax = s.r32(ix(s.c.edx, s.c.edi, 1, 4))?;
    s.c.eax = s.shr(s.c.eax, 0x16, 32);
    s.test(s.c.eax & 1, 8);
    if !s.zero() {
        return lunge_leave(s, false);
    }
    s.c.ecx = s.c.ebx;
    s.c.eax = s.c.esi;
    s.call(E6FE0, 0x000e_71b8)
}

// ---- 0e7440 ----

/// The jump table of the message each case sends, with the block's return
/// address.
const MESSAGES: [(u32, u32, u32); 18] = [
    (0x000e_7481, 0x0600_0006, 0x000e_7497),
    (0x000e_749b, 0x0600_0007, 0x000e_74b1),
    (0x000e_74b5, 0x0900_0004, 0x000e_74cb),
    (0x000e_74cf, 0x0900_0005, 0x000e_74e5),
    (0x000e_74e9, 0x0900_0008, 0x000e_74ff),
    (0x000e_7503, 0x0900_0009, 0x000e_7519),
    (0x000e_751d, 0x0b00_053e, 0x000e_7533),
    (0x000e_7537, 0x0b00_053f, 0x000e_754d),
    (0x000e_7551, 0x0e00_053c, 0x000e_7567),
    (0x000e_756b, 0x0e00_053d, 0x000e_7581),
    (0x000e_7585, 0x0e00_0540, 0x000e_759b),
    (0x000e_759f, 0x0e00_0541, 0x000e_75b5),
    (0x000e_75b9, 0x0b00_006d, 0x000e_75cf),
    (0x000e_75d3, 0x0a00_0066, 0x000e_75e9),
    (0x000e_75ed, 0x0800_0071, 0x000e_7603),
    (0x000e_7607, 0x1000_067e, 0x000e_761d),
    (0x000e_7621, 0x0f00_067f, 0x000e_7637),
    (0x000e_763b, 0x0d00_0680, 0x000e_7651),
];

pub(super) fn select(s: &mut Op) -> Exit {
    s.push(s.c.ecx)?;
    s.c.eax = s.r32(s.sp(0x0c))?;
    s.c.eax = s.r32(s.c.eax)?;
    s.load(0, 0x0045_e4f4)?;
    s.c.ecx = s.r8(at(s.c.eax, 0x000e_7666))?;
    s.store(s.c.esp, 0)?;
    match s.r32(ix(0x000e_7658, s.c.ecx, 4, 0))? {
        0x000e_7462 => {
            s.c.xmm[0] = [0; 16];
            s.store(s.c.esp, 0)?;
            s.c.ecx = s.logic(0);
        }
        // This arm jumps into the common xor, preserving the initial float.
        0x000e_746a => s.c.ecx = s.logic(0),
        0x000e_746e => s.c.ecx = 3,
        0x000e_7473 => {}
        target => return Ok(TransferAbi::jump(target)),
    }
    s.c.edx = s.r8(at(s.c.eax, 0x000e_76ee))?;
    let target = s.r32(ix(0x000e_76a4, s.c.edx, 4, 0))?;
    let Some(&(_, message, resume)) = MESSAGES.iter().find(|case| case.0 == target) else {
        return Ok(TransferAbi::jump(target));
    };
    s.c.edx = s.r32(s.c.esp)?;
    s.pushes(&[0, s.c.edx])?;
    s.c.eax = message;
    s.push(s.c.eax)?;
    s.c.eax = s.r32(s.sp(0x14))?;
    s.push(s.c.eax)?;
    s.call(SEND, resume)
}

pub(super) fn selected(s: &mut Op, _pc: u32) -> Exit {
    s.c.ecx = s.pop()?;
    s.ret(8)
}

// ---- 0e8980 ----

pub(super) fn grip(s: &mut Op) -> Exit {
    s.push(s.c.ecx)?;
    s.c.edx = s.r32(s.sp(0x0c))?;
    s.pushes(&[s.c.ebx, s.c.ebp])?;
    s.c.ebp = s.r32(s.sp(0x10))?;
    s.c.eax = s.c.ebp;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.push(s.c.esi)?;
    s.c.esi = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.eax = s.r32(OBJECTS)?;
    s.c.ecx = s.r32(at(s.c.eax, 0x44))?;
    s.c.esi = s.shl(s.c.esi, 2);
    s.push(s.c.edi)?;
    s.c.edi = s.r32(ix(s.c.ecx, s.c.esi, 1, 8))?;
    s.c.eax = sx16(s.r16(at(s.c.edi, 0x346))?);
    s.c.ecx = s.r32(s.c.edx)?;
    s.c.eax = s.add(s.c.eax, s.c.edi);
    s.cmp(s.c.ecx, 8, 32);
    s.c.ebx = low8(s.c.ebx, u32::from(s.zero()));
    s.c.ecx = s.logic(0);
    s.test(s.c.ebx, 8);
    s.c.ecx = low8(s.c.ecx, u32::from(s.zero()));
    s.w32(s.sp(0x10), s.c.eax)?;
    s.c.eax = low8(s.c.eax, s.test(0, 8));
    let flag = s.r8(at(s.c.edx, 4))?;
    s.cmp(flag, s.c.eax, 8);
    s.w32(s.sp(0x18), s.c.ecx)?;
    if !s.zero() {
        return grip_target(s);
    }
    s.c.edx = low8(s.c.edx, s.r8(ix(s.c.ecx, s.c.edi, 1, 0x216))?);
    let held = s.r8(ix(s.c.ecx, s.c.edi, 1, 0x212))?;
    s.cmp(s.c.edx, held, 8);
    if s.zero() {
        return gripped(s);
    }
    s.push(s.c.ebp)?;
    s.call(IS_LOCAL, 0x000e_89e7)
}

/// `0e8b0a`.
fn gripped(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.c.ecx = s.pop()?;
    s.ret(8)
}

/// `0e8b08`.
fn grip_refused(s: &mut Op) -> Exit {
    s.c.eax = low8(s.c.eax, s.test(0, 8));
    gripped(s)
}

/// `0e8a24`.
fn grip_target(s: &mut Op) -> Exit {
    s.c.edx = s.r32(OBJECTS)?;
    s.c.eax = s.r32(at(s.c.edx, 0x44))?;
    s.c.esi = s.r32(ix(s.c.eax, s.c.esi, 1, 8))?;
    s.c.eax = low16(s.c.eax, sx8(s.r8(ix(s.c.esi, s.c.ecx, 1, 0x216))?));
    s.c.edx = s.logic(NONE);
    s.cmp(s.c.eax, NONE, 16);
    if !s.zero() {
        s.c.edx = sx16(s.c.eax);
        s.c.edx = s.r32(ix(s.c.esi, s.c.edx, 4, 0x218))?;
    }
    let held = s.r8(ix(s.c.ecx, s.c.edi, 1, 0x216))?;
    s.cmp(held, 0xff, 8);
    if !s.zero() {
        s.cmp(s.c.edx, NONE, 32);
        if s.zero() {
            return grip_refused(s);
        }
        s.pushes(&[NONE, s.c.ebp])?;
        return s.call(0x000c_d6a0, 0x000e_8a68);
    }
    s.stop_action(0, s.c.ebp, 0x000e_8a79)
}

pub(super) fn grip_resume(s: &mut Op, pc: u32) -> Exit {
    let unit = s.c.ebp;
    match pc {
        0x000e_89e7 => {
            s.test(s.c.eax, 8);
            if !s.zero() {
                return grip_refused(s);
            }
            s.c.eax = s.r32(OBJECTS)?;
            s.c.ecx = s.r32(at(s.c.eax, 0x44))?;
            s.c.edx = s.r32(ix(s.c.ecx, s.c.esi, 1, 8))?;
            s.c.eax = s.r32(at(s.c.edx, 0x134))?;
            s.c.eax = s.shr(s.c.eax, 0x19, 32);
            s.test(s.c.eax & 1, 8);
            if !s.zero() {
                return grip_refused(s);
            }
            s.c.ecx = 0x16;
            s.c.eax = s.c.ebp;
            s.call(E6FE0, 0x000e_8a18)
        }
        0x000e_8a18 => {
            s.test(s.c.eax, 8);
            if !s.zero() {
                return grip_refused(s);
            }
            s.c.ecx = s.r32(s.sp(0x18))?;
            grip_target(s)
        }
        0x000e_8a68 => {
            s.test(s.c.eax, 8);
            if s.zero() {
                return grip_refused(s);
            }
            s.stop_action(0, unit, 0x000e_8a79)
        }
        0x000e_8a79 => s.stop_action(0x0a, unit, 0x000e_8a85),
        0x000e_8a85 => s.stop_action(0x1b, unit, 0x000e_8a91),
        0x000e_8a91 => s.stop_action(0x16, unit, 0x000e_8a9d),
        0x000e_8a9d => {
            s.c.esi = s.r32(s.sp(0x1c))?;
            s.c.eax = s.logic(0);
            s.c.eax = low8(s.c.eax, s.r8(at(s.c.esi, 5))?);
            s.c.ecx = s.logic(0);
            s.c.ecx = low8(s.c.ecx, s.r8(at(s.c.esi, 4))?);
            s.pushes(&[s.c.eax, s.c.ecx, s.c.ebp])?;
            s.call(0x000e_8510, 0x000e_8ab3)
        }
        0x000e_8ab3 => {
            s.test(s.c.eax, 8);
            if s.zero() {
                return grip_mark(s);
            }
            s.c.eax = s.logic(0);
            s.c.eax = low8(s.c.eax, s.r8(at(s.c.esi, 5))?);
            s.pushes(&[s.c.eax, s.c.eax, 0x0700_0101, s.c.ebp])?;
            s.c.eax = low8(s.c.eax, s.c.ebx);
            s.call(0x000e_8720, 0x000e_8acb)
        }
        _ => {
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.c.eax = low8(s.c.eax, 1);
            s.c.ebx = s.pop()?;
            s.c.ecx = s.pop()?;
            s.ret(8)
        }
    }
}

/// `0e8ad5`: marks the refused grip in the unit's action flags.
fn grip_mark(s: &mut Op) -> Exit {
    s.c.eax = s.r32(s.sp(0x10))?;
    s.cmp(0, s.c.ebx, 8);
    s.c.ebx = low8(s.c.ebx, 0u32.wrapping_sub(s.c.ebx));
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    // `sbb ebx,ebx`: the `and` sets the flags over it.
    let all = if s.below() { NONE } else { 0 };
    s.c.ebx = s.logic(all & 0xffff_fff6);
    s.c.ebx = s.add(s.c.ebx, 0x12);
    s.c.ecx = s.c.ebx;
    s.c.edx = s.c.ecx;
    s.c.edx = s.sar(s.c.edx, 5);
    s.c.eax = ix(s.c.eax, s.c.edx, 4, 4);
    s.c.ecx = s.logic(s.c.ecx & 0x1f);
    s.c.edx = 1;
    s.c.edx = s.shl(s.c.edx, s.c.ecx);
    s.c.ecx = s.r32(s.c.eax)?;
    s.c.ebx = s.pop()?;
    s.c.ecx = s.logic(s.c.ecx | s.c.edx);
    s.w32(s.c.eax, s.c.ecx)?;
    s.c.eax = low8(s.c.eax, 1);
    s.c.ecx = s.pop()?;
    s.ret(8)
}

// ---- 0e9830 ----

pub(super) fn leap(s: &mut Op) -> Exit {
    s.pushes(&[s.c.ecx, s.c.ebx, s.c.esi])?;
    s.c.esi = s.r32(s.sp(0x10))?;
    s.push(s.c.esi)?;
    s.c.ebx = low8(s.c.ebx, s.test(0, 8));
    s.call(IS_LOCAL, 0x000e_983f)
}

/// The tail of every exit: `ebx` and the pushed `ecx`.
fn leap_end(s: &mut Op) -> Exit {
    s.c.ebx = s.pop()?;
    s.c.ecx = s.pop()?;
    s.ret(8)
}

pub(super) fn leap_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_983f => leap_check(s),
        0x000e_989a => {
            s.c.edx = low8(s.c.edx, s.r8(at(s.c.edi, 0xaa))?);
            s.c.ecx = s.c.eax;
            s.c.ebx = s.logic(NONE);
            s.c.eax = low8(s.c.eax, s.test(0, 8));
            s.test(s.c.edx, 8);
            s.w32(s.sp(0x18), s.c.ecx)?;
            if !s.zero() {
                return leap_choose(s);
            }
            s.c.eax = s.c.esi;
            s.call(0x000e_4050, 0x000e_98b6)
        }
        0x000e_98b6 => {
            s.c.ecx = s.r32(s.sp(0x18))?;
            leap_choose(s)
        }
        0x000e_9924 => leap_started(s),
        _ => leap_mark(s),
    }
}

fn leap_check(s: &mut Op) -> Exit {
    s.test(s.c.eax, 8);
    if !s.zero() {
        s.c.esi = s.pop()?;
        s.c.eax = low8(s.c.eax, s.c.ebx);
        return leap_end(s);
    }
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(at(s.c.ecx, 0x44))?;
    s.c.eax = s.c.esi;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = ix(s.c.eax, s.c.eax, 2, 0);
    s.push(s.c.edi)?;
    s.c.edi = s.r32(ix(s.c.edx, s.c.eax, 4, 8))?;
    s.c.eax = s.r32(at(s.c.edi, 0x134))?;
    s.c.eax = s.shr(s.c.eax, 0x19, 32);
    s.test(s.c.eax & 1, 8);
    if !s.zero() {
        s.c.edi = s.pop()?;
        s.c.esi = s.pop()?;
        s.c.eax = low8(s.c.eax, s.c.ebx);
        return leap_end(s);
    }
    s.c.ecx = s.r32(s.c.edi)?;
    s.c.edx = s.r32(TAGS)?;
    s.c.ecx = s.logic(s.c.ecx & 0xffff);
    s.push(s.c.ebp)?;
    s.c.ebp = sx16(s.r16(at(s.c.edi, 0x346))?);
    s.c.ecx = s.shl(s.c.ecx, 4);
    s.c.eax = s.r32(ix(s.c.ecx, s.c.edx, 1, 8))?;
    s.w32(s.sp(0x10), s.c.eax)?;
    s.c.eax = s.c.esi;
    s.c.ebp = s.add(s.c.ebp, s.c.edi);
    s.call(0x0010_f5f0, 0x000e_989a)
}

/// `0e98ba`: the melee damage effect the leap uses.
fn leap_choose(s: &mut Op) -> Exit {
    s.cmp(s.c.ecx, 0x0d00_003f, 32);
    let sword = s.zero();
    s.c.edx = s.r32(s.sp(0x1c))?;
    if sword {
        s.c.ebx = 0x0a00_0040;
        return leap_start(s);
    }
    s.test(s.c.eax, 8);
    let mut heavy = !s.zero();
    if !heavy {
        s.cmp(s.c.ecx, 0x0800_001e, 32);
        heavy = s.zero();
    }
    if heavy {
        s.c.ebx = 0x0e00_0038;
        return leap_start(s);
    }
    s.c.eax = sx16(s.r16(at(s.c.edx, 4))?);
    s.cmp(s.c.eax, 3, 32);
    if !s.above() {
        s.c.ebx = match s.r32(ix(0x000e_998c, s.c.eax, 4, 0))? {
            0x000e_98e9 => 0x0500_000a,
            0x000e_98f0 => 0x0a00_05b9,
            0x000e_98f7 => 0x0e00_067d,
            0x000e_98fe => 0x0c00_06cd,
            target => return Ok(TransferAbi::jump(target)),
        };
    }
    leap_start(s)
}

/// `0e990a`.
fn leap_start(s: &mut Op) -> Exit {
    s.c.eax = low8(s.c.eax, s.r8(at(s.c.edx, 6))?);
    s.test(s.c.eax, 8);
    s.c.eax = if s.zero() { s.logic(0) } else { at(s.c.edx, 8) };
    s.pushes(&[0, s.c.eax, 1])?;
    s.c.ecx = s.c.ebx;
    s.call(0x000e_9780, 0x000e_9924)
}

fn leap_started(s: &mut Op) -> Exit {
    s.test(s.c.eax, 8);
    if s.zero() {
        s.c.ebp = s.pop()?;
        s.c.edi = s.pop()?;
        s.c.esi = s.pop()?;
        s.c.eax = low8(s.c.eax, s.test(0, 8));
        return leap_end(s);
    }
    s.c.ecx = s.r32(s.sp(0x10))?;
    s.c.edx = s.r32(at(s.c.ecx, 0xbc))?;
    s.c.edx = s.shr(s.c.edx, 8, 32);
    s.test(s.c.edx & 1, 8);
    if s.zero() {
        return leap_mark(s);
    }
    s.pushes(&[
        0,
        0,
        0x0c00_0043,
        0x0700_0101,
        0x0700_0101,
        0x0700_0101,
        s.c.esi,
    ])?;
    s.c.eax = 2;
    s.call(0x0010_f430, 0x000e_995d)
}

fn leap_mark(s: &mut Op) -> Exit {
    s.modify32(at(s.c.ebp, 4), |v| v | 0x0400_0000)?;
    s.c.ebp = s.pop()?;
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.eax = low8(s.c.eax, 1);
    leap_end(s)
}

// ---- 0e9ed0 ----

pub(super) fn request(s: &mut Op) -> Exit {
    s.reserve(0x24);
    s.push(s.c.ebx)?;
    s.c.ebx = s.r32(OBJECTS)?;
    s.push(s.c.ebp)?;
    s.c.ebp = s.r32(s.sp(0x30))?;
    s.c.eax = s.c.ebp;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.edx = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.eax = s.r32(at(s.c.ebx, 0x44))?;
    s.c.edx = s.shl(s.c.edx, 2);
    s.c.eax = s.r32(ix(s.c.eax, s.c.edx, 1, 8))?;
    s.push(s.c.esi)?;
    s.c.esi = low16(s.c.esi, sx8(s.r8(at(s.c.eax, 0x212))?));
    s.push(s.c.edi)?;
    s.c.edi = sx16(s.r16(at(s.c.eax, 0x346))?);
    s.c.edi = s.add(s.c.edi, s.c.eax);
    s.c.ecx = s.logic(NONE);
    s.cmp(s.c.esi, NONE, 16);
    if !s.zero() {
        s.c.ecx = sx16(s.c.esi);
        s.c.ecx = s.r32(ix(s.c.eax, s.c.ecx, 4, 0x218))?;
    }
    s.c.eax = low8(s.c.eax, s.test(0, 8));
    s.cmp(s.c.ecx, NONE, 32);
    let empty = s.zero();
    s.w8(s.sp(0x38), 1)?;
    s.w8(s.sp(0x13), s.c.eax)?;
    if !empty {
        request_weapon(s)?;
    }
    request_checks(s)
}

/// `0e9f29`: a weapon can forbid the melee.
fn request_weapon(s: &mut Op) -> super::cpu::Fault {
    s.c.esi = s.r32(TAGS)?;
    s.c.ecx = s.logic(s.c.ecx & 0xffff);
    s.c.eax = ix(s.c.ecx, s.c.ecx, 2, 0);
    s.c.ecx = s.r32(at(s.c.ebx, 0x44))?;
    s.c.eax = s.r32(ix(s.c.ecx, s.c.eax, 4, 8))?;
    s.c.ecx = s.r32(s.c.eax)?;
    s.c.ecx = s.logic(s.c.ecx & 0xffff);
    s.c.ecx = s.shl(s.c.ecx, 4);
    s.c.ecx = s.r32(ix(s.c.ecx, s.c.esi, 1, 8))?;
    s.c.ecx = s.r32(at(s.c.ecx, 0x12c))?;
    s.c.ecx = s.shr(s.c.ecx, 9, 32);
    s.test(s.c.ecx & 1, 8);
    let mut forbidden = !s.zero();
    if !forbidden {
        s.c.eax = low8(s.c.eax, s.r8(at(s.c.eax, 0x20c))?);
        s.cmp(s.c.eax, 1, 8);
        forbidden = s.zero();
    }
    if !forbidden {
        s.cmp(s.c.eax, 2, 8);
        forbidden = s.zero();
    }
    if forbidden {
        s.w8(s.sp(0x38), 0)?;
    }
    s.c.eax = low8(s.c.eax, s.r8(s.sp(0x13))?);
    Ok(())
}

/// `0e9f73`.
fn request_checks(s: &mut Op) -> Exit {
    s.c.ecx = s.r32(at(s.c.ebx, 0x44))?;
    s.c.edx = s.r32(ix(s.c.ecx, s.c.edx, 1, 8))?;
    s.c.ecx = s.r32(at(s.c.edx, 0x134))?;
    s.c.ecx = s.shr(s.c.ecx, 0x19, 32);
    s.test(s.c.ecx & 1, 8);
    let mut forbidden = !s.zero();
    if !forbidden {
        s.c.ecx = sx16(s.r16(at(s.c.edx, 0x346))?);
        s.c.ecx = s.r32(ix(s.c.ecx, s.c.edx, 1, 4))?;
        s.c.ecx = s.shr(s.c.ecx, 0x16, 32);
        s.test(s.c.ecx & 1, 8);
        forbidden = !s.zero();
    }
    if forbidden {
        s.w8(s.sp(0x38), 0)?;
    }
    s.c.ecx = sx16(s.r16(at(s.c.edx, 0x346))?);
    s.c.edx = s.r32(ix(s.c.ecx, s.c.edx, 1, 4))?;
    s.c.edx = s.shr(s.c.edx, 0x1b, 32);
    s.test(s.c.edx & 1, 8);
    if !s.zero() {
        s.c.ecx = low8(s.c.ecx, s.r8(at(s.c.edi, 0x34))?);
        s.cmp(s.c.ecx, 0xff, 8);
        if s.zero() {
            return requested(s);
        }
        let ticks = s.r8(at(s.c.edi, 0x32))?;
        s.cmp(ticks, s.c.ecx, 8);
        if s.less() {
            return requested(s);
        }
    }
    s.c.ecx = low8(s.c.ecx, s.r8(s.sp(0x38))?);
    s.test(s.c.ecx, 8);
    if s.zero() {
        return requested(s);
    }
    s.stop_action(8, s.c.ebp, 0x000e_9fe0)
}

/// `0ea07b`.
fn requested(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.release(0x24);
    s.ret(8)
}

pub(super) fn request_resume(s: &mut Op, pc: u32) -> Exit {
    let unit = s.c.ebp;
    match pc {
        0x000e_9fe0 => s.stop_action(0x12, unit, 0x000e_9fec),
        0x000e_9fec => s.stop_action(0, unit, 0x000e_9ff5),
        0x000e_9ff5 => s.stop_action(0x0a, unit, 0x000e_a001),
        0x000e_a001 => {
            s.c.eax = s.logic(0);
            for word in 0..8 {
                s.w32(s.sp(0x14 + 4 * word), s.c.eax)?;
            }
            s.c.edi = s.sp(0x14);
            s.c.eax = s.c.ebp;
            s.w32(s.sp(0x14), 0x13)?;
            s.call(0x000e_6900, 0x000e_a036)
        }
        0x000e_a036 => {
            s.push(0)?;
            s.c.eax = s.c.ebp;
            s.call(C86E0, 0x000e_a03f)
        }
        0x000e_a03f => {
            s.c.esi = s.r32(s.sp(0x3c))?;
            s.c.edx = s.r32(at(s.c.esi, 8))?;
            s.c.eax = sx16(s.r16(at(s.c.esi, 4))?);
            s.c.ecx = s.logic(0);
            s.c.ecx = low8(s.c.ecx, s.r8(at(s.c.esi, 6))?);
            s.pushes(&[s.c.ecx, s.c.edx, s.c.eax, s.c.ebp])?;
            s.call(0x000e_9a20, 0x000e_a058)
        }
        0x000e_a058 => {
            s.test(s.c.eax, 8);
            if s.zero() {
                s.c.eax = low8(s.c.eax, s.r8(s.sp(0x13))?);
                return requested(s);
            }
            s.c.ecx = sx16(s.r16(at(s.c.esi, 4))?);
            s.c.edx = s.r32(at(s.c.esi, 8))?;
            s.pushes(&[s.c.ecx, s.c.edx, s.c.ebp])?;
            s.call(0x000a_8cf0, 0x000e_a06b)
        }
        _ => {
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.c.eax = low8(s.c.eax, 1);
            s.c.ebx = s.pop()?;
            s.release(0x24);
            s.ret(8)
        }
    }
}
