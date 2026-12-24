//! A clump's props and the actors' references to them.

use runtime::{CpuAbi, Guest, TransferAbi};

use crate::behavior_math::cpu::*;

const ACTORS: u32 = 0x4f_55f0;
const OBJECTS: u32 = 0x4e_0300;
const CLUMPS: u32 = 0x50_2420;
const PROPS: u32 = 0x50_241c;
const REFS: u32 = 0x50_2418;
const PAIRS: u32 = 0x50_2414;
const CONSIDER_STAMP: u32 = 0x4d_e2fc;
const CONSIDERING_NEW: u32 = 0x4d_e2f8;

/// `0x269de0(object, a, b, count*)`: consider the object, its siblings and
/// their children while the count is under a hundred; `ret 0x10`.
pub(super) fn consider_objects(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    let mut next = pc;
    loop {
        next = match next {
            0x26_9de0 => {
                c.ecx = g.u32(at(c.esp, 4))?;
                cmp(c, c.ecx, u32::MAX);
                if equal(c) {
                    return Ok(g.ret(c, 0x10)?);
                }
                push(c, g, c.ebx)?;
                c.ebx = g.u32(at(c.esp, 0x10))?;
                push(c, g, c.ebp)?;
                c.ebp = g.u32(at(c.esp, 0x18))?;
                push(c, g, c.esi)?;
                c.esi = g.u32(at(c.esp, 0x14))?;
                push(c, g, c.edi)?;
                0x26_9e00
            }
            0x26_9e00 => {
                set_low16(&mut c.edx, g.u16(c.ebp)?.into());
                cmp16(c, c.edx as u16, 0x64);
                if !less(c) {
                    break;
                }
                c.edi = g.u32(OBJECTS)?;
                c.edi = g.u32(at(c.edi, 0x44))?;
                c.edx = c.edx as i16 as u32;
                push(c, g, 0)?;
                c.edx <<= 4;
                c.edx = add(c, c.edx, c.ebx);
                push(c, g, c.edx)?;
                c.eax = c.ecx;
                push(c, g, u32::MAX)?;
                c.eax = and(c, c.eax, 0xffff);
                push(c, g, c.esi)?;
                c.eax = c.eax.wrapping_mul(3);
                c.edi = g.u32(at(c.edi, c.eax.wrapping_mul(4).wrapping_add(8)))?;
                push(c, g, c.ecx)?;
                return Ok(g.call(c, 0x26_9e60, 0x26_9e35)?);
            }
            0x26_9e35 => {
                let limit = g.u16(at(c.esi, 0x24))?;
                cmp16(c, c.eax as u16, limit);
                if !less(c) {
                    inc_word(c, g, c.ebp)?;
                }
                c.eax = g.u32(at(c.edi, 0x10))?;
                cmp(c, c.eax, u32::MAX);
                if !equal(c) {
                    push(c, g, c.ebp)?;
                    push(c, g, c.ebx)?;
                    push(c, g, c.esi)?;
                    push(c, g, c.eax)?;
                    return Ok(g.call(c, 0x26_9de0, 0x26_9e50)?);
                }
                0x26_9e50
            }
            _ => {
                c.ecx = g.u32(at(c.edi, 0xc))?;
                cmp(c, c.ecx, u32::MAX);
                if equal(c) {
                    break;
                }
                0x26_9e00
            }
        };
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    Ok(g.ret(c, 0x10)?)
}

/// `0x26a480(clump in eax, age) -> ax`: delete the props older than `age`;
/// `ret 4`.
pub(super) fn cull(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    const NEXT: u32 = 0x26_a4a6;
    if pc == 0x26_a480 {
        c.ecx = g.u32(CLUMPS)?;
        c.edx = g.u32(at(c.ecx, 0x44))?;
        push(c, g, c.ebx)?;
        c.eax = and(c, c.eax, 0xffff);
        push(c, g, c.ebp)?;
        set_low16(&mut c.ebp, g.u16(at(c.esp, 0xc))?.into());
        push(c, g, c.esi)?;
        c.eax = c.eax.wrapping_mul(5);
        c.eax = shl(c, c.eax, 4);
        c.esi = g.u32(at(c.eax.wrapping_add(c.edx), 0x14))?;
        push(c, g, c.edi)?;
        c.edi = c.eax.wrapping_add(c.edx);
        c.ebx = 0;
        logic_flags(c, 0);
    } else if pc == 0x26_a4d5 {
        c.ebx = inc(c, c.ebx);
    }
    let mut trips = 0;
    loop {
        if yields(&mut trips) {
            return Ok(TransferAbi::resume(NEXT));
        }
        cmp(c, c.esi, u32::MAX);
        if equal(c) {
            break;
        }
        c.ecx = g.u32(PROPS)?;
        c.edx = g.u32(at(c.ecx, 0x44))?;
        c.eax = c.esi;
        c.eax = and(c, c.eax, 0xffff);
        c.eax = imul(c, c.eax, 0xc4);
        c.eax = add(c, c.eax, c.edx);
        let age = g.u16(at(c.eax, 0xc))?;
        cmp16(c, age, c.ebp as u16);
        c.ecx = c.esi;
        c.esi = g.u32(at(c.eax, 0x14))?;
        if less(c) {
            push(c, g, c.ecx)?;
            push(c, g, c.edi)?;
            return Ok(g.call(c, 0x26_aaf0, 0x26_a4d5)?);
        }
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    set_low16(&mut c.eax, c.ebx);
    c.ebx = pop(c, g)?;
    Ok(g.ret(c, 4)?)
}

/// `0x26a740(object in ecx, clump in esi)`: consider the object into a local
/// record, then make its prop.
pub(super) fn new_prop(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x26_a740 => {
            c.esp = sub(c, c.esp, 0x10);
            push(c, g, c.ebx)?;
            c.ebx = g.u32(CONSIDER_STAMP)?;
            push(c, g, 1)?;
            c.eax = at(c.esp, 8);
            push(c, g, c.eax)?;
            push(c, g, u32::MAX)?;
            push(c, g, c.esi)?;
            c.ebx = inc(c, c.ebx);
            push(c, g, c.ecx)?;
            g.set_u32(CONSIDER_STAMP, c.ebx)?;
            g.set_u8(CONSIDERING_NEW, 1)?;
            Ok(g.call(c, 0x26_9e60, 0x26_a768)?)
        }
        0x26_a768 => {
            push(c, g, c.esi)?;
            c.ebx = at(c.esp, 8);
            g.set_u8(CONSIDERING_NEW, 0)?;
            Ok(g.call(c, 0x26_a780, 0x26_a779)?)
        }
        _ => {
            c.ebx = pop(c, g)?;
            c.esp = add(c, c.esp, 0x10);
            Ok(g.ret(c, 0)?)
        }
    }
}

/// `0x26a780(record in ebx, clump) -> eax`: a new prop from the record;
/// `ret 4`.
pub(super) fn new_from_record(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x26_a780 => {
            c.eax = 0;
            logic_flags(c, 0);
            set_low16(&mut c.eax, g.u16(at(c.ebx, 8))?.into());
            push(c, g, c.ebp)?;
            c.ebp = g.u32(at(c.esp, 8))?;
            push(c, g, c.esi)?;
            push(c, g, c.eax)?;
            push(c, g, c.ebp)?;
            return Ok(g.call(c, 0x26_a4f0, 0x26_a793)?);
        }
        0x26_a793 => {
            c.esi = c.eax;
            cmp(c, c.esi, u32::MAX);
            if !equal(c) {
                c.edx = g.u32(PROPS)?;
                c.eax = g.u32(at(c.edx, 0x44))?;
                push(c, g, c.edi)?;
                c.edi = c.esi;
                c.edi = and(c, c.edi, 0xffff);
                c.ecx = 0;
                logic_flags(c, 0);
                c.edi = imul(c, c.edi, 0xc4);
                set_low16(&mut c.ecx, g.u16(at(c.ebx, 8))?.into());
                c.edi = add(c, c.edi, c.eax);
                c.eax = g.u32(at(c.ebx, 4))?;
                c.edx = c.ebp;
                push(c, g, c.ecx)?;
                set_low16(&mut c.ecx, g.u16(c.ebx)?.into());
                return Ok(g.call(c, 0x26_a310, 0x26_a7c8)?);
            }
        }
        _ => c.edi = pop(c, g)?,
    }
    c.eax = c.esi;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    Ok(g.ret(c, 4)?)
}

/// `0x26abd0(reference in esi)`: unlink it from its actor and prop, then free
/// its pair.
pub(super) fn remove_ref(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x26_abd0 {
        c.ecx = g.u32(at(c.esi, 4))?;
        c.eax = g.u32(ACTORS)?;
        c.ecx = and(c, c.ecx, 0xffff);
        c.ecx = imul(c, c.ecx, 0x888);
        push(c, g, c.ebx)?;
        push(c, g, c.edi)?;
        c.edi = g.u32(at(c.eax, 0x44))?;
        c.eax = g.u32(at(c.esi, 0x30))?;
        c.ecx = add(c, c.ecx, c.edi);
        cmp(c, c.eax, u32::MAX);
        c.edi = g.u32(REFS)?;
        if equal(c) {
            c.eax = g.u32(at(c.esi, 0x2c))?;
            c.edx = g.u32(at(c.ecx, 0x58))?;
            g.set_u32(at(c.ecx, 0x58), c.eax)?;
        } else {
            c.ecx = g.u32(at(c.edi, 0x44))?;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = imul(c, c.eax, 0x3c);
            c.edx = g.u32(at(c.eax.wrapping_add(c.ecx), 0x2c))?;
            c.eax = add(c, c.eax, c.ecx);
            c.ecx = g.u32(at(c.esi, 0x2c))?;
            g.set_u32(at(c.eax, 0x2c), c.ecx)?;
        }
        c.ecx = g.u32(at(c.esi, 0x2c))?;
        cmp(c, c.ecx, u32::MAX);
        if !equal(c) {
            c.eax = g.u32(at(c.edi, 0x44))?;
            c.edi = g.u32(at(c.esi, 0x30))?;
            c.ecx = and(c, c.ecx, 0xffff);
            c.ecx = imul(c, c.ecx, 0x3c);
            g.set_u32(at(c.ecx.wrapping_add(c.eax), 0x30), c.edi)?;
        }
        c.ebx = g.u32(at(c.esi, 4))?;
        c.eax = c.edx;
        return Ok(g.call(c, 0x1e_2150, 0x26_ac40)?);
    }
    c.edi = pop(c, g)?;
    for offset in [4, 0x30, 0x2c] {
        g.set_u32(at(c.esi, offset), u32::MAX)?;
    }
    c.ebx = pop(c, g)?;
    Ok(g.ret(c, 0)?)
}

/// `0x26b1d0(actor in eax)`: remove its references not yet acknowledged.
pub(super) fn remove_unacknowledged(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    const NEXT: u32 = 0x26_b1f1;
    match pc {
        0x26_b1d0 => {
            c.ecx = g.u32(ACTORS)?;
            c.edx = g.u32(at(c.ecx, 0x44))?;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = imul(c, c.eax, 0x888);
            push(c, g, c.ebx)?;
            push(c, g, c.esi)?;
            push(c, g, c.edi)?;
            c.edi = g.u32(at(c.eax.wrapping_add(c.edx), 0x58))?;
            c.edx = g.u32(REFS)?;
        }
        0x26_b217 => {
            c.edx = g.u32(REFS)?;
            c.eax = c.ebx;
            return Ok(g.call(c, 0x16_ba40, 0x26_b224)?);
        }
        _ => {}
    }
    let mut trips = 0;
    loop {
        if yields(&mut trips) {
            return Ok(TransferAbi::resume(NEXT));
        }
        cmp(c, c.edi, u32::MAX);
        if equal(c) {
            break;
        }
        c.ecx = g.u32(at(c.edx, 0x44))?;
        c.esi = c.edi;
        c.esi = and(c, c.esi, 0xffff);
        c.esi = imul(c, c.esi, 0x3c);
        c.esi = add(c, c.esi, c.ecx);
        let acknowledged = g.u16(at(c.esi, 0x24))?;
        cmp16(c, acknowledged, 0);
        c.ebx = c.edi;
        c.edi = g.u32(at(c.esi, 0x2c))?;
        if less_or_equal(c) {
            return Ok(g.call(c, 0x26_abd0, 0x26_b217)?);
        }
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    Ok(g.ret(c, 0)?)
}

/// `0x26aaf0(clump record, prop)`: drop every reference to the prop, unlink
/// it from the clump and free it; `ret 8`.
pub(super) fn delete(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    const SEARCH: u32 = 0x26_ab80;
    const UNLINK: u32 = 1;
    let mut next = pc;
    let mut trips = 0;
    loop {
        next = match next {
            0x26_aaf0 => {
                c.edx = g.u32(PROPS)?;
                c.ecx = g.u32(at(c.edx, 0x44))?;
                push(c, g, c.ebp)?;
                c.ebp = g.u32(at(c.esp, 0xc))?;
                c.ebp = and(c, c.ebp, 0xffff);
                c.eax = c.ebp;
                c.eax = imul(c, c.eax, 0xc4);
                push(c, g, c.esi)?;
                push(c, g, c.edi)?;
                c.edi = g.u32(at(c.eax.wrapping_add(c.ecx), 0x18))?;
                cmp(c, c.edi, u32::MAX);
                if equal(c) {
                    UNLINK
                } else {
                    c.edx = g.u32(REFS)?;
                    push(c, g, c.ebx)?;
                    0x26_ab20
                }
            }
            0x26_ab20 => {
                c.ebx = g.u32(at(c.edx, 0x44))?;
                c.esi = c.edi;
                c.esi = and(c, c.esi, 0xffff);
                c.esi = imul(c, c.esi, 0x3c);
                c.esi = add(c, c.esi, c.ebx);
                c.ebx = g.u32(at(c.esi, 0x34))?;
                return Ok(g.call(c, 0x26_abd0, 0x26_ab38)?);
            }
            0x26_ab38 => {
                c.ecx = c.esi;
                return Ok(g.call(c, 0x26_ac60, 0x26_ab3f)?);
            }
            0x26_ab3f => {
                c.eax = g.u32(at(c.esi, 0x14))?;
                cmp(c, c.eax, u32::MAX);
                if !equal(c) {
                    c.edx = g.u32(PAIRS)?;
                    return Ok(g.call(c, 0x16_ba40, 0x26_ab52)?);
                }
                0x26_ab52
            }
            0x26_ab52 => {
                c.edx = g.u32(REFS)?;
                c.eax = c.edi;
                return Ok(g.call(c, 0x16_ba40, 0x26_ab5f)?);
            }
            0x26_ab5f => {
                cmp(c, c.ebx, u32::MAX);
                c.edi = c.ebx;
                if !equal(c) {
                    0x26_ab20
                } else {
                    c.edx = g.u32(PROPS)?;
                    c.ebx = pop(c, g)?;
                    UNLINK
                }
            }
            UNLINK => {
                c.esi = g.u32(at(c.esp, 0x10))?;
                c.eax = g.u32(at(c.esi, 0x14))?;
                c.esi = add(c, c.esi, 0x14);
                cmp(c, c.eax, u32::MAX);
                if equal(c) {
                    // An empty list: free the prop as it stands.
                    c.eax = g.u32(at(c.esp, 0x14))?;
                    return Ok(g.call(c, 0x16_ba40, 0x26_abbb)?);
                }
                c.edi = g.u32(at(c.edx, 0x44))?;
                SEARCH
            }
            SEARCH => {
                if yields(&mut trips) {
                    return Ok(TransferAbi::resume(SEARCH));
                }
                c.ecx = g.u32(c.esi)?;
                c.ecx = and(c, c.ecx, 0xffff);
                c.eax = c.ecx;
                c.eax = imul(c, c.eax, 0xc4);
                c.eax = add(c, c.eax, c.edi);
                cmp(c, c.ecx, c.ebp);
                if equal(c) {
                    c.eax = g.u32(at(c.eax, 0x14))?;
                    g.set_u32(c.esi, c.eax)?;
                    c.eax = g.u32(at(c.esp, 0x14))?;
                    return Ok(g.call(c, 0x16_ba40, 0x26_abbb)?);
                }
                c.esi = at(c.eax, 0x14);
                let link = g.u32(c.esi)?;
                cmp(c, link, u32::MAX);
                if equal(c) {
                    c.eax = g.u32(at(c.esp, 0x14))?;
                    return Ok(g.call(c, 0x16_ba40, 0x26_aba7)?);
                }
                SEARCH
            }
            _ => break,
        };
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    Ok(g.ret(c, 8)?)
}
