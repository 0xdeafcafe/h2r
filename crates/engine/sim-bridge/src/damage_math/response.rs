//! Damage applied to a region, its effects, and the death response.

use super::cpu::*;
use runtime::{CpuAbi, Guest};

const OBJECTS: u32 = 0x4e_0300;
const ONE: u32 = 0x45_dbc0;
const ORIGIN: u32 = 0x46_7420;

pub(super) fn section(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x34);
    cmp(c, c.ebx, u32::MAX);
    push(c, g, c.edi)?;
    c.edi = c.eax;
    if equal(c) {
        return section_end(c, g);
    }
    push(c, g, c.esi)?;
    c.ecx = c.ebx;
    g.call(c, 0x0d_5b60, 0xd8a57).map_err(Into::into)
}

fn section_found(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = c.eax;
    test(c, c.esi);
    if equal(c) {
        return section_tail(c, g);
    }
    test(c, c.edi);
    if equal(c) {
        return section_tail(c, g);
    }
    cmp(c, c.edi, u32::MAX);
    if equal(c) {
        return section_tail(c, g);
    }
    c.eax = g.u32(at(c.esi, 0xbc))?;
    c.edx = zero(c);
    test(c, c.eax);
    if !less_or_equal(c) {
        c.ecx = g.u32(at(c.esi, 0xc0))?;
        loop {
            let name = g.u32(c.ecx)?;
            cmp(c, name, c.edi);
            if equal(c) {
                break;
            }
            c.edx = inc(c, c.edx);
            c.ecx = add(c, c.ecx, 0x38);
            cmp(c, c.edx, c.eax);
            if !less(c) {
                break;
            }
        }
    }
    cmp(c, c.edx, c.eax);
    if equal(c) {
        return section_tail(c, g);
    }
    c.eax = zero(c);
    c.ecx = 0xd;
    c.edi = at(c.esp, 8);
    fill(c, g)?;
    c.ecx = g.u32(at(c.esp, 0x40))?;
    c.eax = at(c.esp, 8);
    push(c, g, c.eax)?;
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    c.edx = g.u32(ORIGIN)?;
    push(c, g, c.edx)?;
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    g.call(c, 0x0d_aaa0, 0xd8aae).map_err(Into::into)
}

fn section_result(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x34))?;
    test16(c, c.eax);
    c.ecx = g.u32(at(c.esp, 0x36))?;
    let mut report = !equal(c);
    if !report {
        test16(c, c.ecx);
        report = !equal(c);
    }
    if report {
        push(c, g, c.ecx)?;
        push(c, g, c.eax)?;
        push(c, g, c.ebx)?;
        return g.call(c, 0x0d_bc80, 0xd8ac8).map_err(Into::into);
    }
    section_kill(c, g)
}

fn section_kill(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let flags = byte(g, at(c.esp, 0x38))?;
    test8(c, flags & 4);
    if equal(c) {
        return section_tail(c, g);
    }
    push(c, g, c.ebx)?;
    g.call(c, 0x0d_6bc0, 0xd8ad5).map_err(Into::into)
}

fn section_tail(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    section_end(c, g)
}

fn section_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esp = add(c, c.esp, 0x34);
    g.ret(c, 4).map_err(Into::into)
}

pub(super) fn section_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0xd8a57 => section_found(c, g),
        0xd8aae => section_result(c, g),
        0xd8ac8 => section_kill(c, g),
        _ => section_tail(c, g),
    }
}

pub(super) fn effect(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0xd0);
    test8(c, c.eax);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0xdc))?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.esi = c.ecx;
    c.edi = c.edx;
    if equal(c) {
        c.eax = g.u32(at(c.esp, 0xe0))?;
        load_ss(c, g, 0, ONE)?;
        for value in [0, 0, 0x3f80_0000, u32::MAX, c.eax] {
            push(c, g, value)?;
        }
        c.eax = c.edi;
        c.edx = c.ebp;
        return g.call(c, 0x17_6870, 0xd9d9c).map_err(Into::into);
    }
    test(c, c.esi);
    if equal(c) {
        c.esi = 0x0400_054f;
    }
    push(c, g, c.ebx)?;
    push(c, g, 1)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    let cleared = zero(c);
    set_low8(&mut c.ecx, cleared);
    c.ebx = at(c.esp, 0x7c);
    g.call(c, 0x0b_8d30, 0xd9dc1).map_err(Into::into)
}

fn effect_spawn(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 0xd0))?;
    c.edx = g.u32(at(c.esp, 0xd4))?;
    c.eax = g.u32(at(c.esp, 0xd8))?;
    for value in [1, 0, 0] {
        push(c, g, value)?;
    }
    g.set_u32(at(c.esp, 0x60), c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0xb8))?;
    push(c, g, 0x3f80_0000)?;
    push(c, g, 0x3f80_0000)?;
    g.set_u32(at(c.esp, 0x6c), c.edx)?;
    c.edx = g.u32(at(c.esp, 0xc4))?;
    g.set_u32(at(c.esp, 0x74), c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0xf8))?;
    push(c, g, c.esi)?;
    g.set_u32(at(c.esp, 0x74), c.eax)?;
    c.eax = g.u32(at(c.esp, 0xcc))?;
    g.set_u32(at(c.esp, 0x84), c.esi)?;
    g.set_u32(at(c.esp, 0x7c), c.edx)?;
    push(c, g, c.ecx)?;
    c.ecx = at(c.esp, 0x38);
    c.edx = 3;
    c.edi = at(c.esp, 0x2c);
    c.esi = c.ebp;
    g.set_u32(at(c.esp, 0x84), c.eax)?;
    g.call(c, 0x17_6ad0, 0xd9e57).map_err(Into::into)
}

pub(super) fn effect_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0xd9dc1 => {
            push(c, g, 0)?;
            c.ecx = at(c.esp, 0x14);
            c.eax = c.edi;
            g.call(c, 0x0b_a1d0, 0xd9dce).map_err(Into::into)
        }
        0xd9dce => {
            c.eax = at(c.esp, 0x1c);
            c.ecx = at(c.esp, 0xd0);
            g.call(c, 0x17_6330, 0xd9dde).map_err(Into::into)
        }
        0xd9dde => effect_spawn(c, g),
        _ => {
            if pc == 0xd9e57 {
                c.ebx = pop(c, g)?;
            }
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            c.ebp = pop(c, g)?;
            c.esp = add(c, c.esp, 0xd0);
            g.ret(c, 8).map_err(Into::into)
        }
    }
}

pub(super) fn breakage(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x40);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x48))?;
    push(c, g, c.esi)?;
    c.ecx = c.ebp;
    c.esi = c.eax;
    g.call(c, 0x0d_5b60, 0xdb772).map_err(Into::into)
}

fn breakage_dispatch(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = c.eax;
    test(c, c.edx);
    if equal(c) {
        return breakage_end(c, g);
    }
    c.eax = zero(c);
    g.set_u32(at(c.esp, 0xc), c.eax)?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    c.eax = or(c, c.eax, u32::MAX);
    g.set_u32(at(c.esp, 0xc), c.eax)?;
    g.set_u32(at(c.esp, 8), c.eax)?;
    set_half(g, at(c.esp, 0x10), c.eax)?;
    let mode = g.u32(at(c.esp, 0x50))?;
    cmp(c, mode, 1);
    push(c, g, c.edi)?;
    if equal(c) {
        c.edx = g.u32(at(c.edx, 0xc0))?;
        c.esi = imul(c, c.esi, 0x38);
        c.edi = g.u32(at(at(c.edx, c.esi), 0x10))?;
        c.ecx = c.ebx.wrapping_mul(5);
        c.ecx = shl(c, c.ecx, 4);
        c.eax = g.u32(at(at(c.ecx, c.edi), 4))?;
        c.ecx = add(c, c.ecx, c.edi);
        c.edx = at(c.esp, 0xc);
        push(c, g, c.edx)?;
        c.edx = g.u32(at(c.ecx, 0x34))?;
        c.ecx = g.u32(at(c.ecx, 0x38))?;
        c.eax >>= 0x14;
        push(c, g, c.edx)?;
        let low = c.eax & 1;
        set_low8(&mut c.eax, low);
        test8(c, low);
        c.edx = c.ebp;
        return g.call(c, 0x0d_9d60, 0xdb7cf).map_err(Into::into);
    }
    c.eax = zero(c);
    g.set_u32(at(c.esp, 0x18), 0)?;
    c.ecx = 0xc;
    c.edi = at(c.esp, 0x1c);
    fill(c, g)?;
    c.eax = at(c.esp, 0x18);
    push(c, g, c.eax)?;
    push(c, g, c.esi)?;
    c.ecx = at(c.esp, 0x14);
    push(c, g, c.ecx)?;
    push(c, g, c.ebp)?;
    push(c, g, c.edx)?;
    c.eax = c.ebx;
    g.call(c, 0x0d_a110, 0xdb801).map_err(Into::into)
}

fn breakage_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0x40);
    g.ret(c, 8).map_err(Into::into)
}

pub(super) fn breakage_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0xdb772 {
        return breakage_dispatch(c, g);
    }
    c.edi = pop(c, g)?;
    breakage_end(c, g)
}

pub(super) fn death(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.esp = sub(c, c.esp, 0x124);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x12c))?;
    c.eax = c.ebp;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    let flags = byte(g, at(c.esi, 0x10a))?;
    set_low8(&mut c.eax, flags >> 2);
    test8(c, c.eax & 1);
    if !equal(c) {
        return death_end(c, g);
    }
    c.ecx = g.u32(0x4e_034c)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.ecx, 0x144))?;
    let effects = g.u32(at(c.edi, 0x14))?;
    cmp(c, effects, u32::MAX);
    g.set_u32(at(c.esp, 0x10), c.edi)?;
    if equal(c) {
        return death_done(c, g);
    }
    let object_type = byte(g, at(c.esi, 0xaa))?;
    set_low8(&mut c.ecx, object_type);
    push(c, g, c.ebx)?;
    c.ebx = 1;
    c.ebx = shl(c, c.ebx, c.ecx);
    test8(c, c.ebx & 3);
    if !equal(c) {
        c.eax = c.ebp;
        return g.call(c, 0x0c_c410, 0xdc10c).map_err(Into::into);
    }
    set_byte(g, at(c.esp, 0x13), 0)?;
    death_biped(c, g)
}

fn death_biped(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.ebx & 1);
    c.ebx = pop(c, g)?;
    if !equal(c) {
        push(c, g, 0)?;
        c.ecx = at(c.esp, 0x18);
        c.eax = c.ebp;
        return g.call(c, 0x0b_a1d0, 0xdc12a).map_err(Into::into);
    }
    death_detach(c, g)
}

fn death_fall(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let state = byte(g, at(c.esi, 0x3dc))?;
    cmp8(c, state, 1);
    if equal(c) {
        clear(c, 0);
        let height = g.u32(at(c.esp, 0x1c))?;
        subss(c, 0xdc136, 0, height)?;
        let limit = g.u32(at(c.edi, 0x5c))?;
        comiss(c, 0xdc13c, 0, limit)?;
        if above(c) {
            let player = g.u32(at(c.esi, 0x13c))?;
            cmp(c, player, u32::MAX);
            if !equal(c) {
                c.eax = c.ebp;
                return g.call(c, 0x15_5b60, 0xdc152).map_err(Into::into);
            }
        }
    }
    death_detach(c, g)
}

fn death_detach(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = c.ebp;
    g.call(c, 0x0d_6a70, 0xdc159).map_err(Into::into)
}

fn death_record(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 0, ONE)?;
    c.edx = g.u32(at(c.esp, 0x58))?;
    c.eax = zero(c);
    c.ecx = 0xd;
    c.edi = at(c.esp, 0x20);
    fill(c, g)?;
    store_ss(c, g, 0, at(c.esp, 0xa8))?;
    c.edx = or(c, c.edx, 4);
    store_ss(c, g, 0, at(c.esp, 0x40))?;
    store_ss(c, g, 0, at(c.esp, 0x48))?;
    load_ss(c, g, 0, 0x44_aed4)?;
    set_half(g, at(c.esp, 0x28), c.esi)?;
    push(c, g, c.ebp)?;
    c.eax = at(c.esp, 0xe0);
    c.edi = at(c.esp, 0x24);
    c.esi = at(c.esp, 0x58);
    g.set_u32(at(c.esp, 0x5c), c.edx)?;
    g.set_u32(at(c.esp, 0x54), 0x49)?;
    store_ss(c, g, 0, at(c.esp, 0x3c))?;
    g.call(c, 0x0d_9490, 0xdc1f6).map_err(Into::into)
}

fn death_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    death_end(c, g)
}

fn death_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0x124);
    g.ret(c, 4).map_err(Into::into)
}

pub(super) fn death_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0xdc10c => {
            set_byte(g, at(c.esp, 0x13), c.eax)?;
            death_biped(c, g)
        }
        0xdc12a => death_fall(c, g),
        0xdc152 => death_detach(c, g),
        0xdc159 => {
            c.edx = g.u32(ORIGIN)?;
            clear(c, 0);
            for value in [0, 1, c.edx, c.ebp] {
                push(c, g, value)?;
            }
            store_ss(c, g, 0, at(c.esi, 0xec))?;
            g.call(c, 0x0d_6800, 0xdc175).map_err(Into::into)
        }
        0xdc175 => {
            c.eax = g.u32(at(c.esp, 0x10))?;
            c.ecx = g.u32(at(c.eax, 0x14))?;
            c.esi = or(c, c.esi, u32::MAX);
            push(c, g, c.ecx)?;
            c.edx = at(c.esp, 0x58);
            set_half(g, at(c.esp, 0xd4), c.esi)?;
            g.call(c, 0x0d_6660, 0xdc191).map_err(Into::into)
        }
        0xdc191 => death_record(c, g),
        0xdc1f6 => {
            let flag = byte(g, at(c.esp, 0xf))?;
            set_low8(&mut c.eax, flag);
            test8(c, flag);
            if !equal(c) {
                g.set_u32(at(c.esp, 0x12c), 0)?;
            }
            push(c, g, c.ebp)?;
            c.edi = at(c.esp, 0xe0);
            g.call(c, 0x0d_9640, 0xdc216).map_err(Into::into)
        }
        _ => death_done(c, g),
    }
}
