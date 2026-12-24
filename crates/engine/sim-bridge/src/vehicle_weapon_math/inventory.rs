//! `0x0ffc60(stack: unit's weapon, source weapon, pickup, sound source, out
//! rounds) -> al`: move a picked-up weapon's rounds into the held one's
//! magazines; `ret 0x14`.

use runtime::{CpuAbi, Guest, TransferAbi};

use super::cpu::*;

const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const GAME: u32 = 0x4e_6948;
const DIRTY: u32 = 0x0b_7360;
/// The loop headers. Both loops count in 16 bits against a 32-bit total, so
/// a total past `0x7fff` never ends. As a lifted loop does at its back-edge,
/// each then hands its header back to dispatch, once a wrap, where the thread
/// can be interrupted or preempted.
const MAGAZINE_LOOP: u32 = 0x0f_fcf4;
const LIST_LOOP: u32 = 0x0f_fd80;

/// How a walk of the magazine's ammunition list ended.
enum Walked {
    Found,
    Absent,
    /// Hand `LIST_LOOP` back to dispatch.
    Yield,
}

pub(super) fn take_rounds(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x20);
    c.eax = g.u32(OBJECTS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    c.eax = g.u32(at(c.esp, 0x24))?;
    c.eax = and(c, c.eax, 0xffff);
    c.edx = c.eax.wrapping_mul(3);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.ecx, c.edx.wrapping_mul(4).wrapping_add(8)))?;
    c.eax = g.u32(c.ebp)?;
    c.edx = g.u32(TAGS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.eax, c.edx).wrapping_add(8))?;
    c.eax = g.u32(at(c.esp, 0x34))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.eax = shl(c, c.eax, 2);
    c.ebx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.ecx = g.u32(c.ebx)?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.edx = g.u32(at(c.ecx, c.edx).wrapping_add(8))?;
    c.ecx = g.u32(at(c.esp, 0x40))?;
    set_u16(g, c.ecx, 0)?;
    c.ecx = g.u32(at(c.esi, 0x2c0))?;
    g.set_u32(at(c.esp, 0x28), c.eax)?;
    set_low8(&mut c.eax, 0);
    test8(c, 0);
    test(c, c.ecx);
    g.set_u32(at(c.esp, 0x14), c.ebp)?;
    g.set_u32(at(c.esp, 0x20), c.esi)?;
    g.set_u32(at(c.esp, 0x24), c.edx)?;
    g.set_u8(at(c.esp, 0xf), 0)?;
    g.set_u8(at(c.esp, 0xe), c.eax as u8)?;
    g.set_u32(at(c.esp, 0x10), 0)?;
    if less_or_equal(c) {
        return leave(c, g);
    }
    push(c, g, c.edi)?;
    c.eax = zero(c);
    magazines(c, g)
}

/// From `0x0ffd00`: one magazine a trip.
fn magazines(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        if magazine(c, g)? {
            return Ok(TransferAbi::resume(LIST_LOOP));
        }
        if let Some(transfer) = next_magazine(c, g)? {
            return Ok(transfer);
        }
    }
}

/// From `0x0ffe02`: `None` to run the next magazine.
fn next_magazine(c: &mut CpuAbi, g: &mut Guest) -> Fault<Option<TransferAbi>> {
    c.eax = g.u32(at(c.esp, 0x14))?;
    c.esi = g.u32(at(c.esp, 0x24))?;
    c.ecx = g.u32(at(c.esi, 0x2c0))?;
    c.eax = inc(c, c.eax);
    g.set_u32(at(c.esp, 0x14), c.eax)?;
    c.eax = sx16(c.eax);
    cmp(c, c.eax, c.ecx);
    if !less(c) {
        return rounds_moved(c, g).map(Some);
    }
    if c.eax == 0 {
        return Ok(Some(TransferAbi::resume(MAGAZINE_LOOP)));
    }
    c.ebp = g.u32(at(c.esp, 0x18))?;
    Ok(None)
}

/// From `0x0ffe20`: mark both weapons if any rounds moved.
fn rounds_moved(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let v = g.u8(at(c.esp, 0x12))?;
    set_low8(&mut c.eax, u32::from(v));
    test8(c, v);
    if equal(c) {
        return leave_pushed(c, g);
    }
    c.eax = g.u32(at(c.esp, 0x34))?;
    g.call(c, DIRTY, 0x0f_fe35)
}

fn leave_pushed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    leave(c, g)
}

fn leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x20);
    g.ret(c, 0x14)
}

fn word(g: &Guest, addr: u32) -> Fault<u32> {
    Ok(u32::from(g.u16(addr)?))
}

/// `add word [addr], si`. As on the CPU and in the lift, a faulting write
/// leaves the flags as they were.
pub(super) fn add_word(c: &mut CpuAbi, g: &mut Guest, addr: u32) -> Fault {
    let old = g.u16(addr)?;
    let by = c.esi as u16;
    set_u16(g, addr, u32::from(old.wrapping_add(by)))?;
    add16(c, old, by);
    Ok(())
}

/// `sub word [addr], r`, with the flags after the store as for `add`.
pub(super) fn sub_word(c: &mut CpuAbi, g: &mut Guest, addr: u32, by: u32) -> Fault {
    let old = g.u16(addr)?;
    set_u16(g, addr, u32::from(old.wrapping_sub(by as u16)))?;
    sub16(c, old, by as u16);
    Ok(())
}

/// From `0x0ffd00`: how many of one magazine's missing rounds the source
/// weapon or its ammunition list supplies. `true` when the list walk yields.
fn magazine(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.ecx = g.u32(at(c.esi, 0x2c4))?;
    c.edx = c.eax;
    c.eax = imul(c, c.eax, 0x5c);
    let v = g.u16(at(c.eax, c.ecx).wrapping_add(0xc))?;
    set_low16(&mut c.esi, u32::from(v));
    c.eax = add(c, c.eax, c.ecx);
    c.edx = shl(c, c.edx, 4);
    let loaded = g.u16(at(c.edx, c.ebp).wrapping_add(0x22a))?;
    let missing = sub16(c, c.esi as u16, loaded);
    set_low16(&mut c.esi, u32::from(missing));
    c.ecx = at(c.edx, c.ebp).wrapping_add(0x22a);
    test16(c, c.esi as u16);
    g.set_u32(at(c.esp, 0x20), c.ecx)?;
    if less_or_equal(c) {
        return Ok(false);
    }
    c.edi = g.u32(c.ebx)?;
    c.ecx = zero(c);
    let held = g.u32(c.ebp)?;
    cmp(c, held, c.edi);
    if equal(c) {
        from_weapon(c, g)?;
    } else {
        match from_list(c, g)? {
            Walked::Found => {}
            Walked::Absent => return Ok(false),
            Walked::Yield => return Ok(true),
        }
    }
    give(c, g)?;
    Ok(false)
}

/// The source holds the same weapon: take from its rounds.
fn from_weapon(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.eax = sx16(word(g, at(c.edx, c.ebx).wrapping_add(0x22a))?);
    c.ecx = at(c.edx, c.ebx).wrapping_add(0x224);
    c.edx = sx16(word(g, at(c.ecx, 8))?);
    c.esi = sx16(c.esi);
    c.eax = add(c, c.eax, c.edx);
    cmp(c, c.eax, c.esi);
    if less_or_equal(c) {
        c.esi = c.eax;
    }
    test16(c, c.esi as u16);
    let some = !less_or_equal(c);
    g.set_u8(at(c.esp, 0x12), u8::from(some))
}

/// Another weapon: find it in the magazine's list.
fn from_list(c: &mut CpuAbi, g: &mut Guest) -> Fault<Walked> {
    c.edx = g.u32(at(c.eax, 0x54))?;
    c.ebp = zero(c);
    test(c, c.edx);
    g.set_u32(at(c.esp, 0x1c), c.edx)?;
    if less_or_equal(c) {
        return Ok(Walked::Absent);
    }
    c.eax = g.u32(at(c.eax, 0x58))?;
    c.edx = zero(c);
    walk_list(c, g)
}

/// From `0x0ffd80`: the list entry for the source weapon.
fn walk_list(c: &mut CpuAbi, g: &mut Guest) -> Fault<Walked> {
    loop {
        c.edx = c.edx.wrapping_mul(3);
        let entry = at(c.eax, c.edx.wrapping_mul(4));
        let definition = g.u32(at(entry, 8))?;
        cmp(c, definition, c.edi);
        c.edx = entry;
        if equal(c) {
            break;
        }
        c.ebp = inc(c, c.ebp);
        c.edx = sx16(c.ebp);
        let count = g.u32(at(c.esp, 0x1c))?;
        cmp(c, c.edx, count);
        if !less(c) {
            return Ok(Walked::Absent);
        }
        if c.ebp as u16 == 0 {
            return Ok(Walked::Yield);
        }
    }
    let rounds = g.u16(c.edx)?;
    set_low16(&mut c.edx, u32::from(rounds));
    cmp16(c, c.edx as u16, c.esi as u16);
    g.set_u8(at(c.esp, 0x12), 1)?;
    if less_or_equal(c) {
        c.esi = c.edx;
    }
    Ok(Walked::Found)
}

/// From `0x0ffda6`: outside mode four, drain the source and fill the held
/// magazine.
fn give(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    test16(c, c.esi as u16);
    if less_or_equal(c) {
        return Ok(());
    }
    c.eax = g.u32(GAME)?;
    let mode = g.u8(at(c.eax, 0xc))?;
    cmp8(c, mode, 4);
    if equal(c) {
        return Ok(());
    }
    test(c, c.ecx);
    if !equal(c) {
        drain(c, g)?;
    }
    c.eax = g.u32(at(c.esp, 0x20))?;
    add_word(c, g, c.eax)?;
    c.eax = g.u32(at(c.esp, 0x44))?;
    add_word(c, g, c.eax)
}

/// Take `si` rounds from the source's magazine at `ecx`, loaded ones first.
fn drain(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    let loaded = g.u16(at(c.ecx, 6))?;
    set_low16(&mut c.edx, u32::from(loaded));
    cmp16(c, c.edx as u16, c.esi as u16);
    if !less_or_equal(c) {
        c.edx = c.esi;
    }
    c.edi = sx16(c.edx);
    c.eax = sx16(c.esi);
    c.eax = sub(c, c.eax, c.edi);
    c.edi = sx16(word(g, at(c.ecx, 8))?);
    cmp(c, c.edi, c.eax);
    if less_or_equal(c) {
        c.eax = c.edi;
    }
    sub_word(c, g, at(c.ecx, 6), c.edx)?;
    let v = g.u16(at(c.ecx, 6))?;
    set_low16(&mut c.edx, u32::from(v));
    sub_word(c, g, at(c.ecx, 8), c.eax)?;
    test16(c, c.edx as u16);
    let v = g.u16(at(c.ecx, 8))?;
    set_low16(&mut c.ecx, u32::from(v));
    let mut left = !less_or_equal(c);
    if !left {
        test16(c, c.ecx as u16);
        left = !less_or_equal(c);
    }
    if left {
        g.set_u8(at(c.esp, 0x13), 1)?;
    }
    Ok(())
}

/// From `0x0ffe8b`: the pickup sound, unless there is no source for it.
fn sound(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let source = g.u32(at(c.esp, 0x40))?;
    cmp(c, source, u32::MAX);
    if equal(c) {
        return report(c, g);
    }
    if is_kind_two(c, g)? {
        c.eax = g.u32(at(c.esi, 0x268))?;
    } else {
        c.ecx = g.u32(c.ebx)?;
        c.edx = g.u32(TAGS)?;
        c.ecx = and(c, c.ecx, 0xffff);
        c.ecx = shl(c, c.ecx, 4);
        c.eax = g.u32(at(c.ecx, c.edx).wrapping_add(8))?;
        c.eax = g.u32(at(c.eax, 0x138))?;
    }
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return report(c, g);
    }
    let v = g.u32(0x45_dbc0)?;
    load_ss(c, 0, v);
    push(c, g, c.eax)?;
    g.call(c, 0x18_96c0, 0x0f_fed6)
}

/// `1 << type` of the weapon at `[ebp]`, tested against bit 2.
fn is_kind_two(c: &mut CpuAbi, g: &Guest) -> Fault<bool> {
    let kind = g.u8(c.ebp)?;
    set_low8(&mut c.ecx, u32::from(kind));
    c.eax = shl(c, 1, c.ecx);
    test8(c, c.eax as u8 & 4);
    Ok(!equal(c))
}

fn report(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x44))?;
    c.ecx = sx16(word(g, c.eax)?);
    c.edx = g.u32(at(c.esp, 0x18))?;
    c.edi = g.u32(c.edx)?;
    c.esi = g.u32(c.ebx)?;
    push(c, g, c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x40))?;
    g.call(c, 0x0a_88a0, 0x0f_feef)
}

fn finish(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let v = g.u8(at(c.esp, 0x12))?;
    set_low8(&mut c.eax, u32::from(v));
    leave_pushed(c, g)
}

pub(super) fn take_rounds_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        MAGAZINE_LOOP => {
            c.ebp = g.u32(at(c.esp, 0x18))?;
            magazines(c, g)
        }
        LIST_LOOP => {
            match walk_list(c, g)? {
                Walked::Found => give(c, g)?,
                Walked::Absent => {}
                Walked::Yield => return Ok(TransferAbi::resume(LIST_LOOP)),
            }
            match next_magazine(c, g)? {
                Some(transfer) => Ok(transfer),
                None => magazines(c, g),
            }
        }
        0x0f_fe35 => {
            c.edi = g.u32(at(c.esp, 0x38))?;
            c.eax = c.edi;
            g.call(c, DIRTY, 0x0f_fe40)
        }
        0x0f_fe40 => {
            c.ecx = g.u32(GAME)?;
            let mode = g.u8(at(c.ecx, 0xc))?;
            cmp8(c, mode, 4);
            if equal(c) {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                c.ebp = pop(c, g)?;
                set_low8(&mut c.eax, 0);
                test8(c, 0);
                c.ebx = pop(c, g)?;
                c.esp = add(c, c.esp, 0x20);
                return g.ret(c, 0x14);
            }
            c.ebp = g.u32(at(c.esp, 0x28))?;
            let kind = g.u8(c.ebp)?;
            set_low8(&mut c.ecx, u32::from(kind));
            c.edx = shl(c, 1, c.ecx);
            c.edx = shr(c, c.edx, 2);
            test8(c, c.edx as u8 & 1);
            if equal(c) {
                set_low8(&mut c.eax, 0);
                test8(c, 0);
                return drop_source(c, g);
            }
            c.eax = c.edi;
            g.call(c, 0x10_1640, 0x0f_fe75)
        }
        0x0f_fe75 => drop_source(c, g),
        0x0f_fe8b => sound(c, g),
        0x0f_fed6 => report(c, g),
        0x0f_feef => {
            c.eax = g.u32(at(c.esp, 0x34))?;
            g.call(c, 0x0a_7cd0, 0x0f_fef8)
        }
        0x0f_fef8 => {
            if is_kind_two(c, g)? {
                c.ecx = g.u32(OBJECTS)?;
                c.edx = g.u32(at(c.ecx, 0x44))?;
                c.eax = g.u32(at(c.esp, 0x2c))?;
                c.eax = g.u32(at(c.edx, c.eax).wrapping_add(8))?;
                c.eax = g.u32(at(c.eax, 0xd4))?;
                cmp(c, c.eax, u32::MAX);
                if !equal(c) {
                    push(c, g, 0x2000)?;
                    push(c, g, c.eax)?;
                    return g.call(c, 0x0b_58c0, 0x0f_ff2d);
                }
            }
            finish(c, g)
        }
        _ => finish(c, g),
    }
}

/// From `0x0ffe79`: delete the source weapon once nothing is left in it.
fn drop_source(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let v = g.u8(at(c.esp, 0x13))?;
    set_low8(&mut c.ecx, u32::from(v));
    test8(c, v);
    if equal(c) {
        test8(c, c.eax as u8);
        if equal(c) {
            push(c, g, c.edi)?;
            return g.call(c, 0x0b_8540, 0x0f_fe8b);
        }
    }
    sound(c, g)
}
