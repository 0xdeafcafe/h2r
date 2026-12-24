//! AI references encode a squad, group, actor or squad member in bits 31..30.
//! A squad iteration has a group iterator and one pending single squad.

use super::*;

pub(super) fn iterator(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edx = c.eax >> 30;
    match c.edx {
        1 => {
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            m.set_u32(at(c.ecx, 0x14), c.eax)?;
            return Ok(TransferAbi::jump(GROUP_NEW));
        }
        0 => {
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            m.set_u32(at(c.ecx, 0x14), NONE)?;
        }
        _ => {
            c.eax = NONE;
            logic_flags(c, NONE);
            m.set_u32(at(c.ecx, 0x14), NONE)?;
        }
    }
    m.set_u32(at(c.ecx, 0x1c), c.eax)?;
    m.ret(c, 0)
}

fn squad(c: &mut CpuAbi, index: u32) -> u32 {
    imul(c, index & 0xffff, 0x98)
}
fn finish_placement(c: &mut CpuAbi, m: &Guest) -> Exit {
    c.ebx = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, m, 0x20, 0)
}

fn place_member(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = (c.edi >> 16) & 0x3fff;
    logic_flags(c, c.eax);
    c.edx = m.u32(SCENARIO)?;
    c.esi = m.u32(at(c.edx, 0x160))?;
    c.ecx = c.eax;
    sub_flags(c, c.ecx, c.esi, 32);
    if (c.ecx as i32) < c.esi as i32 {
        logic_flags(c, c.edi as i16 as u32);
        if (c.edi as i16) < 0 {
            return finish_placement(c, m);
        }
        c.edx = m.u32(at(c.edx, 0x164))?;
        c.esi = c.eax;
        c.eax = imul(c, c.esi, 0x74);
        push(c, m, c.ebp)?;
        c.ebp = m.u32(at(at(c.eax, c.edx), 0x48))?;
        c.ebx = c.edi as i16 as u32;
        sub_flags(c, c.ebx, c.ebp, 32);
        let valid = (c.ebx as i32) < c.ebp as i32;
        c.ebp = pop(c, m)?;
        if valid {
            push(c, m, 1)?;
            push(c, m, 0)?;
            push(c, m, c.edi)?;
            push(c, m, c.ecx)?;
            c.eax = 1;
            return m.call(c, PLACE_SQUAD, 0x273506);
        }
    }
    finish_placement(c, m)
}

/// A whole squad, no member index, with the original placement flags.
fn spawn(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Exit {
    push(c, m, 1)?;
    push(c, m, 0)?;
    push(c, m, NONE)?;
    push(c, m, c.ecx)?;
    c.eax = NONE;
    m.call(c, PLACE_SQUAD, resume)
}

pub(super) fn place(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x273480 => {
            reserve(c, 0x20);
            push(c, m, c.esi)?;
            c.esi = NONE;
            if missing(c, c.edi) {
                c.esi = pop(c, m)?;
                return release(c, m, 0x20, 0);
            }
            c.eax = c.edi >> 30;
            test(c, c.eax);
            push(c, m, c.ebx)?;
            match c.eax {
                0 => {
                    m.set_u32(at(c.esp, 0x1c), NONE)?;
                    c.ecx = c.edi & 0xffff;
                    logic_flags(c, c.ecx);
                    m.set_u32(at(c.esp, 0x24), c.ecx)?;
                }
                1 => {
                    c.eax = c.edi & 0xffff;
                    logic_flags(c, c.eax);
                    c.ecx = at(c.esp, 8);
                    m.set_u32(at(c.esp, 0x1c), c.eax)?;
                    return m.call(c, GROUP_NEW, 0x273530);
                }
                3 => return place_member(c, m),
                _ => {
                    sub_flags(c, c.eax, 3, 32);
                    return finish_placement(c, m);
                }
            }
        }
        0x273506 => {
            c.eax = m.u32(AI)?;
            c.ebx = pop(c, m)?;
            m.set_u32(at(c.eax, 0x364), c.esi)?;
            c.esi = pop(c, m)?;
            return release(c, m, 0x20, 0);
        }
        0x273583 => {
            c.ecx = m.u32(at(c.esp, 0x10))?;
            m.set_u32(at(c.esp, 0x20), c.ecx)?;
            if test(c, c.eax) {
                return spawn(c, m, 0x27359c);
            }
        }
        _ => c.ecx = m.u32(at(c.esp, 0x24))?,
    }
    if pc != 0x273583 {
        if !missing(c, m.u32(at(c.esp, 0x1c))?) {
            c.ecx = at(c.esp, 8);
            return m.call(c, GROUP_NEXT, 0x273583);
        }
        if !missing(c, c.ecx) {
            c.edx = m.u32(SQUADS)?;
            c.eax = squad(c, c.ecx);
            m.set_u32(at(c.esp, 0x20), c.ecx)?;
            m.set_u32(at(c.esp, 0x24), NONE)?;
            c.eax = add(c, c.eax, records(m, c.edx)?);
            if test(c, c.eax) {
                return spawn(c, m, 0x27359c);
            }
        }
    }
    c.eax = m.u32(AI)?;
    m.set_u32(at(c.eax, 0x364), c.edi)?;
    finish_placement(c, m)
}

pub(super) fn place_in_vehicle(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x2735c0 {
        reserve(c, 0x20);
        push(c, m, c.edi)?;
        c.edi = NONE;
        if missing(c, c.ebx) || missing(c, c.eax) || test(c, c.eax & 0xc0000000) {
            c.edi = pop(c, m)?;
            return release(c, m, 0x20, 0);
        }
        c.eax &= 0xffff;
        logic_flags(c, c.eax);
        push(c, m, c.esi)?;
        c.esi = c.eax;
        c.ecx = at(c.esp, 8);
        c.eax = c.ebx;
        return m.call(c, SQUAD_NEW, 0x2735f5);
    }
    if pc == 0x273645 {
        c.eax = m.u32(at(c.esp, 0x20))?;
        push(c, m, c.eax)?;
        c.eax = c.esi;
        return m.call(c, 0x204010, 0x273651);
    }
    if pc == 0x27362c {
        c.ecx = m.u32(at(c.esp, 0x10))?;
        m.set_u32(at(c.esp, 0x20), c.ecx)?;
        if test(c, c.eax) {
            return spawn(c, m, 0x273645);
        }
    } else {
        if !missing(c, m.u32(at(c.esp, 0x1c))?) {
            c.ecx = at(c.esp, 8);
            return m.call(c, GROUP_NEXT, 0x27362c);
        }
        c.ecx = m.u32(at(c.esp, 0x24))?;
        if !missing(c, c.ecx) {
            c.edx = m.u32(SQUADS)?;
            c.eax = squad(c, c.ecx);
            m.set_u32(at(c.esp, 0x20), c.ecx)?;
            m.set_u32(at(c.esp, 0x24), NONE)?;
            c.eax = add(c, c.eax, records(m, c.edx)?);
            if test(c, c.eax) {
                return spawn(c, m, 0x273645);
            }
        }
    }
    c.ecx = m.u32(AI)?;
    c.esi = pop(c, m)?;
    m.set_u32(at(c.ecx, 0x364), c.ebx)?;
    c.edi = pop(c, m)?;
    release(c, m, 0x20, 0)
}

pub(super) fn deaf(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x273900 {
        c.edx = NONE;
        reserve(c, 0x20);
        if missing(c, c.eax) {
            return release(c, m, 0x20, 0);
        }
        c.ecx = c.eax >> 30;
        if c.ecx == 1 {
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            c.ecx = c.esp;
            m.set_u32(at(c.esp, 0x14), c.eax)?;
            return m.call(c, GROUP_NEW, 0x273929);
        }
        test(c, c.ecx);
        m.set_u32(at(c.esp, 0x14), NONE)?;
        let pending = if c.ecx == 0 {
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            c.eax
        } else {
            NONE
        };
        m.set_u32(at(c.esp, 0x1c), pending)?;
    }
    if pc != 0x273986 {
        push(c, m, c.esi)?;
        c.esi = m.u32(SQUADS)?;
    }
    set_sense(c, m, 2, pc == 0x273986, 0x273986)
}

pub(super) fn blind(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x2739d0 => {
            reserve(c, 0x20);
            if missing(c, c.eax) {
                return release(c, m, 0x20, 0);
            }
            c.ecx = c.eax >> 30;
            sub_flags(c, c.ecx, 3, 32);
            // The four-way scenario index jump table is part of the site hash.
            if c.ecx >= 2 {
                c.ecx = c.eax;
                return m.call(c, ACTOR_OF, 0x273a7b);
            }
            push(c, m, c.esi)?;
            c.ecx = at(c.esp, 4);
            m.call(c, SQUAD_NEW, 0x2739fb)
        }
        0x273a7b => {
            if !missing(c, c.eax) {
                c.ecx = m.u32(ACTORS)?;
                c.edx = records(m, c.ecx)?;
                c.eax = actor(c, c.eax);
                m.set_u8(at(at(c.eax, c.edx), 0x228), c.ebx as u8)?;
            }
            release(c, m, 0x20, 0)
        }
        _ => {
            if pc == 0x2739fb {
                c.esi = m.u32(SQUADS)?;
            }
            set_sense(c, m, 1, pc == 0x273a3b, 0x273a3b)
        }
    }
}

fn set_sense(c: &mut CpuAbi, m: &mut Guest, mask: u8, mut group_result: bool, resume: u32) -> Exit {
    loop {
        if group_result {
            c.ecx = m.u32(at(c.esp, 12))?;
            m.set_u32(at(c.esp, 0x1c), c.ecx)?;
            group_result = false;
        } else {
            c.ecx = m.u32(at(c.esp, 0x18))?;
            c.eax = NONE;
            if !missing(c, c.ecx) {
                c.ecx = at(c.esp, 4);
                return m.call(c, GROUP_NEXT, resume);
            }
            c.ecx = m.u32(at(c.esp, 0x20))?;
            if missing(c, c.ecx) {
                break;
            }
            m.set_u32(at(c.esp, 0x20), NONE)?;
            c.eax = squad(c, c.ecx);
            m.set_u32(at(c.esp, 0x1c), c.ecx)?;
            c.eax = add(c, c.eax, records(m, c.esi)?);
        }
        if !test(c, c.eax) {
            break;
        }
        c.eax = m.u32(AI)?;
        low(&mut c.edx, m.u8(at(c.eax, 1))?);
        if test_byte(c, c.edx) {
            c.edx = records(m, c.esi)?;
            c.ecx = squad(c, c.ecx);
            c.ecx = add(c, c.ecx, c.edx);
            let enabled = test_byte(c, c.ebx);
            toggle(c, m, at(c.ecx, 2), mask, enabled)?;
        }
    }
    c.esi = pop(c, m)?;
    release(c, m, 0x20, 0)
}

pub(super) fn force_active(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x275a50 {
        c.ecx = m.u32(AI)?;
        low(&mut c.edx, m.u8(at(c.ecx, 1))?);
        reserve(c, 0x20);
        if !test_byte(c, c.edx) {
            return release(c, m, 0x20, 4);
        }
        push(c, m, c.edi)?;
        c.edi = NONE;
        if missing(c, c.eax) {
            c.edi = pop(c, m)?;
            return release(c, m, 0x20, 4);
        }
        push(c, m, c.esi)?;
        c.ecx = at(c.esp, 8);
        return m.call(c, SQUAD_NEW, 0x275a72);
    }
    let mut group_result = pc == 0x275aa7;
    if !group_result {
        c.esi = m.u32(SQUADS)?;
    }
    loop {
        if group_result {
            c.edx = m.u32(at(c.esp, 16))?;
            m.set_u32(at(c.esp, 0x20), c.edx)?;
            group_result = false;
        } else {
            if !missing(c, m.u32(at(c.esp, 0x1c))?) {
                c.ecx = at(c.esp, 8);
                return m.call(c, GROUP_NEXT, 0x275aa7);
            }
            c.eax = m.u32(at(c.esp, 0x24))?;
            if missing(c, c.eax) {
                break;
            }
            m.set_u32(at(c.esp, 0x20), c.eax)?;
            c.eax = squad(c, c.eax);
            m.set_u32(at(c.esp, 0x24), NONE)?;
            c.eax = add(c, c.eax, records(m, c.esi)?);
        }
        if !test(c, c.eax) {
            break;
        }
        low(&mut c.ecx, m.u8(at(c.esp, 0x2c))?);
        let enabled = test_byte(c, c.ecx);
        toggle(c, m, at(c.eax, 3), 2, enabled)?;
    }
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    release(c, m, 0x20, 4)
}

pub(super) fn set_orders(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x275cb0 {
        push(c, m, c.ebx)?;
        c.ebx = c.ecx;
        c.ecx = NONE;
        c.edx = NONE;
        let group = c.eax >> 30 != 0;
        c.eax &= 0xffff;
        if group {
            c.edx = c.eax;
        } else {
            c.ecx = c.eax;
        }
        logic_flags(c, c.ebx as i16 as u32);
        if c.ebx as i16 >= 0 {
            push(c, m, c.esi)?;
            c.esi = m.u32(SCENARIO)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c.esi, 0x240))?;
            c.eax = c.ebx as i16 as u32;
            sub_flags(c, c.eax, c.edi, 32);
            let valid = (c.eax as i32) < c.edi as i32;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            if valid {
                if !missing(c, c.ecx) {
                    push(c, m, 1)?;
                    push(c, m, c.ecx)?;
                    return m.call(c, 0x202e90, 0x275cf9);
                }
                if !missing(c, c.edx) {
                    push(c, m, 1)?;
                    push(c, m, c.ebx)?;
                    push(c, m, c.edx)?;
                    return m.call(c, 0x203120, 0x275d09);
                }
            }
        }
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn trigger(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x275d10 {
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.ebx = c.ecx;
        c.esi = c.eax;
        m.set_u8(at(c.esp, 11), 0)?;
        return m.call(c, 0x291790, 0x275d21);
    }
    if pc == 0x275d21 {
        c.eax = c.eax as i16 as u32;
        if !missing(c, c.eax) && !missing(c, c.esi) {
            c.ecx = c.esi >> 30;
            sub_flags(c, c.ecx, 1, 32);
            match c.ecx {
                0 => {
                    c.esi &= 0xffff;
                    logic_flags(c, c.esi);
                    push(c, m, c.esi)?;
                    push(c, m, c.eax)?;
                    c.ebx = NONE;
                    logic_flags(c, NONE);
                    return m.call(c, 0x290e20, 0x275d47);
                }
                1 => {
                    push(c, m, NONE)?;
                    c.ebx = c.esi & 0xffff;
                    logic_flags(c, c.ebx);
                    push(c, m, c.eax)?;
                    return m.call(c, 0x290e20, 0x275d60);
                }
                _ => {}
            }
        }
        low(&mut c.eax, m.u8(at(c.esp, 11))?);
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn flock(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x2763f0 {
        push(c, m, c.ecx)?;
        m.set_u8(at(c.esp, 3), 0)?;
        return m.call(c, 0x295860, 0x2763fb);
    }
    sub_flags(c, c.eax, NONE, 16);
    if c.eax as u16 != 0xffff {
        c.edx = m.u32(SCENARIO)?;
        c.edx = m.u32(at(c.edx, 0x354))?;
        c.eax = c.eax as i16 as u32;
        c.ecx = imul(c, c.eax, 0x84);
        let value = m.u16(at(c.ecx, c.edx))?;
        word(&mut c.ecx, value);
        let bsp = m.u16(BSP)?;
        sub_flags(c, c.ecx, bsp.into(), 16);
        if c.ecx as u16 == bsp {
            c.esp = add(c, c.esp, 4);
            return Ok(TransferAbi::jump(0x2930c0));
        }
    }
    low(&mut c.eax, m.u8(at(c.esp, 3))?);
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}
