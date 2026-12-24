//! The text block's construction, setup, draw and bounds.

use super::*;
use SseOp::{Cvtsi2ss, DivSs, MulSs, SubSs};

/// What `0x22d2ee` expands in place.
const EXPAND: u32 = 0x22_d2ee;
const MEASURE: u32 = 0x22_d13d;
const TICKS: u32 = 0x54_d5b8;

/// `0x22cc8e`: ECX the block to construct.
pub(super) fn construct(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    load(cpu, mem, 0, 0x45_dbc0)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.esi = logic(cpu, 0);
    cpu.edx = cpu.ecx.wrapping_add(8);
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.esi)?;
    cpu.eax = logic(cpu, 0);
    mem.set_u32(cpu.ecx, 0x45_76d0)?;
    cpu.edi = cpu.edx;
    for _ in 0..3 {
        stosd(cpu, mem)?;
    }
    fill(cpu, mem, cpu.ecx.wrapping_add(0x18))?;
    fill(cpu, mem, cpu.ecx.wrapping_add(0x24))?;
    let cursor = cpu.ecx.wrapping_add(0x3c);
    mem.read::<2>(cursor)?;
    put_word(mem, cursor, u16::MAX)?;
    logic16(cpu, 0xffff);
    cpu.edi = pop(cpu, mem)?;
    put_word(mem, cpu.ecx.wrapping_add(0x14), cpu.esi as u16)?;
    mem.set_u32(cpu.ecx.wrapping_add(0x38), cpu.esi)?;
    put_word(mem, cpu.ecx.wrapping_add(0x3e), cpu.esi as u16)?;
    mem.set_u32(cpu.ecx.wrapping_add(0x40), cpu.esi)?;
    put_word(mem, cpu.ecx.wrapping_add(0x16), 1)?;
    mem.set_u32(cpu.ecx.wrapping_add(0x1c), 2)?;
    for offset in [0x20, 0x10, 0x0c] {
        save(cpu, mem, 0, cpu.ecx.wrapping_add(offset))?;
    }
    save(cpu, mem, 0, cpu.edx)?;
    cpu.eax = cpu.ecx;
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 0)
}

/// `0x22cd0a`: EBX the block; sets its font, colors and limits.
pub(super) fn initialize(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        frame(cpu, mem)?;
        cpu.eax = mem.u32(cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        push_memory(cpu, mem, local(cpu, 8))?;
        cpu.ecx = cpu.ebx;
        let target = mem.u32(cpu.eax.wrapping_add(4))?;
        return at.call(cpu, mem, target, 1);
    }
    cpu.eax = mem.u32(local(cpu, 0xc))?;
    cpu.esi = mem.u32(local(cpu, 0x10))?;
    mem.set_u32(cpu.ebx.wrapping_add(4), cpu.eax)?;
    cpu.eax = set_word(cpu.eax, word(mem, local(cpu, 0x14))?);
    cpu.edi = cpu.ebx.wrapping_add(8);
    for _ in 0..3 {
        movsd(cpu, mem)?;
    }
    put_word(mem, cpu.ebx.wrapping_add(0x14), cpu.eax as u16)?;
    for (from, to) in [(0x18, 0x18), (0x1c, 0x1c)] {
        cpu.eax = mem.u32(local(cpu, from))?;
        mem.set_u32(cpu.ebx.wrapping_add(to), cpu.eax)?;
    }
    cpu.eax = mem.u32(local(cpu, 0x20))?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx.wrapping_add(0x24), cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    ret(cpu, mem, 0x1c)
}

/// The four truncated coordinates, to the words at `to`.
fn truncated(cpu: &mut CpuAbi, mem: &mut Guest, pc: [u32; 4], to: [i32; 4]) -> Step {
    let value = mem.u32(local(cpu, -0x2c))?;
    cpu.eax = truncate(cpu, pc[0], value)?;
    load(cpu, mem, 0, local(cpu, -0xc))?;
    put_word(mem, local(cpu, to[0]), cpu.eax as u16)?;
    let value = mem.u32(local(cpu, -0x28))?;
    cpu.eax = truncate(cpu, pc[1], value)?;
    put_word(mem, local(cpu, to[1]), cpu.eax as u16)?;
    cpu.eax = truncate(cpu, pc[2], low(cpu, 0))?;
    put_word(mem, local(cpu, to[2]), cpu.eax as u16)?;
    let value = mem.u32(local(cpu, -8))?;
    cpu.eax = truncate(cpu, pc[3], value)?;
    put_word(mem, local(cpu, to[3]), cpu.eax as u16)?;
    Ok(())
}

/// `0x22ce32`: expands the copy.
fn expand_copy(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = 0x400;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = local(cpu, -0x830);
    push(cpu, mem, cpu.eax)?;
    at.call(cpu, mem, EXPAND, 4)
}

/// `0x22ce05`..`0x22ce32`: the typewriter cursor at EDI in the copy.
fn advance_cursor(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.esi = mem.u32(local(cpu, -0x14))?;
    logic(cpu, cpu.esi);
    if cpu.esi != 0 {
        cpu.edi = signed(mem, cpu.esi.wrapping_add(0x48))?;
    } else {
        push(cpu, mem, 0x32)?;
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.esi = cpu.edx;
    cpu.esi = sub(cpu, cpu.esi, cpu.eax);
    cmp(cpu, cpu.esi, cpu.edi);
    if cpu.esi < cpu.edi {
        return Ok(());
    }
    cpu.eax = cpu.ecx.wrapping_add(1);
    let limit = word(mem, cpu.ebx.wrapping_add(0x3e))?;
    sub_flags(cpu, cpu.eax & 0xffff, limit.into(), 16);
    mem.set_u32(cpu.ebx.wrapping_add(0x40), cpu.edx)?;
    put_word(mem, cpu.ebx.wrapping_add(0x3c), cpu.eax as u16)?;
    if cpu.eax as u16 == limit {
        let cursor = cpu.ebx.wrapping_add(0x3c);
        mem.read::<2>(cursor)?;
        put_word(mem, cursor, u16::MAX)?;
        logic16(cpu, 0xffff);
    }
    Ok(())
}

/// `0x22ce46`..: the pulse alpha in `[ebp+0x14]`.
fn pulse(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(TICKS)?;
    x87(
        cpu,
        mem,
        0x22_ce52,
        &[0xdb, 0x05, 0xb8, 0xd5, 0x54, 0x00],
        Some(TICKS),
    )?;
    logic(cpu, cpu.ecx);
    if (cpu.ecx as i32) < 0 {
        x87(
            cpu,
            mem,
            0x22_ce5c,
            &[0xd8, 0x05, 0xb8, 0xdb, 0x45, 0x00],
            Some(0x45_dbb8),
        )?;
    }
    x87(
        cpu,
        mem,
        0x22_ce62,
        &[0xd8, 0x0d, 0x08, 0xe5, 0x45, 0x00],
        Some(0x45_e508),
    )?;
    x87(cpu, mem, 0x22_ce68, &[0xd9, 0xff], None)?;
    x87(
        cpu,
        mem,
        0x22_ce6a,
        &[0xd8, 0x05, 0xc0, 0xdb, 0x45, 0x00],
        Some(0x45_dbc0),
    )?;
    x87(
        cpu,
        mem,
        0x22_ce70,
        &[0xd8, 0x0d, 0xbc, 0xdb, 0x45, 0x00],
        Some(0x45_dbbc),
    )?;
    let alpha = local(cpu, 0x14);
    x87(cpu, mem, 0x22_ce76, &[0xd8, 0x4d, 0x14], Some(alpha))?;
    x87(cpu, mem, 0x22_ce79, &[0xd9, 0x5d, 0x14], Some(alpha))
}

/// `0x22d095`: the caret pass and the frame's end.
fn caret(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let enabled = mem.u8(0x51_ec04)?;
    sub_flags(cpu, enabled.into(), 0, 8);
    if enabled == 0 {
        return reset_colors(at, cpu, mem);
    }
    load(cpu, mem, 0, local(cpu, 0x14))?;
    cpu.esi = mem.u32(local(cpu, 0x18))?;
    save(cpu, mem, 0, local(cpu, -0x10))?;
    load(cpu, mem, 0, 0x45_dbc0)?;
    cpu.ecx = local(cpu, -0x10);
    for offset in [-0xc, -8, -4] {
        save(cpu, mem, 0, local(cpu, offset))?;
    }
    load(cpu, mem, 0, local(cpu, 0x10))?;
    push(cpu, mem, cpu.ecx)?;
    at.call(cpu, mem, 0x23_5d69, 16)
}

/// `0x22d0d3`.
fn reset_colors(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_word(cpu.eax, 0);
    logic(cpu, 0);
    cpu.edx = logic(cpu, 0);
    at.call(cpu, mem, 0x13_eb20, 17)
}

/// `0x22d007`: the tab stops, then the colors.
fn tab_stops(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x38))?;
    logic(cpu, cpu.eax);
    if cpu.eax as i32 > 0 {
        cpu.ecx = logic(cpu, 0);
        logic(cpu, cpu.eax);
        cpu.edx = cpu.eax;
        cpu.eax = cpu.ebx.wrapping_add(0x28);
        loop {
            cpu.edi = set_word(cpu.edi, word(mem, cpu.eax)?);
            let base = word(mem, local(cpu, -0x16))?;
            let stop = add_word(cpu, cpu.edi as u16, base);
            cpu.edi = set_word(cpu.edi, stop);
            cpu.ecx = inc(cpu, cpu.ecx);
            let to = local(cpu, -0x12).wrapping_add(cpu.ecx.wrapping_mul(2));
            put_word(mem, to, cpu.edi as u16)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.eax = inc(cpu, cpu.eax);
            cmp(cpu, cpu.ecx, cpu.edx);
            if cpu.ecx as i32 >= cpu.edx as i32 {
                break;
            }
        }
        cpu.eax = set_word(cpu.eax, word(mem, cpu.ebx.wrapping_add(0x38))?);
        cpu.edx = local(cpu, -0x10);
    } else {
        cpu.eax = set_word(cpu.eax, 0);
        logic(cpu, 0);
        cpu.edx = logic(cpu, 0);
    }
    at.call(cpu, mem, 0x13_eb20, 13)
}

/// `0x22cd48`: EBX the block; draws its expanded string.
pub(super) fn draw(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x830);
            cpu.eax = mem.u32(cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.ebx;
            let target = mem.u32(cpu.eax.wrapping_add(8))?;
            at.call(cpu, mem, target, 1)
        }
        1 => {
            cpu.edi = cpu.eax;
            logic(cpu, cpu.edi);
            if cpu.edi == 0 {
                cpu.eax = mem.u32(local(cpu, 8))?;
                return caret(at, cpu, mem);
            }
            let first = word(mem, cpu.edi)?;
            sub_flags(cpu, first.into(), 0, 16);
            if first == 0 {
                cpu.eax = mem.u32(local(cpu, 8))?;
                return caret(at, cpu, mem);
            }
            cpu.eax = mem.u32(local(cpu, 8))?;
            for [far, near] in [[6, 2], [4, 0]] {
                cpu.ecx = signed(mem, cpu.eax.wrapping_add(far))?;
                cpu.edx = signed(mem, cpu.eax.wrapping_add(near))?;
                cpu.ecx = sub(cpu, cpu.ecx, cpu.edx);
                if cpu.ecx == 0 {
                    return caret(at, cpu, mem);
                }
            }
            at.call(cpu, mem, 0x14_8350, 2)
        }
        2 => {
            logic(cpu, cpu.eax);
            mem.set_u32(local(cpu, -0x14), cpu.eax)?;
            if cpu.eax != 0 {
                cpu.eax = set_word(cpu.eax, word(mem, cpu.eax.wrapping_add(0x4a))?);
                put_word(mem, local(cpu, -0x1c), cpu.eax as u16)?;
            } else {
                mem.set_u32(local(cpu, -0x1c), 0xdb)?;
            }
            cpu.ecx = cpu.edi;
            cpu.esi = 0x400;
            cpu.edi = local(cpu, -0x830);
            at.call(cpu, mem, 0x13_fac0, 3)
        }
        3 => {
            cpu.eax = set_word(cpu.eax, word(mem, cpu.ebx.wrapping_add(0x3c))?);
            logic16(cpu, cpu.eax);
            if (cpu.eax as i16) < 0 {
                return expand_copy(at, cpu, mem);
            }
            cpu.edx = mem.u32(TICKS)?;
            cpu.ecx = 0x3fe;
            sub_flags(cpu, cpu.eax & 0xffff, cpu.ecx & 0xffff, 16);
            if cpu.eax as i16 <= cpu.ecx as i16 {
                cpu.ecx = cpu.eax as i16 as u32;
            }
            cpu.esi = set_word(cpu.esi, word(mem, local(cpu, -0x1c))?);
            cpu.eax = cpu.ecx as i16 as u32;
            cpu.eax = double(cpu, cpu.eax);
            put_word(
                mem,
                local(cpu, -0x830).wrapping_add(cpu.eax),
                cpu.esi as u16,
            )?;
            let after = local(cpu, -0x82e).wrapping_add(cpu.eax);
            clear_word(cpu, mem, after)?;
            cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x40))?;
            logic(cpu, cpu.eax);
            put_word(mem, cpu.ebx.wrapping_add(0x3c), cpu.ecx as u16)?;
            if cpu.eax == 0 {
                mem.set_u32(cpu.ebx.wrapping_add(0x40), cpu.edx)?;
            } else {
                advance_cursor(cpu, mem)?;
            }
            expand_copy(at, cpu, mem)
        }
        4 => {
            cpu.eax = set_word(cpu.eax, word(mem, cpu.ebx.wrapping_add(0x14))?);
            logic8(cpu, cpu.eax & 1);
            if cpu.eax & 1 != 0 {
                pulse(cpu, mem)?;
            }
            logic8(cpu, cpu.eax & 2);
            if cpu.eax & 2 != 0 {
                cpu.ecx = cpu.esi;
                cpu.eax = local(cpu, -0x830);
                return at.call(cpu, mem, 0x13_fae0, 5);
            }
            cpu.esi = mem.u32(cpu.ebx.wrapping_add(4))?;
            at.call(cpu, mem, 0x13_ed90, 6)
        }
        5 => {
            cpu.esi = mem.u32(cpu.ebx.wrapping_add(4))?;
            at.call(cpu, mem, 0x13_ed90, 6)
        }
        6 => {
            cpu.eax = signed(mem, cpu.ebx.wrapping_add(0x16))?;
            cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x1c))?;
            cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x18))?;
            load(cpu, mem, 1, local(cpu, 0x14))?;
            cpu.xmm[0] = [0; 16];
            mem.set_u32(0x4e_73a8, cpu.edx)?;
            mem.set_u32(0x4e_73ac, cpu.ecx)?;
            mem.set_u32(0x4e_73a4, cpu.eax)?;
            let flags = mem.u8(cpu.ebx.wrapping_add(0x14))?;
            logic8(cpu, u32::from(flags) & 4);
            save(cpu, mem, 1, local(cpu, -0x30))?;
            cpu.esi = cpu.ebx.wrapping_add(8);
            cpu.edi = local(cpu, -0x2c);
            for _ in 0..3 {
                movsd(cpu, mem)?;
            }
            save(cpu, mem, 0, local(cpu, -0x10))?;
            if flags & 4 == 0 {
                save(cpu, mem, 1, local(cpu, -0x10))?;
            }
            cpu.eax = local(cpu, -0x30);
            for offset in [-4, -8, -0xc] {
                save(cpu, mem, 0, local(cpu, offset))?;
            }
            at.call(cpu, mem, 0x13_ec70, 7)
        }
        7 => {
            cpu.eax = local(cpu, -0x10);
            at.call(cpu, mem, 0x13_ed50, 8)
        }
        8 => {
            cpu.esi = mem.u32(local(cpu, 8))?;
            cpu.eax = signed(mem, cpu.esi.wrapping_add(2))?;
            cpu.edi = mem.u32(local(cpu, 0x18))?;
            load(cpu, mem, 6, local(cpu, 0x10))?;
            sse(cpu, 0x22_cf04, Cvtsi2ss, 0, cpu.eax)?;
            cpu.eax = signed(mem, cpu.esi)?;
            save(cpu, mem, 0, local(cpu, -0x2c))?;
            sse(cpu, 0x22_cf10, Cvtsi2ss, 0, cpu.eax)?;
            cpu.eax = signed(mem, cpu.esi.wrapping_add(6))?;
            save(cpu, mem, 0, local(cpu, -0x28))?;
            sse(cpu, 0x22_cf1d, Cvtsi2ss, 0, cpu.eax)?;
            cpu.eax = signed(mem, cpu.esi.wrapping_add(4))?;
            save(cpu, mem, 0, local(cpu, -0xc))?;
            sse(cpu, 0x22_cf2a, Cvtsi2ss, 0, cpu.eax)?;
            cpu.ecx = cpu.edi;
            cpu.eax = local(cpu, -0x2c);
            save(cpu, mem, 6, local(cpu, -0x24))?;
            save(cpu, mem, 0, local(cpu, -8))?;
            save(cpu, mem, 6, local(cpu, -4))?;
            at.call(cpu, mem, 0x23_60c3, 9)
        }
        9 | 11 => {
            cpu.ecx = cpu.edi;
            cpu.eax = local(cpu, -0xc);
            at.call(cpu, mem, 0x23_60c3, at.step + 1)
        }
        10 => {
            truncated(
                cpu,
                mem,
                [0x22_cf51, 0x22_cf5f, 0x22_cf68, 0x22_cf70],
                [-0x16, -0x18, -0x12, -0x14],
            )?;
            cpu.eax = mem.u32(local(cpu, 0xc))?;
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                for [from, to] in [[-0x18, -0x20], [-0x14, -0x1c]] {
                    cpu.eax = mem.u32(local(cpu, from))?;
                    mem.set_u32(local(cpu, to), cpu.eax)?;
                }
                return tab_stops(at, cpu, mem);
            }
            cpu.ecx = signed(mem, cpu.eax.wrapping_add(2))?;
            sse(cpu, 0x22_cf84, Cvtsi2ss, 0, cpu.ecx)?;
            cpu.ecx = signed(mem, cpu.eax)?;
            save(cpu, mem, 0, local(cpu, -0x2c))?;
            sse(cpu, 0x22_cf90, Cvtsi2ss, 0, cpu.ecx)?;
            cpu.ecx = signed(mem, cpu.eax.wrapping_add(6))?;
            cpu.eax = signed(mem, cpu.eax.wrapping_add(4))?;
            save(cpu, mem, 0, local(cpu, -0x28))?;
            corners_tail(cpu, mem)?;
            cpu.ecx = cpu.edi;
            cpu.eax = local(cpu, -0x2c);
            save(cpu, mem, 6, local(cpu, -0x24))?;
            save(cpu, mem, 0, local(cpu, -8))?;
            save(cpu, mem, 6, local(cpu, -4))?;
            at.call(cpu, mem, 0x23_60c3, 11)
        }
        12 => {
            truncated(
                cpu,
                mem,
                [0x22_cfd1, 0x22_cfdf, 0x22_cfe8, 0x22_cff0],
                [-0x1e, -0x20, -0x1a, -0x1c],
            )?;
            tab_stops(at, cpu, mem)
        }
        13 => {
            cpu.ecx = signed(mem, cpu.esi.wrapping_add(2))?;
            cpu.eax = signed(mem, cpu.esi.wrapping_add(6))?;
            let value = mem.u32(local(cpu, -0x2c))?;
            sse(cpu, 0x22_d047, SubSs, 0, value)?;
            let value = mem.u32(cpu.ebx.wrapping_add(0x20))?;
            sse(cpu, 0x22_d04c, MulSs, 0, value)?;
            push_memory(cpu, mem, 0x4e_73a0)?;
            cpu.eax = sub(cpu, cpu.eax, cpu.ecx);
            sse(cpu, 0x22_d059, Cvtsi2ss, 1, cpu.eax)?;
            sse(cpu, 0x22_d05d, DivSs, 0, low(cpu, 1))?;
            cpu.ecx = local(cpu, -0x830);
            save(cpu, mem, 0, local(cpu, 0xc))?;
            at.call(cpu, mem, 0x13_ee20, 14)
        }
        14 => {
            logic8(cpu, cpu.eax);
            if cpu.eax as u8 == 0 {
                cpu.eax = mem.u32(local(cpu, 8))?;
                return caret(at, cpu, mem);
            }
            let scale = local(cpu, 0xc);
            x87(cpu, mem, 0x22_d075, &[0xd9, 0x45, 0x0c], Some(scale))?;
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.ecx)?;
            x87(cpu, mem, 0x22_d07d, &[0xd9, 0x1c, 0x24], Some(cpu.esp))?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, -0x20);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, -0x18);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = local(cpu, -0x830);
            at.call(cpu, mem, 0x01_fa50, 15)
        }
        15 => {
            cpu.eax = mem.u32(local(cpu, 8))?;
            caret(at, cpu, mem)
        }
        16 => reset_colors(at, cpu, mem),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            ret(cpu, mem, 0x14)
        }
    }
}

/// `0x22cfa1`..`0x22cfaa`, with the far corner in ECX and EAX.
fn corners_tail(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sse(cpu, 0x22_cfa1, Cvtsi2ss, 0, cpu.ecx)?;
    save(cpu, mem, 0, local(cpu, -0xc))?;
    sse(cpu, 0x22_cfaa, Cvtsi2ss, 0, cpu.eax)
}

/// `0x22d0e3`: the caret's bounds, forwarded to the measure.
pub(super) fn caret_bounds(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        leave(cpu, mem)?;
        return ret(cpu, mem, 0x14);
    }
    frame(cpu, mem)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ecx)?;
    let scale = local(cpu, 0xc);
    x87(cpu, mem, 0x22_d0e8, &[0xd9, 0x45, 0x0c], Some(scale))?;
    cpu.eax = local(cpu, -8);
    push(cpu, mem, cpu.eax)?;
    for offset in [0x18, 0x14, 0x10] {
        push_memory(cpu, mem, local(cpu, offset))?;
    }
    push(cpu, mem, cpu.ecx)?;
    x87(cpu, mem, 0x22_d0f9, &[0xd9, 0x1c, 0x24], Some(cpu.esp))?;
    push_memory(cpu, mem, local(cpu, 8))?;
    at.call(cpu, mem, MEASURE, 1)
}

/// `0x22d108`: EAX the block; measures its whole string.
pub(super) fn text_bounds(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.eax;
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            let target = mem.u32(cpu.eax.wrapping_add(8))?;
            at.call(cpu, mem, target, 1)
        }
        1 => {
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x32_0870, 2)
        }
        2 => {
            let scale = local(cpu, 0xc);
            x87(cpu, mem, 0x22_d11d, &[0xd9, 0x45, 0x0c], Some(scale))?;
            cpu.ecx = pop(cpu, mem)?;
            push_memory(cpu, mem, local(cpu, 0x14))?;
            cpu.ecx = local(cpu, -8);
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.eax)?;
            push_memory(cpu, mem, local(cpu, 0x10))?;
            push(cpu, mem, cpu.ecx)?;
            x87(cpu, mem, 0x22_d12d, &[0xd9, 0x1c, 0x24], Some(cpu.esp))?;
            push_memory(cpu, mem, local(cpu, 8))?;
            at.call(cpu, mem, MEASURE, 3)
        }
        _ => {
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            ret(cpu, mem, 0x10)
        }
    }
}

/// `0x22d175`: cuts the copy and expands it.
fn cut(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = signed(mem, local(cpu, 0x14))?;
    let end = local(cpu, -0x820).wrapping_add(cpu.eax.wrapping_mul(2));
    clear_word(cpu, mem, end)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = local(cpu, -0x820);
    push(cpu, mem, cpu.eax)?;
    at.call(cpu, mem, EXPAND, 3)
}

/// `0x22d13d`: EBX the block; the bounds of a prefix of its string.
pub(super) fn bounds(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x820);
            cpu.eax = mem.u32(cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.ebx;
            let target = mem.u32(cpu.eax.wrapping_add(8))?;
            at.call(cpu, mem, target, 1)
        }
        1 => {
            logic(cpu, cpu.eax);
            cpu.esi = 0x400;
            if cpu.eax != 0 {
                let first = word(mem, cpu.eax)?;
                sub_flags(cpu, first.into(), 0, 16);
                if first != 0 {
                    cpu.ecx = cpu.eax;
                    cpu.edi = local(cpu, -0x820);
                    return at.call(cpu, mem, 0x13_fac0, 2);
                }
            }
            let copy = local(cpu, -0x820);
            clear_word(cpu, mem, copy)?;
            cut(at, cpu, mem)
        }
        2 => cut(at, cpu, mem),
        3 => {
            cpu.esi = mem.u32(cpu.ebx.wrapping_add(4))?;
            at.call(cpu, mem, 0x13_ed90, 4)
        }
        4 => {
            cpu.eax = signed(mem, cpu.ebx.wrapping_add(0x16))?;
            cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x1c))?;
            cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x18))?;
            mem.set_u32(0x4e_73a4, cpu.eax)?;
            cpu.eax = mem.u32(local(cpu, 8))?;
            mem.set_u32(0x4e_73ac, cpu.ecx)?;
            mem.set_u32(0x4e_73a8, cpu.edx)?;
            cpu.ecx = signed(mem, cpu.eax.wrapping_add(2))?;
            cpu.esi = signed(mem, cpu.eax.wrapping_add(6))?;
            sse(cpu, 0x22_d1bd, Cvtsi2ss, 0, cpu.ecx)?;
            mem.set_u32(local(cpu, 0x14), cpu.ecx)?;
            cpu.ecx = signed(mem, cpu.eax)?;
            cpu.eax = signed(mem, cpu.eax.wrapping_add(4))?;
            save(cpu, mem, 0, local(cpu, -0xc))?;
            sse(cpu, 0x22_d1d0, Cvtsi2ss, 0, cpu.ecx)?;
            cpu.ecx = mem.u32(local(cpu, 0x10))?;
            sse(cpu, 0x22_d1d7, Cvtsi2ss, 1, cpu.esi)?;
            save(cpu, mem, 1, local(cpu, -0x20))?;
            sse(cpu, 0x22_d1e0, Cvtsi2ss, 1, cpu.eax)?;
            save(cpu, mem, 0, local(cpu, -8))?;
            load(cpu, mem, 0, local(cpu, 0xc))?;
            cpu.eax = local(cpu, -0xc);
            save(cpu, mem, 0, local(cpu, -4))?;
            save(cpu, mem, 1, local(cpu, -0x1c))?;
            save(cpu, mem, 0, local(cpu, -0x18))?;
            at.call(cpu, mem, 0x23_60c3, 5)
        }
        5 => {
            cpu.ecx = mem.u32(local(cpu, 0x10))?;
            cpu.eax = local(cpu, -0x20);
            at.call(cpu, mem, 0x23_60c3, 6)
        }
        6 => {
            let value = mem.u32(local(cpu, -8))?;
            cpu.eax = truncate(cpu, 0x22_d210, value)?;
            load(cpu, mem, 0, local(cpu, -0x20))?;
            let left = mem.u32(local(cpu, 0x14))?;
            cpu.esi = sub(cpu, cpu.esi, left);
            let value = mem.u32(local(cpu, -0xc))?;
            cpu.edi = truncate(cpu, 0x22_d21d, value)?;
            put_word(mem, local(cpu, -0x14), cpu.eax as u16)?;
            cpu.eax = truncate(cpu, 0x22_d226, low(cpu, 0))?;
            let value = mem.u32(local(cpu, -0xc))?;
            sse(cpu, 0x22_d22a, SubSs, 0, value)?;
            let value = mem.u32(cpu.ebx.wrapping_add(0x20))?;
            sse(cpu, 0x22_d22f, MulSs, 0, value)?;
            push(cpu, mem, cpu.ecx)?;
            put_word(mem, local(cpu, -0xe), cpu.eax as u16)?;
            let value = mem.u32(local(cpu, -0x1c))?;
            cpu.eax = truncate(cpu, 0x22_d239, value)?;
            sse(cpu, 0x22_d23e, Cvtsi2ss, 1, cpu.esi)?;
            sse(cpu, 0x22_d242, DivSs, 0, low(cpu, 1))?;
            save(cpu, mem, 0, cpu.esp)?;
            push_memory(cpu, mem, local(cpu, 0x18))?;
            put_word(mem, local(cpu, -0x10), cpu.eax as u16)?;
            cpu.eax = local(cpu, -8);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, -0x14);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = local(cpu, -0x820);
            put_word(mem, local(cpu, -0x12), cpu.edi as u16)?;
            at.call(cpu, mem, 0x13_e9c0, 7)
        }
        _ => {
            cpu.eax = mem.u32(local(cpu, 0x1c))?;
            cpu.ecx = set_word(cpu.ecx, word(mem, local(cpu, -0x14))?);
            put_word(mem, cpu.eax, cpu.ecx as u16)?;
            cpu.ecx = set_word(cpu.ecx, word(mem, local(cpu, -2))?);
            put_word(mem, cpu.eax.wrapping_add(2), cpu.edi as u16)?;
            put_word(mem, cpu.eax.wrapping_add(6), cpu.ecx as u16)?;
            cpu.ecx = set_word(cpu.ecx, word(mem, local(cpu, -4))?);
            cpu.edi = pop(cpu, mem)?;
            put_word(mem, cpu.eax.wrapping_add(4), cpu.ecx as u16)?;
            cpu.esi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            ret(cpu, mem, 0x18)
        }
    }
}
