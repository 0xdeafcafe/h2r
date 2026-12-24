//! The ports that draw from the generator at `0x4e7408`.

use runtime::{CpuAbi, Guest};

use super::cpu::*;

const ACTORS: u32 = 0x4f_55f0;
const SEED: u32 = 0x4e_7408;
const TIME: u32 = 0x51_0c54;
const NONE: u32 = 0x46_fbe4;

/// Advance the seed at `seed`, leaving its high half in `eax`.
fn advance(c: &mut CpuAbi, g: &mut Guest, seed: u32) -> Fault {
    c.eax = imul(c, c.eax, 0x19_660d);
    c.eax = add(c, c.eax, 0x3c6e_f35f);
    g.set_u32(seed, c.eax)?;
    c.eax = shr(c, c.eax, 0x10);
    test(c, c.eax);
    Ok(())
}

/// Load the word at `slot` as an unsigned draw in `[0, 1)`.
fn unit(c: &mut CpuAbi, g: &mut Guest, pc: u32, slot: u32) -> Fault {
    fild32(c, g, pc, 0x344, slot)?;
    if less(c) {
        fadd32(c, g, pc + 6, 0x005, 0x45_dbb8)?;
    }
    fmul32(c, g, pc + 12, 0x00d, 0x45_dc50)
}

/// `0x1ac090(_, out state)`: a random delay in ticks into `+0x0e`; `ret 8`.
pub(super) fn random_delay(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    c.edx = g.u32(SEED)?;
    c.eax = g.u32(c.edx)?;
    c.ecx = g.u32(at(c.esp, 0xc))?;
    advance(c, g, c.edx)?;
    g.set_u32(at(c.esp, 0xc), c.eax)?;
    unit(c, g, 0x1a_c0b3, at(c.esp, 0xc))?;
    c.eax = g.u32(TIME)?;
    c.edx = sx16(g.u16(at(c.eax, 2))?);
    g.set_u32(at(c.esp, 0xc), c.edx)?;
    fadd32(c, g, 0x1a_c0d2, 0x005, 0x45_dbc0)?;
    fdouble(c, 0x1a_c0d8, 0x4c0)?;
    fimul32(c, g, 0x1a_c0da, 0x24c, at(c.esp, 0xc))?;
    fstp32(c, g, 0x1a_c0de, 0x15c, at(c.esp, 0xc))?;
    fld32(c, g, 0x1a_c0e2, 0x144, at(c.esp, 0xc))?;
    fistp32(c, g, 0x1a_c0e6, 0x31c, c.esp)?;
    set_low16(&mut c.eax, u32::from(g.u16(c.esp)?));
    set_u16(g, at(c.ecx, 0xe), c.eax)?;
    set_u8(g, at(c.ecx, 0x39), 0)?;
    set_low8(&mut c.eax, 1);
    c.ecx = pop(c, g)?;
    ret(c, g, 8)
}

/// `0x1a9c50(actor, _) -> ax`: one actor in the draw is marked once; `ret 8`.
pub(super) fn maybe_mark(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(ACTORS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    push(c, g, c.esi)?;
    c.esi = c.eax;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, 0x888);
    c.esi = add(c, c.esi, c.edx);
    cmp16(c, g.u16(at(c.esi, 0x358))?, 0);
    if !equal(c) {
        set_low8(&mut c.ecx, u32::from(g.u8(at(c.esi, 0x35e))?));
        test8(c, c.ecx as u8);
        if !equal(c) {
            set_low8(&mut c.edx, 1);
            return call(c, g, 0x1e_4650, 0x1a_9c89);
        }
    }
    unmarked(c, g)
}

fn unmarked(c: &mut CpuAbi, g: &mut Guest) -> Step {
    set_low16(&mut c.eax, u32::from(g.u16(NONE)?));
    c.esi = pop(c, g)?;
    ret(c, g, 8)
}

pub(super) fn maybe_mark_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    set_low8(&mut c.eax, u32::from(g.u8(at(c.esi, 0x226))?));
    test8(c, c.eax as u8);
    if !equal(c) {
        return unmarked(c, g);
    }
    c.ecx = g.u32(SEED)?;
    c.eax = g.u32(c.ecx)?;
    advance(c, g, c.ecx)?;
    g.set_u32(at(c.esp, 8), c.eax)?;
    unit(c, g, 0x1a_9cb1, at(c.esp, 8))?;
    set_low16(&mut c.eax, u32::from(g.u16(NONE)?));
    fld32(c, g, 0x1a_9cc9, 0x105, 0x45_dbbc)?;
    fcomip(c, 0x1a_9ccf, 0x7f1)?;
    fstp_st(c, 0x1a_9cd1, 0x5d8, 0)?;
    if above(c) {
        set_u8(g, at(c.esi, 0x226), 1)?;
    }
    c.esi = pop(c, g)?;
    ret(c, g, 8)
}

/// `0x1b53a0(actor, _) -> ax`: `0x38` against the draw's chance from the
/// weapon's definition, else none; `ret 8`.
pub(super) fn fire_chance(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    c.eax = g.u32(ACTORS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 0xc))?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(NONE)?;
    push(c, g, c.esi)?;
    c.esi = c.ebx;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, 0x888);
    push(c, g, c.edi)?;
    c.edi = 0x38;
    c.esi = add(c, c.esi, c.ecx);
    cmp16(c, c.ebp as u16, c.edi as u16);
    if equal(c) {
        return fired(c, g);
    }
    load_ss(c, 0, g.u32(0x45_dbc0)?);
    store_ss(c, g, 0, at(c.esp, 0x18))?;
    call(c, g, 0x1e_4ef0, 0x1b_53e4)
}

pub(super) fn fire_chance_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    test(c, c.eax);
    if !equal(c) {
        c.ecx = g.u32(TIME)?;
        c.edx = g.u32(at(c.ecx, 8))?;
        c.ecx = sx16(g.u16(at(c.ecx, 2))?);
        c.edx = sub(c, c.edx, g.u32(at(c.esi, 0x2fc))?);
        c.ecx = shl1(c, c.ecx);
        cmp(c, c.edx, c.ecx);
        let offset = if less(c) { 0x34 } else { 0x30 };
        load_ss(c, 0, g.u32(at(c.eax, offset))?);
        store_ss(c, g, 0, at(c.esp, 0x18))?;
    }
    c.ecx = g.u32(SEED)?;
    c.eax = g.u32(c.ecx)?;
    advance(c, g, c.ecx)?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    unit(c, g, 0x1b_5431, at(c.esp, 0x10))?;
    fld32(c, g, 0x1b_5443, 0x144, at(c.esp, 0x18))?;
    fcomip(c, 0x1b_5447, 0x7f1)?;
    fstp_st(c, 0x1b_5449, 0x5d8, 0)?;
    if !above(c) {
        c.edi = c.ebp;
    }
    fired(c, g)
}

fn fired(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(TIME)?;
    c.eax = g.u32(at(c.edx, 8))?;
    g.set_u32(at(c.esi, 0x2fc), c.eax)?;
    set_low16(&mut c.eax, c.edi);
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.ecx = pop(c, g)?;
    ret(c, g, 8)
}
