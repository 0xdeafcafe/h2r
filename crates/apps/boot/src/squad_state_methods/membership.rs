use super::*;

const HEAD: u32 = 0x68;
const NEXT: u32 = 0x20;
const MEMBER_OF: u32 = 0x30;
const PREVIOUS: u32 = 0x34;

pub(super) fn actor_iterator(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.edx = m.u32(AI)?;
    push(c, m, c.ebx)?;
    byte(&mut c.ebx, m.u8(at(c.edx, 1))?);
    let enabled = flags8(c, c.ebx as u8);
    c.ebx = pop(c, m)?;
    if enabled {
        let loose = equal(c, c.eax, NONE);
        m.set_u32(c.ecx, c.eax)?;
        m.set_u32(at(c.ecx, 4), NONE)?;
        if loose {
            c.eax = m.u32(at(c.edx, 0x14))?;
        } else {
            c.edx = m.u32(SQUADS)?;
            c.edx = m.u32(at(c.edx, 0x44))?;
            c.eax = offset(c, c.eax, SQUAD);
            c.eax = m.u32(at(at(c.eax, c.edx), HEAD))?;
        }
        m.set_u32(at(c.ecx, 8), c.eax)?;
    }
    m.ret(c, 0)
}

/// EDI actor. The stack flag keeps the count when moving members.
pub(super) fn detach(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x203ed0 {
        c.eax = m.u32(AI)?;
        byte(&mut c.ecx, m.u8(at(c.eax, 1))?);
        if !flags8(c, c.ecx as u8) {
            return m.ret(c, 4);
        }
        c.ecx = m.u32(ACTORS)?;
        push(c, m, c.ebx)?;
        c.ebx = m.u32(at(c.ecx, 0x44))?;
        c.ecx = offset(c, c.edi, ACTOR);
        c.eax = m.u32(at(at(c.ecx, c.ebx), MEMBER_OF))?;
        c.ecx = add(c, c.ecx, c.ebx);
        if equal(c, c.eax, NONE) {
            c.ebx = pop(c, m)?;
            return m.ret(c, 4);
        }
        c.edx = m.u32(SQUADS)?;
        c.eax = offset(c, c.eax, SQUAD);
        push(c, m, c.esi)?;
        c.eax = add(c, c.eax, m.u32(at(c.edx, 0x44))?);
        c.edx = m.u32(at(c.eax, HEAD))?;
        c.esi = at(c.eax, HEAD);
    }
    let mut budget = WALK;
    while !equal(c, c.edx, c.edi) {
        if budget == 0 {
            return Ok(TransferAbi::resume(0x203f20));
        }
        budget -= 1;
        c.edx = offset(c, c.edx, ACTOR);
        c.esi = at(at(c.edx, c.ebx), NEXT);
        c.edx = m.u32(c.esi)?;
    }
    c.edx = m.u32(at(c.ecx, NEXT))?;
    m.set_u32(c.esi, c.edx)?;
    byte(&mut c.edx, m.u8(at(c.esp, 12))?);
    let keep_count = flags8(c, c.edx as u8);
    c.esi = pop(c, m)?;
    if !keep_count {
        let count = word(m, at(c.eax, 8))?;
        set_word(m, at(c.eax, 8), count.wrapping_sub(1))?;
        let flags = (c.eflags & 1, c.eflags_defined & 1);
        sub_flags(c, count, 1, 16);
        c.eflags = c.eflags & !1 | flags.0;
        c.eflags_defined = c.eflags_defined & !1 | flags.1;
    }
    m.set_u32(at(c.ecx, NEXT), NONE)?;
    m.set_u32(at(c.ecx, MEMBER_OF), NONE)?;
    let dirty = m.u8(at(c.eax, 3))? | 1;
    m.set_u8(at(c.eax, 3), dirty)?;
    flags8(c, dirty);
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn attach_loose(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x203f60 {
        c.edx = m.u32(AI)?;
        if !low(c, m.u8(at(c.edx, 1))?) {
            return m.ret(c, 0);
        }
        c.eax = offset(c, c.ecx, ACTOR);
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(ACTORS)?;
        c.ebx = m.u32(at(c.esi, 0x44))?;
        c.esi = m.u32(at(c.edx, 0x14))?;
        c.eax = add(c, c.eax, c.ebx);
        m.set_u32(at(c.eax, NEXT), c.esi)?;
        m.set_u32(at(c.edx, 0x14), c.ecx)?;
        c.edx = m.u32(CLOCK)?;
        m.set_u8(at(c.eax, 10), 1)?;
        c.edx = m.u32(at(c.edx, 8))?;
        push(c, m, c.ecx)?;
        byte(&mut c.ebx, 0);
        logic_flags(c, 0);
        m.set_u32(at(c.eax, 0x14), c.edx)?;
        return m.call(c, 0x1e22d0, 0x203fa8);
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn detach_loose(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x203fb0 {
        c.ecx = m.u32(AI)?;
        if !low(c, m.u8(at(c.ecx, 1))?) {
            return m.ret(c, 0);
        }
        c.eax = m.u32(ACTORS)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(at(c.eax, 0x44))?;
        c.eax = offset(c, c.edi, ACTOR);
        c.edx = at(c.ecx, 0x14);
        c.ecx = m.u32(c.edx)?;
        c.eax = add(c, c.eax, c.esi);
    }
    let mut budget = WALK;
    while !equal(c, c.ecx, c.edi) {
        if budget == 0 {
            return Ok(TransferAbi::resume(0x203fe0));
        }
        budget -= 1;
        c.ecx = offset(c, c.ecx, ACTOR);
        c.edx = at(at(c.ecx, c.esi), NEXT);
        c.ecx = m.u32(c.edx)?;
    }
    c.ecx = m.u32(at(c.eax, NEXT))?;
    m.set_u32(c.edx, c.ecx)?;
    m.set_u8(at(c.eax, 10), 0)?;
    m.set_u32(at(c.eax, NEXT), NONE)?;
    m.set_u8(at(c.eax, 11), 0)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Only the current structure BSP may activate. Save the next handle
/// before calling the actor, which can leave the squad during activation.
pub(super) fn activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x203bf0 {
        reserve(c, 12);
        c.ecx = m.u32(SQUADS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(sp(c, 20))?;
        c.eax = offset(c, c.ebp, SQUAD);
        push(c, m, c.esi)?;
        c.esi = at(c.eax, c.edx);
        half(&mut c.eax, word(m, at(c.esi, 0x7e))?);
        let bsp = word(m, BSP)?;
        sub_flags(c, c.eax, bsp, 16);
        m.set_u32(sp(c, 24), c.esi)?;
        if c.eax as u16 != bsp as u16 {
            return activated(c, m);
        }
        low(c, m.u8(at(c.esi, 2))?);
        if (c.eax as i8) >= 0 {
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            c.eax = c.ebp;
            c.ecx = sp(c, 16);
            return m.call(c, 0x204d30, 0x203c37);
        }
    } else {
        if pc == 0x203c88 {
            c.ecx = c.edi;
            return m.call(c, 0x203f60, 0x203c8f);
        }
        if pc == 0x203c7a && !test_al(c) {
            push(c, m, 0)?;
            m.set_u32(at(c.esi, PREVIOUS), c.ebp)?;
            return m.call(c, 0x203ed0, 0x203c88);
        }
        if pc == 0x203c37 {
            c.ebx = m.u32(sp(c, 24))?;
        } else {
            c.esi = m.u32(sp(c, 32))?;
        }
        c.ecx = m.u32(AI)?;
        if low(c, m.u8(at(c.ecx, 1))?) && !equal(c, c.ebx, NONE) {
            c.edx = m.u32(ACTORS)?;
            c.edi = m.u32(at(c.edx, 0x44))?;
            c.esi = offset(c, c.ebx, ACTOR);
            c.esi = add(c, c.esi, c.edi);
            c.edi = c.ebx;
            c.ebx = m.u32(at(c.esi, NEXT))?;
            byte(&mut c.ecx, 1);
            c.eax = c.edi;
            return m.call(c, 0x1e11b0, 0x203c7a);
        }
        c.edi = pop(c, m)?;
        c.ebx = pop(c, m)?;
    }
    c.eax = m.u32(CLOCK)?;
    c.ecx = m.u32(at(c.eax, 8))?;
    let flags = m.u8(at(c.esi, 2))? | 0x80;
    m.set_u8(at(c.esi, 2), flags)?;
    flags8(c, flags);
    m.set_u32(at(c.esi, 0x78), c.ecx)?;
    activated(c, m)
}

fn activated(c: &mut CpuAbi, m: &Guest) -> Outcome {
    c.eax = 0;
    logic_flags(c, 0);
    c.eax = m.u8(at(c.esi, 2))?.into();
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.eax = (c.eax >> 7) & 1;
    release(c, 12);
    m.ret(c, 4)
}

pub(super) fn deactivate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x203cc0 {
        c.eax = c.edx & 0xffff;
        reserve(c, 12);
        c.eax = imul(c, c.eax, SQUAD);
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(SQUADS)?;
        c.ecx = m.u32(at(c.esi, 0x44))?;
        let flags = at(at(c.ecx, c.eax), 2);
        let value = m.u8(flags)? & 0x7f;
        m.set_u8(flags, value)?;
        c.ecx = add(c, c.ecx, c.eax);
        push(c, m, c.edi)?;
        c.edi = m.u32(AI)?;
        byte(&mut c.ecx, m.u8(at(c.edi, 1))?);
        if !flags8(c, c.ecx as u8) {
            c.edx = m.u32(sp(c, 20))?;
        } else if equal(c, c.edx, NONE) {
            c.edx = m.u32(at(c.edi, 20))?;
        } else {
            c.ecx = m.u32(at(c.esi, 0x44))?;
            c.edx = m.u32(at(at(c.ecx, c.eax), HEAD))?;
        }
        c.ebp = m.u32(ACTORS)?;
    }
    for _ in 0..WALK {
        if !low(c, m.u8(at(c.edi, 1))?) || equal(c, c.edx, NONE) {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            release(c, 12);
            return m.ret(c, 0);
        }
        c.esi = m.u32(at(c.ebp, 0x44))?;
        c.eax = offset(c, c.edx, ACTOR);
        c.eax = add(c, c.eax, c.esi);
        let active = m.u8(at(c.eax, 9))?;
        sub_flags(c, active.into(), 0, 8);
        c.ecx = c.edx;
        c.edx = m.u32(at(c.eax, NEXT))?;
        if active == 0 {
            continue;
        }
        c.ecx = offset(c, c.ecx, ACTOR);
        byte(&mut c.eax, m.u8(at(at(c.ecx, c.esi), 9))?);
        c.ecx = add(c, c.ecx, c.esi);
        if !test_al(c) {
            continue;
        }
        c.eax = m.u32(CLOCK)?;
        m.set_u8(at(c.ecx, 9), 0)?;
        c.eax = m.u32(at(c.eax, 8))?;
        m.set_u32(at(c.ecx, 16), c.eax)?;
        let count = word(m, at(c.edi, 0x36a))?;
        set_word(m, at(c.edi, 0x36a), count.wrapping_sub(1))?;
        let carry = c.eflags & 1;
        sub_flags(c, count, 1, 16);
        c.eflags = c.eflags & !1 | carry;
    }
    Ok(TransferAbi::resume(0x203d10))
}

/// On a BSP change, move stale members to the squadless list before
/// inserting the newcomer. Activation and team changes can issue calls.
pub(super) fn attach(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x203d70 => {
            c.eax = m.u32(AI)?;
            byte(&mut c.ecx, m.u8(at(c.eax, 1))?);
            reserve(c, 16);
            if !flags8(c, c.ecx as u8) {
                release(c, 16);
                return m.ret(c, 12);
            }
            c.ecx = m.u32(ACTORS)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.edx = m.u32(SQUADS)?;
            push(c, m, c.esi)?;
            c.esi = m.u32(sp(c, 32))?;
            c.ebp = m.u32(at(c.edx, 0x44))?;
            c.ebx = offset(c, c.esi, ACTOR);
            push(c, m, c.edi)?;
            c.ebx = add(c, c.ebx, m.u32(at(c.ecx, 0x44))?);
            c.edi = imul(c, word(m, sp(c, 40))?, SQUAD);
            c.eax = c.esi;
            m.set_u32(sp(c, 16), c.edi)?;
            c.ebp = add(c, c.ebp, c.edi);
            return m.call(c, 0x1e13f0, 0x203dc3);
        }
        0x203dc3 => {
            if !test_al(c) {
                return link(c, m);
            }
            c.eax = m.u32(SQUADS)?;
            c.ecx = m.u32(at(c.eax, 0x44))?;
            half(&mut c.edx, word(m, BSP)?);
            let bsp = word(m, at(at(c.edi, c.ecx), 0x7e))?;
            sub_flags(c, bsp, c.edx, 16);
            if bsp != c.edx & 0xffff {
                c.eax = short(m, sp(c, 40))?;
                c.ecx = sp(c, 20);
                return m.call(c, 0x204d30, 0x203def);
            }
        }
        0x203e30 => {
            c.ecx = c.edi;
            return m.call(c, 0x203f60, 0x203e37);
        }
        0x203def | 0x203e37 => {
            if pc == 0x203def {
                c.esi = m.u32(sp(c, 28))?;
            } else {
                c.edi = m.u32(sp(c, 16))?;
            }
            c.eax = m.u32(AI)?;
            byte(&mut c.ecx, m.u8(at(c.eax, 1))?);
            if flags8(c, c.ecx as u8) && !equal(c, c.esi, NONE) {
                c.ecx = m.u32(ACTORS)?;
                c.edx = m.u32(at(c.ecx, 0x44))?;
                c.ecx = short(m, sp(c, 40))?;
                c.eax = offset(c, c.esi, ACTOR);
                c.eax = add(c, c.eax, c.edx);
                c.edi = c.esi;
                c.esi = m.u32(at(c.eax, NEXT))?;
                push(c, m, 0)?;
                m.set_u32(at(c.eax, PREVIOUS), c.ecx)?;
                return m.call(c, 0x203ed0, 0x203e30);
            }
            c.edx = m.u32(SQUADS)?;
            c.eax = m.u32(at(c.edx, 0x44))?;
            half(&mut c.ecx, word(m, BSP)?);
            c.esi = m.u32(sp(c, 36))?;
            set_word(m, at(at(c.eax, c.edi), 0x7e), c.ecx)?;
        }
        0x203e6f => return link(c, m),
        0x203e99 | 0x203eb3 => {
            if pc == 0x203e99 {
                half(&mut c.ecx, m.u8(at(c.ebp, 0x76))? as i8 as u32);
                let team = word(m, at(c.ebx, 0x24))?;
                sub_flags(c, team, c.ecx, 16);
                if team != c.ecx & 0xffff && !low(c, m.u8(sp(c, 44))?) {
                    c.eax = c.esi;
                    return m.call(c, 0x1e1150, 0x203eb3);
                }
            }
            let count = word(m, at(c.ebp, 8))?;
            set_word(m, at(c.ebp, 8), count + 1)?;
            let flags = m.u8(at(c.ebp, 3))? | 1;
            m.set_u8(at(c.ebp, 3), flags)?;
            flags8(c, flags);
            restore_saved(c, m)?;
            release(c, 16);
            return m.ret(c, 12);
        }
        _ => unreachable!(),
    }
    if low(c, m.u8(at(c.ebx, 9))?) {
        low(c, m.u8(at(c.ebp, 2))?);
        if (c.eax as i8) >= 0 {
            c.edx = short(m, sp(c, 40))?;
            push(c, m, c.edx)?;
            return m.call(c, 0x203bf0, 0x203e6f);
        }
    }
    link(c, m)
}

fn link(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = short(m, sp(c, 40))?;
    m.set_u32(at(c.ebx, PREVIOUS), NONE)?;
    c.eax = m.u32(at(c.ebp, HEAD))?;
    m.set_u32(at(c.ebx, NEXT), c.eax)?;
    m.set_u32(at(c.ebp, HEAD), c.esi)?;
    m.set_u32(at(c.ebx, MEMBER_OF), c.ecx)?;
    c.ecx = 0;
    logic_flags(c, 0);
    c.ecx = (m.u8(at(c.ebp, 2))? >> 7).into();
    c.eax = c.esi;
    logic_flags(c, c.ecx);
    m.call(c, 0x1e11b0, 0x203e99)
}

/// Check current members, then loose actors that still name this squad.
pub(super) fn within_bsp(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x204390 {
        reserve(c, 12);
        push(c, m, c.ebp)?;
        c.ebp = m.u32(AI)?;
        let enabled = low(c, m.u8(at(c.ebp, 1))?);
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        if !enabled {
            c.esi = m.u32(sp(c, 20))?;
        } else if equal(c, c.ebx, NONE) {
            c.esi = m.u32(at(c.ebp, 20))?;
        } else {
            c.ecx = m.u32(SQUADS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            c.eax = offset(c, c.ebx, SQUAD);
            c.esi = m.u32(at(at(c.eax, c.edx), HEAD))?;
        }
        c.edi = m.u32(ACTORS)?;
    }
    if matches!(pc, 0x2043fc | 0x204431) && test_al(c) {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        byte(&mut c.eax, 1);
    } else {
        if pc == 0x204431 {
            c.eax = m.u32(at(c.esi, NEXT))?;
        } else if pc != 0x204411 {
            if low(c, m.u8(at(c.ebp, 1))?) && !equal(c, c.esi, NONE) {
                c.edx = m.u32(at(c.edi, 0x44))?;
                c.ecx = offset(c, c.esi, ACTOR);
                c.ecx = add(c, c.ecx, c.edx);
                c.eax = c.esi;
                c.esi = m.u32(at(c.ecx, NEXT))?;
                return m.call(c, 0x1e13f0, 0x2043fc);
            }
            c.eax = m.u32(at(c.ebp, 20))?;
        }
        let mut budget = WALK;
        while !equal(c, c.eax, NONE) {
            if budget == 0 {
                return Ok(TransferAbi::resume(0x204411));
            }
            budget -= 1;
            c.edx = m.u32(at(c.edi, 0x44))?;
            c.esi = offset(c, c.eax, ACTOR);
            c.ecx = m.u32(at(at(c.esi, c.edx), PREVIOUS))?;
            c.esi = add(c, c.esi, c.edx);
            if equal(c, c.ecx, c.ebx) {
                return m.call(c, 0x1e13f0, 0x204431);
            }
            c.eax = m.u32(at(c.esi, NEXT))?;
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        byte(&mut c.eax, 0);
        logic_flags(c, 0);
    }
    c.ebp = pop(c, m)?;
    release(c, 12);
    m.ret(c, 0)
}

pub(super) fn adopt(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x204ca0 {
        c.eax = m.u32(ACTORS)?;
        c.ecx = m.u32(at(c.eax, 0x44))?;
        push(c, m, c.esi)?;
        c.esi = offset(c, c.ebx, ACTOR);
        byte(&mut c.eax, m.u8(at(at(c.esi, c.ecx), 0x3c))?);
        c.esi = add(c, c.esi, c.ecx);
        if test_al(c) {
            c.eax = 0;
            logic_flags(c, 0);
            c.eax = word(m, at(c.esi, 0x2c))?;
            logic_flags(c, c.eax as i16 as u32);
            if c.eax as i16 > 0 {
                c.eax -= 1;
                set_word(m, at(c.esi, 0x2c), c.eax)?;
            }
            let timer = word(m, at(c.esi, 0x2c))?;
            sub_flags(c, timer, 0, 16);
            if timer == 0 {
                c.edx = m.u32(at(c.esi, 0x26c))?;
                push(c, m, c.edi)?;
                c.edi = NONE;
                c.ecx = u32::from(!equal(c, c.edx, c.edi));
                push(c, m, c.ecx)?;
                push(c, m, c.ebx)?;
                return m.call(c, 0x204b20, 0x204cf0);
            }
        }
    } else {
        if pc == 0x204cf0 && equal(c, c.eax, c.edi) {
            c.edx = m.u32(CLOCK)?;
            let ticks = short(m, at(c.edx, 2))? as i32 * 3;
            half(&mut c.eax, ticks as u32);
            c.eflags = (c.eflags & !0x8d5)
                | if ticks as i16 as i32 != ticks {
                    0x801
                } else {
                    0
                };
            c.eflags_defined = (c.eflags_defined & !0x8d5) | 0x801;
            set_word(m, at(c.esi, 0x2c), c.eax)?;
        } else if pc != 0x204d14 {
            if pc == 0x204cf0 && !equal(c, c.eax, m.u32(at(c.esi, MEMBER_OF))?) {
                push(c, m, c.eax)?;
                c.eax = c.ebx;
                return m.call(c, 0x1e3400, 0x204d01);
            }
            let idle = equal(c, m.u32(at(c.esi, 0x3f8))?, c.edi);
            m.set_u8(at(c.esi, 0x3c), 0)?;
            if !idle {
                c.eax = c.ebx;
                return m.call(c, 0x26def0, 0x204d14);
            }
        }
        c.edi = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}
