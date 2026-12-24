//! `0x100520(stack: weapon, out state)`: fill the 60-byte record the HUD
//! reads: age, heat, overheat flags, each magazine's counts and the barrel's
//! charge or target state; `ret 8`.

use runtime::{CpuAbi, Guest};

use super::cpu::*;

const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const ONE: u32 = 0x45_dbc0;
const OWNED_ROUNDS: u32 = 0x10_08f0;
const DF: u32 = 0x400;

pub(super) fn interface_state(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x84);
    c.eax = g.u32(at(c.esp, 0x88))?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x94))?;
    push(c, g, c.esi)?;
    c.esi = c.eax.wrapping_mul(3);
    c.eax = g.u32(OBJECTS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    c.eax = g.u32(TAGS)?;
    c.esi = shl(c, c.esi, 2);
    c.ebx = g.u32(at(c.ecx, c.esi).wrapping_add(8))?;
    c.edx = g.u32(c.ebx)?;
    c.edx = and(c, c.edx, 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.edx = g.u32(at(c.edx, c.eax).wrapping_add(8))?;
    c.eax = zero(c);
    push(c, g, c.edi)?;
    c.ecx = 0xf;
    c.edi = c.ebp;
    // `rep stosd`: the direction flag picks the step.
    while c.ecx != 0 {
        g.set_u32(c.edi, c.eax)?;
        let step = if c.eflags & DF == 0 {
            4
        } else {
            4_u32.wrapping_neg()
        };
        c.edi = at(c.edi, step);
        c.ecx -= 1;
    }
    header(c, g)?;
    let v = g.u16(at(c.edx, 0x2c0))?;
    set_low16(&mut c.eax, u32::from(v));
    set_u16(g, at(c.ebp, 0x24), c.eax)?;
    c.ecx = g.u32(at(c.edx, 0x2c0))?;
    c.eax = zero(c);
    cmp(c, c.ecx, c.eax);
    g.set_u32(at(c.esp, 0x14), c.esi)?;
    g.set_u32(at(c.esp, 0x18), c.ebx)?;
    g.set_u32(at(c.esp, 0x1c), c.edx)?;
    g.set_u32(at(c.esp, 0x20), c.eax)?;
    if less_or_equal(c) {
        return barrel(c, g);
    }
    magazine(c, g)
}

/// `[object + offset] >> 1 & 1`, through `al` or `cl`.
fn second_bit(c: &mut CpuAbi, g: &Guest, offset: u32) -> Fault<u8> {
    let bit = (g.u8(at(c.ebx, offset))? >> 1) & 1;
    test8(c, bit);
    Ok(bit)
}

fn header(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.ecx = g.u32(at(c.ebx, 0x180))?;
    g.set_u32(c.ebp, c.ecx)?;
    c.eax = g.u32(at(c.ebx, 0x184))?;
    g.set_u32(at(c.ebp, 4), c.eax)?;
    c.ecx = u32::from(g.u8(at(c.ebx, 0x175))?);
    cvtsi2ss(c, 0, c.ecx)?;
    let v = g.u32(0x45_dbb4)?;
    mulss(c, 0, v)?;
    g.set_u32(at(c.ebp, 0xc), low_ss(c, 0))?;
    let bit = second_bit(c, g, 0x16c)?;
    set_low8(&mut c.eax, u32::from(bit));
    g.set_u8(at(c.ebp, 8), bit)?;
    let bit = second_bit(c, g, 0x16e)?;
    set_low8(&mut c.ecx, u32::from(bit));
    g.set_u8(at(c.ebp, 9), bit)
}

/// From `0x1005e0`: magazine `eax`'s record, up to the owned-rounds call.
fn magazine(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = g.u32(at(c.edx, 0x2c4))?;
    c.edx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.edi = c.eax;
    c.edi = imul(c, c.edi, 0x5c);
    c.edi = add(c, c.edi, c.esi);
    c.esi = g.u32(at(c.esp, 0x14))?;
    c.edx = g.u32(at(c.edx, c.esi).wrapping_add(8))?;
    c.ecx = c.eax;
    c.ecx = shl(c, c.ecx, 4);
    c.edx = sx16(u32::from(g.u16(at(c.edx, c.ecx).wrapping_add(0x224))?));
    test(c, c.edx);
    g.set_u8(at(c.esp, 0x13), 0)?;
    let mut busy = !less_or_equal(c);
    if busy {
        cmp(c, c.edx, 6);
        set_low8(&mut c.edx, 1);
        busy = less_or_equal(c);
    }
    if !busy {
        let v = g.u8(at(c.esp, 0x13))?;
        set_low8(&mut c.edx, u32::from(v));
    }
    c.esi = c.eax.wrapping_mul(5);
    g.set_u8(
        at(c.ebp, c.esi.wrapping_mul(2).wrapping_add(0x26)),
        c.edx as u8,
    )?;
    let state = g.u16(at(c.ecx, c.ebx).wrapping_add(0x224))?;
    cmp16(c, state, 0);
    c.ebx = g.u32(at(c.esp, 0x14))?;
    c.esi = at(c.ebp, c.esi.wrapping_mul(2));
    let idle = u32::from(equal(c));
    set_low8(&mut c.edx, idle);
    g.set_u8(at(c.esi, 0x27), c.edx as u8)?;
    c.edx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.edx = g.u32(at(c.edx, c.ebx).wrapping_add(8))?;
    let v = g.u16(at(c.edx, c.ecx).wrapping_add(0x22c))?;
    set_low16(&mut c.ecx, u32::from(v));
    c.ebx = c.eax.wrapping_mul(5).wrapping_add(0x14);
    set_u16(g, at(c.ebp, c.ebx.wrapping_mul(2)), c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x98))?;
    let v = g.u16(at(c.edi, 0xa))?;
    set_low16(&mut c.edx, u32::from(v));
    push(c, g, 0)?;
    push(c, g, c.ecx)?;
    set_u16(g, at(c.esi, 0x2a), c.edx)?;
    g.call(c, OWNED_ROUNDS, 0x10_0672)
}

/// From `0x100672`: finish the record and move to the next magazine.
fn magazine_counted(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = g.u32(at(c.esp, 0x18))?;
    set_u16(g, at(c.esi, 0x2c), c.eax)?;
    c.eax = g.u32(at(c.esp, 0x20))?;
    let v = g.u16(at(c.edi, 0xc))?;
    set_low16(&mut c.edx, u32::from(v));
    c.eax = inc(c, c.eax);
    set_u16(g, at(c.esi, 0x2e), c.edx)?;
    c.edx = g.u32(at(c.esp, 0x1c))?;
    c.ecx = g.u32(at(c.edx, 0x2c0))?;
    g.set_u32(at(c.esp, 0x20), c.eax)?;
    c.eax = sx16(c.eax);
    cmp(c, c.eax, c.ecx);
    if less(c) {
        return magazine(c, g);
    }
    c.esi = g.u32(at(c.esp, 0x14))?;
    barrel(c, g)
}

/// From `0x1006a4`: the first barrel's charge or target.
fn barrel(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.edx, 0x2c8))?;
    test(c, c.eax);
    if less_or_equal(c) {
        return kind(c, g);
    }
    c.eax = g.u32(at(c.edx, 0x2cc))?;
    let v = g.u16(at(c.eax, 6))?;
    cmp16(c, v, 5);
    if !equal(c) {
        return kind(c, g);
    }
    let v = g.u16(at(c.ebx, 0x22c))?;
    cmp16(c, v, 0);
    if less_or_equal(c) {
        return kind(c, g);
    }
    let state = g.u8(at(c.ebx, 0x20c))?;
    set_low8(&mut c.eax, u32::from(state));
    test8(c, state);
    if equal(c) {
        c.eax = g.u32(at(c.esp, 0x98))?;
        c.ecx = at(c.esp, 0x13);
        push(c, g, c.ecx)?;
        c.edx = at(c.esp, 0x20);
        push(c, g, c.edx)?;
        return g.call(c, 0x10_6280, 0x10_06f1);
    }
    cmp8(c, state, 5);
    if !equal(c) {
        cmp8(c, state, 6);
        if !equal(c) {
            return kind(c, g);
        }
    }
    c.edi = g.u32(at(c.ebx, 0x194))?;
    cmp(c, c.edi, u32::MAX);
    if equal(c) {
        return charge(c, g);
    }
    push(c, g, u32::MAX)?;
    c.eax = c.edi;
    g.call(c, 0x0b_adc0, 0x10_0726)
}

/// From `0x10072e`: find the target's marker and ask for its position.
/// `false` when the chain ends early.
fn target_marker(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    test(c, c.eax);
    if equal(c) {
        return Ok(false);
    }
    let region = g.u8(at(c.ebx, 0x177))?;
    set_low8(&mut c.ecx, u32::from(region));
    cmp8(c, region, 0xff);
    if equal(c) {
        return Ok(false);
    }
    c.eax = g.u32(c.eax)?;
    c.edx = g.u32(TAGS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.eax = g.u32(at(c.eax, c.edx).wrapping_add(8))?;
    c.eax = g.u32(at(c.eax, 0x38))?;
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return Ok(false);
    }
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    test8(c, region);
    c.eax = g.u32(at(c.eax, c.edx).wrapping_add(8))?;
    if less(c) {
        return Ok(false);
    }
    c.edx = g.u32(at(c.eax, 0x68))?;
    c.ecx = region as i8 as u32;
    cmp(c, c.ecx, c.edx);
    if !less(c) {
        return Ok(false);
    }
    c.edx = g.u32(at(c.eax, 0x6c))?;
    c.ecx = imul(c, c.ecx, 0x1c);
    c.ecx = g.u32(at(c.ecx, c.edx))?;
    Ok(true)
}

/// From `0x1007b9`: the charge fraction, or the locked flag.
fn charge(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let state = g.u8(at(c.ebx, 0x20c))?;
    cmp8(c, state, 5);
    if !equal(c) {
        g.set_u8(at(c.ebp, 0x13), 1)?;
        return kind(c, g);
    }
    c.edx = g.u32(0x51_0c54)?;
    c.eax = sx16(u32::from(g.u16(at(c.edx, 2))?));
    cvtsi2ss(c, 0, c.eax)?;
    let v = g.u32(0x45_dbbc)?;
    mulss(c, 0, v)?;
    g.set_u32(at(c.esp, 0x1c), low_ss(c, 0))?;
    let v = g.u32(at(c.esp, 0x1c))?;
    fld32(c, (0x10_07de, 0xd944), at(c.esp, 0x1c), v)?;
    fistp32(c, g, (0x10_07e2, 0xdb5c), at(c.esp, 0x20))?;
    let v = g.u32(at(c.esp, 0x20))?;
    cvtsi2ss(c, 1, v)?;
    g.set_u8(at(c.ebp, 0x12), 1)?;
    c.ecx = sx16(u32::from(g.u16(at(c.ebx, 0x20e))?));
    cvtsi2ss(c, 0, c.ecx)?;
    divss(c, 0, low_ss(c, 1))?;
    let v = g.u32(ONE)?;
    load_ss(c, 1, v);
    subss(c, 1, low_ss(c, 0))?;
    g.set_u32(at(c.ebp, 0x14), low_ss(c, 1))?;
    kind(c, g)
}

/// From `0x100816`: mark a type-2 barrel in state 2, and return.
fn kind(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(OBJECTS)?;
    c.eax = g.u32(at(c.edx, 0x44))?;
    c.esi = g.u32(at(c.eax, c.esi).wrapping_add(8))?;
    c.ecx = g.u32(c.esi)?;
    c.edx = g.u32(TAGS)?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.eax = g.u32(at(c.ecx, c.edx).wrapping_add(8))?;
    c.ecx = g.u32(at(c.eax, 0x2c8))?;
    test(c, c.ecx);
    if !less_or_equal(c) && is_locking(c, g)? {
        g.set_u8(at(c.ebp, 0x10), 1)?;
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x84);
    g.ret(c, 8)
}

fn is_locking(c: &mut CpuAbi, g: &Guest) -> Fault<bool> {
    let state = g.u8(at(c.esi, 0x20c))?;
    set_low8(&mut c.edx, u32::from(state));
    c.eax = g.u32(at(c.eax, 0x2cc))?;
    c.ecx = 2;
    cmp8(c, state, 2);
    if !equal(c) {
        return Ok(false);
    }
    let v = g.u16(at(c.eax, 6))?;
    cmp16(c, v, 2);
    if !equal(c) {
        return Ok(false);
    }
    let v = g.u16(at(c.eax, 0x18))?;
    cmp16(c, v, 1);
    Ok(equal(c))
}

pub(super) fn interface_state_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x10_0672 => magazine_counted(c, g),
        0x10_06f1 => {
            test8(c, c.eax as u8);
            if !equal(c) {
                g.set_u8(at(c.ebp, 0x11), 1)?;
            }
            kind(c, g)
        }
        0x10_0726 => {
            if !target_marker(c, g)? {
                return charge(c, g);
            }
            push(c, g, 1)?;
            push(c, g, c.ecx)?;
            push(c, g, c.edi)?;
            set_low8(&mut c.ecx, 0);
            test8(c, 0);
            c.ebx = at(c.esp, 0x30);
            g.call(c, 0x0b_8d30, 0x10_078b)
        }
        _ => {
            cmp16(c, c.eax as u16, 1);
            c.esi = g.u32(at(c.esp, 0x14))?;
            c.ebx = g.u32(at(c.esp, 0x18))?;
            if equal(c) {
                c.ecx = g.u32(at(c.esp, 0x84))?;
                c.edx = g.u32(at(c.esp, 0x88))?;
                c.eax = at(c.ebp, 0x18);
                g.set_u32(c.eax, c.ecx)?;
                c.ecx = g.u32(at(c.esp, 0x8c))?;
                g.set_u32(at(c.eax, 4), c.edx)?;
                g.set_u32(at(c.eax, 8), c.ecx)?;
            }
            charge(c, g)
        }
    }
}
