use super::*;

/// Match a weapon notification to one of the two active hands, then
/// notify both the owner and any linked unit with the selected action.
pub(super) fn weapon_state(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0c_9d00 {
        c.eax = stack(c, m, 0xc)?;
        logic(c, c.eax);
        push(c, m, c.ebp)?;
        c.ebp = stack(c, m, 0xc)?;
        if c.eax == 0 {
            c.ebp = pop(c, m)?;
            return m.ret(c, 12);
        }
        c.eax = stack(c, m, 8)?;
        push(c, m, c.esi)?;
        c.eax = logic(c, c.eax & 0xffff);
        c.esi = c.eax * 3;
        push(c, m, c.edi)?;
        c.edi = m.u32(OBJECTS)?;
        c.eax = m.u32(at(c.edi, 0x44))?;
        c.esi = shl(c, c.esi, 2);
        c.ecx = m.u32(at(at(c.eax, c.esi), 8))?;
        let first = m.u8(at(c.ecx, 0x212))? as i8 as u16;
        set_low_word(&mut c.edx, first);
        c.eax = logic(c, NONE);
        cmp16(c, first, 0xffff);
        if first != 0xffff {
            c.edx = sx(c.edx);
            c.eax = m.u32(indexed(c.ecx, c.edx, 4, 0x218))?;
        }
        let primary = c.ebp == c.eax;
        cmp(c, c.ebp, c.eax);
        c.eax = m.u32(at(c.edi, 0x44))?;
        c.eax = m.u32(at(at(c.eax, c.esi), 8))?;
        let second = m.u8(at(c.eax, 0x213))? as i8 as u16;
        set_low_word(&mut c.ecx, second);
        push(c, m, c.ebx)?;
        set_low(&mut c.ebx, u8::from(primary));
        c.edx = logic(c, NONE);
        cmp16(c, second, 0xffff);
        if second != 0xffff {
            c.ecx = sx(c.ecx);
            c.edx = m.u32(indexed(c.eax, c.ecx, 4, 0x218))?;
        }
        cmp(c, c.ebp, c.edx);
        set_low(&mut c.eax, u8::from(c.ebp == c.edx));
        logic8(c, c.ebx as u8);
        c.ebx = pop(c, m)?;
        if primary || test_al(c) {
            c.eax = stack(c, m, 0x18)?;
            c.eax = dec(c, c.eax);
            cmp(c, c.eax, 7);
            if c.eax <= 7 {
                let table = if primary { 0x0c_9e2c } else { 0x0c_9e4c };
                let target = m.u32(indexed(table, c.eax, 4, 0))?;
                c.edi = match target {
                    0x0c_9d91 => 4,
                    0x0c_9d98 => 5,
                    0x0c_9d9f => 2,
                    0x0c_9da6 => 3,
                    0x0c_9dad => 6,
                    0x0c_9db4 => 7,
                    0x0c_9dd0 => 14,
                    0x0c_9dd7 => 15,
                    0x0c_9dde => 12,
                    0x0c_9de5 => 13,
                    0x0c_9dec => 16,
                    0x0c_9df3 => 17,
                    0x0c_9e23 => return notified(c, m),
                    _ => return Ok(TransferAbi::jump(target)),
                };
                c.edx = stack(c, m, 0x10)?;
                push(c, m, c.edx)?;
                c.ecx = c.edi;
                return m.call(c, 0x0e_68c0, 0x0c_9e04);
            }
        }
    } else if pc == 0x0c_9e04 {
        c.eax = m.u32(OBJECTS)?;
        c.ecx = m.u32(at(c.eax, 0x44))?;
        c.esi = m.u32(at(at(c.ecx, c.esi), 8))?;
        c.eax = m.u32(at(c.esi, 0x24c))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            push(c, m, c.eax)?;
            c.ecx = c.edi;
            return m.call(c, 0x0e_68c0, 0x0c_9e23);
        }
    }
    notified(c, m)
}

fn notified(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 12)
}

pub(super) fn weapon_in_seat(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0c_d6a0 {
        c.ecx = stack(c, m, 4)?;
        c.eax = stack(c, m, 8)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ecx = logic(c, c.ecx & 0xffff);
        push(c, m, c.esi)?;
        c.ecx *= 3;
        push(c, m, c.edi)?;
        c.edi = m.u32(OBJECTS)?;
        c.esi = m.u32(at(c.edi, 0x44))?;
        c.ebp = m.u32(header(c.esi, c.ecx))?;
        c.edx = logic(c, c.edx & 0xffff);
        c.edx *= 3;
        c.ecx = m.u32(header(c.esi, c.edx))?;
        c.ecx = m.u32(c.ecx)?;
        c.edx = m.u32(TAGS)?;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = shl(c, c.ecx, 4);
        c.ebx = m.u32(at(at(c.ecx, c.edx), 8))?;
        seat_constraints(c, m)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            cmp(c, c.eax, 0x0700_0101)
        }
        if matches!(c.eax, NONE | 0x0700_0101) {
            m.set_u32(local(c, 0x18), c.esi)?
        }
        set_low(&mut c.ecx, m.u8(at(c.ebp, 0xaa))?);
        c.eax = shl(c, 1, c.ecx);
        logic8(c, c.eax as u8 & 2);
        if c.eax & 2 != 0 {
            set_low(&mut c.eax, 1)
        } else {
            logic8(c, c.edx as u8);
            if c.edx as u8 != 0 {
                clear_low(c, |c| &mut c.eax)
            } else {
                c.ecx = m.u32(at(c.ebx, 0x28c))?;
                c.edx = m.u32(at(c.ebx, 0x288))?;
                c.eax = stack(c, m, 0x18)?;
                for v in [c.ecx, c.edx, c.eax] {
                    push(c, m, v)?
                }
                c.eax = stack(c, m, 0x20)?;
                return m.call(c, 0x10_fcd0, 0x0c_d789);
            }
        }
    }
    let player = m.u32(at(c.ebp, 0x13c))?;
    cmp(c, player, NONE);
    if player != NONE {
        c.ecx = m.u32(at(c.ebx, 0x12c))?;
        c.ecx = shr(c, c.ecx, 29);
        logic8(c, c.ecx as u8 & 1);
        if c.ecx & 1 != 0 {
            clear_low(c, |c| &mut c.eax)
        }
    }
    restore(c, m)?;
    m.ret(c, 8)
}

fn seat_constraints(c: &mut CpuAbi, m: &Guest) -> Fault {
    c.ecx = m.u32(at(c.ebp, 0x14))?;
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        set_low_word(&mut c.esi, word(m, at(c.ebp, 0x1fc))?);
        cmp16(c, c.esi as u16, 0xffff);
        if c.esi as u16 != 0xffff {
            c.edi = m.u32(at(c.edi, 0x44))?;
            c.ecx = logic(c, c.ecx & 0xffff);
            c.ecx *= 3;
            c.ecx = m.u32(header(c.edi, c.ecx))?;
            c.ecx = m.u32(c.ecx)?;
            c.ecx = logic(c, c.ecx & 0xffff);
            c.ecx = shl(c, c.ecx, 4);
            c.edx = m.u32(at(at(c.ecx, c.edx), 8))?;
            c.ecx = sx(c.esi);
            c.esi = m.u32(at(c.edx, 0x1cc))?;
            c.ecx = imul(c, c.ecx, 0xb0);
            c.edx = m.u32(at(c.ecx, c.esi))?;
            c.ecx = add(c, c.ecx, c.esi);
            c.esi = m.u32(at(c.ecx, 4))?;
            c.edx = shr(c, c.edx, 5);
            let blocked = !(c.edx as u8) & 1;
            set_low(&mut c.edx, blocked);
            logic8(c, blocked);
            return Ok(());
        }
    }
    c.esi = 0x0700_0101;
    clear_low(c, |c| &mut c.edx);
    Ok(())
}

fn wrap_slot(c: &mut CpuAbi, index: u32) -> u32 {
    let mut slot = logic(c, index & 0x8000_0003);
    if (slot as i32) < 0 {
        slot = dec(c, slot);
        slot = logic(c, slot | 0xffff_fffc);
        slot = inc(c, slot);
    }
    slot
}

/// Search four slots in the requested direction. With no direction,
/// compare the candidates' last-use timestamps.
pub(super) fn next_weapon(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut resumed = pc == 0x0c_df32;
    if !resumed {
        reserve(c, 8);
        c.eax = stack(c, m, 0xc)?;
        c.edx = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.edx, 0x44))?;
        c.ecx = stack(c, m, 0x14)?;
        push(c, m, c.ebx)?;
        c.eax = logic(c, c.eax & 0xffff);
        push(c, m, c.ebp)?;
        c.eax *= 3;
        c.ebp = m.u32(header(c.edx, c.eax))?;
        c.eax = logic(c, 0);
        push(c, m, c.esi)?;
        c.ebx = logic(c, NONE);
        cmp16(c, c.ecx as u16, 0xffff);
        push(c, m, c.edi)?;
        m.set_u8(local(c, 0x13), 0)?;
        m.set_u32(local(c, 0x14), 0)?;
        if c.ecx as u16 != 0xffff {
            c.eax = sx(c.ecx);
            c.ecx = word(m, local(c, 0x28))? as i16 as u32;
            c.eax = wrap_slot(c, at(at(c.eax, c.ecx), 4));
        }
        m.set_u32(local(c, 0x24), c.eax)?;
        c.edi = c.eax;
    }
    loop {
        let mut forward = false;
        if resumed {
            resumed = false;
            if test_al(c) {
                let offhand = m.u8(at(c.ebp, 0x213))? as i8 as u16;
                set_low_word(&mut c.edx, offhand);
                cmp16(c, c.edi as u16, offhand);
                if c.edi as u16 != offhand {
                    forward = consider_slot(c, m)?
                }
            }
        } else {
            c.esi = sx(c.edi);
            c.edx = m.u32(indexed(c.ebp, c.esi, 4, 0x218))?;
            cmp(c, c.edx, NONE);
            if c.edx != NONE {
                c.eax = stack(c, m, 0x20)?;
                c.ecx = stack(c, m, 0x1c)?;
                push(c, m, c.eax)?;
                push(c, m, c.ecx)?;
                return m.call(c, 0x0c_d6a0, 0x0c_df32);
            }
        }
        let backwards = if forward {
            false
        } else {
            let direction = word(m, local(c, 0x28))?;
            cmp16(c, direction, 0);
            (direction as i16) < 0
        };
        c.edi = wrap_slot(c, at(c.esi, if backwards { 3 } else { 1 }));
        let first = word(m, local(c, 0x24))?;
        cmp16(c, c.edi as u16, first);
        if c.edi as u16 == first {
            break;
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    set_low_word(&mut c.eax, c.ebx as u16);
    c.ebx = pop(c, m)?;
    release(c, 8);
    m.ret(c, 16)
}

/// True when a losing candidate branches directly to the forward step.
fn consider_slot(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = m.u32(indexed(c.ebp, c.esi, 4, 0x218))?;
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(at(c.edx, 0x44))?;
    c.ecx = m.u32(indexed(c.ebp, c.esi, 4, 0x228))?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.eax = m.u32(header(c.edx, c.eax))?;
    c.edx = m.u32(c.eax)?;
    c.eax = m.u32(TAGS)?;
    c.edx = logic(c, c.edx & 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.edx = m.u32(at(at(c.edx, c.eax), 8))?;
    c.eax = m.u32(at(c.edx, 0x12c))?;
    c.eax = shr(c, c.eax, 3);
    let preferred = c.eax as u8 & 1;
    set_low(&mut c.eax, preferred);
    logic8(c, preferred);
    cmp16(c, c.ebx as u16, 0xffff);
    if c.ebx as u16 != 0xffff {
        let found = m.u8(local(c, 0x13))?;
        set_low(&mut c.edx, found);
        logic8(c, found);
        if found != 0 {
            return Ok(false);
        }
        if !test_al(c) {
            let direction = word(m, local(c, 0x28))?;
            cmp16(c, direction, 0);
            if direction != 0 {
                return Ok(false);
            }
            let last = stack(c, m, 0x14)?;
            cmp(c, c.ecx, last);
            let newer = u8::from((c.ecx as i32) > (last as i32));
            set_low(&mut c.edx, newer);
            logic8(c, newer);
            if newer == 0 {
                return Ok(true);
            }
        }
    }
    c.ebx = c.edi;
    m.set_u32(local(c, 0x14), c.ecx)?;
    m.set_u8(local(c, 0x13), preferred)?;
    Ok(false)
}
