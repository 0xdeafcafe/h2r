use super::*;

pub(super) fn seat_animation(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0c_8200 {
        push(c, m, c.ebx)?;
        c.eax = logic(c, c.eax & 0xffff);
        push(c, m, c.esi)?;
        c.esi = c.ecx;
        c.ecx = m.u32(OBJECTS)?;
        c.ecx = m.u32(at(c.ecx, 0x44))?;
        c.eax *= 3;
        c.eax = m.u32(header(c.ecx, c.eax))?;
        c.eax = m.u32(c.eax)?;
        c.eax = logic(c, c.eax & 0xffff);
        push(c, m, c.edi)?;
        c.edi = m.u32(TAGS)?;
        c.eax = shl(c, c.eax, 4);
        c.edi = m.u32(at(at(c.eax, c.edi), 8))?;
        clear_low(c, |c| &mut c.ebx);
        let seat = c.edx as i16;
        logic(c, seat as u32);
        if seat >= 0 {
            c.eax = m.u32(at(c.edi, 0x1c8))?;
            c.edx = seat as u32;
            cmp(c, c.edx, c.eax);
            if (c.edx as i32) < (c.eax as i32) {
                c.esi = logic(c, c.esi & 0xffff);
                c.eax = c.esi * 3;
                c.ecx = m.u32(header(c.ecx, c.eax))?;
                let kind = m.u8(at(c.ecx, 0xaa))?;
                cmp8(c, kind, 1);
                if kind == 1 {
                    c.edi = pop(c, m)?;
                    c.esi = pop(c, m)?;
                    set_low(&mut c.eax, 1);
                    c.ebx = pop(c, m)?;
                    return m.ret(c, 0);
                }
                c.eax = m.u32(at(c.edi, 0x1cc))?;
                c.edx = imul(c, c.edx, 0xb0);
                c.edx = m.u32(at(at(c.edx, c.eax), 4))?;
                c.eax = word(m, at(c.ecx, 0x12a))? as i16 as u32;
                c.eax = add(c, c.eax, c.ecx);
                c.esi = c.edx;
                return m.call(c, 0x1c_b920, 0x0c_8280);
            }
        }
        set_low(&mut c.eax, c.ebx as u8);
    } else {
        let found = test_al(c);
        set_low(&mut c.eax, if found { 1 } else { c.ebx as u8 });
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// Collect this object's seats, then descend into its eligible children.
/// Recursive calls return through the guest dispatcher.
pub(super) fn collect_seats(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0c_8a40 {
        push(c, m, c.ecx)?;
        c.eax = stack(c, m, 8)?;
        c.ecx = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        c.eax = logic(c, c.eax & 0xffff);
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = stack(c, m, 0x18)?;
        set_low_word(&mut c.ecx, word(m, c.esi)?);
        let limit = word(m, local(c, 0x1c))?;
        cmp16(c, c.ecx as u16, limit);
        c.eax *= 3;
        c.ebx = m.u32(header(c.edx, c.eax))?;
        c.eax = indexed(c.edx, c.eax, 4, 0);
        m.set_u32(local(c, 8), c.ebx)?;
        if c.ecx as i16 >= limit as i16 {
            return collected(c, m);
        }
        set_low(&mut c.ecx, m.u8(at(c.eax, 3))?);
        c.edx = shl(c, 1, c.ecx);
        push(c, m, c.ebp)?;
        push(c, m, c.edi)?;
        c.edi = stack(c, m, 0x1c)?;
        logic8(c, c.edx as u8 & 3);
        if c.edx & 3 != 0 {
            let flags = m.u8(at(c.ebx, 0x10a))? >> 2;
            set_low(&mut c.eax, flags);
            logic8(c, flags & 1);
            if flags & 1 == 0 && append_seats(c, m)? {
                return end_children(c, m);
            }
        }
        let value = word(m, local(c, 0x24))?;
        set_low_word(&mut c.edx, value);
        let count = word(m, c.esi)?;
        cmp16(c, count, c.edx as u16);
        if count as i16 >= c.edx as i16 {
            return end_children(c, m);
        }
        c.edx = m.u32(at(c.ebx, 0x10))?;
    } else {
        c.edx = m.u32(at(c.ebp, 0xc))?;
    }
    loop {
        cmp(c, c.edx, NONE);
        if c.edx == NONE {
            return end_children(c, m);
        }
        c.ecx = m.u32(OBJECTS)?;
        c.ecx = m.u32(at(c.ecx, 0x44))?;
        c.eax = logic(c, c.edx & 0xffff);
        c.eax *= 3;
        c.ebp = m.u32(header(c.ecx, c.eax))?;
        set_low(&mut c.ecx, m.u8(at(c.ebp, 0xaa))?);
        c.eax = shl(c, 1, c.ecx);
        logic8(c, c.eax as u8 & 3);
        if c.eax & 3 != 0 {
            c.ecx = m.u32(at(c.ebp, 4))?;
            c.ecx = shr(c, c.ecx, 26);
            logic8(c, c.ecx as u8 & 1);
            if c.ecx & 1 != 0 {
                c.eax = stack(c, m, 0x24)?;
                for v in [c.eax, c.esi, c.edi, c.edx] {
                    push(c, m, v)?
                }
                return m.call(c, 0x0c_8a40, 0x0c_8b62);
            }
        }
        c.edx = m.u32(at(c.ebp, 0xc))?;
    }
}

/// Each output record is (unit, seat index, definition). Read the caller's
/// counter between stores because the output can alias it.
fn append_seats(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.ecx = m.u32(c.ebx)?;
    c.edx = m.u32(TAGS)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.edx = m.u32(at(at(c.ecx, c.edx), 8))?;
    c.ecx = m.u32(at(c.edx, 0x1c8))?;
    c.eax = logic(c, 0);
    logic(c, c.ecx);
    if c.ecx as i32 <= 0 {
        return Ok(false);
    }
    c.ebx = logic(c, 0);
    loop {
        set_low_word(&mut c.ecx, word(m, c.esi)?);
        let limit = word(m, local(c, 0x24))?;
        cmp16(c, c.ecx as u16, limit);
        if c.ecx as i16 >= limit as i16 {
            return Ok(true);
        }
        c.ebp = stack(c, m, 0x18)?;
        c.ecx = sx(c.ecx).wrapping_mul(3);
        set_word(m, indexed(c.edi, c.ecx, 4, 4), c.eax as u16)?;
        c.ecx = (word(m, c.esi)? as i16 as u32).wrapping_mul(3);
        m.set_u32(indexed(c.edi, c.ecx, 4, 0), c.ebp)?;
        c.ecx = word(m, c.esi)? as i16 as u32;
        c.ebp = m.u32(at(c.edx, 0x1cc))?;
        c.ebp = add(c, c.ebp, c.ebx);
        c.ecx = c.ecx.wrapping_mul(3);
        m.set_u32(indexed(c.edi, c.ecx, 4, 8), c.ebp)?;
        let count = word(m, c.esi)?.wrapping_add(1);
        set_word(m, c.esi, count)?;
        // INC word preserves carry and defines overflow at 0x8000.
        let carry = c.eflags & 1;
        let known = c.eflags_defined & 1;
        cmp16(c, count.wrapping_sub(1), 0xffff);
        c.eflags = c.eflags & !0x11 | carry | u32::from(count & 15 == 0) * 0x10;
        c.eflags_defined = c.eflags_defined & !1 | known;
        c.ecx = m.u32(at(c.edx, 0x1c8))?;
        c.eax = inc(c, c.eax);
        c.ebx = add(c, c.ebx, 0xb0);
        cmp(c, c.eax, c.ecx);
        if c.eax as i32 >= c.ecx as i32 {
            break;
        }
    }
    c.ebx = stack(c, m, 0x10)?;
    Ok(false)
}
fn end_children(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    collected(c, m)
}
fn collected(c: &mut CpuAbi, m: &Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0x10)
}
