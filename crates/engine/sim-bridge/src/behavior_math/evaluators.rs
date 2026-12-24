//! Behaviour evaluators `(actor, out) -> ax`: each asks the guest for a tuning
//! block, gates on a float in it, and answers a behaviour code or the none
//! value at `0x46fbe4`.

use runtime::{CpuAbi, Guest};

use super::cpu::*;

const ACTORS: u32 = 0x4f_55f0;
const PROPS: u32 = 0x50_2418;
const NONE: u32 = 0x46_fbe4;
const ZERO: u32 = 0x45_dbd8;
const RECORD: u32 = 0x888;
const PROP: u32 = 0x3c;

/// `mov esi, ebx` to the actor's offset in the pool.
fn offset_in_esi(c: &mut CpuAbi) {
    c.esi = c.ebx;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, RECORD);
}

/// The prologue of the evaluators that keep `ebx`, `esi` and `edi`, with the
/// pool base in `base`: `true` when the actor has a target prop.
fn enter_with_prop(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = g.u32(ACTORS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    push(c, g, c.esi)?;
    offset_in_esi(c);
    c.eax = g.u32(at(c.esi, c.ecx).wrapping_add(0x338))?;
    c.esi = add(c, c.esi, c.ecx);
    cmp(c, c.eax, u32::MAX);
    push(c, g, c.edi)?;
    c.edi = g.u32(NONE)?;
    Ok(!equal(c))
}

/// `mov ax, di` and the pops of `edi`, `esi`, `ebx`.
fn none_in_di(c: &mut CpuAbi, g: &mut Guest, bytes: u32) -> Step {
    set_low16(&mut c.eax, c.edi);
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(c, g, bytes)
}

/// Answer `code` over the same three pops.
fn answer(c: &mut CpuAbi, g: &mut Guest, code: u32, bytes: u32) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.eax = code;
    c.ebx = pop(c, g)?;
    ret(c, g, bytes)
}

/// Write `{+0x10: target, +0x14: code, +0x0c: valid}` to the out record in
/// `eax`.
fn emit(c: &mut CpuAbi, g: &mut Guest, target: u32, code: u32) -> Fault {
    g.set_u32(at(c.eax, 0x10), target)?;
    set_u16(g, at(c.eax, 0x14), code)?;
    Ok(())
}

/// The target prop's record into `esi`, `true` when its kind is one or two.
fn prop_of_kind(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.esi = g.u32(at(c.esi, 0x338))?;
    c.ecx = g.u32(PROPS)?;
    c.ebx = g.u32(at(c.ecx, 0x44))?;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, PROP);
    set_low16(
        &mut c.ecx,
        u32::from(g.u16(at(c.esi, c.ebx).wrapping_add(0x24))?),
    );
    c.esi = add(c, c.esi, c.ebx);
    cmp16(c, c.ecx as u16, 1);
    if less(c) {
        return Ok(false);
    }
    cmp16(c, c.ecx as u16, 2);
    Ok(less_or_equal(c))
}

/// `0x1b5180`; `ret 8`.
pub(super) fn grenade_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.eax, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    push(c, g, c.esi)?;
    offset_in_esi(c);
    push(c, g, c.edi)?;
    c.edi = g.u32(NONE)?;
    c.esi = add(c, c.esi, c.edx);
    call(c, g, 0x1e_4ef0, 0x1b_51aa)
}

pub(super) fn grenade_range_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test(c, c.eax);
    if !equal(c) {
        load_ss(c, 0, g.u32(at(c.eax, 4))?);
        comiss(c, 0x1b_51b3, 0, g.u32(at(c.esi, 0x2d4))?)?;
        if !below(c) {
            c.ecx = g.u32(at(c.esi, 0x338))?;
            c.eax = g.u32(at(c.esp, 0x14))?;
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            emit(c, g, c.ecx, 0x41)?;
            set_u8(g, at(c.eax, 0xc), 1)?;
            c.eax = 0x38;
            c.ebx = pop(c, g)?;
            return ret(c, g, 8);
        }
    }
    none_in_di(c, g, 8)
}

/// `0x1b50e0`; `ret 8`.
pub(super) fn berserk_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(ACTORS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    push(c, g, c.esi)?;
    offset_in_esi(c);
    push(c, g, c.edi)?;
    c.edi = g.u32(NONE)?;
    c.esi = add(c, c.esi, c.ecx);
    call(c, g, 0x1e_4ef0, 0x1b_510a)
}

fn berserk_gates(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.ecx = g.u32(at(c.esi, 0x338))?;
    cmp(c, c.ecx, u32::MAX);
    if equal(c) {
        return Ok(false);
    }
    test(c, c.eax);
    if equal(c) {
        return Ok(false);
    }
    load_ss(c, 0, g.u32(at(c.esi, 0x3d8))?);
    comiss(c, 0x1b_5121, 0, g.u32(at(c.eax, 0xc))?)?;
    if below(c) {
        return Ok(false);
    }
    c.eax = g.u32(0x46_ef98)?;
    c.edx = g.u32(at(c.eax, 8))?;
    cmp(c, c.edx, g.u32(0x46_f348)?);
    if equal(c) {
        return Ok(false);
    }
    c.edx = g.u32(at(c.eax, 4))?;
    c.eax = g.u32(0x4e_e4ec)?;
    c.edx = and(c, c.edx, c.eax);
    cmp(c, c.edx, c.eax);
    if !equal(c) {
        return Ok(false);
    }
    set_low8(&mut c.eax, u32::from(g.u8(0x55_7c47)?));
    set_low8(&mut c.edx, 1);
    test8(c, c.edx as u8 & c.eax as u8);
    Ok(!equal(c))
}

pub(super) fn berserk_range_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    if !berserk_gates(c, g)? {
        return none_in_di(c, g, 8);
    }
    c.eax = g.u32(at(c.esp, 0x14))?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    emit(c, g, c.ecx, 0x3d)?;
    set_u8(g, at(c.eax, 0xc), c.edx)?;
    c.eax = 0x38;
    c.ebx = pop(c, g)?;
    ret(c, g, 8)
}

/// `0x1b51f0`; `ret 8`.
pub(super) fn melee_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.eax, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(NONE)?;
    push(c, g, c.esi)?;
    offset_in_esi(c);
    c.esi = add(c, c.esi, c.edx);
    call(c, g, 0x1e_4ef0, 0x1b_521a)
}

fn melee_gates(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.edi = g.u32(at(c.esi, 0x338))?;
    cmp(c, c.edi, u32::MAX);
    if equal(c) {
        return Ok(false);
    }
    set_low8(&mut c.ecx, u32::from(g.u8(at(c.esi, 0x223))?));
    test8(c, c.ecx as u8);
    if !equal(c) {
        return Ok(false);
    }
    c.edx = g.u32(PROPS)?;
    c.ebx = g.u32(at(c.edx, 0x44))?;
    c.ecx = c.edi;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = imul(c, c.ecx, PROP);
    set_low16(
        &mut c.edx,
        u32::from(g.u16(at(c.ecx, c.ebx).wrapping_add(0x24))?),
    );
    c.ecx = add(c, c.ecx, c.ebx);
    cmp16(c, c.edx as u16, 1);
    if less(c) {
        return Ok(false);
    }
    cmp16(c, c.edx as u16, 2);
    if !less_or_equal(c) {
        return Ok(false);
    }
    load_ss(c, 0, g.u32(at(c.eax, 0x10))?);
    comiss(c, 0x1b_5260, 0, g.u32(at(c.ecx, 0x28))?)?;
    Ok(above(c))
}

pub(super) fn melee_range_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test(c, c.eax);
    if !equal(c) {
        push(c, g, c.edi)?;
        if melee_gates(c, g)? {
            c.eax = g.u32(at(c.esp, 0x18))?;
            g.set_u32(at(c.eax, 0x10), c.edi)?;
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            c.ebp = pop(c, g)?;
            set_u16(g, at(c.eax, 0x14), 0x40)?;
            set_u8(g, at(c.eax, 0xc), 1)?;
            c.eax = 0x38;
            c.ebx = pop(c, g)?;
            return ret(c, g, 8);
        }
        c.edi = pop(c, g)?;
    }
    c.esi = pop(c, g)?;
    set_low16(&mut c.eax, c.ebp);
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(c, g, 8)
}

/// `0x1b6f80`; `ret 8`.
pub(super) fn uncover_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(ACTORS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(NONE)?;
    push(c, g, c.esi)?;
    offset_in_esi(c);
    c.eax = g.u32(at(c.esi, c.ecx).wrapping_add(0x338))?;
    c.esi = add(c, c.esi, c.ecx);
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return uncover_leave(c, g);
    }
    push(c, g, c.edi)?;
    call(c, g, 0x1e_4d10, 0x1b_6fb7)
}

fn uncover_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    set_low16(&mut c.eax, c.ebp);
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(c, g, 8)
}

pub(super) fn uncover_range_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x1b_6fb7 {
        c.edi = c.eax;
        test(c, c.edi);
        if !equal(c) {
            c.ecx = g.u32(at(c.esi, 0x338))?;
            return call(c, g, 0x25_d9b0, 0x1b_6fc8);
        }
    } else {
        test8(c, c.eax as u8);
        if !equal(c) {
            load_ss(c, 0, g.u32(at(c.esi, 0x3d8))?);
            comiss(c, 0x1b_6fd4, 0, g.u32(at(c.edi, 0x38))?)?;
            if !below(c) {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                c.ebp = pop(c, g)?;
                c.eax = 0x2a;
                c.ebx = pop(c, g)?;
                return ret(c, g, 8);
            }
        }
    }
    c.edi = pop(c, g)?;
    uncover_leave(c, g)
}

/// `0x1adba0`; `ret 8`.
pub(super) fn crouch_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    c.eax = c.ebx;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    c.eax = add(c, c.eax, c.edx);
    c.eax = g.u32(at(c.eax, 0x338))?;
    cmp(c, c.eax, u32::MAX);
    push(c, g, c.edi)?;
    c.edi = g.u32(NONE)?;
    if !equal(c) {
        c.edx = g.u32(PROPS)?;
        c.ecx = g.u32(at(c.edx, 0x44))?;
        c.eax = and(c, c.eax, 0xffff);
        c.eax = imul(c, c.eax, PROP);
        c.eax = add(c, c.eax, c.ecx);
        push(c, g, c.esi)?;
        c.esi = c.eax;
        cmp8(c, g.u8(at(c.esi, 0x27))?, 2);
        if !less(c) {
            return call(c, g, 0x1e_4ef0, 0x1a_dbf0);
        }
        c.esi = pop(c, g)?;
    }
    crouch_none(c, g)
}

fn crouch_none(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set_low16(&mut c.eax, c.edi);
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(c, g, 8)
}

pub(super) fn crouch_range_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test(c, c.eax);
    if !equal(c) {
        load_ss(c, 0, g.u32(at(c.eax, 0x24))?);
        comiss(c, 0x1a_dbf9, 0, g.u32(at(c.esi, 0x28))?)?;
        if !below(c) {
            c.esi = pop(c, g)?;
            c.edi = pop(c, g)?;
            c.eax = 0x46;
            c.ebx = pop(c, g)?;
            return ret(c, g, 8);
        }
    }
    c.esi = pop(c, g)?;
    crouch_none(c, g)
}

/// `0x1b7190`; `ret 8`.
pub(super) fn weapon_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 4))?;
    c.edx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.eax = c.ecx;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    c.eax = g.u32(at(c.eax, c.edx).wrapping_add(0x26c))?;
    c.edx = g.u32(0x4e_0300)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.esi)?;
    c.eax = c.eax.wrapping_mul(3);
    c.esi = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.eax = g.u32(c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(NONE)?;
    push(c, g, c.eax)?;
    call(c, g, 0x1e_5450, 0x1b_71d6)
}

fn weapon_gates(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    test(c, c.eax);
    if equal(c) {
        return Ok(false);
    }
    load_ss(c, 0, g.u32(at(c.eax, 0x94))?);
    comiss(c, 0x1b_71e2, 0, g.u32(ZERO)?)?;
    if !above(c) {
        return Ok(false);
    }
    load_ss(c, 0, g.u32(at(c.esi, 0x100))?);
    comiss(c, 0x1b_71f3, 0, g.u32(at(c.eax, 0x94))?)?;
    Ok(above(c))
}

pub(super) fn weapon_range_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    if weapon_gates(c, g)? {
        c.edi = pop(c, g)?;
        c.eax = 0x2a;
    } else {
        set_low16(&mut c.eax, c.edi);
        c.edi = pop(c, g)?;
    }
    c.esi = pop(c, g)?;
    ret(c, g, 8)
}

/// `0x1b6ef0`; `ret 8`.
pub(super) fn leap_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(ACTORS)?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    c.eax = c.ebx;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(at(c.eax, c.esi).wrapping_add(0x338))?;
    c.eax = add(c, c.eax, c.esi);
    cmp(c, c.ecx, u32::MAX);
    push(c, g, c.edi)?;
    c.edi = g.u32(NONE)?;
    if !equal(c) {
        set_low8(&mut c.edx, u32::from(g.u8(at(c.eax, 0x225))?));
        test8(c, c.edx as u8);
        if equal(c) {
            return call(c, g, 0x25_d700, 0x1b_6f30);
        }
    }
    none_in_di(c, g, 8)
}

fn leap_gates(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    test(c, c.eax);
    if equal(c) {
        return Ok(false);
    }
    load_ss(c, 0, g.u32(at(c.eax, 0x3c))?);
    comiss(c, 0x1b_6f52, 0, g.u32(ZERO)?)?;
    if !above(c) {
        return Ok(false);
    }
    load_ss(c, 0, g.u32(at(c.esi, 0x60))?);
    comiss(c, 0x1b_6f60, 0, g.u32(at(c.eax, 0x3c))?)?;
    Ok(!below(c))
}

pub(super) fn leap_range_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x1b_6f30 {
        c.esi = c.eax;
        test(c, c.esi);
        if !equal(c) {
            load_ss(c, 0, g.u32(at(c.esi, 0x54))?);
            comiss(c, 0x1b_6f3b, 0, g.u32(0x44_ae88)?)?;
            if !below(c) {
                return call(c, g, 0x1e_4d10, 0x1b_6f49);
            }
        }
    } else if leap_gates(c, g)? {
        return answer(c, g, 0x2a, 8);
    }
    none_in_di(c, g, 8)
}

/// `0x1ad4c0(prop in eax, actor in ecx) -> al`: whether the prop is within
/// the weapon's reach, or `0x45dc08` without one.
pub(super) fn within_reach(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = c.eax;
    c.eax = c.ecx;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    c.eax = g.u32(at(c.eax, c.edx).wrapping_add(0x26c))?;
    c.edx = g.u32(0x4e_0300)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.edx = g.u32(c.eax)?;
    push(c, g, c.edx)?;
    zero(c);
    set_low8(&mut c.ebx, 0);
    call(c, g, 0x1e_5450, 0x1a_d500)
}

pub(super) fn within_reach_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test(c, c.eax);
    if equal(c) {
        c.esi = pop(c, g)?;
        set_low8(&mut c.eax, c.ebx);
    } else {
        c.ecx = g.u32(PROPS)?;
        c.edx = g.u32(at(c.ecx, 0x44))?;
        load_ss(c, 0, g.u32(at(c.eax, 0x98))?);
        c.esi = and(c, c.esi, 0xffff);
        c.esi = imul(c, c.esi, PROP);
        c.esi = add(c, c.esi, c.edx);
        comiss(c, 0x1a_d520, 0, g.u32(ZERO)?)?;
        if !above(c) {
            load_ss(c, 0, g.u32(0x45_dc08)?);
        }
        load_ss(c, 1, g.u32(at(c.esi, 0x28))?);
        comiss(c, 0x1a_d538, 1, low_ss(c, 0))?;
        let past = above(c);
        c.esi = pop(c, g)?;
        if past {
            set_low8(&mut c.eax, 1);
        } else {
            zero(c);
            set_low8(&mut c.eax, 0);
        }
    }
    c.ebx = pop(c, g)?;
    ret(c, g, 0)
}

/// `0x1bef40(actor) -> ax`; `ret 4`.
pub(super) fn charge_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    if enter_with_prop(c, g)? {
        return call(c, g, 0x1e_4d10, 0x1b_ef76);
    }
    none_in_di(c, g, 4)
}

pub(super) fn charge_range_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test(c, c.eax);
    if !equal(c) && prop_of_kind(c, g)? {
        load_ss(c, 0, g.u32(at(c.eax, 0x2c))?);
        mulss(c, 0x1b_efaa, 0, g.u32(0x45_dc0c)?)?;
        comiss(c, 0x1b_efb2, 0, g.u32(at(c.esi, 0x28))?)?;
        if above(c) {
            return answer(c, g, 3, 4);
        }
    }
    none_in_di(c, g, 4)
}

/// `0x1b70f0`; `ret 8`.
pub(super) fn close_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    if enter_with_prop(c, g)? {
        set_low8(&mut c.eax, u32::from(g.u8(at(c.esi, 0x223))?));
        test8(c, c.eax as u8);
        if equal(c) {
            set_low8(&mut c.eax, u32::from(g.u8(at(c.esi, 0x225))?));
            test8(c, c.eax as u8);
            if equal(c) {
                return call(c, g, 0x1e_4d10, 0x1b_713a);
            }
        }
    }
    none_in_di(c, g, 8)
}

pub(super) fn close_range_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test(c, c.eax);
    if !equal(c) && prop_of_kind(c, g)? {
        load_ss(c, 0, g.u32(at(c.eax, 0x2c))?);
        comiss(c, 0x1b_716e, 0, g.u32(at(c.esi, 0x28))?)?;
        if above(c) {
            return answer(c, g, 0x2a, 8);
        }
    }
    none_in_di(c, g, 8)
}

/// `0x1adc20`; `ret 8`.
pub(super) fn flinch_range(c: &mut CpuAbi, g: &mut Guest) -> Step {
    if enter_with_prop(c, g)? {
        return call(c, g, 0x1e_4ef0, 0x1a_dc56);
    }
    none_in_di(c, g, 8)
}

fn flinch_gates(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    test(c, c.eax);
    if equal(c) {
        return Ok(false);
    }
    c.esi = g.u32(at(c.esi, 0x338))?;
    c.ecx = g.u32(PROPS)?;
    c.ebx = g.u32(at(c.ecx, 0x44))?;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, PROP);
    c.ecx = g.u32(at(c.esi, c.ebx).wrapping_add(0x14))?;
    c.esi = add(c, c.esi, c.ebx);
    cmp(c, c.ecx, u32::MAX);
    if equal(c) {
        return Ok(false);
    }
    c.edx = g.u32(0x50_2414)?;
    c.ebx = g.u32(at(c.edx, 0x44))?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = imul(c, c.ecx, 0x124);
    c.ecx = add(c, c.ecx, c.ebx);
    if equal(c) {
        return Ok(false);
    }
    c.ecx = add(c, c.ecx, 0x70);
    if equal(c) {
        return Ok(false);
    }
    set_low8(&mut c.edx, u32::from(g.u8(at(c.esi, 0x27))?));
    test8(c, c.edx as u8);
    if less_or_equal(c) {
        return Ok(false);
    }
    load_ss(c, 0, g.u32(at(c.eax, 0x28))?);
    comiss(c, 0x1a_dca7, 0, g.u32(at(c.ecx, 0x54))?)?;
    Ok(above(c))
}

pub(super) fn flinch_range_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    if flinch_gates(c, g)? {
        return answer(c, g, 0x46, 8);
    }
    none_in_di(c, g, 8)
}
