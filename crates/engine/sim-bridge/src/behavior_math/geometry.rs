//! Float tests and writes over one actor, object or prop: leaves, apart from
//! `0x1be410`.

use runtime::{CpuAbi, Guest};

use super::cpu::*;

const ACTORS: u32 = 0x4f_55f0;
const OBJECTS: u32 = 0x4e_0300;
const RECORD: u32 = 0x888;

/// `0x1b3540(actor, _)`; `ret 8`.
pub(super) fn raise_flags(c: &mut CpuAbi, g: &mut Guest) -> Step {
    raise(c, g, false)
}

/// `0x1bce80(actor, _)`: `0x1b3540` with `+0x485` raised too; `ret 8`.
pub(super) fn raise_flags_and_hold(c: &mut CpuAbi, g: &mut Guest) -> Step {
    raise(c, g, true)
}

fn raise(c: &mut CpuAbi, g: &mut Guest, hold: bool) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    c.eax = add(c, c.eax, c.edx);
    set_low8(&mut c.ecx, 1);
    set_u8(g, at(c.eax, 0x4ae), c.ecx)?;
    set_u8(g, at(c.eax, 0x484), c.ecx)?;
    if hold {
        set_u8(g, at(c.eax, 0x485), c.ecx)?;
    }
    cmp(c, g.u32(at(c.eax, 0x26c))?, u32::MAX);
    if !equal(c) {
        load_ss(c, 0, g.u32(0x44_ae8c)?);
        store_ss(c, g, 0, at(c.eax, 0x4b4))?;
    }
    ret(c, g, 8)
}

/// `0x1bd3b0(object in ecx) -> al`: whether the length of the vector at
/// `+0x88` is past `0x45dc5c`.
pub(super) fn moving(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = c.ecx.wrapping_mul(3);
    c.ecx = g.u32(at(c.edx, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    fld32(c, g, 0x1b_d3c6, 0x181, at(c.ecx, 0x90))?;
    c.ecx = add(c, c.ecx, 0x88);
    fld32(c, g, 0x1b_d3d2, 0x141, at(c.ecx, 4))?;
    zero(c);
    set_low8(&mut c.eax, 0);
    fld32(c, g, 0x1b_d3d7, 0x101, c.ecx)?;
    fld_st(c, 0x1b_d3d9, 0x1c0, 0)?;
    fmul_st(c, 0x1b_d3db, 0x0c9, 1)?;
    fld_st(c, 0x1b_d3dd, 0x1c2, 2)?;
    fmul_st(c, 0x1b_d3df, 0x0cb, 3)?;
    faddp(c, 0x1b_d3e1, 0x6c1)?;
    fld_st(c, 0x1b_d3e3, 0x1c3, 3)?;
    fmul_st(c, 0x1b_d3e5, 0x0cc, 4)?;
    faddp(c, 0x1b_d3e7, 0x6c1)?;
    fsqrt(c, 0x1b_d3e9, 0x1fa)?;
    fstp_st(c, 0x1b_d3eb, 0x5db, 3)?;
    fstp_st(c, 0x1b_d3ed, 0x5d8, 0)?;
    fstp_st(c, 0x1b_d3ef, 0x5d8, 0)?;
    fld32(c, g, 0x1b_d3f1, 0x105, 0x45_dc5c)?;
    fcomip(c, 0x1b_d3f7, 0x7f1)?;
    fstp_st(c, 0x1b_d3f9, 0x5d8, 0)?;
    if above(c) {
        set_low8(&mut c.eax, 1);
    }
    ret(c, g, 0)
}

/// `0x1acd30(actor in eax, target in edx) -> al`.
pub(super) fn alarmed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(ACTORS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    push(c, g, c.esi)?;
    c.eax = add(c, c.eax, g.u32(at(c.ecx, 0x44))?);
    c.ecx = c.eax;
    zero(c);
    set_low8(&mut c.eax, 0);
    cmp16(c, g.u16(at(c.ecx, 0x328))?, 0xc);
    if less(c) {
        c.ecx = g.u32(at(c.ecx, 0x18))?;
        c.esi = g.u32(OBJECTS)?;
        c.esi = g.u32(at(c.esi, 0x44))?;
        c.ecx = and(c, c.ecx, 0xffff);
        c.ecx = c.ecx.wrapping_mul(3);
        c.ecx = g.u32(at(c.esi, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
        c.esi = sx16(g.u16(at(c.ecx, 0x346))?);
        cmp16(c, g.u16(at(c.esi, c.ecx).wrapping_add(0x36))?, 5);
        if equal(c) {
            load_ss(c, 0, g.u32(0x45_dc0c)?);
            comiss(c, 0x1a_cd83, 0, g.u32(at(c.edx, 0x28))?)?;
            if above(c) {
                set_low8(&mut c.eax, 1);
            }
        } else {
            cmp8(c, g.u8(at(c.edx, 0x27))?, 1);
            if !less(c) {
                set_low8(&mut c.eax, 1);
            }
        }
    } else {
        set_low8(&mut c.eax, 1);
    }
    c.esi = pop(c, g)?;
    ret(c, g, 0)
}

/// `0x1b0710(object in eax, actor in ecx, out radius in edx, out scaled
/// radius in esi)`.
pub(super) fn radii(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, 0, g.u32(0x44_5420)?);
    push(c, g, c.edi)?;
    c.edi = g.u32(OBJECTS)?;
    c.edi = g.u32(at(c.edi, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.edi = g.u32(at(c.edi, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.eax = or(c, c.eax, u32::MAX);
    cmp16(c, g.u16(at(c.edi, 0x1fc))?, c.eax as u16);
    if equal(c) {
        c.edi = g.u32(ACTORS)?;
        c.edi = g.u32(at(c.edi, 0x44))?;
        c.ecx = and(c, c.ecx, 0xffff);
        c.ecx = imul(c, c.ecx, RECORD);
        cmp(c, g.u32(at(c.ecx, c.edi).wrapping_add(0x26c))?, c.eax);
        if equal(c) {
            load_ss(c, 0, g.u32(0x44_541c)?);
        }
    }
    test(c, c.edx);
    c.edi = pop(c, g)?;
    if !equal(c) {
        store_ss(c, g, 0, c.edx)?;
    }
    test(c, c.esi);
    if !equal(c) {
        mulss(c, 0x1b_076d, 0, g.u32(0x45_dc8c)?)?;
        store_ss(c, g, 0, c.esi)?;
    }
    ret(c, g, 0)
}

/// `0x1b7860(actor, {.., vector at +0x10})`; `ret 8`.
pub(super) fn face_along(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(at(c.esp, 8))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    c.eax = add(c, c.eax, c.edx);
    g.set_u32(at(c.eax, 0x450), 0x0700_00c9)?;
    c.ecx = add(c, c.ecx, 0x10);
    fld32(c, g, 0x1b_788b, 0x141, at(c.ecx, 8))?;
    fmul32(c, g, 0x1b_788e, 0x088, at(c.eax, 0x298))?;
    fld32(c, g, 0x1b_7894, 0x141, at(c.ecx, 4))?;
    fmul32(c, g, 0x1b_7897, 0x088, at(c.eax, 0x294))?;
    faddp(c, 0x1b_789d, 0x6c1)?;
    fld32(c, g, 0x1b_789f, 0x101, c.ecx)?;
    fmul32(c, g, 0x1b_78a1, 0x088, at(c.eax, 0x290))?;
    faddp(c, 0x1b_78a7, 0x6c1)?;
    fld64(c, g, 0x1b_78a9, 0x505, 0x45_de18)?;
    fxch(c, 0x1b_78af, 0x1c9)?;
    fcomip(c, 0x1b_78b1, 0x7f1)?;
    fstp_st(c, 0x1b_78b3, 0x5d8, 0)?;
    if above(c) {
        push(c, g, c.esi)?;
        set_u8(g, at(c.eax, 0x456), 1)?;
        c.esi = g.u32(c.ecx)?;
        c.edx = at(c.eax, 0x458);
        g.set_u32(c.edx, c.esi)?;
        c.esi = g.u32(at(c.ecx, 4))?;
        g.set_u32(at(c.edx, 4), c.esi)?;
        c.ecx = g.u32(at(c.ecx, 8))?;
        g.set_u32(at(c.edx, 8), c.ecx)?;
        c.esi = pop(c, g)?;
    }
    c.ecx = zero(c);
    set_u8(g, at(c.eax, 0x488), c.ecx)?;
    set_u16(g, at(c.eax, 0x41c), 2)?;
    set_u16(g, at(c.eax, 0x420), c.ecx)?;
    ret(c, g, 8)
}

/// `0x1c18f0(actor, {.., +0x10 wanted, +0x11 latched})`; `ret 8`.
pub(super) fn prop_stance(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    c.ecx = g.u32(at(c.eax, c.edx).wrapping_add(0x338))?;
    c.eax = add(c, c.eax, c.edx);
    c.edx = g.u32(0x50_2418)?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = imul(c, c.ecx, 0x3c);
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.edx, 0x44))?;
    c.edx = g.u32(at(c.esp, 0x10))?;
    set_u16(g, at(c.eax, 0x41c), 4)?;
    set_u16(g, at(c.eax, 0x420), 2)?;
    set_low8(&mut c.ebx, u32::from(g.u8(at(c.edx, 0x11))?));
    c.ecx = add(c, c.ecx, c.esi);
    test8(c, c.ebx as u8);
    let mut latch = !equal(c);
    if !latch {
        set_low8(&mut c.ebx, u32::from(g.u8(at(c.edx, 0x10))?));
        test8(c, c.ebx as u8);
        if !equal(c) {
            load_ss(c, 0, g.u32(0x45_dc88)?);
            comiss(c, 0x1c_1953, 0, g.u32(at(c.ecx, 0x28))?)?;
            latch = above(c);
        }
    }
    if latch {
        set_low8(&mut c.ebx, 1);
        set_u8(g, at(c.edx, 0x11), c.ebx)?;
        c.esi = pop(c, g)?;
        set_u8(g, at(c.eax, 0x449), c.ebx)?;
    } else {
        load_ss(c, 0, g.u32(0x45_dbf4)?);
        comiss(c, 0x1c_1961, 0, g.u32(at(c.ecx, 0x28))?)?;
        set_low8(&mut c.ebx, 1);
        if above(c) {
            set_u8(g, at(c.eax, 0x44a), c.ebx)?;
        }
        c.esi = pop(c, g)?;
        set_u8(g, at(c.eax, 0x483), c.ebx)?;
        set_u8(g, at(c.eax, 0x449), c.ebx)?;
    }
    c.ebx = pop(c, g)?;
    ret(c, g, 8)
}

/// `0x1be410(out position in eax, object in esi, actor in edi) -> al`.
pub(super) fn aim_point(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x74);
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(ACTORS)?;
    load_ss(c, 0, g.u32(0x45_dc5c)?);
    push(c, g, c.ebx)?;
    c.ebx = c.eax;
    c.eax = c.esi;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = c.edi;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    c.ecx = g.u32(at(c.eax, c.edx).wrapping_add(0x54))?;
    store_ss(c, g, 0, at(c.esp, 8))?;
    call(c, g, 0x1e_4a50, 0x1b_e45b)
}

pub(super) fn aim_point_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x1b_e45b {
        test(c, c.eax);
        if !equal(c) {
            load_ss(c, 0, g.u32(at(c.eax, 4))?);
            store_ss(c, g, 0, at(c.esp, 8))?;
        }
        c.ecx = g.u32(at(c.esp, 8))?;
        c.eax = at(c.esp, 0xc);
        push(c, g, c.eax)?;
        push(c, g, c.ecx)?;
        push(c, g, c.esi)?;
        c.eax = c.edi;
        return call(c, g, 0x26_fc80, 0x1b_e47c);
    }
    test8(c, c.eax as u8);
    if equal(c) {
        c.edx = at(c.ebp, 0x30);
        c.ecx = g.u32(c.edx)?;
        c.eax = c.ebx;
        g.set_u32(c.eax, c.ecx)?;
        c.ecx = g.u32(at(c.edx, 4))?;
        g.set_u32(at(c.eax, 4), c.ecx)?;
        c.edx = g.u32(at(c.edx, 8))?;
        g.set_u32(at(c.eax, 8), c.edx)?;
        load_ss(c, 0, g.u32(at(c.ebp, 0x3c))?);
        addss(c, 0x1b_e49a, 0, g.u32(at(c.ebx, 8))?)?;
        store_ss(c, g, 0, at(c.ebx, 8))?;
    }
    c.ebp = pop(c, g)?;
    set_low8(&mut c.eax, 1);
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x74);
    ret(c, g, 0)
}
