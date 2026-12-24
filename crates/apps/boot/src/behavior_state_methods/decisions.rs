use super::*;

/// A valid index must refer to an enabled descriptor with all requested
/// flags. The three callers expose different registers at the next call.
pub(super) fn enabled(
    c: &mut CpuAbi,
    m: &Guest,
    id: u16,
    result: bool,
) -> Result<Option<u32>, GuestFault> {
    test16(c, id);
    if (id as i16) < 0 {
        return Ok(None);
    }
    cmp16(c, id, BEHAVIOR_COUNT as u16);
    if u32::from(id) >= BEHAVIOR_COUNT {
        return Ok(None);
    }
    let disabled = m.u32(DISABLED)?;
    let index = u32::from(id);
    if result {
        c.edx = index;
    } else {
        c.eax = index;
    }
    let descriptor = get(m, BEHAVIORS, 4 * index)?;
    if result {
        c.ecx = descriptor;
    }
    let kind = get(m, descriptor, 8)?;
    if !result {
        c.ecx = kind;
    }
    cmp(c, kind, disabled);
    if kind == disabled {
        return Ok(None);
    }
    c.ecx = m.u32(REQUIRED)?;
    let matching = get(m, descriptor, 4)? & c.ecx;
    cmp(c, matching, c.ecx);
    if matching != c.ecx {
        return Ok(None);
    }
    c.ecx = index & 31;
    if result {
        c.edx = index >> 5;
    } else {
        c.eax = index >> 5;
    }
    let active = get(m, ENABLED, 4 * (index >> 5))? & (1 << c.ecx);
    logic(c, active);
    Ok((active != 0).then_some(descriptor))
}

fn child_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 20)
}

/// Accept a cooldown of -1 unconditionally or -2 on this state's first tick.
/// Other nonnegative indices select one of fourteen per-actor timers.
fn evaluate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(ACTORS)?;
    c.ecx = get(m, c.eax, 0x44)?;
    let timer = get16(m, c.ebp, 4)?;
    low16(&mut c.eax, timer);
    c.esi = add(c, actor_offset(c.ebx), c.ecx);
    c.ecx = m.u32(GAME_TIME)?;
    let first = timer == 0xfffe && get(m, get(m, c.esp, 0x20)?, 8)? == get(m, c.ecx, 8)?;
    if timer != 0xffff && !first {
        test16(c, timer);
        if (timer as i16) < 0 {
            return child_return(c, m);
        }
        cmp16(c, timer, 14);
        if timer >= 14 {
            return child_return(c, m);
        }
        c.eax = get(m, c.esi, 0x1e8 + 4 * u32::from(timer))?;
        if c.eax != NONE {
            c.ecx = sub(c, get(m, c.ecx, 8)?, c.eax);
            c.eax = m.u32(GAME_TIME)?;
            if !scalar(c, 0x1a_7518, SseOp::Cvtsi2ss, c.ecx)
                || !scalar(c, 0x1a_751c, SseOp::MulSs, get(m, c.eax, 4)?)
                || !scalar(c, 0x1a_7521, SseOp::Comiss, get(m, c.ebp, 8)?)
            {
                return Ok(TransferAbi::fault(0));
            }
            if c.eflags & 0x41 != 0 {
                return child_return(c, m);
            }
        }
    }
    let kind = get16(m, c.edi, 2)?;
    cmp16(c, kind, 0);
    if kind == 0 {
        c.ecx = get(m, c.esp, 0x24)?;
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        return m.call(c, get(m, c.edi, 0x10)?, 0x1a_753b);
    }
    c.ecx = get(m, c.esp, 0x18)?;
    put16(m, c.ecx, 0, c.edx as u16)?;
    c.eax = get(m, c.edi, 0x10)?;
    logic(c, c.eax);
    if c.eax != 0 {
        return call(c, m, &[c.ebx], c.eax, 0x1a_75a7);
    }
    c.eax = get(m, c.esp, 0x1c)?;
    put16(m, c.eax, 0, 0)?;
    record_tick(c, m)
}

fn record_tick(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let timer = get16(m, c.ebp, 4)?;
    low16(&mut c.eax, timer);
    test16(c, timer);
    if timer as i16 >= 0 {
        cmp16(c, timer, 14);
        if timer < 14 {
            c.edx = m.u32(GAME_TIME)?;
            c.ecx = u32::from(timer);
            c.eax = get(m, c.edx, 8)?;
            put(m, c.esi, 0x1e8 + 4 * c.ecx, c.eax)?;
        }
    }
    child_return(c, m)
}

pub(super) fn test_child(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_753b => {
            // An impulse returns another behaviour, subject to the same gates.
            if enabled(c, m, c.eax as u16, true)?.is_some() {
                c.edx = get(m, c.esp, 0x18)?;
                put16(m, c.edx, 0, c.eax as u16)?;
                c.eax = get(m, c.esp, 0x1c)?;
                put16(m, c.eax, 0, 3)?;
            }
        }
        0x1a_75a7 => {
            c.edx = get(m, c.esp, 0x1c)?;
            put16(m, c.edx, 0, c.eax as u16)?;
        }
        _ => {
            c.ecx = get(m, c.esp, 12)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 12)?;
            let id = get16(m, c.ebp, 0)?;
            low16(&mut c.edx, id);
            c.ebx = c.eax;
            c.eax = get(m, c.esp, 16)?;
            put16(m, c.eax, 0, 0xffff)?;
            put16(m, c.ecx, 0, 0)?;
            if u32::from(id) >= BEHAVIOR_COUNT {
                test16(c, id);
                if id as i16 >= 0 {
                    cmp16(c, id, BEHAVIOR_COUNT as u16)
                }
                c.ebp = pop(c, m)?;
                c.ebx = pop(c, m)?;
                return m.ret(c, 20);
            }
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            let Some(descriptor) = enabled(c, m, id, false)? else {
                return child_return(c, m);
            };
            c.edi = descriptor;
            return evaluate(c, m);
        }
    }
    record_tick(c, m)
}

/// Start by asking the running child. Depth is in DX for sequential and
/// on the stack for prioritized.
fn running(c: &mut CpuAbi, m: &mut Guest, sequential: bool) -> Step {
    let actor = if sequential {
        c.esp = sub(c, c.esp, 8);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = get(m, c.esp, 0x14)?;
        c.ebp
    } else {
        push(c, m, c.ecx)?;
        c.edx = get(m, c.esp, 0xc)?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = get(m, c.esp, 0x10)?;
        c.esi
    };
    c.ecx = sx(c.edx as u16) << 6;
    c.eax = add(c, actor_offset(actor), c.ecx);
    c.ecx = get(m, m.u32(ACTORS)?, 0x44)?;
    let state = at(at(c.eax, c.ecx), 0x90);
    if sequential {
        push(c, m, c.esi)?;
        low16(&mut c.esi, get16(m, state, 4)?);
    }
    push(c, m, c.edi)?;
    c.edi = state;
    let (parent, output, count, resume) = if sequential {
        (0x20, 0x1c, 0x1c, 0x1a_77f8)
    } else {
        (0x1c, 0x14, 0x18, 0x1a_7a29)
    };
    c.ecx = get(m, c.esp, parent)?;
    c.eax = at(c.esp, output);
    push(c, m, c.eax)?;
    push(c, m, c.ecx)?;
    push(c, m, actor)?;
    put(m, c.esp, count, 0)?;
    if sequential {
        put(m, c.esp, 0x20, NONE)?
    }
    m.call(c, 0x1a_7030, resume)
}

fn child_list(
    c: &mut CpuAbi,
    m: &mut Guest,
    actor: u32,
    count: u32,
    flag: u32,
    resume: u32,
) -> Step {
    c.ecx = logic(c, 0);
    c.ecx = get16(m, c.edi, 0)?.into();
    c.edx = at(c.esp, count);
    let out = at(c.esp, flag);
    c.eax = actor;
    call(c, m, &[c.edx, out, c.ecx], 0x1a_73c0, resume)
}

pub(super) fn sequential(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_77a0 => return running(c, m, true),
        0x1a_77f8 => {
            c.ebx = c.eax;
            if c.ebx as u16 == get16(m, NEXT_FAIL, 0)? {
                low16(&mut c.eax, get16(m, NEXT_DONE, 0)?);
            } else if c.ebx as u16 == get16(m, NEXT_DONE, 0)? {
                return child_list(c, m, c.ebp, 0x10, 0x1c, 0x1a_7833);
            }
        }
        _ => {
            if pc == 0x1a_7833 {
                c.edx = sx(get16(m, c.esp, 0x10)?).wrapping_sub(1);
                c.ecx = sx(c.esi as u16);
                if (c.ecx as i32) < (c.edx as i32) {
                    let started = c.esi as u16 != 0xffff;
                    if !started {
                        c.ecx = 0;
                    }
                    c.edx = at(c.esp, 0x14);
                    push(c, m, c.edx)?;
                    c.edx = at(c.esp, 0x24);
                    push(c, m, c.edx)?;
                    cmp16(c, c.esi as u16, 0xffff);
                    low8(&mut c.edx, started.into());
                    push(c, m, c.edx)?;
                    c.edx = get(m, c.esp, 0x28)?;
                    push(c, m, c.edx)?;
                    c.edx = get(m, c.esp, 0x30)?;
                    push(c, m, NONE)?;
                    push(c, m, c.edx)?;
                    c.edx = get(m, c.esp, 0x28)?;
                    return call(
                        c,
                        m,
                        &[c.edi, c.edx, c.ecx, c.eax, c.ebp],
                        0x1a_75f0,
                        0x1a_7878,
                    );
                }
            } else {
                c.ebx = c.eax
            }
            if c.ebx as u16 != get16(m, NEXT_DONE, 0)? {
                let chosen = get16(m, c.esp, 0x14)?;
                put16(m, c.edi, 4, chosen)?
            }
            low16(&mut c.eax, c.ebx as u16);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 8)
}

pub(super) fn prioritized(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_79e0 => return running(c, m, false),
        0x1a_7a29 => {
            c.ebx = c.eax;
            let fail = get16(m, NEXT_FAIL, 0)?;
            cmp16(c, c.ebx as u16, fail);
            if c.ebx as u16 != fail {
                return child_list(c, m, c.esi, 0xc, 0x18, 0x1a_7a58);
            }
            low16(&mut c.eax, get16(m, NEXT_DONE, 0)?);
        }
        0x1a_7a58 => {
            c.edx = get(m, c.esp, 0x14)?;
            cmp16(c, c.edx as u16, 0xffff);
            if c.edx as u16 == 0xffff {
                c.ecx = get(m, c.esp, 0xc)?;
            } else {
                low16(&mut c.ecx, get16(m, c.edi, 4)?)
            }
            push(c, m, c.ebp)?;
            c.ebp = at(c.esp, 0x18);
            push(c, m, c.ebp)?;
            c.ebp = at(c.esp, 0x24);
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x24)?;
            push(c, m, 0)?;
            push(c, m, c.ebp)?;
            push(c, m, c.edx)?;
            c.edx = get(m, c.esp, 0x34)?;
            return call(
                c,
                m,
                &[c.edx, c.edi, c.ecx, 0, c.eax, c.esi],
                0x1a_75f0,
                0x1a_7a8f,
            );
        }
        _ => {
            let done = get16(m, NEXT_DONE, 0)?;
            let desire = get16(m, c.esp, 0x20)?;
            low16(&mut c.ecx, desire);
            c.ebp = pop(c, m)?;
            let idle = c.ebx as u16 == done;
            if idle {
                test16(c, desire)
            }
            if !idle || desire as i16 <= 0 {
                cmp16(c, desire, 1)
            }
            if desire as i16 > if idle { 0 } else { 1 } {
                low16(&mut c.ecx, get16(m, c.esp, 0x14)?);
                put16(m, c.edi, 4, c.ecx as u16)?;
            } else {
                low16(&mut c.eax, c.ebx as u16)
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 12)
}
