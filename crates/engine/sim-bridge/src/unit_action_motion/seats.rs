//! Seats and what a unit holds: ejecting (`ea8e0`, `eac90`), boarding from a
//! flip (`eb090`), leaving (`eb3c0`), and picking up, swapping and dropping
//! weapons (`e9000`, `e9190`, `e8de0`).

use super::cpu::{Exit, GAME_TIME, NONE, OBJECTS, Op, TAGS, at, ix, low8, low16, sx8, sx16};
use runtime::TransferAbi;

const PLAYERS: u32 = 0x004e_8c24;
const BADC0: u32 = 0x000b_adc0;
const CC810: u32 = 0x000c_c810;
const CD0C0: u32 = 0x000c_d0c0;
const E8720: u32 = 0x000e_8720;

// ---- 0ea8e0: putting a unit out of its seat ----

pub(super) fn eject(s: &mut Op) -> Exit {
    s.reserve(0x14);
    s.pushes(&[s.c.ebx, s.c.ebp, s.c.esi])?;
    s.c.esi = s.c.eax;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.push(s.c.edi)?;
    s.c.edi = ix(0, s.c.eax, 3, 0);
    s.c.eax = s.r32(OBJECTS)?;
    s.c.ecx = s.r32(at(s.c.eax, 0x44))?;
    s.c.edi = s.shl(s.c.edi, 2);
    s.c.ebp = s.r32(ix(s.c.ecx, s.c.edi, 1, 8))?;
    s.c.ecx = low8(s.c.ecx, s.r8(at(s.c.ebp, 0xaa))?);
    s.c.ebx = s.r32(at(s.c.ebp, 0x14))?;
    s.c.eax = 1;
    s.c.eax = s.shl(s.c.eax, s.c.ecx);
    s.c.edx = s.logic(NONE);
    s.w32(s.sp(0x20), s.c.ebx)?;
    s.c.eax = s.shr(s.c.eax, 1, 32);
    s.c.eax = low8(s.c.eax, s.test(s.c.eax & 1, 8));
    s.cmp(s.c.ebx, s.c.edx, 32);
    s.w8(s.sp(0x13), s.c.eax)?;
    if s.zero() {
        return ejected(s);
    }
    s.c.ecx = low16(s.c.ecx, s.r16(at(s.c.ebp, 0x1fc))?);
    s.cmp(s.c.ecx, s.c.edx, 16);
    if s.zero() {
        return ejected(s);
    }
    s.test(s.c.eax, 8);
    let keeps = !s.zero();
    s.c.ecx = sx16(s.c.ecx);
    s.w32(s.sp(0x18), s.c.ecx)?;
    s.w32(s.sp(0x14), s.c.edx)?;
    s.w32(s.sp(0x1c), s.c.edx)?;
    if keeps {
        return unmount(s);
    }
    s.push(1)?;
    s.c.edx = low8(s.c.edx, s.test(0, 8));
    s.c.eax = s.c.esi;
    s.call(0x0010_eef0, 0x000e_a955)
}

fn unmount(s: &mut Op) -> Exit {
    s.c.edx = s.r32(s.sp(0x18))?;
    s.pushes(&[0, 0])?;
    s.c.eax = s.c.ebx;
    s.call(0x000d_12b0, 0x000e_a97e)
}

fn ejected(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.release(0x14);
    s.ret(4)
}

pub(super) fn eject_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_a955 => {
            s.w32(s.sp(0x14), s.c.eax)?;
            s.c.eax = low8(s.c.eax, s.r8(s.sp(0x28))?);
            s.cmp(0, s.c.eax, 8);
            s.c.eax = low8(s.c.eax, 0u32.wrapping_sub(s.c.eax));
            let borrow = u32::from(s.below());
            // `sbb eax,eax`: the `and` sets the flags over it.
            s.c.eax = 0u32.wrapping_sub(borrow);
            s.c.eax = s.logic(s.c.eax & 0xfbff_ffee);
            s.c.eax = s.add(s.c.eax, 0x0800_001e);
            s.w32(s.sp(0x1c), s.c.eax)?;
            unmount(s)
        }
        0x000e_a97e => {
            s.c.edx = s.r32(GAME_TIME)?;
            s.w32(at(s.c.ebp, 0x250), s.c.ebx)?;
            s.c.eax = s.r32(at(s.c.edx, 8))?;
            s.c.ebx = s.c.esi;
            s.w32(at(s.c.ebp, 0x254), s.c.eax)?;
            s.w16(at(s.c.ebp, 0x1fc), 0xffff)?;
            s.call(0x000b_9a90, 0x000e_a9a3)
        }
        0x000e_a9a3 => {
            s.push(s.c.esi)?;
            s.c.edx = low8(s.c.edx, s.test(0, 8));
            s.call(0x000b_9b90, 0x000e_a9ab)
        }
        0x000e_a9ab => {
            s.c.ebx = s.r32(OBJECTS)?;
            s.c.ecx = s.r32(at(s.c.ebx, 0x44))?;
            s.c.eax = s.r32(ix(s.c.ecx, s.c.edi, 1, 8))?;
            let flags = s.r8(at(s.c.eax, 4))?;
            s.test(flags & 1, 8);
            if s.zero() {
                return networked(s);
            }
            s.modify32(at(s.c.eax, 4), |v| v & !1)?;
            s.c.eax = s.c.esi;
            s.call(0x000b_9d20, 0x000e_a9c9)
        }
        0x000e_a9c9 => {
            s.test(s.c.eax, 8);
            if s.zero() {
                return s.call(0x000b_8b70, 0x000e_a9e0);
            }
            s.pushes(&[0, 0, 1, 0, s.c.esi])?;
            s.call(0x000b_ef30, 0x000e_a9db)
        }
        0x000e_a9db => s.call(0x000b_8b70, 0x000e_a9e0),
        0x000e_a9e0 => networked(s),
        0x000e_a9fd => dropping(s),
        0x000e_aa1b => {
            s.cmp(s.c.eax, NONE, 32);
            let empty = s.zero();
            s.c.edi = s.r32(s.sp(0x14))?;
            if !empty {
                return reseat(s);
            }
            s.pushes(&[0, s.c.eax, s.c.edi, s.c.esi])?;
            s.call(0x000c_deb0, 0x000e_aa2e)
        }
        0x000e_aa2e => {
            s.pushes(&[0, 0, s.c.edi])?;
            s.w8(at(s.c.ebp, 0x216), s.c.eax)?;
            s.push(s.c.esi)?;
            s.c.eax = low8(s.c.eax, 1);
            s.call(E8720, 0x000e_aa41)
        }
        0x000e_aa41 => reseat(s),
        0x000e_aa4d => {
            s.c.edi = s.r32(s.sp(0x20))?;
            s.push(s.c.edi)?;
            s.call(CC810, 0x000e_aa57)
        }
        0x000e_aa57 => {
            s.c.eax = low8(s.c.eax, s.r8(s.sp(0x13))?);
            s.test(s.c.eax, 8);
            if !s.zero() {
                return leave_vehicle(s);
            }
            s.c.eax = low8(s.c.eax, s.r8(at(s.c.ebp, 0xaa))?);
            s.test(s.c.eax, 8);
            if !s.zero() {
                return leave_vehicle(s);
            }
            s.push(s.c.edi)?;
            s.c.edi = s.c.esi;
            s.call(0x000e_0070, 0x000e_aa71)
        }
        0x000e_aa71 => {
            s.c.edi = s.r32(s.sp(0x20))?;
            leave_vehicle(s)
        }
        0x000e_aa7b => {
            s.c.ebx = s.r32(at(s.c.ebp, 0x12c))?;
            s.cmp(s.c.ebx, NONE, 32);
            if s.zero() {
                return leave_passenger(s);
            }
            s.c.eax = s.r32(s.sp(0x18))?;
            s.pushes(&[s.c.eax, s.c.edi])?;
            s.call(0x001b_ba70, 0x000e_aa91)
        }
        0x000e_aa91 => leave_passenger(s),
        0x000e_aaaa => released(s),
        0x000e_aab2 => {
            s.c.eax = s.c.esi;
            s.call(0x000d_1000, 0x000e_aab9)
        }
        _ => ejected(s),
    }
}

/// From `0ea9e0`: the network flag of the unit's own record.
fn networked(s: &mut Op) -> Exit {
    s.c.edx = s.r32(at(s.c.ebx, 0x44))?;
    s.c.eax = s.r32(ix(s.c.edx, s.c.edi, 1, 8))?;
    s.c.eax = s.r32(at(s.c.eax, 0xd4))?;
    s.cmp(s.c.eax, NONE, 32);
    if !s.zero() {
        s.pushes(&[0x800, s.c.eax])?;
        return s.call(0x000b_58c0, 0x000e_a9fd);
    }
    dropping(s)
}

/// From `0ea9fd`: what the seat leaves in the unit's hands.
fn dropping(s: &mut Op) -> Exit {
    s.c.eax = low8(s.c.eax, s.r8(s.sp(0x13))?);
    s.test(s.c.eax, 8);
    if !s.zero() {
        s.c.edi = s.r32(s.sp(0x20))?;
        s.push(s.c.edi)?;
        return s.call(CC810, 0x000e_aa57);
    }
    s.c.eax = s.r32(at(s.c.ebx, 0x44))?;
    s.c.ecx = s.r32(ix(s.c.eax, s.c.edi, 1, 8))?;
    s.c.ecx = low16(s.c.ecx, sx8(s.r8(at(s.c.ecx, 0x212))?));
    s.c.eax = s.c.esi;
    s.call(0x000c_bd50, 0x000e_aa1b)
}

/// From `0eaa41`.
fn reseat(s: &mut Op) -> Exit {
    s.c.edx = s.r32(s.sp(0x1c))?;
    s.pushes(&[s.c.edx, s.c.edi, s.c.esi])?;
    s.call(0x000e_e460, 0x000e_aa4d)
}

/// From `0eaa75`.
fn leave_vehicle(s: &mut Op) -> Exit {
    s.push(s.c.esi)?;
    s.call(0x000b_d020, 0x000e_aa7b)
}

/// From `0eaa91`.
fn leave_passenger(s: &mut Op) -> Exit {
    s.c.ebp = s.r32(at(s.c.ebp, 0x13c))?;
    s.cmp(s.c.ebp, NONE, 32);
    if s.zero() {
        return released(s);
    }
    s.c.ecx = s.r32(s.sp(0x18))?;
    s.push(s.c.ecx)?;
    s.c.eax = s.c.edi;
    s.c.ecx = s.c.ebp;
    s.call(0x001b_bcc0, 0x000e_aaaa)
}

/// From `0eaaaa`.
fn released(s: &mut Op) -> Exit {
    s.push(s.c.edi)?;
    s.c.eax = s.c.esi;
    s.call(0x000d_b670, 0x000e_aab2)
}

// ---- 0eac90: throwing a unit from its seat with a velocity ----

pub(super) fn launch(s: &mut Op) -> Exit {
    s.reserve(0x40);
    s.pushes(&[s.c.ebx, s.c.ebp])?;
    s.c.ebp = s.r32(s.sp(0x4c))?;
    s.pushes(&[s.c.esi, s.c.edi])?;
    s.c.eax = s.c.ebp;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.edi = ix(0, s.c.eax, 3, 0);
    s.c.eax = s.r32(OBJECTS)?;
    s.c.ecx = s.r32(at(s.c.eax, 0x44))?;
    s.c.edi = s.shl(s.c.edi, 2);
    s.c.esi = s.r32(ix(s.c.ecx, s.c.edi, 1, 8))?;
    s.c.ebx = s.r32(s.c.esi)?;
    s.c.ecx = s.r32(TAGS)?;
    s.c.eax = sx16(s.r16(at(s.c.esi, 0x12a))?);
    s.c.ebx = s.logic(s.c.ebx & 0xffff);
    s.c.ebx = s.shl(s.c.ebx, 4);
    s.c.ebx = s.r32(ix(s.c.ebx, s.c.ecx, 1, 8))?;
    s.c.ebx = s.r32(at(s.c.ebx, 0x38))?;
    s.load(0, ix(s.c.eax, s.c.esi, 1, 0x1c))?;
    s.c.edx = s.r32(ix(s.c.eax, s.c.esi, 1, 4))?;
    let scale = s.r32(0x0045_dc6c)?;
    s.ss(0x000e_acdd, simd::mulss, 0, scale)?;
    s.c.ebx = s.logic(s.c.ebx & 0xffff);
    s.c.ebx = s.shl(s.c.ebx, 4);
    s.c.ebx = s.r32(ix(s.c.ebx, s.c.ecx, 1, 8))?;
    s.c.ebx = s.r32(at(s.c.ebx, 4))?;
    s.c.ebx = s.logic(s.c.ebx & 0xffff);
    s.c.eax = s.add(s.c.eax, s.c.esi);
    s.c.ebx = s.shl(s.c.ebx, 4);
    s.c.ecx = s.r32(ix(s.c.ebx, s.c.ecx, 1, 8))?;
    s.push(s.c.ecx)?;
    s.c.ecx = s.r32(at(s.c.eax, 0x18))?;
    s.pushes(&[s.c.ecx, s.c.ecx])?;
    s.store(s.c.esp, 0)?;
    s.pushes(&[s.c.edx, s.c.eax])?;
    s.c.ebx = s.sp(0x24);
    s.call(0x001c_bfd0, 0x000e_ad1a)
}

pub(super) fn launch_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_ad1a => {
            s.c.edx = s.sp(0x1c);
            s.push(s.c.edx)?;
            s.c.eax = s.c.ebp;
            s.call(0x000b_a160, 0x000e_ad26)
        }
        0x000e_ad26 => launch_velocity(s),
        0x000e_adde => launch_add(s),
        _ => launched(s),
    }
}

fn launch_velocity(s: &mut Op) -> Exit {
    s.load(1, s.sp(0x10))?;
    s.load(2, s.sp(0x14))?;
    s.load(3, s.sp(0x18))?;
    s.c.ecx = s.c.eax;
    s.load(0, s.c.ecx)?;
    let one = s.r32(0x0045_dbc0)?;
    s.ucomiss(0x000e_ad3e, 0, one)?;
    s.lahf();
    s.test(s.c.eax >> 8 & 0x44, 8);
    // `jnp` skips the scale when the factor is exactly one.
    if s.c.eflags & 4 != 0 {
        let factor = s.low(0);
        s.ss(0x000e_ad4b, simd::mulss, 1, factor)?;
        s.ss(0x000e_ad4f, simd::mulss, 2, factor)?;
        s.ss(0x000e_ad53, simd::mulss, 3, factor)?;
    }
    let m = s.c.ecx;
    s.load(0, at(m, 0x1c))?;
    s.load(4, at(m, 0x10))?;
    s.c.eax = s.r32(s.sp(0x58))?;
    s.ss(0x000e_ad65, simd::mulss, 0, s.low(3))?;
    s.ss(0x000e_ad69, simd::mulss, 4, s.low(2))?;
    s.ss(0x000e_ad6d, simd::addss, 0, s.low(4))?;
    s.load(4, at(m, 4))?;
    s.ss(0x000e_ad76, simd::mulss, 4, s.low(1))?;
    s.ss(0x000e_ad7a, simd::addss, 0, s.low(4))?;
    s.load(4, at(m, 0x14))?;
    s.store(s.sp(0x10), 0)?;
    s.load(0, at(m, 0x20))?;
    s.ss(0x000e_ad8e, simd::mulss, 0, s.low(3))?;
    s.ss(0x000e_ad92, simd::mulss, 4, s.low(2))?;
    s.ss(0x000e_ad96, simd::addss, 0, s.low(4))?;
    s.load(4, at(m, 8))?;
    s.ss(0x000e_ad9f, simd::mulss, 4, s.low(1))?;
    s.ss(0x000e_ada3, simd::addss, 0, s.low(4))?;
    s.store(s.sp(0x14), 0)?;
    s.load(0, at(m, 0x24))?;
    s.ss(0x000e_adb2, simd::mulss, 0, s.low(3))?;
    s.load(3, at(m, 0x18))?;
    s.ss(0x000e_adbb, simd::mulss, 3, s.low(2))?;
    s.load(2, at(m, 0x0c))?;
    s.ss(0x000e_adc4, simd::addss, 0, s.low(3))?;
    s.ss(0x000e_adc8, simd::mulss, 2, s.low(1))?;
    s.push(s.c.eax)?;
    s.ss(0x000e_adcd, simd::addss, 0, s.low(2))?;
    s.c.eax = s.c.ebp;
    s.store(s.sp(0x1c), 0)?;
    s.call(0x000e_a8e0, 0x000e_adde)
}

fn launch_add(s: &mut Op) -> Exit {
    s.load(0, at(s.c.esi, 0x88))?;
    let x = s.r32(s.sp(0x10))?;
    s.ss(0x000e_ade6, simd::addss, 0, x)?;
    s.c.eax = low8(s.c.eax, s.r8(s.sp(0x5c))?);
    s.test(s.c.eax, 8);
    s.store(at(s.c.esi, 0x88), 0)?;
    s.load(0, at(s.c.esi, 0x8c))?;
    let y = s.r32(s.sp(0x14))?;
    s.ss(0x000e_ae02, simd::addss, 0, y)?;
    s.store(at(s.c.esi, 0x8c), 0)?;
    s.load(0, at(s.c.esi, 0x90))?;
    let z = s.r32(s.sp(0x18))?;
    s.ss(0x000e_ae18, simd::addss, 0, z)?;
    s.store(at(s.c.esi, 0x90), 0)?;
    if s.zero() {
        return launched(s);
    }
    s.cmp(s.c.ebp, NONE, 32);
    if s.zero() {
        return launched(s);
    }
    s.c.ecx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(at(s.c.ecx, 0x44))?;
    s.c.edi = s.r32(ix(s.c.edx, s.c.edi, 1, 8))?;
    s.modify8(at(s.c.edi, 0x10a), |v| v | 0x20)?;
    s.c.edi = s.add(s.c.edi, 0x10a);
    s.c.eax = s.c.ebp;
    s.call(0x000b_7360, 0x000e_ae4e)
}

fn launched(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.release(0x40);
    s.ret(0x0c)
}

// ---- 0eb090: boarding a vehicle by flipping into a seat ----

pub(super) fn flip_board(s: &mut Op) -> Exit {
    s.reserve(0x0c);
    s.c.eax = s.r32(OBJECTS)?;
    s.pushes(&[s.c.ebx, s.c.ebp])?;
    s.c.ebp = s.r32(at(s.c.eax, 0x44))?;
    s.c.eax = s.r32(s.sp(0x18))?;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.ecx = ix(0, s.c.eax, 3, 0);
    s.push(s.c.esi)?;
    s.c.esi = s.r32(ix(s.c.ebp, s.c.ecx, 4, 8))?;
    s.c.ebx = sx16(s.r16(at(s.c.esi, 0x346))?);
    s.push(s.c.edi)?;
    s.c.edi = s.r32(at(s.c.esi, 0x14))?;
    s.c.ebx = s.add(s.c.ebx, s.c.esi);
    s.c.eax = low8(s.c.eax, s.test(0, 8));
    s.cmp(s.c.edi, NONE, 32);
    s.w32(s.sp(0x10), s.c.edi)?;
    if s.zero() {
        return flip_leave(s);
    }
    s.c.ecx = s.c.edi;
    s.c.ecx = s.logic(s.c.ecx & 0xffff);
    s.c.edx = ix(0, s.c.ecx, 3, 0);
    s.c.ebp = s.r32(ix(s.c.ebp, s.c.edx, 4, 8))?;
    s.c.ecx = low8(s.c.ecx, s.r8(at(s.c.ebp, 0xaa))?);
    s.c.edx = 1;
    s.c.edx = s.shl(s.c.edx, s.c.ecx);
    s.w32(s.sp(0x18), s.c.ebp)?;
    s.test(s.c.edx & 3, 8);
    if s.zero() {
        return flip_leave(s);
    }
    s.c.ecx = s.r32(s.c.ebp)?;
    s.c.ebp = sx16(s.r16(at(s.c.esi, 0x1fc))?);
    s.c.edx = s.r32(TAGS)?;
    s.c.ebp = s.imul(s.c.ebp, 0xb0);
    s.c.ecx = s.logic(s.c.ecx & 0xffff);
    s.c.ecx = s.shl(s.c.ecx, 4);
    s.c.ecx = s.r32(ix(s.c.ecx, s.c.edx, 1, 8))?;
    s.c.edx = s.r32(at(s.c.ecx, 0x1cc))?;
    s.w32(s.sp(0x14), s.c.ecx)?;
    s.c.ecx = s.r32(at(s.c.ebx, 4))?;
    s.c.ecx = s.shr(s.c.ecx, 0x1f, 32);
    s.c.ebp = s.add(s.c.ebp, s.c.edx);
    s.test(s.c.ecx & 1, 8);
    if !s.zero() {
        return flip_leave(s);
    }
    s.c.edx = s.r32(s.c.ebp)?;
    s.c.edx = s.shr(s.c.edx, 0x0b, 32);
    s.test(s.c.edx & 1, 8);
    if s.zero() {
        return flip_leave(s);
    }
    s.c.ecx = s.logic(0);
    s.c.ecx = low16(s.c.ecx, s.r16(at(s.c.ebp, 0x3e))?);
    s.cmp(s.c.ecx, NONE, 16);
    if s.zero() {
        return flip_leave(s);
    }
    s.c.eax = s.r32(s.sp(0x20))?;
    s.push(s.c.ecx)?;
    s.call(0x000e_af50, 0x000e_b15a)
}

/// `0eb259`, which clears `al` first.
fn flip_refused(s: &mut Op) -> Exit {
    s.c.eax = low8(s.c.eax, s.test(0, 8));
    flip_leave(s)
}

fn flip_leave(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.release(0x0c);
    s.ret(8)
}

/// Stops one of the unit's actions, the unit being the stack argument.
fn flip_stop(s: &mut Op, action: u32, resume: u32) -> Exit {
    let unit = s.r32(s.sp(0x20))?;
    s.stop_action(action, unit, resume)
}

pub(super) fn flip_board_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_b15a => {
            s.test(s.c.eax, 8);
            if s.zero() {
                return flip_refused(s);
            }
            flip_stop(s, 0x1d, 0x000e_b170)
        }
        0x000e_b170 => flip_stop(s, 0x1c, 0x000e_b17e),
        0x000e_b17e => flip_stop(s, 0x1f, 0x000e_b18c),
        0x000e_b18c => flip_stop(s, 0x20, 0x000e_b19a),
        0x000e_b19a => {
            s.c.edi = s.r32(s.sp(0x20))?;
            s.pushes(&[0, 0, 0x0500_00c3, s.c.edi])?;
            s.c.ecx = s.logic(0);
            s.call(0x0011_3e90, 0x000e_b1af)
        }
        0x000e_b1af => {
            s.test(s.c.eax, 8);
            if s.zero() {
                return flip_refused(s);
            }
            s.modify32(at(s.c.ebx, 4), |v| v | 0x8000_0000)?;
            s.c.edx = s.c.edi;
            s.w8(at(s.c.esi, 0x258), 0)?;
            s.call(0x000a_8b90, 0x000e_b1cc)
        }
        0x000e_b1cc => flip_seated(s),
        0x000e_b204 => flip_player(s),
        0x000e_b241 => flip_done(s),
        _ => {
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.c.eax = low8(s.c.eax, s.c.ebx);
            s.c.ebx = s.pop()?;
            s.release(0x0c);
            s.ret(8)
        }
    }
}

fn flip_seated(s: &mut Op) -> Exit {
    s.c.eax = s.r32(s.c.ebp)?;
    s.c.eax = s.shr(s.c.eax, 0x0d, 32);
    s.test(s.c.eax & 1, 8);
    if s.zero() {
        return flip_done(s);
    }
    s.c.edx = sx16(s.r16(at(s.c.ebp, 0x3e))?);
    s.c.eax = s.r32(s.sp(0x14))?;
    s.c.eax = s.r32(at(s.c.eax, 0x1cc))?;
    s.c.ecx = s.c.edx;
    s.c.ecx = s.imul(s.c.ecx, 0xb0);
    s.c.ecx = s.r32(ix(s.c.ecx, s.c.eax, 1, 0))?;
    s.c.ecx = s.shr(s.c.ecx, 2, 32);
    s.test(s.c.ecx & 1, 8);
    if s.zero() {
        return flip_done(s);
    }
    s.c.eax = s.r32(s.sp(0x10))?;
    s.pushes(&[0, 0])?;
    s.call(0x000d_12b0, 0x000e_b204)
}

fn flip_player(s: &mut Op) -> Exit {
    s.c.esi = s.r32(at(s.c.esi, 0x13c))?;
    s.cmp(s.c.esi, NONE, 32);
    if s.zero() {
        return flip_done(s);
    }
    s.c.edx = s.r32(PLAYERS)?;
    s.c.ecx = s.r32(at(s.c.edx, 0x44))?;
    s.c.esi = s.logic(s.c.esi & 0xffff);
    s.c.esi = s.imul(s.c.esi, 0x21c);
    s.c.esi = s.add(s.c.esi, s.c.ecx);
    s.c.ecx = low16(s.c.ecx, s.r16(at(s.c.esi, 0x28))?);
    s.cmp(s.c.ecx, NONE, 16);
    if s.zero() {
        return flip_done(s);
    }
    s.c.eax = s.r32(s.sp(0x18))?;
    s.c.ecx = sx16(s.c.ecx);
    s.c.eax = s.add(s.c.eax, 0x150);
    s.call(0x0018_74b0, 0x000e_b241)
}

fn flip_done(s: &mut Op) -> Exit {
    s.c.eax = s.r32(s.sp(0x10))?;
    s.push(s.c.eax)?;
    s.c.ebx = low8(s.c.ebx, 1);
    s.call(CC810, 0x000e_b24d)
}

// ---- 0eb3c0: leaving a seat on request ----

pub(super) fn leave(s: &mut Op) -> Exit {
    s.pushes(&[s.c.ebx, s.c.ebp])?;
    s.c.ebp = s.r32(s.sp(0x0c))?;
    s.c.eax = s.c.ebp;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.push(s.c.esi)?;
    s.c.esi = ix(0, s.c.eax, 3, 0);
    s.c.eax = s.r32(OBJECTS)?;
    s.c.ecx = s.r32(at(s.c.eax, 0x44))?;
    s.c.esi = s.shl(s.c.esi, 2);
    s.c.eax = s.r32(ix(s.c.ecx, s.c.esi, 1, 8))?;
    s.c.ebx = sx16(s.r16(at(s.c.eax, 0x346))?);
    s.c.ecx = s.r32(at(s.c.eax, 0x14))?;
    s.c.edx = low8(s.c.edx, s.test(0, 8));
    s.c.ebx = s.add(s.c.ebx, s.c.eax);
    s.cmp(s.c.ecx, NONE, 32);
    s.w32(s.sp(0x10), s.c.ecx)?;
    if s.zero() {
        return leave_refused(s);
    }
    let seat = s.r16(at(s.c.eax, 0x1fc))?;
    s.cmp(seat, NONE, 16);
    if s.zero() {
        return leave_refused(s);
    }
    s.c.edx = s.r32(s.sp(0x14))?;
    s.c.eax = low8(s.c.eax, s.r8(at(s.c.edx, 5))?);
    s.test(s.c.eax, 8);
    s.push(s.c.edi)?;
    if !s.zero() {
        return s.stop_action(0x20, s.c.ebp, 0x000e_b421);
    }
    leave_check(s)
}

fn leave_refused(s: &mut Op) -> Exit {
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.eax = low8(s.c.eax, s.c.edx);
    s.c.ebx = s.pop()?;
    s.ret(8)
}

/// `0eb50e`.
fn leave_failed(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.eax = low8(s.c.eax, s.test(0, 8));
    s.c.ebx = s.pop()?;
    s.ret(8)
}

fn leave_check(s: &mut Op) -> Exit {
    s.c.eax = s.r32(OBJECTS)?;
    s.c.ecx = s.r32(at(s.c.eax, 0x44))?;
    s.c.esi = s.r32(ix(s.c.ecx, s.c.esi, 1, 8))?;
    s.c.edx = sx16(s.r16(at(s.c.esi, 0x346))?);
    let flags = s.r8(ix(s.c.edx, s.c.esi, 1, 8))?;
    s.test(flags & 1, 8);
    if !s.zero() {
        return leave_failed(s);
    }
    s.stop_action(0x1d, s.c.ebp, 0x000e_b44b)
}

pub(super) fn leave_resume(s: &mut Op, pc: u32) -> Exit {
    let unit = s.c.ebp;
    match pc {
        0x000e_b421 => leave_check(s),
        0x000e_b44b => s.stop_action(0x1c, unit, 0x000e_b457),
        0x000e_b457 => s.stop_action(0x1f, unit, 0x000e_b463),
        0x000e_b463 => s.stop_action(0x1b, unit, 0x000e_b46f),
        0x000e_b46f => s.stop_action(0x1a, unit, 0x000e_b47b),
        0x000e_b47b => s.stop_action(0x16, unit, 0x000e_b487),
        0x000e_b487 => {
            s.c.esi = s.r32(s.sp(0x18))?;
            s.c.eax = low8(s.c.eax, s.r8(at(s.c.esi, 5))?);
            s.test(s.c.eax, 8);
            if !s.zero() {
                s.c.edi = 0x20;
                s.c.ecx = s.c.ebp;
                return s.call(0x000e_6960, 0x000e_b49e);
            }
            s.pushes(&[
                0,
                0,
                0x0800_00c4,
                0x0700_0101,
                0x0700_0101,
                0x0700_0101,
                s.c.ebp,
            ])?;
            s.c.eax = 2;
            s.call(0x0010_f430, 0x000e_b4d6)
        }
        0x000e_b49e => leave_finish(s, 0x000e_b4aa),
        0x000e_b4d6 => {
            s.test(s.c.eax, 8);
            if s.zero() {
                return leave_failed(s);
            }
            s.c.eax = low8(s.c.eax, s.r8(at(s.c.esi, 4))?);
            s.test(s.c.eax, 8);
            let keep = !s.zero();
            s.c.eax = s.r32(s.c.ebx)?;
            s.c.eax = if keep {
                s.logic(s.c.eax | 2)
            } else {
                s.logic(s.c.eax & !2)
            };
            s.w32(s.c.ebx, s.c.eax)?;
            s.modify32(at(s.c.ebx, 8), |v| v | 1)?;
            leave_finish(s, 0x000e_b4fd)
        }
        _ => {
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.c.eax = low8(s.c.eax, s.c.ebx);
            s.c.ebx = s.pop()?;
            s.ret(8)
        }
    }
}

fn leave_finish(s: &mut Op, resume: u32) -> Exit {
    s.c.eax = s.r32(s.sp(0x14))?;
    s.push(s.c.eax)?;
    s.c.ebx = low8(s.c.ebx, 1);
    s.call(CC810, resume)
}

// ---- 0e9000: picking up what a request names ----

pub(super) fn pickup(s: &mut Op) -> Exit {
    s.c.edx = s.r32(OBJECTS)?;
    s.c.edx = s.r32(at(s.c.edx, 0x44))?;
    s.push(s.c.ebx)?;
    s.c.ebx = s.r32(s.sp(0x0c))?;
    s.c.ecx = s.r32(at(s.c.ebx, 4))?;
    s.c.eax = s.c.ecx;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.eax = ix(s.c.eax, s.c.eax, 2, 0);
    s.push(s.c.ebp)?;
    s.c.ebp = s.r32(ix(s.c.edx, s.c.eax, 4, 8))?;
    let held = s.r32(at(s.c.ebp, 0x154))?;
    s.cmp(held, NONE, 32);
    s.w8(s.sp(0x10), 0)?;
    if !s.zero() {
        return pickup_result(s);
    }
    s.push(s.c.esi)?;
    s.c.esi = s.r32(s.sp(0x10))?;
    s.c.eax = s.sp(0x10);
    s.pushes(&[s.c.eax, s.c.ecx, s.c.esi])?;
    s.call(0x000c_d7b0, 0x000e_9043)
}

/// `0e915d`.
fn pickup_done(s: &mut Op) -> Exit {
    s.c.esi = s.pop()?;
    pickup_result(s)
}

fn pickup_result(s: &mut Op) -> Exit {
    s.c.eax = low8(s.c.eax, s.r8(s.sp(0x10))?);
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.ret(8)
}

pub(super) fn pickup_resume(s: &mut Op, pc: u32) -> Exit {
    let unit = s.c.esi;
    match pc {
        0x000e_9043 => {
            s.test(s.c.eax, 8);
            if s.zero() {
                return pickup_done(s);
            }
            s.c.eax = sx16(s.r16(at(s.c.ebx, 8))?);
            s.cmp(s.c.eax, 6, 32);
            if s.above() {
                return pickup_done(s);
            }
            let target = s.r32(ix(0x000e_9168, s.c.eax, 4, 0))?;
            let flag = match target {
                0x000e_905f => return pickup_slot(s),
                0x000e_909c => 0x10,
                0x000e_90a2 => 0x12,
                0x000e_90a8 => 0x11,
                0x000e_90ae => 0x13,
                0x000e_915d => return pickup_done(s),
                _ => return Ok(TransferAbi::jump(target)),
            };
            s.c.eax = low8(s.c.eax, s.r8(s.sp(flag))?);
            s.test(s.c.eax, 8);
            if s.zero() {
                return pickup_done(s);
            }
            pickup_start(s)
        }
        0x000e_9091 => {
            s.cmp(s.c.eax, NONE, 32);
            if !s.zero() {
                return pickup_done(s);
            }
            pickup_start(s)
        }
        0x000e_90c7 => s.stop_action(0x12, unit, 0x000e_90d3),
        0x000e_90d3 => s.stop_action(0, unit, 0x000e_90dc),
        0x000e_90dc => s.stop_action(0x0a, unit, 0x000e_90e8),
        0x000e_90e8 => s.stop_action(0x1b, unit, 0x000e_90f4),
        0x000e_90f4 => s.stop_action(0x16, unit, 0x000e_9100),
        0x000e_9100 => {
            s.c.eax = s.r32(at(s.c.ebx, 4))?;
            s.c.edx = s.logic(0);
            s.c.edx = low16(s.c.edx, s.r16(at(s.c.ebx, 8))?);
            s.pushes(&[s.c.edx, s.c.eax, s.c.esi])?;
            s.call(CD0C0, 0x000e_9111)
        }
        0x000e_9111 => {
            s.test(s.c.eax, 8);
            s.c.edi = s.pop()?;
            if s.zero() {
                return pickup_done(s);
            }
            s.c.eax = s.c.esi;
            s.call(0x0014_de90, 0x000e_911d)
        }
        0x000e_911d => {
            s.cmp(s.c.eax, NONE, 32);
            if !s.zero() {
                s.c.eax = s.c.esi;
                return s.call(0x0014_de90, 0x000e_912d);
            }
            s.c.eax = s.logic(s.c.eax);
            pickup_announce(s)
        }
        0x000e_912d => {
            s.c.ecx = s.r32(PLAYERS)?;
            s.c.edx = s.r32(at(s.c.ecx, 0x44))?;
            s.c.eax = s.logic(s.c.eax & 0xffff);
            s.c.eax = s.imul(s.c.eax, 0x21c);
            s.c.eax = sx16(s.r16(ix(s.c.eax, s.c.edx, 1, 0x28))?);
            pickup_announce(s)
        }
        0x000e_914f => {
            s.push(0)?;
            s.c.eax = s.c.esi;
            s.call(0x000c_86e0, 0x000e_9158)
        }
        _ => {
            s.w8(s.sp(0x14), 1)?;
            pickup_done(s)
        }
    }
}

/// `0e905f`: the request's slot must be empty.
fn pickup_slot(s: &mut Op) -> Exit {
    s.c.eax = low8(s.c.eax, s.r8(s.sp(0x10))?);
    s.test(s.c.eax, 8);
    if s.zero() {
        return pickup_done(s);
    }
    s.c.edx = s.r32(OBJECTS)?;
    s.c.eax = s.c.esi;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.ecx = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.eax = s.r32(at(s.c.edx, 0x44))?;
    s.c.ecx = s.r32(ix(s.c.eax, s.c.ecx, 4, 8))?;
    s.c.ecx = low16(s.c.ecx, sx8(s.r8(at(s.c.ecx, 0x212))?));
    s.c.eax = s.c.esi;
    s.call(0x000c_bd50, 0x000e_9091)
}

/// `0e90ba`.
fn pickup_start(s: &mut Op) -> Exit {
    s.push(s.c.edi)?;
    s.stop_action(8, s.c.esi, 0x000e_90c7)
}

/// `0e9146`.
fn pickup_announce(s: &mut Op) -> Exit {
    s.push(s.c.eax)?;
    s.c.eax = s.r32(s.c.ebp)?;
    s.call(0x0019_1fab, 0x000e_914f)
}

// ---- 0e9190: swapping weapons with another unit ----

pub(super) fn swap_weapons(s: &mut Op) -> Exit {
    s.reserve(0x20);
    s.c.edx = s.r32(OBJECTS)?;
    s.push(s.c.ebp)?;
    s.c.ebp = s.r32(s.sp(0x28))?;
    s.c.eax = s.c.ebp;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.ecx = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.eax = s.r32(at(s.c.edx, 0x44))?;
    s.c.ecx = s.shl(s.c.ecx, 2);
    s.push(s.c.esi)?;
    s.c.esi = s.r32(ix(s.c.eax, s.c.ecx, 1, 8))?;
    s.push(s.c.edi)?;
    s.c.edi = s.r32(at(s.c.esi, 0x13c))?;
    s.c.eax = low8(s.c.eax, s.test(0, 8));
    s.cmp(s.c.edi, NONE, 32);
    s.w32(s.sp(0x30), s.c.esi)?;
    if !s.zero() {
        return swap_leave(s);
    }
    s.c.esi = s.r32(s.sp(0x34))?;
    s.c.esi = s.r32(at(s.c.esi, 4))?;
    s.c.edi = s.r32(PLAYERS)?;
    s.c.edi = s.r32(at(s.c.edi, 0x44))?;
    s.c.esi = s.logic(s.c.esi & 0xffff);
    s.c.esi = s.imul(s.c.esi, 0x21c);
    s.push(s.c.ebx)?;
    s.c.ebx = s.r32(ix(s.c.esi, s.c.edi, 1, 0x2c))?;
    s.c.esi = s.r32(at(s.c.edx, 0x44))?;
    s.c.ecx = s.r32(ix(s.c.esi, s.c.ecx, 1, 8))?;
    s.c.esi = low16(s.c.esi, sx8(s.r8(at(s.c.ecx, 0x212))?));
    s.c.edi = s.logic(NONE);
    s.cmp(s.c.esi, NONE, 16);
    if !s.zero() {
        s.c.esi = sx16(s.c.esi);
        s.c.edi = s.r32(ix(s.c.ecx, s.c.esi, 4, 0x218))?;
    }
    s.c.edx = s.r32(at(s.c.edx, 0x44))?;
    s.c.ecx = s.c.ebx;
    s.c.ecx = s.logic(s.c.ecx & 0xffff);
    s.c.ecx = ix(s.c.ecx, s.c.ecx, 2, 0);
    s.c.ecx = s.r32(ix(s.c.edx, s.c.ecx, 4, 8))?;
    s.c.edx = low16(s.c.edx, sx8(s.r8(at(s.c.ecx, 0x212))?));
    s.c.esi = s.logic(NONE);
    s.cmp(s.c.edx, NONE, 16);
    if !s.zero() {
        s.c.edx = sx16(s.c.edx);
        s.c.esi = s.r32(ix(s.c.ecx, s.c.edx, 4, 0x218))?;
    }
    s.cmp(s.c.edi, NONE, 32);
    if s.zero() {
        return swap_end(s);
    }
    s.c.eax = s.sp(0x10);
    s.pushes(&[s.c.eax, s.c.ebp])?;
    s.w32(s.sp(0x18), 9)?;
    s.w8(s.sp(0x1c), 1)?;
    s.call(0x000e_8de0, 0x000e_925a)
}

/// `0e92ce`.
fn swap_end(s: &mut Op) -> Exit {
    s.c.ebx = s.pop()?;
    swap_leave(s)
}

fn swap_leave(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.release(0x20);
    s.ret(8)
}

pub(super) fn swap_resume(s: &mut Op, pc: u32) -> Exit {
    match pc {
        0x000e_925a => {
            s.pushes(&[4, s.c.edi, s.c.ebx])?;
            s.call(CD0C0, 0x000e_9263)
        }
        0x000e_9263 => {
            s.c.ebx = low8(s.c.ebx, s.c.eax);
            s.test(s.c.ebx, 8);
            if s.zero() {
                s.pushes(&[3, s.c.edi, s.c.ebp])?;
                return s.call(CD0C0, 0x000e_92cc);
            }
            s.c.eax = low8(s.c.eax, s.test(0, 8));
            s.cmp(s.c.esi, NONE, 32);
            if !s.zero() {
                s.pushes(&[3, s.c.esi, s.c.ebp])?;
                return s.call(CD0C0, 0x000e_9279);
            }
            swap_notify(s)
        }
        0x000e_9279 => swap_notify(s),
        _ => {
            s.c.eax = low8(s.c.eax, s.c.ebx);
            swap_end(s)
        }
    }
}

fn swap_notify(s: &mut Op) -> Exit {
    s.c.ecx = s.r32(s.sp(0x34))?;
    s.c.ecx = s.r32(at(s.c.ecx, 0x12c))?;
    s.cmp(s.c.ecx, NONE, 32);
    if s.zero() {
        s.c.eax = low8(s.c.eax, s.c.ebx);
        return swap_end(s);
    }
    s.test(s.c.eax, 8);
    if !s.zero() {
        s.c.edx = s.r32(s.sp(0x38))?;
        s.c.edx = s.r32(at(s.c.edx, 4))?;
        s.pushes(&[s.c.esi, s.c.edi, s.c.ecx])?;
        return s.call(0x001c_a260, 0x000e_929b);
    }
    s.c.eax = s.r32(s.sp(0x38))?;
    s.c.edx = s.r32(at(s.c.eax, 4))?;
    s.pushes(&[NONE, s.c.edi, s.c.ecx])?;
    s.call(0x001c_a260, 0x000e_92b7)
}

// ---- 0e8de0: forcing a held weapon down ----

pub(super) fn drop_weapon(s: &mut Op) -> Exit {
    s.reserve(0x0c);
    s.c.eax = s.r32(s.sp(0x14))?;
    s.pushes(&[s.c.ebx, s.c.ebp])?;
    s.c.ebp = s.r32(OBJECTS)?;
    s.c.edx = s.r32(at(s.c.ebp, 0x44))?;
    s.push(s.c.esi)?;
    s.c.esi = s.r32(s.sp(0x1c))?;
    s.push(s.c.edi)?;
    let kind = s.r32(s.c.eax)?;
    s.cmp(kind, 9, 32);
    s.c.ebx = low8(s.c.ebx, u32::from(s.zero()));
    s.c.ecx = s.logic(0);
    s.test(s.c.ebx, 8);
    s.c.ecx = low8(s.c.ecx, u32::from(s.zero()));
    s.c.eax = s.c.esi;
    s.c.eax = s.logic(s.c.eax & 0xffff);
    s.c.edi = ix(s.c.eax, s.c.eax, 2, 0);
    s.c.edi = s.shl(s.c.edi, 2);
    s.c.eax = s.r32(ix(s.c.edi, s.c.edx, 1, 8))?;
    s.w8(s.sp(0x13), s.c.ebx)?;
    s.c.edx = sx8(s.r8(ix(s.c.eax, s.c.ecx, 1, 0x212))?);
    s.c.eax = s.r32(at(s.c.ebp, 0x44))?;
    s.c.eax = s.r32(ix(s.c.edi, s.c.eax, 1, 8))?;
    s.c.ecx = low16(s.c.ecx, sx8(s.r8(ix(s.c.eax, s.c.ecx, 1, 0x212))?));
    s.cmp(s.c.ecx, NONE, 16);
    s.w32(s.sp(0x18), s.c.edx)?;
    s.w32(s.sp(0x20), NONE)?;
    if !s.zero() {
        s.c.ecx = sx16(s.c.ecx);
        s.c.edx = s.r32(ix(s.c.eax, s.c.ecx, 4, 0x218))?;
        s.w32(s.sp(0x20), s.c.edx)?;
    }
    s.c.ecx = s.r32(s.sp(0x20))?;
    s.c.eax = low8(s.c.eax, s.test(0, 8));
    s.cmp(s.c.ecx, NONE, 32);
    if s.zero() {
        return dropped(s);
    }
    s.test(s.c.ebx, 8);
    if !s.zero() {
        s.c.eax = s.c.esi;
        return s.call(0x000c_d660, 0x000e_8e7a);
    }
    s.w32(s.sp(0x14), 3)?;
    s.w8(s.sp(0x24), s.c.ebx)?;
    drop_other(s)
}

fn dropped(s: &mut Op) -> Exit {
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.release(0x0c);
    s.ret(8)
}

/// `0e8eb0`: the other slot's weapon takes over its definition.
fn drop_other(s: &mut Op) -> Exit {
    s.c.ecx = s.r32(at(s.c.ebp, 0x44))?;
    s.c.edi = s.r32(ix(s.c.edi, s.c.ecx, 1, 8))?;
    s.c.edx = s.logic(0);
    s.test(s.c.ebx, 8);
    s.c.edx = low8(s.c.edx, u32::from(!s.zero()));
    s.c.eax = low16(s.c.eax, sx8(s.r8(ix(s.c.edx, s.c.edi, 1, 0x212))?));
    s.cmp(s.c.eax, NONE, 16);
    if !s.zero() {
        s.c.eax = sx16(s.c.eax);
        s.c.eax = s.r32(ix(s.c.edi, s.c.eax, 4, 0x218))?;
        s.cmp(s.c.eax, NONE, 32);
        if !s.zero() {
            s.c.edx = s.r32(s.sp(0x20))?;
            s.c.ebp = s.c.ecx;
            s.c.ecx = s.c.eax;
            s.c.ecx = s.logic(s.c.ecx & 0xffff);
            s.c.ecx = ix(s.c.ecx, s.c.ecx, 2, 0);
            s.c.edi = s.r32(ix(s.c.ebp, s.c.ecx, 4, 8))?;
            s.c.ecx = s.c.edx;
            s.c.ecx = s.logic(s.c.ecx & 0xffff);
            s.c.ecx = ix(s.c.ecx, s.c.ecx, 2, 0);
            s.c.ecx = s.r32(ix(s.c.ebp, s.c.ecx, 4, 8))?;
            s.c.ecx = s.r32(s.c.ecx)?;
            let other = s.r32(s.c.edi)?;
            s.cmp(s.c.ecx, other, 32);
            if s.zero() {
                s.c.ecx = s.c.edx;
                return s.call(0x0010_1740, 0x000e_8f0d);
            }
        }
    }
    s.stop_action(8, s.c.esi, 0x000e_8f19)
}

pub(super) fn drop_weapon_resume(s: &mut Op, pc: u32) -> Exit {
    let unit = s.c.esi;
    match pc {
        0x000e_8e7a => {
            s.test(s.c.eax, 8);
            if !s.zero() {
                s.c.eax = s.r32(s.sp(0x24))?;
                s.c.ecx = low8(s.c.ecx, s.r8(at(s.c.eax, 4))?);
                s.test(s.c.ecx, 8);
                s.c.ecx = low8(s.c.ecx, u32::from(s.zero()));
                s.w32(s.sp(0x14), 2)?;
                s.w8(s.sp(0x24), s.c.ecx)?;
            } else {
                s.c.edx = s.r32(s.sp(0x24))?;
                s.c.eax = low8(s.c.eax, s.r8(at(s.c.edx, 4))?);
                s.test(s.c.eax, 8);
                s.c.eax = low8(s.c.eax, u32::from(s.zero()));
                s.w32(s.sp(0x14), 0)?;
                s.w8(s.sp(0x24), s.c.eax)?;
            }
            drop_other(s)
        }
        0x000e_8f0d => s.stop_action(8, unit, 0x000e_8f19),
        0x000e_8f19 => s.stop_action(0x12, unit, 0x000e_8f25),
        0x000e_8f25 => s.stop_action(0, unit, 0x000e_8f2e),
        0x000e_8f2e => s.stop_action(0x0a, unit, 0x000e_8f3a),
        0x000e_8f3a => s.stop_action(0x1b, unit, 0x000e_8f46),
        0x000e_8f46 => s.stop_action(0x16, unit, 0x000e_8f52),
        0x000e_8f52 => {
            s.push(s.c.esi)?;
            s.c.eax = low8(s.c.eax, s.c.ebx);
            s.call(0x000e_8460, 0x000e_8f5a)
        }
        0x000e_8f5a => {
            s.c.edx = s.r32(s.sp(0x24))?;
            s.c.eax = s.r32(s.sp(0x14))?;
            s.c.ecx = s.r32(s.sp(0x18))?;
            s.pushes(&[s.c.edx, s.c.eax, s.c.ecx])?;
            s.c.ebx = s.c.esi;
            s.call(0x000c_e920, 0x000e_8f70)
        }
        0x000e_8f70 => {
            s.c.eax = low8(s.c.eax, s.r8(s.sp(0x13))?);
            s.pushes(&[0, 0, 0x0700_0101, s.c.esi])?;
            s.call(E8720, 0x000e_8f83)
        }
        0x000e_8f83 => {
            s.push(3)?;
            s.c.eax = s.c.esi;
            s.call(BADC0, 0x000e_8f8c)
        }
        0x000e_8f8c => {
            s.test(s.c.eax, 32);
            if s.zero() {
                return drop_done(s);
            }
            let owner = s.r32(at(s.c.eax, 0x13c))?;
            s.cmp(owner, NONE, 32);
            if s.zero() {
                return drop_done(s);
            }
            s.push(3)?;
            s.c.eax = s.c.esi;
            s.call(BADC0, 0x000e_8fa2)
        }
        0x000e_8fa2 => {
            s.c.ecx = s.logic(NONE);
            s.test(s.c.eax, 32);
            if !s.zero() {
                s.c.ecx = s.r32(at(s.c.eax, 0x13c))?;
            }
            s.c.edx = s.r32(PLAYERS)?;
            s.c.eax = s.r32(at(s.c.edx, 0x44))?;
            s.c.ecx = s.logic(s.c.ecx & 0xffff);
            s.c.ecx = s.imul(s.c.ecx, 0x21c);
            s.c.ecx = sx16(s.r16(ix(s.c.ecx, s.c.eax, 1, 0x28))?);
            s.cmp(s.c.ecx, NONE, 32);
            if s.zero() {
                return drop_done(s);
            }
            s.c.eax = s.r32(s.sp(0x20))?;
            s.c.eax = s.logic(s.c.eax & 0xffff);
            s.c.edx = ix(s.c.eax, s.c.eax, 2, 0);
            s.c.eax = s.r32(OBJECTS)?;
            s.c.eax = s.r32(at(s.c.eax, 0x44))?;
            s.c.edx = s.r32(ix(s.c.eax, s.c.edx, 4, 8))?;
            s.c.eax = s.r32(s.c.edx)?;
            s.push(s.c.ecx)?;
            s.call(0x0019_1f3a, 0x000e_8fee)
        }
        _ => drop_done(s),
    }
}

/// `0e8fee`: the weapon was put down.
fn drop_done(s: &mut Op) -> Exit {
    s.c.eax = low8(s.c.eax, 1);
    dropped(s)
}
