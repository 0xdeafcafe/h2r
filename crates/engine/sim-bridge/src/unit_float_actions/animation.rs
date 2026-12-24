//! `unit_animation` and `unit_dialogue`: an animation's range and ticks,
//! speech length and the impulse sound notice.

use super::{Exit, cpu::*};
use runtime::{CpuAbi, Guest};

const TICK_SCALE: u32 = 0x0045_dc6c;

/// `0x10fa80`: the range and tick count of unit `eax`'s animation for a
/// seat and state, to the two out words.
pub(super) fn range_and_ticks(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esp = sub(c, c.esp, 0x38);
    c.edx = m.u32(OBJECTS)?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = logic(c, u32::MAX);
    cmp(c, c.eax, c.ebp, 32);
    let listed = !zero_flag(c);
    push(c, m, c.esi)?;
    c.ebx = c.ecx;
    m.set_u8(c.esp.wrapping_add(0xf), 0)?;
    if listed {
        c.esi = field(m, c.edx, 0x44)?;
        c.ecx = c.eax;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx *= 3;
        c.ecx = field(m, c.esi.wrapping_add(c.ecx * 4), 8)?;
        cmp(c, byte(m, c.ecx, 0xb3)?, 0, 8);
        if above(c) {
            return range_return(c, m);
        }
    }
    c.ecx = field(m, c.edx, 0x44)?;
    push(c, m, c.edi)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.edx = c.esp.wrapping_add(0x14);
    push(c, m, c.edx)?;
    c.eax *= 3;
    c.esi = field(m, c.ecx.wrapping_add(c.eax * 4), 8)?;
    c.edi = sx16(half(m, c.esi, 0x12a)?);
    c.eax = field(m, c.esp, 0x50)?;
    push(c, m, 1)?;
    push(c, m, c.ebx)?;
    push(c, m, 0x0700_0101)?;
    push(c, m, 0x0700_0101)?;
    c.edi = add(c, c.edi, c.esi);
    push(c, m, c.eax)?;
    c.ecx = c.esp.wrapping_add(0x30);
    c.edx = c.esp.wrapping_add(0x40);
    c.eax = c.edi;
    m.set_u16(c.esp.wrapping_add(0x2c), c.ebp as u16)?;
    m.set_u16(c.esp.wrapping_add(0x2e), c.ebp as u16)?;
    m.call(c, 0x001c_c3f0, 0x0010_fb02)
}

/// Pops the frame below `edi`.
fn range_return(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = low8(c.eax, byte(m, c.esp, 0xf)?);
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x38);
    m.ret(c, 0x14)
}

fn range_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    range_return(c, m)
}

/// The animation entry in `eax`, when there is one, names its ticks.
fn range_entry(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esi = c.eax;
    if logic(c, c.esi) == 0 {
        return range_leave(c, m);
    }
    c.ecx = c.esi;
    m.call(c, 0x001d_ae20, 0x0010_fc14)
}

pub(super) fn range_and_ticks_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0010_fb02 => {
            cmp(c, u32::from(half(m, c.esp, 0x16)?), 0xffff, 16);
            let found = !zero_flag(c);
            c.ebp = field(m, c.esp, 0x14)?;
            if found {
                c.ecx = field(m, c.edi, 0x68)?;
                c.edx = m.u32(TAGS)?;
                c.ecx = logic(c, c.ecx & 0xffff);
                c.ecx = shl(c, c.ecx, 4);
                c.edx = field(m, c.ecx.wrapping_add(c.edx), 8)?;
                push(c, m, c.ebp)?;
                return m.call(c, 0x001d_aea0, 0x0010_fb2a);
            }
            c.eax = sx16(half(m, c.esi, 0x33e)?);
            c.ecx = c.eax.wrapping_add(c.esi).wrapping_add(0x9c);
            c.eax = c.esp.wrapping_add(0x28);
            m.call(c, 0x001c_6390, 0x0010_fb46)
        }
        0x0010_fb2a | 0x0010_fc03 => range_entry(c, m),
        0x0010_fb46 => {
            c.eax = field(m, c.edi, 0x68)?;
            c.ecx = field(m, c.edi, 0x74)?;
            c.edx = field(m, c.edi, 0x78)?;
            c.ebp = logic(c, u32::MAX);
            cmp(c, c.eax, c.ebp, 32);
            if zero_flag(c) {
                return range_leave(c, m);
            }
            for value in [0, 0, 0, c.edx, c.ecx] {
                push(c, m, value)?;
            }
            c.ecx = field(m, c.edi, 0x70)?;
            push(c, m, c.ecx)?;
            c.ecx = m.u32(TAGS)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.edx = c.esp.wrapping_add(0x64);
            c.eax = shl(c, c.eax, 4);
            push(c, m, c.edx)?;
            c.edx = field(m, c.eax.wrapping_add(c.ecx), 8)?;
            push(c, m, c.edx)?;
            c.eax = c.ebx;
            m.call(c, 0x001d_bc80, 0x0010_fb85)
        }
        0x0010_fb85 => {
            cmp(c, u32::from(half(m, c.esp, 0x4e)?), c.ebp, 16);
            if zero_flag(c) {
                return range_leave(c, m);
            }
            cmp(c, field(m, c.edi, 0x68)?, c.ebp, 32);
            if zero_flag(c) {
                return range_leave(c, m);
            }
            c.eax = field(m, c.esp, 0x4c)?;
            push(c, m, c.eax)?;
            c.esi = c.esp.wrapping_add(0x50);
            m.call(c, 0x001c_b3b0, 0x0010_fba7)
        }
        0x0010_fba7 => {
            c.eax = m.u32(c.eax)?;
            c.ecx = field(m, c.edi, 0x68)?;
            for value in [1, c.ebp, c.ebp, c.ebx, c.eax] {
                push(c, m, value)?;
            }
            c.edx = 0x3f;
            c.eax = c.esp.wrapping_add(0x3c);
            m.call(c, 0x001c_6470, 0x0010_fbc0)
        }
        0x0010_fbc0 => {
            if logic8(c, c.eax) == 0 {
                return range_leave(c, m);
            }
            push(c, m, 0)?;
            c.eax = c.esp.wrapping_add(0x2c);
            m.call(c, 0x001c_6560, 0x0010_fbd3)
        }
        0x0010_fbd3 => {
            cmp(c, field(m, c.esp, 0x28)?, c.ebp, 32);
            let missing = zero_flag(c);
            load_ss(c, m, 0, 0x0045_dbc0, 0)?;
            store_ss(c, m, 0, c.esp, 0x40)?;
            if missing {
                return range_leave(c, m);
            }
            cmp(c, u32::from(half(m, c.esp, 0x2e)?), c.ebp, 16);
            if zero_flag(c) {
                return range_leave(c, m);
            }
            c.ebp = field(m, c.esp, 0x2c)?;
            c.ecx = c.esp.wrapping_add(0x28);
            m.call(c, 0x001c_6440, 0x0010_fc03)
        }
        0x0010_fc14 => {
            c.ecx = field(m, c.esp, 0x5c)?;
            c.edx = field(m, c.esp, 0x54)?;
            c.esi = sx16(half(m, c.esi, 0x14)?);
            c.ebx = sx16(c.eax as u16);
            c.eax = field(m, c.edi, 0x68)?;
            push(c, m, c.ecx)?;
            c.ecx = m.u32(TAGS)?;
            c.eax = logic(c, c.eax & 0xffff);
            push(c, m, c.edx)?;
            c.eax = shl(c, c.eax, 4);
            c.eax = field(m, c.eax.wrapping_add(c.ecx), 8)?;
            push(c, m, c.ebp)?;
            m.call(c, 0x001d_acb0, 0x0010_fc40)
        }
        0x0010_fc40 => range_store(c, m),
        _ => unreachable!("animation range resume {pc:#x}"),
    }
}

/// Writes the range and the tick count, both scaled to ticks.
fn range_store(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    cmp(c, c.ebx, u32::MAX, 32);
    let ranged = !zero_flag(c);
    c.eax = m.u32(GAME_TIME)?;
    load_ss(c, m, 0, TICK_SCALE, 0)?;
    if ranged {
        c.edx = sx16(half(m, c.eax, 2)?);
        ss(c, simd::cvtsi2ss, 1, c.ebx, 0x0010_fc56)?;
        ss(c, simd::mulss, 1, low_ss(c, 0), 0x0010_fc5a)?;
        ss(c, simd::cvtsi2ss, 2, c.edx, 0x0010_fc5e)?;
        ss(c, simd::mulss, 1, low_ss(c, 2), 0x0010_fc62)?;
        let at = [at(0x0010_fc6c, 0xd9, 0x44), at(0x0010_fc70, 0xdb, 0x5c)];
        round_through(c, m, 1, 0x4c, 0x5c, at)?;
        c.ecx = low16(c.ecx, u32::from(half(m, c.esp, 0x5c)?));
        c.edx = field(m, c.esp, 0x50)?;
        m.set_u16(c.edx, c.ecx as u16)?;
    } else {
        c.ecx = field(m, c.esp, 0x50)?;
        m.set_u16(c.ecx, 0xffff)?;
    }
    c.edx = sx16(half(m, c.eax, 2)?);
    ss(c, simd::cvtsi2ss, 1, c.esi, 0x0010_fc8f)?;
    ss(c, simd::mulss, 1, low_ss(c, 0), 0x0010_fc93)?;
    ss(c, simd::cvtsi2ss, 0, c.edx, 0x0010_fc97)?;
    ss(c, simd::mulss, 1, low_ss(c, 0), 0x0010_fc9b)?;
    let last = [at(0x0010_fca5, 0xd9, 0x44), at(0x0010_fca9, 0xdb, 0x5c)];
    round_through(c, m, 1, 0x50, 0x4c, last)?;
    c.eax = low16(c.eax, u32::from(half(m, c.esp, 0x4c)?));
    c.ecx = field(m, c.esp, 0x58)?;
    m.set_u16(c.ecx, c.eax as u16)?;
    m.set_u8(c.esp.wrapping_add(0x13), 1)?;
    range_leave(c, m)
}

/// `0x1145f0`: the length in ticks of speech `eax`, or of the kind at
/// `[esp+4]` when there is no sound, to `ax`.
pub(super) fn speech_duration(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    push(c, m, c.ecx)?;
    cmp(c, c.eax, u32::MAX, 32);
    if !zero_flag(c) {
        return m.call(c, 0x0020_b3c0, 0x0011_45fb);
    }
    cmp(c, u32::from(half(m, c.esp, 8)?), 0xc, 16);
    let (scale, mul, rounding) = if zero_flag(c) {
        c.edx = m.u32(GAME_TIME)?;
        c.eax = sx16(half(m, c.edx, 2)?);
        ss(c, simd::cvtsi2ss, 0, c.eax, 0x0011_4633)?;
        let at = [at(0x0011_4645, 0xd9, 0x44), at(0x0011_4649, 0xdb, 0x1c)];
        (0x0045_dbbc, 0x0011_4637, at)
    } else {
        c.ecx = m.u32(GAME_TIME)?;
        c.edx = sx16(half(m, c.ecx, 2)?);
        ss(c, simd::cvtsi2ss, 0, c.edx, 0x0011_465e)?;
        let at = [at(0x0011_4670, 0xd9, 0x44), at(0x0011_4674, 0xdb, 0x1c)];
        (0x0043_ff08, 0x0011_4662, at)
    };
    ss(c, simd::mulss, 0, m.u32(scale)?, mul)?;
    speech_return(c, m, 0, rounding)
}

/// Rounds the ticks in `xmm r` into `ax` and returns.
fn speech_return(c: &mut CpuAbi, m: &mut Guest, r: usize, rounding: [At; 2]) -> Exit {
    round_through(c, m, r, 8, 0, rounding)?;
    c.eax = low16(c.eax, u32::from(half(m, c.esp, 0)?));
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn speech_duration_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Exit {
    c.eax = m.u32(GAME_TIME)?;
    c.ecx = sx16(half(m, c.eax, 2)?);
    ss(c, simd::cvtsi2ss, 1, c.ecx, 0x0011_4604)?;
    ss(c, simd::mulss, 1, low_ss(c, 0), 0x0011_4608)?;
    let rounding = [at(0x0011_4612, 0xd9, 0x44), at(0x0011_4616, 0xdb, 0x1c)];
    speech_return(c, m, 1, rounding)
}

/// `0x114710`: tells unit `[esp+4]` an impulse sound `[esp+8]` played.
pub(super) fn notify_impulse_sound(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esp = sub(c, c.esp, 0x30);
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = field(m, c.esp, 0x3c)?;
    c.eax = c.ebp;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.eax = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    push(c, m, c.esi)?;
    c.esi = sx16(half(m, c.eax, 0x342)?);
    push(c, m, c.edi)?;
    c.esi = add(c, c.esi, c.eax);
    c.eax = logic(c, 0);
    c.ecx = 0xc;
    c.edi = c.esp.wrapping_add(0x10);
    rep_stosd(c, m)?;
    c.ecx = m.u32(GAME_TIME)?;
    c.edx = sx16(half(m, c.ecx, 2)?);
    c.edi = field(m, c.esp, 0x48)?;
    c.eax = logic(c, u32::MAX);
    ss(c, simd::cvtsi2ss, 0, c.edx, 0x0011_4759)?;
    ss(c, simd::mulss, 0, m.u32(0x0044_ae88)?, 0x0011_475d)?;
    m.set_u16(c.esp.wrapping_add(0x10), 0xe)?;
    m.set_u16(c.esp.wrapping_add(0x12), c.eax as u16)?;
    set_local(c, m, 0x14, c.edi)?;
    let rounding = [at(0x0011_477b, 0xd9, 0x44), at(0x0011_477f, 0xdb, 0x5c)];
    round_through(c, m, 0, 0x44, 0x48, rounding)?;
    c.ecx = low16(c.ecx, u32::from(half(m, c.esp, 0x48)?));
    set_local(c, m, 0x20, c.eax)?;
    m.set_u16(c.esp.wrapping_add(0x24), c.eax as u16)?;
    set_local(c, m, 0x28, c.eax)?;
    c.ebx = c.esp.wrapping_add(0x10);
    c.eax = c.ebp;
    m.set_u16(c.esp.wrapping_add(0x1a), c.ecx as u16)?;
    set_local(c, m, 0x2c, 0)?;
    m.call(c, 0x0011_4680, 0x0011_47ad)
}

fn notify_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x30);
    m.ret(c, 0xc)
}

pub(super) fn notify_impulse_sound_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0011_47ad {
        cmp(c, field(m, c.esi, 0x10)?, c.edi, 32);
        if zero_flag(c) {
            c.edx = field(m, c.esp, 0x4c)?;
            set_field(m, c.esi, 0x54, c.edx)?;
            m.set_u8(c.esi.wrapping_add(0x48), 1)?;
            c.esi = add(c, c.esi, 0x20);
            push(c, m, c.esi)?;
            push(c, m, u32::MAX)?;
            push(c, m, c.ebp)?;
            c.eax = logic(c, u32::MAX);
            return m.call(c, 0x0020_d220, 0x0011_47cc);
        }
    }
    notify_leave(c, m)
}
