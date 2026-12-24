use super::*;

/// A command script may keep a running child, or take control again.
pub(super) fn obey(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1b_2e80 {
        push(c, m, c.ecx)?;
        c.eax = m.u32(ACTORS)?;
        c.edx = get(m, c.eax, 0x44)?;
        let depth = get16(m, c.esp, 12)?;
        low16(&mut c.eax, depth);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        c.esi = at(actor_offset(get(m, c.esp, 0x14)?), c.edx);
        push(c, m, c.edi)?;
        put(m, c.esp, 0x10, 2)?;
        c.ebp = if (depth as i16) < 4 {
            c.ecx = sx(depth) << 6;
            at(at(c.ecx, c.esi), 0x90)
        } else {
            0
        };
        low8(&mut c.ecx, get8(m, c.ebp, 0x12)?);
        if c.ecx as u8 != 0 {
            c.eax = sx(depth);
            c.edx = at(c.eax, 1);
            c.edi = if (c.edx as i32) < 4 {
                c.eax <<= 6;
                at(at(c.eax, c.esi), 0xd0)
            } else {
                0
            };
            let id = get16(m, c.edi, 0)?;
            low16(&mut c.eax, id);
            if let Some(descriptor) = decisions::enabled(c, m, id, false)? {
                c.edx = descriptor;
                c.ebx = 1 << c.ecx;
                let tick = get16(m, c.edi, 2)?;
                cmp16(c, tick, 0);
                if tick == 0 {
                    c.eax = get(m, c.esp, 0x20)?;
                    c.ecx = get(m, c.esp, 0x18)?;
                    push(c, m, c.eax)?;
                    push(c, m, c.edi)?;
                    push(c, m, c.ecx)?;
                    let target = get(m, c.edx, 0x14)?;
                    return m.call(c, target, 0x1b_2f48);
                }
            }
            put8(m, c.ebp, 0x12, 0)?;
        }
    } else if pc == 0x1b_2f48 {
        c.ecx = m.u32(NEXT_STAY)?;
        if c.eax as u16 == c.ecx as u16 {
            put(m, c.esp, 0x10, c.ecx)?
        } else {
            put8(m, c.ebp, 0x12, 0)?
        }
    }
    if pc != 0x1b_2f7c {
        let active = get8(m, c.ebp, 0x12)?;
        low8(&mut c.eax, active);
        test8(c, active);
        if active == 0 {
            c.edi = get(m, c.esi, 0x85c)?;
            c.ebx = get(m, c.esp, 0x18)?;
            c.edx = at(c.esp, 0x10);
            push(c, m, c.edx)?;
            c.edx = get(m, c.esp, 0x24)?;
            return m.call(c, 0x25_8a00, 0x1b_2f7c);
        }
    } else {
        c.ecx = 1;
        if matches!(c.eax as u16, 1 | 2) {
            put8(m, c.ebp, 0x11, 1)?;
            put(m, c.esp, 0x10, 2)?;
        } else if get16(m, c.esp, 0x10)? != 2 {
            put8(m, c.ebp, 0x12, 1)?
        }
    }
    c.ecx = get(m, c.esp, 0x10)?;
    test16(c, c.ecx as u16);
    if c.ecx as u16 != 0 {
        c.edx = get(m, c.esi, 0x1c)?;
        c.eax = NONE;
        cmp(c, c.edx, NONE);
        if c.edx != NONE {
            put8(m, c.esi, 0x4a4, 7)?;
            put(m, c.esi, 0x4a8, NONE)?;
            put8(m, c.esi, 0x4a5, 0)?;
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low16(&mut c.eax, c.ecx as u16);
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 12)
}

/// Count down the approach phase. After eight seconds report the clump's
/// outcome once, retaining the approach decision across both calls.
pub(super) fn postcombat(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_4390 => {
            c.eax = m.u32(ACTORS)?;
            c.edx = get(m, c.esp, 12)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.eax, 0x44)?;
            c.eax = get(m, c.esp, 12)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 12)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.ecx = sx(c.eax as u16) << 6;
            c.edi = add(c, actor_offset(c.ebp), c.ebx);
            c.esi = at(c.ecx, c.edi);
            let elapsed = get16(m, c.esi, 0xa0)?.wrapping_add(1);
            put16(m, c.esi, 0xa0, elapsed)?;
            let ticks = get16(m, c.esi, 0xa2)?;
            let carry = c.eflags & 1;
            cmp16(c, ticks, 1);
            c.eflags = c.eflags & !1 | carry;
            put16(m, c.esi, 0xa2, ticks.wrapping_sub(1))?;
            return call(c, m, &[c.edx, c.eax, c.ebp], 0x1b_3e20, 0x1b_43d9);
        }
        0x1b_43d9 => {
            c.ebx = c.eax;
            if get16(m, c.esi, 0xa2)? as i16 <= 0 {
                put16(m, c.esi, 0xa2, 0)?;
                if get16(m, c.esi, 0x94)? != 0xffff && get16(m, c.esi, 0xd0)? == 5 {
                    put8(m, c.esi, 0xa9, 1)?
                }
            }
            c.eax = m.u32(GAME_TIME)?;
            c.ecx = sx(get16(m, c.eax, 2)?) << 3;
            c.edx = sx(get16(m, c.esi, 0xa0)?);
            cmp(c, c.edx, c.ecx);
            if c.edx as i32 >= c.ecx as i32 {
                let said = get8(m, c.esi, 0xa6)?;
                low8(&mut c.eax, said);
                test8(c, said);
                if said == 0 {
                    c.eax = get(m, c.edi, 0x7c)?;
                    cmp(c, c.eax, NONE);
                    if c.eax != NONE {
                        return m.call(c, 0x26_bc60, 0x1b_4437);
                    }
                }
            }
        }
        0x1b_4437 => {
            c.eax = match c.eax as u16 {
                0 => 0x5f,
                1 => 0x5d,
                2 => 0x5e,
                _ => get(m, c.esp, 0x14)?,
            };
            c.edx = logic(c, 0);
            c.ecx = c.ebp;
            return call(c, m, &[NONE, NONE], 0x1f_b7e0, 0x1b_446b);
        }
        _ => put8(m, c.esi, 0xa6, 1)?,
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low16(&mut c.eax, c.ebx as u16);
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

/// A changed target or an explicit restart resets the looping child.
pub(super) fn search(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1b_5e00 {
        c.ecx = m.u32(ACTORS)?;
        c.edx = sx(get16(m, c.esp, 8)?);
        c.eax = m.u32(NEXT_DONE)?;
        push(c, m, c.ebx)?;
        c.ebx = get(m, c.ecx, 0x44)?;
        push(c, m, c.ebp)?;
        c.ebp = get(m, c.esp, 12)?;
        push(c, m, c.esi)?;
        c.esi = at(actor_offset(c.ebp), c.ebx);
        push(c, m, c.edi)?;
        c.edi = get(m, c.esi, 0x338)?;
        c.edx <<= 6;
        cmp(c, c.edi, NONE);
        c.ebx = at(at(c.edx, c.esi), 0x90);
        if c.edi != NONE && can_search(c, m)? {
            if get(m, c.ebx, 0x18)? != c.edi {
                put(m, c.ebx, 0x18, c.edi)?;
                put16(m, c.ebx, 4, 0xffff)?;
            }
            let restart = get8(m, c.ecx, 0x6c)?;
            test8(c, restart);
            if restart != 0 {
                put8(m, c.ecx, 0x6c, 0)?;
                put16(m, c.ebx, 4, 0xffff)?;
            }
            c.eax = get(m, c.esp, 0x1c)?;
            c.edx = get(m, c.esp, 0x18)?;
            return call(c, m, &[c.eax, c.ebp], 0x1a_78a0, 0x1b_5eb1);
        }
    } else {
        if pc == 0x1b_5eb1 {
            c.edi = c.eax;
            let done = get16(m, NEXT_DONE, 0)?;
            cmp16(c, c.edi as u16, done);
            if c.edi as u16 == done {
                c.ecx = get(m, c.esi, 0x338)?;
                push(c, m, c.ebp)?;
                c.ebx = logic(c, 0);
                return m.call(c, 0x25_d420, 0x1b_5eca);
            }
        }
        low16(&mut c.eax, c.edi as u16);
    }
    restore(c, m)
}

fn can_search(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.edx = m.u32(REFS)?;
    c.ecx = at((c.edi & 0xffff) * 0x3c, get(m, c.edx, 0x44)?);
    c.ecx = get(m, c.ecx, 0x14)?;
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        return Ok(false);
    }
    c.edx = m.u32(SQUADS)?;
    c.ecx = add(c, (c.ecx & 0xffff) * 0x124, get(m, c.edx, 0x44)?);
    if c.ecx == 0 {
        return Ok(false);
    }
    c.ecx = add(c, c.ecx, 0x70);
    if c.ecx == 0 {
        return Ok(false);
    }
    let blocked = get8(m, c.ecx, 0x69)?;
    low8(&mut c.edx, blocked);
    test8(c, blocked);
    Ok(blocked == 0)
}

fn restore(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

fn desire_target(c: &mut CpuAbi, m: &mut Guest, field: u32) -> Result<(), GuestFault> {
    c.ecx = get(m, c.esp, 4)?;
    c.edx = m.u32(ACTORS)?;
    c.ecx = actor_offset(c.ecx);
    push(c, m, c.esi)?;
    c.esi = get(m, c.edx, 0x44)?;
    c.ecx = at(c.ecx, c.esi);
    c.edx = get(m, c.ecx, field)?;
    c.eax = 0;
    cmp(c, c.edx, NONE);
    Ok(())
}

fn damageable(c: &mut CpuAbi, m: &Guest, object: u32, pc: u32) -> Result<bool, GuestFault> {
    c.xmm[0] = u128::from(get(m, object, 0xec)?).to_le_bytes();
    if !scalar(c, pc, SseOp::Comiss, m.u32(0x45_dbd8)?) {
        return Ok(false);
    }
    if c.eflags & 0x41 == 0 {
        c.eax = 3
    }
    Ok(true)
}

pub(super) fn destroy_obstacle(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    desire_target(c, m, 0x5ac)?;
    c.esi = pop(c, m)?;
    if c.edx != NONE {
        let kind = get16(m, c.ecx, 0x5b0)?;
        cmp16(c, kind, 6);
        if kind == 6 {
            c.ecx = (c.edx & 0xffff) * 3;
            c.edx = get(m, m.u32(OBJECTS)?, 0x44)?;
            c.ecx = get(m, c.edx, 4 * c.ecx + 8)?;
            if !damageable(c, m, c.ecx, 0x1b_e093)? {
                return Ok(TransferAbi::fault(0));
            }
        }
    }
    m.ret(c, 4)
}

pub(super) fn destroy_cover(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    desire_target(c, m, 0x338)?;
    if c.edx != NONE {
        c.ecx = get(m, c.ecx, 0x348)?;
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            c.edx = get(m, m.u32(OBJECTS)?, 0x44)?;
            c.esi = m.u32(TAGS)?;
            c.edx = get(m, c.edx, (c.ecx & 0xffff) * 12 + 8)?;
            c.ecx = get(m, c.esi, (m.u32(c.edx)? & 0xffff) * 16 + 8)?;
            c.esi = get(m, c.ecx, 0x5c)?;
            logic(c, c.esi);
            if c.esi as i32 > 0 {
                c.ecx = get(m, c.ecx, 0x60)?;
                let flags = m.u8(c.ecx)? & 1;
                test8(c, flags);
                if flags != 0 && !damageable(c, m, c.edx, 0x1b_e327)? {
                    return Ok(TransferAbi::fault(0));
                }
            }
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

/// Both actors must still be targeting the same object.
pub(super) fn cover_friend(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1b_f3f0 {
        c.edx = m.u32(ACTORS)?;
        c.eax = actor_offset(c.eax);
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = get(m, c.edx, 0x44)?;
        low8(&mut c.ebx, 0);
        c.eax = at(c.eax, c.esi);
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            c.edx = get(m, at(actor_offset(c.ecx), c.esi), 0x338)?;
            cmp(c, c.edx, NONE);
            if c.edx != NONE {
                c.eax = get(m, c.eax, 0x338)?;
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    c.esi = get(m, m.u32(REFS)?, 0x44)?;
                    c.eax = get(m, c.esi, (c.eax & 0xffff) * 0x3c + 8)?;
                    c.edx = (c.edx & 0xffff) * 0x3c;
                    push(c, m, c.edi)?;
                    let other = get(m, at(c.edx, c.esi), 8)?;
                    cmp(c, c.eax, other);
                    if c.eax == other {
                        c.edi = get(m, c.esp, 0x10)?;
                        return m.call(c, 0x1a_6fe0, 0x1b_f463);
                    }
                    c.edi = pop(c, m)?;
                }
            }
        }
        low8(&mut c.eax, c.ebx as u8);
    } else {
        cmp16(c, c.eax as u16, 0xffff);
        let valid = c.eax as u16 != 0xffff;
        c.edi = pop(c, m)?;
        low8(&mut c.eax, if valid { 1 } else { c.ebx as u8 });
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}
