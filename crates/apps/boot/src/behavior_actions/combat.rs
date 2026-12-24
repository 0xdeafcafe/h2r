//! Charging, leaping, ambush and engage behaviours. `pc` is the entry or a
//! return from a call.

use super::*;

/// `0x1a73c0`: builds a child list, EAX the actor.
pub(super) fn construct_child_list(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1a_7411 {
        c.ecx = m.u32(ACTORS)?;
        c.eax = offset(c, c.eax, ACTOR_STRIDE);
        push(c, m, c.ebx)?;
        c.ebx = m.u32(at(c.ecx, 0x44))?;
        c.ecx = sx(word(m, at(c.esp, 8))?);
        c.edx = m.u32(at(DESCRIPTORS, c.ecx.wrapping_mul(4)))?;
        c.edx = sx(word(m, c.edx)?);
        c.eax = add(c, c.eax, c.ebx);
        c.eax = sx(word(m, at(c.eax, 4))?);
        c.ecx = c.ecx.wrapping_mul(5);
        push(c, m, c.esi)?;
        c.eax = at(c.eax, c.ecx.wrapping_mul(4));
        c.eax = shl(c, c.eax, 2);
        c.esi = sx(word(m, at(c.eax, 0x4f_2cc0))?);
        let flag = m.u8(at(c.eax, 0x4f_2cc2))?;
        low16(&mut c.ebx, flag as i8 as u16);
        c.esi = at(c.esi.wrapping_mul(4), 0x4f_0a60);
        return call(c, m, &[c.esi, c.edx], 0x1a_71f0, 0x1a_7411);
    }
    c.ecx = local(c, m, 0x10)?;
    c.edx = local(c, m, 0x14)?;
    m.set_u8(c.ecx, c.eax as u8)?;
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    set_word(m, c.edx, c.ebx as u16)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1a83b0`: decides among the children, falling back to behaviour 14.
pub(super) fn ambush_decide(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1a_83c4 {
        c.eax = local(c, m, 12)?;
        c.ecx = local(c, m, 8)?;
        c.edx = local(c, m, 4)?;
        return call(c, m, &[c.eax, c.ecx, c.edx], 0x1a_79e0, 0x1a_83c4);
    }
    let done = word(m, NEXT_DONE)?;
    cmp16(c, c.eax as u16, done);
    if c.eax as u16 == done {
        c.eax = 14;
    }
    m.ret(c, 12)
}

/// `0x1a9660`.
pub(super) fn vehicle_avoid_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1a_969c {
        c.ecx = local(c, m, 4)?;
        c.eax = local(c, m, 8)?;
        c.edx = m.u32(ACTORS)?;
        c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
        set_word(m, at(c.eax, 12), 0)?;
        c.eax = m.u32(at(c.edx, 0x44))?;
        c.eax = m.u32(at(at(c.ecx, c.eax), 0x18))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            let words = [0, NONE, NONE, NONE, c.eax, 0x26];
            return call(c, m, &words, 0x20_ba60, 0x1a_969c);
        }
    }
    low8(&mut c.eax, 1);
    m.ret(c, 8)
}

/// `0x1a9cf0`: keeps the running child while its descriptor may still run.
pub(super) fn charge_children_next(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebx)?;
    c.ebx = local(c, m, 12)?;
    low16(&mut c.edx, word(m, at(c.ebx, 0x10))?);
    test16(c, c.edx as u16);
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = m.u32(NEXT_STAY)?;
    c.eax = c.edi;
    if !keeps_child(c, m)? || {
        c.eax = c.edx;
        cmp16(c, c.eax as u16, c.edi as u16);
        c.eax as u16 == c.edi as u16
    } {
        c.ecx = sx(word(m, c.ebx)?);
        c.edx = m.u32(at(DESCRIPTORS, c.ecx.wrapping_mul(4)))?;
        c.ecx = m.u32(UNUSED)?;
        let slot = m.u32(at(c.edx, 8))?;
        cmp(c, slot, c.ecx);
        let done = slot == c.ecx || {
            low8(&mut c.ecx, m.u8(at(c.ebx, 0x12))?);
            test8(c, c.ecx as u8);
            c.ecx as u8 != 0
        };
        if done {
            low16(&mut c.eax, word(m, NEXT_DONE)?);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 12)
}

/// The tests from `0x1a9d07` to `0x1a9d4a`, DX the running child.
fn keeps_child(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    let child = c.edx as u16;
    if (child as i16) < 0 {
        return Ok(false);
    }
    cmp16(c, child, 0x83);
    if child as i16 >= 0x83 {
        return Ok(false);
    }
    c.esi = sx(child);
    c.ecx = m.u32(at(DESCRIPTORS, c.esi.wrapping_mul(4)))?;
    c.ebp = m.u32(at(c.ecx, 8))?;
    let unused = m.u32(UNUSED)?;
    cmp(c, c.ebp, unused);
    if c.ebp == unused {
        return Ok(false);
    }
    c.ebp = m.u32(at(c.ecx, 4))?;
    c.ecx = m.u32(0x4e_e4ec)?;
    c.ebp = logic(c, c.ebp & c.ecx);
    cmp(c, c.ebp, c.ecx);
    if c.ebp != c.ecx {
        return Ok(false);
    }
    c.ecx = c.esi;
    c.ecx = logic(c, c.ecx & 31);
    c.ebp = 1 << c.ecx;
    c.esi = (c.esi as i32 >> 5) as u32;
    let bits = m.u32(at(0x55_7c40, c.esi.wrapping_mul(4)))?;
    Ok(logic(c, bits & c.ebp) != 0)
}

/// `0x1a9d80`: EBX the actor.
pub(super) fn charge_movement_helper(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_9dc2 => {
            c.edx = local(c, m, 0x10)?;
            c.eax = m.u32(at(c.edi, 0x338))?;
            call(c, m, &[1, c.edx, c.eax, c.ebx], 0x1f_4810, 0x1a_9dd6)
        }
        0x1a_9dd6 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return charge_return(c, m);
            }
            c.ecx = local(c, m, 0x14)?;
            m.set_u8(c.ebp, 1)?;
            push(c, m, c.ebx)?;
            m.set_u8(c.ecx, c.eax as u8)?;
            m.call(c, 0x1f_4280, 0x1a_9dea)
        }
        0x1a_9dea => {
            c.edx = m.u32(ACTORS)?;
            c.eax = m.u32(at(c.edx, 0x44))?;
            m.set_u8(at(at(c.eax, c.esi), 0x40), 0)?;
            charge_return(c, m)
        }
        _ => {
            c.eax = m.u32(ACTORS)?;
            push(c, m, c.ebp)?;
            c.ebp = local(c, m, 0x10)?;
            push(c, m, c.esi)?;
            c.esi = c.ebx;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c.eax, 0x44))?;
            low8(&mut c.eax, m.u8(at(at(c.edi, c.esi), 7))?);
            c.edi = add(c, c.edi, c.esi);
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return charge_return(c, m);
            }
            low8(&mut c.eax, m.u8(at(c.edi, 0x40))?);
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return charge_return(c, m);
            }
            c.ecx = local(c, m, 0x14)?;
            m.set_u8(c.ebp, 0)?;
            let go = m.u8(c.ecx)?;
            cmp8(c, go, 0);
            if go == 0 {
                return charge_return(c, m);
            }
            c.eax = c.ebx;
            m.call(c, 0x1f_86a0, 0x1a_9dc2)
        }
    }
}

fn charge_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 12)
}

/// `0x1aa990`.
pub(super) fn melee_charge_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_a9c4 => {
            test8(c, c.eax as u8);
            m.set_u8(at(c.esp, 8), c.eax as u8)?;
            if c.eax as u8 != 0 {
                return m.call(c, 0x1e_4f90, 0x1a_a9d1);
            }
        }
        0x1a_a9d1 => {
            logic(c, c.eax);
            if c.eax != 0 {
                let flags = m.u8(c.eax)? & 2;
                test8(c, flags);
                if flags != 0 {
                    low8(&mut c.edx, 1);
                    c.eax = c.ebx;
                    return m.call(c, 0x1e_4650, 0x1a_a9e3);
                }
            }
            low8(&mut c.eax, m.u8(at(c.esp, 8))?);
        }
        0x1a_a9e3 => low8(&mut c.eax, m.u8(at(c.esp, 8))?),
        _ => {
            c.edx = records(m, ACTORS)?;
            push(c, m, c.ebx)?;
            c.ebx = local(c, m, 8)?;
            c.ecx = c.ebx;
            c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
            logic(c, 0);
            low8(&mut c.eax, 0);
            let busy = m.u8(at(at(c.ecx, c.edx), 0x264))?;
            cmp8(c, busy, 0);
            if busy == 0 {
                c.eax = local(c, m, 12)?;
                return call(c, m, &[0, c.eax, c.ebx], 0x1a_a750, 0x1a_a9c4);
            }
        }
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1ab300`: takes the leap the control block asks for.
pub(super) fn leaping_charge_control(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1a_b328 {
        c.eax = local(c, m, 4)?;
        c.ecx = m.u32(ACTORS)?;
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        push(c, m, c.edi)?;
        let records = m.u32(at(c.ecx, 0x44))?;
        c.esi = add(c, c.esi, records);
        c.edi = local(c, m, 0x10)?;
        return call(c, m, &[c.edi, c.eax], 0x1a_a6e0, 0x1a_b328);
    }
    low8(&mut c.eax, m.u8(at(c.edi, 0x18))?);
    c.ecx = logic(c, 0);
    cmp8(c, c.eax as u8, 0);
    if c.eax as u8 != 0 {
        low8(&mut c.eax, 1);
        for field in [0x464, 0x465, 0x466] {
            m.set_u8(at(c.esi, field), 1)?;
        }
        for (from, to) in [(0x1c, 0x468), (0x20, 0x46c), (0x24, 0x470), (0x28, 0x474)] {
            c.edx = m.u32(at(c.edi, from))?;
            m.set_u32(at(c.esi, to), c.edx)?;
        }
        m.set_u8(at(c.edi, 0x17), 1)?;
        m.set_u8(at(c.edi, 0x18), 0)?;
        set_word(m, at(c.edi, 0x1a), 0)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1ab380`.
pub(super) fn leaping_charge_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1a_b391 {
        c.eax = local(c, m, 8)?;
        c.ecx = local(c, m, 4)?;
        return call(c, m, &[1, c.eax, c.ecx], 0x1a_a750, 0x1a_b391);
    }
    m.ret(c, 8)
}

/// `0x1abcf0`: counts down the boarding attempts.
pub(super) fn vehicle_charge_activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_bd18 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.edx = m.u32(OBJECTS)?;
                c.eax = logic(c, c.eax & 0xffff);
                c.ecx = c.eax.wrapping_mul(3);
                c.eax = m.u32(at(c.edx, 0x44))?;
                c.ecx = m.u32(at(at(c.eax, c.ecx.wrapping_mul(4)), 8))?;
                c.edx = m.u32(c.ecx)?;
                push(c, m, c.edx)?;
                c.ecx = c.edi;
                return m.call(c, 0x1e_5280, 0x1a_bd3c);
            }
        }
        0x1a_bd3c => {
            logic(c, c.eax);
            if c.eax != 0 {
                let kind = word(m, at(c.eax, 0x7a))?;
                cmp16(c, kind, 3);
                if kind == 3 {
                    c.eax = logic(c, 0);
                    let left = word(m, at(c.esi, 0x70a))?;
                    low16(&mut c.eax, left);
                    test16(c, left);
                    if left as i16 > 0 {
                        c.eax = dec(c, c.eax);
                        set_word(m, at(c.esi, 0x70a), c.eax as u16)?;
                    }
                }
            }
        }
        _ => {
            c.eax = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.eax, 0x44))?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = local(c, m, 0x10)?;
            c.esi = c.edi;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.eax = c.edi;
            logic(c, 0);
            low8(&mut c.ebx, 0);
            c.esi = add(c, c.esi, c.edx);
            return m.call(c, 0x1e_1f20, 0x1a_bd18);
        }
    }
    let unit = m.u32(at(c.esi, 0x338))?;
    cmp(c, unit, NONE);
    low8(&mut c.eax, 1);
    if unit == NONE {
        low8(&mut c.eax, c.ebx as u8);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1abfa0`.
pub(super) fn vehicle_charge_perform(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_bfdf => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return vehicle_charge_keeps(c, m);
            }
            call(c, m, &[c.edi], 0x1f_4280, 0x1a_bfe9)
        }
        0x1a_bfe9 => {
            c.ecx = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            m.set_u8(at(at(c.edx, c.esi), 0x40), 0)?;
            vehicle_charge_stops(c, m)
        }
        _ => {
            c.eax = records(m, ACTORS)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = local(c, m, 0x10)?;
            c.esi = c.edi;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.ecx = m.u32(at(at(c.eax, c.esi), 0x338))?;
            c.eax = add(c, c.eax, c.esi);
            cmp(c, c.ecx, NONE);
            low8(&mut c.ebx, 1);
            if c.ecx == NONE {
                return vehicle_charge_stops(c, m);
            }
            low8(&mut c.edx, m.u8(at(c.eax, 0x40))?);
            test8(c, c.edx as u8);
            if c.edx as u8 == 0 {
                return vehicle_charge_keeps(c, m);
            }
            call(c, m, &[1, 0, c.ecx, c.edi], 0x1f_4810, 0x1a_bfdf)
        }
    }
}

fn vehicle_charge_stops(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    logic(c, 0);
    low8(&mut c.eax, 0);
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

fn vehicle_charge_keeps(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1ac010`.
pub(super) fn vehicle_charge_engage(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_c055 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.edx = m.u32(OBJECTS)?;
                c.eax = logic(c, c.eax & 0xffff);
                c.ecx = c.eax.wrapping_mul(3);
                c.eax = m.u32(at(c.edx, 0x44))?;
                c.ecx = m.u32(at(at(c.eax, c.ecx.wrapping_mul(4)), 8))?;
                c.edx = m.u32(c.ecx)?;
                push(c, m, c.edx)?;
                c.ecx = c.edi;
                return m.call(c, 0x1e_5280, 0x1a_c079);
            }
        }
        0x1a_c079 => {
            logic(c, c.eax);
            if c.eax != 0 {
                let flags = !m.u8(c.eax)? & 1;
                test8(c, flags);
                low8(&mut c.eax, flags);
                m.set_u8(at(c.esi, 0x488), flags)?;
            }
        }
        _ => {
            c.eax = m.u32(ACTORS)?;
            c.edx = m.u32(at(c.eax, 0x44))?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = local(c, m, 12)?;
            c.esi = c.edi;
            c.esi = offset(c, c.esi, ACTOR_STRIDE);
            c.esi = add(c, c.esi, c.edx);
            c.eax = c.edi;
            set_word(m, at(c.esi, 0x41c), 4)?;
            set_word(m, at(c.esi, 0x420), 2)?;
            m.set_u8(at(c.esi, 0x44d), 1)?;
            m.set_u8(at(c.esi, 0x488), 1)?;
            return m.call(c, 0x1e_1f20, 0x1a_c055);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1ac300`.
pub(super) fn cover_grenade_check(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_c35c {
        return m.ret(c, 8);
    }
    c.ecx = local(c, m, 4)?;
    c.edx = m.u32(ACTORS)?;
    c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
    push(c, m, c.esi)?;
    let actors = m.u32(at(c.edx, 0x44))?;
    c.ecx = add(c, c.ecx, actors);
    c.ecx = m.u32(at(c.ecx, 0x18))?;
    c.esi = records(m, OBJECTS)?;
    c.edx = c.ecx;
    c.edx = logic(c, c.edx & 0xffff);
    c.edx = c.edx.wrapping_mul(3);
    c.edx = m.u32(at(at(c.esi, c.edx.wrapping_mul(4)), 8))?;
    c.esi = sx(word(m, at(c.edx, 0x346))?);
    c.edx = sx(word(m, at(at(c.esi, c.edx), 0x36))?);
    logic(c, 0);
    low8(&mut c.eax, 0);
    c.edx = sub(c, c.edx, 6);
    c.esi = pop(c, m)?;
    if c.edx != 0 {
        c.edx = dec(c, c.edx);
        if c.edx != 0 {
            return m.ret(c, 8);
        }
        low8(&mut c.eax, 1);
        return m.ret(c, 8);
    }
    push(c, m, c.ecx)?;
    c.ecx = 0x25;
    m.call(c, 0x0e_68c0, 0x1a_c35c)
}

/// `0x1add50`: offers the first other ambusher's target.
pub(super) fn coordinated_ambush_scan(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1a_dd75 => {
            c.edi = local(c, m, 0x1c)?;
            c.esi = c.eax;
            logic(c, c.esi);
            if c.esi == 0 {
                return m.call(c, 0x26_e940, 0x1a_ddb0);
            }
            ambush_next(c, m)
        }
        0x1a_dd8e => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.ecx = at(c.esp, 12);
                return m.call(c, ACTOR_QUERY, 0x1a_dd9b);
            }
            c.eax = m.u32(at(c.esi, 4))?;
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return m.call(c, 0x26_e940, 0x1a_ddb0);
            }
            ambush_return(c, m)
        }
        0x1a_dd9b => {
            c.esi = c.eax;
            logic(c, c.esi);
            if c.esi == 0 {
                return m.call(c, 0x26_e940, 0x1a_ddb0);
            }
            ambush_next(c, m)
        }
        0x1a_ddb0 => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                m.set_u8(at(c.edi, 12), 1)?;
                m.set_u32(at(c.edi, 0x10), c.eax)?;
            }
            ambush_return(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 8);
            push(c, m, c.ebx)?;
            c.ebx = local(c, m, 0x10)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.ecx = at(c.esp, 12);
            m.set_u32(at(c.esp, 12), c.ebx)?;
            set_word(m, at(c.esp, 0x12), 0x47)?;
            set_word(m, at(c.esp, 0x10), 0xffff)?;
            m.call(c, ACTOR_QUERY, 0x1a_dd75)
        }
    }
}

fn ambush_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = local(c, m, 0x10)?;
    push(c, m, c.eax)?;
    c.edx = c.edi;
    c.eax = c.ebx;
    m.call(c, 0x26_ecc0, 0x1a_dd8e)
}

fn ambush_return(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 8)
}

/// `0x1ae360`.
pub(super) fn berserk_wander_impulse(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_e394 {
        test16(c, c.eax as u16);
        if c.eax as i16 > 0 {
            c.esi = pop(c, m)?;
            c.eax = 0x6b;
            c.ebx = pop(c, m)?;
            return m.ret(c, 8);
        }
    } else {
        c.eax = local(c, m, 4)?;
        c.edx = records(m, ACTORS)?;
        c.ecx = c.eax;
        c.ecx = offset(c, c.ecx, ACTOR_STRIDE);
        push(c, m, c.ebx)?;
        low8(&mut c.ebx, m.u8(at(at(c.ecx, c.edx), 0x225))?);
        test8(c, c.ebx as u8);
        push(c, m, c.esi)?;
        c.esi = m.u32(NEXT_DONE)?;
        if c.ebx as u8 != 0 {
            return call(c, m, &[c.eax], 0x1b_cc90, 0x1a_e394);
        }
    }
    low16(&mut c.eax, c.esi as u16);
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x1aebb0`.
pub(super) fn engage_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1a_ebba {
        c.eax = local(c, m, 4)?;
        return call(c, m, &[c.eax], 0x1a_eb60, 0x1a_ebba);
    }
    let answer = c.eax as i16;
    test16(c, answer as u16);
    low16(&mut c.eax, word(m, NEXT_STAY)?);
    if answer <= 0 {
        low16(&mut c.eax, word(m, NEXT_DONE)?);
    }
    m.ret(c, 12)
}

/// `0x1aef40`.
pub(super) fn engage_reference_desire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1a_ef66 {
        c.eax = local(c, m, 4)?;
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.esi = offset(c, c.esi, ACTOR_STRIDE);
        push(c, m, c.edi)?;
        c.esi = add(c, c.esi, c.edx);
        c.edi = logic(c, 0);
        return m.call(c, 0x1e_2030, 0x1a_ef66);
    }
    if engages_reference(c, m)? {
        c.edi = pop(c, m)?;
        c.eax = 3;
    } else {
        low16(&mut c.eax, c.edi as u16);
        c.edi = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn engages_reference(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    test8(c, c.eax as u8);
    if c.eax as u8 == 0 {
        return Ok(false);
    }
    c.eax = m.u32(at(c.esi, 0x338))?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return Ok(false);
    }
    c.edx = m.u32(REFS)?;
    c.esi = m.u32(at(c.edx, 0x44))?;
    c.eax = offset(c, c.eax, REF_STRIDE);
    low16(&mut c.ecx, word(m, at(at(c.eax, c.esi), 0x24))?);
    c.eax = add(c, c.eax, c.esi);
    let kind = c.ecx as u16;
    cmp16(c, kind, 1);
    if (kind as i16) < 1 {
        return Ok(false);
    }
    cmp16(c, kind, 2);
    if kind as i16 > 2 {
        return Ok(false);
    }
    let rank = m.u8(at(c.eax, 0x27))?;
    cmp8(c, rank, 1);
    Ok(rank as i8 >= 1)
}

/// `0x1afde0`.
pub(super) fn reference_desire(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1a_fe21 {
        test8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            low8(&mut c.eax, m.u8(at(c.esi, 0x27))?);
            test8(c, c.eax as u8);
            if c.eax as i8 > 0 {
                c.esi = pop(c, m)?;
                c.eax = 3;
                c.edi = pop(c, m)?;
                return m.ret(c, 4);
            }
        }
        c.esi = pop(c, m)?;
    } else {
        c.eax = local(c, m, 4)?;
        c.ecx = m.u32(ACTORS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        c.eax = offset(c, c.eax, ACTOR_STRIDE);
        c.eax = add(c, c.eax, c.edx);
        c.eax = m.u32(at(c.eax, 0x344))?;
        push(c, m, c.edi)?;
        c.edi = logic(c, 0);
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.edx = m.u32(REFS)?;
            c.eax = offset(c, c.eax, REF_STRIDE);
            push(c, m, c.esi)?;
            let records = m.u32(at(c.edx, 0x44))?;
            c.eax = add(c, c.eax, records);
            c.esi = c.eax;
            return m.call(c, 0x25_da40, 0x1a_fe21);
        }
    }
    low16(&mut c.eax, c.edi as u16);
    c.edi = pop(c, m)?;
    m.ret(c, 4)
}
