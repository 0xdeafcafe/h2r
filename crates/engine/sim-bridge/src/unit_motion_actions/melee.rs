//! `bipeds`: which quadrant of a biped a hit came from.

use super::{Exit, Trap, cpu::*};
use runtime::{CpuAbi, Guest};

const ZERO_VECTOR: u32 = 0x0046_87a4;
const FORWARD_VECTOR: u32 = 0x0046_87b0;

/// `0xe64e0`: the side of the biped facing `[esi]`, up `[edi]`, that the
/// direction at `eax` comes from, to `*[esp+0xc]`, and that side's vector to
/// `*[esp+8]`. `[esp+4]` keeps the direction's height.
pub(super) fn facing_quadrant(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esp = sub(c, c.esp, 0x38);
    c.ecx = low8(c.ecx, byte(m, c.esp, 0x3c)?);
    c.edx = field(m, c.eax, 4)?;
    let keeps_height = logic8(c, c.ecx) != 0;
    c.ecx = m.u32(c.eax)?;
    c.eax = field(m, c.eax, 8)?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = local(c, m, 0x48)?;
    set_local(c, m, 0x18, c.eax)?;
    c.ebx = low8(c.ebx, 1);
    set_local(c, m, 0x14, c.edx)?;
    set_local(c, m, 0x10, c.ecx)?;
    c.eax = c.esp.wrapping_add(0x10);
    if keeps_height {
        return m.call(c, 0x0003_0bf0, 0x000e_6510).map_err(Trap::from);
    }
    clear(c, 0);
    store_ss(c, m, 0, c.esp, 0x18)?;
    m.call(c, 0x0003_0bf0, 0x000e_6576).map_err(Trap::from)
}

/// The direction did not normalise: take the up vector.
fn take_up(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.ecx = c.edi;
    c.edx = m.u32(c.ecx)?;
    c.eax = field(m, c.ecx, 4)?;
    c.ecx = field(m, c.ecx, 8)?;
    set_local(c, m, 0x10, c.edx)?;
    set_local(c, m, 0x14, c.eax)?;
    set_local(c, m, 0x18, c.ecx)?;
    c.ebx = low8(c.ebx, logic8(c, 0));
    Ok(())
}

pub(super) fn facing_quadrant_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x000e_6510 => {
            clear(c, 6);
            compare(c, 0xe6513, simd::ucomiss, 0, low_ss(c, 6))?;
            if !lahf_parity(c) {
                take_up(c, m)?;
            }
            c.edx = m.u32(ZERO_VECTOR)?;
            c.eax = m.u32(c.edx)?;
            c.ecx = field(m, c.edx, 4)?;
            c.edx = field(m, c.edx, 8)?;
            load_ss(c, m, 3, c.esp, 0x10)?;
            load_ss(c, m, 0, c.esp, 0x14)?;
            set_local(c, m, 0x28, c.eax)?;
            load_ss(c, m, 5, c.esp, 0x28)?;
            set_local(c, m, 0x2c, c.ecx)?;
            load_ss(c, m, 2, c.esp, 0x2c)?;
            set_local(c, m, 0x30, c.edx)?;
            choose(c, m)
        }
        0x000e_6576 => {
            clear(c, 1);
            compare(c, 0xe6579, simd::ucomiss, 0, low_ss(c, 1))?;
            if !lahf_parity(c) {
                take_up(c, m)?;
            }
            load_ss(c, m, 0, c.esp, 0x14)?;
            load_ss(c, m, 3, c.esp, 0x10)?;
            clear(c, 6);
            movaps(c, 5, 1);
            ss(c, 0xe65ac, simd::subss, 5, low_ss(c, 0))?;
            movaps(c, 2, 3);
            store_ss(c, m, 5, c.esp, 0x28)?;
            store_ss(c, m, 2, c.esp, 0x2c)?;
            store_ss(c, m, 1, c.esp, 0x30)?;
            choose(c, m)
        }
        0x000e_6621 => quadrant_leave(c, m),
        _ => unreachable!("facing quadrant resume {pc:#x}"),
    }
}

fn quadrant_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x38);
    m.ret(c, 0xc).map_err(Trap::from)
}

/// With no direction to compare, the facing vector stands for the hit.
fn unmoved(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = local(c, m, 0x4c)?;
    if logic(c, c.eax) != 0 {
        m.set_u16(c.eax, 0)?;
    }
    if logic(c, c.ebp) == 0 {
        return quadrant_leave(c, m);
    }
    c.eax = low8(c.eax, byte(m, c.esp, 0x44)?);
    if logic8(c, c.eax) != 0 {
        let (from, to) = (c.esi, c.ebp);
        copy3(c, m, from, to, [edx, eax, ecx])?;
        return quadrant_leave(c, m);
    }
    c.eax = m.u32(c.esi)?;
    c.edx = c.ebp;
    m.set_u32(c.edx, c.eax)?;
    c.ecx = field(m, c.esi, 4)?;
    set_field(m, c.edx, 4, c.ecx)?;
    c.eax = field(m, c.esi, 8)?;
    set_field(m, c.edx, 8, c.eax)?;
    c.ecx = c.esp.wrapping_add(0x10);
    c.eax = c.ebp;
    store_ss(c, m, 6, c.ebp, 8)?;
    m.call(c, 0x0012_01a0, 0x000e_6621).map_err(Trap::from)
}

/// The four side vectors sit at `[esp+0x10]`, twelve bytes apart; `xmm0`
/// gets the direction along the facing and `xmm1` across it.
fn choose(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if logic8(c, c.ebx) == 0 {
        return unmoved(c, m);
    }
    load_ss(c, m, 4, c.esp, 0x18)?;
    c.eax = low8(c.eax, byte(m, c.esp, 0x44)?);
    let keeps_height = logic8(c, c.eax) != 0;
    for (from, off, pc) in [
        (3, 0x1c, 0xe6638),
        (0, 0x20, 0xe6645),
        (4, 0x24, 0xe6652),
        (5, 0x34, 0xe665f),
    ] {
        movaps(c, 1, 6);
        ss(c, pc, simd::subss, 1, low_ss(c, from))?;
        store_ss(c, m, 1, c.esp, off)?;
    }
    movaps(c, 1, 6);
    ss(c, 0xe666c, simd::subss, 1, low_ss(c, 2))?;
    ss(c, 0xe6670, simd::mulss, 2, field(m, c.esi, 4)?)?;
    store_ss(c, m, 1, c.esp, 0x38)?;
    movaps(c, 1, 6);
    ss(c, 0xe667e, simd::subss, 1, field(m, c.esp, 0x30)?)?;
    store_ss(c, m, 1, c.esp, 0x3c)?;
    load_ss(c, m, 1, c.edi, 4)?;
    ss(c, 0xe668f, simd::mulss, 1, low_ss(c, 0))?;
    ss(c, 0xe6693, simd::mulss, 0, field(m, c.esi, 4)?)?;
    if keeps_height {
        load_ss(c, m, 7, c.edi, 8)?;
        ss(c, 0xe669f, simd::mulss, 7, low_ss(c, 4))?;
        ss(c, 0xe66a3, simd::mulss, 4, field(m, c.esi, 8)?)?;
        ss(c, 0xe66a8, simd::addss, 1, low_ss(c, 7))?;
        load_ss(c, m, 7, c.edi, 0)?;
        ss(c, 0xe66b0, simd::mulss, 7, low_ss(c, 3))?;
        ss(c, 0xe66b4, simd::addss, 1, low_ss(c, 7))?;
        store_ss(c, m, 1, c.esp, 0x44)?;
        load_ss(c, m, 1, c.esi, 0)?;
        ss(c, 0xe66c2, simd::mulss, 1, low_ss(c, 3))?;
        load_ss(c, m, 3, c.esp, 0x30)?;
        ss(c, 0xe66cc, simd::mulss, 3, field(m, c.esi, 8)?)?;
        ss(c, 0xe66d1, simd::addss, 1, low_ss(c, 0))?;
        load_ss(c, m, 0, c.esi, 0)?;
        ss(c, 0xe66d9, simd::mulss, 0, low_ss(c, 5))?;
        ss(c, 0xe66dd, simd::addss, 1, low_ss(c, 4))?;
        ss(c, 0xe66e1, simd::addss, 0, low_ss(c, 3))?;
    } else {
        load_ss(c, m, 4, c.edi, 0)?;
        ss(c, 0xe66eb, simd::mulss, 4, low_ss(c, 3))?;
        ss(c, 0xe66ef, simd::addss, 1, low_ss(c, 4))?;
        store_ss(c, m, 1, c.esp, 0x44)?;
        load_ss(c, m, 1, c.esi, 0)?;
        ss(c, 0xe66fd, simd::mulss, 1, low_ss(c, 3))?;
        ss(c, 0xe6701, simd::addss, 1, low_ss(c, 0))?;
        load_ss(c, m, 0, c.esi, 0)?;
        ss(c, 0xe6709, simd::mulss, 0, low_ss(c, 5))?;
    }
    compare_axes(c, m)
}

fn compare_axes(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(FORWARD_VECTOR)?;
    fld(c, (0xe6712, 0x144), m, c.esp, 0x44)?;
    load_ss(c, m, 3, c.eax, 4)?;
    fabs(c, (0xe671b, 0x1e1))?;
    ss(c, 0xe671d, simd::mulss, 3, field(m, c.esi, 4)?)?;
    ss(c, 0xe6722, simd::addss, 0, low_ss(c, 2))?;
    load_ss(c, m, 2, c.eax, 8)?;
    ss(c, 0xe672b, simd::mulss, 2, field(m, c.esi, 8)?)?;
    ss(c, 0xe6730, simd::addss, 2, low_ss(c, 3))?;
    load_ss(c, m, 3, c.esi, 0)?;
    ss(c, 0xe6738, simd::mulss, 3, m.u32(c.eax)?)?;
    fld(c, (0xe673c, 0x105), m, 0x0045_dbbc, 0)?;
    ss(c, 0xe6742, simd::addss, 2, low_ss(c, 3))?;
    store_ss(c, m, 2, c.esp, 0xc)?;
    load_ss(c, m, 2, 0x0044_ae90, 0)?;
    fcomip(c, (0xe6754, 0x7f1))?;
    fstp_st(c, (0xe6756, 0x5d8), 0)?;
    store_ss(c, m, 1, c.esp, 0x48)?;
    store_ss(c, m, 2, c.esp, 8)?;
    if above(c) {
        load_ss(c, m, 2, 0x0045_dd30, 0)?;
        store_ss(c, m, 2, c.esp, 8)?;
    }
    fld(c, (0xe6774, 0x144), m, c.esp, 0x48)?;
    fabs(c, (0xe6778, 0x1e1))?;
    fld(c, (0xe677a, 0x144), m, c.esp, 8)?;
    fxch(c, (0xe677e, 0x1c9))?;
    fcomip(c, (0xe6780, 0x7f1))?;
    fstp_st(c, (0xe6782, 0x5d8), 0)?;
    c.ecx = low8(c.ecx, if above(c) { 1 } else { logic8(c, 0) });
    fld(c, (0xe678c, 0x144), m, c.esp, 0xc)?;
    fabs(c, (0xe6790, 0x1e1))?;
    fld(c, (0xe6792, 0x105), m, 0x0045_dc84, 0)?;
    fxch(c, (0xe6798, 0x1c9))?;
    fcomip(c, (0xe679a, 0x7f1))?;
    fstp_st(c, (0xe679c, 0x5d8), 0)?;
    c.eax = low8(c.eax, if above(c) { 1 } else { logic8(c, 0) });
    let across = logic8(c, c.ecx) != 0 || logic8(c, c.eax) != 0;
    let (r, sides) = if across { (1, [0, 1]) } else { (0, [2, 3]) };
    compare(
        c,
        if across { 0xe67c1 } else { 0xe67ae },
        simd::comiss,
        r,
        low_ss(c, 6),
    )?;
    c.eax = if !below(c) {
        if sides[0] == 0 { logic(c, 0) } else { sides[0] }
    } else {
        sides[1]
    };
    c.ecx = local(c, m, 0x4c)?;
    if logic(c, c.ecx) != 0 {
        m.set_u16(c.ecx, c.eax as u16)?;
    }
    if logic(c, c.ebp) == 0 {
        return quadrant_leave(c, m);
    }
    c.ecx = c.eax.wrapping_mul(3);
    c.edx = c.esp.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0x10);
    let side = c.edx;
    c.eax = m.u32(side)?;
    c.ecx = field(m, side, 4)?;
    c.edx = field(m, side, 8)?;
    for (off, value) in [(0, c.eax), (4, c.ecx), (8, c.edx)] {
        set_field(m, c.ebp, off, value)?;
    }
    quadrant_leave(c, m)
}
