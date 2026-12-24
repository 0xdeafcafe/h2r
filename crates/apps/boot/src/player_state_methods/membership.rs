//! Swapping and reseating players.

use runtime::{CpuAbi, Guest};

use super::ops::*;
use super::{ENGINE, ENGINE_TABLES, Fault, GAME, PLAYER_GLOBALS, PLAYERS, RECORD, Step};

/// The dwords of one player record.
const RECORD_WORDS: u32 = 0x87;
/// Two remembered player indices, forgotten when their player moves.
const REMEMBERED: u32 = 0x4f_55cc;

/// `0x14c320(from, to)`: exchanges two player slots.
pub(super) fn swap(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_c3c7 => {
            c.edi = get(m, c.ebp, 8)?;
            save_second(c, m)
        }
        0x14_c407 => {
            c.edi = get(m, c.ebp, 8)?;
            write_first(c, m)
        }
        0x14_c418 => {
            c.esi = get(m, c.edx, 0x44)?;
            c.ebx = c.eax;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = imul(c, c.eax, RECORD);
            c.eax = add(c, c.eax, c.esi);
            put(m, c.esp, 0x14, c.ebx)?;
            c.ecx = RECORD_WORDS;
            c.esi = at(c.esp, 0x20);
            install_record(c, m)?;
            write_second(c, m)
        }
        0x14_c453 => {
            c.esi = get(m, c.edx, 0x44)?;
            c.ebx = c.eax;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = imul(c, c.eax, RECORD);
            c.eax = add(c, c.eax, c.esi);
            put(m, c.esp, 0x18, c.ebx)?;
            c.ecx = RECORD_WORDS;
            c.esi = at(c.esp, 0x240);
            install_record(c, m)?;
            engine_swap(c, m)
        }
        0x14_c4a9 => first_notice(c, m),
        0x14_c4c0 => {
            c.eax = m.u32(GAME)?;
            let engine = get(m, c.eax, 8)?;
            cmp(c, engine, c.edi);
            if engine == c.edi {
                forget(c, m)?;
            }
            c.esi = get(m, c.esp, 0x14)?;
            m.call(c, 0x1c_80f0, 0x14_c4f2)
        }
        0x14_c4f2 => second_notice(c, m),
        0x14_c504 => {
            c.ecx = m.u32(GAME)?;
            let engine = get(m, c.ecx, 8)?;
            cmp(c, engine, c.edi);
            if engine == c.edi {
                forget(c, m)?;
            }
            c.esi = get(m, c.esp, 0x18)?;
            m.call(c, 0x1c_80f0, 0x14_c537)
        }
        0x14_c537 => swapped(c, m),
        _ => {
            push(c, m, c.ebp)?;
            c.ebp = c.esp;
            c.esp = logic(c, c.esp & !7);
            c.esp = sub(c, c.esp, 0x454);
            c.edx = m.u32(PLAYERS)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = get(m, c.ebp, 8)?;
            c.ecx = logic(c, u32::MAX);
            c.esi = logic(c, 0);
            save_first(c, m)
        }
    }
}

/// The record of the player at EDI, and at EBX, when each is in use.
fn find_records(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    cmp(c, c.edi, c.ecx);
    if c.edi != c.ecx {
        logic(c, c.edi);
        if c.edi as i32 >= 0 {
            let size = get(m, c.edx, 0x38)?;
            cmp(c, c.edi, size);
            if (c.edi as i32) < size as i32 {
                c.eax = get(m, c.edx, 0x24)?;
                c.ebx = get(m, c.edx, 0x44)?;
                c.eax = imul(c, c.eax, c.edi);
                c.eax = add(c, c.eax, c.ebx);
                let salt = get16(m, c.eax, 0)?;
                cmp16(c, salt.into(), c.esi);
                if u32::from(salt) != c.esi & 0xffff {
                    c.esi = c.eax;
                }
            }
        }
    }
    c.ebx = get(m, c.ebp, 0xc)?;
    cmp(c, c.ebx, c.ecx);
    put(m, c.esp, 0x1c, 0)?;
    if c.ebx == c.ecx {
        return Ok(());
    }
    logic(c, c.ebx);
    if (c.ebx as i32) < 0 {
        return Ok(());
    }
    let size = get(m, c.edx, 0x38)?;
    cmp(c, c.ebx, size);
    if c.ebx as i32 >= size as i32 {
        return Ok(());
    }
    c.eax = get(m, c.edx, 0x24)?;
    c.eax = imul(c, c.eax, c.ebx);
    let data = get(m, c.edx, 0x44)?;
    c.eax = add(c, c.eax, data);
    let salt = get16(m, c.eax, 0)?;
    cmp16(c, salt.into(), 0);
    if salt != 0 {
        put(m, c.esp, 0x1c, c.eax)?;
    }
    Ok(())
}

/// The datum of the player at `index` into EAX.
fn datum(c: &mut CpuAbi, m: &Guest, index: u32) -> Fault {
    c.eax = get(m, c.edx, 0x24)?;
    c.ecx = get(m, c.edx, 0x44)?;
    c.eax = imul(c, c.eax, index);
    c.eax = sx16(get16(m, c.eax, c.ecx)?);
    c.eax = shl(c, c.eax, 16);
    c.eax = logic(c, c.eax | index);
    Ok(())
}

fn save_first(c: &mut CpuAbi, m: &mut Guest) -> Step {
    find_records(c, m)?;
    logic(c, c.esi);
    put(m, c.esp, 0xc, c.ecx)?;
    put(m, c.esp, 0x14, c.ecx)?;
    put(m, c.esp, 0x10, c.ecx)?;
    put(m, c.esp, 0x18, c.ecx)?;
    if c.esi == 0 {
        return save_second(c, m);
    }
    cmp(c, c.edi, c.ecx);
    c.eax = c.ecx;
    if c.edi != c.ecx {
        let index = c.edi;
        datum(c, m, index)?;
    }
    c.ecx = RECORD_WORDS;
    c.edi = at(c.esp, 0x20);
    put(m, c.esp, 0xc, c.eax)?;
    movs(c, m)?;
    m.call(c, 0x16_ba40, 0x14_c3c7)
}

fn save_second(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x1c)?;
    logic(c, c.eax);
    if c.eax == 0 {
        return write_first(c, m);
    }
    c.eax = logic(c, u32::MAX);
    cmp(c, c.ebx, u32::MAX);
    if c.ebx != u32::MAX {
        let index = c.ebx;
        datum(c, m, index)?;
    }
    c.esi = get(m, c.esp, 0x1c)?;
    c.ecx = RECORD_WORDS;
    c.edi = at(c.esp, 0x240);
    put(m, c.esp, 0x10, c.eax)?;
    movs(c, m)?;
    m.call(c, 0x16_ba40, 0x14_c407)
}

fn write_first(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let first = get(m, c.esp, 0xc)?;
    cmp(c, first, u32::MAX);
    if first == u32::MAX {
        return write_second(c, m);
    }
    c.edi = c.ebx;
    m.call(c, 0x16_b990, 0x14_c418)
}

/// Copies the saved record at ESI over the new slot at EAX, under its salt.
fn install_record(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.edi = c.eax;
    c.ebx = sar(c, c.ebx, 16);
    movs(c, m)?;
    c.edi = get(m, c.ebp, 8)?;
    put16(m, c.eax, 0, c.ebx)?;
    c.ebx = get(m, c.ebp, 0xc)?;
    Ok(())
}

fn write_second(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let second = get(m, c.esp, 0x10)?;
    cmp(c, second, u32::MAX);
    if second == u32::MAX {
        return engine_swap(c, m);
    }
    m.call(c, 0x16_b990, 0x14_c453)
}

fn engine_swap(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(ENGINE)?;
    c.edx = get(m, c.eax, 0xc14)?;
    c.ecx = get(m, c.edx.wrapping_mul(4), ENGINE_TABLES)?;
    logic(c, c.ecx);
    if c.ecx == 0 {
        return first_notice(c, m);
    }
    push(c, m, c.ebx)?;
    c.edx = at(c.eax, 0x304);
    c.ebx = c.edi;
    m.call(c, 0x1e_9e80, 0x14_c4a9)
}

fn first_notice(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = get(m, c.esp, 0xc)?;
    cmp(c, c.ebx, u32::MAX);
    c.edi = 1;
    if c.ebx == u32::MAX {
        return second_notice(c, m);
    }
    c.eax = get(m, c.esp, 0x14)?;
    m.call(c, 0x15_8000, 0x14_c4c0)
}

fn second_notice(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = get(m, c.esp, 0x10)?;
    cmp(c, c.ebx, u32::MAX);
    if c.ebx == u32::MAX {
        return swapped(c, m);
    }
    c.eax = get(m, c.esp, 0x18)?;
    m.call(c, 0x15_8000, 0x14_c504)
}

/// Drops the remembered indices naming the player at EBX.
fn forget(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = m.u32(REMEMBERED)?;
    c.edx = m.u32(c.eax)?;
    c.ecx = c.ebx;
    cmp(c, c.edx, c.ecx);
    if c.edx == c.ecx {
        put(m, c.eax, 0, u32::MAX)?;
    }
    let other = get(m, c.eax, 0x1c)?;
    cmp(c, other, c.ecx);
    if other == c.ecx {
        put(m, c.eax, 0x1c, u32::MAX)?;
    }
    Ok(())
}

fn swapped(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 8)
}

/// Players by slot, for the walks that hold the array in EBP.
const BY_EDX: Walk = Walk {
    index: |c| &mut c.edx,
    size: |c| &mut c.esi,
    words: |c| &mut c.eax,
    mask: |c| &mut c.edi,
};
const BY_EAX: Walk = Walk {
    index: |c| &mut c.eax,
    size: |c| &mut c.esi,
    words: |c| &mut c.edx,
    mask: |c| &mut c.edi,
};

/// `0x14c630(mask, machines)`: takes the new machine identifiers, moving each
/// player to the machine's new index or removing it.
pub(super) fn set_machines(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_c7f9 => {
            c.ebx = m.u32(PLAYERS)?;
            remove_next(c, m)
        }
        0x14_c85f => machines_done(c, m),
        _ => {
            c.esp = sub(c, c.esp, 0xa8);
            c.eax = m.u32(PLAYER_GLOBALS)?;
            c.ecx = get(m, c.eax, 0x2c)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            put(m, c.esp, 0x14, c.ecx)?;
            c.esi = at(c.eax, 0x30);
            c.ecx = 0x18;
            c.edi = at(c.esp, 0x58);
            movs(c, m)?;
            c.eax = logic(c, u32::MAX);
            c.ecx = 0x10;
            c.edi = at(c.esp, 0x18);
            c.edx = at(c.esp, 0x58);
            stos(c, m)?;
            c.ebx = logic(c, 0);
            put(m, c.esp, 0x10, c.edx)?;
            map_machines(c, m)?;
            c.ebx = m.u32(PLAYERS)?;
            c.esi = c.ebx;
            c.edi = logic(c, u32::MAX);
            remove_next(c, m)
        }
    }
}

/// `[esp+18h..]`: where each old machine index went.
fn map_machines(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    loop {
        c.ecx = c.ebx;
        c.eax = 1;
        c.eax = shl(c, c.eax, c.ecx);
        c.ecx = get(m, c.esp, 0x14)?;
        if logic(c, c.ecx & c.eax) != 0 {
            c.edx = get(m, c.esp, 0xc0)?;
            c.eax = logic(c, 0);
            loop {
                c.ecx = c.eax;
                c.esi = 1;
                c.esi = shl(c, c.esi, c.ecx);
                let mask = get(m, c.esp, 0xbc)?;
                if logic(c, mask & c.esi) != 0 {
                    c.edi = get(m, c.esp, 0x10)?;
                    c.ecx = 3;
                    c.esi = c.edx;
                    c.ebp = logic(c, 0);
                    if cmps_words(c, m)? {
                        put(m, c.esp, c.ebx.wrapping_mul(4).wrapping_add(0x18), c.eax)?;
                        break;
                    }
                }
                c.eax = inc(c, c.eax);
                c.edx = add(c, c.edx, 6);
                cmp(c, c.eax, 0x10);
                if c.eax as i32 >= 0x10 {
                    break;
                }
            }
        }
        c.ecx = get(m, c.esp, 0x10)?;
        c.ebx = inc(c, c.ebx);
        c.ecx = add(c, c.ecx, 6);
        cmp(c, c.ebx, 0x10);
        put(m, c.esp, 0x10, c.ecx)?;
        if c.ebx as i32 >= 0x10 {
            return Ok(());
        }
    }
}

/// Removes every player whose machine is gone.
fn remove_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let walk = Walk {
        index: |c| &mut c.eax,
        size: |c| &mut c.edi,
        words: |c| &mut c.edx,
        mask: |c| &mut c.ebp,
    };
    loop {
        c.eax = at(c.edi, 1);
        logic(c, c.eax);
        if (c.eax as i32) < 0 || !walk.next(c, m, c.esi)? {
            break;
        }
        cmp(c, c.eax, u32::MAX);
        if c.eax == u32::MAX {
            break;
        }
        c.ecx = get(m, c.esi, 0x24)?;
        c.edx = get(m, c.esi, 0x44)?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = add(c, c.ecx, c.edx);
        c.edx = sx16(get16(m, c.ecx, 0)?);
        let machine = get16(m, c.ecx, 0x1a)?;
        low16(&mut c.ecx, machine.into());
        c.edx = shl(c, c.edx, 16);
        c.edx = logic(c, c.edx | c.eax);
        cmp16(c, machine.into(), 0xffff);
        c.edi = c.eax;
        if machine == 0xffff {
            continue;
        }
        c.eax = sx16(machine);
        let moved = get(m, c.esp, c.eax.wrapping_mul(4).wrapping_add(0x18))?;
        cmp(c, moved, u32::MAX);
        if moved != u32::MAX {
            continue;
        }
        return call(c, m, &[c.edx], 0x15_2df0, 0x14_c7f9);
    }
    store_machines(c, m)
}

fn store_machines(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = m.u32(PLAYER_GLOBALS)?;
    c.ecx = get(m, c.esp, 0xbc)?;
    c.esi = get(m, c.esp, 0xc0)?;
    put(m, c.ebp, 0x2c, c.ecx)?;
    c.edi = at(c.ebp, 0x30);
    c.ecx = 0x18;
    movs(c, m)?;
    c.eax = logic(c, u32::MAX);
    loop {
        c.eax = inc(c, c.eax);
        if (c.eax as i32) < 0 || !BY_EAX.next(c, m, c.ebx)? {
            break;
        }
        cmp(c, c.eax, u32::MAX);
        if c.eax == u32::MAX {
            break;
        }
        c.ecx = get(m, c.ebx, 0x24)?;
        c.edx = get(m, c.ebx, 0x44)?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = add(c, c.ecx, c.edx);
        if c.ecx == 0 {
            break;
        }
        let machine = get16(m, c.ecx, 0x1a)?;
        low16(&mut c.edx, machine.into());
        cmp16(c, machine.into(), 0xffff);
        if machine == 0xffff {
            continue;
        }
        c.edx = sx16(machine);
        c.edx = get(m, c.esp, c.edx.wrapping_mul(4).wrapping_add(0x18))?;
        cmp(c, c.edx, u32::MAX);
        if c.edx == u32::MAX {
            continue;
        }
        put16(m, c.ecx, 0x1a, c.edx)?;
    }
    let local = get8(m, c.ebp, 0x90)?;
    low8(&mut c.eax, local.into());
    test8(c, local.into());
    if local == 0 {
        return machines_done(c, m);
    }
    c.edx = get(m, c.esp, 0xc0)?;
    c.eax = logic(c, 0);
    loop {
        c.ecx = c.eax;
        c.esi = 1;
        c.esi = shl(c, c.esi, c.ecx);
        c.ecx = get(m, c.esp, 0xbc)?;
        if logic(c, c.ecx & c.esi) != 0 {
            c.ecx = 3;
            c.edi = at(c.ebp, 0x91);
            c.esi = c.edx;
            c.ebx = logic(c, 0);
            if cmps_words(c, m)? {
                return reseat(c, m);
            }
        }
        c.eax = inc(c, c.eax);
        c.edx = add(c, c.edx, 6);
        cmp(c, c.eax, 0x10);
        if c.eax as i32 >= 0x10 {
            return machines_done(c, m);
        }
    }
}

/// The local machine is at index EAX now.
fn reseat(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.eax, u32::MAX);
    if c.eax == u32::MAX {
        return machines_done(c, m);
    }
    let index = get(m, c.ebp, 0x98)?;
    cmp(c, index, u32::MAX);
    if index != u32::MAX {
        put(m, c.ebp, 0x98, c.eax)?;
        return machines_done(c, m);
    }
    c.ebp = add(c, c.ebp, 0x91);
    call(c, m, &[c.ebp], 0x14_c880, 0x14_c85f)
}

fn machines_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0xa8);
    m.ret(c, 8)
}

/// `0x14c880(machine)`: names the local machine and moves the local players'
/// controllers to the players it now holds.
pub(super) fn set_local_machine(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_c9d5 => {
            c.eax = sx16(get16(m, c.esi, 0x28)?);
            push(c, m, u32::MAX)?;
            push(c, m, c.eax)?;
            c.eax = logic(c, u32::MAX);
            m.call(c, 0x16_82bf, 0x14_c9e4)
        }
        0x14_c9e4 => {
            c.edx = sx16(get16(m, c.esi, 0x28)?);
            c.eax = m.u32(PLAYER_GLOBALS)?;
            c.ecx = logic(c, u32::MAX);
            put(m, c.eax, c.edx.wrapping_mul(4).wrapping_add(0xc), c.ecx)?;
            dec_word(c, m, at(c.eax, 8))?;
            put16(m, c.esi, 0x28, c.ecx)?;
            unseat_user(c, m)?;
            unseat_next(c, m)
        }
        0x14_cabc => {
            c.edx = get(m, c.esi, 0x20)?;
            call(c, m, &[c.edx, c.edi], 0x14_f270, 0x14_cac6)
        }
        0x14_cac6 => seat_next(c, m),
        _ => {
            c.esp = sub(c, c.esp, 0xc);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x18)?;
            logic(c, c.ebp);
            low8(&mut c.eax, u32::from(c.ebp != 0));
            logic(c, c.ebp);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            put8(m, c.esp, 0x13, c.eax)?;
            put(m, c.esp, 0x14, u32::MAX)?;
            if c.ebp != 0 {
                find_machine(c, m)?;
            }
            c.edx = m.u32(PLAYER_GLOBALS)?;
            let known = get8(m, c.edx, 0x90)?;
            cmp8(c, c.eax, known.into());
            if c.eax as u8 == known {
                test8(c, c.eax);
                let mut same = true;
                if c.eax as u8 != 0 {
                    c.ecx = 3;
                    c.edi = at(c.edx, 0x91);
                    c.esi = c.ebp;
                    c.eax = logic(c, 0);
                    same = cmps_words(c, m)?;
                }
                if same {
                    c.ecx = get(m, c.esp, 0x14)?;
                    let index = get(m, c.edx, 0x98)?;
                    cmp(c, c.ecx, index);
                    if c.ecx == index {
                        return local_done(c, m);
                    }
                }
            }
            c.ebp = m.u32(PLAYERS)?;
            c.ebx = logic(c, u32::MAX);
            unseat_next(c, m)
        }
    }
}

/// The new machine's index among the sixteen, into `[esp+14h]`.
fn find_machine(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.edx = m.u32(PLAYER_GLOBALS)?;
    c.ecx = get(m, c.edx, 0x2c)?;
    c.eax = logic(c, 0);
    put(m, c.esp, 0x18, c.ecx)?;
    c.edx = add(c, c.edx, 0x30);
    loop {
        c.ecx = c.eax;
        c.esi = 1;
        c.esi = shl(c, c.esi, c.ecx);
        c.ecx = get(m, c.esp, 0x18)?;
        if logic(c, c.ecx & c.esi) != 0 {
            c.ecx = 3;
            c.edi = c.edx;
            c.esi = c.ebp;
            c.ebx = logic(c, 0);
            if cmps_words(c, m)? {
                put(m, c.esp, 0x14, c.eax)?;
            }
        }
        c.eax = inc(c, c.eax);
        c.edx = add(c, c.edx, 6);
        cmp(c, c.eax, 0x10);
        if c.eax as i32 >= 0x10 {
            break;
        }
    }
    let present = get8(m, c.esp, 0x13)?;
    low8(&mut c.eax, present.into());
    Ok(())
}

/// Frees the machine-user slot of the player at EDI records into the array.
fn unseat_user(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = m.u32(PLAYERS)?;
    c.eax = get(m, c.eax, 0x44)?;
    c.ecx = get(m, at(c.eax, c.edi), 0x24)?;
    c.eax = add(c, c.eax, c.edi);
    cmp(c, c.ecx, u32::MAX);
    if c.ecx != u32::MAX {
        c.edx = m.u32(PLAYER_GLOBALS)?;
        c.esi = logic(c, u32::MAX);
        put(m, c.edx, c.ecx.wrapping_mul(4).wrapping_add(0x1c), c.esi)?;
        dec_word(c, m, at(c.edx, 0xa))?;
        put(m, c.eax, 0x24, c.esi)?;
    }
    Ok(())
}

/// Takes every player off its controller and user, then records the machine.
fn unseat_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.edx = at(c.ebx, 1);
        logic(c, c.edx);
        if (c.edx as i32) < 0 || !BY_EDX.next(c, m, c.ebp)? {
            break;
        }
        cmp(c, c.edx, u32::MAX);
        if c.edx == u32::MAX {
            break;
        }
        c.eax = get(m, c.ebp, 0x24)?;
        c.esi = get(m, c.ebp, 0x44)?;
        c.eax = imul(c, c.eax, c.edx);
        c.eax = add(c, c.eax, c.esi);
        c.eax = sx16(get16(m, c.eax, 0)?);
        c.eax = shl(c, c.eax, 16);
        c.eax = logic(c, c.eax | c.edx);
        c.eax = logic(c, c.eax & 0xffff);
        c.edi = c.eax;
        c.edi = imul(c, c.edi, RECORD);
        c.ebx = c.edx;
        c.edx = m.u32(PLAYERS)?;
        c.esi = get(m, c.edx, 0x44)?;
        let controller = get16(m, at(c.esi, c.edi), 0x28)?;
        low16(&mut c.eax, controller.into());
        c.esi = add(c, c.esi, c.edi);
        cmp16(c, controller.into(), 0xffff);
        if controller != 0xffff {
            c.eax = sx16(controller);
            c.ecx = logic(c, u32::MAX);
            return m.call(c, 0x18_72d0, 0x14_c9d5);
        }
        unseat_user(c, m)?;
    }
    record_machine(c, m)
}

fn record_machine(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let present = get8(m, c.esp, 0x13)?;
    low8(&mut c.ecx, present.into());
    c.eax = m.u32(PLAYER_GLOBALS)?;
    c.edx = get(m, c.esp, 0x14)?;
    put8(m, c.eax, 0x90, c.ecx)?;
    test8(c, c.ecx);
    put(m, c.eax, 0x98, c.edx)?;
    c.ecx = at(c.eax, 0x91);
    if present != 0 {
        c.edx = c.ecx;
        c.ecx = get(m, c.esp, 0x20)?;
        c.esi = m.u32(c.ecx)?;
        put(m, c.edx, 0, c.esi)?;
        let tail = get16(m, c.ecx, 4)?;
        low16(&mut c.ecx, tail.into());
        put16(m, c.edx, 4, c.ecx)?;
    } else {
        c.edx = logic(c, 0);
        put(m, c.ecx, 0, c.edx)?;
        put16(m, c.ecx, 4, c.edx)?;
    }
    let index = get(m, c.eax, 0x98)?;
    cmp(c, index, u32::MAX);
    if index == u32::MAX {
        return local_done(c, m);
    }
    c.ebx = m.u32(PLAYERS)?;
    c.ebp = logic(c, u32::MAX);
    seat_next(c, m)
}

/// Seats each of the local machine's players.
fn seat_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = at(c.ebp, 1);
        logic(c, c.eax);
        if (c.eax as i32) < 0 || !BY_EAX.next(c, m, c.ebx)? {
            break;
        }
        cmp(c, c.eax, u32::MAX);
        if c.eax == u32::MAX {
            break;
        }
        c.esi = get(m, c.ebx, 0x24)?;
        c.edx = get(m, c.ebx, 0x44)?;
        c.esi = imul(c, c.esi, c.eax);
        c.edi = sx16(get16(m, c.esi, c.edx)?);
        c.esi = add(c, c.esi, c.edx);
        c.edx = sx16(get16(m, c.esi, 0x1a)?);
        c.edi = shl(c, c.edi, 16);
        c.edi = logic(c, c.edi | c.eax);
        c.ebp = c.eax;
        c.eax = m.u32(PLAYER_GLOBALS)?;
        let local = get(m, c.eax, 0x98)?;
        cmp(c, c.edx, local);
        if c.edx != local {
            continue;
        }
        c.ecx = sx16(get16(m, c.esi, 0x1c)?);
        return call(c, m, &[c.ecx, c.edi], 0x14_f190, 0x14_cabc);
    }
    local_done(c, m)
}

fn local_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    m.ret(c, 4)
}
