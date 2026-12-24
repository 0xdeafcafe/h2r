//! `bipeds`: placement, transform repair, seat exit, melee offset and the
//! impulse a vehicle seat gives.

use super::{Exit, cpu::*};
use runtime::{CpuAbi, Guest};

/// The global zero vectors retail copies when a normalise fails.
const ZERO_VECTOR: u32 = 0x0046_87b0;
const FORWARD_VECTOR: u32 = 0x0046_87a8;
const GAME_TIME: u32 = 0x0051_0c54;

fn eax(c: &mut CpuAbi) -> &mut u32 {
    &mut c.eax
}

fn ecx(c: &mut CpuAbi) -> &mut u32 {
    &mut c.ecx
}

fn edx(c: &mut CpuAbi) -> &mut u32 {
    &mut c.edx
}

/// `0xdc4c0`: lifts the placement's position by the definition's offset
/// along its up vector.
pub(super) fn adjust_placement(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = local(c, m, 4)?;
    c.ecx = m.u32(c.eax)?;
    c.edx = m.u32(TAGS)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.ecx = field(m, c.ecx.wrapping_add(c.edx), 8)?;
    let flags = byte(m, c.ecx, 0x264)?;
    if logic8(c, u32::from(flags) & 1) == 0 {
        return m.ret(c, 4);
    }
    c.edx = field(m, c.ecx, 0x264)?;
    c.edx = shr(c, c.edx, 4, 32);
    if logic8(c, c.edx & 1) != 0 {
        return m.ret(c, 4);
    }
    load_ss(c, m, 0, c.ecx, 0x270)?;
    for (up, position) in [(0x34, 0x1c), (0x38, 0x20), (0x3c, 0x24)] {
        load_ss(c, m, 1, c.eax, up)?;
        ss(c, simd::mulss, 1, low_ss(c, 0))?;
        ss(c, simd::addss, 1, field(m, c.eax, position)?)?;
        store_ss(c, m, 1, c.eax, position)?;
    }
    m.ret(c, 4)
}

/// `0xe0d70`: the z offset of an invisible crouched biped's melee, to the
/// out float; `al` whether there is one.
pub(super) fn melee_z_offset(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.ecx = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    c.ecx = low8(c.ecx, u32::from(byte(m, c.ecx, 0x3aa)?));
    c.eax = low8(c.eax, logic8(c, 0));
    if logic8(c, c.ecx) == 0 {
        return m.ret(c, 4);
    }
    c.eax = m.u32(GAME_TIME)?;
    load_ss(c, m, 0, c.eax, 4)?;
    ss(c, simd::mulss, 0, m.u32(0x0044_07b8)?)?;
    c.edx = local(c, m, 4)?;
    c.ecx = sx8(c.ecx as u8);
    ss(c, simd::cvtsi2ss, 1, c.ecx)?;
    ss(c, simd::mulss, 0, low_ss(c, 1))?;
    store_ss(c, m, 0, c.edx, 0)?;
    c.eax = low8(c.eax, 1);
    m.ret(c, 4)
}

/// `0xdffa0`: repairs a free biped's velocity and facing.
pub(super) fn fix_transform(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = local(c, m, 4)?;
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.eax = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    cmp(c, field(m, c.eax, 0x14)?, u32::MAX);
    if !zero_flag(c) {
        return m.ret(c, 0x10);
    }
    c.ecx = m.u32(c.eax)?;
    c.edx = m.u32(TAGS)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.ecx = field(m, c.ecx.wrapping_add(c.edx), 8)?;
    c.edx = field(m, c.ecx, 0x264)?;
    c.edx = shr(c, c.edx, 3, 32);
    if logic8(c, c.edx & 1) != 0 {
        return m.ret(c, 0x10);
    }
    let state = byte(m, c.eax, 0x3dc)?;
    sub_flags(c, u32::from(state), 3, 8);
    if zero_flag(c) {
        return m.ret(c, 0x10);
    }
    c.ecx = local(c, m, 0x10)?;
    if logic(c, c.ecx) != 0 {
        c.edx = m.u32(ZERO_VECTOR)?;
        load_ss(c, m, 0, c.ecx, 8)?;
        compare(c, simd::ucomiss, 0, field(m, c.edx, 8)?)?;
        lahf(c);
        // Only a height that differs from zero's is flattened.
        if ah_parity(c) {
            let (from, to) = (c.edx, c.ecx);
            copy3(c, m, from, to, [eax, eax, edx])?;
        }
    }
    push(c, m, c.esi)?;
    c.esi = local(c, m, 0x10)?;
    if logic(c, c.esi) != 0 {
        load_ss(c, m, 1, c.esi, 8)?;
        c.xmm[0] = [0; 16];
        compare(c, simd::ucomiss, 1, low_ss(c, 0))?;
        lahf(c);
        if ah_parity(c) {
            c.eax = c.esi;
            store_ss(c, m, 0, c.esi, 8)?;
            return m.call(c, 0x0003_0bf0, 0x000e_0042);
        }
    }
    fix_leave(c, m)
}

fn fix_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esi = pop(c, m)?;
    m.ret(c, 0x10)
}

pub(super) fn fix_transform_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Exit {
    compare(c, simd::ucomiss, 0, m.u32(0x0045_dbd8)?)?;
    lahf(c);
    if !ah_parity(c) {
        c.eax = m.u32(FORWARD_VECTOR)?;
        let (from, to) = (c.eax, c.esi);
        copy3(c, m, from, to, [ecx, edx, eax])?;
    }
    fix_leave(c, m)
}

/// `0xe0070`: settles biped `edi` leaving the seat of unit `[esp+4]`.
pub(super) fn exit_seat_end(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(OBJECTS)?;
    c.esp = sub(c, c.esp, 0x20);
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = local(c, m, 0x2c)?;
    push(c, m, c.esi)?;
    c.esi = field(m, c.eax, 0x44)?;
    c.eax = c.edi;
    c.eax = logic(c, c.eax & 0xffff);
    c.ecx = c.eax * 3;
    c.ebx = field(m, c.esi.wrapping_add(c.ecx * 4), 8)?;
    c.eax = c.ebp;
    m.call(c, 0x000b_af40, 0x000e_0097)
}

pub(super) fn exit_seat_end_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x000e_0097 => {
            cmp(c, c.eax, u32::MAX);
            if !zero_flag(c) {
                c.ecx = c.eax;
                c.ecx = logic(c, c.ecx & 0xffff);
                c.edx = c.ecx * 3;
                c.ecx = 1;
                set_local(c, m, 0x30, c.ecx)?;
                c.ecx = low8(c.ecx, u32::from(byte(m, c.esi.wrapping_add(c.edx * 4), 3)?));
                c.edx = local(c, m, 0x30)?;
                c.edx = shl(c, c.edx, c.ecx);
                if logic8(c, c.edx & 2) != 0 {
                    c.ebp = c.eax;
                }
            }
            c.xmm[0] = [0; 16];
            c.esi = c.ebx.wrapping_add(0x70);
            c.eax = c.esi;
            store_ss(c, m, 0, c.ebx, 0x78)?;
            m.call(c, 0x0003_0bf0, 0x000e_00d3)
        }
        0x000e_00d3 => {
            compare(c, simd::ucomiss, 0, m.u32(0x0045_dbd8)?)?;
            lahf(c);
            if !ah_parity(c) {
                c.eax = m.u32(FORWARD_VECTOR)?;
                let (from, to) = (c.eax, c.esi);
                copy3(c, m, from, to, [ecx, edx, eax])?;
            }
            c.ecx = m.u32(ZERO_VECTOR)?;
            c.edx = m.u32(c.ecx)?;
            c.ebx = add(c, c.ebx, 0x7c);
            m.set_u32(c.ebx, c.edx)?;
            c.eax = field(m, c.ecx, 4)?;
            set_field(m, c.ebx, 4, c.eax)?;
            c.ecx = field(m, c.ecx, 8)?;
            set_field(m, c.ebx, 8, c.ecx)?;
            c.ecx = c.edi;
            m.call(c, 0x000e_57e0, 0x000e_0115)
        }
        0x000e_0115 => {
            c.ebx = logic(c, 0);
            cmp(c, c.ebp, u32::MAX);
            c.ebx = low8(c.ebx, u32::from(zero_flag(c)));
            exit_attempt(c, m)
        }
        0x000e_0149 => {
            load_ss(c, m, 0, c.esp, 0x30)?;
            ss(c, simd::mulss, 0, m.u32(0x0045_dc0c)?)?;
            push(c, m, 1)?;
            push(c, m, c.ecx)?;
            store_ss(c, m, 0, c.esp, 0)?;
            for value in [0, 0, 0, c.esi, c.edi] {
                push(c, m, value)?;
            }
            m.call(c, 0x000c_5460, 0x000e_016c)
        }
        0x000e_016c => {
            if logic8(c, c.eax) != 0 {
                return exit_tried(c, m);
            }
            c.edx = m.u32(OBJECTS)?;
            c.eax = c.ebp;
            c.eax = logic(c, c.eax & 0xffff);
            c.ecx = c.eax * 3;
            c.eax = field(m, c.edx, 0x44)?;
            c.eax = field(m, c.eax.wrapping_add(c.ecx * 4), 8)?;
            c.ecx = c.eax.wrapping_add(0x30);
            c.edx = m.u32(c.ecx)?;
            set_local(c, m, 0x14, c.edx)?;
            c.edx = field(m, c.ecx, 4)?;
            c.ecx = field(m, c.ecx, 8)?;
            push(c, m, 1)?;
            set_local(c, m, 0x1c, c.edx)?;
            c.edx = field(m, c.eax, 0x3c)?;
            c.eax = c.edx;
            push(c, m, c.eax)?;
            push(c, m, 0)?;
            push(c, m, 0)?;
            set_local(c, m, 0x2c, c.ecx)?;
            c.ecx = c.esp.wrapping_add(0x24);
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            set_local(c, m, 0x28, c.edx)?;
            m.call(c, 0x000c_5460, 0x000e_01ba)
        }
        0x000e_01ba => exit_tried(c, m),
        _ => unreachable!("seat exit resume {pc:#x}"),
    }
}

/// Tries attempt `ebx`: the vehicle first, when there is one, then nothing.
fn exit_attempt(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    cmp(c, c.ebx, 2);
    if (c.ebx as i32) >= 2 {
        return exit_leave(c, m);
    }
    if logic(c, c.ebx) == 0 {
        c.esi = c.ebp;
    } else {
        c.esi = logic(c, u32::MAX);
    }
    c.edx = c.esp.wrapping_add(0x30);
    push(c, m, c.edx)?;
    c.eax = c.esp.wrapping_add(0x14);
    push(c, m, c.eax)?;
    c.ecx = c.esp.wrapping_add(0x28);
    c.eax = c.edi;
    m.call(c, 0x000d_f5f0, 0x000e_0149)
}

fn exit_tried(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    inc_flags(c, c.ebx);
    c.ebx = c.ebx.wrapping_add(1);
    if logic8(c, c.eax) == 0 {
        exit_attempt(c, m)
    } else {
        exit_leave(c, m)
    }
}

fn exit_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x20);
    m.ret(c, 4)
}

/// `0xe5300`: the impulse biped `eax` gives the vehicle it sits in.
pub(super) fn impulse_vehicle_seat(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.ecx = c.eax;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.esp = sub(c, c.esp, 0x1c);
    c.ecx *= 3;
    push(c, m, c.ebx)?;
    c.ebx = field(m, c.edx.wrapping_add(c.ecx * 4), 8)?;
    c.ecx = field(m, c.ebx, 0x14)?;
    cmp(c, c.ecx, u32::MAX);
    if zero_flag(c) {
        return impulse_leave(c, m);
    }
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx *= 3;
    push(c, m, c.esi)?;
    c.esi = c.edx.wrapping_add(c.ecx * 4);
    c.ecx = low8(c.ecx, u32::from(byte(m, c.esi, 3)?));
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    if logic8(c, c.edx & 2) == 0 {
        return impulse_leave_esi(c, m);
    }
    c.edx = m.u32(c.ebx)?;
    c.ecx = m.u32(TAGS)?;
    c.edx = logic(c, c.edx & 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.edx = field(m, c.edx.wrapping_add(c.ecx), 8)?;
    push(c, m, c.edi)?;
    c.edi = field(m, c.esi, 8)?;
    set_local(c, m, 0xc, c.edx)?;
    cmp(c, field(m, c.edi, 0x14)?, u32::MAX);
    if zero_flag(c) {
        return impulse_leave_edi(c, m);
    }
    c.edx = m.u32(c.edi)?;
    c.edx = logic(c, c.edx & 0xffff);
    c.edx = shl(c, c.edx, 4);
    push(c, m, c.ebp)?;
    c.ebp = field(m, c.edx.wrapping_add(c.ecx), 8)?;
    c.esi = c.esp.wrapping_add(0x20);
    m.call(c, 0x000b_9dd0, 0x000e_5388)
}

fn impulse_leave_edi(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    impulse_leave_esi(c, m)
}

fn impulse_leave_esi(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esi = pop(c, m)?;
    impulse_leave(c, m)
}

fn impulse_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x1c);
    m.ret(c, 4)
}

pub(super) fn impulse_vehicle_seat_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x000e_5388 => {
            c.eax = local(c, m, 0x30)?;
            c.eax = sub(c, c.eax, 0);
            let offset = if zero_flag(c) { 0x278 } else { 0x274 };
            load_ss(c, m, 4, c.ebp, offset)?;
            compare(c, simd::comiss, 4, m.u32(0x0045_dbd8)?)?;
            c.ebp = pop(c, m)?;
            if !above(c) {
                return impulse_leave_edi(c, m);
            }
            c.eax = field(m, c.edi, 0xb4)?;
            cmp(c, c.eax, u32::MAX);
            if zero_flag(c) {
                return impulse_leave_edi(c, m);
            }
            c.ecx = sx8(byte(m, c.ebx, 0x18)?);
            c.eax = logic(c, c.eax & 0xffff);
            c.esi = c.eax * 5;
            c.eax = m.u32(0x0051_e9b8)?;
            c.edi = field(m, c.eax, 0x44)?;
            c.esi = shl(c, c.esi, 5);
            c.esi = add(c, c.esi, c.edi);
            push(c, m, c.esi)?;
            m.call(c, 0x001c_fe70, 0x000e_53df)
        }
        0x000e_53df => {
            c.edi = c.eax;
            cmp(c, c.edi, u32::MAX);
            if zero_flag(c) {
                return impulse_leave_edi(c, m);
            }
            c.ecx = c.esi;
            m.call(c, 0x001d_0bb0, 0x000e_53ed)
        }
        0x000e_53ed => {
            c.ecx = local(c, m, 0xc)?;
            c.edx = m.u32(GAME_TIME)?;
            c.eax = m.u32(0x0051_e9c4)?;
            movaps(c, 1, 0);
            load_ss(c, m, 0, c.ecx, 0x274)?;
            ss(c, simd::divss, 0, low_ss(c, 1))?;
            ss(c, simd::mulss, 0, field(m, c.edx, 4)?)?;
            ss(c, simd::mulss, 0, m.u32(c.eax)?)?;
            c.eax = m.u32(0x0046_87bc)?;
            load_ss(c, m, 1, c.eax, 0)?;
            ss(c, simd::mulss, 0, low_ss(c, 4))?;
            ss(c, simd::mulss, 1, low_ss(c, 0))?;
            store_ss(c, m, 1, c.esp, 0x10)?;
            load_ss(c, m, 1, c.eax, 4)?;
            ss(c, simd::mulss, 1, low_ss(c, 0))?;
            store_ss(c, m, 1, c.esp, 0x14)?;
            load_ss(c, m, 1, c.eax, 8)?;
            ss(c, simd::mulss, 1, low_ss(c, 0))?;
            c.edx = c.esp.wrapping_add(0x10);
            c.eax = c.esp.wrapping_add(0x1c);
            c.ecx = c.esi;
            store_ss(c, m, 1, c.esp, 0x18)?;
            m.call(c, 0x001d_1160, 0x000e_5458)
        }
        0x000e_5458 => impulse_leave_edi(c, m),
        _ => unreachable!("vehicle seat impulse resume {pc:#x}"),
    }
}
