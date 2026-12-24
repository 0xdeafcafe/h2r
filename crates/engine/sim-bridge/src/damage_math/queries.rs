//! Object damage reads, resets and single-field updates.

use super::cpu::*;
use runtime::{CpuAbi, Guest, TransferAbi};

const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const ONE: u32 = 0x45_dbc0;
const ZERO: u32 = 0x45_dbd8;

pub(super) fn difference(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(at(c.esp, 8))?;
    c.eax = g.u32(c.eax)?;
    let other = g.u32(c.ecx)?;
    c.eax = sub(c, c.eax, other);
    g.ret(c, 0xc).map_err(Into::into)
}

pub(super) fn scale(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x14);
    c.eax = g.u32(0x4e_034c)?;
    load_ss(c, g, 0, ONE)?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.eax, 0xd4))?;
    c.eax = g.u32(at(c.esp, 0x1c))?;
    push(c, g, c.ebp)?;
    g.set_u32(at(c.esp, 0xc), c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x24))?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    store_ss(c, g, 0, at(c.esp, 0x10))?;
    g.set_u32(at(c.esp, 0x18), c.edx)?;
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    g.set_u32(at(c.esp, 0x20), c.ecx)?;
    c.ebp = zero(c);
    scale_group(c, g)
}

fn scale_group(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.ebx, 4))?;
    c.edx = g.u32(at(c.esp, c.ebp.wrapping_mul(4).wrapping_add(0x14)))?;
    for value in [0, 0x12_2cf0, 0xc, c.eax] {
        push(c, g, value)?;
    }
    c.eax = g.u32(c.ebx)?;
    c.ecx = at(c.esp, 0x38);
    push(c, g, c.ecx)?;
    g.set_u32(at(c.esp, 0x3c), c.edx)?;
    g.call(c, 0x13_ddd0, 0xd5c21).map_err(Into::into)
}

fn scale_entry(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esi, 8))?;
    c.ecx = g.u32(at(c.esp, c.edi.wrapping_mul(4).wrapping_add(0x1c)))?;
    for value in [0, 0x12_2cf0, 8, c.edx] {
        push(c, g, value)?;
    }
    c.eax = at(c.esp, 0x3c);
    push(c, g, c.eax)?;
    c.eax = g.u32(at(c.esi, 4))?;
    g.set_u32(at(c.esp, 0x40), c.ecx)?;
    g.call(c, 0x13_ddd0, 0xd5c53).map_err(Into::into)
}

fn scale_next_group(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebp = inc(c, c.ebp);
    cmp(c, c.ebp, 2);
    if below(c) {
        return scale_group(c, g);
    }
    load_ss(c, g, 0, at(c.esp, 0x10))?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x14);
    g.ret(c, 8).map_err(Into::into)
}

pub(super) fn scale_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    cmp(c, c.eax, u32::MAX);
    if pc == 0xd5c21 {
        if equal(c) {
            return scale_next_group(c, g);
        }
        c.edx = c.eax.wrapping_mul(3);
        c.eax = g.u32(at(c.ebx, 4))?;
        c.esi = at(c.eax, c.edx.wrapping_mul(4));
        c.edi = zero(c);
        return scale_entry(c, g);
    }
    if !equal(c) {
        c.ecx = g.u32(at(c.esi, 8))?;
        load_ss(c, g, 0, at(c.ecx, c.eax.wrapping_mul(8).wrapping_add(4)))?;
        let factor = g.u32(at(c.esp, 0x10))?;
        mulss(c, 0xd5c61, 0, factor)?;
        store_ss(c, g, 0, at(c.esp, 0x10))?;
    }
    c.edi = inc(c, c.edi);
    cmp(c, c.edi, 2);
    if below(c) {
        scale_entry(c, g)
    } else {
        scale_next_group(c, g)
    }
}

pub(super) fn set_vitality(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.eax = c.ecx;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    g.call(c, 0x0d_5b60, 0xd5cad).map_err(Into::into)
}

pub(super) fn set_vitality_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test(c, c.eax);
    clear(c, 0);
    movaps(c, 1, 0);
    movaps(c, 2, 0);
    if !equal(c) {
        load_ss(c, g, 1, at(c.eax, 0x28))?;
        load_ss(c, g, 2, at(c.eax, 0x8c))?;
    }
    test(c, c.edi);
    if !equal(c) {
        load_ss(c, g, 1, c.edi)?;
    }
    test(c, c.ebx);
    if !equal(c) {
        load_ss(c, g, 2, c.ebx)?;
    }
    load_ss(c, g, 3, ONE)?;
    store_ss(c, g, 1, at(c.esi, 0xe4))?;
    between(c, 0xd5ce7, comiss, 1, 0)?;
    store_ss(c, g, 2, at(c.esi, 0xe8))?;
    movaps(c, 1, 3);
    if !above(c) {
        movaps(c, 1, 0);
    }
    between(c, 0xd5cfa, comiss, 2, 0)?;
    store_ss(c, g, 1, at(c.esi, 0xec))?;
    if above(c) {
        movaps(c, 0, 3);
    }
    store_ss(c, g, 0, at(c.esi, 0xf0))?;
    c.esi = pop(c, g)?;
    g.ret(c, 0).map_err(Into::into)
}

/// The maximum at `field`, scaled by difficulty for units on a player team.
fn maximum(c: &mut CpuAbi, g: &mut Guest, field: u32, kind: u32, resume: u32) -> Step {
    push(c, g, c.ecx)?;
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    let skip = byte(g, at(c.esp, 8))?;
    set_low8(&mut c.ecx, skip);
    c.eax = and(c, c.eax, 0xffff);
    test8(c, c.ecx);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    load_ss(c, g, 0, at(c.eax, field))?;
    store_ss(c, g, 0, c.esp)?;
    if equal(c) {
        let object_type = byte(g, at(c.eax, 0xaa))?;
        set_low8(&mut c.ecx, object_type);
        c.edx = 1;
        c.edx = shl(c, c.edx, c.ecx);
        test8(c, c.edx & 3);
        if !equal(c) {
            c.eax = sx16(half(g, at(c.eax, 0x138))?);
            c.ecx = c.eax;
            c.eax = kind;
            return g.call(c, 0x1e_9720, resume).map_err(Into::into);
        }
    }
    maximum_end(c, g)
}

fn maximum_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = pop(c, g)?;
    g.ret(c, 4).map_err(Into::into)
}

pub(super) fn maximum_body(c: &mut CpuAbi, g: &mut Guest) -> Step {
    maximum(c, g, 0xe4, 1, 0xd5d70)
}

pub(super) fn maximum_shield(c: &mut CpuAbi, g: &mut Guest) -> Step {
    maximum(c, g, 0xe8, 2, 0xd5dd0)
}

pub(super) fn maximum_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    let base = g.u32(c.esp)?;
    mulss(c, pc, 0, base)?;
    maximum_end(c, g)
}

pub(super) fn reset_record(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 0, ONE)?;
    push(c, g, c.edi)?;
    c.eax = zero(c);
    c.ecx = 0x22;
    c.edi = c.edx;
    fill(c, g)?;
    c.eax = g.u32(at(c.esp, 8))?;
    g.set_u32(c.edx, c.eax)?;
    let none = half(g, 0x47_d8e0)?;
    set_low16(&mut c.ecx, none);
    set_half(g, at(c.edx, 0x7c), c.ecx)?;
    let team = half(g, 0x46_86c4)?;
    set_low16(&mut c.ecx, team);
    c.eax = or(c, c.eax, u32::MAX);
    g.set_u32(at(c.edx, 0xc), c.eax)?;
    g.set_u32(at(c.edx, 8), c.eax)?;
    set_half(g, at(c.edx, 0x10), c.eax)?;
    g.set_u32(at(c.edx, 0x14), c.eax)?;
    g.set_u32(at(c.edx, 0x1c), c.eax)?;
    set_half(g, at(c.edx, 0x20), c.eax)?;
    set_half(g, at(c.edx, 0x22), c.ecx)?;
    g.set_u32(at(c.edx, 0x18), c.eax)?;
    for offset in [0x54, 0x58, 0x5c] {
        store_ss(c, g, 0, at(c.edx, offset))?;
    }
    set_half(g, at(c.edx, 0x7e), c.eax)?;
    set_byte(g, at(c.edx, 0x84), 0)?;
    c.edi = pop(c, g)?;
    g.ret(c, 4).map_err(Into::into)
}

/// Who owns the damage an object does: its driver's, its own or its creator's.
pub(super) fn owner(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mut links = 0..256;
    loop {
        // Retail tail-jumps back to the entry after restoring ESI and ESP.
        if links.next().is_none() {
            return Ok(TransferAbi::jump(0xd66d0));
        }
        push(c, g, c.esi)?;
        c.esi = g.u32(at(c.esp, 8))?;
        cmp(c, c.esi, u32::MAX);
        if equal(c) {
            c.ecx = g.u32(0x46_7420)?;
            c.eax = g.u32(c.ecx)?;
            c.edx = g.u32(at(c.esp, 0xc))?;
            g.set_u32(c.edx, c.eax)?;
            c.eax = g.u32(at(c.ecx, 4))?;
            g.set_u32(at(c.edx, 4), c.eax)?;
            c.ecx = g.u32(at(c.ecx, 8))?;
            g.set_u32(at(c.edx, 8), c.ecx)?;
            break;
        }
        c.ecx = g.u32(OBJECTS)?;
        c.edx = g.u32(at(c.ecx, 0x44))?;
        c.eax = c.esi;
        c.eax = and(c, c.eax, 0xffff);
        c.eax = c.eax.wrapping_mul(3);
        c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
        let object_type = byte(g, at(c.eax, 0xaa))?;
        set_low8(&mut c.ecx, object_type);
        c.edx = 1;
        c.edx = shl(c, c.edx, c.ecx);
        test8(c, c.edx & 3);
        if !equal(c) {
            c.ecx = g.u32(at(c.eax, 0x248))?;
            cmp(c, c.ecx, u32::MAX);
            if !equal(c) {
                c.esi = pop(c, g)?;
                g.set_u32(at(c.esp, 4), c.ecx)?;
                continue;
            }
            let held = g.u32(at(c.eax, 0x12c))?;
            cmp(c, held, u32::MAX);
            let mut own = !equal(c);
            if !own {
                let player = g.u32(at(c.eax, 0x13c))?;
                cmp(c, player, u32::MAX);
                own = !equal(c);
            }
            if own {
                c.ecx = g.u32(at(c.esp, 0xc))?;
                g.set_u32(at(c.ecx, 4), c.esi)?;
                c.edx = g.u32(at(c.eax, 0x13c))?;
                g.set_u32(c.ecx, c.edx)?;
                let team = half(g, at(c.eax, 0x138))?;
                set_low16(&mut c.eax, team);
                set_half(g, at(c.ecx, 8), c.eax)?;
                break;
            }
        }
        c.edx = g.u32(at(c.eax, 0xc8))?;
        c.ecx = g.u32(at(c.esp, 0xc))?;
        g.set_u32(at(c.ecx, 4), c.edx)?;
        c.edx = g.u32(at(c.eax, 0xc4))?;
        g.set_u32(c.ecx, c.edx)?;
        let team = half(g, at(c.eax, 0xc2))?;
        set_low16(&mut c.eax, team);
        set_half(g, at(c.ecx, 8), c.eax)?;
        break;
    }
    c.esi = pop(c, g)?;
    g.ret(c, 8).map_err(Into::into)
}

pub(super) fn deplete_body(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    c.eax = and(c, c.eax, 0xffff);
    c.ecx = c.eax.wrapping_mul(3);
    push(c, g, c.esi)?;
    c.esi = g.u32(OBJECTS)?;
    c.eax = g.u32(at(c.esi, 0x44))?;
    c.ecx = shl(c, c.ecx, 2);
    c.edx = g.u32(at(at(c.eax, c.ecx), 8))?;
    let flags = byte(g, at(c.edx, 0x10a))?;
    set_low8(&mut c.ebx, flags >> 2);
    let cleared = zero(c);
    set_low8(&mut c.eax, cleared);
    test8(c, c.ebx & 1);
    if equal(c) {
        load_ss(c, g, 0, ONE)?;
        let current = g.u32(at(c.edx, 0xec))?;
        comiss(c, 0xd67c2, 0, current)?;
        if above(c) {
            store_ss(c, g, 0, at(c.edx, 0xec))?;
            c.edx = g.u32(at(c.esi, 0x44))?;
            c.ecx = g.u32(at(at(c.edx, c.ecx), 8))?;
            c.eax = g.u32(at(c.ecx, 0xd4))?;
            cmp(c, c.eax, u32::MAX);
            if !equal(c) {
                push(c, g, 0x40)?;
                push(c, g, c.eax)?;
                return g.call(c, 0x0b_58c0, 0xd67ed).map_err(Into::into);
            }
            return deplete_resume(c, g, 0xd67ed);
        }
    }
    deplete_end(c, g)
}

pub(super) fn deplete_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    set_low8(&mut c.eax, 1);
    deplete_end(c, g)
}

fn deplete_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0).map_err(Into::into)
}

pub(super) fn deplete_shield(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    load_ss(c, g, 0, ONE)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.ecx = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    let shield = g.u32(at(c.ecx, 0xf0))?;
    comiss(c, 0xd6b0d, 0, shield)?;
    if below(c) {
        let cleared = zero(c);
        set_low8(&mut c.eax, cleared);
        return g.ret(c, 0).map_err(Into::into);
    }
    let flags = byte(g, at(c.ecx, 0x10a))? | 0x10;
    set_byte(g, at(c.ecx, 0x10a), flags)?;
    test8(c, flags);
    load_ss(c, g, 0, at(c.ecx, 0xf0))?;
    let empty = g.u32(ZERO)?;
    ucomiss(c, 0xd6b25, 0, empty)?;
    let ah = lahf(c);
    test8(c, ah & 0x44);
    set_low8(&mut c.edx, 1);
    if !parity(c) {
        load_ss(c, g, 0, 0x45_dc7c)?;
        store_ss(c, g, 0, at(c.ecx, 0xf0))?;
    }
    set_half(g, at(c.ecx, 0x104), 0)?;
    set_low8(&mut c.eax, c.edx);
    g.ret(c, 0).map_err(Into::into)
}

pub(super) fn region_material(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.ecx, u32::MAX);
    push(c, g, c.edi)?;
    let none = half(g, 0x47_d8e0)?;
    set_low16(&mut c.edi, none);
    if !equal(c) {
        c.edx = g.u32(OBJECTS)?;
        c.edx = g.u32(at(c.edx, 0x44))?;
        c.ecx = and(c, c.ecx, 0xffff);
        c.ecx = c.ecx.wrapping_mul(3);
        c.ecx = g.u32(at(c.edx, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
        c.ecx = g.u32(c.ecx)?;
        c.edx = g.u32(TAGS)?;
        c.ecx = and(c, c.ecx, 0xffff);
        c.ecx = shl(c, c.ecx, 4);
        c.ecx = g.u32(at(at(c.ecx, c.edx), 8))?;
        c.ecx = g.u32(at(c.ecx, 0x38))?;
        cmp(c, c.ecx, u32::MAX);
        if !equal(c) {
            c.ecx = and(c, c.ecx, 0xffff);
            c.ecx = shl(c, c.ecx, 4);
            c.edx = g.u32(at(at(c.ecx, c.edx), 8))?;
            c.edx = g.u32(at(c.edx, 0x5c))?;
            c.ecx = c.esi.wrapping_mul(5);
            let material = half(g, at(c.edx, c.ecx.wrapping_mul(4).wrapping_add(0x10)))?;
            set_low16(&mut c.ecx, material);
            set_half(g, c.eax, c.ecx)?;
            c.edi = pop(c, g)?;
            return g.ret(c, 0).map_err(Into::into);
        }
    }
    set_half(g, c.eax, c.edi)?;
    c.edi = pop(c, g)?;
    g.ret(c, 0).map_err(Into::into)
}

pub(super) fn vulnerable(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    let cleared = zero(c);
    set_low8(&mut c.ebx, cleared);
    cmp(c, c.ecx, u32::MAX);
    if equal(c) {
        set_low8(&mut c.eax, c.ebx);
        c.ebx = pop(c, g)?;
        return g.ret(c, 0).map_err(Into::into);
    }
    c.edx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.eax = c.ecx;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    g.call(c, 0x0d_5b60, 0xdc335).map_err(Into::into)
}

pub(super) fn vulnerable_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    c.ecx = zero(c);
    let flags = half(g, at(c.esi, 0x10a))?;
    set_low16(&mut c.ecx, flags);
    c.ecx >>= 0xe;
    test8(c, c.ecx & 1);
    let mut marked = !equal(c);
    if !marked {
        test(c, c.eax);
        if !equal(c) {
            let damage = byte(g, c.eax)?;
            cmp8(c, damage, 0);
            marked = sign(c);
        }
    }
    let mut result = false;
    if marked {
        load_ss(c, g, 0, 0x45_df24)?;
        let body = g.u32(at(c.esi, 0xec))?;
        comiss(c, 0xdc357, 0, body)?;
        result = !below(c);
    }
    c.esi = pop(c, g)?;
    if result {
        set_low8(&mut c.eax, 1);
    } else {
        set_low8(&mut c.eax, c.ebx);
    }
    c.ebx = pop(c, g)?;
    g.ret(c, 0).map_err(Into::into)
}
