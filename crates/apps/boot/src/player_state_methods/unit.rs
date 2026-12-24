//! A player's unit: assignment, co-op respawn and airborne search.

use runtime::{CpuAbi, Guest};

use super::ops::*;
use super::{
    ENGINE, ENGINE_TABLES, Fault, GAME, OBJECTS, PLAYER_GLOBALS, PLAYERS, RECORD, Step, TAGS,
};

/// The unit's handle of the player ESI names.
fn unit_of(m: &Guest, c: &CpuAbi) -> Fault<u32> {
    get(m, c.esi, 0x2c)
}

/// `0x14cad0(player)`: gives the player the unit in EBX, releasing the old one.
pub(super) fn set_unit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_cb2c => {
            c.ecx = sx16(get16(m, c.esi, 0x28)?);
            push(c, m, c.ebp)?;
            push(c, m, c.ecx)?;
            c.eax = c.ebp;
            m.call(c, 0x16_82bf, 0x14_cb39)
        }
        0x14_cb39 => release_body(c, m),
        0x14_cb76 => drop_unit(c, m),
        0x14_cb82 => {
            put(m, c.esi, 0x2c, c.ebp)?;
            stop_input(c, m)
        }
        0x14_cb9a => take_unit(c, m),
        0x14_cbfd => mark_unit(c, m),
        0x14_cc05 => {
            let controller = get16(m, c.esi, 0x28)?;
            low16(&mut c.eax, controller.into());
            cmp16(c, controller.into(), c.ebp);
            put(m, c.esi, 0x2c, c.ebx)?;
            put(m, c.esi, 0x30, c.ebp)?;
            if u32::from(controller) == c.ebp & 0xffff {
                return engine_speed(c, m);
            }
            c.eax = sx16(controller);
            c.ecx = c.ebx;
            m.call(c, 0x18_72d0, 0x14_cc1e)
        }
        0x14_cc1e => {
            c.edx = m.u32(GAME)?;
            let kind = get(m, c.edx, 8)?;
            cmp(c, kind, 2);
            c.eax = sx8(get8(m, c.esi, 0x88)?);
            if kind == 2 {
                logic(c, c.eax);
                if c.eax == 0 {
                    c.eax = 2;
                } else {
                    cmp(c, c.eax, 1);
                    if c.eax == 1 {
                        c.eax = 3;
                    }
                }
            }
            push(c, m, c.eax)?;
            c.eax = sx16(get16(m, c.esi, 0x28)?);
            push(c, m, c.eax)?;
            c.eax = c.ebx;
            m.call(c, 0x16_82bf, 0x14_cc53)
        }
        0x14_cc53 => {
            c.esi = sx16(get16(m, c.esi, 0x28)?);
            m.call(c, 0x15_84c0, 0x14_cc5c)
        }
        0x14_cc5c => engine_speed(c, m),
        0x14_cc7e => {
            store_ss(c, m, 0, at(c.edi, 0xf0))?;
            m.call(c, 0x15_2340, 0x14_cc8b)
        }
        0x14_cc8b => {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            unit_set(c, m)
        }
        _ => {
            c.eax = m.u32(PLAYERS)?;
            c.edx = get(m, c.eax, 0x44)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.esp, 8)?;
            c.esi = logic(c, c.esi & 0xffff);
            c.esi = imul(c, c.esi, RECORD);
            c.eax = get(m, at(c.esi, c.edx), 0x2c)?;
            c.esi = add(c, c.esi, c.edx);
            cmp(c, c.eax, c.ebx);
            if c.eax == c.ebx {
                return unit_set(c, m);
            }
            push(c, m, c.ebp)?;
            c.ebp = logic(c, u32::MAX);
            cmp(c, c.eax, c.ebp);
            push(c, m, c.edi)?;
            if c.eax == c.ebp {
                c.edi = logic(c, 0);
                return stop_input(c, m);
            }
            c.edx = m.u32(OBJECTS)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.ecx = c.eax.wrapping_mul(3);
            c.eax = get(m, c.edx, 0x44)?;
            c.edi = get(m, c.eax, c.ecx.wrapping_mul(4).wrapping_add(8))?;
            let controller = get16(m, c.esi, 0x28)?;
            low16(&mut c.eax, controller.into());
            cmp16(c, controller.into(), c.ebp);
            if u32::from(controller) == c.ebp & 0xffff {
                return release_body(c, m);
            }
            c.eax = sx16(controller);
            c.ecx = c.ebp;
            m.call(c, 0x18_72d0, 0x14_cb2c)
        }
    }
}

fn unit_set(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

fn release_body(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 0x10)?;
    c.ecx = m.u32(OBJECTS)?;
    put(m, c.edi, 0x13c, c.ebp)?;
    put(m, c.edi, 0x140, c.edx)?;
    c.eax = unit_of(m, c)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = get(m, c.edx, c.eax.wrapping_mul(4).wrapping_add(8))?;
    c.eax = get(m, c.eax, 0xd4)?;
    cmp(c, c.eax, c.ebp);
    if c.eax == c.ebp {
        return drop_unit(c, m);
    }
    call(c, m, &[0x400, c.eax], 0x0b_58c0, 0x14_cb76)
}

fn drop_unit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = unit_of(m, c)?;
    c.edi = logic(c, 0);
    call(c, m, &[c.edi, c.eax], 0x0c_bf60, 0x14_cb82)
}

fn stop_input(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let controller = get16(m, c.esi, 0x28)?;
    low16(&mut c.eax, controller.into());
    cmp16(c, controller.into(), c.ebp);
    if u32::from(controller) == c.ebp & 0xffff {
        return take_unit(c, m);
    }
    c.edx = sx16(controller);
    m.call(c, 0x13_ac42, 0x14_cb9a)
}

/// Clears the old unit's state and, for a real unit, claims it.
fn take_unit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.ebx, c.ebp);
    put(m, c.esi, 0x38, c.edi)?;
    put16(m, c.esi, 0x3c, c.edi)?;
    put16(m, c.esi, 0x17c, c.edi)?;
    put16(m, c.esi, 0x17e, c.edi)?;
    if c.ebx == c.ebp {
        return unit_claimed(c, m);
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = c.ebx;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = shl(c, c.eax, 2);
    c.edi = get(m, at(c.eax, c.edx), 8)?;
    c.edx = get(m, c.esp, 0x10)?;
    put(m, c.edi, 0x13c, c.edx)?;
    put(m, c.edi, 0x140, c.ebp)?;
    c.ecx = get(m, c.ecx, 0x44)?;
    c.eax = get(m, at(c.eax, c.ecx), 8)?;
    c.eax = get(m, c.eax, 0xd4)?;
    cmp(c, c.eax, c.ebp);
    if c.eax == c.ebp {
        return mark_unit(c, m);
    }
    call(c, m, &[0x400, c.eax], 0x0b_58c0, 0x14_cbfd)
}

fn mark_unit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    call(c, m, &[1, c.ebx], 0x0c_bf60, 0x14_cc05)
}

/// With an engine variant running, the new unit takes the player's speed.
fn engine_speed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(ENGINE)?;
    c.edx = get(m, c.ecx, 0xc14)?;
    c.eax = get(m, c.edx.wrapping_mul(4), ENGINE_TABLES)?;
    logic(c, c.eax);
    if c.eax == 0 {
        return unit_claimed(c, m);
    }
    c.ecx = get(m, c.esp, 0x10)?;
    call(c, m, &[2], 0x15_88b0, 0x14_cc7e)
}

fn unit_claimed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    m.call(c, 0x15_2340, 0x14_cc8b)
}

/// Follows parent links from the object in ECX, keeping the last handle in EDX.
fn root_of(c: &mut CpuAbi, m: &Guest, headers: u32) -> Fault {
    loop {
        c.edx = c.ecx;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = c.ecx.wrapping_mul(3);
        c.eax = get(m, headers, c.ecx.wrapping_mul(4).wrapping_add(8))?;
        c.ecx = get(m, c.eax, 0x14)?;
        cmp(c, c.ecx, u32::MAX);
        if c.ecx == u32::MAX {
            return Ok(());
        }
    }
}

/// `0x14df40(out)`: the first airborne player's unit, or its vehicle.
pub(super) fn any_in_air(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_e02b => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                let flags = get8(m, c.ebp, 0x348)? & 1;
                test8(c, flags.into());
                if flags == 0 {
                    return search_air(c, m);
                }
            }
            c.edx = get(m, c.edi, 0x2c)?;
            c.eax = get(m, c.esp, 0x24)?;
            found(c, m, c.eax, c.edx)
        }
        0x14_e083 => m.call(c, 0x0b_adc0, 0x14_e088),
        0x14_e088 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return search_air(c, m);
            }
            c.ecx = m.u32(c.eax)?;
            c.edx = m.u32(TAGS)?;
            c.ecx = logic(c, c.ecx & 0xffff);
            c.ecx = shl(c, c.ecx, 4);
            c.ecx = get(m, at(c.ecx, c.edx), 8)?;
            c.edx = get(m, c.ecx, 0x1ec)?;
            c.edx = shr(c, c.edx, 6);
            let flies = c.edx & 1;
            test8(c, flies);
            if flies == 0 {
                return search_air(c, m);
            }
            let ticks = get8(m, c.eax, 0x34c)?;
            low8(&mut c.ecx, ticks.into());
            test8(c, ticks.into());
            if ticks == 0 {
                return search_air(c, m);
            }
            c.eax = get(m, c.ebp, 0x14)?;
            c.ecx = get(m, c.esp, 0x24)?;
            found(c, m, c.ecx, c.eax)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x10);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            put(m, c.esp, 0x18, u32::MAX)?;
            push(c, m, c.edi)?;
            search_air(c, m)
        }
    }
}

/// Pops the saves, answers true and stores `unit` at `out`.
fn found(c: &mut CpuAbi, m: &mut Guest, out: u32, unit: u32) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    put(m, out, 0, unit)?;
    low8(&mut c.eax, 1);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 4)
}

fn search_air(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let walk = Walk {
        index: |c| &mut c.eax,
        size: |c| &mut c.esi,
        words: |c| &mut c.edx,
        mask: |c| &mut c.edi,
    };
    loop {
        c.eax = get(m, c.esp, 0x1c)?;
        c.eax = inc(c, c.eax);
        if (c.eax as i32) < 0 {
            break;
        }
        c.ecx = m.u32(PLAYERS)?;
        let players = c.ecx;
        if !walk.next(c, m, players)? {
            break;
        }
        cmp(c, c.eax, u32::MAX);
        if c.eax == u32::MAX {
            break;
        }
        c.ecx = m.u32(PLAYERS)?;
        c.edi = get(m, c.ecx, 0x24)?;
        c.edx = get(m, c.ecx, 0x44)?;
        c.edi = imul(c, c.edi, c.eax);
        c.edi = add(c, c.edi, c.edx);
        put(m, c.esp, 0x1c, c.eax)?;
        if c.edi == 0 {
            break;
        }
        c.ebx = get(m, c.edi, 0x2c)?;
        cmp(c, c.ebx, u32::MAX);
        if c.ebx == u32::MAX {
            continue;
        }
        c.edx = m.u32(OBJECTS)?;
        c.esi = get(m, c.edx, 0x44)?;
        c.ecx = c.ebx;
        c.edx = c.ebx;
        c.edx = logic(c, c.edx & 0xffff);
        c.eax = c.edx.wrapping_mul(3);
        c.ebp = get(m, c.esi, c.eax.wrapping_mul(4).wrapping_add(8))?;
        c.edx = logic(c, u32::MAX);
        cmp(c, c.ecx, u32::MAX);
        if c.ecx != u32::MAX {
            let headers = c.esi;
            root_of(c, m, headers)?;
        }
        c.edx = logic(c, c.edx & 0xffff);
        c.ecx = c.edx.wrapping_mul(3);
        c.edx = get(m, c.esi, c.ecx.wrapping_mul(4).wrapping_add(8))?;
        c.eax = get(m, c.edx, 4)?;
        c.eax = shr(c, c.eax, 0x12);
        let airborne = c.eax & 1;
        test8(c, airborne);
        if airborne != 0 {
            c.eax = get(m, c.edi, 0x2c)?;
            c.ecx = get(m, c.esp, 0x24)?;
            return found(c, m, c.ecx, c.eax);
        }
        c.eax = get(m, c.ebp, 0x14)?;
        cmp(c, c.eax, u32::MAX);
        if c.eax != u32::MAX {
            push(c, m, 2)?;
            return m.call(c, 0x0b_af40, 0x14_e083);
        }
        let kind = get8(m, c.ebp, 0xaa)?;
        low8(&mut c.eax, kind.into());
        test8(c, kind.into());
        if kind == 0 {
            c.eax = c.ebx;
            return m.call(c, 0x0e_4050, 0x14_e02b);
        }
        cmp8(c, c.eax, 1);
        if kind != 1 {
            continue;
        }
        let ticks = get8(m, c.ebp, 0x34c)?;
        low8(&mut c.eax, ticks.into());
        test8(c, ticks.into());
        if ticks == 0 {
            continue;
        }
        c.ecx = get(m, c.edi, 0x2c)?;
        c.edx = get(m, c.esp, 0x24)?;
        return found(c, m, c.edx, c.ecx);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, 0);
    logic(c, 0);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 4)
}

/// `0x14cdd0`: counts down the co-op respawn delay, finds why respawn is
/// blocked and, when it is not, respawns the dead players at the living one.
pub(super) fn coop_respawn(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_ce6b => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return m.call(c, 0x1c_a670, 0x14_ce7f);
            }
            blocked(c, m, 4)?;
            find_living(c, m)
        }
        0x14_ce7f => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                blocked(c, m, 5)?;
            }
            find_living(c, m)
        }
        0x14_ceba => {
            c.edx = logic(c, u32::MAX);
            cmp(c, c.eax, c.edx);
            if c.eax == c.edx {
                c.ebp = get(m, c.ebx, 0x20)?;
                put(m, c.esp, 0x2c, c.edx)?;
                c.edi = logic(c, 0);
            } else {
                c.ecx = get(m, c.ebx, 0x24)?;
                c.ebp = get(m, c.ebx, 0x44)?;
                c.ecx = imul(c, c.ecx, c.eax);
                c.esi = sx16(get16(m, c.ecx, c.ebp)?);
                c.ecx = add(c, c.ecx, c.ebp);
                c.esi = shl(c, c.esi, 16);
                c.esi = logic(c, c.esi | c.eax);
                c.ebp = c.eax;
                put(m, c.esp, 0x2c, c.esi)?;
                c.edi = c.ecx;
            }
            living(c, m)
        }
        0x14_cf34 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return remember(c, m);
            }
            c.eax = c.esi;
            m.call(c, 0x0e_4050, 0x14_cf3f)
        }
        0x14_cf3f => airborne(c, m),
        0x14_cf48 => {
            logic(c, c.eax);
            if c.eax == 0 {
                return remember(c, m);
            }
            let ticks = get8(m, c.eax, 0x34c)?;
            low8(&mut c.ecx, ticks.into());
            test8(c, ticks.into());
            low8(&mut c.eax, u32::from(ticks != 0));
            airborne(c, m)
        }
        0x14_cfc9 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return give_up(c, m);
            }
            respawn_next(c, m)
        }
        0x14_cff0 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return failed(c, m);
            }
            c.edx = get(m, c.esp, 0x10)?;
            push(c, m, c.edx)?;
            c.esi = at(c.esp, 0x18);
            m.call(c, 0x14_e970, 0x14_d002)
        }
        0x14_d002 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return failed(c, m);
            }
            iterate(c, m)
        }
        0x14_d014 => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                return respawn_next(c, m);
            }
            let failures = get8(m, c.esp, 0xf)?;
            low8(&mut c.eax, failures.into());
            test8(c, failures.into());
            if failures != 0 {
                return respawned(c, m);
            }
            give_up(c, m)
        }
        _ => {
            c.eax = m.u32(0x51_0c50)?;
            c.esp = sub(c, c.esp, 0x24);
            push(c, m, c.esi)?;
            c.esi = m.u32(PLAYER_GLOBALS)?;
            c.ecx = get(m, c.esi, 0xa0)?;
            logic(c, c.ecx);
            put16(m, c.esi, 0x9c, 0)?;
            if c.ecx as i32 > 0 {
                logic(c, c.eax);
                let mut held = false;
                if c.eax != 0 {
                    let paused = get8(m, c.eax, 5)?;
                    low8(&mut c.edx, paused.into());
                    test8(c, paused.into());
                    held = paused != 0;
                }
                if !held {
                    c.ecx = dec(c, c.ecx);
                    put(m, c.esi, 0xa0, c.ecx)?;
                }
            }
            let waiting = get8(m, c.esi, 0x9e)?;
            low8(&mut c.ecx, waiting.into());
            test8(c, waiting.into());
            if waiting == 0 {
                return finished(c, m);
            }
            check_blocks(c, m)
        }
    }
}

/// `dec r32`: CF stands.
fn dec(c: &mut CpuAbi, value: u32) -> u32 {
    let carry = (c.eflags & CF, c.eflags_defined & CF);
    cmp(c, value, 1);
    c.eflags = c.eflags & !CF | carry.0;
    c.eflags_defined = c.eflags_defined & !CF | carry.1;
    value.wrapping_sub(1)
}

fn blocked(c: &mut CpuAbi, m: &mut Guest, reason: u32) -> Fault {
    put16(m, c.esi, 0x9c, reason)
}

fn check_blocks(c: &mut CpuAbi, m: &mut Guest) -> Step {
    logic(c, c.eax);
    if c.eax != 0 {
        let paused = get8(m, c.eax, 5)?;
        low8(&mut c.ecx, paused.into());
        test8(c, paused.into());
        if paused != 0 {
            blocked(c, m, 2)?;
            return find_living(c, m);
        }
    }
    let held = get8(m, c.esi, 0x9f)?;
    low8(&mut c.eax, held.into());
    test8(c, held.into());
    if held != 0 {
        return find_living(c, m);
    }
    c.eax = get(m, c.esi, 0xa0)?;
    logic(c, c.eax);
    if c.eax as i32 > 0 {
        blocked(c, m, 3)?;
        return find_living(c, m);
    }
    c.eax = m.u32(GAME)?;
    let cinematic = get8(m, c.eax, 0x1121)?;
    low8(&mut c.ecx, cinematic.into());
    test8(c, cinematic.into());
    if cinematic != 0 {
        blocked(c, m, 8)?;
        return find_living(c, m);
    }
    c.ecx = at(c.esp, 8);
    push(c, m, c.ecx)?;
    m.call(c, 0x0c_c170, 0x14_ce6b)
}

fn find_living(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let reason = get16(m, c.esi, 0x9c)?;
    cmp16(c, reason.into(), 0);
    if reason != 0 {
        return finished(c, m);
    }
    push(c, m, c.ebx)?;
    c.ebx = m.u32(PLAYERS)?;
    push(c, m, c.ebp)?;
    c.ebp = logic(c, u32::MAX);
    put(m, c.esp, 0x10, c.ebp)?;
    push(c, m, c.edi)?;
    next_living(c, m)
}

fn next_living(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = at(c.ebp, 1);
    c.ecx = c.ebx;
    m.call(c, 0x16_bc00, 0x14_ceba)
}

/// Judges the player EDI names, when there is one.
fn living(c: &mut CpuAbi, m: &mut Guest) -> Step {
    logic(c, c.edi);
    put(m, c.esp, 0x24, c.edi)?;
    if c.edi == 0 {
        return dead_search(c, m);
    }
    c.esi = get(m, c.edi, 0x2c)?;
    cmp(c, c.esi, u32::MAX);
    if c.esi == u32::MAX {
        return next_living(c, m);
    }
    c.edx = m.u32(OBJECTS)?;
    c.edx = get(m, c.edx, 0x44)?;
    c.ecx = c.esi;
    loop {
        c.eax = c.ecx;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = c.ecx.wrapping_mul(3);
        c.ecx = get(m, c.edx, c.ecx.wrapping_mul(4).wrapping_add(8))?;
        c.ecx = get(m, c.ecx, 0x14)?;
        cmp(c, c.ecx, u32::MAX);
        if c.ecx == u32::MAX {
            break;
        }
    }
    cmp(c, c.eax, c.esi);
    if c.eax == c.esi {
        push(c, m, 1)?;
        c.eax = c.esi;
        return m.call(c, 0x0b_adc0, 0x14_cf34);
    }
    push(c, m, 2)?;
    m.call(c, 0x0b_adc0, 0x14_cf48)
}

fn airborne(c: &mut CpuAbi, m: &mut Guest) -> Step {
    test8(c, c.eax);
    if c.eax as u8 == 0 {
        return remember(c, m);
    }
    c.ecx = m.u32(PLAYER_GLOBALS)?;
    put16(m, c.ecx, 0x9c, 6)?;
    next_living(c, m)
}

/// Keeps the unit and position of a player the others can respawn at.
fn remember(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.edi, 0x2c)?;
    c.eax = c.ecx;
    c.eax = logic(c, c.eax & 0xffff);
    c.edx = c.eax.wrapping_mul(3);
    c.eax = m.u32(OBJECTS)?;
    c.eax = get(m, c.eax, 0x44)?;
    c.eax = get(m, c.eax, c.edx.wrapping_mul(4).wrapping_add(8))?;
    c.eax = add(c, c.eax, 0x30);
    put(m, c.esp, 0x14, c.ecx)?;
    c.ecx = m.u32(c.eax)?;
    c.edx = get(m, c.eax, 4)?;
    c.eax = get(m, c.eax, 8)?;
    put(m, c.esp, 0x18, c.ecx)?;
    put(m, c.esp, 0x1c, c.edx)?;
    put(m, c.esp, 0x20, c.eax)?;
    next_living(c, m)
}

fn dead_search(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let anchor = get(m, c.esp, 0x14)?;
    cmp(c, anchor, c.edx);
    c.edi = pop(c, m)?;
    if anchor == c.edx {
        return respawned(c, m);
    }
    c.esi = at(c.esp, 0x20);
    put8(m, c.esp, 0xf, 0)?;
    put(m, c.esp, 0x24, c.ebx)?;
    put(m, c.esp, 0x2c, c.edx)?;
    put(m, c.esp, 0x28, c.edx)?;
    m.call(c, 0x06_b380, 0x14_cfc9)
}

fn respawn_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, 0x20)?;
    let flags = get16(m, c.ecx, 2)?;
    low16(&mut c.eax, flags.into());
    test8(c, u32::from(flags & 2));
    if flags & 2 != 0 {
        return iterate(c, m);
    }
    test8(c, u32::from(flags & 1));
    if flags & 1 == 0 {
        return iterate(c, m);
    }
    let unit = get(m, c.ecx, 0x2c)?;
    cmp(c, unit, u32::MAX);
    if unit != u32::MAX {
        return iterate(c, m);
    }
    c.ebx = get(m, c.esp, 0x28)?;
    push(c, m, c.ebx)?;
    m.call(c, 0x14_f2e0, 0x14_cff0)
}

fn failed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    put8(m, c.esp, 0xf, 1)?;
    iterate(c, m)
}

fn iterate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = at(c.esp, 0x20);
    m.call(c, 0x06_b380, 0x14_d014)
}

fn give_up(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(PLAYER_GLOBALS)?;
    put8(m, c.eax, 0x9e, 0)?;
    respawned(c, m)
}

fn respawned(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    finished(c, m)
}

fn finished(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x24);
    m.ret(c, 0)
}
