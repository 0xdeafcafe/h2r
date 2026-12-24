//! Formation, guard, obey, post-combat and pre-search behaviours. `pc` is the
//! entry or a return from a call.

use super::*;

/// `0x1b0cd0`, formation, and `0x1bd850`, flip: wants to run (3) while an
/// actor of `KIND` answers the query. `RESUME` is the call's return.
pub(super) fn actor_query<const KIND: u16, const RESUME: u32>(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Step {
    if pc != RESUME {
        c.esp = sub(c, c.esp, 8);
        c.eax = local(c, m, 12)?;
        push(c, m, c.esi)?;
        c.ecx = at(c.esp, 4);
        c.esi = logic(c, 0);
        m.set_u32(at(c.esp, 4), c.eax)?;
        set_word(m, at(c.esp, 10), KIND)?;
        set_word(m, at(c.esp, 8), 0xffff)?;
        return m.call(c, ACTOR_QUERY, RESUME);
    }
    logic(c, c.eax);
    if c.eax != 0 {
        c.eax = 3;
    } else {
        low16(&mut c.eax, c.esi as u16);
    }
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 4)
}

/// `0x1b10e0`: CX and EDX are the callee's arguments.
pub(super) fn formation_position_index(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_10e9 {
        push(c, m, c.esi)?;
        c.esi = logic(c, NONE);
        return m.call(c, 0x1b_1080, 0x1b_10e9);
    }
    logic(c, c.eax);
    let index = if c.eax != 0 {
        word(m, at(c.eax, 0x1c))?
    } else {
        c.esi as u16
    };
    low16(&mut c.eax, index);
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x1b21f0`: picks the guard's movement modes from its firing reference and
/// squad.
pub(super) fn guard_control(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = local(c, m, 4)?;
    c.eax = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.eax, 0x44))?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    push(c, m, c.ebx)?;
    c.ecx = add(c, c.ecx, c.edx);
    c.ebx = 1;
    let count = word(m, at(c.ecx, 0x86))?;
    cmp16(c, count, 1);
    let mut held = false;
    if count as i16 > 1 {
        c.eax = m.u32(at(c.ecx, 0x338))?;
        cmp(c, c.eax, NONE);
        held = c.eax != NONE;
    }
    if held {
        c.edx = m.u32(REFS)?;
        c.eax = offset(c, c.eax, REF_STRIDE);
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.edx, 0x44))?;
        low16(&mut c.edx, word(m, at(at(c.eax, c.esi), 0x24))?);
        c.eax = add(c, c.eax, c.esi);
        let kind = c.edx as u16;
        cmp16(c, kind, 1);
        c.esi = 2;
        if kind as i16 >= 1 {
            cmp16(c, kind, 2);
            if kind as i16 <= 2 {
                set_word(m, at(c.ecx, 0x420), 2)?;
                c.esi = pop(c, m)?;
                m.set_u8(at(c.ecx, 0x488), 1)?;
                set_word(m, at(c.ecx, 0x41c), 3)?;
                c.ebx = pop(c, m)?;
                return m.ret(c, 8);
            }
        }
        if squad_holds(c, m)? {
            set_word(m, at(c.ecx, 0x41c), 2)?;
            set_word(m, at(c.ecx, 0x420), 2)?;
        }
        c.esi = pop(c, m)?;
    }
    m.set_u8(at(c.ecx, 0x484), c.ebx as u8)?;
    m.set_u8(at(c.ecx, 0x4a1), c.ebx as u8)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// The squad tests from `0x1b226f`, EAX the reference.
fn squad_holds(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.eax = m.u32(at(c.eax, 0x14))?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return Ok(false);
    }
    c.edx = m.u32(SQUADS)?;
    c.eax = offset(c, c.eax, 0x124);
    let records = m.u32(at(c.edx, 0x44))?;
    c.eax = add(c, c.eax, records);
    if c.eax == 0 {
        return Ok(false);
    }
    c.eax = add(c, c.eax, 0x70);
    if c.eax == 0 {
        return Ok(false);
    }
    let strength = word(m, c.eax)?;
    cmp16(c, strength, 5);
    if strength as i16 >= 5 {
        return Ok(true);
    }
    for field in [0x69, 0x4c] {
        low8(&mut c.edx, m.u8(at(c.eax, field))?);
        test8(c, c.edx as u8);
        if c.edx as u8 == 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `0x1b2e00`.
pub(super) fn obey_deactivate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_2e3c {
        c.ecx = local(c, m, 4)?;
        c.edx = m.u32(ACTORS)?;
        c.eax = c.ecx;
        c.eax = offset(c, c.eax, ACTOR_STRIDE);
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.edx, 0x44))?;
        c.edx = local(c, m, 0x10)?;
        low8(&mut c.ebx, m.u8(at(c.edx, 0x11))?);
        c.eax = add(c, c.eax, c.esi);
        c.esi = pop(c, m)?;
        let kept = c.ebx as u8;
        test8(c, kept);
        c.ebx = pop(c, m)?;
        if kept == 0 {
            c.eax = m.u32(at(c.eax, 0x85c))?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                return call(c, m, &[c.ecx], 0x25_8b20, 0x1b_2e3c);
            }
        }
    }
    m.ret(c, 8)
}

/// `0x1b3820`.
pub(super) fn post_combat_next_notify(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_3837 => {
            c.esi = c.eax;
            let stay = word(m, NEXT_STAY)?;
            cmp16(c, c.esi as u16, stay);
            if c.esi as u16 == stay {
                c.edx = m.u32(ACTORS)?;
                c.eax = m.u32(at(c.ebx, 12))?;
                c.edx = m.u32(at(c.edx, 0x44))?;
                c.ecx = c.edi;
                c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
                let unit = m.u32(at(at(c.ecx, c.edx), 0x338))?;
                cmp(c, unit, c.eax);
                if unit != c.eax {
                    cmp(c, c.eax, NONE);
                    if c.eax != NONE {
                        return call(c, m, &[c.edi], 0x26_7770, 0x1b_3870);
                    }
                }
            }
        }
        0x1b_3870 => {}
        _ => {
            c.eax = local(c, m, 12)?;
            push(c, m, c.ebx)?;
            c.ebx = local(c, m, 12)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = local(c, m, 0x10)?;
            return call(c, m, &[c.eax, c.ebx, c.edi], 0x1b_3590, 0x1b_3837);
        }
    }
    c.edi = pop(c, m)?;
    low16(&mut c.eax, c.esi as u16);
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1b3e20`.
pub(super) fn postcombat_decide(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_3e4f {
        c.eax = local(c, m, 4)?;
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        push(c, m, c.edi)?;
        c.edi = local(c, m, 0x10)?;
        c.esi = add(c, c.esi, c.edx);
        c.edx = local(c, m, 0x14)?;
        return call(c, m, &[c.edx, c.edi, c.eax], 0x1a_79e0, 0x1b_3e4f);
    }
    if postcombat_done(c, m)? {
        low16(&mut c.eax, word(m, NEXT_DONE)?);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

fn postcombat_done(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.ecx = m.u32(at(c.esi, 0x7c))?;
    cmp(c, c.ecx, NONE);
    if c.ecx == NONE {
        return Ok(false);
    }
    c.edx = records(m, CLUMPS)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = c.ecx.wrapping_mul(5);
    c.ecx = shl(c, c.ecx, 4);
    let state = word(m, at(at(c.ecx, c.edx), 0x26))?;
    cmp16(c, state, 1);
    if state == 1 {
        return Ok(false);
    }
    c.ecx = sx(c.edi as u16);
    c.ecx = shl(c, c.ecx, 6);
    c.ecx = add(c, c.ecx, c.esi);
    let slot = word(m, at(c.ecx, 0x94))?;
    cmp16(c, slot, 0xffff);
    if slot == 0xffff {
        return Ok(true);
    }
    let kind = word(m, at(c.ecx, 0xd0))?;
    cmp16(c, kind, 5);
    Ok(kind == 5)
}

/// `0x1b3f60`: asks a friend to answer before moving on.
pub(super) fn postcombat_wait_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1b_3fc5 {
        low16(&mut c.eax, word(m, NEXT_DONE)?);
    } else {
        c.eax = m.u32(NEXT_STAY)?;
        push(c, m, c.esi)?;
        c.esi = local(c, m, 12)?;
        low8(&mut c.ecx, m.u8(at(c.esi, 12))?);
        test8(c, c.ecx as u8);
        let mut answered = false;
        if c.ecx as u8 != 0 {
            let friend = m.u32(at(c.esi, 0x10))?;
            cmp(c, friend, NONE);
            answered = friend == NONE;
        }
        if answered {
            low16(&mut c.eax, word(m, NEXT_DONE)?);
        } else {
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            c.ecx = local(c, m, 8)?;
            push(c, m, c.edi)?;
            c.edi = c.ecx;
            c.edi = offset(c, c.edi, ACTOR_STRIDE);
            let mode = word(m, at(at(c.edi, c.edx), 0x504))?;
            cmp16(c, mode, 2);
            c.edi = pop(c, m)?;
            if mode == 2 {
                c.eax = m.u32(at(c.esi, 0x10))?;
                cmp(c, c.eax, NONE);
                if c.eax == NONE {
                    low16(&mut c.eax, word(m, NEXT_DONE)?);
                } else {
                    c.eax = offset(c, c.eax, ACTOR_STRIDE);
                    c.edx = m.u32(at(at(c.eax, c.edx), 0x18))?;
                    let words = [NONE, c.edx];
                    c.edx = logic(c, 0);
                    c.eax = 0x63;
                    return call(c, m, &words, 0x1f_b7e0, 0x1b_3fc5);
                }
            }
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1b4d10`.
pub(super) fn presearch_decide(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_4d57 => {
            low8(&mut c.ecx, m.u8(at(c.eax, 0x6d))?);
            test8(c, c.ecx as u8);
            c.edx = local(c, m, 0x10)?;
            if c.ecx as u8 != 0 {
                m.set_u8(at(c.eax, 0x6d), 0)?;
                c.eax = sx(c.edx as u16);
                c.eax = shl(c, c.eax, 6);
                set_word(m, at(at(c.eax, c.esi), 0x94), 0xffff)?;
            }
            c.ecx = local(c, m, 0x14)?;
            return call(c, m, &[c.ecx, c.edi], 0x1a_77a0, 0x1b_4d81);
        }
        0x1b_4d81 => {}
        _ => {
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            c.eax = m.u32(NEXT_DONE)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = local(c, m, 12)?;
            c.esi = c.edi;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.ecx = m.u32(at(at(c.esi, c.edx), 0x338))?;
            c.esi = add(c, c.esi, c.edx);
            cmp(c, c.ecx, NONE);
            set_word(m, at(c.esi, 0x41c), 3)?;
            set_word(m, at(c.esi, 0x420), 2)?;
            if c.ecx != NONE {
                return m.call(c, 0x25_d700, 0x1b_4d57);
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 16)
}
