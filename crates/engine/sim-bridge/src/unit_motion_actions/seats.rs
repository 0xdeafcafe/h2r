//! `units`: the search of the seats around a unit and the reach test of a
//! seat's entry marker.

use super::{Exit, Trap, cpu::*};
use runtime::{CpuAbi, Guest};

const ONE: u32 = 0x0045_dbc0;

/// `0xc9040`: whether unit `[esp+4]` reaches seat `[esp+8]` of vehicle
/// `ebx` from the entry point at `edi`, facing `[esp+0xc]`.
pub(super) fn can_use_entry_marker(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esp = sub(c, c.esp, 0x24);
    c.eax = m.u32(OBJECTS)?;
    c.ecx = field(m, c.eax, 0x44)?;
    push(c, m, c.ebp)?;
    c.ebp = local(c, m, 0x2c)?;
    c.eax = c.ebp;
    c.eax = logic(c, c.eax & 0xffff);
    c.edx = c.eax * 3;
    c.eax = field(m, c.ecx.wrapping_add(c.edx * 4), 8)?;
    set_local(c, m, 0x2c, c.eax)?;
    push(c, m, c.esi)?;
    c.esi = sx16(half(m, c.esp, 0x34)?);
    c.eax = c.ebx;
    c.esi = imul(c, c.esi, 0xb0);
    c.eax = logic(c, c.eax & 0xffff);
    c.edx = c.eax * 3;
    c.eax = field(m, c.ecx.wrapping_add(c.edx * 4), 8)?;
    c.ecx = m.u32(c.eax)?;
    c.edx = m.u32(TAGS)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.eax = field(m, c.ecx.wrapping_add(c.edx), 8)?;
    let seats = field(m, c.eax, 0x1cc)?;
    c.esi = add(c, c.esi, seats);
    c.eax = c.esp.wrapping_add(0x14);
    c.ecx = c.ebp;
    m.call(c, 0x000c_afc0, 0x000c_90a2).map_err(Trap::from)
}

fn marker_leave(c: &mut CpuAbi, m: &mut Guest, reaches: bool) -> Exit {
    c.esi = pop(c, m)?;
    c.eax = low8(c.eax, if reaches { 1 } else { logic8(c, 0) });
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x24);
    m.ret(c, 0xc).map_err(Trap::from)
}

/// The unit's offset from the marker, its length and direction.
fn marker_direction(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    for (from, to) in [(0, 8), (4, 0xc)] {
        fld(
            c,
            if from == 0 {
                (0xc90a2, 0x107)
            } else {
                (0xc90ac, 0x147)
            },
            m,
            c.edi,
            from,
        )?;
        fsub_m(
            c,
            (if from == 0 { 0xc90a4 } else { 0xc90af }, 0x064),
            m,
            c.esp,
            0x14 + from,
        )?;
        fstp(
            c,
            (if from == 0 { 0xc90a8 } else { 0xc90b3 }, 0x15c),
            m,
            c.esp,
            to,
        )?;
    }
    fld(c, (0xc90b7, 0x147), m, c.edi, 8)?;
    fsub_m(c, (0xc90ba, 0x064), m, c.esp, 0x1c)?;
    fst(c, (0xc90be, 0x154), m, c.esp, 0x10)?;
    fmul_m(c, (0xc90c2, 0x04c), m, c.esp, 0x10)?;
    for (off, pc) in [(0xc, 0xc90c6), (8, 0xc90d0)] {
        fld(c, (pc, 0x144), m, c.esp, off)?;
        fmul_m(c, (pc + 4, 0x04c), m, c.esp, off)?;
        faddp(c, (pc + 8, 0x6c1))?;
    }
    fsqrt(c, (0xc90da, 0x1fa))?;
    fst(c, (0xc90dc, 0x154), m, c.esp, 0x34)?;
    fabs(c, (0xc90e0, 0x1e1))?;
    fld(c, (0xc90e2, 0x105), m, 0x0045_dbdc, 0)?;
    fcomip(c, (0xc90e8, 0x7f1))?;
    fstp_st(c, (0xc90ea, 0x5d8), 0)?;
    if above(c) {
        clear(c, 1);
    } else {
        load_ss(c, m, 0, ONE, 0)?;
        load_ss(c, m, 1, c.esp, 0x34)?;
        ss(c, 0xc90fc, simd::divss, 0, low_ss(c, 1))?;
        movaps(c, 2, 0);
        ss(c, 0xc9103, simd::mulss, 2, field(m, c.esp, 8)?)?;
        store_ss(c, m, 2, c.esp, 8)?;
        for (off, pc) in [(0xc, 0xc9115), (0x10, 0xc9125)] {
            load_ss(c, m, 2, c.esp, off)?;
            ss(c, pc, simd::mulss, 2, low_ss(c, 0))?;
            store_ss(c, m, 2, c.esp, off)?;
        }
    }
    load_ss(c, m, 0, c.esi, 0x98)?;
    compare(c, 0xc913c, simd::comiss, 0, low_ss(c, 1))?;
    if !above(c) {
        return marker_leave(c, m, false);
    }
    c.ecx = local(c, m, 0x30)?;
    c.ecx = add(c, c.ecx, 0x168);
    c.eax = c.esp.wrapping_add(8);
    m.call(c, 0x0011_cf50, 0x000c_9158).map_err(Trap::from)
}

pub(super) fn can_use_entry_marker_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x000c_90a2 => marker_direction(c, m),
        0x000c_9158 => {
            load_ss(c, m, 1, c.esi, 0xa0)?;
            compare(c, 0xc9160, simd::comiss, 1, low_ss(c, 0))?;
            if below(c) {
                return marker_leave(c, m, false);
            }
            c.ecx = local(c, m, 0x38)?;
            c.eax = c.esp.wrapping_add(8);
            m.call(c, 0x0011_cf50, 0x000c_9176).map_err(Trap::from)
        }
        0x000c_9176 => {
            load_ss(c, m, 1, 0x0045_dddc, 0)?;
            ss(c, 0xc917e, simd::subss, 1, low_ss(c, 0))?;
            load_ss(c, m, 0, c.esi, 0x9c)?;
            compare(c, 0xc918a, simd::comiss, 0, low_ss(c, 1))?;
            if below(c) {
                return marker_leave(c, m, false);
            }
            push(c, m, 0)?;
            c.ecx = c.esp.wrapping_add(0xc);
            c.eax = c.ebp;
            m.call(c, 0x000b_a1d0, 0x000c_919c).map_err(Trap::from)
        }
        0x000c_919c => {
            push(c, m, 0)?;
            c.ecx = c.esp.wrapping_add(0x24);
            c.eax = c.ebx;
            m.call(c, 0x000b_a1d0, 0x000c_91a9).map_err(Trap::from)
        }
        0x000c_91a9 => {
            difference(
                c,
                0xc91a9,
                m,
                c.esp.wrapping_add(8),
                c.esp.wrapping_add(0x20),
            )?;
            length3(c, 0xc91c1)?;
            fld(c, (0xc91d9, 0x186), m, c.esi, 0xa4)?;
            fcomip(c, (0xc91df, 0x7f1))?;
            fstp_st(c, (0xc91e1, 0x5d8), 0)?;
            let reaches = !below(c);
            marker_leave(c, m, reaches)
        }
        _ => unreachable!("entry marker resume {pc:#x}"),
    }
}

/// `0xc8bb0`: of the seats around unit `[esp+4]` on unit `edx`, keeps the
/// nearest one that beats the best given in the out arguments.
pub(super) fn consider_nearby_seats(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esp = sub(c, c.esp, 0x340);
    c.eax = local(c, m, 0x344)?;
    c.ecx = m.u32(OBJECTS)?;
    c.ecx = field(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.eax = shl(c, c.eax, 2);
    push(c, m, c.ebp)?;
    c.ebp = field(m, c.ecx.wrapping_add(c.eax), 8)?;
    set_local(c, m, 0x28, c.eax)?;
    c.eax = c.edx;
    push(c, m, c.esi)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.esi = field(m, c.ecx.wrapping_add(c.eax * 4), 8)?;
    push(c, m, 0x40)?;
    c.ecx = c.esp.wrapping_add(0x2c);
    push(c, m, c.ecx)?;
    c.eax = c.esp.wrapping_add(0x50);
    push(c, m, c.eax)?;
    push(c, m, c.edx)?;
    set_local(c, m, 0x34, c.ebp)?;
    set_local(c, m, 0x38, 0)?;
    m.call(c, 0x000c_8a40, 0x000c_8c07).map_err(Trap::from)
}

/// Starts the walk over the seats listed, `ax` of them.
fn walk_seats(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    cmp(c, field(m, c.ebp, 0x13c)?, u32::MAX, 32);
    if !zero_flag(c) {
        c.ecx = field(m, c.esi, 0x134)?;
        c.ecx = shr(c, c.ecx, 0xc, 32);
        if logic8(c, c.ecx & 1) != 0 {
            return search_leave(c, m);
        }
    }
    c.eax = local(c, m, 0x28)?;
    let listed = c.eax & 0xffff;
    logic_flags(c, listed as u16 as i16 as u32);
    // `jle` after `test ax,ax`.
    if (listed as u16 as i16) <= 0 {
        return search_leave(c, m);
    }
    c.edx = listed;
    push(c, m, c.ebx)?;
    c.esi = c.esp.wrapping_add(0x50);
    push(c, m, c.edi)?;
    set_local(c, m, 0x28, c.esi)?;
    set_local(c, m, 0x20, c.edx)?;
    consider_seat(c, m)
}

fn search_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x340);
    m.ret(c, 0x18).map_err(Trap::from)
}

/// Looks at the listed seat at `esi`, moving on past those that cannot be
/// entered without a call.
fn consider_seat(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    loop {
        if let Some(exit) = seat_is_open(c, m)? {
            return Ok(exit);
        }
        if !next_seat(c, m)? {
            return walk_done(c, m);
        }
        c.ebp = local(c, m, 0x2c)?;
    }
}

/// The call that asks whether the seat's unit takes the rider.
fn seat_is_open(c: &mut CpuAbi, m: &mut Guest) -> Fault<Option<runtime::TransferAbi>> {
    c.edi = m.u32(c.esi.wrapping_sub(4))?;
    c.ebx = body_of_seat(c, m)?;
    c.eax = field(m, c.ebp, 0x13c)?;
    cmp(c, c.eax, u32::MAX, 32);
    if !zero_flag(c) {
        c.ecx = field(m, c.ebx, 0x134)?;
        c.ecx = shr(c, c.ecx, 0xc, 32);
        if logic8(c, c.ecx & 1) != 0 {
            return Ok(None);
        }
    }
    cmp(c, c.eax, u32::MAX, 32);
    c.ecx = field(m, c.esi, 4)?;
    c.ebp = low16(c.ebp, u32::from(m.u16(c.esi)?));
    set_local(c, m, 0x1c, c.ecx)?;
    if zero_flag(c) {
        c.edx = m.u32(c.ecx)?;
        c.edx = shr(c, c.edx, 0x11, 32);
        if logic8(c, c.edx & 1) != 0 {
            return Ok(None);
        }
    } else {
        let flags = byte(m, c.ecx, 2)?;
        if logic8(c, flags & 1) != 0 {
            return Ok(None);
        }
    }
    c.eax = local(c, m, 0x354)?;
    push(c, m, c.ebp)?;
    push(c, m, c.eax)?;
    c.esi = c.edi;
    m.call(c, 0x000c_6fb0, 0x000c_8cbf)
        .map_err(Trap::from)
        .map(Some)
}

fn body_of_seat(c: &mut CpuAbi, m: &Guest) -> Fault<u32> {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.eax = c.edi;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    field(m, c.edx.wrapping_add(c.eax * 4), 8)
}

/// Steps to the next seat; false when the list is done.
fn next_seat(c: &mut CpuAbi, m: &mut Guest) -> Fault<bool> {
    c.esi = local(c, m, 0x28)?;
    c.eax = local(c, m, 0x20)?;
    c.esi = add(c, c.esi, 0xc);
    let carry = c.eflags;
    let valid = c.eflags_defined;
    sub_flags(c, c.eax, 1, 32);
    // `dec` keeps the carry.
    c.eflags = c.eflags & !1 | carry & 1;
    c.eflags_defined = c.eflags_defined & !1 | valid & 1;
    c.eax = c.eax.wrapping_sub(1);
    set_local(c, m, 0x28, c.esi)?;
    set_local(c, m, 0x20, c.eax)?;
    Ok(!zero_flag(c))
}

fn walk_done(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    search_leave(c, m)
}

fn advance(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if next_seat(c, m)? {
        c.ebp = local(c, m, 0x2c)?;
        consider_seat(c, m)
    } else {
        walk_done(c, m)
    }
}

/// The nearer of the unit's distances to the two entry points at `[esp+44]`
/// and `[esp+38]`, to `[esp+18]`.
fn seat_distance(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = local(c, m, 0x2c)?;
    difference(
        c,
        0xc8ced,
        m,
        c.eax.wrapping_add(0x30),
        c.esp.wrapping_add(0x44),
    )?;
    length3(c, 0xc8d02)?;
    fstp(c, (0xc8d1a, 0x15c), m, c.esp, 0x14)?;
    difference(
        c,
        0xc8d1e,
        m,
        c.eax.wrapping_add(0x30),
        c.esp.wrapping_add(0x38),
    )?;
    length3(c, 0xc8d33)?;
    fst(c, (0xc8d4b, 0x154), m, c.esp, 0x24)?;
    fld(c, (0xc8d4f, 0x144), m, c.esp, 0x14)?;
    load_ss(c, m, 0, c.esp, 0x24)?;
    fcomip(c, (0xc8d59, 0x7f1))?;
    fstp_st(c, (0xc8d5b, 0x5d8), 0)?;
    if !above(c) {
        load_ss(c, m, 0, c.esp, 0x14)?;
    }
    c.eax = local(c, m, 0x1c)?;
    c.ecx = m.u32(c.eax)?;
    c.ecx = shr(c, c.ecx, 9, 32);
    logic8(c, c.ecx & 1);
    store_ss(c, m, 0, c.esp, 0x18)
}

/// Keeps seat `edi` of priority `cx` when it beats the best so far.
fn keep_seat(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edx = local(c, m, 0x1c)?;
    c.eax = m.u32(c.edx)?;
    c.edx = local(c, m, 0x368)?;
    c.ebx = low8(c.ebx, byte(m, c.edx, 0)?);
    load_ss(c, m, 0, ONE, 0)?;
    c.eax = shr(c, c.eax, 2, 32);
    c.eax = low8(c.eax, logic8(c, c.eax & 1));
    if logic8(c, c.ebx) != 0 && logic8(c, c.eax) == 0 {
        load_ss(c, m, 0, 0x0043_ff08, 0)?;
    }
    c.esi = local(c, m, 0x35c)?;
    cmp(c, u32::from(m.u16(c.esi)?), 0xffff, 16);
    let mut better = zero_flag(c);
    if !better {
        c.ebx = local(c, m, 0x360)?;
        cmp(c, c.ecx, u32::from(m.u16(c.ebx)?), 16);
        better = !less_or_equal(c);
    }
    if !better {
        c.ebx = local(c, m, 0x364)?;
        ss(c, 0xc8e4a, simd::mulss, 0, field(m, c.esp, 0x18)?)?;
        load_ss(c, m, 1, c.ebx, 0)?;
        compare(c, 0xc8e54, simd::comiss, 1, low_ss(c, 0))?;
        if !above(c) {
            return advance(c, m);
        }
    }
    c.ebx = local(c, m, 0x358)?;
    load_ss(c, m, 0, c.esp, 0x18)?;
    m.set_u32(c.ebx, c.edi)?;
    m.set_u16(c.esi, c.ebp as u16)?;
    c.esi = local(c, m, 0x360)?;
    m.set_u16(c.esi, c.ecx as u16)?;
    c.ecx = local(c, m, 0x364)?;
    store_ss(c, m, 0, c.ecx, 0)?;
    m.set_u8(c.edx, c.eax as u8)?;
    advance(c, m)
}

pub(super) fn consider_nearby_seats_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x000c_8c07 => walk_seats(c, m),
        0x000c_8cbf => {
            if logic8(c, c.eax) == 0 {
                return advance(c, m);
            }
            c.edx = local(c, m, 0x354)?;
            c.ecx = c.esp.wrapping_add(0x44);
            push(c, m, c.ecx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.edx)?;
            c.eax = c.esp.wrapping_add(0x44);
            c.edx = c.edi;
            m.call(c, 0x000c_7160, 0x000c_8ce0).map_err(Trap::from)
        }
        0x000c_8ce0 => {
            cmp(c, c.eax, u32::MAX, 32);
            if zero_flag(c) {
                return advance(c, m);
            }
            seat_distance(c, m)?;
            if !zero_flag(c) {
                cmp(c, field(m, c.ebx, 0x248)?, u32::MAX, 32);
                if zero_flag(c) {
                    return advance(c, m);
                }
            }
            c.esi = field(m, c.eax, 4)?;
            cmp(c, c.esi, u32::MAX, 32);
            if zero_flag(c) {
                return advance(c, m);
            }
            c.edx = m.u32(OBJECTS)?;
            c.eax = field(m, c.edx, 0x44)?;
            c.ecx = local(c, m, 0x34)?;
            c.ecx = field(m, c.eax.wrapping_add(c.ecx), 8)?;
            c.eax = sx16(half(m, c.ecx, 0x12a)?);
            c.eax = add(c, c.eax, c.ecx);
            m.call(c, 0x001c_b920, 0x000c_8db1).map_err(Trap::from)
        }
        0x000c_8db1 => {
            if logic8(c, c.eax) == 0 {
                return advance(c, m);
            }
            c.ecx = local(c, m, 0x354)?;
            c.edx = c.esp.wrapping_add(0x13);
            push(c, m, c.edx)?;
            c.eax = c.esp.wrapping_add(0x18);
            push(c, m, c.eax)?;
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            push(c, m, c.ecx)?;
            set_local(c, m, 0x28, u32::MAX)?;
            m.set_u8(c.esp.wrapping_add(0x27), 0)?;
            m.call(c, 0x000c_92c0, 0x000c_8ddf).map_err(Trap::from)
        }
        0x000c_8ddf => {
            if logic8(c, c.eax) == 0 {
                return ask_occupant(c, m);
            }
            c.edx = low8(c.edx, byte(m, c.esp, 0x13)?);
            c.ecx = logic(c, 0);
            logic8(c, c.edx);
            c.ecx = low8(c.ecx, u32::from(!zero_flag(c)));
            c.ecx = add(c, c.ecx, 2);
            logic_flags(c, c.ecx as u16 as i16 as u32);
            if (c.ecx as u16 as i16) <= 0 {
                return advance(c, m);
            }
            keep_seat(c, m)
        }
        0x000c_8ee0 => {
            if logic8(c, c.eax) == 0 {
                return advance(c, m);
            }
            c.ecx = 1;
            keep_seat(c, m)
        }
        _ => unreachable!("nearby seats resume {pc:#x}"),
    }
}

/// A seat refused to the unit may still be had from its occupant.
fn ask_occupant(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = local(c, m, 0x14)?;
    cmp(c, c.eax, u32::MAX, 32);
    if zero_flag(c) {
        return advance(c, m);
    }
    c.eax = logic(c, c.eax & 0xffff);
    c.edx = c.eax * 3;
    c.eax = m.u32(OBJECTS)?;
    c.ecx = field(m, c.eax, 0x44)?;
    c.eax = field(m, c.ecx.wrapping_add(c.edx * 4), 8)?;
    c.eax = field(m, c.eax, 0x12c)?;
    cmp(c, c.eax, u32::MAX, 32);
    if zero_flag(c) {
        return advance(c, m);
    }
    c.ecx = local(c, m, 0x354)?;
    push(c, m, 0)?;
    push(c, m, c.eax)?;
    m.call(c, 0x001c_9500, 0x000c_8ee0).map_err(Trap::from)
}
