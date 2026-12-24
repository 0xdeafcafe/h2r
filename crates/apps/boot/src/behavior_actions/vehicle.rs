//! Driving, boarding, vehicle fighting, flight, flipping and obstacle
//! behaviours. `pc` is the entry or a return from a call.

use super::*;

/// `0x1b8d40`: the seat of the unit the driver looks for, or -1.
pub(super) fn driver(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_8d4e => {
            c.ecx = at(c.esp, 4);
            push(c, m, c.ecx)?;
            c.edx = c.eax;
            return m.call(c, 0x1b_8cc0, 0x1b_8d5a);
        }
        0x1b_8d5a => {
            c.ecx = local(c, m, 4)?;
            cmp(c, c.ecx, c.esi);
            let mut found = c.ecx != c.esi;
            if found {
                cmp16(c, c.eax as u16, c.esi as u16);
                found = c.eax as u16 != c.esi as u16;
            }
            if found {
                push(c, m, c.eax)?;
                c.eax = c.ecx;
                return m.call(c, 0x0c_8f60, 0x1b_8d6f);
            }
            c.eax = c.esi;
        }
        0x1b_8d6f => {}
        _ => {
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            c.esi = logic(c, NONE);
            m.set_u32(at(c.esp, 4), c.esi)?;
            return m.call(c, 0x1b_8c80, 0x1b_8d4e);
        }
    }
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x1b8eb0`: EAX the actor, EDI the seat.
pub(super) fn board(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_8ec7 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                return board_fails(c, m);
            }
            c.eax = local(c, m, 0x14)?;
            push(c, m, c.eax)?;
            push(c, m, c.ebp)?;
            c.ebx = c.edi;
            c.eax = c.esi;
            return m.call(c, 0x1b_8d80, 0x1b_8edb);
        }
        0x1b_8edb => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.ecx = m.u32(ACTORS)?;
                c.edx = m.u32(at(c.ecx, 0x44))?;
                c.esi = offset(c, c.esi, ACTOR_STRIDE);
                c.ecx = m.u32(at(at(c.esi, c.edx), 0x18))?;
                c.esi = add(c, c.esi, c.edx);
                cmp(c, c.ecx, NONE);
                if c.ecx != NONE {
                    c.edx = c.edi;
                    c.eax = c.ebp;
                    return m.call(c, 0x0c_8200, 0x1b_8f08);
                }
            }
        }
        0x1b_8f08 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                low8(&mut c.eax, 1);
                c.ebx = pop(c, m)?;
                return m.ret(c, 8);
            }
        }
        _ => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = local(c, m, 12)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            logic(c, 0);
            low8(&mut c.ebx, 0);
            push(c, m, c.edi)?;
            c.eax = c.ebp;
            m.set_u8(at(c.esp, 0x14), 0)?;
            return m.call(c, 0x0c_8f60, 0x1b_8ec7);
        }
    }
    low8(&mut c.eax, m.u8(at(c.esp, 0x10))?);
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

fn board_fails(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1b94c0`.
pub(super) fn patrol_impulse(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    impulse(pc, c, m, [0x1b_94d3, 0x1b_94dd], 0x1b_2ff0, 0x6d)
}

/// `0x1b9500`.
pub(super) fn wander_impulse(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    impulse(pc, c, m, [0x1b_9513, 0x1b_951d], 0x1b_cc90, 0x6b)
}

/// Offers `behaviour` when the vehicle allows it and `wants` does.
fn impulse(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
    [allowed, wanted]: [u32; 2],
    wants: u32,
    behaviour: u32,
) -> Step {
    if pc == allowed {
        test8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            return call(c, m, &[c.edi], wants, wanted);
        }
    } else if pc == wanted {
        test16(c, c.eax as u16);
        if c.eax as i16 > 0 {
            c.edi = pop(c, m)?;
            c.eax = behaviour;
            c.esi = pop(c, m)?;
            return m.ret(c, 8);
        }
    } else {
        push(c, m, c.esi)?;
        c.esi = m.u32(NEXT_DONE)?;
        push(c, m, c.edi)?;
        c.edi = local(c, m, 12)?;
        c.eax = c.edi;
        return m.call(c, 0x1b_9420, allowed);
    }
    c.edi = pop(c, m)?;
    low16(&mut c.eax, c.esi as u16);
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1bba20`: EAX the actor.
pub(super) fn exit_start(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_ba60 {
        c.ecx = m.u32(0x4f_55d0)?;
        low8(&mut c.edx, m.u8(at(c.ecx, 1))?);
        test8(c, c.edx as u8);
        if c.edx as u8 != 0 {
            c.edx = m.u32(ACTORS)?;
            c.ecx = m.u32(at(c.edx, 0x44))?;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            c.eax = add(c, c.eax, c.ecx);
            c.ecx = m.u32(at(c.eax, 0x18))?;
            cmp(c, c.ecx, NONE);
            if c.ecx != NONE {
                c.edx = m.u32(at(c.eax, 0x26c))?;
                let words = [0, NONE, NONE, c.edx, c.ecx, 0x69];
                return call(c, m, &words, 0x20_ba60, 0x1b_ba60);
            }
        }
    }
    m.ret(c, 0)
}

/// `0x1bcc10`.
pub(super) fn fight_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1b_cc46 {
        c.ebx = pop(c, m)?;
        return m.ret(c, 8);
    }
    c.eax = local(c, m, 4)?;
    c.edx = records(m, ACTORS)?;
    c.ecx = c.eax;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    c.ecx = add(c, c.ecx, c.edx);
    let mode = word(m, at(c.ecx, 0x504))?;
    cmp16(c, mode, 2);
    if mode != 2 {
        return m.ret(c, 8);
    }
    c.ecx = m.u32(at(c.ecx, 0x418))?;
    push(c, m, c.ebx)?;
    push(c, m, c.ecx)?;
    logic(c, 0);
    low8(&mut c.ebx, 0);
    m.call(c, 0x26_2800, 0x1b_cc46)
}

/// `0x1bcc90`: whether a position to wander to is found.
pub(super) fn wander_target(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_ccd0 => {
            c.edx = c.esi;
            m.call(c, 0x20_5010, 0x1b_ccd7)
        }
        0x1b_ccd7 => {
            cmp16(c, c.eax as u16, 0xffff);
            if c.eax as u16 != 0xffff {
                c.edi = pop(c, m)?;
                c.eax = 1;
            } else {
                low16(&mut c.eax, c.edi as u16);
                c.edi = pop(c, m)?;
            }
            c.esi = pop(c, m)?;
            c.esp = add(c, c.esp, 0x14);
            m.ret(c, 4)
        }
        _ => {
            c.eax = local(c, m, 4)?;
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            c.eax = offset(c, c.eax, ACTOR_STRIDE);
            c.ecx = m.u32(at(at(c.eax, c.edx), 0x26c))?;
            c.esp = sub(c, c.esp, 0x14);
            c.eax = add(c, c.eax, c.edx);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edx = logic(c, 0);
            c.edi = logic(c, 0);
            cmp(c, c.ecx, NONE);
            low8(&mut c.edx, u8::from(c.ecx != NONE));
            c.esi = at(c.esp, 8);
            push(c, m, c.edx)?;
            low16(&mut c.edx, word(m, at(c.eax, 0x30))?);
            call(c, m, &[5], 0x20_4ec0, 0x1b_ccd0)
        }
    }
}

/// `0x1bcf90`.
pub(super) fn flight_wander_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1b_cfbb {
        c.eax = local(c, m, 8)?;
        increment_word(c, m, at(c.eax, 12))?;
    } else {
        c.eax = local(c, m, 4)?;
        c.edx = records(m, ACTORS)?;
        c.ecx = c.eax;
        c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
        let mode = word(m, at(at(c.ecx, c.edx), 0x504))?;
        cmp16(c, mode, 2);
        if mode == 2 {
            return m.call(c, 0x1f_86a0, 0x1b_cfbb);
        }
    }
    low16(&mut c.eax, word(m, NEXT_STAY)?);
    m.ret(c, 12)
}

/// `inc word ptr [address]`, which keeps CF.
fn increment_word(c: &mut CpuAbi, m: &mut Guest, address: u32) -> Result<(), GuestFault> {
    let value = word(m, address)?;
    let result = value.wrapping_add(1);
    let carry = c.eflags & 1;
    let defined = c.eflags_defined & 1;
    add_flags(c, value.into(), 1);
    // ZF, SF and OF come from the 16-bit result; PF and AF from the low bits.
    c.eflags &= !0x8c1;
    c.eflags |= carry
        | u32::from(result == 0) << 6
        | u32::from(result >> 15) << 7
        | u32::from(result == 0x8000) << 11;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    set_word(m, address, result)
}

/// `0x1bd350`.
pub(super) fn ready_decide(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_d37f => {
            push(c, m, c.edi)?;
            c.ebx = c.eax;
            m.call(c, 0x1f_4280, 0x1b_d387)
        }
        0x1b_d387 => {
            let unit = m.u32(at(c.esi, 0x338))?;
            cmp(c, unit, NONE);
            low16(&mut c.eax, c.ebx as u16);
            if unit != NONE {
                set_word(m, at(c.esi, 0x41c), 4)?;
                set_word(m, at(c.esi, 0x420), 2)?;
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            m.ret(c, 12)
        }
        _ => {
            c.eax = m.u32(ACTORS)?;
            c.ecx = m.u32(at(c.eax, 0x44))?;
            c.edx = local(c, m, 8)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = local(c, m, 0x10)?;
            c.esi = c.edi;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.esi = add(c, c.esi, c.ecx);
            c.ecx = local(c, m, 0x18)?;
            call(c, m, &[c.ecx, c.edx, c.edi], 0x1a_79e0, 0x1b_d37f)
        }
    }
}

/// `0x1bda60`: waits for the whole crew before flipping.
pub(super) fn flip_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut flipped = false;
    if pc == 0x1b_daa9 {
        test8(c, c.eax as u8);
        flipped = c.eax as u8 != 0;
    } else {
        c.ecx = local(c, m, 8)?;
        c.eax = m.u32(JOINTS)?;
        c.edx = m.u32(at(c.eax, 0x44))?;
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.ecx, 0x10))?;
        c.esi = offset(c, c.esi, 0xbc);
        c.eax = m.u32(at(at(c.esi, c.edx), 0x80))?;
        c.esi = add(c, c.esi, c.edx);
        cmp(c, c.eax, NONE);
        push(c, m, c.edi)?;
        c.edi = m.u32(NEXT_STAY)?;
        if c.eax != NONE {
            let prop = m.u32(at(c.ecx, 0x20))?;
            cmp(c, prop, NONE);
            if prop != NONE {
                low16(&mut c.ecx, word(m, at(c.esi, 0x7c))?);
                let needed = word(m, at(c.esi, 0x86))?;
                cmp16(c, c.ecx as u16, needed);
                if c.ecx as u16 as i16 >= needed as i16 {
                    return m.call(c, 0x0f_5dc0, 0x1b_daa9);
                }
            }
        }
    }
    if flipped {
        low16(&mut c.eax, c.edi as u16);
        c.edi = pop(c, m)?;
    } else {
        low16(&mut c.eax, word(m, NEXT_DONE)?);
        c.edi = pop(c, m)?;
        set_word(m, at(c.esi, 2), 2)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1be0b0`.
pub(super) fn destroy_obstacle_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_e0e3 {
        c.eax = local(c, m, 4)?;
        c.ecx = m.u32(ACTORS)?;
        c.edx = c.eax;
        c.edx = offset(c, c.edx, ACTOR_STRIDE);
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.ecx, 0x44))?;
        c.ecx = m.u32(0x47_0fa0)?;
        let current = m.u32(at(at(c.edx, c.esi), 0x418))?;
        cmp(c, current, c.ecx);
        c.esi = pop(c, m)?;
        if current != c.ecx {
            return call(c, m, &[c.ecx, c.eax], 0x26_28f0, 0x1b_e0e3);
        }
    }
    low8(&mut c.eax, 1);
    m.ret(c, 8)
}

/// `0x1be0f0`.
pub(super) fn destroy_obstacle_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_e101 {
        return ask_next(c, m, 0x1b_e040, 0x1b_e101);
    }
    let answer = c.eax as u16;
    test16(c, answer);
    answer_next(c, m, answer != 0)
}

/// `0x1be340`.
pub(super) fn destroy_cover_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1b_e351 {
        return ask_next(c, m, 0x1b_e2b0, 0x1b_e351);
    }
    let answer = c.eax as u16;
    test16(c, answer);
    answer_next(c, m, answer as i16 > 0)
}

fn ask_next(c: &mut CpuAbi, m: &mut Guest, target: u32, resume: u32) -> Step {
    c.eax = local(c, m, 4)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(NEXT_DONE)?;
    call(c, m, &[c.eax], target, resume)
}

fn answer_next(c: &mut CpuAbi, m: &mut Guest, stay: bool) -> Step {
    low16(&mut c.eax, word(m, NEXT_STAY)?);
    if !stay {
        low16(&mut c.eax, c.esi as u16);
    }
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1be1e0`: aims at the obstacle's object, or keeps firing at it.
pub(super) fn destroy_obstacle_control(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = local(c, m, 4)?;
    c.ecx = m.u32(ACTORS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = offset(c, c.eax, ACTOR_STRIDE);
    c.eax = add(c, c.eax, c.edx);
    c.edx = local(c, m, 8)?;
    low8(&mut c.ecx, m.u8(at(c.edx, 12))?);
    test8(c, c.ecx as u8);
    if c.ecx as u8 == 0 {
        c.ecx = m.u32(at(c.eax, 0x5ac))?;
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            set_word(m, at(c.eax, 0x41c), 2)?;
            set_word(m, at(c.eax, 0x420), 6)?;
            m.set_u32(at(c.eax, 0x424), c.ecx)?;
        }
        return m.ret(c, 8);
    }
    c.edx = m.u32(at(c.eax, 0x5ac))?;
    cmp(c, c.edx, NONE);
    push(c, m, c.ebx)?;
    low8(&mut c.ebx, 1);
    m.set_u8(at(c.eax, 0x480), 1)?;
    if c.edx != NONE {
        push(c, m, c.esi)?;
        c.esi = records(m, OBJECTS)?;
        c.ecx = c.edx;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = c.ecx.wrapping_mul(3);
        c.ecx = m.u32(at(at(c.esi, c.ecx.wrapping_mul(4)), 8))?;
        push(c, m, c.edi)?;
        c.ecx = add(c, c.ecx, 0x30);
        for field in [0x488, 0x48c, 0x4a0] {
            m.set_u8(at(c.eax, field), 1)?;
        }
        c.edi = m.u32(c.ecx)?;
        c.esi = at(c.eax, 0x490);
        m.set_u32(c.esi, c.edi)?;
        c.edi = m.u32(at(c.ecx, 4))?;
        m.set_u32(at(c.esi, 4), c.edi)?;
        c.ecx = m.u32(at(c.ecx, 8))?;
        c.edi = pop(c, m)?;
        m.set_u32(at(c.esi, 8), c.ecx)?;
        set_word(m, at(c.eax, 0x49c), 0xffff)?;
        set_word(m, at(c.eax, 0x41c), 4)?;
        set_word(m, at(c.eax, 0x420), 6)?;
        m.set_u32(at(c.eax, 0x424), c.edx)?;
        c.esi = pop(c, m)?;
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1be630`.
pub(super) fn leap_on_cover_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1b_e67b => {
            let found = m.u32(c.ebp)?;
            cmp(c, found, NONE);
            if found != NONE {
                c.eax = m.u32(at(c.esi, 0x348))?;
                m.set_u32(at(c.edi, 0x10), c.eax)?;
                c.eax = c.ebx;
                return m.call(c, 0x1f_86a0, 0x1b_e691);
            }
            c.edi = pop(c, m)?;
            logic(c, 0);
            low8(&mut c.eax, 0);
            c.ebp = pop(c, m)?;
        }
        0x1b_e691 => {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.esi = pop(c, m)?;
            low8(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            return m.ret(c, 8);
        }
        _ => {
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            push(c, m, c.ebx)?;
            c.ebx = local(c, m, 8)?;
            push(c, m, c.esi)?;
            c.esi = c.ebx;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.ecx = m.u32(at(at(c.esi, c.edx), 0x338))?;
            c.esi = add(c, c.esi, c.edx);
            logic(c, 0);
            low8(&mut c.eax, 0);
            cmp(c, c.ecx, NONE);
            if c.ecx != NONE {
                c.ecx = m.u32(at(c.esi, 0x348))?;
                cmp(c, c.ecx, NONE);
                if c.ecx != NONE {
                    push(c, m, c.ebp)?;
                    push(c, m, c.edi)?;
                    c.edi = local(c, m, 0x18)?;
                    c.edx = at(c.edi, 0x18);
                    push(c, m, c.edx)?;
                    c.ebp = at(c.edi, 0x14);
                    return call(c, m, &[c.ebp], 0x26_bfa0, 0x1b_e67b);
                }
            }
        }
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}
