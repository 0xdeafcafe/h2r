//! Script object lists. The first call advances a cursor on the stack.
//! Subsequent links are followed directly with the pool's runtime stride.

use super::*;

pub(super) fn attach(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x2730b1 {
        c.esi = pop(c, m)?;
        return Ok(TransferAbi::jump(0x201df0));
    }
    c.ecx = m.u32(AI)?;
    low(&mut c.edx, m.u8(at(c.ecx, 1))?);
    test_byte(c, c.edx);
    push(c, m, c.esi)?;
    c.esi = m.u32(SCENARIO)?;
    if c.edx as u8 != 0 && !missing(c, c.edi) && !missing(c, c.eax) {
        c.eax &= 0xffff;
        logic_flags(c, c.eax);
        let count = m.u32(at(c.esi, 0x160))?;
        sub_flags(c, c.eax, count, 32);
        if (c.eax as i32) < count as i32 {
            c.edx = m.u32(at(c.esi, 0x164))?;
            c.ecx = imul(c, c.eax, 0x74);
            c.ecx = add(c, c.ecx, c.edx);
            word(&mut c.edx, m.u16(at(c.ecx, 0x36))?);
            sub_flags(c, c.edx, NONE, 16);
            if c.edx as u16 != 0xffff {
                c.esi = m.u32(at(c.esi, 0x17c))?;
                c.edx = at(c.esi, (c.edx as i16 as u32).wrapping_mul(8));
                c.edx = m.u32(at(c.edx, 4))?;
                if !missing(c, c.edx) {
                    c.ecx = (m.u32(at(c.ecx, 0x20))? >> 10) & 0xffffff01;
                    logic_flags(c, c.ecx);
                    push(c, m, c.ecx)?;
                    push(c, m, c.edi)?;
                    return m.call(c, 0x1e0160, 0x2730b1);
                }
            }
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

fn list_head(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.ecx &= 0xffff;
    logic_flags(c, c.ecx);
    c.eax = triple(c.ecx);
    c.ecx = m.u32(LISTS)?;
    c.edx = records(m, c.ecx)?;
    c.eax = object(m, c.edx, c.eax)?;
    Ok(())
}

fn next_unit(c: &mut CpuAbi, m: &Guest, pool: u32) -> Result<u32, GuestFault> {
    if missing(c, c.esi) {
        return Ok(NONE);
    }
    c.ecx = m.u32(at(pool, 0x24))?;
    c.edx = records(m, pool)?;
    c.esi = imul(c, c.esi & 0xffff, c.ecx);
    c.esi = add(c, c.esi, c.edx);
    c.edi = c.esi;
    c.esi = m.u32(at(c.edi, 8))?;
    if !missing(c, c.esi) {
        c.eax = imul(c, c.esi & 0xffff, c.ecx);
        c.eax = add(c, c.eax, c.edx);
    }
    m.u32(at(c.edi, 4))
}

pub(super) fn attach_list(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x2730c0 {
        push(c, m, c.ebp)?;
        c.ebp = m.u32(at(c.esp, 8))?;
        c.eax = NONE;
        missing(c, c.ecx);
        push(c, m, c.edi)?;
        if c.ecx != NONE {
            list_head(c, m)?;
            push(c, m, c.ebx)?;
            c.ebx = at(c.esp, 16);
            m.set_u32(c.ebx, c.eax)?;
            return m.call(c, LIST_NEXT, 0x2730f2);
        }
    }
    if pc == 0x273107 {
        if !missing(c, c.esi) {
            c.eax = m.u32(LINKS)?;
        }
        c.edi = next_unit(c, m, c.eax)?;
        if missing(c, c.edi) {
            c.esi = pop(c, m)?;
        }
    } else {
        if pc == 0x2730f2 {
            c.ebx = pop(c, m)?;
        }
        missing(c, c.eax);
        c.edi = c.eax;
        if c.edi != NONE {
            push(c, m, c.esi)?;
            c.esi = m.u32(at(c.esp, 16))?;
        }
    }
    if c.edi != NONE {
        c.eax = c.ebp;
        return m.call(c, 0x273040, 0x273107);
    }
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

fn finish_detach(c: &mut CpuAbi, m: &Guest) -> Exit {
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn detach_list(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x273150 {
        push(c, m, c.ecx)?;
        c.eax = NONE;
        missing(c, c.ecx);
        push(c, m, c.ebx)?;
        if c.ecx != NONE {
            list_head(c, m)?;
            c.ebx = at(c.esp, 4);
            m.set_u32(c.ebx, c.eax)?;
            return m.call(c, LIST_NEXT, 0x27317d);
        }
    }
    if pc == 0x2731b6 {
        c.ebx = m.u32(LINKS)?;
        c.eax = next_unit(c, m, c.ebx)?;
        missing(c, c.eax);
    } else if pc != 0x27318e {
        if missing(c, c.eax) {
            return finish_detach(c, m);
        }
        c.ebx = m.u32(LINKS)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.esp, 8))?;
        push(c, m, c.edi)?;
    }
    for _ in 0..256 {
        if c.eax == NONE {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            return finish_detach(c, m);
        }
        c.edx = m.u32(OBJECTS)?;
        c.eax &= 0xffff;
        logic_flags(c, c.eax);
        c.ecx = triple(c.eax);
        c.eax = records(m, c.edx)?;
        c.eax = object(m, c.eax, c.ecx)?;
        c.eax = m.u32(at(c.eax, 0x12c))?;
        if !missing(c, c.eax) {
            push(c, m, 0)?;
            push(c, m, c.eax)?;
            return m.call(c, 0x1e1a00, 0x2731b6);
        }
        c.eax = next_unit(c, m, c.ebx)?;
        missing(c, c.eax);
    }
    if c.eax == NONE {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        return finish_detach(c, m);
    }
    Ok(TransferAbi::resume(0x27318e))
}

/// Resolve a salted object index. Only bipeds and vehicles carry the
/// targeting bits. The record's salt is signed, including negative salts.
fn mark_target(c: &mut CpuAbi, m: &mut Guest, mask: u32) -> Result<(), GuestFault> {
    c.edi = 0;
    if !missing(c, c.esi) {
        c.ecx = m.u32(at(c.ebx, 0x38))?;
        c.edx = c.esi & 0xffff;
        sub_flags(c, c.edx, c.ecx, 32);
        if (c.edx as i32) < c.ecx as i32 {
            c.ecx = m.u32(at(c.ebx, 0x24))?;
            c.ecx = imul(c, c.ecx, c.edx);
            c.ecx = add(c, c.ecx, records(m, c.ebx)?);
            word(&mut c.edx, m.u16(c.ecx)?);
            if c.edx as u16 != 0 {
                c.edx = c.edx as i16 as u32;
                c.esi = ((c.esi as i32) >> 16) as u32;
                if c.edx == c.esi {
                    c.edi = c.ecx;
                }
            }
        }
    }
    if !test(c, c.edi) {
        return Ok(());
    }
    low(&mut c.ecx, m.u8(at(c.edi, 3))?);
    c.edx = 1u32.wrapping_shl(c.ecx);
    if !test(c, c.edx & 3) {
        return Ok(());
    }
    c.ecx = m.u32(at(c.edi, 8))?;
    if test(c, c.ecx) {
        low(&mut c.edx, m.u8(at(c.esp, 0x18))?);
        let enabled = test_byte(c, c.edx);
        c.edx = m.u32(at(c.ecx, 0x134))?;
        c.edx = if enabled { c.edx | mask } else { c.edx & !mask };
        logic_flags(c, c.edx);
        m.set_u32(at(c.ecx, 0x134), c.edx)?;
    }
    Ok(())
}
fn finish_preference(c: &mut CpuAbi, m: &Guest) -> Exit {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn target_preference(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    let (entry, mask) = if pc < 0x275270 {
        (0x275160, 0x80)
    } else {
        (0x275270, 0x100)
    };
    if pc == entry {
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        c.eax = NONE;
        missing(c, c.ecx);
        push(c, m, c.esi)?;
        if c.ecx != NONE {
            list_head(c, m)?;
            c.ebx = at(c.esp, 8);
            m.set_u32(c.ebx, c.eax)?;
            return m.call(c, LIST_NEXT, entry + 0x2e);
        }
    }
    if pc != entry + 0x50 {
        missing(c, c.eax);
        c.esi = c.eax;
        if c.eax == NONE {
            return finish_preference(c, m);
        }
        c.ebx = m.u32(OBJECTS)?;
        c.eax = m.u32(at(c.esp, 8))?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(LINKS)?;
        push(c, m, c.edi)?;
    }
    for _ in 0..256 {
        mark_target(c, m, mask)?;
        if missing(c, c.eax) {
            c.esi = NONE;
        } else {
            c.edx = m.u32(at(c.ebp, 0x24))?;
            c.esi = records(m, c.ebp)?;
            c.eax = imul(c, c.eax & 0xffff, c.edx);
            c.eax = add(c, c.eax, c.esi);
            c.edi = c.eax;
            c.eax = m.u32(at(c.edi, 8))?;
            if !missing(c, c.eax) {
                c.ecx = imul(c, c.eax & 0xffff, c.edx);
                c.ecx = add(c, c.ecx, c.esi);
            }
            c.esi = m.u32(at(c.edi, 4))?;
        }
        if missing(c, c.esi) {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            return finish_preference(c, m);
        }
    }
    Ok(TransferAbi::resume(entry + 0x50))
}
