//! Gravity, straight-line aim and time of flight.

use super::cpu::*;
use runtime::{CpuAbi, Guest};

const TAGS: u32 = 0x4e_3b44;
const ONE: u32 = 0x45_dbc0;
const ZERO: u32 = 0x45_dbd8;
const EPSILON: u32 = 0x45_dbdc;
const GAME: u32 = 0x4e_6948;
/// The global float interpolation by difficulty.
const DIFFICULTY_VALUE: u32 = 0x1e_96a0;

pub(super) fn ballistic_acceleration(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(TAGS)?;
    clear(c, 1);
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(at(c.eax, c.ecx), 8))?;
    c.eax = g.u32(0x51_e9c4)?;
    load_ss(c, g, 0, at(c.edx, 0x164))?;
    let gravity = g.u32(c.eax)?;
    mulss(c, 0xfa192, 0, gravity)?;
    subss(c, 0xfa196, 1, low_ss(c, 0))?;
    movaps(c, 0, 1);
    g.ret(c, 0).map_err(Into::into)
}

/// Direction, speed and time to reach the point at `eax` from the point the
/// second argument names.
pub(super) fn linear(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0xc);
    c.ecx = g.u32(at(c.esp, 0x14))?;
    fld(c, g, (0xfa587, 0x100), c.eax)?;
    fsub(c, g, (0xfa589, 0x021), c.ecx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x1c))?;
    push(c, g, c.esi)?;
    fstp(c, g, (0xfa591, 0x15c), at(c.esp, 8))?;
    fld(c, g, (0xfa595, 0x140), at(c.eax, 4))?;
    fsub(c, g, (0xfa598, 0x061), at(c.ecx, 4))?;
    fstp(c, g, (0xfa59b, 0x15c), at(c.esp, 0xc))?;
    fld(c, g, (0xfa59f, 0x140), at(c.eax, 8))?;
    fsub(c, g, (0xfa5a2, 0x061), at(c.ecx, 8))?;
    fst(c, g, (0xfa5a5, 0x154), at(c.esp, 0x10))?;
    fmul(c, g, (0xfa5a9, 0x04c), at(c.esp, 0x10))?;
    fld(c, g, (0xfa5ad, 0x144), at(c.esp, 0xc))?;
    fmul(c, g, (0xfa5b1, 0x04c), at(c.esp, 0xc))?;
    faddp(c, (0xfa5b5, 0x6c1))?;
    fld(c, g, (0xfa5b7, 0x144), at(c.esp, 8))?;
    fmul(c, g, (0xfa5bb, 0x04c), at(c.esp, 8))?;
    faddp(c, (0xfa5bf, 0x6c1))?;
    fsqrt(c, (0xfa5c1, 0x1fa))?;
    fst(c, g, (0xfa5c3, 0x154), at(c.esp, 0x20))?;
    fabs(c, (0xfa5c7, 0x1e1))?;
    fld(c, g, (0xfa5c9, 0x105), EPSILON)?;
    fcompi(c, (0xfa5cf, 0x7f1))?;
    fdrop(c, (0xfa5d1, 0x5d8))?;
    if above(c) {
        c.esi = g.u32(0x46_87b0)?;
        c.ecx = g.u32(c.esi)?;
        c.eax = g.u32(at(c.esi, 4))?;
        clear(c, 0);
        c.esi = g.u32(at(c.esi, 8))?;
        movaps(c, 1, 0);
    } else {
        load_ss(c, g, 1, at(c.esp, 0x20))?;
        load_ss(c, g, 0, ONE)?;
        divss(c, 0xfa5e3, 0, low_ss(c, 1))?;
        movaps(c, 2, 0);
        let x = g.u32(at(c.esp, 8))?;
        mulss(c, 0xfa5ea, 2, x)?;
        store_ss(c, g, 2, at(c.esp, 8))?;
        load_ss(c, g, 2, at(c.esp, 0xc))?;
        mulss(c, 0xfa5fc, 2, low_ss(c, 0))?;
        store_ss(c, g, 2, at(c.esp, 0xc))?;
        load_ss(c, g, 2, at(c.esp, 0x10))?;
        mulss(c, 0xfa60c, 2, low_ss(c, 0))?;
        clear(c, 0);
        ucomiss(c, 0xfa613, 1, low_ss(c, 0))?;
        let ah = lahf(c);
        test8(c, ah & 0x44);
        store_ss(c, g, 2, at(c.esp, 0x10))?;
        if parity(c) {
            c.eax = g.u32(at(c.esp, 0xc))?;
            c.ecx = g.u32(at(c.esp, 8))?;
            c.esi = g.u32(at(c.esp, 0x10))?;
        } else {
            c.esi = g.u32(0x46_87b0)?;
            c.ecx = g.u32(c.esi)?;
            c.eax = g.u32(at(c.esi, 4))?;
            c.esi = g.u32(at(c.esi, 8))?;
        }
    }
    load_ss(c, g, 2, at(c.esp, 0x18))?;
    let epsilon = g.u32(EPSILON)?;
    comiss(c, 0xfa65a, 2, epsilon)?;
    if above(c) {
        movaps(c, 0, 1);
        divss(c, 0xfa666, 0, low_ss(c, 2))?;
    }
    test(c, c.edi);
    g.set_u32(c.edx, c.ecx)?;
    g.set_u32(at(c.edx, 4), c.eax)?;
    g.set_u32(at(c.edx, 8), c.esi)?;
    if !equal(c) {
        store_ss(c, g, 1, c.edi)?;
    }
    test(c, c.ebx);
    if !equal(c) {
        store_ss(c, g, 2, c.ebx)?;
    }
    test(c, c.ebp);
    set_low8(&mut c.eax, 1);
    if !equal(c) {
        store_ss(c, g, 0, c.ebp)?;
    }
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0xc);
    g.ret(c, 0xc).map_err(Into::into)
}

/// Pick ballistic or straight-line aim for the projectile tag `eax`.
pub(super) fn aim(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(TAGS)?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 0x28))?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x34))?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.esi)?;
    c.eax = shl(c, c.eax, 4);
    test(c, c.ecx);
    c.esi = g.u32(at(at(c.eax, c.edx), 8))?;
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.esp, 0x38))?;
    if !equal(c) {
        load_ss(c, g, 0, c.ecx)?;
        store_ss(c, g, 0, at(c.esp, 0x3c))?;
        return aim_solve(c, g);
    }
    c.eax = g.u32(at(c.esi, 0xbc))?;
    c.eax >>= 0xa;
    test8(c, c.eax & 1);
    if !equal(c) {
        c.eax = g.u32(GAME)?;
        c.edx = g.u32(at(c.eax, 8))?;
        c.ecx = 1;
        cmp(c, c.edx, c.ecx);
        if equal(c) {
            c.ecx = sx16(half(g, at(c.eax, 0x132))?);
        }
        push(c, g, 0xa)?;
        return g.call(c, DIFFICULTY_VALUE, 0xfa6f2).map_err(Into::into);
    }
    load_ss(c, g, 0, ONE)?;
    aim_scaled(c, g)
}

fn aim_scaled(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 1, at(c.esi, 0x17c))?;
    mulss(c, 0xfa704, 1, low_ss(c, 0))?;
    store_ss(c, g, 1, at(c.esp, 0x3c))?;
    aim_solve(c, g)
}

fn aim_solve(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esi, 0xbc))?;
    c.ecx >>= 1;
    test8(c, c.ecx & 1);
    if !equal(c) {
        load_ss(c, g, 0, at(c.esi, 0x164))?;
        let zero = g.u32(ZERO)?;
        comiss(c, 0xfa72f, 0, zero)?;
        if above(c) {
            return aim_ballistic(c, g);
        }
    }
    c.eax = g.u32(at(c.esp, 0x14))?;
    c.ecx = g.u32(at(c.esp, 0x3c))?;
    c.edx = g.u32(at(c.esp, 0x2c))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 0x34))?;
    push(c, g, c.eax)?;
    c.eax = g.u32(at(c.esp, 0x20))?;
    push(c, g, c.ecx)?;
    g.call(c, 0x0f_a580, 0xfa79f).map_err(Into::into)
}

fn aim_ballistic(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esp, 0x30))?;
    c.eax = g.u32(at(c.esp, 0x28))?;
    c.ecx = g.u32(at(c.esp, 0x24))?;
    for value in [0, 0, c.edi, c.ebx, c.edx] {
        push(c, g, value)?;
    }
    c.edx = g.u32(at(c.esp, 0x34))?;
    push(c, g, c.eax)?;
    c.eax = g.u32(at(c.esp, 0x34))?;
    push(c, g, c.ecx)?;
    c.ecx = g.u32(at(c.esi, 0x164))?;
    c.esi = g.u32(at(c.esp, 0x48))?;
    push(c, g, c.edx)?;
    c.edx = g.u32(at(c.esp, 0x5c))?;
    push(c, g, c.eax)?;
    c.eax = g.u32(at(c.esp, 0x3c))?;
    push(c, g, c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x3c))?;
    push(c, g, c.edx)?;
    g.call(c, 0x0f_a1a0, 0xfa774).map_err(Into::into)
}

fn aim_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0x2c).map_err(Into::into)
}

pub(super) fn aim_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0xfa6f2 {
        return aim_scaled(c, g);
    }
    test(c, c.ebp);
    if pc == 0xfa774 {
        if equal(c) {
            return aim_end(c, g);
        }
        c.edi = pop(c, g)?;
        c.esi = pop(c, g)?;
        set_byte(g, c.ebp, 0)?;
        c.ebp = pop(c, g)?;
        c.ebx = pop(c, g)?;
        return g.ret(c, 0x2c).map_err(Into::into);
    }
    if !equal(c) {
        set_byte(g, c.ebp, 1)?;
    }
    aim_end(c, g)
}

pub(super) fn time_to_target(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(TAGS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(at(c.eax, c.ecx), 8))?;
    c.edx = g.u32(at(c.esi, 0xbc))?;
    c.edx >>= 0xa;
    c.ecx = 1;
    test8(c, c.ecx & c.edx);
    if !equal(c) {
        c.eax = g.u32(GAME)?;
        let mode = g.u32(at(c.eax, 8))?;
        cmp(c, mode, c.ecx);
        if equal(c) {
            c.ecx = sx16(half(g, at(c.eax, 0x132))?);
        }
        push(c, g, 0xa)?;
        return g.call(c, DIFFICULTY_VALUE, 0xfa7ed).map_err(Into::into);
    }
    load_ss(c, g, 0, ONE)?;
    time_resume(c, g, 0xfa7ed)
}

pub(super) fn time_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    load_ss(c, g, 1, at(c.esi, 0x17c))?;
    mulss(c, 0xfa7ff, 1, low_ss(c, 0))?;
    clear(c, 0);
    comiss(c, 0xfa806, 1, low_ss(c, 0))?;
    c.esi = pop(c, g)?;
    if above(c) {
        load_ss(c, g, 0, at(c.esp, 4))?;
        divss(c, 0xfa812, 0, low_ss(c, 1))?;
    }
    g.ret(c, 4).map_err(Into::into)
}
