//! `units`, `unit_animation`, `unit_scripting` and the unit vector compare.

use super::{Exit, cpu::*};
use runtime::{CpuAbi, Guest, GuestFault};

const GAME_OPTIONS: u32 = 0x004e_6948;

/// `0xc42e0`: applies the placement record at `ecx` to unit `eax`.
pub(super) fn place(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    load_ss(c, m, 0, c.ecx, 0)?;
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = c.eax;
    c.eax = logic(c, c.eax & 0xffff);
    c.ebx = c.eax * 3;
    c.eax = m.u32(OBJECTS)?;
    c.edx = field(m, c.eax, 0x44)?;
    c.ebx = shl(c, c.ebx, 2);
    let floor = m.u32(0x0045_dbd8)?;
    compare(c, simd::comiss, 0, floor)?;
    c.esi = field(m, c.edx.wrapping_add(c.ebx), 8)?;
    if above(c) {
        c.eax = m.u32(c.ecx)?;
        set_field(m, c.esi, 0xec, c.eax)?;
    }
    let flags = byte(m, c.ecx, 4)?;
    if logic8(c, u32::from(flags) & 4) != 0 {
        let value = field(m, c.esi, 0x134)?;
        let value = logic(c, value | 0x1000);
        set_field(m, c.esi, 0x134, value)?;
    }
    let value = field(m, c.esi, 4)?;
    let value = logic(c, value | 0x8000);
    set_field(m, c.esi, 4, value)?;
    let flags = byte(m, c.ecx, 4)?;
    if logic8(c, u32::from(flags) & 1) == 0 {
        return place_leave(c, m);
    }
    c.eax = field(m, c.esi, 0x134)?;
    push(c, m, u32::MAX)?;
    push(c, m, 3)?;
    c.eax = logic(c, c.eax | 0x40);
    push(c, m, c.edi)?;
    c.ecx = logic(c, 0);
    set_field(m, c.esi, 0x134, c.eax)?;
    m.call(c, 0x000c_98a0, 0x000c_434d)
}

fn place_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn place_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x000c_434d => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = field(m, c.ecx, 0x44)?;
            c.ecx = field(m, c.edx.wrapping_add(c.ebx), 8)?;
            c.eax = sx16(half(m, c.ecx, 0x12a)?);
            c.eax = add(c, c.eax, c.ecx);
            if berserk_animation(c, m)? {
                push(c, m, 1)?;
                push(c, m, 0x3dcc_cccd)?;
                c.eax = c.edi;
                return m.call(c, 0x0010_f930, 0x000c_438c);
            }
            place_reset(c, m)
        }
        0x000c_438c => place_reset(c, m),
        0x000c_43af => m.call(c, 0x000d_6a70, 0x000c_43b4),
        0x000c_43b4 => {
            push(c, m, c.edi)?;
            m.call(c, 0x000c_cff0, 0x000c_43ba)
        }
        0x000c_43ba => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = field(m, c.ecx, 0x44)?;
            c.ebx = field(m, c.edx.wrapping_add(c.ebx), 8)?;
            c.eax = field(m, c.ebx, 0x238)?;
            cmp(c, c.eax, u32::MAX);
            if !zero_flag(c) {
                push(c, m, c.eax)?;
                return m.call(c, 0x000b_8540, 0x000c_43d8);
            }
            place_weapons(c, m)
        }
        0x000c_43d8 => {
            set_field(m, c.ebx, 0x238, u32::MAX)?;
            place_weapons(c, m)
        }
        0x000c_43f9 => {
            push(c, m, c.edi)?;
            m.call(c, 0x000b_d020, 0x000c_43ff)
        }
        0x000c_43ff => place_leave(c, m),
        _ => unreachable!("unit place resume {pc:#x}"),
    }
}

/// The animation at `eax` is state `C000043`.
fn berserk_animation(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    let graph = field(m, c.eax, 0x68)?;
    cmp(c, graph, u32::MAX);
    if zero_flag(c) {
        return Ok(false);
    }
    let id = m.u32(c.eax)?;
    cmp(c, id, u32::MAX);
    if zero_flag(c) {
        return Ok(false);
    }
    let index = half(m, c.eax, 6)?;
    sub_flags(c, u32::from(index), 0xffff, 16);
    if zero_flag(c) {
        return Ok(false);
    }
    let state = field(m, c.eax, 0x7c)?;
    cmp(c, state, 0x0c00_0043);
    Ok(zero_flag(c))
}

fn place_reset(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(0x0046_7420)?;
    c.xmm[0] = [0; 16];
    push(c, m, 0)?;
    push(c, m, 0)?;
    push(c, m, c.eax)?;
    push(c, m, c.edi)?;
    store_ss(c, m, 0, c.esi, 0xec)?;
    store_ss(c, m, 0, c.esi, 0xf0)?;
    m.call(c, 0x000d_6800, 0x000c_43af)
}

fn place_weapons(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    push(c, m, 0)?;
    push(c, m, 1)?;
    push(c, m, 0)?;
    push(c, m, u32::MAX)?;
    push(c, m, c.edi)?;
    m.set_u16(c.esi.wrapping_add(0x23e), 0)?;
    m.call(c, 0x000c_aa60, 0x000c_43f9)
}

/// `0xc96b0`: how hard a ping of the given damage hits unit `eax`, to `[edi]`.
pub(super) fn ping_thresholds(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    push(c, m, c.esi)?;
    c.esi = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    m.set_u32(c.edi, 0)?;
    c.eax = field(m, c.esi, 0x12c)?;
    cmp(c, c.eax, u32::MAX);
    if zero_flag(c) {
        return unit_thresholds(c, m);
    }
    c.ecx = m.u32(0x004f_55f0)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = imul(c, c.eax, 0x888);
    c.ecx = field(m, c.eax.wrapping_add(c.edx), 0x54)?;
    m.call(c, 0x001e_4a10, 0x000c_96f4)
}

pub(super) fn ping_thresholds_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Exit {
    if logic(c, c.eax) == 0 {
        return unit_thresholds(c, m);
    }
    load_ss(c, m, 1, c.esp, 8)?;
    compare(c, simd::comiss, 1, field(m, c.eax, 0x24)?)?;
    if above(c) {
        return thresholds_leave(c, m, Some(2));
    }
    load_ss(c, m, 0, c.esp, 0xc)?;
    compare(c, simd::comiss, 0, field(m, c.eax, 0x28)?)?;
    if above(c) {
        return thresholds_leave(c, m, Some(2));
    }
    compare(c, simd::comiss, 1, field(m, c.eax, 0x18)?)?;
    if above(c) {
        return thresholds_leave(c, m, Some(1));
    }
    compare(c, simd::comiss, 0, field(m, c.eax, 0x1c)?)?;
    let level = above(c).then_some(1);
    thresholds_leave(c, m, level)
}

/// The unit definition's thresholds, for a unit with no character.
fn unit_thresholds(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(c.esi)?;
    c.ecx = m.u32(TAGS)?;
    load_ss(c, m, 0, c.esp, 0xc)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.eax = field(m, c.eax.wrapping_add(c.ecx), 8)?;
    compare(c, simd::comiss, 0, field(m, c.eax, 0x10c)?)?;
    if above(c) {
        return thresholds_leave(c, m, Some(2));
    }
    compare(c, simd::comiss, 0, field(m, c.eax, 0x104)?)?;
    if above(c) {
        return thresholds_leave(c, m, Some(1));
    }
    load_ss(c, m, 0, c.esp, 8)?;
    compare(c, simd::comiss, 0, field(m, c.eax, 0x104)?)?;
    let level = above(c).then_some(1);
    thresholds_leave(c, m, level)
}

fn thresholds_leave(c: &mut CpuAbi, m: &mut Guest, level: Option<u32>) -> Exit {
    if let Some(level) = level {
        m.set_u32(c.edi, level)?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

/// `0xc9770`: the ping animation type for unit `eax`.
pub(super) fn ping_type(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    push(c, m, c.ecx)?;
    c.edx = m.u32(OBJECTS)?;
    c.edx = field(m, c.edx, 0x44)?;
    c.ecx = c.eax;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx *= 3;
    push(c, m, c.esi)?;
    c.esi = field(m, c.edx.wrapping_add(c.ecx * 4), 8)?;
    c.ecx = m.u32(c.esi)?;
    c.edx = m.u32(TAGS)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.ecx = field(m, c.ecx.wrapping_add(c.edx), 8)?;
    c.edx = logic(c, 0);
    logic8(c, c.ebx);
    set_local(c, m, 4, c.edx)?;
    if !zero_flag(c) {
        return dead_ping(c, m);
    }
    c.ecx = low8(c.ecx, u32::from(byte(m, c.esi, 0x10a)?));
    c.ecx = low8(c.ecx, shr(c, c.ecx, 2, 8));
    if logic8(c, c.ecx & 1) != 0 {
        c.eax = c.edx;
        return ping_leave(c, m);
    }
    c.edx = local(c, m, 0x20)?;
    c.ecx = local(c, m, 0x1c)?;
    push(c, m, c.edi)?;
    push(c, m, c.edx)?;
    push(c, m, c.ecx)?;
    c.edi = c.esp.wrapping_add(0x10);
    m.call(c, 0x000c_96b0, 0x000c_982b)
}

/// The ping of a unit that is dying (`bl`).
fn dead_ping(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    for (off, kind) in [(0xc, 6), (0x10, 5)] {
        c.eax = low8(c.eax, u32::from(byte(m, c.esp, off)?));
        if logic8(c, c.eax) != 0 {
            c.eax = kind;
            return ping_leave(c, m);
        }
    }
    load_ss(c, m, 0, c.ecx, 0x114)?;
    compare(c, simd::comiss, 0, m.u32(0x0045_dbd8)?)?;
    if above(c) {
        load_ss(c, m, 0, c.esi, 0xf8)?;
        ss(c, simd::addss, 0, local(c, m, 0x20)?)?;
        compare(c, simd::comiss, 0, field(m, c.ecx, 0x114)?)?;
        if above(c) {
            c.eax = 7;
            return ping_leave(c, m);
        }
    }
    c.eax = 3;
    ping_leave(c, m)
}

fn ping_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0x18)
}

pub(super) fn ping_type_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Exit {
    c.eax = low8(c.eax, u32::from(byte(m, c.esp, 0x1c)?));
    logic8(c, c.eax);
    c.edi = pop(c, m)?;
    if !zero_flag(c) {
        c.eax = 2;
    } else {
        c.eax = low8(c.eax, u32::from(byte(m, c.esp, 0x14)?));
        logic8(c, c.eax);
        let capped = !zero_flag(c);
        c.eax = local(c, m, 4)?;
        if capped {
            cmp(c, c.eax, 1);
            if !less_or_equal(c) {
                c.eax = 1;
            }
        }
    }
    c.edx = field(m, c.esi, 0x134)?;
    c.edx = shr(c, c.edx, 5, 32);
    if logic8(c, c.edx & 1) == 0 {
        c.ecx = m.u32(GAME_OPTIONS)?;
        cmp(c, field(m, c.ecx, 8)?, 1);
        // Dispatch the original JNE with its flags and stack intact. Firefight
        // can override the branch, while campaign uses the original check.
        return Ok(runtime::TransferAbi::jump(super::GHOST_GATE));
    }
    cmp(c, c.eax, 1);
    if !less_or_equal(c) {
        c.eax = 1;
    }
    ping_leave(c, m)
}

/// `0x10f930`: sets the unit animation's time, from the end when the second
/// argument says so.
pub(super) fn set_animation_time(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.eax = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    push(c, m, c.esi)?;
    c.esi = sx16(half(m, c.eax, 0x12a)?);
    c.ecx = field(m, c.esi.wrapping_add(c.eax), 0x68)?;
    c.esi = add(c, c.esi, c.eax);
    c.eax = low8(c.eax, logic8(c, 0));
    cmp(c, c.ecx, u32::MAX);
    if zero_flag(c) || !playing(c, m)? {
        return animation_time_leave(c, m);
    }
    c.eax = low8(c.eax, u32::from(byte(m, c.esp, 0xc)?));
    if logic8(c, c.eax) != 0 {
        c.ecx = c.esi;
        return m.call(c, 0x001c_cb40, 0x0010_f975);
    }
    load_ss(c, m, 0, c.esp, 8)?;
    scale_time(c, m)
}

/// The channel at `esi` has an animation.
fn playing(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    cmp(c, m.u32(c.esi)?, u32::MAX);
    if zero_flag(c) {
        return Ok(false);
    }
    let index = half(m, c.esi, 6)?;
    sub_flags(c, u32::from(index), 0xffff, 16);
    Ok(!zero_flag(c))
}

fn scale_time(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if playing(c, m)? {
        ss(c, simd::mulss, 0, m.u32(0x0045_dcfc)?)?;
        push(c, m, c.ecx)?;
        c.eax = c.esi;
        store_ss(c, m, 0, c.esp, 0)?;
        return m.call(c, 0x001c_6560, 0x0010_f9a4);
    }
    finish_time(c, m)
}

fn finish_time(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = low8(c.eax, 1);
    animation_time_leave(c, m)
}

fn animation_time_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esi = pop(c, m)?;
    m.ret(c, 8)
}

pub(super) fn set_animation_time_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0010_f975 {
        ss(c, simd::subss, 0, local(c, m, 8)?)?;
        scale_time(c, m)
    } else {
        finish_time(c, m)
    }
}

/// `0x1137b0`: the interpolation time of a change from animation state `ecx`
/// to `eax`.
pub(super) fn interpolation_time(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    cmp(c, c.eax, 0x0900_0020);
    load_ss(c, m, 1, 0x0044_54e4, 0)?;
    movaps(c, 0, 1);
    let mut long = zero_flag(c);
    for state in [0x0900_001f, 0x0900_06b2] {
        if !long {
            cmp(c, c.eax, state);
            long = zero_flag(c);
        }
    }
    if long {
        load_ss(c, m, 0, 0x0045_dcd0, 0)?;
    }
    let mut short = logic8(c, c.edx) != 0;
    if !short {
        c.edx = low8(c.edx, u32::from(byte(m, c.esp, 4)?));
        short = logic8(c, c.edx) != 0;
    }
    if short {
        movaps(c, 0, 1);
    }
    const RELOADS: [u32; 4] = [0x0a00_0014, 0x0900_0015, 0x0900_0016, 0x0a00_0017];
    cmp(c, c.ecx, 0x0400_000c);
    let quick = if zero_flag(c) {
        any_equal(c, c.eax, &RELOADS)
    } else {
        any_equal(c, c.ecx, &RELOADS)
            && (any_equal(c, c.eax, &RELOADS) || any_equal(c, c.eax, &[0x0400_000c]))
    };
    if quick {
        movaps(c, 0, 1);
    }
    load_ss(c, m, 1, c.esp, 8)?;
    compare(c, simd::comiss, 0, low_ss(c, 1))?;
    if !above(c) {
        movaps(c, 0, 1);
    }
    m.ret(c, 8)
}

/// A `cmp`/`je` chain.
fn any_equal(c: &mut CpuAbi, value: u32, states: &[u32]) -> bool {
    states.iter().any(|&state| {
        cmp(c, value, state);
        zero_flag(c)
    })
}

/// `0x11aac0`: blends unit `eax`'s weapon overlay in over `[esp+4]` ticks.
pub(super) fn raise_weapon(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    weapon_blend(c, m, 0, 0x0011_ab07)
}

/// `0x11ab10`: the same, lowering it.
pub(super) fn lower_weapon(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    weapon_blend(c, m, 1, 0x0011_ab57)
}

fn weapon_blend(c: &mut CpuAbi, m: &mut Guest, low: u32, resume: u32) -> Exit {
    cmp(c, c.eax, u32::MAX);
    if zero_flag(c) {
        return m.ret(c, 4);
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.ecx = sx16(half(m, c.esp, 4)?);
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.eax = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    c.edx = sx16(half(m, c.eax, 0x33e)?);
    push(c, m, c.ebx)?;
    ss(c, simd::cvtsi2ss, 0, c.ecx)?;
    ss(c, simd::mulss, 0, m.u32(0x0045_dc6c)?)?;
    push(c, m, c.ecx)?;
    c.ecx = c.edx.wrapping_add(c.eax).wrapping_add(0x88);
    // `xor bl,bl` to raise, `mov bl,1` to lower.
    let bl = if low == 0 { logic8(c, 0) } else { low };
    c.ebx = low8(c.ebx, bl);
    store_ss(c, m, 0, c.esp, 0)?;
    m.call(c, 0x001d_9240, resume)
}

pub(super) fn weapon_blend_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Exit {
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x24f7b0`: whether two unit vectors are within quantization error.
pub(super) fn compare_unit_vectors(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esp = sub(c, c.esp, 0x18);
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    m.call(c, 0x0024_f590, 0x0024_f7ba)
}

fn vectors_leave(c: &mut CpuAbi, m: &mut Guest, close: bool) -> Exit {
    c.edi = pop(c, m)?;
    c.eax = low8(c.eax, if close { 1 } else { logic8(c, 0) });
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x18);
    m.ret(c, 4)
}

pub(super) fn compare_unit_vectors_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0024_f7ba => {
            c.ecx = local(c, m, 0x24)?;
            c.esi = c.eax;
            m.call(c, 0x0024_f590, 0x0024_f7c5)
        }
        0x0024_f7c5 => {
            c.edi = c.eax;
            cmp(c, c.esi, c.edi);
            if zero_flag(c) {
                return vectors_leave(c, m, true);
            }
            c.edx = c.esp.wrapping_add(8);
            c.ecx = c.esi;
            m.call(c, 0x0024_f6b0, 0x0024_f7e0)
        }
        0x0024_f7e0 => {
            c.edx = c.esp.wrapping_add(0x14);
            c.ecx = c.edi;
            m.call(c, 0x0024_f6b0, 0x0024_f7eb)
        }
        0x0024_f7eb => {
            for (r, first, second) in [(2, 0x10, 0x1c), (1, 0xc, 0x18), (0, 8, 0x14)] {
                load_ss(c, m, r, c.esp, first)?;
                ss(c, simd::subss, r, local(c, m, second)?)?;
            }
            movaps(c, 3, 2);
            ss(c, simd::mulss, 3, low_ss(c, 2))?;
            movaps(c, 2, 1);
            ss(c, simd::mulss, 2, low_ss(c, 1))?;
            movaps(c, 1, 0);
            ss(c, simd::mulss, 1, low_ss(c, 0))?;
            load_ss(c, m, 0, 0x0045_dc1c, 0)?;
            ss(c, simd::addss, 3, low_ss(c, 2))?;
            ss(c, simd::addss, 3, low_ss(c, 1))?;
            compare(c, simd::comiss, 0, low_ss(c, 3))?;
            let close = above(c);
            vectors_leave(c, m, close)
        }
        _ => unreachable!("unit vector compare resume {pc:#x}"),
    }
}
