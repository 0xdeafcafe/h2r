//! Application of replicated weapon events to units and their inventory.
use super::*;

fn first_entity(c: &mut CpuAbi, m: &Guest) -> Fault {
    c.eax = stack(c, m, 8)?;
    c.ecx = m.u32(c.eax)?;
    Ok(())
}

fn alive(c: &mut CpuAbi, m: &Guest, unit: u32) -> Result<bool, GuestFault> {
    set_low(&mut c.ecx, m.u8(at(unit, 0x10a))? >> 2);
    logic8(c, c.ecx as u8 & 1);
    Ok(c.ecx & 1 == 0)
}

pub(super) fn reload(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_2e90 => {
            first_entity(c, m)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            clear_low(c, |c| &mut c.ebx);
            return m.call(c, 0x0a_58d0, 0x0a_2e9f);
        }
        0x0a_2e9f => {
            c.esi = c.eax;
            cmp(c, c.esi, NONE);
            if c.esi != NONE {
                c.edx = m.u32(OBJECTS)?;
                c.eax &= 0xffff;
                c.ecx = c.eax * 3;
                c.eax = at(m.u32(at(c.edx, 0x44))?, c.ecx * 4);
                set_low(&mut c.ecx, m.u8(at(c.eax, 3))?);
                c.edx = 1u32.wrapping_shl(c.ecx);
                logic8(c, c.edx as u8 & 3);
                if c.edx & 3 != 0 {
                    c.eax = m.u32(at(c.eax, 8))?;
                    if alive(c, m, c.eax)? {
                        push(c, m, c.esi)?;
                        c.ecx = logic(c, 0);
                        return m.call(c, 0x0e_68c0, 0x0a_2ee2);
                    }
                }
            }
        }
        0x0a_2ee2 => {
            push(c, m, c.esi)?;
            c.ecx = 10;
            return m.call(c, 0x0e_68c0, 0x0a_2eed);
        }
        0x0a_2eed => {
            push(c, m, c.esi)?;
            return m.call(c, 0x0a_8dd0, 0x0a_2ef3);
        }
        _ => {}
    }
    c.esi = pop(c, m)?;
    set_low(&mut c.eax, if pc == 0x0a_2ef3 { 1 } else { c.ebx as u8 });
    c.ebx = pop(c, m)?;
    m.ret(c, 16)
}

/// Drop and put-away use the same hand, slot and tag checks. Both report
/// false, including when the action was accepted.
fn inventory_unit(
    c: &mut CpuAbi,
    m: &Guest,
    headers: u32,
    handle: u32,
    drop: bool,
) -> Result<bool, GuestFault> {
    c.ecx = handle & 0xffff;
    c.edx = at(headers, c.ecx * 12);
    set_low(&mut c.ecx, m.u8(at(c.edx, 3))?);
    let kind = 1u32.wrapping_shl(c.ecx);
    if drop {
        c.eax = kind
    } else {
        c.ebx = kind
    }
    if kind & 3 == 0 {
        return Ok(false);
    }
    c.edx = m.u32(at(c.edx, 8))?;
    alive(c, m, c.edx)
}

pub(super) fn drop_weapon(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0a_30b0 {
        first_entity(c, m)?;
        push(c, m, c.ebp)?;
        return m.call(c, 0x0a_58d0, 0x0a_30bc);
    }
    if pc == 0x0a_30bc {
        c.ebp = c.eax;
        if c.ebp != NONE {
            c.ecx = m.u32(OBJECTS)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c.ecx, 0x44))?;
            if inventory_unit(c, m, c.edi, c.ebp, true)? {
                push(c, m, c.ebx)?;
                c.ebx = stack(c, m, 0x1c)?;
                let hand = word(m, c.ebx)?;
                set_low_word(&mut c.ecx, hand);
                c.eax = hand as i16 as u32;
                let slot = m.u8(at(at(c.eax, c.edx), 0x212))? as i8 as u16;
                set_low_word(&mut c.eax, slot);
                push(c, m, c.esi)?;
                set_low_word(&mut c.esi, word(m, at(c.ebx, 2))?);
                if c.esi as u16 == slot {
                    c.eax = slot as i16 as u32;
                    c.edx = m.u32(at(at(c.edx, c.eax.wrapping_mul(4)), 0x218))?;
                    if c.edx != NONE {
                        c.edx = (c.edx & 0xffff) * 3;
                        c.eax = m.u32(at(c.edi, c.edx * 4 + 8))?;
                        c.edx = m.u32(at(c.ebx, 4))?;
                        if c.edx == m.u32(c.eax)? {
                            push(c, m, c.ebp)?;
                            c.ecx = add(c, if hand == 0 { 0 } else { 10 }, 9);
                            return m.call(c, 0x0e_68c0, 0x0a_3151);
                        }
                    }
                }
                c.esi = pop(c, m)?;
                c.ebx = pop(c, m)?;
            }
            c.edi = pop(c, m)?;
        }
    } else {
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        c.edi = pop(c, m)?;
    }
    clear_low(c, |c| &mut c.eax);
    c.ebp = pop(c, m)?;
    m.ret(c, 16)
}

pub(super) fn put_away(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0a_31c0 {
        first_entity(c, m)?;
        return m.call(c, 0x0a_58d0, 0x0a_31cb);
    }
    if pc == 0x0a_31cb {
        if c.eax == NONE {
            clear_low(c, |c| &mut c.eax);
            return m.ret(c, 16);
        }
        c.ecx = m.u32(OBJECTS)?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.ecx, 0x44))?;
        if inventory_unit(c, m, c.esi, c.eax, false)? {
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            c.edi = stack(c, m, 32)?;
            set_low_word(&mut c.ebp, word(m, c.edi)?);
            set_low_word(&mut c.ecx, word(m, at(c.edi, 2))?);
            c.ebx = c.ebp as i16 as u32;
            let slot = m.u8(at(at(c.ebx, c.edx), 0x212))? as i8 as u16;
            set_low_word(&mut c.ebx, slot);
            if c.ecx as u16 == slot {
                c.ecx = slot as i16 as u32;
                c.ecx = m.u32(at(at(c.edx, c.ecx.wrapping_mul(4)), 0x218))?;
                if c.ecx != NONE {
                    c.ecx &= 0xffff;
                    c.edx = c.ecx * 3;
                    c.ecx = m.u32(at(c.esi, c.edx * 4 + 8))?;
                    c.edx = m.u32(at(c.edi, 4))?;
                    cmp(c, c.edx, m.u32(c.ecx)?);
                    if c.eflags & 0x40 != 0 {
                        push(c, m, 0)?;
                        push(c, m, c.ebp)?;
                        c.ebx = c.eax;
                        return m.call(c, 0x0c_d4e0, 0x0a_3259);
                    }
                }
            }
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
        }
    } else {
        c.edi = pop(c, m)?;
        c.ebp = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    clear_low(c, |c| &mut c.eax);
    c.ebx = pop(c, m)?;
    m.ret(c, 16)
}

fn pickup_pair(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    m.set_u32(local(c, 0x3c), c.eax)?;
    if c.ebx == NONE || c.eax == NONE {
        return Ok(false);
    }
    c.ebp = m.u32(OBJECTS)?;
    c.edi = m.u32(at(c.ebp, 0x44))?;
    c.eax = (c.ebx & 0xffff) * 12;
    set_low(&mut c.ecx, m.u8(at(c.edi, c.eax + 3))?);
    c.edx = 1u32.wrapping_shl(c.ecx);
    if c.edx & 3 == 0 {
        return Ok(false);
    }
    c.ecx = stack(c, m, 0x3c)? & 0xffff;
    c.esi = c.ecx * 12;
    set_low(&mut c.ecx, m.u8(at(c.edi, c.esi + 3))?);
    c.edx = 1u32.wrapping_shl(c.ecx);
    if c.edx & 4 == 0 {
        return Ok(false);
    }
    c.ecx = c.edi;
    c.eax = m.u32(at(c.ecx, c.eax + 8))?;
    c.esi = m.u32(at(c.ecx, c.esi + 8))?;
    if !alive(c, m, c.eax)? || m.u32(at(c.esi, 0x14c))? == c.ebx || m.u8(at(c.esi, 0x12c))? & 1 != 0
    {
        return Ok(false);
    }
    c.esi = stack(c, m, 0x44)?;
    c.edx = m.u32(at(c.eax, 0x210))?;
    let expected = m.u32(c.esi)?;
    cmp(c, c.edx, expected);
    Ok(c.edx == expected)
}

pub(super) fn pickup(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut accepted = false;
    match pc {
        0x0a_3420 => {
            reserve(c, 0x24);
            for v in [c.ebx, c.ebp, c.esi] {
                push(c, m, v)?
            }
            c.esi = stack(c, m, 0x38)?;
            c.ecx = m.u32(c.esi)?;
            push(c, m, c.edi)?;
            m.set_u8(local(c, 0x13), 0)?;
            return m.call(c, 0x0a_58d0, 0x0a_3437);
        }
        0x0a_3437 => {
            c.ecx = m.u32(at(c.esi, 4))?;
            c.ebx = c.eax;
            return m.call(c, 0x0a_58d0, 0x0a_3441);
        }
        0x0a_3441 => {
            if pickup_pair(c, m)? {
                c.edi = stack(c, m, 0x3c)?;
                c.eax = local(c, 0x3c);
                for v in [c.eax, c.edi, c.ebx] {
                    push(c, m, v)?
                }
                return m.call(c, 0x0c_d7b0, 0x0a_34fc);
            }
        }
        0x0a_34fc => {
            if test_al(c) {
                c.eax = m.u32(at(c.esi, 4))?.wrapping_sub(3);
                if let Some(&offset) = [0, 2, 1, 3].get(c.eax as usize) {
                    let selected = m.u8(local(c, 0x3c + offset))?;
                    set_low(&mut c.eax, selected);
                    if test_al(c) {
                        set_low_word(&mut c.edx, word(m, at(c.esi, 4))?);
                        c.ecx = logic(c, 0);
                        for field in (0x14..0x30).step_by(4) {
                            m.set_u32(local(c, field), 0)?;
                        }
                        m.set_u32(local(c, 0x18), c.edi)?;
                        c.edi = local(c, 0x14);
                        c.eax = c.ebx;
                        m.set_u32(local(c, 0x30), 0)?;
                        m.set_u32(local(c, 0x14), 0x14)?;
                        set_word(m, local(c, 0x1c), c.edx as u16)?;
                        return m.call(c, 0x0e_6900, 0x0a_356e);
                    }
                }
            }
        }
        _ => accepted = test_al(c),
    }
    let result = if accepted { 1 } else { m.u8(local(c, 0x13))? };
    set_low(&mut c.eax, result);
    restore(c, m)?;
    release(c, 0x24);
    m.ret(c, 16)
}

fn effect_tag(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.edx = m.u32(OBJECTS)?;
    c.ecx = (c.eax & 0xffff) * 3;
    c.eax = m.u32(at(c.edx, 0x44))?;
    c.ecx = m.u32(at(c.eax, c.ecx * 4 + 8))?;
    c.edx = m.u32(c.ecx)?;
    c.eax = m.u32(TAGS)?;
    c.edx = (c.edx & 0xffff) << 4;
    c.ecx = m.u32(at(c.eax, c.edx + 8))?;
    if word(m, at(c.ecx, 0x290))? != 1 {
        return Ok(false);
    }
    c.edx = m.u32(0x4e_034c)?;
    c.ecx = (m.u32(at(c.edx, 0x16c))? & 0xffff) << 4;
    c.edx = m.u32(at(c.eax, c.ecx + 8))?;
    c.eax = m.u32(at(c.edx, 12))?;
    c.ecx = m.u32(at(c.eax, 0x534))?;
    Ok(true)
}

pub(super) fn effect(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0a_36a0 {
        first_entity(c, m)?;
        reserve(c, 0xf8);
        push(c, m, c.ebx)?;
        return m.call(c, 0x0a_58d0, 0x0a_36b2);
    }
    if pc == 0x0a_36b2 {
        c.ebx = NONE;
        if c.eax != NONE && effect_tag(c, m)? {
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = stack(c, m, 0x114)?;
            c.eax = m.u32(c.edi)?;
            c.edx = 0;
            if c.eax <= 1 {
                c.esi = m.u32(at(c.ecx, 0xe0 + c.eax * 16))?;
                if c.esi != NONE {
                    return spawn_effect(c, m);
                }
            } else {
                c.eax -= 1;
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
        }
    } else {
        c.ebp = pop(c, m)?;
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
    }
    clear_low(c, |c| &mut c.eax);
    c.ebx = pop(c, m)?;
    release(c, 0xf8);
    m.ret(c, 16)
}

/// Five location records share the event origin. Their directions are
/// forward, up, forward, reversed forward and forward.
fn spawn_effect(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(0x46_87b0)?;
    c.eax = at(c.edi, 4);
    push(c, m, c.ebp)?;
    for (offset, source) in [
        (0x10, c.ecx),
        (0x8c, c.eax),
        (0x70, c.eax),
        (0x54, c.eax),
        (0x38, c.eax),
    ] {
        c.edi = source;
        c.ebp = m.u32(c.edi)?;
        m.set_u32(local(c, offset), c.ebp)?;
        c.ebp = m.u32(at(c.edi, 4))?;
        c.edi = m.u32(at(c.edi, 8))?;
        m.set_u32(local(c, offset + 8), c.edi)?;
        if offset != 0x38 {
            m.set_u32(local(c, offset + 4), c.ebp)?;
        }
    }
    for offset in [0x1c, 0x28, 0x44, 0x60] {
        c.edi = m.u32(c.eax)?;
        m.set_u32(local(c, offset), c.edi)?;
        c.edi = m.u32(at(c.eax, 4))?;
        c.eax = m.u32(at(c.eax, 8))?;
        m.set_u32(local(c, offset + 8), c.eax)?;
        if offset == 0x28 {
            c.eax = m.u32(0x46_87bc)?
        } else if offset != 0x60 {
            c.eax = c.ecx
        }
        if offset != 0x60 {
            m.set_u32(local(c, offset + 4), c.edi)?;
        }
    }
    c.eax = m.u32(c.ecx)?;
    c.xmm[0] = [0; 16];
    c.xmm[1] = c.xmm[0];
    sse(c, 0x0a_381e, SseOp::SubSs, 1, stack(c, m, 0x10)?)?;
    store(c, m, local(c, 0x7c), 1)?;
    m.set_u32(local(c, 0x98), c.eax)?;
    c.eax = m.u32(at(c.ecx, 4))?;
    c.ecx = m.u32(at(c.ecx, 8))?;
    c.xmm[1] = c.xmm[0];
    sse(c, 0x0a_383a, SseOp::SubSs, 1, stack(c, m, 0x14)?)?;
    sse(c, 0x0a_3840, SseOp::SubSs, 0, stack(c, m, 0x18)?)?;
    m.set_u32(local(c, 0x3c), c.ebp)?;
    m.set_u32(local(c, 0x64), c.edi)?;
    store(c, m, local(c, 0x80), 1)?;
    store(c, m, local(c, 0x84), 0)?;
    m.set_u32(local(c, 0x9c), c.eax)?;
    m.set_u32(local(c, 0xa0), c.ecx)?;
    m.set_u32(local(c, 0x34), 0x0700_054c)?;
    load(c, m, 0, 0x45_dbc0)?;
    c.eax = logic(c, 0);
    c.edi = local(c, 0xa8);
    dwords(c, m, 24, false)?;
    c.eax = 0xff80_8080;
    for offset in [0xfc, 0x100] {
        m.set_u32(local(c, offset), c.eax)?;
    }
    m.set_u32(local(c, 0xdc), c.edx)?;
    m.set_u32(local(c, 0xe0), c.edx)?;
    set_word(m, local(c, 0xe4), c.edx as u16)?;
    m.set_u32(local(c, 0xd8), c.edx)?;
    m.set_u32(local(c, 0x104), c.edx)?;
    c.eax = local(c, 0xa8);
    c.edx = local(c, 0x1c);
    push(c, m, c.eax)?;
    for (offset, id) in [
        (0x54, 0x0700_00c0),
        (0x70, 0x0200_00ca),
        (0x8c, 0x0800_0550),
        (0xa8, 0x0400_054f),
    ] {
        m.set_u32(local(c, offset), id)?;
    }
    set_word(m, local(c, 0xc4), c.ebx as u16)?;
    m.set_u32(local(c, 0xb4), c.ebx)?;
    store(c, m, local(c, 0xec), 0)?;
    store(c, m, local(c, 0xf0), 0)?;
    m.set_u32(local(c, 0xbc), c.ebx)?;
    m.set_u32(local(c, 0xb8), c.ebx)?;
    set_word(m, local(c, 0xc0), c.ebx as u16)?;
    m.set_u32(local(c, 0xb0), c.esi)?;
    m.set_u32(local(c, 0xcc), 5)?;
    m.set_u32(local(c, 0xc8), c.edx)?;
    m.set_u32(local(c, 0xac), 4)?;
    m.call(c, 0x17_5fa0, 0x0a_3957)
}

/// Resolve the event source, which can be a weapon itself or a unit
/// carrying it. Save the handle and both object and tag for subsequent calls.
fn firing_weapon(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    push(c, m, c.ebx)?;
    c.ecx = c.edi & 0xffff;
    push(c, m, c.ebp)?;
    c.ebp = stack(c, m, 0x50)?;
    c.eax = c.ecx * 3;
    c.ecx = m.u8(at(c.edx, c.eax * 4 + 3))?.into();
    push(c, m, c.esi)?;
    c.esi = at(c.edx, c.eax * 4);
    c.ebx = NONE;
    if c.ecx == 2 {
        m.set_u32(local(c, 0x54), c.edi)?;
    } else {
        c.eax = 1u32.wrapping_shl(c.ecx);
        if c.eax & 3 == 0 {
            return Ok(false);
        }
        c.eax = m.u32(c.ebp)?;
        if c.eax >= 4 {
            return Ok(false);
        }
        c.esi = m.u32(at(c.esi, 8))?;
        if !alive(c, m, c.esi)? {
            return Ok(false);
        }
        c.eax = m.u32(at(c.esi, 0x218 + c.eax * 4))?;
        c.esi = m.u32(at(c.esi, 0x24c))?;
        m.set_u32(local(c, 0x54), c.eax)?;
        c.ebx = if c.esi == NONE { c.edi } else { c.esi };
        c.edi = stack(c, m, 0x54)?;
    }
    if c.edi == NONE {
        return Ok(false);
    }
    c.esi = m.u32(TAGS)?;
    c.eax = c.edi & 0xffff;
    c.ecx = c.eax * 3;
    c.eax = m.u32(at(c.edx, c.ecx * 4 + 8))?;
    m.set_u32(local(c, 0x1c), c.eax)?;
    c.eax = m.u32(c.eax)?;
    c.ecx = m.u32(at(c.esi, ((c.eax & 0xffff) << 4) + 8))?;
    let tag = m.u32(at(c.ebp, 4))?;
    m.set_u32(local(c, 0x18), c.ecx)?;
    if tag != c.eax {
        return Ok(false);
    }
    c.eax = m.u32(at(c.ebp, 8))?;
    if (c.eax as i32) < 0 || c.eax as i32 >= m.u32(at(c.ecx, 0x2d0))? as i32 {
        return Ok(false);
    }
    c.esi = NONE;
    Ok(true)
}

fn reconstruct_aim(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.xmm[0] = [0; 16];
    c.eax = logic(c, c.ebx & 0xffff) * 3;
    c.ecx = m.u32(at(c.edx, c.eax * 4 + 8))?;
    for offset in [0x20, 0x24, 0x28] {
        m.set_u32(local(c, offset), c.esi)?;
    }
    c.esi = at(c.ebp, 0x28);
    c.edi = local(c, 0x20);
    m.set_u32(local(c, 0x14), c.ecx)?;
    store(c, m, local(c, 0x3c), 0)?;
    store(c, m, local(c, 0x40), 0)?;
    set_word(m, local(c, 0x38), 0)?;
    m.call(c, 0x08_2b30, 0x0a_2ce7)
}

fn aim_target(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    load(c, m, 1, local(c, 0x3c))?;
    c.xmm[0] = [0; 16];
    let mut positive = above(c, 0x0a_2cf0, 1, 0)?;
    if !positive {
        load(c, m, 1, local(c, 0x40))?;
        positive = above(c, 0x0a_2cfb, 1, 0)?;
    }
    if positive && stack(c, m, 0x20)? != NONE {
        c.edi = add(c, stack(c, m, 0x14)?, 0x1c8);
        c.esi = local(c, 0x20);
        dwords(c, m, 9, true)?;
    }
    c.edx = m.u32(at(c.ebp, 8))?;
    c.eax = stack(c, m, 0x18)?;
    c.edx = c.edx.wrapping_mul(0xec);
    c.ecx = m.u32(at(c.eax, 0x2d4))?;
    c.edx = m.u32(at(c.edx, c.ecx))? >> 13;
    if c.edx & 1 == 0 {
        return Ok(false);
    }
    set_low(&mut c.eax, m.u8(at(c.ebp, 0x38))?);
    Ok(test_al(c))
}

fn fire_with_node(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_low(&mut c.eax, m.u8(at(c.ebp, 12))?);
    if test_al(c) {
        c.edx = stack(c, m, 0x4c)?;
        c.ecx = m.u32(at(c.edx, 4))?;
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            return m.call(c, 0x0a_58d0, 0x0a_2d7e);
        }
    }
    orient(c, m)
}

fn orient(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = at(c.ebp, 0x1c);
    c.ecx = c.ebx;
    m.call(c, 0x0d_0930, 0x0a_2dd2)
}

fn fire_barrel(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = logic(c, 0);
    c.edx = word(m, at(c.ebp, 8))?.into();
    push(c, m, c.edx)?;
    push(c, m, c.edi)?;
    m.call(c, 0x10_2fb0, 0x0a_2de6)
}

pub(super) fn apply_fire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0a_2ba0 => {
            reserve(c, 0x34);
            c.eax = stack(c, m, 0x3c)?;
            c.ecx = m.u32(c.eax)?;
            push(c, m, c.edi)?;
            m.set_u8(local(c, 7), 0)?;
            return m.call(c, 0x0a_58d0, 0x0a_2bb4);
        }
        0x0a_2bb4 => {
            c.edi = c.eax;
            if c.edi == NONE {
                return finish_fire(c, m);
            }
            if firing_weapon(c, m)? {
                if c.ebx != NONE {
                    return reconstruct_aim(c, m);
                }
                return fire_barrel(c, m);
            }
        }
        0x0a_2ce7 => {
            if aim_target(c, m)? {
                c.ecx = m.u32(at(c.ebp, 0x3c))?;
                return m.call(c, 0x0a_58d0, 0x0a_2d49);
            }
            return fire_with_node(c, m);
        }
        0x0a_2d49 => {
            if c.eax != NONE {
                c.ecx = m.u32(at(c.ebp, 0x40))?;
                if c.ecx != NONE {
                    c.esi = stack(c, m, 0x1c)?;
                    m.set_u8(at(c.esi, 0x177), c.ecx as u8)?;
                    m.set_u32(at(c.esi, 0x194), c.eax)?;
                }
            }
            return fire_with_node(c, m);
        }
        0x0a_2d7e => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return orient(c, m);
            }
            c.ecx = local(c, 0x4c);
            push(c, m, c.ecx)?;
            m.set_u32(local(c, 0x50), 0)?;
            return m.call(c, 0x0b_8c00, 0x0a_2d95);
        }
        0x0a_2d95 => {
            c.edi = c.eax;
            let node = word(m, at(c.ebp, 14))?;
            set_low_word(&mut c.eax, node);
            logic(c, node as i16 as u32);
            if (node as i16) >= 0 {
                c.ecx = node.into();
                let count = stack(c, m, 0x4c)?;
                cmp(c, c.ecx, count);
                if (c.ecx as i32) < count as i32 {
                    c.esi = stack(c, m, 0x14)?;
                    c.ecx = add(c, c.ecx * 0x34, c.edi);
                    c.edx = at(c.esi, 0x1d4);
                    c.eax = at(c.ebp, 16);
                    push(c, m, c.ecx)?;
                    return m.call(c, 0x14_2570, 0x0a_2dc1);
                }
            }
            return orient(c, m);
        }
        0x0a_2dc1 => {
            let flags = at(c.esi, 0x1e0);
            let value = m.u8(flags)? | 2;
            logic8(c, value);
            m.set_u8(flags, value)?;
            return orient(c, m);
        }
        0x0a_2dd2 => {
            c.edi = stack(c, m, 0x54)?;
            c.esi = NONE;
            return fire_barrel(c, m);
        }
        0x0a_2de6 => {
            c.eax = logic(c, 0);
            c.eax = word(m, at(c.ebp, 8))?.into();
            push(c, m, c.eax)?;
            c.eax = c.edi;
            return m.call(c, 0x10_3e60, 0x0a_2df4);
        }
        0x0a_2df4 => {
            push(c, m, c.edi)?;
            return m.call(c, 0x0f_d980, 0x0a_2dfa);
        }
        _ => {
            if c.ebx != c.esi {
                set_low(&mut c.eax, m.u8(at(c.ebp, 12))?);
                if c.eax as u8 != 0 {
                    c.edx = m.u32(OBJECTS)?;
                    c.eax = m.u32(at(c.edx, 0x44))?;
                    c.ebx &= 0xffff;
                    c.ecx = c.ebx * 3;
                    c.eax = at(m.u32(at(c.eax, c.ecx * 4 + 8))?, 0x1c8);
                    let flags = at(c.eax, 0x18);
                    m.set_u8(flags, m.u8(flags)? & !2)?;
                }
            }
            m.set_u8(local(c, 0x13), 1)?;
        }
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    finish_fire(c, m)
}

fn finish_fire(c: &mut CpuAbi, m: &Guest) -> Step {
    let success = m.u8(local(c, 7))?;
    set_low(&mut c.eax, success);
    c.edi = pop(c, m)?;
    release(c, 0x34);
    m.ret(c, 16)
}
