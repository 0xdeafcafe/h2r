//! Run the scheduled clump updates and maintain pool membership.
use super::*;

pub(super) fn save(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)
}
pub(super) fn restore(c: &mut CpuAbi, m: &Guest) -> Fault {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(())
}
pub(super) fn clump_offset(id: u32) -> u32 {
    (id & 0xffff) * 0x50
}
pub(super) fn prop_offset(id: u32) -> u32 {
    (id & 0xffff) * 0xc4
}

/// Find the next occupied slot without looking past the pool high-water mark.
/// The three callers expose different scratch registers at exhaustion.
pub(super) fn next_slot(
    m: &Guest,
    pool: u32,
    previous: u32,
    index: &mut u32,
    limit: &mut u32,
    bitmap: &mut u32,
    word: &mut u32,
    mask: &mut u32,
) -> Result<bool, GuestFault> {
    *index = at(previous, 1);
    if (*index as i32) < 0 {
        return Ok(false);
    }
    *limit = get(m, pool, 0x38)?;
    if *index as i32 >= *limit as i32 {
        return Ok(false);
    }
    *bitmap = get(m, pool, 0x48)?;
    while (*index as i32) < *limit as i32 {
        *word = *index >> 5;
        *mask = 1 << (*index & 31);
        if get(m, *bitmap, *word * 4)? & *mask != 0 {
            return Ok(true);
        }
        *index += 1;
    }
    Ok(false)
}

fn tick_boundary(c: &mut CpuAbi, m: &Guest, offset: u32, pc: u32) -> Result<bool, GuestFault> {
    c.esi = sx(get16(m, c.esp, offset)?);
    c.eax = c.ecx;
    c.edx = ((c.eax as i32) >> 31) as u32;
    let tick = c.eax as i32;
    let interval = c.esi as i32;
    c.eax = tick.checked_div(interval).ok_or_else(|| divide_fault(pc))? as u32;
    c.edx = logic(c, (tick % interval) as u32);
    Ok(c.edx == 0)
}

pub(super) fn update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x268510 => {
            c.esp = sub(c, c.esp, 0x20);
            c.eax = m.u32(TIME)?;
            c.ecx = sx(get16(m, c.eax, 2)?);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            sse(c, 0x26851f, Cvtsi2ss, 0, c.ecx)?;
            push(c, m, c.edi)?;
            put(m, c.esp, 0x10, lane(c, 0))?;
            x87(
                c,
                m,
                0x26852a,
                &[0xd9, 0x44, 0x24, 0x10],
                Some(at(c.esp, 16)),
            )?;
            x87(
                c,
                m,
                0x26852e,
                &[0xdb, 0x5c, 0x24, 0x14],
                Some(at(c.esp, 20)),
            )?;
            c.edx = sx(get16(m, c.eax, 2)?);
            sse(c, 0x268536, Cvtsi2ss, 0, c.edx)?;
            sse(c, 0x26853a, MulSs, 0, m.u32(0x45dc68)?)?;
            put(m, c.esp, 0x10, lane(c, 0))?;
            x87(
                c,
                m,
                0x268548,
                &[0xd9, 0x44, 0x24, 0x10],
                Some(at(c.esp, 16)),
            )?;
            x87(
                c,
                m,
                0x26854c,
                &[0xdb, 0x5c, 0x24, 0x18],
                Some(at(c.esp, 24)),
            )?;
            c.eax = m.u32(AI)?;
            if get8(m, c.eax, 1)? != 0 {
                c.edi = m.u32(CLUMPS)?;
                c.esi = NONE;
                put(m, c.esp, 0x20, c.edi)?;
                put(m, c.esp, 0x28, NONE)?;
                put(m, c.esp, 0x24, NONE)?;
            } else {
                c.esi = get(m, c.esp, 0x28)?;
                c.edi = get(m, c.esp, 0x20)?;
            }
        }
        0x2685e8 => {}
        0x268622 => return done(c, m),
        0x268679 => {
            c.esi = get(m, c.esp, 0x24)?;
            if c.eax as u8 != 0 {
                c.edi = get(m, c.esp, 0x1c)?
            }
            put(m, c.esp, 0x2c, c.esi)?;
            if c.edi == 0 {
                return save_delay(c, m);
            }
            let active = get8(m, c.edi, 0x1c)?;
            low8(&mut c.eax, active);
            if active == 0 {
                put16(m, c.edi, 0x1e, 0)?
            } else {
                let wait = get16(m, c.edi, 0x1e)?;
                low16(&mut c.eax, wait);
                c.edx = m.u32(AI)?;
                c.ecx = sx(wait);
                if c.ecx == get(m, c.edx, 0x18)? && c.ebx as u8 == 0 {
                    test8(c, 0);
                    c.eax = c.esi;
                    return m.call(c, 0x269870, 0x2686b0);
                }
                c.eax = at(c.eax, 1);
                put16(m, c.edi, 0x1e, c.eax as u16)?;
                if c.eax as i16 > c.ebp as i16 {
                    c.ebp = c.eax
                }
            }
            return advance(c, m);
        }
        0x2686b0 => {
            c.eax = c.esi;
            return m.call(c, 0x26a210, 0x2686b7);
        }
        0x2686b7 => return call(c, m, &[c.esi], 0x26b290, 0x2686bd),
        0x2686bd => {
            put16(m, c.edi, 0x1e, 0)?;
            low8(&mut c.ebx, 1);
            return advance(c, m);
        }
        _ => unreachable!(),
    }
    loop {
        c.ecx = m.u32(AI)?;
        let enabled = get8(m, c.ecx, 1)?;
        low8(&mut c.eax, enabled);
        c.ebx = 0;
        if enabled == 0 {
            break;
        }
        if next_slot(
            m, c.edi, c.esi, &mut c.edx, &mut c.esi, &mut c.eax, &mut c.ecx, &mut c.ebp,
        )? {
            c.ecx = at(
                get(m, c.edi, 0x24)?.wrapping_mul(c.edx),
                get(m, c.edi, 0x44)?,
            );
            c.eax = u32::from(get16(m, c.ecx, 0)?) << 16 | c.edx;
            c.esi = c.edx;
            c.ebx = c.ecx
        } else {
            c.esi = get(m, c.edi, 0x20)?;
            c.eax = NONE;
            c.ecx = 0
        }
        put(m, c.esp, 0x28, c.esi)?;
        put(m, c.esp, 0x24, c.eax)?;
        put(m, c.esp, 0x1c, c.ecx)?;
        put(m, c.esp, 0x2c, c.eax)?;
        if c.ebx == 0 {
            break;
        }
        let active = get8(m, c.ebx, 0x1c)?;
        low8(&mut c.ecx, active);
        test8(c, active);
        if active != 0 {
            return m.call(c, 0x268700, 0x2685e8);
        }
    }
    c.edx = m.u32(TIME)?;
    c.ecx = get(m, c.edx, 8)?;
    if tick_boundary(c, m, 0x14, 0x268617)? {
        return m.call(c, 0x268840, 0x268622);
    }
    if !tick_boundary(c, m, 0x18, 0x268632)? {
        return done(c, m);
    }
    c.eax = m.u32(AI)?;
    let enabled = get8(m, c.eax, 1)?;
    low8(&mut c.ecx, enabled);
    c.ebp = 0;
    low8(&mut c.ebx, 0);
    if enabled != 0 {
        c.ecx = m.u32(CLUMPS)?;
        c.eax = NONE;
        put(m, c.esp, 0x20, c.ecx)?;
        put(m, c.esp, 0x28, NONE)?;
        put(m, c.esp, 0x24, NONE)?;
    }
    advance(c, m)
}

fn advance(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(AI)?;
    let enabled = get8(m, c.edx, 1)?;
    low8(&mut c.eax, enabled);
    c.edi = 0;
    test8(c, enabled);
    if enabled == 0 {
        return save_delay(c, m);
    }
    c.esi = at(c.esp, 0x1c);
    m.call(c, 0x06b380, 0x268679)
}
fn save_delay(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(AI)?;
    c.eax = sx(c.ebp as u16);
    put(m, c.ecx, 0x18, c.eax)?;
    done(c, m)
}
fn done(c: &mut CpuAbi, m: &Guest) -> Step {
    restore(c, m)?;
    c.esp = add(c, c.esp, 32);
    m.ret(c, 0)
}

pub(super) fn state(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x268840 => {
            c.eax = m.u32(AI)?;
            let enabled = get8(m, c.eax, 1)?;
            low8(&mut c.ecx, enabled);
            c.esp = sub(c, c.esp, 0x14);
            save(c, m)?;
            if enabled != 0 {
                c.ebx = m.u32(CLUMPS)?;
                c.edi = NONE
            } else {
                c.edi = get(m, c.esp, 0x1c)?;
                c.ebx = get(m, c.esp, 0x14)?
            }
        }
        0x2688e2 => {
            c.eax = c.esi;
            return m.call(c, 0x268900, 0x2688e9);
        }
        0x2688f0 => {
            restore(c, m)?;
            c.esp = add(c, c.esp, 0x14);
            return Ok(TransferAbi::jump(0x268c90));
        }
        _ => {}
    }
    loop {
        c.ecx = m.u32(AI)?;
        let enabled = get8(m, c.ecx, 1)?;
        low8(&mut c.eax, enabled);
        c.ebp = 0;
        test8(c, enabled);
        if enabled == 0 {
            break;
        }
        if next_slot(
            m, c.ebx, c.edi, &mut c.eax, &mut c.esi, &mut c.edx, &mut c.ecx, &mut c.edi,
        )? {
            c.edx = get(m, c.ebx, 0x44)?;
            c.ecx = at(get(m, c.ebx, 0x24)?.wrapping_mul(c.eax), c.edx);
            c.esi = u32::from(get16(m, c.ecx, 0)?) << 16 | c.eax;
            c.edi = c.eax;
            c.ebp = c.ecx;
        } else {
            c.edi = get(m, c.ebx, 0x20)?;
            c.esi = NONE
        }
        logic(c, c.ebp);
        if c.ebp == 0 {
            break;
        }
        let active = get8(m, c.ebp, 0x1c)?;
        low8(&mut c.eax, active);
        test8(c, active);
        if active != 0 {
            c.eax = c.esi;
            return m.call(c, 0x2687a0, 0x2688e2);
        }
    }
    m.call(c, 0x2689d0, 0x2688f0)
}

pub(super) fn postcombat(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26bc60 => {
            c.esp = sub(c, c.esp, 0x1c);
            c.ecx = m.u32(CLUMPS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.xmm[0] = [0; 16];
            c.eax = clump_offset(c.eax);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.eax = add(c, c.eax, c.edx);
            c.eax = sx(get16(m, c.eax, 0x12)?);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            put(m, c.esp, 16, 0)?;
            put(m, c.esp, 20, 0)?;
            return m.call(c, 0x20f040, 0x26bc95);
        }
        0x26bc95 => {
            c.edx = m.u32(AI)?;
            c.ebp = c.eax;
            if get8(m, c.edx, 1)? != 0 {
                c.ebx = m.u32(CLUMPS)?;
                c.edi = NONE
            } else {
                c.edi = get(m, c.esp, 0x24)?;
                c.ebx = get(m, c.esp, 0x1c)?
            }
        }
        _ => {
            cmp16(c, c.eax as u16, c.ebp as u16);
            if c.eax as u16 == c.ebp as u16 {
                c.edx = sx(get16(m, c.esi, 0x10)?);
                c.eax = sx(get16(m, c.esi, 0x3e)?);
                sse(c, 0x26bd52, Cvtsi2ss, 0, c.edx)?;
                sse(c, 0x26bd56, AddSs, 0, get(m, c.esp, 16)?)?;
                put(m, c.esp, 16, lane(c, 0))?;
                sse(c, 0x26bd62, Cvtsi2ss, 0, c.eax)?;
                sse(c, 0x26bd66, AddSs, 0, get(m, c.esp, 20)?)?;
                put(m, c.esp, 20, lane(c, 0))?;
            }
        }
    }
    c.eax = m.u32(AI)?;
    let enabled = get8(m, c.eax, 1)?;
    low8(&mut c.ecx, enabled);
    test8(c, enabled);
    if enabled != 0
        && next_slot(
            m, c.ebx, c.edi, &mut c.eax, &mut c.esi, &mut c.edx, &mut c.ecx, &mut c.edi,
        )?
    {
        c.esi = get(m, c.ebx, 0x24)?.wrapping_mul(c.eax);
        c.ecx = get(m, c.ebx, 0x44)?;
        c.esi = add(c, c.esi, c.ecx);
        c.edi = c.eax;
        if c.esi != 0 {
            low16(&mut c.eax, get16(m, c.esi, 0x12)?);
            return m.call(c, 0x20f040, 0x26bd41);
        }
    }
    load_ss(c, 0, get(m, c.esp, 16)?);
    load_ss(c, 1, get(m, c.esp, 20)?);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.xmm[2] = c.xmm[0];
    sse(c, 0x26bd0c, MulSs, 2, m.u32(0x45dc5c)?)?;
    let won = greater(c, 0x26bd14, 2, lane(c, 1))?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.eax = if won {
        1
    } else {
        sse(c, 0x26bd77, MulSs, 0, m.u32(0x44ae88)?)?;
        if greater(c, 0x26bd7f, 0, lane(c, 1))? {
            0
        } else {
            2
        }
    };
    c.esp = add(c, c.esp, 0x1c);
    m.ret(c, 0)
}

pub(super) fn remove_dead(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x268700 {
        c.ecx = m.u32(CLUMPS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.eax = clump_offset(c.eax);
        push(c, m, c.esi)?;
        c.esi = get(m, at(c.eax, c.edx), 0x14)?;
        c.ebp = at(c.eax, c.edx);
        push(c, m, c.edi)?;
    }
    c.edi = m.u32(OBJECTS)?;
    loop {
        cmp(c, c.esi, NONE);
        if c.esi == NONE {
            restore(c, m)?;
            return m.ret(c, 0);
        }
        c.ecx = m.u32(PROPS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        c.eax = at(prop_offset(c.esi), c.edx);
        c.ebx = c.esi;
        c.esi = get(m, c.eax, 0x14)?;
        c.eax = get(m, c.eax, 8)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.edx = get(m, c.edi, 0x38)?;
            c.ecx = c.eax & 0xffff;
            cmp(c, c.ecx, c.edx);
            if (c.ecx as i32) < c.edx as i32 {
                c.edx = at(
                    get(m, c.edi, 0x24)?.wrapping_mul(c.ecx),
                    get(m, c.edi, 0x44)?,
                );
                let salt = get16(m, c.edx, 0)?;
                low16(&mut c.ecx, salt);
                test16(c, salt);
                if salt != 0 {
                    c.ecx = sx(salt);
                    c.eax = sx((c.eax >> 16) as u16);
                    cmp(c, c.ecx, c.eax);
                    if c.ecx == c.eax {
                        low8(&mut c.ecx, get8(m, c.edx, 3)?);
                        c.eax = logic(c, get(m, c.edx, 8)?);
                        if c.eax != 0 {
                            continue;
                        }
                    }
                }
            }
        }
        return call(c, m, &[c.ebx, c.ebp], 0x26aaf0, 0x268795);
    }
}

pub(super) fn delete(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x269246 {
        restore(c, m)?;
        return m.ret(c, 4);
    }
    if pc == 0x2691b0 {
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = get(m, c.esp, 12)?;
        c.eax = m.u32(CLUMPS)?;
        c.ecx = get(m, c.eax, 0x44)?;
        push(c, m, c.esi)?;
        c.ebx = clump_offset(c.ebp);
        c.esi = get(m, at(c.ecx, c.ebx), 0x14)?;
        push(c, m, c.edi)?;
        c.edi = at(c.ecx, c.ebx)
    }
    if pc != 0x269237 {
        cmp(c, c.esi, NONE);
        if c.esi != NONE {
            c.edx = m.u32(PROPS)?;
            c.ecx = get(m, c.edx, 0x44)?;
            c.eax = add(c, prop_offset(c.esi), c.ecx);
            c.ecx = c.esi;
            c.esi = get(m, c.eax, 0x14)?;
            return call(c, m, &[c.ecx, c.edi], 0x26aaf0, 0x2691fd);
        }
        c.eax = m.u32(CLUMPS)?;
        c.ecx = get(m, c.eax, 0x44)?;
        c.esi = get(m, at(c.ecx, c.ebx), 0x18)?;
        c.edi = m.u32(ACTORS)?;
    }
    cmp(c, c.esi, NONE);
    if c.esi != NONE {
        c.ecx = get(m, c.edi, 0x44)?;
        c.eax = add(c, actor_offset(c.esi), c.ecx);
        c.edx = c.esi;
        c.esi = get(m, c.eax, 0x80)?;
        c.eax = c.ebp;
        return m.call(c, 0x2694d0, 0x269237);
    }
    c.edx = m.u32(CLUMPS)?;
    c.eax = c.ebp;
    m.call(c, 0x16ba40, 0x269246)
}

pub(super) fn allocate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x269040 => {
            c.edx = m.u32(CLUMPS)?;
            c.esp = sub(c, c.esp, 32);
            save(c, m)?;
            return m.call(c, 0x16b840, 0x269052);
        }
        0x2690f2 => {
            c.edx = m.u32(CLUMPS)?;
            return m.call(c, 0x16b840, 0x2690fd);
        }
        0x2690a4 => {
            if c.eax == NONE {
                c.edi = get(m, c.esi, 0x20)?;
                c.edx = NONE;
            } else {
                c.ecx = get(m, c.esi, 0x24)?.wrapping_mul(c.eax);
                c.edx = get(m, c.esi, 0x44)?;
                c.ecx = at(c.ecx, c.edx);
                c.edx = u32::from(get16(m, c.ecx, 0)?) << 16 | c.eax;
                c.edi = c.eax;
                c.ebp = c.ecx;
            }
            if c.ebp != 0 {
                c.eax = get(m, c.ebp, 0x20)?;
                if (c.eax as i32) < get(m, c.esp, 20)? as i32 {
                    put(m, c.esp, 20, c.eax)?;
                    put(m, c.esp, 24, c.edx)?;
                }
                return find_oldest(c, m);
            }
            return recycle(c, m);
        }
        _ => {
            c.ebx = c.eax;
            if c.ebx == NONE {
                if pc == 0x2690fd {
                    return allocation_result(c, m);
                }
                c.eax = m.u32(AI)?;
                let enabled = get8(m, c.eax, 1)?;
                put8(m, c.esp, 0x13, enabled)?;
                if enabled != 0 {
                    c.esi = c.edx;
                    c.edi = NONE
                } else {
                    c.edi = get(m, c.esp, 0x28)?;
                    c.esi = get(m, c.esp, 0x20)?
                }
                put(m, c.esp, 24, NONE)?;
                put(m, c.esp, 20, 0x7fff_ffff)?;
                return find_oldest(c, m);
            }
        }
    }
    c.ebp = NONE;
    c.ecx = get(m, c.edx, 0x44)?;
    low16(&mut c.edx, get16(m, c.esp, 0x38)?);
    c.eax = add(c, clump_offset(c.ebx), c.ecx);
    c.ecx = get(m, c.esp, 0x34)?;
    load_ss(c, 0, get(m, c.ecx, 8)?);
    load_ss(c, 1, get(m, c.ecx, 4)?);
    c.ecx = m.u32(c.ecx)?;
    put(m, c.eax, 4, c.ecx)?;
    c.ecx = m.u32(TIME)?;
    put(m, c.eax, 12, lane(c, 0))?;
    load_ss(c, 0, m.u32(0x45dc94)?);
    put(m, c.eax, 8, lane(c, 1))?;
    put16(m, c.eax, 0x12, c.edx as u16)?;
    c.esi = logic(c, 0);
    c.edx = 1;
    put16(m, c.eax, 0x10, 0)?;
    put(m, c.eax, 0x18, NONE)?;
    put(m, c.eax, 0x14, NONE)?;
    put8(m, c.eax, 0x1c, 1)?;
    put16(m, c.eax, 0x1e, 0)?;
    c.edi = get(m, c.ecx, 8)?;
    put(m, c.eax, 0x20, c.edi)?;
    put16(m, c.eax, 0x26, 0)?;
    c.ecx = get(m, c.ecx, 8)?;
    put(m, c.eax, 0x28, c.ecx)?;
    put8(m, c.eax, 0x30, 0)?;
    put(m, c.eax, 0x34, NONE)?;
    put(m, c.eax, 0x38, NONE)?;
    put8(m, c.eax, 0x3c, 0)?;
    put(m, c.eax, 0x2c, lane(c, 0))?;
    put16(m, c.eax, 0x24, 1)?;
    put16(m, c.eax, 0x3e, 0)?;
    put(m, c.eax, 0x4c, NONE)?;
    allocation_result(c, m)
}
fn find_oldest(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let enabled = get8(m, c.esp, 0x13)?;
    low8(&mut c.eax, enabled);
    c.ebp = 0;
    test8(c, enabled);
    if enabled == 0 {
        return recycle(c, m);
    }
    c.edx = at(c.edi, 1);
    c.ecx = c.esi;
    m.call(c, 0x16bc00, 0x2690a4)
}
fn recycle(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 24)?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return allocation_result(c, m);
    }
    call(c, m, &[c.eax], 0x2691b0, 0x2690f2)
}
fn allocation_result(c: &mut CpuAbi, m: &Guest) -> Step {
    c.eax = c.ebx;
    restore(c, m)?;
    c.esp = add(c, c.esp, 32);
    m.ret(c, 8)
}

/// Assign each active actor to the best same-team clump and transfer
/// perception memories before unlinking it from the previous clump.
pub(super) fn membership(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2689d0 => {
            c.eax = m.u32(AI)?;
            let enabled = get8(m, c.eax, 1)?;
            low8(&mut c.ecx, enabled);
            c.esp = sub(c, c.esp, 0x3c);
            test8(c, enabled);
            if enabled != 0 {
                c.ecx = m.u32(ACTORS)?;
                c.eax = logic(c, NONE);
                put(m, c.esp, 0x28, c.ecx)?;
                put(m, c.esp, 0x30, NONE)?;
                put(m, c.esp, 0x2c, NONE)?;
                put8(m, c.esp, 0x34, 1)?;
            }
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = at(c.esp, 0x2c);
            return m.call(c, 0x1e46c0, 0x268a04);
        }
        0x268a04 | 0x268b9e => {
            c.ebp = logic(c, c.eax);
            if c.ebp == 0 {
                if pc == 0x268b9e {
                    c.edi = pop(c, m)?;
                    c.ebx = pop(c, m)?
                }
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                c.esp = add(c, c.esp, 0x3c);
                return m.ret(c, 0);
            }
            if pc == 0x268a04 {
                push(c, m, c.ebx)?;
                push(c, m, c.edi)?
            }
            c.edx = m.u32(AI)?;
            let enabled = get8(m, c.edx, 1)?;
            low8(&mut c.eax, enabled);
            put8(m, c.esp, 0x13, enabled)?;
            if enabled != 0 {
                c.ebx = m.u32(CLUMPS)?;
                put(m, c.esp, 0x24, c.ebx)?;
                put(m, c.esp, 0x2c, NONE)?;
            } else {
                c.ebx = get(m, c.esp, 0x24)?
            }
            c.xmm[0] = [0; 16];
            put(m, c.esp, 0x14, NONE)?;
            put(m, c.esp, 0x1c, 0)?;
        }
        0x268ad3 => {
            x87(
                c,
                m,
                0x00268ad3,
                &[0xd9, 0x5c, 0x24, 0x18],
                Some(at(c.esp, 24)),
            )?;
            x87(
                c,
                m,
                0x00268ad7,
                &[0xd9, 0x44, 0x24, 0x1c],
                Some(at(c.esp, 28)),
            )?;
            x87(
                c,
                m,
                0x00268adb,
                &[0xd9, 0x44, 0x24, 0x18],
                Some(at(c.esp, 24)),
            )?;
            x87(c, m, 0x00268adf, &[0xdf, 0xf1], None)?;
            x87(c, m, 0x00268ae1, &[0xdd, 0xd8], None)?;

            if c.eflags & 0x41 == 0 {
                load_ss(c, 0, get(m, c.esp, 24)?);
                put(m, c.esp, 20, c.esi)?;
                put(m, c.esp, 28, lane(c, 0))?;
            }
        }
        0x268b1a | 0x268b84 => {
            c.eax = get(m, c.ebp, 0x7c)?;
            let old = pc == 0x268b1a;
            c.edx = if old { c.esi } else { c.ebx };
            return m.call(c, 0x2694d0, if old { 0x268b24 } else { 0x268b8e });
        }
        0x268b24 => return join(c, m),
        0x268b3f => {
            c.edi = c.eax;
            cmp(c, c.edi, NONE);
            if c.edi == NONE {
                return next_actor(c, m);
            }
            let prior = get(m, c.ebp, 0x7c)?;
            cmp(c, prior, NONE);
            c.ebx = get(m, c.esp, 0x48)?;
            if prior != NONE {
                c.edx = m.u32(CLUMPS)?;
                c.eax = get(m, c.edx, 0x44)?;
                c.ecx = clump_offset(c.edi);
                logic(c, c.ecx);
                c.eflags_defined &= !0x800;
                c.ecx = at(at(c.ecx, c.eax), 4);
                c.edx = m.u32(c.esi)?;
                m.set_u32(c.ecx, c.edx)?;
                c.eax = get(m, c.esi, 4)?;
                put(m, c.ecx, 4, c.eax)?;
                c.edx = get(m, c.esi, 8)?;
                put(m, c.ecx, 8, c.edx)?;
                c.ecx = get(m, c.ebp, 0x7c)?;
                c.eax = c.edi;
                return m.call(c, 0x269580, 0x268b84);
            }
            return call(c, m, &[c.ebx, c.edi], 0x269250, 0x268b95);
        }
        0x268b8e => return call(c, m, &[c.ebx, c.edi], 0x269250, 0x268b95),
        _ => return next_actor(c, m),
    }
    loop {
        let enabled = get8(m, c.esp, 0x13)?;
        low8(&mut c.ecx, enabled);
        c.eax = 0;
        if enabled == 0 {
            break;
        }
        let pool = c.ebx;
        let found = next_slot(
            m,
            pool,
            get(m, c.esp, 0x2c)?,
            &mut c.edx,
            &mut c.edi,
            &mut c.esi,
            &mut c.ecx,
            &mut c.ebx,
        )?;
        c.ebx = pool;
        if !found {
            c.edx = get(m, c.ebx, 0x20)?;
            put(m, c.esp, 0x2c, c.edx)?;
            c.esi = NONE;
            break;
        }
        c.ecx = pool;
        c.eax = at(get(m, pool, 0x24)?.wrapping_mul(c.edx), get(m, pool, 0x44)?);
        c.esi = (u32::from(get16(m, c.eax, 0)?) << 16) | c.edx;
        put(m, c.esp, 0x2c, c.edx)?;
        if c.eax == 0 {
            break;
        }
        let team = get16(m, c.eax, 0x12)?;
        low16(&mut c.ecx, team);
        let desired = get16(m, c.ebp, 0x24)?;
        cmp16(c, team, desired);
        if team == desired {
            c.ecx = c.ebp;
            return m.call(c, 0x268bb0, 0x268ad3);
        }
    }
    c.eax = get(m, c.esp, 20)?;
    if c.eax == NONE {
        c.eax = logic(c, 0);
        c.eax = get16(m, c.ebp, 0x24)?.into();
        c.esi = at(c.ebp, 0x238);
        return call(c, m, &[c.eax, c.esi], 0x269040, 0x268b3f);
    }
    c.ecx = get(m, c.ebp, 0x7c)?;
    cmp(c, c.eax, c.ecx);
    if c.eax == c.ecx {
        return next_actor(c, m);
    }
    cmp(c, c.ecx, NONE);
    c.esi = get(m, c.esp, 0x48)?;
    if c.ecx != NONE {
        return m.call(c, 0x269580, 0x268b1a);
    }
    join(c, m)
}
fn join(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 20)?;
    call(c, m, &[c.esi, c.edx], 0x269250, 0x268b95)
}
fn next_actor(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = at(c.esp, 0x34);
    m.call(c, 0x1e46c0, 0x268b9e)
}

/// INC of a member count preserves the incoming carry.
pub(super) fn increment(c: &mut CpuAbi, m: &mut Guest, base: u32, off: u32) -> Fault {
    let old = get16(m, base, off)?;
    let new = old.wrapping_add(1);
    put16(m, base, off, new)?;
    c.eflags = (c.eflags & !0x8d4)
        | (u32::from(new == 0) << 6)
        | (u32::from(new & 0x8000 != 0) << 7)
        | (u32::from(old == 0x7fff) << 11)
        | u32::from((old ^ new) & 0x10)
        | (u32::from((new as u8).count_ones() % 2 == 0) << 2);
    c.eflags_defined |= 0x8d4;
    Ok(())
}
const GENERATION: u32 = 0x4de2fc;
const SEEN: u32 = 0x4de300;
fn ref_offset(id: u32) -> u32 {
    (id & 0xffff) * 0x3c
}
pub(super) fn add_actor(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x269250 => {
            c.esp = sub(c, c.esp, 16);
            c.ecx = get(m, c.esp, 24)?;
            c.eax = m.u32(ACTORS)?;
            c.edx = m.u32(CLUMPS)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.eax, 0x44)?;
            c.eax = get(m, c.esp, 24)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.edx, 0x44)?;
            push(c, m, c.edi)?;
            c.edi = actor_offset(c.ecx);
            c.ebp = clump_offset(c.eax);
            c.esi = at(c.esi, c.ebp);
            c.ebx = add(c, c.ebx, c.edi);
            increment(c, m, c.esi, 16)?;
            c.eax = c.ecx;
            put(m, c.esp, 16, c.ebp)?;
            return m.call(c, 0x26b1d0, 0x26929c);
        }
        0x26929c => {
            c.eax = get(m, c.esp, 0x24)?;
            c.edx = get(m, c.esp, 0x28)?;
            put(m, c.ebx, 0x7c, c.eax)?;
            c.ecx = get(m, c.esi, 0x18)?;
            put(m, c.ebx, 0x80, c.ecx)?;
            put(m, c.esi, 0x18, c.edx)?;
            if get8(m, c.ebx, 9)? != 0 && get8(m, c.esi, 0x1c)? == 0 {
                let clump = at(get(m, m.u32(CLUMPS)?, 0x44)?, c.ebp);
                put8(m, clump, 0x1c, 1)?;
                put16(m, clump, 0x24, 1)?;
            }
            if get8(m, c.ebx, 12)? != 0 {
                put8(m, c.esi, 0x3c, 1)?
            }
            c.eax = at(m.u32(GENERATION)?, 1);
            c.ebp = m.u32(REFS)?;
            m.set_u8(GENERATION - 4, 1)?;
            c.ecx = m.u32(ACTORS)?;
            m.set_u32(GENERATION, c.eax)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.edi = get(m, at(c.edx, c.edi), 0x58)?;
        }
        0x269352 => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return m.call(c, 0x26abd0, 0x2693b5);
            }
            c.edi = get(m, m.u32(PROPS)?, 0x44)?;
            c.ecx = at(prop_offset(c.eax), c.edi);
            c.esi = get(m, c.ecx, 24)?;
            c.edi = get(m, c.ebp, 0x44)?;
            c.edx = at(ref_offset(c.ebx), c.edi);
            if c.esi != NONE {
                put(m, at(c.edi, ref_offset(c.esi)), 0x38, c.ebx)?;
                c.ebp = m.u32(REFS)?
            }
            c.edi = get(m, c.esp, 24)?;
            put(m, c.edx, 0x34, c.esi)?;
            put(m, c.ecx, 24, c.ebx)?;
            put(m, c.edx, 8, c.eax)?;
        }
        0x2693b5 | 0x2693ca => {
            if pc == 0x2693b5 {
                c.esi = get(m, c.esi, 0x14)?;
                cmp(c, c.esi, NONE);
                if c.esi != NONE {
                    c.edx = m.u32(0x502414)?;
                    c.eax = c.esi;
                    return m.call(c, 0x16ba40, 0x2693ca);
                }
            }
            c.ebp = m.u32(REFS)?;
            c.eax = c.ebx;
            c.edx = c.ebp;
            return m.call(c, 0x16ba40, 0x2693d9);
        }
        0x2693d9 => c.edi = get(m, c.esp, 24)?,
        0x26944e | 0x2694ae => {
            if pc == 0x26944e && c.eax != NONE {
                c.esi = get(m, m.u32(PROPS)?, 0x44)?;
                c.ebx = get(m, c.ebp, 0x44)?;
                c.ecx = at(prop_offset(c.edi), c.esi);
                c.edx = get(m, c.ecx, 24)?;
                c.esi = at(ref_offset(c.eax), c.ebx);
                cmp(c, c.edx, NONE);
                if c.edx != NONE {
                    c.ebp = crate::callback_abi::imul(c, c.edx & 0xffff, 0x3c);
                    put(m, at(c.ebx, c.ebp), 0x38, c.eax)?;
                    c.ebp = m.u32(REFS)?
                }
                put(m, c.esi, 0x34, c.edx)?;
                put(m, c.ecx, 24, c.eax)?;
                c.edx = c.eax;
                c.eax = get(m, c.esp, 0x28)?;
                put(m, c.esi, 8, c.edi)?;
                return m.call(c, 0x26aa40, 0x2694ae);
            }
            c.edi = get(m, c.esp, 28)?;
            return unseen_props(c, m);
        }
        _ => unreachable!(),
    }
    if c.edi != NONE {
        c.ebx = get(m, c.ebp, 0x44)?;
        c.ecx = m.u32(GENERATION)?;
        c.esi = at(ref_offset(c.edi), c.ebx);
        c.eax = get(m, c.esi, 0x2c)?;
        put(m, c.esp, 24, c.eax)?;
        let slot = SEEN + 4 * (get(m, c.esi, 0x20)? & 0xffff);
        let last = m.u32(slot)?;
        cmp(c, last, c.ecx);
        c.ebx = c.edi;
        if last != c.ecx {
            m.set_u32(slot, c.ecx)?
        }
        c.edi = get(m, c.esi, 0x20)?;
        c.eax = get(m, c.esp, 0x24)?;
        return m.call(c, 0x26b120, 0x269352);
    }
    c.eax = m.u32(CLUMPS)?;
    c.ecx = get(m, c.eax, 0x44)?;
    c.edx = get(m, c.esp, 16)?;
    c.edi = get(m, at(c.ecx, c.edx), 20)?;
    unseen_props(c, m)
}
fn unseen_props(c: &mut CpuAbi, m: &mut Guest) -> Step {
    while c.edi != NONE {
        c.ebx = get(m, m.u32(PROPS)?, 0x44)?;
        c.ecx = m.u32(GENERATION)?;
        c.eax = at(prop_offset(c.edi), c.ebx);
        c.edx = get(m, c.eax, 20)?;
        c.eax = get(m, c.eax, 8)? & 0xffff;
        put(m, c.esp, 28, c.edx)?;
        let slot = SEEN + 4 * c.eax;
        let last = m.u32(slot)?;
        cmp(c, last, c.ecx);
        if last != c.ecx {
            m.set_u32(slot, c.ecx)?;
            c.eax = c.edi;
            return m.call(c, 0x26a8d0, 0x26944e);
        }
        c.edi = get(m, c.esp, 28)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.set_u8(GENERATION - 4, 0)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 16);
    m.ret(c, 8)
}
