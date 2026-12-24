//! Weapon methods with float or shift contracts: the owner's update, setting
//! the current amount, the trigger's position, the kill report and a
//! magazine's total rounds.

use runtime::{CpuAbi, Guest};

use super::cpu::*;

const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const ONE: u32 = 0x45_dbc0;
const DIRTY: u32 = 0x0b_7360;
const ROUNDS_CHANGED: u32 = 0x0a_7cd0;

/// `eax = [headers + 3 * eax * 4 + 8]`, after `and eax, 0xffff`.
fn object_of_eax(c: &mut CpuAbi, g: &Guest, headers: u32) -> Fault<u32> {
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    g.u32(at(headers, c.eax.wrapping_mul(4).wrapping_add(8)))
}

/// `0x100430(stack: weapon, unit state, heat)`; `ret 0x0c`.
pub(super) fn owner_update(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let v = g.u32(at(c.esp, 0xc))?;
    fld32(c, (0x10_0430, 0xd944), at(c.esp, 0xc), v)?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(OBJECTS)?;
    let v = g.u32(0x45_dc38)?;
    fmul32(c, (0x10_043b, 0xd80d), 0x45_dc38, v)?;
    c.ecx = g.u32(at(c.ebx, 0x44))?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0xc))?;
    c.eax = c.ebp;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.ecx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.edx = g.u32(c.esi)?;
    c.eax = g.u32(TAGS)?;
    let v = g.u16(at(c.esp, 0x14))?;
    set_low16(&mut c.ecx, u32::from(v));
    c.edx = and(c, c.edx, 0xffff);
    c.edx = shl(c, c.edx, 4);
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.edx, c.eax).wrapping_add(8))?;
    set_u16(g, at(c.esi, 0x16e), c.ecx)?;
    g.call(c, 0x32_2b0c, 0x10_047e)
}

/// From `0x100501`: mark the weapon when any state bit changed.
fn owner_updated(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let v = g.u32(at(c.esp, 0x18))?;
    test(c, v & 0x1df);
    if !equal(c) {
        c.eax = c.ebp;
        return g.call(c, DIRTY, 0x10_0512);
    }
    owner_leave(c, g)
}

fn owner_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0xc)
}

pub(super) fn owner_update_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x10_047e => {
            g.set_u8(at(c.esi, 0x170), c.eax as u8)?;
            c.eax = g.u32(at(c.edi, 0x2c8))?;
            test(c, c.eax);
            if less_or_equal(c) {
                return owner_updated(c, g);
            }
            c.edx = g.u32(at(c.edi, 0x2cc))?;
            let kind = g.u16(at(c.edx, 6))?;
            cmp16(c, kind, 5);
            if !equal(c) {
                return owner_updated(c, g);
            }
            let state = g.u8(at(c.esi, 0x20c))?;
            cmp8(c, state, 6);
            if equal(c) {
                return owner_updated(c, g);
            }
            c.eax = c.ebp;
            g.call(c, 0x10_1f20, 0x10_04ab)
        }
        0x10_04ab => {
            cmp(c, c.eax, u32::MAX);
            if equal(c) {
                return owner_updated(c, g);
            }
            c.edx = g.u32(at(c.ebx, 0x44))?;
            c.ecx = c.eax;
            c.ecx = and(c, c.ecx, 0xffff);
            c.ecx = c.ecx.wrapping_mul(3);
            c.ecx = g.u32(at(c.edx, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
            let v = g.u32(at(c.ecx, 0x13c))?;
            cmp(c, v, u32::MAX);
            if equal(c) {
                return owner_updated(c, g);
            }
            c.edx = at(c.esp, 0x14);
            push(c, g, c.edx)?;
            c.ecx = at(c.esp, 0x20);
            push(c, g, c.ecx)?;
            g.call(c, 0x10_61c0, 0x10_04da)
        }
        0x10_04da => {
            test8(c, c.eax as u8);
            if !equal(c) {
                c.edx = g.u32(at(c.esp, 0x1c))?;
                let v = g.u8(at(c.esp, 0x14))?;
                set_low8(&mut c.eax, u32::from(v));
                c.ecx = g.u32(0x51_0c54)?;
                g.set_u32(at(c.esi, 0x194), c.edx)?;
                g.set_u8(at(c.esi, 0x177), c.eax as u8)?;
                c.edx = g.u32(at(c.ecx, 8))?;
                g.set_u32(at(c.esi, 0x24c), c.edx)?;
            }
            owner_updated(c, g)
        }
        _ => owner_leave(c, g),
    }
}

/// `0x101a10(ebx: weapon, stack: amount)`: the fraction of the weapon's
/// amount that is left, as age or rounds; `ret 4`.
pub(super) fn set_current_amount(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(TAGS)?;
    c.eax = c.ebx;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.eax = g.u32(c.esi)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.ecx = c.ebx;
    g.call(c, 0x10_1d20, 0x10_1a45)
}

pub(super) fn set_current_amount_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x10_1a45 => clamp_amount(c, g),
        0x10_1a7f => {
            c.eax = c.ebx;
            g.call(c, ROUNDS_CHANGED, 0x10_1a86)
        }
        0x10_1af6 => {
            c.eax = c.ebx;
            g.call(c, ROUNDS_CHANGED, 0x10_1afd)
        }
        _ => {
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            c.ecx = pop(c, g)?;
            g.ret(c, 4)
        }
    }
}

fn clamp_amount(c: &mut CpuAbi, g: &mut Guest) -> Step {
    clear(c, 2);
    let v = g.u32(at(c.esp, 0x10))?;
    load_ss(c, 0, v);
    comiss(c, 2, low_ss(c, 0))?;
    let v = g.u32(ONE)?;
    load_ss(c, 1, v);
    if above(c) {
        movaps(c, 0, 2);
    } else {
        comiss(c, 0, low_ss(c, 1))?;
        if above(c) {
            movaps(c, 0, 1);
        }
    }
    test8(c, c.eax as u8);
    if !equal(c) {
        subss(c, 1, low_ss(c, 0))?;
        c.eax = c.ebx;
        g.set_u32(at(c.esi, 0x184), low_ss(c, 1))?;
        return g.call(c, DIRTY, 0x10_1a7f);
    }
    c.eax = g.u32(at(c.edi, 0x2c0))?;
    test(c, c.eax);
    if !less_or_equal(c) {
        set_rounds(c, g)?;
    }
    c.eax = c.ebx;
    g.call(c, DIRTY, 0x10_1af6)
}

/// From `0x101a96`: move the first magazine's loaded rounds to the fraction
/// of its capacity, keeping the total.
fn set_rounds(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.ecx = g.u32(at(c.edi, 0x2c4))?;
    c.edx = sx16(u32::from(g.u16(at(c.ecx, 0xa))?));
    cvtsi2ss(c, 1, c.edx)?;
    mulss(c, 1, low_ss(c, 0))?;
    g.set_u32(at(c.esp, 0x10), low_ss(c, 1))?;
    let v = g.u32(at(c.esp, 0x10))?;
    fld32(c, (0x10_1aae, 0xd944), at(c.esp, 0x10), v)?;
    fistp32(c, g, (0x10_1ab2, 0xdb5c), at(c.esp, 8))?;
    let v = g.u16(at(c.esi, 0x22a))?;
    set_low16(&mut c.eax, u32::from(v));
    c.edx = g.u32(at(c.esp, 8))?;
    let ax = sub16(c, c.eax as u16, c.edx as u16);
    set_low16(&mut c.eax, u32::from(ax));
    let total = g.u16(at(c.esi, 0x22c))?;
    let ax = add16(c, c.eax as u16, total);
    set_low16(&mut c.eax, u32::from(ax));
    test16(c, ax);
    if less(c) {
        c.eax = zero(c);
    } else {
        c.ecx = sx16(u32::from(g.u16(at(c.ecx, 0xc))?));
        cmp16(c, c.eax as u16, c.ecx as u16);
        if !less_or_equal(c) {
            c.eax = c.ecx;
        }
        c.eax = sx16(c.eax);
    }
    set_u16(g, at(c.esi, 0x22a), c.eax)?;
    set_u16(g, at(c.esi, 0x22c), c.edx)
}

/// `0x101b80(ecx: weapon, esi: out position, stack: barrel) -> al`: the mean
/// of the barrel's trigger marker positions; `ret 4`.
pub(super) fn trigger_position(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = 0x1c04;
    g.call(c, 0x32_0560, 0x10_1b8a)
}

pub(super) fn trigger_position_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x10_1b8a => {
            push(c, g, c.ebx)?;
            push(c, g, c.edi)?;
            c.edi = c.ecx;
            c.eax = c.edi;
            g.set_u8(at(c.esp, 0xb), 0)?;
            g.call(c, 0x10_1ec0, 0x10_1b9a)
        }
        0x10_1b9a => {
            c.ecx = sx16(u32::from(g.u16(at(c.esp, 0x1c10))?));
            c.edx = c.edi;
            c.ebx = c.eax;
            g.call(c, 0x10_1b10, 0x10_1bab)
        }
        0x10_1bab => {
            push(c, g, 0x40)?;
            push(c, g, c.eax)?;
            push(c, g, c.ebx)?;
            set_low8(&mut c.ecx, 0);
            test8(c, 0);
            c.ebx = at(c.esp, 0x18);
            g.call(c, 0x0b_8d30, 0x10_1bba)
        }
        _ => average_markers(c, g),
    }
}

fn average_markers(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test16(c, c.eax as u16);
    if less_or_equal(c) {
        let v = g.u8(at(c.esp, 0xb))?;
        set_low8(&mut c.eax, u32::from(v));
        c.edi = pop(c, g)?;
        c.ebx = pop(c, g)?;
        c.esp = add(c, c.esp, 0x1c04);
        return g.ret(c, 4);
    }
    c.ecx = g.u32(0x46_8788)?;
    c.edi = g.u32(c.ecx)?;
    c.edx = c.esi;
    g.set_u32(c.edx, c.edi)?;
    c.edi = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.edx, 4), c.edi)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.edx, 8), c.ecx)?;
    for (register, offset) in [(0, 0), (1, 4), (2, 8)] {
        let v = g.u32(at(c.esi, offset))?;
        load_ss(c, register, v);
    }
    c.ecx = at(c.esp, 0x74);
    c.edx = c.eax & 0xffff;
    loop {
        let v = g.u32(c.ecx.wrapping_sub(8))?;
        load_ss(c, 3, v);
        let v = g.u32(c.ecx)?;
        addss(c, 2, v)?;
        addss(c, 3, low_ss(c, 0))?;
        movaps(c, 0, 3);
        let v = g.u32(c.ecx.wrapping_sub(4))?;
        load_ss(c, 3, v);
        c.ecx = add(c, c.ecx, 0x70);
        c.edx = dec(c, c.edx);
        addss(c, 3, low_ss(c, 1))?;
        movaps(c, 1, 3);
        if equal(c) {
            break;
        }
    }
    g.set_u32(at(c.esi, 4), low_ss(c, 1))?;
    c.edx = sx16(c.eax);
    g.set_u32(c.esi, low_ss(c, 0))?;
    let v = g.u32(ONE)?;
    load_ss(c, 0, v);
    cvtsi2ss(c, 1, c.edx)?;
    divss(c, 0, low_ss(c, 1))?;
    let v = g.u32(c.esi)?;
    load_ss(c, 1, v);
    mulss(c, 1, low_ss(c, 0))?;
    g.set_u32(c.esi, low_ss(c, 1))?;
    movaps(c, 1, 3);
    mulss(c, 1, low_ss(c, 0))?;
    g.set_u32(at(c.esi, 4), low_ss(c, 1))?;
    movaps(c, 1, 2);
    c.edi = pop(c, g)?;
    g.set_u32(at(c.esi, 8), low_ss(c, 2))?;
    mulss(c, 1, low_ss(c, 0))?;
    g.set_u32(at(c.esi, 8), low_ss(c, 1))?;
    set_low8(&mut c.eax, 1);
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x1c04);
    g.ret(c, 4)
}

/// `0x101c80(eax: weapon, stack: object)`: heat a weapon that counts its
/// kills; `ret 4`.
pub(super) fn report_kill(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = c.eax;
    c.eax = object_of_eax(c, g, c.edx)?;
    c.ecx = g.u32(c.eax)?;
    c.ecx = and(c, c.ecx, 0xffff);
    push(c, g, c.esi)?;
    c.esi = g.u32(TAGS)?;
    c.ecx = shl(c, c.ecx, 4);
    c.edx = g.u32(at(c.ecx, c.esi).wrapping_add(8))?;
    c.eax = g.u32(at(c.edx, 0x12c))?;
    c.eax = shr(c, c.eax, 0x1a);
    test8(c, c.eax as u8 & 1);
    if equal(c) {
        return report_done(c, g);
    }
    c.ecx = g.u32(0x4e_6948)?;
    let v = g.u32(at(c.ecx, 8))?;
    cmp(c, v, 1);
    if !equal(c) {
        return report_done(c, g);
    }
    c.eax = g.u32(at(c.esp, 0xc))?;
    push(c, g, 3)?;
    g.call(c, 0x0b_adc0, 0x10_1cd2)
}

fn report_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 4)
}

pub(super) fn report_kill_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc != 0x10_1cd2 {
        return report_done(c, g);
    }
    test(c, c.eax);
    if equal(c) {
        return report_done(c, g);
    }
    c.edx = g.u32(c.eax)?;
    let v = g.u32(ONE)?;
    load_ss(c, 0, v);
    c.edx = and(c, c.edx, 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.eax = g.u32(at(c.edx, c.esi).wrapping_add(8))?;
    c.eax = sx16(u32::from(g.u16(at(c.eax, 0xc0))?));
    cmp(c, c.eax, 4);
    if !less(c) {
        cmp(c, c.eax, 5);
        if less_or_equal(c) {
            let v = g.u32(0x45_dc20)?;
            load_ss(c, 0, v);
        }
    }
    let v = g.u32(0x45_dc68)?;
    mulss(c, 0, v)?;
    g.call(c, 0x10_1db0, 0x10_1d13)
}

/// `0x100b40(eax: magazine, edx: weapon, stack: unit) -> eax`: the magazine's
/// total rounds plus what `0x1008f0` counts; `ret 4`.
pub(super) fn rounds_total(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.esi)?;
    c.esi = g.u32(OBJECTS)?;
    c.esi = g.u32(at(c.esi, 0x44))?;
    push(c, g, c.edi)?;
    c.ecx = c.edx;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = c.ecx.wrapping_mul(3);
    c.ecx = g.u32(at(c.esi, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    c.edi = c.eax;
    c.edi = shl(c, c.edi, 4);
    c.esi = at(c.ecx, c.edi).wrapping_add(0x224);
    c.ecx = g.u32(at(c.esp, 0xc))?;
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    g.call(c, 0x10_08f0, 0x10_0b71)
}

pub(super) fn rounds_total_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    c.edx = sx16(u32::from(g.u16(at(c.esi, 8))?));
    c.edi = pop(c, g)?;
    c.eax = add(c, c.eax, c.edx);
    c.esi = pop(c, g)?;
    g.ret(c, 4)
}
