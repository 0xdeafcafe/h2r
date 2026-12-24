//! Clump state queries, member iteration and pathfinding availability.

use runtime::{CpuAbi, Guest, TransferAbi};

use crate::behavior_math::cpu::*;

const CLUMPS: u32 = 0x50_2420;
const ACTORS: u32 = 0x4f_55f0;
const OBJECTS: u32 = 0x4e_0300;
const TIME: u32 = 0x51_0c54;
/// Retail's double-width postcombat wait, compared as a float.
const POSTCOMBAT_WAIT: u32 = 0x45_dcfc;

/// `eax` = the clump record of the datum in the first argument.
fn clump(c: &mut CpuAbi, g: &Guest) -> Fault {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(CLUMPS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    Ok(())
}

fn index(c: &mut CpuAbi) {
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(5);
    c.eax = shl(c, c.eax, 4);
}

/// `0x269da0(a, b) -> eax`: the temporary props' sort order.
pub(super) fn compare_temp_props(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    c.edx = g.u32(at(c.esp, 4))?;
    set_low16(&mut c.eax, g.u16(at(c.edx, 8))?.into());
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 0xc))?;
    set_low16(&mut c.ecx, g.u16(at(c.esi, 8))?.into());
    cmp16(c, c.eax as u16, c.ecx as u16);
    if !less_or_equal(c) {
        c.eax = u32::MAX;
    } else {
        let mut after = true;
        if !less(c) {
            c.ecx = g.u32(at(c.edx, 0xc))?;
            c.eax = or(c, c.eax, u32::MAX);
            cmp(c, c.ecx, c.eax);
            if !equal(c) {
                cmp(c, g.u32(at(c.esi, 0xc))?, c.eax);
                after = !equal(c);
            }
        }
        if after {
            c.eax = 1;
        }
    }
    c.esi = pop(c, g)?;
    Ok(g.ret(c, 0)?)
}

/// `0x26b630(clump, _, _) -> ax`: clear the clump's `+0x3e`; `ret 0xc`.
pub(super) fn idle_next_state(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    clump(c, g)?;
    index(c);
    g.set_u16(at(c.eax.wrapping_add(c.edx), 0x3e), 0)?;
    set_low16(&mut c.eax, 0xffff);
    logic_flags(c, u32::MAX);
    Ok(g.ret(c, 0xc)?)
}

/// `0x26b660(clump, _, _) -> ax`: state zero once the wait has passed.
pub(super) fn postcombat_next_state(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(CLUMPS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(TIME)?;
    index(c);
    c.eax = add(c, c.eax, c.edx);
    c.edx = g.u32(at(c.ecx, 8))?;
    c.edx = sub(c, c.edx, g.u32(at(c.eax, 0x28))?);
    cvtsi2ss(c, 0x26_b686, 0, c.edx)?;
    let rate = g.u32(at(c.ecx, 4))?;
    mulss(c, 0x26_b68a, 0, rate)?;
    let wait = g.u32(POSTCOMBAT_WAIT)?;
    comiss(c, 0x26_b68f, 0, wait)?;
    if below_or_equal(c) {
        set_low16(&mut c.eax, 0xffff);
        logic_flags(c, u32::MAX);
    } else {
        g.set_u8(at(c.eax, 0x30), 0)?;
        set_low16(&mut c.eax, 0);
        logic_flags(c, 0);
    }
    Ok(g.ret(c, 0xc)?)
}

/// `0x26bdd0(iterator in edx) -> eax`: the next actor's record, or zero.
pub(super) fn next_member(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    c.ecx = g.u32(at(c.edx, 4))?;
    c.eax = 0;
    logic_flags(c, 0);
    cmp(c, c.ecx, u32::MAX);
    if !equal(c) {
        c.eax = c.ecx;
        c.eax = and(c, c.eax, 0xffff);
        c.eax = imul(c, c.eax, 0x888);
        push(c, g, c.esi)?;
        c.esi = g.u32(ACTORS)?;
        c.eax = add(c, c.eax, g.u32(at(c.esi, 0x44))?);
        g.set_u32(c.edx, c.ecx)?;
        c.ecx = g.u32(at(c.eax, 0x80))?;
        g.set_u32(at(c.edx, 4), c.ecx)?;
        c.esi = pop(c, g)?;
    }
    Ok(g.ret(c, 0)?)
}

/// `al` = whether bit 0 of the biped's `+0x348` is clear, for a `+0x3dc`
/// state of one; else one.
fn biped(c: &mut CpuAbi, g: &Guest) -> Fault {
    let state = g.u8(at(c.eax, 0x3dc))?;
    cmp8(c, state, 1);
    if equal(c) {
        flag_clear(c, g.u8(at(c.eax, 0x348))?);
    } else {
        set_low8(&mut c.eax, 1);
    }
    Ok(())
}

/// `not al; and al, 1`.
fn flag_clear(c: &mut CpuAbi, flags: u8) {
    let value = !flags & 1;
    set_low8(&mut c.eax, value.into());
    logic_flags(c, value.into());
}

/// `0x26be60(biped in eax) -> al`.
pub(super) fn biped_pathfinding(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    biped(c, g)?;
    Ok(g.ret(c, 0)?)
}

/// `0x26be90(object in eax) -> al`: the same for the object's topmost parent,
/// of a biped or a type twelve.
pub(super) fn object_pathfinding(c: &mut CpuAbi, g: &mut Guest, mut pc: u32) -> Step {
    const PARENT: u32 = 0x26_bea2;
    let mut trips = 0;
    if pc != PARENT {
        c.ecx = or(c, c.ecx, u32::MAX);
        cmp(c, c.eax, u32::MAX);
        push(c, g, c.esi)?;
        c.esi = g.u32(OBJECTS)?;
        if !equal(c) {
            c.edx = g.u32(at(c.esi, 0x44))?;
            pc = PARENT;
        }
    }
    if pc == PARENT {
        loop {
            if yields(&mut trips) {
                return Ok(TransferAbi::resume(PARENT));
            }
            c.ecx = c.eax;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = c.eax.wrapping_mul(3);
            c.eax = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
            c.eax = g.u32(at(c.eax, 0x14))?;
            cmp(c, c.eax, u32::MAX);
            if equal(c) {
                break;
            }
        }
    }
    c.edx = g.u32(at(c.esi, 0x44))?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = c.ecx.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    c.ecx = g.u8(at(c.eax, 0xaa))? as i8 as u32;
    logic_flags(c, c.ecx);
    c.esi = pop(c, g)?;
    if equal(c) {
        biped(c, g)?;
    } else {
        cmp(c, c.ecx, 0xc);
        let mut vehicle = equal(c);
        if vehicle {
            let state = g.u8(at(c.eax, 0x17c))?;
            cmp8(c, state, 1);
            vehicle = equal(c);
        }
        if vehicle {
            flag_clear(c, g.u8(at(c.eax, 0x12c))? >> 7);
        } else {
            set_low8(&mut c.eax, 1);
        }
    }
    Ok(g.ret(c, 0)?)
}
