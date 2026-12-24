//! The engine torque curve, its blend over two curves and the upside-down
//! test.

use runtime::{CpuAbi, Guest};

use super::cpu::*;

const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const ONE: u32 = 0x45_dbc0;
const TORQUE_CURVE: u32 = 0x0f_15d0;
const POWER: u32 = 0x37_2d48;

/// `0x0f15d0(eax: vehicle, ecx: curve, xmm4: angular velocity) -> xmm0`: the
/// torque the curve gives at that velocity, capped at its top speed.
pub(super) fn torque_curve(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    let v = g.u32(0x45_dc70)?;
    load_ss(c, 5, v);
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.edx = g.u32(c.eax)?;
    c.eax = g.u32(TAGS)?;
    c.edx = and(c, c.edx, 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.eax = g.u32(at(c.edx, c.eax).wrapping_add(8))?;
    c.esp = sub(c, c.esp, 8);
    let v = g.u32(at(c.ecx, 8))?;
    comiss(c, 5, v)?;
    movaps(c, 0, 5);
    if !above(c) {
        let v = g.u32(at(c.ecx, 8))?;
        load_ss(c, 0, v);
    }
    let v = g.u32(at(c.eax, 0x264))?;
    load_ss(c, 3, v);
    mulss(c, 3, low_ss(c, 0))?;
    comiss(c, 3, low_ss(c, 4))?;
    if above(c) {
        comiss(c, 3, low_ss(c, 5))?;
        if above(c) {
            let v = g.u32(at(c.ecx, 4))?;
            load_ss(c, 0, v);
            let v = g.u32(c.ecx)?;
            subss(c, 0, v)?;
            divss(c, 0, low_ss(c, 3))?;
            mulss(c, 0, low_ss(c, 4))?;
            let v = g.u32(c.ecx)?;
            addss(c, 0, v)?;
        } else {
            clear(c, 0);
        }
        return leave(c, g);
    }
    let v = g.u32(at(c.eax, 0x264))?;
    load_ss(c, 2, v);
    comiss(c, 4, low_ss(c, 2))?;
    if !below(c) {
        let v = g.u32(at(c.ecx, 0x14))?;
        load_ss(c, 1, v);
        let v = g.u32(at(c.ecx, 0x10))?;
        subss(c, 1, v)?;
        let v = g.u32(at(c.ecx, 0x10))?;
        load_ss(c, 0, v);
        divss(c, 1, low_ss(c, 2))?;
        mulss(c, 2, low_ss(c, 1))?;
        subss(c, 0, low_ss(c, 2))?;
        mulss(c, 1, low_ss(c, 4))?;
        addss(c, 0, low_ss(c, 1))?;
        return leave(c, g);
    }
    clear(c, 1);
    subss(c, 2, low_ss(c, 3))?;
    comiss(c, 2, low_ss(c, 1))?;
    if below(c) {
        movaps(c, 0, 1);
        subss(c, 0, low_ss(c, 2))?;
    } else {
        movaps(c, 0, 2);
    }
    let v = g.u32(0x45_dbdc)?;
    comiss(c, 0, v)?;
    if above(c) {
        let v = g.u32(at(c.ecx, 0x10))?;
        load_ss(c, 0, v);
        let v = g.u32(at(c.ecx, 4))?;
        subss(c, 0, v)?;
        divss(c, 0, low_ss(c, 2))?;
        let v = g.u32(at(c.ecx, 4))?;
        load_ss(c, 2, v);
        movaps(c, 6, 0);
        mulss(c, 6, low_ss(c, 3))?;
        let v = g.u32(at(c.ecx, 4))?;
        load_ss(c, 3, v);
        comiss(c, 3, low_ss(c, 1))?;
        subss(c, 2, low_ss(c, 6))?;
        if below(c) {
            movaps(c, 3, 1);
            let v = g.u32(at(c.ecx, 4))?;
            subss(c, 3, v)?;
        }
        comiss(c, 3, low_ss(c, 5))?;
        if above(c) {
            return blend_exponent(c, g);
        }
    }
    movaps(c, 0, 1);
    leave(c, g)
}

/// From `0x0f16d8`: the blended ratio, raised to the curve's exponent unless
/// it is exactly the clamped value.
fn blend_exponent(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let v = g.u32(at(c.ecx, 4))?;
    load_ss(c, 3, v);
    mulss(c, 0, low_ss(c, 4))?;
    addss(c, 0, low_ss(c, 2))?;
    divss(c, 0, low_ss(c, 3))?;
    comiss(c, 1, low_ss(c, 0))?;
    g.set_u32(at(c.esp, 4), low_ss(c, 3))?;
    g.set_u32(c.esp, low_ss(c, 0))?;
    if !above(c) {
        let v = g.u32(ONE)?;
        load_ss(c, 1, v);
        comiss(c, 0, low_ss(c, 1))?;
        if !above(c) {
            movaps(c, 1, 0);
        }
    }
    ucomiss(c, 1, low_ss(c, 0))?;
    lahf(c);
    test8(c, (c.eax >> 8) as u8 & 0x44);
    if parity(c) {
        return scale_and_leave(c, g);
    }
    let v = g.u32(c.esp)?;
    fld32(c, (0x0f_1712, 0xd904), c.esp, v)?;
    let v = g.u32(at(c.ecx, 0xc))?;
    fld32(c, (0x0f_1715, 0xd941), at(c.ecx, 0xc), v)?;
    g.call(c, POWER, 0x0f_171d)
}

fn scale_and_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    mulss(c, 0, low_ss(c, 3))?;
    leave(c, g)
}

fn leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 8);
    g.ret(c, 0)
}

pub(super) fn torque_curve_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    let v = g.u32(at(c.esp, 4))?;
    load_ss(c, 3, v);
    fstp32(c, g, (0x0f_1723, 0xd91c), c.esp)?;
    let v = g.u32(c.esp)?;
    load_ss(c, 0, v);
    scale_and_leave(c, g)
}

/// `0x0f1540(ebx: vehicle, stack: gear, angular velocity) -> xmm0`: the two
/// curves of the gear blended by the vehicle's `+0x380`; `ret 8`.
pub(super) fn gear_torque(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(TAGS)?;
    let v = g.u32(at(c.esp, 8))?;
    load_ss(c, 4, v);
    push(c, g, c.esi)?;
    c.esi = sx16(u32::from(g.u16(at(c.esp, 8))?));
    c.eax = c.ebx;
    c.esi = imul(c, c.esi, 0x44);
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.eax = g.u32(c.edi)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    let v = g.u32(at(c.edx, 0x26c))?;
    c.esi = add(c, c.esi, v);
    c.ecx = at(c.esi, 0x18);
    c.eax = c.ebx;
    g.call(c, TORQUE_CURVE, 0x0f_158b)
}

pub(super) fn gear_torque_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x0f_158b {
        let v = g.u32(ONE)?;
        load_ss(c, 1, v);
        let v = g.u32(at(c.edi, 0x380))?;
        subss(c, 1, v)?;
        let v = g.u32(at(c.esp, 0x10))?;
        load_ss(c, 4, v);
        mulss(c, 0, low_ss(c, 1))?;
        c.ecx = c.esi;
        c.eax = c.ebx;
        g.set_u32(at(c.esp, 0xc), low_ss(c, 0))?;
        return g.call(c, TORQUE_CURVE, 0x0f_15b4);
    }
    let v = g.u32(at(c.edi, 0x380))?;
    mulss(c, 0, v)?;
    let v = g.u32(at(c.esp, 0xc))?;
    load_ss(c, 1, v);
    c.edi = pop(c, g)?;
    addss(c, 1, low_ss(c, 0))?;
    movaps(c, 0, 1);
    c.esi = pop(c, g)?;
    g.ret(c, 8)
}

/// `0x0f5dc0(eax: vehicle) -> al`: whether the vehicle's up component is
/// below the cosine of the scenario's flip angle.
pub(super) fn is_flipped(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(OBJECTS)?;
    let v = g.u32(0x41_23ec)?;
    fld32(c, (0x0f_5dc6, 0xd905), 0x41_23ec, v)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(0x4e_034c)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.edx = g.u32(at(c.ecx, 0xf4))?;
    let v = g.u32(at(c.edx, 0x70))?;
    fsub32(c, (0x0f_5de7, 0xd862), at(c.edx, 0x70), v)?;
    fcos(c, (0x0f_5dea, 0xd9ff))?;
    let v = g.u32(at(c.eax, 0x84))?;
    fld32(c, (0x0f_5dec, 0xd980), at(c.eax, 0x84), v)?;
    fxch(c, (0x0f_5df2, 0xd9c9))?;
    fcompi(c, (0x0f_5df4, 0xdff1))?;
    fdrop(c, (0x0f_5df6, 0xddd8))?;
    let flipped = above(c);
    if flipped {
        set_low8(&mut c.eax, 1);
    } else {
        set_low8(&mut c.eax, 0);
        test8(c, 0);
    }
    g.ret(c, 0)
}
