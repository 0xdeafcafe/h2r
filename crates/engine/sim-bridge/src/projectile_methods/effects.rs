//! Detonation sounds and the effects an impact makes.

use super::cpu::*;
use runtime::{CpuAbi, Guest};

const TAGS: u32 = 0x4e_3b44;
const ONE: u32 = 0x45_dbc0;
/// The global up vector's pointer.
const UP: u32 = 0x46_87a4;

pub(super) fn detonation_sound(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(TAGS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.esp = sub(c, c.esp, 0x2c);
    c.eax = shl(c, c.eax, 4);
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(at(c.eax, c.ecx), 8))?;
    let sound = g.u32(at(c.ebx, 0x124))?;
    cmp(c, sound, u32::MAX);
    if equal(c) {
        return sound_end(c, g);
    }
    c.eax = zero(c);
    g.set_u32(at(c.esp, 0x18), c.eax)?;
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    c.edx = zero(c);
    g.set_u32(at(c.esp, 0x20), c.eax)?;
    g.set_u32(at(c.esp, 0x10), c.edx)?;
    g.set_u32(at(c.esp, 0x24), c.eax)?;
    g.set_u32(at(c.esp, 0x28), c.eax)?;
    push(c, g, c.esi)?;
    g.set_u32(at(c.esp, 0x18), c.edx)?;
    c.edx = c.edi;
    c.esi = at(c.esp, 8);
    g.set_u32(at(c.esp, 0x30), c.eax)?;
    g.set_u32(at(c.esp, 8), c.eax)?;
    g.set_u32(at(c.esp, 0xc), c.eax)?;
    g.call(c, 0x11_bed0, 0xfce2b).map_err(Into::into)
}

fn sound_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x2c);
    g.ret(c, 4).map_err(Into::into)
}

pub(super) fn sound_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0xfce2b => {
            c.eax = g.u32(at(c.edi, 8))?;
            c.ecx = g.u32(c.edi)?;
            c.edx = g.u32(at(c.edi, 4))?;
            g.set_u32(at(c.esp, 0x18), c.eax)?;
            c.eax = g.u32(at(c.esp, 0x38))?;
            g.set_u32(at(c.esp, 0x10), c.ecx)?;
            g.set_u32(at(c.esp, 0x14), c.edx)?;
            g.call(c, 0x18_8dd0, 0xfce48).map_err(Into::into)
        }
        0xfce48 => {
            c.ecx = g.u32(UP)?;
            c.edx = g.u32(c.ecx)?;
            load_ss(c, g, 0, ONE)?;
            g.set_u32(at(c.esp, 0x1c), c.eax)?;
            c.eax = g.u32(at(c.ecx, 4))?;
            c.ecx = g.u32(at(c.ecx, 8))?;
            g.set_u32(at(c.esp, 0x20), c.edx)?;
            c.edx = g.u32(at(c.esp, 8))?;
            g.set_u32(at(c.esp, 0x28), c.ecx)?;
            c.ecx = g.u32(at(c.ebx, 0x124))?;
            g.set_u32(at(c.esp, 0x24), c.eax)?;
            c.eax = g.u32(at(c.esp, 0xc))?;
            g.set_u32(at(c.esp, 0x2c), c.edx)?;
            push(c, g, c.ecx)?;
            c.edx = at(c.esp, 0x14);
            g.set_u32(at(c.esp, 0x34), c.eax)?;
            g.call(c, 0x18_95f0, 0xfce8e).map_err(Into::into)
        }
        _ => {
            c.esi = pop(c, g)?;
            sound_end(c, g)
        }
    }
}

pub(super) fn impact(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x150);
    c.ecx = g.u32(TAGS)?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.esi)?;
    c.ebp = or(c, c.ebp, u32::MAX);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(at(c.eax, c.ecx), 8))?;
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.esp, 0x170))?;
    g.set_u32(at(c.esp, 0x10), c.edx)?;
    c.edx = c.edi;
    c.esi = at(c.esp, 0x8c);
    for offset in [0x20, 0x24, 0x28, 0x14, 0x18, 0x1c] {
        g.set_u32(at(c.esp, offset), c.ebp)?;
    }
    g.call(c, 0x11_bed0, 0xfd130).map_err(Into::into)
}

/// Fill the effect parameters and ask for the projectile's effect tags.
fn parameters(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = zero(c);
    c.ecx = 0x18;
    c.edi = at(c.esp, 0x2c);
    fill(c, g)?;
    c.ebx = zero(c);
    c.eax = 0xff80_8080;
    g.set_u32(at(c.esp, 0x80), c.eax)?;
    g.set_u32(at(c.esp, 0x84), c.eax)?;
    let sourced = byte(g, at(c.esp, 0x17c))?;
    cmp8(c, sourced, c.ebx);
    g.set_u32(at(c.esp, 0x30), c.ebp)?;
    set_half(g, at(c.esp, 0x44), c.ebp)?;
    g.set_u32(at(c.esp, 0x34), c.ebp)?;
    g.set_u32(at(c.esp, 0x60), c.ebx)?;
    g.set_u32(at(c.esp, 0x64), c.ebx)?;
    set_half(g, at(c.esp, 0x68), c.ebx)?;
    g.set_u32(at(c.esp, 0x3c), c.ebp)?;
    g.set_u32(at(c.esp, 0x38), c.ebp)?;
    set_half(g, at(c.esp, 0x40), c.ebp)?;
    g.set_u32(at(c.esp, 0x5c), c.ebx)?;
    g.set_u32(at(c.esp, 0x88), c.ebx)?;
    g.set_u32(at(c.esp, 0x2c), c.ebx)?;
    if !equal(c) {
        c.ecx = g.u32(at(c.esp, 0x180))?;
        let node = half(g, at(c.esp, 0x184))?;
        set_low16(&mut c.edx, node);
        g.set_u32(at(c.esp, 0x2c), 1)?;
        g.set_u32(at(c.esp, 0x34), c.ecx)?;
        set_half(g, at(c.esp, 0x44), c.edx)?;
    }
    load_ss(c, g, 0, at(c.esp, 0x164))?;
    c.ecx = at(c.esp, 0x1c);
    push(c, g, c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x14))?;
    c.eax = at(c.esp, 0xbc);
    c.edx = at(c.esp, 0x24);
    push(c, g, c.edx)?;
    c.edx = g.u32(at(c.esp, 0x178))?;
    g.set_u32(at(c.esp, 0x50), c.eax)?;
    c.eax = g.u32(at(c.esp, 0x180))?;
    push(c, g, c.eax)?;
    push(c, g, 0xf)?;
    push(c, g, c.ecx)?;
    store_ss(c, g, 0, at(c.esp, 0x80))?;
    load_ss(c, g, 0, at(c.esp, 0x17c))?;
    push(c, g, c.edx)?;
    c.edi = at(c.esp, 0x30);
    c.esi = at(c.esp, 0x2c);
    c.edx = at(c.esp, 0x40);
    c.ecx = at(c.esp, 0x3c);
    store_ss(c, g, 0, at(c.esp, 0x88))?;
    g.set_u32(at(c.esp, 0x64), 6)?;
    g.call(c, 0x0f_d740, 0xfd23b).map_err(Into::into)
}

/// Make one effect from the parameters with the tag `eax`.
fn spawn(c: &mut CpuAbi, g: &mut Guest, pointer: u32, resume: u32) -> Step {
    push(c, g, pointer)?;
    g.set_u32(at(c.esp, 0x34), c.eax)?;
    g.call(c, 0x17_5fa0, resume).map_err(Into::into)
}

/// The definition's own effect replaces the material's when the source asks.
fn choose(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let replace = byte(g, at(c.esp, 0x188))?;
    cmp8(c, replace, c.ebx);
    if !equal(c) {
        c.eax = g.u32(at(c.esp, 0x10))?;
        c.eax = g.u32(at(c.eax, 0xec))?;
        cmp(c, c.eax, c.ebp);
        if !equal(c) {
            let flags = g.u32(at(c.esp, 0x2c))?;
            let flags = flags | 4;
            g.set_u32(at(c.esp, 0x2c), flags)?;
            test(c, flags);
            c.ecx = at(c.esp, 0x2c);
            return spawn(c, g, c.ecx, 0xfd265);
        }
    }
    c.esi = zero(c);
    material_effect(c, g)
}

fn material_effect(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.eax = g.u32(at(c.esp, c.esi.wrapping_mul(4).wrapping_add(0x20)))?;
        cmp(c, c.eax, c.ebp);
        if !equal(c) {
            c.edx = at(c.esp, 0x2c);
            return spawn(c, g, c.edx, 0xfd28a);
        }
        if !next_material(c) {
            return definition_effect(c, g);
        }
    }
}

fn next_material(c: &mut CpuAbi) -> bool {
    c.esi = inc(c, c.esi);
    cmp(c, c.esi, 3);
    below(c)
}

fn definition_effect(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esp, 0x2c))?;
    c.eax = g.u32(at(c.esp, 0x10))?;
    c.eax = g.u32(at(c.eax, 0x144))?;
    c.edx = or(c, c.edx, 4);
    cmp(c, c.eax, c.ebp);
    g.set_u32(at(c.esp, 0x2c), c.edx)?;
    if !equal(c) {
        c.ecx = at(c.esp, 0x2c);
        return spawn(c, g, c.ecx, 0xfd2b7);
    }
    sounds(c, g)
}

fn sounds(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = zero(c);
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    sound(c, g)
}

/// The material sounds, from the one `eax` indexes.
fn sound(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.edx = g.u32(at(c.esp, c.eax.wrapping_mul(4).wrapping_add(0x14)))?;
        cmp(c, c.edx, c.ebp);
        if !equal(c) {
            c.eax = g.u32(at(c.esp, 0x170))?;
            copy(g, &mut c.ecx, c.eax, at(c.esp, 0x94))?;
            c.ecx = g.u32(at(c.eax, 4))?;
            c.eax = g.u32(at(c.eax, 8))?;
            g.set_u32(at(c.esp, 0x9c), c.eax)?;
            c.eax = g.u32(at(c.esp, 0x16c))?;
            g.set_u32(at(c.esp, 0x98), c.ecx)?;
            return g.call(c, 0x18_8dd0, 0xfd2fc).map_err(Into::into);
        }
        if !next_sound(c, g)? {
            return impact_end(c, g);
        }
    }
}

fn next_sound(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = inc(c, c.eax);
    cmp(c, c.eax, 3);
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    Ok(below(c))
}

fn play(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(UP)?;
    load_ss(c, g, 0, ONE)?;
    g.set_u32(at(c.esp, 0xa0), c.eax)?;
    copy(g, &mut c.eax, c.ecx, at(c.esp, 0xa4))?;
    c.eax = g.u32(at(c.ecx, 4))?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.esp, 0xac), c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x90))?;
    g.set_u32(at(c.esp, 0xa8), c.eax)?;
    c.eax = g.u32(at(c.esp, 0x8c))?;
    g.set_u32(at(c.esp, 0xb4), c.ecx)?;
    g.set_u32(at(c.esp, 0xb0), c.eax)?;
    set_byte(g, at(c.esp, 0x2e), c.ebx)?;
    set_half(g, at(c.esp, 0x2c), c.ebx)?;
    c.ecx = 9;
    c.esi = at(c.esp, 0x94);
    c.edi = at(c.esp, 0x38);
    movs(c, g)?;
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x30);
    store_ss(c, g, 0, at(c.esp, 0x34))?;
    set_byte(g, at(c.esp, 0x33), 0x11)?;
    g.set_u32(at(c.esp, 0x38), c.ebx)?;
    g.set_u32(at(c.esp, 0x78), c.ebp)?;
    g.set_u32(at(c.esp, 0x74), c.ebp)?;
    g.set_u32(at(c.esp, 0x80), c.ebx)?;
    g.set_u32(at(c.esp, 0x7c), c.ebx)?;
    g.set_u32(at(c.esp, 0x84), c.ebx)?;
    g.call(c, 0x18_9fe0, 0xfd398).map_err(Into::into)
}

fn impact_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x150);
    g.ret(c, 0x28).map_err(Into::into)
}

pub(super) fn impact_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0xfd130 => {
            c.eax = g.u32(at(c.esp, 0x174))?;
            c.edx = g.u32(at(c.esp, 0x16c))?;
            push(c, g, c.eax)?;
            c.eax = at(c.esp, 0xbc);
            c.ecx = c.edi;
            g.call(c, 0x17_63a0, 0xfd14d).map_err(Into::into)
        }
        0xfd14d => parameters(c, g),
        0xfd23b => choose(c, g),
        0xfd265 => impact_end(c, g),
        0xfd28a => {
            if next_material(c) {
                material_effect(c, g)
            } else {
                definition_effect(c, g)
            }
        }
        0xfd2b7 => sounds(c, g),
        0xfd2fc => play(c, g),
        _ => {
            c.eax = g.u32(at(c.esp, 0x10))?;
            if next_sound(c, g)? {
                sound(c, g)
            } else {
                impact_end(c, g)
            }
        }
    }
}
