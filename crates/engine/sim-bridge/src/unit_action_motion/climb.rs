//! Getting over and off things: the ladder hoist (`eb5d0`), the vault
//! (`eb7e0`), the settle onto a surface (`eb960`), the mantles up and down
//! (`ebb40`, `ebd30`), the dismount (`ec9a0`) and the ground probe
//! (`ecdc0`).

use super::cpu::{Exit, GAME_TIME, NONE, OBJECTS, Op, at, ix, low8, low16, sx8, sx16};

const B9DD0: u32 = 0x000b_9dd0;
const BA160: u32 = 0x000b_a160;
const C0D0: u32 = 0x000e_c0d0;
const E56F0: u32 = 0x000e_56f0;
const E090: u32 = 0x000e_e090;
const FA1A0: u32 = 0x000f_a1a0;
/// The global up vector's address.
const UP: u32 = 0x0046_87b0;
const ZERO: u32 = 0x0045_dbd8;

// ---- 0eb5d0 ----

pub(super) fn hoist(s: &mut Op) -> Exit {
    s.reserve(0x78);
    s.push(s.c.ebx)?;
    s.c.ebx = s.r32(s.sp(0x80))?;
    s.push(s.c.ebp)?;
    s.c.eax = s.c.ebx;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.ebp = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.eax = s.r32(OBJECTS)?;
    s.pushes(&[s.c.esi, s.c.edi])?;
    s.c.edi = s.r32(at(s.c.eax, 0x44))?;
    s.c.ebp = s.shl(s.c.ebp, 2);
    s.c.esi = s.r32(ix(s.c.edi, s.c.ebp, 1, 8))?;
    s.c.eax = low8(s.c.eax, s.r8(at(s.c.esi, 0xaa))?);
    s.c.ecx = low8(s.c.ecx, s.test(0, 8));
    s.cmp(s.c.eax, 1, 8);
    if !s.zero() {
        s.c.edi = s.pop()?;
        s.c.esi = s.pop()?;
        s.c.ebp = s.pop()?;
        s.c.eax = low8(s.c.eax, s.c.ecx);
        return hoist_end(s);
    }
    s.c.eax = s.c.ebx;
    s.call(0x000f_5dc0, 0x000e_b60e)
}

fn hoist_end(s: &mut Op) -> Exit {
    s.c.ebx = s.pop()?;
    s.release(0x78);
    s.ret(8)
}

pub(super) fn hoist_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_b60e => hoist_start(s),
        0x000e_b69d => {
            s.c.edi = s.c.eax;
            s.c.eax = s.r32(s.sp(0x10))?;
            s.c.ecx = s.sp(0x54);
            s.push(s.c.ecx)?;
            s.c.edi = s.add(s.c.edi, 0x28);
            s.call(BA160, 0x000e_b6b0)
        }
        0x000e_b6b0 => hoist_side(s),
        _ => hoist_store(s),
    }
}

fn hoist_start(s: &mut Op) -> Exit {
    s.test(s.c.eax, 8);
    if s.zero() {
        s.c.edi = s.pop()?;
        s.c.esi = s.pop()?;
        s.c.ebp = s.pop()?;
        s.c.eax = low8(s.c.eax, s.test(0, 8));
        return hoist_end(s);
    }
    s.c.ecx = s.r32(s.sp(0x90))?;
    s.c.ecx = s.r32(at(s.c.ecx, 4))?;
    s.cmp(s.c.ecx, NONE, 32);
    s.w32(s.sp(0x10), s.c.ecx)?;
    if !s.zero() {
        s.c.eax = s.c.ecx;
        s.c.eax = s.logic(s.c.eax & 0xffff);
        s.c.edx = ix(s.c.eax, s.c.eax, 2, 0);
        s.c.edi = s.r32(ix(s.c.edi, s.c.edx, 4, 8))?;
        s.c.eax = s.r32(GAME_TIME)?;
        s.w32(at(s.c.edi, 0x250), s.c.ebx)?;
        s.c.edx = s.r32(at(s.c.eax, 8))?;
        s.w32(at(s.c.edi, 0x254), s.c.edx)?;
    }
    s.fld(0x000e_b64b, 0x146, at(s.c.esi, 0x78))?;
    s.fabs(0x000e_b64e)?;
    s.fld(0x000e_b650, 0x105, 0x0045_e22c)?;
    s.fxch(0x000e_b656)?;
    s.fcomip(0x000e_b658)?;
    s.fdrop(0x000e_b65a)?;
    if s.above() {
        // Upright: the side comes from which way the unit faces.
        s.c.xmm[0] = [0; 16];
        let z = s.r32(at(s.c.esi, 0x78))?;
        s.comiss(0x000e_b661, 0, z)?;
        s.c.eax = if s.above() { 1 } else { s.logic(0) };
        s.c.eax = low8(s.c.eax, s.add8(s.c.eax, 3));
        s.w8(at(s.c.esi, 0x34d), s.c.eax)?;
        return hoist_mark(s);
    }
    s.cmp(s.c.ecx, NONE, 32);
    if s.zero() {
        s.w8(at(s.c.esi, 0x34d), 1)?;
        return hoist_mark(s);
    }
    s.c.eax = s.sp(0x20);
    s.push(s.c.eax)?;
    s.c.eax = s.c.ebx;
    s.call(BA160, 0x000e_b69d)
}

fn hoist_side(s: &mut Op) -> Exit {
    s.load(0, s.c.edi)?;
    let other = s.r32(at(s.c.eax, 0x28))?;
    s.ss(0x000e_b6b4, simd::subss, 0, other)?;
    s.load(1, at(s.c.edi, 4))?;
    let other = s.r32(at(s.c.eax, 0x2c))?;
    s.ss(0x000e_b6be, simd::subss, 1, other)?;
    s.load(2, at(s.c.edi, 8))?;
    let other = s.r32(at(s.c.eax, 0x30))?;
    s.ss(0x000e_b6c8, simd::subss, 2, other)?;
    s.c.eax = s.add(s.c.eax, 0x28);
    s.c.eax = s.r32(UP)?;
    s.load(3, s.c.eax)?;
    s.load(4, at(s.c.eax, 4))?;
    s.ss(0x000e_b6de, simd::mulss, 4, s.low(0))?;
    s.ss(0x000e_b6e2, simd::mulss, 3, s.low(1))?;
    s.ss(0x000e_b6e6, simd::subss, 3, s.low(4))?;
    s.load(4, at(s.c.eax, 8))?;
    s.ss(0x000e_b6ef, simd::mulss, 4, s.low(0))?;
    s.load(0, s.c.eax)?;
    s.ss(0x000e_b6f7, simd::mulss, 0, s.low(2))?;
    s.ss(0x000e_b6fb, simd::subss, 4, s.low(0))?;
    s.load(0, at(s.c.eax, 4))?;
    s.ss(0x000e_b704, simd::mulss, 0, s.low(2))?;
    s.load(2, at(s.c.eax, 8))?;
    s.ss(0x000e_b70d, simd::mulss, 2, s.low(1))?;
    s.load(1, at(s.c.esi, 0x74))?;
    s.ss(0x000e_b716, simd::subss, 0, s.low(2))?;
    s.load(2, at(s.c.esi, 0x78))?;
    s.ss(0x000e_b71f, simd::mulss, 2, s.low(3))?;
    s.ss(0x000e_b723, simd::mulss, 1, s.low(4))?;
    s.ss(0x000e_b727, simd::addss, 1, s.low(2))?;
    s.load(2, at(s.c.esi, 0x70))?;
    s.ss(0x000e_b730, simd::mulss, 2, s.low(0))?;
    s.ss(0x000e_b734, simd::addss, 1, s.low(2))?;
    let zero = s.r32(ZERO)?;
    s.comiss(0x000e_b738, 1, zero)?;
    s.c.eax = if s.above() { 1 } else { s.logic(0) };
    s.c.eax = low8(s.c.eax, s.step(s.c.eax & 0xff, false, 8));
    s.w8(at(s.c.esi, 0x34d), s.c.eax)?;
    hoist_mark(s)
}

/// `0eb763`.
fn hoist_mark(s: &mut Op) -> Exit {
    s.modify8(at(s.c.esi, 0x348), |v| v | 0x40)?;
    s.c.eax = s.r32(s.sp(0x90))?;
    s.c.edx = s.sp(0x14);
    s.w8(at(s.c.esi, 0x34e), 0)?;
    s.c.ecx = s.r32(at(s.c.eax, 4))?;
    s.pushes(&[s.c.edx, s.c.ecx])?;
    s.call(0x000d_66d0, 0x000e_b786)
}

fn hoist_store(s: &mut Op) -> Exit {
    s.c.edx = s.r32(OBJECTS)?;
    s.c.eax = s.r32(at(s.c.edx, 0x44))?;
    s.c.eax = s.r32(ix(s.c.eax, s.c.ebp, 1, 8))?;
    s.c.ecx = s.r32(s.sp(0x18))?;
    s.w32(at(s.c.eax, 0xc8), s.c.ecx)?;
    s.c.edx = s.r32(s.sp(0x14))?;
    s.c.edi = s.pop()?;
    s.w32(at(s.c.eax, 0xc4), s.c.edx)?;
    s.c.ecx = low16(s.c.ecx, s.r16(s.sp(0x18))?);
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.w16(at(s.c.eax, 0xc2), s.c.ecx)?;
    s.c.eax = low8(s.c.eax, 1);
    hoist_end(s)
}

// ---- 0eb7e0 ----

pub(super) fn vault(s: &mut Op) -> Exit {
    s.reserve(0x0c);
    s.push(s.c.ebx)?;
    s.c.ebx = s.r32(s.sp(0x14))?;
    s.c.eax = s.c.ebx;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.push(s.c.ebp)?;
    s.c.ebp = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.eax = s.r32(OBJECTS)?;
    s.c.ecx = s.r32(at(s.c.eax, 0x44))?;
    s.c.ebp = s.shl(s.c.ebp, 2);
    s.c.eax = s.r32(ix(s.c.ecx, s.c.ebp, 1, 8))?;
    s.c.ecx = s.r32(at(s.c.eax, 0x14))?;
    s.push(s.c.esi)?;
    s.c.esi = sx16(s.r16(at(s.c.eax, 0x346))?);
    s.c.edx = low8(s.c.edx, s.test(0, 8));
    s.c.esi = s.add(s.c.esi, s.c.eax);
    s.cmp(s.c.ecx, NONE, 32);
    if !s.zero() {
        s.c.esi = s.pop()?;
        s.c.ebp = s.pop()?;
        s.c.eax = low8(s.c.eax, s.c.edx);
        return vault_end(s);
    }
    s.push(s.c.edi)?;
    s.c.edi = s.r32(s.sp(0x24))?;
    s.c.eax = low8(s.c.eax, s.r8(at(s.c.edi, 0x18))?);
    s.test(s.c.eax, 8);
    if s.zero() {
        return vault_seat(s);
    }
    s.load(0, at(s.c.edi, 0x10))?;
    s.store(s.sp(0x10), 0)?;
    s.load(0, at(s.c.edi, 0x14))?;
    s.store(s.sp(0x14), 0)?;
    s.c.xmm[0] = [0; 16];
    s.c.eax = s.c.ebx;
    s.store(s.sp(0x18), 0)?;
    s.call(0x000b_9a50, 0x000e_b850)
}

fn vault_end(s: &mut Op) -> Exit {
    s.c.ebx = s.pop()?;
    s.release(0x0c);
    s.ret(8)
}

/// Pops the three the body pushed, then sets `al`.
fn vault_leave(s: &mut Op, al: u32) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.eax = low8(s.c.eax, al);
    vault_end(s)
}

/// `0eb8b3`: the seat form, once for each seat.
fn vault_seat(s: &mut Op) -> Exit {
    s.c.eax = s.r32(s.c.edi)?;
    s.c.ecx = s.c.eax;
    s.c.ecx = s.logic(s.c.ecx & 0x1f);
    s.c.ebp = 1;
    s.c.ebp = s.shl(s.c.ebp, s.c.ecx);
    s.c.eax = s.sar(s.c.eax, 5);
    let done = s.r32(ix(s.c.esi, s.c.eax, 4, 4))?;
    s.logic(done & s.c.ebp);
    if !s.zero() {
        return vault_leave(s, s.c.edx);
    }
    s.load(0, at(s.c.edi, 0x10))?;
    s.c.eax = s.sp(0x10);
    s.push(s.c.eax)?;
    s.c.ecx = at(s.c.edi, 4);
    s.push(s.c.ecx)?;
    s.store(s.sp(0x18), 0)?;
    s.load(0, at(s.c.edi, 0x14))?;
    s.push(0x0600_00cc)?;
    s.store(s.sp(0x20), 0)?;
    s.c.xmm[0] = [0; 16];
    s.push(1)?;
    s.c.eax = 0x0500_00cb;
    s.c.ecx = s.c.ebx;
    s.store(s.sp(0x28), 0)?;
    s.call(E090, 0x000e_b905)
}

pub(super) fn vault_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_b850 => {
            s.c.eax = s.sp(0x10);
            s.call(0x0003_0bf0, 0x000e_b859)
        }
        0x000e_b859 => {
            let zero = s.r32(ZERO)?;
            s.comiss(0x000e_b859, 0, zero)?;
            if !s.above() {
                return vault_apply(s);
            }
            s.c.edx = s.r32(UP)?;
            s.pushes(&[0, 0, s.c.ebx])?;
            s.c.ecx = s.sp(0x1c);
            s.c.eax = s.logic(0);
            s.call(0x000b_75a0, 0x000e_b878)
        }
        0x000e_b878 => vault_apply(s),
        0x000e_b883 => vault_clear(s),
        _ => vault_seated(s),
    }
}

fn vault_apply(s: &mut Op) -> Exit {
    s.c.edi = s.add(s.c.edi, 4);
    s.push(s.c.edi)?;
    s.c.esi = s.c.ebx;
    s.call(E56F0, 0x000e_b883)
}

fn vault_clear(s: &mut Op) -> Exit {
    s.c.edx = s.r32(OBJECTS)?;
    s.c.eax = s.r32(at(s.c.edx, 0x44))?;
    s.c.ebp = s.r32(ix(s.c.eax, s.c.ebp, 1, 8))?;
    s.c.eax = sx16(s.r16(at(s.c.ebp, 0x346))?);
    s.c.eax = s.add(s.c.eax, s.c.ebp);
    s.c.edx = at(s.c.eax, 4);
    s.c.edi = s.pop()?;
    s.c.ecx = s.logic(0);
    s.w32(s.c.edx, s.c.ecx)?;
    s.c.esi = s.pop()?;
    s.w32(at(s.c.edx, 4), s.c.ecx)?;
    s.c.ebp = s.pop()?;
    s.w16(at(s.c.eax, 0x36), s.c.ecx)?;
    s.c.eax = low8(s.c.eax, 1);
    vault_end(s)
}

/// `0eb905`: marks the seat done once the request is taken.
fn vault_seated(s: &mut Op) -> Exit {
    s.test(s.c.eax, 8);
    if s.zero() {
        s.c.edi = s.pop()?;
        s.c.esi = s.pop()?;
        s.c.ebp = s.pop()?;
        s.c.eax = low8(s.c.eax, s.test(0, 8));
        return vault_end(s);
    }
    s.c.ecx = s.r32(s.c.edi)?;
    s.c.edx = s.c.ecx;
    s.c.edx = s.sar(s.c.edx, 5);
    s.c.eax = ix(s.c.esi, s.c.edx, 4, 4);
    s.c.ecx = s.logic(s.c.ecx & 0x1f);
    s.c.edx = 1;
    s.c.edx = s.shl(s.c.edx, s.c.ecx);
    s.c.ecx = s.r32(s.c.eax)?;
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ecx = s.logic(s.c.ecx | s.c.edx);
    s.c.ebp = s.pop()?;
    s.w32(s.c.eax, s.c.ecx)?;
    s.c.eax = low8(s.c.eax, 1);
    vault_end(s)
}

// ---- 0eb960 ----

pub(super) fn settle(s: &mut Op) -> Exit {
    s.reserve(0x148);
    s.pushes(&[s.c.ebx, s.c.ebp])?;
    s.c.ebp = s.r32(s.sp(0x154))?;
    s.c.eax = s.c.ebp;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.push(s.c.esi)?;
    s.c.ebx = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.eax = s.r32(OBJECTS)?;
    s.c.ecx = s.r32(at(s.c.eax, 0x44))?;
    s.push(s.c.edi)?;
    s.c.ebx = s.shl(s.c.ebx, 2);
    s.c.eax = s.r32(ix(s.c.ecx, s.c.ebx, 1, 8))?;
    s.c.esi = sx16(s.r16(at(s.c.eax, 0x116))?);
    s.pushes(&[0x0400_000c, 0x0500_00cb])?;
    s.c.esi = s.add(s.c.esi, s.c.eax);
    s.c.ecx = 0x0d;
    s.c.edi = s.sp(0x5c);
    s.push(s.c.ebp)?;
    s.rep_movsd()?;
    s.call(C0D0, 0x000e_b9ae)
}

fn settled(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.release(0x148);
    s.ret(8)
}

pub(super) fn settle_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_b9ae => {
            s.c.edx = s.sp(0x20);
            s.pushes(&[s.c.edx, 3, 0x0400_000c, 0x0500_00cb])?;
            s.c.eax = low8(s.c.eax, s.test(0, 8));
            s.c.ecx = s.c.ebp;
            s.call(0x0010_f9b0, 0x000e_b9c8)
        }
        0x000e_b9c8 => {
            s.test(s.c.eax, 8);
            if s.zero() {
                return settled(s);
            }
            s.c.eax = s.sp(0x88);
            s.c.ecx = s.sp(0x20);
            s.call(0x0014_1590, 0x000e_b9e0)
        }
        0x000e_b9e0 => {
            s.c.eax = s.sp(0xf0);
            s.push(s.c.eax)?;
            s.c.edx = s.sp(0x8c);
            s.c.ecx = s.sp(0x58);
            s.call(0x0014_2a60, 0x000e_b9f8)
        }
        0x000e_b9f8 => {
            s.c.ecx = s.sp(0x118);
            s.push(s.c.ecx)?;
            s.c.esi = s.c.ebp;
            s.call(E56F0, 0x000e_ba07)
        }
        0x000e_ba07 => {
            s.c.edx = s.r32(OBJECTS)?;
            s.c.eax = s.r32(at(s.c.edx, 0x44))?;
            s.c.ebx = s.r32(ix(s.c.eax, s.c.ebx, 1, 8))?;
            s.c.esi = sx16(s.r16(at(s.c.ebx, 0x10e))?);
            s.c.ecx = s.sp(0xbc);
            s.push(s.c.ecx)?;
            s.c.eax = s.c.ebp;
            s.c.esi = s.add(s.c.esi, s.c.ebx);
            s.call(BA160, 0x000e_ba2c)
        }
        0x000e_ba2c => {
            s.c.eax = s.sp(0x124);
            s.c.ecx = s.sp(0xbc);
            s.call(0x0014_1590, 0x000e_ba3f)
        }
        0x000e_ba3f => {
            s.c.edx = s.sp(0x20);
            s.push(s.c.edx)?;
            s.c.edx = s.sp(0x58);
            s.c.ecx = s.sp(0x128);
            s.call(0x0014_2a60, 0x000e_ba54)
        }
        0x000e_ba54 => {
            s.c.ebx = s.sp(0x10);
            s.c.ecx = s.sp(0x24);
            s.call(0x0014_1f60, 0x000e_ba61)
        }
        _ => {
            s.c.ecx = s.r32(s.sp(0x48))?;
            s.c.eax = at(s.c.esi, 0x10);
            s.w32(s.c.eax, s.c.ecx)?;
            s.c.edx = s.r32(s.sp(0x4c))?;
            s.w32(at(s.c.eax, 4), s.c.edx)?;
            s.c.ecx = s.r32(s.sp(0x50))?;
            s.c.edx = s.r32(s.sp(0x10))?;
            s.w32(at(s.c.eax, 8), s.c.ecx)?;
            s.c.eax = s.r32(s.sp(0x14))?;
            s.c.ecx = s.r32(s.sp(0x18))?;
            s.w32(s.c.esi, s.c.edx)?;
            s.c.edx = s.r32(s.sp(0x1c))?;
            s.w32(at(s.c.esi, 4), s.c.eax)?;
            s.w32(at(s.c.esi, 8), s.c.ecx)?;
            s.w32(at(s.c.esi, 0x0c), s.c.edx)?;
            settled(s)
        }
    }
}

// ---- 0ebb40 and 0ebd30 ----

/// What tells the two mantles apart.
struct Mantle {
    /// The posture that skips the given path.
    mode: u32,
    /// The animation the request starts at, one for each request kind.
    start: [u32; 3],
    /// The animations a found ledge may name, in retail's compare order,
    /// and the kind each plays.
    ledge: [(u32, usize); 3],
    push: u32,
    /// The first `mulss` of the mount point transform.
    transform: u32,
    resumes: [u32; 3],
}

const UP_MANTLE: Mantle = Mantle {
    mode: 7,
    start: [0x1100_01b4, 0x1200_01b5, 0x0c00_06c3],
    ledge: [(0x0b00_06c4, 2), (0x1000_0229, 0), (0x1100_022a, 1)],
    push: 6,
    transform: 0x000e_bc55,
    resumes: [0x000e_bbe3, 0x000e_bbf8, 0x000e_bcda],
};

const DOWN_MANTLE: Mantle = Mantle {
    mode: 6,
    start: [0x1000_0229, 0x1100_022a, 0x0b00_06c4],
    ledge: [(0x0c00_06c3, 2), (0x1100_01b4, 0), (0x1200_01b5, 1)],
    push: 7,
    transform: 0x000e_be45,
    resumes: [0x000e_bdd3, 0x000e_bde8, 0x000e_beca],
};

pub(super) fn mantle_up(s: &mut Op) -> Exit {
    mantle(s, &UP_MANTLE)
}

pub(super) fn mantle_down(s: &mut Op) -> Exit {
    mantle(s, &DOWN_MANTLE)
}

pub(super) fn mantle_up_resume(s: &mut Op, pc: u32) -> Exit {
    mantle_resume(s, &UP_MANTLE, pc)
}

pub(super) fn mantle_down_resume(s: &mut Op, pc: u32) -> Exit {
    mantle_resume(s, &DOWN_MANTLE, pc)
}

fn mantle(s: &mut Op, kind: &Mantle) -> Exit {
    s.c.eax = s.r32(OBJECTS)?;
    s.reserve(0x18);
    s.push(s.c.ebx)?;
    s.c.ebx = s.r32(s.sp(0x20))?;
    s.push(s.c.ebp)?;
    s.c.ebp = s.r32(at(s.c.eax, 0x44))?;
    s.c.eax = s.c.ebx;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.ecx = ix(s.c.eax, s.c.eax, 2, 0);
    s.pushes(&[s.c.esi, s.c.edi])?;
    s.c.edi = s.r32(ix(s.c.ebp, s.c.ecx, 4, 8))?;
    s.c.ecx = s.r32(s.sp(0x30))?;
    s.c.eax = low16(s.c.eax, s.r16(at(s.c.ecx, 0x1c))?);
    s.c.edx = low8(s.c.edx, s.test(0, 8));
    s.test(s.c.eax, 16);
    if !s.zero() {
        s.c.esi = sx16(s.r16(at(s.c.edi, 0x346))?);
        let mode = s.r16(ix(s.c.esi, s.c.edi, 1, 0x36))?;
        s.cmp(mode, kind.mode, 16);
        if !s.zero() {
            return mantle_given(s, kind);
        }
    }
    s.c.esi = s.sp(0x1c);
    s.c.eax = s.c.ebx;
    s.call(B9DD0, kind.resumes[1])
}

/// `0ebb7f`: the request names the ledge.
fn mantle_given(s: &mut Op, kind: &Mantle) -> Exit {
    s.c.esi = at(s.c.ecx, 4);
    s.c.edi = s.r32(s.c.esi)?;
    s.w32(s.sp(0x1c), s.c.edi)?;
    s.c.edi = s.r32(at(s.c.esi, 4))?;
    s.c.esi = s.r32(at(s.c.esi, 8))?;
    s.c.ecx = s.add(s.c.ecx, 0x10);
    s.w32(s.sp(0x24), s.c.esi)?;
    s.c.esi = s.r32(s.c.ecx)?;
    s.w32(s.sp(0x10), s.c.esi)?;
    s.c.esi = s.r32(at(s.c.ecx, 4))?;
    s.c.ecx = s.r32(at(s.c.ecx, 8))?;
    s.c.eax = sx16(s.c.eax);
    s.c.eax = s.step(s.c.eax, true, 32);
    s.w32(s.sp(0x20), s.c.edi)?;
    s.w32(s.sp(0x14), s.c.esi)?;
    s.w32(s.sp(0x18), s.c.ecx)?;
    s.c.edi = 0x0500_0049;
    if s.zero() {
        return mantle_play(s, kind, kind.start[0]);
    }
    s.c.eax = s.step(s.c.eax, true, 32);
    if s.zero() {
        return mantle_play(s, kind, kind.start[1]);
    }
    s.c.eax = s.step(s.c.eax, true, 32);
    if !s.zero() {
        s.c.edi = s.pop()?;
        s.c.esi = s.pop()?;
        s.c.ebp = s.pop()?;
        s.c.eax = low8(s.c.eax, s.c.edx);
        return mantle_end(s);
    }
    mantle_play(s, kind, kind.start[2])
}

fn mantle_play(s: &mut Op, kind: &Mantle, animation: u32) -> Exit {
    s.c.eax = animation;
    s.c.edx = s.sp(0x10);
    s.push(s.c.edx)?;
    s.c.ecx = s.sp(0x20);
    s.pushes(&[s.c.ecx, s.c.edi, kind.push])?;
    s.c.ecx = s.c.ebx;
    s.call(E090, kind.resumes[0])
}

fn mantle_end(s: &mut Op) -> Exit {
    s.c.ebx = s.pop()?;
    s.release(0x18);
    s.ret(8)
}

/// `0ebd1b`.
fn mantle_refused(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.eax = low8(s.c.eax, s.test(0, 8));
    mantle_end(s)
}

fn mantle_resume(s: &mut Op, kind: &Mantle, pc: u32) -> Exit {
    if pc == kind.resumes[0] {
        s.c.edi = s.pop()?;
        s.c.esi = s.pop()?;
        s.c.ebp = s.pop()?;
        return mantle_end(s);
    }
    if pc == kind.resumes[1] {
        return mantle_probe(s, kind);
    }
    s.test(s.c.eax, 8);
    if s.zero() {
        return mantle_refused(s);
    }
    s.c.eax = s.r32(s.sp(0x2c))?;
    for (ledge, start) in kind.ledge {
        s.cmp(s.c.eax, ledge, 32);
        if s.zero() {
            return mantle_play(s, kind, kind.start[start]);
        }
    }
    mantle_refused(s)
}

/// `0ebbf8`: finds the ledge from the unit's mount point.
fn mantle_probe(s: &mut Op, kind: &Mantle) -> Exit {
    s.c.eax = s.r32(at(s.c.edi, 0x14))?;
    s.cmp(s.c.eax, NONE, 32);
    if s.zero() {
        s.c.edi = s.add(s.c.edi, 0x70);
        s.c.edx = s.r32(s.c.edi)?;
        s.c.eax = s.r32(at(s.c.edi, 4))?;
        s.c.ecx = s.r32(at(s.c.edi, 8))?;
        s.w32(s.sp(0x10), s.c.edx)?;
        s.w32(s.sp(0x14), s.c.eax)?;
        s.w32(s.sp(0x18), s.c.ecx)?;
    } else {
        s.c.ecx = sx8(s.r8(at(s.c.edi, 0x18))?);
        s.load(1, at(s.c.edi, 0x74))?;
        s.c.ecx = s.imul(s.c.ecx, 0x34);
        s.load(2, at(s.c.edi, 0x78))?;
        s.load(0, at(s.c.edi, 0x70))?;
        s.c.eax = s.logic(s.c.eax & 0xffff);
        s.c.edx = ix(s.c.eax, s.c.eax, 2, 0);
        s.c.ebp = s.r32(ix(s.c.ebp, s.c.edx, 4, 8))?;
        s.c.eax = sx16(s.r16(at(s.c.ebp, 0x116))?);
        s.c.ecx = s.add(s.c.ecx, s.c.ebp);
        s.load(3, ix(s.c.eax, s.c.ecx, 1, 0x1c))?;
        s.load(4, ix(s.c.eax, s.c.ecx, 1, 0x10))?;
        s.c.eax = s.add(s.c.eax, s.c.ecx);
        s.transform(kind.transform, s.sp(0x10))?;
    }
    s.c.edx = s.sp(0x30);
    s.c.esi = s.sp(0x2c);
    s.c.eax = s.c.ebx;
    s.c.edi = 0x0400_000c;
    s.call(0x0010_f630, kind.resumes[2])
}

// ---- 0ec9a0 ----

pub(super) fn dismount(s: &mut Op) -> Exit {
    s.c.eax = s.r32(s.sp(8))?;
    s.c.ecx = low8(s.c.ecx, s.r8(at(s.c.eax, 4))?);
    s.reserve(0x18);
    s.push(s.c.ebx)?;
    s.c.ebx = low8(s.c.ebx, s.test(0, 8));
    s.test(s.c.ecx, 8);
    s.push(s.c.esi)?;
    if !s.zero() {
        s.c.esi = s.r32(s.sp(0x24))?;
        s.pushes(&[
            0,
            0x3e4c_cccd,
            0x0400_000c,
            0x0700_0101,
            0x0700_0101,
            0x0600_0542,
            s.c.esi,
        ])?;
        s.c.eax = s.logic(0);
        return s.call(0x0010_f430, 0x000e_c9d9);
    }
    s.push(s.c.edi)?;
    s.c.edi = s.r32(s.sp(0x28))?;
    s.c.esi = s.sp(0x18);
    s.c.eax = s.c.edi;
    s.call(B9DD0, 0x000e_ca02)
}

fn dismount_end(s: &mut Op) -> Exit {
    s.c.ebx = s.pop()?;
    s.release(0x18);
    s.ret(8)
}

pub(super) fn dismount_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_c9d9 => {
            s.test(s.c.eax, 8);
            if s.zero() {
                s.c.esi = s.pop()?;
                s.c.eax = low8(s.c.eax, s.c.ebx);
                return dismount_end(s);
            }
            s.c.eax = s.c.esi;
            s.call(0x000e_5750, 0x000e_c9e8)
        }
        0x000e_c9e8 => {
            s.c.esi = s.pop()?;
            s.c.eax = low8(s.c.eax, 1);
            dismount_end(s)
        }
        0x000e_ca02 => dismount_probe(s),
        _ => {
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            dismount_end(s)
        }
    }
}

fn dismount_probe(s: &mut Op) -> Exit {
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(at(s.c.ecx, 0x44))?;
    s.c.eax = s.c.edi;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.ecx = s.r32(ix(s.c.edx, s.c.eax, 4, 8))?;
    s.c.eax = s.r32(at(s.c.ecx, 0x14))?;
    s.cmp(s.c.eax, NONE, 32);
    if s.zero() {
        s.c.ecx = s.add(s.c.ecx, 0x70);
        s.c.edx = s.r32(s.c.ecx)?;
        s.c.eax = s.r32(at(s.c.ecx, 4))?;
        s.c.ecx = s.r32(at(s.c.ecx, 8))?;
        s.w32(s.sp(0x0c), s.c.edx)?;
        s.w32(s.sp(0x10), s.c.eax)?;
        s.w32(s.sp(0x14), s.c.ecx)?;
    } else {
        s.c.esi = sx8(s.r8(at(s.c.ecx, 0x18))?);
        s.load(1, at(s.c.ecx, 0x74))?;
        s.c.esi = s.imul(s.c.esi, 0x34);
        s.load(2, at(s.c.ecx, 0x78))?;
        s.load(0, at(s.c.ecx, 0x70))?;
        s.c.eax = s.logic(s.c.eax & 0xffff);
        s.c.eax = ix(s.c.eax, s.c.eax, 2, 0);
        s.c.edx = s.r32(ix(s.c.edx, s.c.eax, 4, 8))?;
        s.c.eax = sx16(s.r16(at(s.c.edx, 0x116))?);
        s.c.esi = s.add(s.c.esi, s.c.edx);
        s.load(3, ix(s.c.eax, s.c.esi, 1, 0x1c))?;
        s.load(4, ix(s.c.eax, s.c.esi, 1, 0x10))?;
        s.c.eax = s.add(s.c.eax, s.c.esi);
        s.transform(0x000e_ca76, s.sp(0x0c))?;
    }
    s.c.ecx = s.sp(0x0c);
    s.push(s.c.ecx)?;
    s.c.edx = s.sp(0x1c);
    s.pushes(&[s.c.edx, 0x0700_0543, 3])?;
    s.c.eax = 0x0600_0542;
    s.c.ecx = s.c.edi;
    s.call(E090, 0x000e_cb04)
}

// ---- 0ecdc0 ----

pub(super) fn ground_probe(s: &mut Op) -> Exit {
    s.reserve(0x1c);
    s.push(s.c.ebp)?;
    s.c.ebp = s.r32(s.sp(0x24))?;
    s.pushes(&[s.c.esi, s.c.edi, 0x0400_000c, 0x0600_0086, s.c.ebp])?;
    s.call(C0D0, 0x000e_cdda)
}

fn probed(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.release(0x1c);
    s.ret(8)
}

pub(super) fn ground_probe_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_cdda => {
            s.c.ecx = s.r32(OBJECTS)?;
            s.c.edx = s.r32(at(s.c.ecx, 0x44))?;
            s.c.eax = s.c.ebp;
            s.c.eax = s.logic(s.c.eax & 0xffff);
            s.c.eax = ix(s.c.eax, s.c.eax, 2, 0);
            s.c.eax = s.r32(ix(s.c.edx, s.c.eax, 4, 8))?;
            s.c.edi = sx16(s.r16(at(s.c.eax, 0x346))?);
            s.c.edi = s.add(s.c.edi, s.c.eax);
            s.c.esi = s.sp(0x1c);
            s.c.eax = s.c.ebp;
            s.call(B9DD0, 0x000e_ce05)
        }
        0x000e_ce05 => {
            s.pushes(&[0, 0, 0, 0])?;
            s.c.eax = s.sp(0x1c);
            s.pushes(&[s.c.eax, 0, 0, 0])?;
            s.c.ecx = s.sp(0x4c);
            s.pushes(&[s.c.ecx, 0x3f80_0000])?;
            s.c.edi = s.add(s.c.edi, 0x20);
            s.push(0x3f80_0000)?;
            s.c.esi = s.sp(0x3c);
            s.c.eax = s.c.edi;
            s.c.ecx = s.sp(0x48);
            s.call(FA1A0, 0x000e_ce39)
        }
        0x000e_ce39 => {
            s.fld(0x000e_ce39, 0x144, s.sp(0x2c))?;
            s.push(0)?;
            s.fadd(0x000e_ce3f, 0x005, 0x0045_dc7c)?;
            s.pushes(&[0, 0, 0])?;
            s.c.edx = s.sp(0x1c);
            s.fstp(0x000e_ce4f, 0x15c, s.sp(0x3c))?;
            s.c.eax = s.r32(s.sp(0x3c))?;
            s.pushes(&[s.c.edx, 0, 0, 0, 0, 0x3f80_0000, s.c.eax])?;
            s.c.eax = s.c.edi;
            s.c.ecx = s.sp(0x48);
            s.call(FA1A0, 0x000e_ce71)
        }
        0x000e_ce71 => ground_scale(s),
        0x000e_cebd => {
            s.pushes(&[1, s.c.edi])?;
            s.c.ebx = s.c.esi;
            s.c.eax = s.c.ebp;
            s.call(0x001c_4b00, 0x000e_cec9)
        }
        0x000e_cec9 => ground_moving(s),
        0x000e_cf0a => {
            s.c.eax = s.c.ebp;
            s.call(0x000b_7360, 0x000e_cf11)
        }
        0x000e_cf11 => {
            s.c.eax = s.c.ebp;
            s.call(0x000b_ba20, 0x000e_cf18)
        }
        _ => probed(s),
    }
}

fn ground_scale(s: &mut Op) -> Exit {
    s.test(s.c.eax, 8);
    if s.zero() {
        return probed(s);
    }
    s.load(1, s.sp(0x0c))?;
    s.load(0, s.sp(0x10))?;
    s.ss(0x000e_ce85, simd::mulss, 0, s.low(1))?;
    s.store(s.sp(0x10), 0)?;
    s.load(0, s.sp(0x14))?;
    s.ss(0x000e_ce95, simd::mulss, 0, s.low(1))?;
    s.store(s.sp(0x14), 0)?;
    s.load(0, s.sp(0x18))?;
    s.push(s.c.ebx)?;
    s.ss(0x000e_cea6, simd::mulss, 0, s.low(1))?;
    s.push(0)?;
    s.c.edi = s.logic(0);
    s.c.ecx = s.c.esi;
    s.c.eax = s.c.ebp;
    s.store(s.sp(0x20), 0)?;
    s.call(0x000b_7740, 0x000e_cebd)
}

/// `0ecec9`: a unit still moving is woken.
fn ground_moving(s: &mut Op) -> Exit {
    s.load(0, s.sp(0x1c))?;
    s.c.xmm[1] = s.c.xmm[0];
    s.ss(0x000e_ced2, simd::mulss, 1, s.low(0))?;
    s.load(0, s.sp(0x14))?;
    s.c.xmm[2] = s.c.xmm[0];
    s.ss(0x000e_cedf, simd::mulss, 2, s.low(0))?;
    s.load(0, s.sp(0x18))?;
    s.ss(0x000e_cee9, simd::addss, 1, s.low(2))?;
    s.c.xmm[2] = s.c.xmm[0];
    s.ss(0x000e_cef0, simd::mulss, 2, s.low(0))?;
    s.ss(0x000e_cef4, simd::addss, 1, s.low(2))?;
    let least = s.r32(0x0045_dbdc)?;
    s.comiss(0x000e_cef8, 1, least)?;
    s.c.ebx = s.pop()?;
    if !s.above() {
        return probed(s);
    }
    s.push(s.c.ebp)?;
    s.c.edx = low8(s.c.edx, s.test(0, 8));
    s.call(0x000b_9b90, 0x000e_cf0a)
}
