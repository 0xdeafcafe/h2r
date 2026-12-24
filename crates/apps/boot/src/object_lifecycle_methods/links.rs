//! Intrusive object lists, unit ownership and attachment callbacks.
use super::*;

pub(super) fn object_stop_having_parent(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xb9a50 {
        c.edx = m.u32(OBJECTS)?;
        c.edx = m.u32(c.edx.wrapping_add(0x44))?;
        c.ecx = index3(c, c.eax);
        c.ecx = from_offset(m, c.edx, c.ecx)?;
        let parent = m.u32(c.ecx.wrapping_add(0x14))?;
        cmp(c, parent, NONE);
        if parent == NONE {
            return m.ret(c, 0);
        }
        let kind = m.u8(c.ecx.wrapping_add(0xaa))?;
        low(&mut c.ecx, kind);
        c.edx = 1u32.wrapping_shl(kind.into());
        test_byte(c, c.edx as u8 & 3);
        if c.edx & 3 != 0 {
            return Ok(TransferAbi::jump(0xcc590));
        }
        push(c, m, c.ebx)?;
        c.ebx = c.eax;
        return m.call(c, 0xb9a90, 0xb9a8d);
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn object_set_garbage(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.esi)?;
    c.esi = c.eax;
    c.eax = m.u32(OBJECTS)?;
    c.edx = m.u32(c.eax.wrapping_add(0x44))?;
    c.eax = c.esi & 0xffff;
    c.ecx = index3(c, c.eax);
    let enable = m.u8(c.esp.wrapping_add(8))?;
    low(&mut c.eax, enable);
    push(c, m, c.edi)?;
    c.edi = header(c.edx, c.esi);
    c.ecx = m.u32(c.edi.wrapping_add(8))?;
    test_byte(c, enable);
    let flags = c.ecx.wrapping_add(4);
    c.eax = m.u32(flags)?;
    if enable != 0 {
        c.edx = c.eax >> 14;
        test_byte(c, c.edx as u8 & 1);
        if c.edx & 1 == 0 {
            c.eax >>= 15;
            test_byte(c, c.eax as u8 & 1);
            if c.eax & 1 == 0 {
                c.eax = m.u32(SCENE)?;
                c.edx = m.u32(c.eax.wrapping_add(8))?;
                m.set_u32(c.ecx.wrapping_add(0x1c), c.edx)?;
                m.set_u32(c.eax.wrapping_add(8), c.esi)?;
                let updated = m.u32(flags)? | 0x4000;
                m.set_u32(flags, updated)?;
                logic_flags(c, updated);
                update_count(c, m, c.eax, true)?;
            }
        }
        // Never shorten the existing lifetime.
        c.eax = m.u32(0x510c54)?;
        c.edx = m.u32(c.eax.wrapping_add(8))?;
        c.eax = add(c, arg(c, m, 16)?, c.edx);
        let deadline = c.ecx.wrapping_add(0x20);
        c.edx = m.u32(deadline)?;
        cmp(c, c.edx, c.eax);
        c.edi = pop(c, m)?;
        if c.edx as i32 > c.eax as i32 {
            c.eax = c.edx;
        }
        m.set_u32(deadline, c.eax)?;
    } else {
        c.eax >>= 14;
        test_byte(c, c.eax as u8 & 1);
        if c.eax & 1 != 0 {
            push(c, m, c.ebx)?;
            c.ebx = m.u32(SCENE)?;
            c.eax = c.ebx.wrapping_add(8);
            push(c, m, c.ebp)?;
            let mut handle = m.u32(c.eax)?;
            cmp(c, handle, c.esi);
            // Each node owns a single low-word slot, even for stale salts.
            let mut budget = 65536;
            while handle != c.esi {
                if budget == 0 {
                    return Err(invalid(handle));
                }
                budget -= 1;
                c.eax = index3(c, m.u32(c.eax)?);
                c.eax = from_offset(m, c.edx, c.eax)?;
                c.ebp = m.u32(c.eax.wrapping_add(0x1c))?;
                c.eax = c.eax.wrapping_add(0x1c);
                handle = c.ebp;
                cmp(c, handle, c.esi);
            }
            c.edx = m.u32(c.ecx.wrapping_add(0x1c))?;
            m.set_u32(c.eax, c.edx)?;
            m.set_u32(c.ecx.wrapping_add(0x1c), NONE)?;
            let updated = m.u32(flags)? & !0x4000;
            m.set_u32(flags, updated)?;
            logic_flags(c, updated);
            update_count(c, m, c.ebx, false)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
        }
        c.edi = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

fn update_count(c: &mut CpuAbi, m: &mut Guest, scene: u32, insert: bool) -> Result<(), GuestFault> {
    let active = m.u8(c.edi.wrapping_add(2))? & 1;
    test_byte(c, active);
    if active != 0 {
        let addr = scene.wrapping_add(4);
        let old = word(m, addr)?;
        let new = if insert {
            old.wrapping_add(1)
        } else {
            old.wrapping_sub(1)
        };
        set_word(m, addr, new)?;
        let overflow = old == if insert { 0x7fff } else { 0x8000 };
        c.eflags = c.eflags & !0x8d4
            | u32::from((new as u8).count_ones() % 2 == 0) << 2
            | u32::from((old ^ new) & 0x10)
            | u32::from(new == 0) << 6
            | u32::from(new & 0x8000 != 0) << 7
            | u32::from(overflow) << 11;
        c.eflags_defined |= 0x8d4;
    }
    Ok(())
}

pub(super) fn attachment_get_primary_scale(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xbe6d0 {
        push(c, m, c.ecx)?;
        load(c, 1, m.u32(0x45dbc0)?);
        push(c, m, c.esi)?;
        c.esi = m.u32(OBJECTS)?;
        c.esi = m.u32(c.esi.wrapping_add(0x44))?;
        c.eax = index3(c, c.edx);
        push(c, m, c.edi)?;
        c.edi = from_offset(m, c.esi, c.eax)?;
        c.eax = m.u32(c.edi)?;
        c.esi = m.u32(TAGS)?;
        c.eax = shl(c, c.eax & 0xffff, 4);
        c.esi = m.u32(c.eax.wrapping_add(c.esi).wrapping_add(8))?;
        c.eax = m.u32(c.esi.wrapping_add(0x98))?;
        c.ecx = c.ecx.wrapping_mul(3);
        c.eax = c.eax.wrapping_add(c.ecx.wrapping_mul(8));
        m.set_u32(c.esp.wrapping_add(8), scalar(c, 1))?;
        c.eax = m.u32(c.eax.wrapping_add(16))?;
        logic_flags(c, c.eax);
        if c.eax != 0 {
            c.ecx = c.esp.wrapping_add(8);
            push(c, m, c.ecx)?;
            push(c, m, c.eax)?;
            push(c, m, c.edx)?;
            return m.call(c, 0xbab40, 0xbe72b);
        }
    } else {
        load(c, 1, arg(c, m, 8)?);
    }
    c.edx = 0;
    logic_flags(c, 0);
    c.edx = u32::from(word(m, c.esi.wrapping_add(2))?) >> 9;
    test_byte(c, c.edx as u8 & 1);
    if c.edx & 1 != 0 {
        load(c, 0, m.u32(c.edi.wrapping_add(0xa0))?);
        c.edi = pop(c, m)?;
        sse(c, 0xbe748, SseOp::MulSs, 0, scalar(c, 1))?;
    } else {
        c.edi = pop(c, m)?;
        c.xmm[0] = c.xmm[1];
    }
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn object_is_or_contains_player(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xbeb30 {
        push(c, m, c.ecx)?;
        c.eax = arg(c, m, 8)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(OBJECTS)?;
        c.edx = m.u32(c.ebp.wrapping_add(0x44))?;
        c.ecx = c.eax & 0xffff;
        logic_flags(c, c.ecx);
        push(c, m, c.edi)?;
        c.ecx *= 3;
        c.edi = from_offset(m, c.edx, c.ecx)?;
        push(c, m, 3)?;
        m.set_u32(c.esp.wrapping_add(16), c.edi)?;
        return m.call(c, 0xbadc0, 0xbeb5b);
    }
    if pc == 0xbeb5b {
        c.ecx = NONE;
        logic_flags(c, c.eax);
        if c.eax != 0 {
            c.ecx = m.u32(c.eax.wrapping_add(0x13c))?;
        }
        let player = u8::from(c.ecx != NONE);
        low(&mut c.ebx, player);
        test_byte(c, player);
        m.set_u8(c.esp.wrapping_add(20), player)?;
        if player != 0 {
            return finish_player(c, m, false, true);
        }
        c.ecx = m.u32(c.edi.wrapping_add(16))?;
        cmp(c, c.ecx, NONE);
        push(c, m, c.esi)?;
    } else {
        test_byte(c, c.eax as u8);
        if c.eax as u8 != 0 {
            return finish_player(c, m, true, true);
        }
        c.ecx = m.u32(c.esi.wrapping_add(12))?;
        cmp(c, c.ecx, NONE);
        c.ebp = m.u32(OBJECTS)?;
    }
    if c.ecx != NONE {
        c.edx = m.u32(c.ebp.wrapping_add(0x44))?;
        c.eax = index3(c, c.ecx);
        c.esi = from_offset(m, c.edx, c.eax)?;
        push(c, m, c.ecx)?;
        return m.call(c, 0xbeb30, 0xbeb9a);
    }
    c.edx = m.u32(c.edi.wrapping_add(0x14))?;
    cmp(c, c.edx, NONE);
    if c.edx != NONE {
        c.edi = m.u32(c.ebp.wrapping_add(0x44))?;
        let mut budget = 65536;
        while c.edx != NONE {
            if budget == 0 {
                return Err(invalid(c.edx));
            }
            budget -= 1;
            if parent_is_player(c, m)? {
                return finish_player(c, m, true, true);
            }
            c.edx = m.u32(c.ebx.wrapping_add(0x14))?;
            cmp(c, c.edx, NONE);
        }
        c.edi = arg(c, m, 16)?;
        low(&mut c.ebx, m.u8(c.esp.wrapping_add(24))?);
    }
    low(&mut c.ecx, m.u8(c.edi.wrapping_add(0xaa))?);
    c.eax = 1u32.wrapping_shl(c.ecx);
    test_byte(c, c.eax as u8 & 0x1c);
    if c.eax & 0x1c != 0 {
        let flags = m.u8(c.edi.wrapping_add(0x12c))? >> 3;
        low(&mut c.ecx, flags);
        test_byte(c, flags & 1);
        if flags & 1 != 0 {
            return finish_player(c, m, true, true);
        }
    }
    finish_player(c, m, true, false)
}

fn parent_is_player(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.eax = c.edx & 0xffff;
    logic_flags(c, c.eax);
    c.ecx = c.eax * 3;
    c.ebx = from_offset(m, c.edi, c.ecx)?;
    c.esi = 0;
    cmp(c, c.edx, NONE);
    let limit = m.u32(c.ebp.wrapping_add(0x38))?;
    cmp(c, c.eax, limit);
    if (c.eax as i32) < limit as i32 {
        c.ecx = m.u32(c.ebp.wrapping_add(0x24))?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.eax = word(m, c.ecx.wrapping_add(c.edi))?.into();
        c.ecx = c.ecx.wrapping_add(c.edi);
        if c.eax != 0 {
            c.eax = c.eax as i16 as u32;
            c.edx = ((c.edx as i32) >> 16) as u32;
            if c.eax == c.edx {
                c.esi = c.ecx;
            }
        }
    }
    logic_flags(c, c.esi);
    if c.esi == 0 {
        return Ok(false);
    }
    low(&mut c.ecx, m.u8(c.esi.wrapping_add(3))?);
    c.edx = 1u32.wrapping_shl(c.ecx);
    test_byte(c, c.edx as u8 & 3);
    if c.edx & 3 == 0 {
        return Ok(false);
    }
    c.esi = m.u32(c.esi.wrapping_add(8))?;
    logic_flags(c, c.esi);
    if c.esi == 0 {
        return Ok(false);
    }
    let player = m.u32(c.esi.wrapping_add(0x13c))?;
    cmp(c, player, NONE);
    Ok(player != NONE)
}

fn finish_player(c: &mut CpuAbi, m: &Guest, saved_esi: bool, found: bool) -> Step {
    if saved_esi {
        c.esi = pop(c, m)?;
    }
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low(&mut c.eax, if found { 1 } else { c.ebx as u8 });
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn attachments_delete(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xbeee2 {
        c.esi = m.u32(c.edi)?;
        push(c, m, 0)?;
        push(c, m, 1)?;
        return m.call(c, 0x17bbd0, 0xbeeed);
    }
    if pc == 0xbee60 {
        push(c, m, c.ecx)?;
        pool(c, m)?;
        c.eax = index3(c, c.ebx);
        push(c, m, c.ebp)?;
        c.ebp = from_offset(m, c.edx, c.eax)?;
        c.eax = signed_word(m, c.ebp.wrapping_add(0x11c))?;
        c.ecx = signed_word(m, c.ebp.wrapping_add(0x11e))?;
        c.eax >>= 3;
        c.ecx = c.ecx.wrapping_add(c.ebp);
        logic_flags(c, c.eax);
        if c.eax == 0 {
            return finish_delete(c, m);
        }
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = c.ecx.wrapping_add(4);
        m.set_u32(c.esp.wrapping_add(12), c.eax)?;
    }
    let mut visit = pc == 0xbee60;
    // The block length is a signed short. A malformed length or an aliased
    // loop counter must not strand the host inside a callback.
    for _ in 0..=4096 {
        if visit {
            let kind = m.u8(c.edi.wrapping_sub(4))?;
            low(&mut c.ecx, kind);
            cmp8(c, kind, 255);
            if kind != 255 {
                c.eax = m.u32(c.edi)?;
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    c.ecx = kind as i8 as u32;
                    cmp(c, c.ecx, 3);
                    // The four dispatch destinations at 0xbef1c are covered
                    // by this entry's fingerprint along with the body.
                    match kind {
                        0 => {
                            push(c, m, 1)?;
                            push(c, m, c.eax)?;
                            return m.call(c, 0xc3260, 0xbeec6);
                        }
                        1 => {
                            c.edx = m.u32(0x4ed28c)?;
                            return m.call(c, 0x16ba40, 0xbeed3);
                        }
                        2 => return m.call(c, 0x177610, 0xbeeda),
                        3 => {
                            push(c, m, c.ebx)?;
                            return m.call(c, 0xbd090, 0xbeee2);
                        }
                        _ => {}
                    }
                }
            }
        }
        c.eax = arg(c, m, 12)?;
        m.set_u8(c.edi.wrapping_sub(4), 255)?;
        m.set_u32(c.edi, NONE)?;
        c.edi = add(c, c.edi, 8);
        c.eax = dec(c, c.eax);
        m.set_u32(c.esp.wrapping_add(12), c.eax)?;
        if c.eax == 0 {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            return finish_delete(c, m);
        }
        visit = true;
    }
    Err(invalid(c.edi))
}

fn finish_delete(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(c.ebp.wrapping_add(4))? & !0x10;
    logic_flags(c, c.ecx);
    c.eax = c.ecx;
    m.set_u32(c.ebp.wrapping_add(4), c.ecx)?;
    c.eax &= !0x20;
    logic_flags(c, c.eax);
    m.set_u32(c.ebp.wrapping_add(4), c.eax)?;
    c.ebp = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}
