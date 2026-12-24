//! Reciprocal unit and actor links, activation, squad transfers and death.
use super::*;

pub(super) fn attach_unit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e0d50 {
        c.eax = m.u32(ACTORS)?;
        c.edx = m.u32(OBJECTS)?;
        push(c, m, c.ebx)?;
        c.ebx = m.u32(c.eax.wrapping_add(0x44))?;
        push(c, m, c.ebp)?;
        c.ebp = arg(c, m, 12)?;
        push(c, m, c.esi)?;
        c.esi = offset(c, c.edi);
        c.eax = c.ebp & 0xffff;
        logic_flags(c, c.eax);
        c.ecx = c.eax * 3;
        c.eax = m.u32(c.edx.wrapping_add(0x44))?;
        c.esi = add(c, c.esi, c.ebx);
        c.ebx = body(m, c.eax, c.ebp)?;
        c.eax = m.u32(c.ebx.wrapping_add(0x12c))?;
        cmp(c, c.eax, c.edi);
        if c.eax == c.edi {
            return finish_attach(c, m);
        }
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            push(c, m, 0)?;
            push(c, m, c.eax)?;
            return m.call(c, 0x1e1a00, 0x1e0d9d);
        }
    }
    if matches!(pc, 0x1e0d50 | 0x1e0d9d) {
        let old = m.u32(c.esi.wrapping_add(0x18))?;
        cmp(c, old, NONE);
        if old != NONE {
            push(c, m, c.edi)?;
            return m.call(c, 0x1e1250, 0x1e0da9);
        }
    }
    if pc != 0x1e0dba {
        push(c, m, 1)?;
        m.set_u32(c.esi.wrapping_add(0x18), c.ebp)?;
        push(c, m, c.ebp)?;
        m.set_u32(c.ebx.wrapping_add(0x12c), c.edi)?;
        return m.call(c, 0xcbf60, 0x1e0dba);
    }
    finish_attach(c, m)
}

fn finish_attach(c: &mut CpuAbi, m: &Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn detach_from_unit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e1250 {
        c.eax = arg(c, m, 4)?;
        actor(c, m)?;
        c.edx = m.u32(c.eax.wrapping_add(0x18))?;
        cmp(c, c.edx, NONE);
        if c.edx == NONE {
            return m.ret(c, 4);
        }
        push(c, m, c.edi)?;
        c.edi = m.u32(OBJECTS)?;
        c.edi = m.u32(c.edi.wrapping_add(0x44))?;
        c.ecx = c.edx & 0xffff;
        logic_flags(c, c.ecx);
        c.ecx = body(m, c.edi, c.edx)?;
        push(c, m, 0)?;
        m.set_u32(c.ecx.wrapping_add(0x12c), NONE)?;
        push(c, m, c.edx)?;
        m.set_u32(c.eax.wrapping_add(0x18), NONE)?;
        return m.call(c, 0xcbf60, 0x1e12a4);
    }
    c.edi = pop(c, m)?;
    m.ret(c, 4)
}

// 16-bit INC/DEC preserve both CF and its validity.
fn adjust_active(c: &mut CpuAbi, m: &mut Guest, increase: bool) -> Result<(), GuestFault> {
    let at = c.eax.wrapping_add(0x36a);
    let old = word(m, at)?;
    let next = if increase {
        old.wrapping_add(1)
    } else {
        old.wrapping_sub(1)
    };
    let overflow = old == if increase { 0x7fff } else { 0x8000 };
    let carry = (c.eflags & 1, c.eflags_defined & 1);
    set_word(m, at, next)?;
    logic_flags(c, next as i16 as u32);
    c.eflags |= carry.0 | u32::from((old ^ next) & 0x10) | (u32::from(overflow) << 11);
    c.eflags_defined = (c.eflags_defined & !1) | carry.1 | 0x10;
    Ok(())
}

pub(super) fn set_active(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e11b0 {
        c.edx = m.u32(ACTORS)?;
        push(c, m, c.ebx)?;
        c.ebx = m.u32(c.edx.wrapping_add(0x44))?;
        push(c, m, c.esi)?;
        c.esi = offset(c, c.eax);
        low(&mut c.edx, m.u8(c.esi.wrapping_add(c.ebx).wrapping_add(9))?);
        c.esi = c.esi.wrapping_add(c.ebx);
        cmp8(c, c.edx as u8, c.ecx as u8);
        low(&mut c.ebx, 1);
        if c.edx as u8 != c.ecx as u8 {
            test_byte(c, c.ecx as u8);
            if c.ecx as u8 != 0 {
                return m.call(c, 0x1e13f0, 0x1e11de);
            }
            c.eax = m.u32(TIME)?;
            m.set_u8(c.esi.wrapping_add(9), 0)?;
            c.ecx = m.u32(c.eax.wrapping_add(8))?;
            c.eax = m.u32(AI)?;
            m.set_u32(c.esi.wrapping_add(16), c.ecx)?;
            adjust_active(c, m, false)?;
        }
    } else {
        if pc == 0x1e11de {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.esi = pop(c, m)?;
                logic_flags(c, 0);
                c.ebx = pop(c, m)?;
                return m.ret(c, 0);
            }
            c.eax = m.u32(c.esi.wrapping_add(0x7c))?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.edx = m.u32(0x502420)?;
                c.edx = m.u32(c.edx.wrapping_add(0x44))?;
                c.ecx = (c.eax & 0xffff) * 80;
                let active = m.u8(c.ecx.wrapping_add(c.edx).wrapping_add(0x1c))?;
                cmp8(c, active, 0);
                if active == 0 {
                    return m.call(c, 0x268810, 0x1e120d);
                }
            }
        }
        c.eax = m.u32(AI)?;
        m.set_u8(c.esi.wrapping_add(9), c.ebx as u8)?;
        adjust_active(c, m, true)?;
    }
    c.esi = pop(c, m)?;
    low(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn test_activation_cluster_bit_vector(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e12b0 {
        pool(c, m)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = arg(c, m, 12)?;
        push(c, m, c.esi)?;
        c.esi = offset(c, c.eax);
        c.esi = c.esi.wrapping_add(c.edx);
        low(&mut c.ebx, 0);
        logic_flags(c, 0);
        return m.call(c, 0x1e13f0, 0x1e12d7);
    }
    if pc == 0x1e12d7 {
        test_byte(c, c.eax as u8);
        if c.eax as u8 != 0 {
            low(&mut c.eax, m.u8(c.esi.wrapping_add(7))?);
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.ecx = m.u32(c.esi.wrapping_add(0x18))?;
                return m.call(c, 0xbaf80, 0x1e13af);
            }
            c.esi = m.u32(c.esi.wrapping_add(0x1c))?;
            cmp(c, c.esi, NONE);
            if c.esi != NONE {
                swarm_clusters(c, m)?;
            }
        }
    } else {
        c.ecx = m.u32(OBJECTS)?;
        c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
        c.eax = body(m, c.edx, c.eax)?;
        c.eax = signed_word(m, c.eax.wrapping_add(0x2c))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.ecx = c.eax & 31;
            c.edx = 1 << c.ecx;
            c.eax = ((c.eax as i32) >> 5) as u32;
            c.ecx = m.u32(c.ebp.wrapping_add(c.eax.wrapping_mul(4)))?;
            c.esi = pop(c, m)?;
            logic_flags(c, c.ecx & c.edx);
            c.ebp = pop(c, m)?;
            low(&mut c.eax, u8::from(c.ecx & c.edx != 0));
            c.ebx = pop(c, m)?;
            return m.ret(c, 4);
        }
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

// Both kinds of link are indexed by the low word. Bound the total
// number of links as well as a single walk through a malformed chain.
fn swarm_clusters(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.edx = m.u32(0x5044c8)?;
    c.eax = m.u32(c.edx.wrapping_add(0x44))?;
    c.esi = m.u32(c.eax.wrapping_add((c.esi & 0xffff) * 52).wrapping_add(24))?;
    push(c, m, c.edi)?;
    c.edi = m.u32(OBJECTS)?;
    let mut budget = 0x10000u32;
    loop {
        cmp(c, c.esi, NONE);
        if c.esi == NONE {
            break;
        }
        c.edx = m.u32(c.edi.wrapping_add(0x44))?;
        c.eax = c.esi;
        c.ecx = body(m, c.edx, c.esi)?;
        c.esi = m.u32(c.ecx.wrapping_add(0x134))?;
        if c.esi == 0 {
            c.esi = signed_word(m, c.ecx.wrapping_add(0x13a))?.wrapping_add(c.ecx);
            c.esi = if c.esi != 0 {
                m.u32(c.esi.wrapping_add(12))?
            } else {
                NONE
            };
        } else {
            c.esi = NONE;
        }
        while c.eax != NONE {
            budget = budget.checked_sub(1).ok_or_else(|| invalid(c.eax))?;
            c.ecx = c.eax;
            c.eax = body(m, c.edx, c.eax)?;
            c.eax = m.u32(c.eax.wrapping_add(0x14))?;
        }
        c.ecx = (c.ecx & 0xffff) * 3;
        c.edx = m.u32(c.edx.wrapping_add(c.ecx * 4).wrapping_add(8))?;
        c.eax = signed_word(m, c.edx.wrapping_add(0x2c))?;
        cmp(c, c.eax, NONE);
        if c.eax == NONE {
            continue;
        }
        c.ecx = c.eax & 31;
        c.edx = 1 << c.ecx;
        c.eax = ((c.eax as i32) >> 5) as u32;
        let mask = m.u32(c.ebp.wrapping_add(c.eax.wrapping_mul(4)))?;
        low(&mut c.ebx, u8::from(mask & c.edx != 0));
        test_byte(c, c.ebx as u8);
        if c.ebx as u8 != 0 {
            break;
        }
    }
    c.edi = pop(c, m)?;
    Ok(())
}

pub(super) fn erase(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1e2990 => {
            c.edx = m.u32(ACTORS)?;
            c.eax = offset(c, c.ecx);
            push(c, m, c.esi)?;
            c.esi = m.u32(c.edx.wrapping_add(0x44))?;
            push(c, m, c.edi)?;
            c.edi = m.u32(c.eax.wrapping_add(c.esi).wrapping_add(0x1c))?;
            c.eax = add(c, c.eax, c.esi);
            c.esi = m.u32(c.eax.wrapping_add(0x18))?;
            push(c, m, c.ecx)?;
            return m.call(c, 0x1e2a90, 0x1e29b7);
        }
        0x1e29b7 => {
            cmp(c, c.esi, NONE);
            if c.esi != NONE {
                low(&mut c.eax, m.u8(c.esp.wrapping_add(12))?);
                test_byte(c, c.eax as u8);
                if c.eax as u8 != 0 {
                    push(c, m, 1)?;
                    push(c, m, c.esi)?;
                    return m.call(c, 0xb83b0, 0x1e29cc);
                }
                push(c, m, c.esi)?;
                return m.call(c, 0xb8540, 0x1e29df);
            }
            cmp(c, c.edi, NONE);
            if c.edi != NONE {
                push(c, m, c.edi)?;
                return m.call(c, 0x28e200, 0x1e29ef);
            }
        }
        0x1e29cc => {
            push(c, m, 1)?;
            push(c, m, c.esi)?;
            return m.call(c, 0xb8460, 0x1e29d4);
        }
        _ => {}
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn kill(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e2a00 {
        pool(c, m)?;
        push(c, m, c.ebx)?;
        low(&mut c.ebx, c.eax as u8);
        c.eax = offset(c, c.edi);
        low(&mut c.ecx, m.u8(c.eax.wrapping_add(c.edx).wrapping_add(7))?);
        c.eax = c.eax.wrapping_add(c.edx);
        test_byte(c, c.ecx as u8);
        push(c, m, c.esi)?;
        c.esi = m.u32(c.eax.wrapping_add(0x30))?;
        if c.ecx as u8 != 0 {
            c.eax = m.u32(c.eax.wrapping_add(0x1c))?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                return m.call(c, 0x28e2b0, 0x1e2a34);
            }
        } else {
            c.ecx = m.u32(c.eax.wrapping_add(24))? & 0xffff;
            test_byte(c, c.ebx as u8);
            c.edx = c.ecx * 3;
            c.ecx = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.ecx = m.u32(c.ecx.wrapping_add(c.edx * 4).wrapping_add(8))?;
            let at = c.ecx.wrapping_add(0x10a);
            let next = m.u8(at)? | if c.ebx as u8 != 0 { 0x40 } else { 0x20 };
            m.set_u8(at, next)?;
            test_byte(c, next);
            c.eax = m.u32(c.eax.wrapping_add(24))?;
            return m.call(c, 0xb7360, 0x1e2a6b);
        }
    }
    if matches!(pc, 0x1e2a00 | 0x1e2a34 | 0x1e2a6b) {
        low(&mut c.eax, m.u8(c.esp.wrapping_add(12))?);
        test_byte(c, c.eax as u8);
        if c.eax as u8 == 0 {
            push(c, m, 1)?;
            push(c, m, c.edi)?;
            return m.call(c, 0x1e1a00, 0x1e2a7b);
        }
    } else if pc == 0x1e2a7b {
        cmp(c, c.esi, NONE);
        if c.esi != NONE {
            push(c, m, c.esi)?;
            return m.call(c, 0x203360, 0x1e2a86);
        }
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn change_squad(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1e3400 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 12)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = m.u32(ACTORS)?;
            c.edx = m.u32(c.eax.wrapping_add(0x44))?;
            c.esi = offset(c, c.edi);
            push(c, m, c.edi)?;
            low(&mut c.ebx, 0);
            c.esi = add(c, c.esi, c.edx);
            return m.call(c, 0x1e22d0, 0x1e342a);
        }
        0x1e342a => {
            low(&mut c.eax, m.u8(c.esi.wrapping_add(10))?);
            test_byte(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return m.call(c, 0x203fb0, 0x1e3436);
            }
            let squad = m.u32(c.esi.wrapping_add(0x30))?;
            cmp(c, squad, NONE);
            if squad != NONE {
                push(c, m, 0)?;
                return m.call(c, 0x203ed0, 0x1e3445);
            }
        }
        0x1e3436 | 0x1e3445 => {}
        0x1e344c => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.ecx = c.ebp as i16 as u32;
                m.set_u32(c.esi.wrapping_add(0x34), c.ecx)?;
            } else {
                cmp16(c, c.ebp as u16, 0xffff);
                if c.ebp as u16 != 0xffff {
                    push(c, m, 1)?;
                    push(c, m, c.ebp)?;
                    push(c, m, c.edi)?;
                    return m.call(c, 0x203d70, 0x1e345f);
                }
            }
            c.ecx = c.edi;
            return m.call(c, 0x203f60, 0x1e3473);
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            return m.ret(c, 4);
        }
    }
    c.eax = c.edi;
    m.call(c, 0x1e13f0, 0x1e344c)
}
