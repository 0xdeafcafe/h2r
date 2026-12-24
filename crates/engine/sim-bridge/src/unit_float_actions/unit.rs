//! `units` and `bipeds`: active camouflage, running blindly, stun and
//! forcing a biped airborne.

use super::{Exit, cpu::*};
use runtime::{CpuAbi, Guest};

const GAME_OPTIONS: u32 = 0x004e_6948;
const RANDOM_SEED: u32 = 0x004e_7408;
const ONE: u32 = 0x0045_dbc0;

/// `0xc5340`: the active camouflage duration in ticks, to `ax`.
pub(super) fn camouflage_duration(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(GAME_OPTIONS)?;
    c.ecx = field(m, c.eax, 8)?;
    load_ss(c, m, 0, ONE, 0)?;
    c.esp = sub(c, c.esp, 8);
    cmp(c, c.ecx, 1, 32);
    c.eax = if zero_flag(c) {
        sx16(half(m, c.eax, 0x132)?)
    } else {
        1
    };
    c.eax = sx16(c.eax as u16);
    c.eax = sub(c, c.eax, 2);
    if zero_flag(c) {
        load_ss(c, m, 0, 0x0045_dc2c, 0)?;
    } else {
        c.eax = dec(c, c.eax);
        if zero_flag(c) {
            load_ss(c, m, 0, 0x0045_dbbc, 0)?;
        }
    }
    c.eax = m.u32(GAME_TIME)?;
    c.ecx = sx16(half(m, c.eax, 2)?);
    ss(c, simd::mulss, 0, m.u32(0x0045_dc18)?, 0x000c_538c)?;
    ss(c, simd::cvtsi2ss, 1, c.ecx, 0x000c_5394)?;
    ss(c, simd::mulss, 1, low_ss(c, 0), 0x000c_5398)?;
    round_through(
        c,
        m,
        1,
        0,
        4,
        [at(0x000c_53a1, 0xd9, 0x04), at(0x000c_53a4, 0xdb, 0x5c)],
    )?;
    c.eax = low16(c.eax, u32::from(half(m, c.esp, 4)?));
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

/// `0xc53c0`: the fraction of unit `eax`'s camouflage that is left, in
/// `xmm0`.
pub(super) fn camouflage_meter(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.ecx = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    c.eax = byte(m, c.ecx, 0x2bc)? as u8 as i8 as u32;
    c.esp = sub(c, c.esp, 8);
    c.eax = dec(c, c.eax);
    if zero_flag(c) {
        c.ecx = sx16(half(m, c.ecx, 0x2be)?);
        ss(c, simd::cvtsi2ss, 2, c.ecx, 0x000c_542d)?;
        return m.call(c, 0x000c_5340, 0x000c_5436);
    }
    c.eax = dec(c, c.eax);
    if !zero_flag(c) {
        c.xmm[0] = [0; 16];
        c.esp = add(c, c.esp, 8);
        return m.ret(c, 0);
    }
    c.eax = m.u32(GAME_TIME)?;
    c.edx = sx16(half(m, c.eax, 2)?);
    ss(c, simd::cvtsi2ss, 0, c.edx, 0x000c_53f5)?;
    ss(c, simd::mulss, 0, m.u32(0x0045_dc00)?, 0x000c_53f9)?;
    round_through(
        c,
        m,
        0,
        0,
        4,
        [at(0x000c_5406, 0xd9, 0x04), at(0x000c_5409, 0xdb, 0x5c)],
    )?;
    c.eax = sx16(half(m, c.ecx, 0x2be)?);
    ss(c, simd::cvtsi2ss, 1, field(m, c.esp, 4)?, 0x000c_5414)?;
    ss(c, simd::cvtsi2ss, 0, c.eax, 0x000c_541a)?;
    ss(c, simd::divss, 0, low_ss(c, 1), 0x000c_541e)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

pub(super) fn camouflage_meter_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Exit {
    c.edx = sx16(c.eax as u16);
    ss(c, simd::cvtsi2ss, 0, c.edx, 0x000c_5439)?;
    ss(c, simd::divss, 2, low_ss(c, 0), 0x000c_543d)?;
    load_ss(c, m, 0, ONE, 0)?;
    ss(c, simd::subss, 0, low_ss(c, 2), 0x000c_5449)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

/// `0xcfec0`: unit `eax` starts running blindly, facing away from what hit
/// it or a little off its own heading.
pub(super) fn start_running_blindly(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.esp = sub(c, c.esp, 0x10);
    c.eax *= 3;
    push(c, m, c.esi)?;
    c.esi = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    c.eax = field(m, c.esi, 0x134)?;
    c.eax = shr(c, c.eax, 0x15, 32);
    if logic8(c, c.eax & 1) != 0 {
        return blind_leave(c, m);
    }
    let flags = field(m, c.esi, 0x134)?;
    let flags = logic(c, flags | 0x20_0000);
    set_field(m, c.esi, 0x134, flags)?;
    c.eax = field(m, c.esi, 0x12c)?;
    cmp(c, c.eax, u32::MAX, 32);
    if zero_flag(c) {
        return own_heading(c, m);
    }
    c.ecx = c.esp.wrapping_add(8);
    m.call(c, 0x001e_3370, 0x000c_ff08)
}

pub(super) fn start_running_blindly_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Exit {
    if logic8(c, c.eax) == 0 {
        return own_heading(c, m);
    }
    c.xmm[0] = [0; 16];
    store_ss(c, m, 0, c.esi, 0x2d8)?;
    load_ss(c, m, 0, 0x0045_e254, 0)?;
    turn(c, m)
}

fn own_heading(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    fld(c, m, c.esi, 0x74, at(0x000c_ff21, 0xd9, 0x46))?;
    fld(c, m, c.esi, 0x70, at(0x000c_ff24, 0xd9, 0x46))?;
    fpatan(c, at(0x000c_ff27, 0xd9, 0xf3))?;
    fstp(c, m, c.esp, 8, at(0x000c_ff29, 0xd9, 0x5c))?;
    fld(c, m, 0x0045_dddc, 0, at(0x000c_ff2d, 0xd9, 0x05))?;
    load_ss(c, m, 0, c.esp, 8)?;
    fld(c, m, c.esp, 8, at(0x000c_ff39, 0xd9, 0x44))?;
    fcomip(c, at(0x000c_ff3d, 0xdf, 0xf1))?;
    fdrop(c, at(0x000c_ff3f, 0xdd, 0xd8))?;
    if above(c) {
        ss(c, simd::subss, 0, m.u32(0x0043_f17c)?, 0x000c_ff43)?;
    }
    store_ss(c, m, 0, c.esi, 0x2d8)?;
    load_ss(c, m, 0, 0x0045_e250, 0)?;
    turn(c, m)
}

/// The game's random step.
fn random(c: &mut CpuAbi, m: &Guest, seed: u32) -> Result<(), runtime::GuestFault> {
    c.eax = m.u32(seed)?;
    c.eax = imul(c, c.eax, 0x19_660d);
    c.eax = add(c, c.eax, 0x3c6e_f35f);
    Ok(())
}

/// Adds a random turn within `xmm0` either way to the heading at `+2d8`.
fn turn(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = m.u32(RANDOM_SEED)?;
    random(c, m, c.ecx)?;
    store_ss(c, m, 0, c.esp, 4)?;
    m.set_u32(c.ecx, c.eax)?;
    c.eax = shr(c, c.eax, 0x10, 32);
    logic(c, c.eax);
    fld(c, m, c.esp, 4, at(0x000c_ff7b, 0xd9, 0x44))?;
    fchs(c, at(0x000c_ff7f, 0xd9, 0xe0))?;
    set_local(c, m, 8, c.eax)?;
    fild(c, m, c.esp, 8, at(0x000c_ff85, 0xdb, 0x44))?;
    if !not_negative(c) {
        fadd_m(c, m, 0x0045_dbb8, 0, at(0x000c_ff8b, 0xd8, 0x05))?;
    }
    fmul_m(c, m, 0x0045_dc50, 0, at(0x000c_ff91, 0xd8, 0x0d))?;
    fld(c, m, c.esp, 4, at(0x000c_ff97, 0xd9, 0x44))?;
    fsub_st(c, 2, at(0x000c_ff9b, 0xd8, 0xe2))?;
    fmulp(c, at(0x000c_ff9d, 0xde, 0xc9))?;
    fadd_st(c, 1, at(0x000c_ff9f, 0xd8, 0xc1))?;
    fadd_m(c, m, c.esi, 0x2d8, at(0x000c_ffa1, 0xd8, 0x86))?;
    fstp(c, m, c.esi, 0x2d8, at(0x000c_ffa7, 0xd9, 0x9e))?;
    fdrop(c, at(0x000c_ffad, 0xdd, 0xd8))?;
    blind_leave(c, m)
}

fn blind_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x10);
    m.ret(c, 0)
}

/// `0xe3f00`: stuns biped `ebx` for its definition's time.
pub(super) fn stun(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esp = sub(c, c.esp, 8);
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.ecx = m.u32(TAGS)?;
    c.eax = c.ebx;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    push(c, m, c.esi)?;
    c.esi = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    c.eax = m.u32(c.esi)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = shl(c, c.eax, 4);
    push(c, m, c.edi)?;
    c.edi = field(m, c.eax.wrapping_add(c.ecx), 8)?;
    stun_ticks(c, m, 8, 0xc)?;
    cmp(c, field(m, c.esp, 0xc)?, 0xff, 32);
    if less_or_equal(c) {
        stun_ticks(c, m, 0xc, 8)?;
        c.eax = field(m, c.esp, 8)?;
    } else {
        c.eax = 0xff;
    }
    push(c, m, 0)?;
    push(c, m, 0xd)?;
    m.set_u8(c.esi.wrapping_add(0x39d), c.eax as u8)?;
    push(c, m, c.ebx)?;
    c.eax = logic(c, u32::MAX);
    c.edx = 0x14;
    m.call(c, 0x0011_4b60, 0x000e_3f9e)
}

/// The definition's stun time in ticks, rounded through `[esp+from]` to
/// `[esp+to]`. The first pass leaves the game time in `eax`.
fn stun_ticks(
    c: &mut CpuAbi,
    m: &mut Guest,
    from: u32,
    to: u32,
) -> Result<(), runtime::GuestFault> {
    let mul = if from == 8 { 0x000e_3f3d } else { 0x000e_3f6c };
    let at = if from == 8 {
        [at(0x000e_3f4b, 0xd9, 0x44), at(0x000e_3f4f, 0xdb, 0x5c)]
    } else {
        [at(0x000e_3f7a, 0xd9, 0x44), at(0x000e_3f7e, 0xdb, 0x5c)]
    };
    if from == 8 {
        c.eax = m.u32(GAME_TIME)?;
        c.edx = sx16(half(m, c.eax, 2)?);
        ss(c, simd::cvtsi2ss, 0, c.edx, 0x000e_3f39)?;
    } else {
        c.eax = sx16(half(m, c.eax, 2)?);
        ss(c, simd::cvtsi2ss, 0, c.eax, 0x000e_3f68)?;
    }
    ss(c, simd::mulss, 0, field(m, c.edi, 0x214)?, mul)?;
    round_through(c, m, 0, from, to, at)
}

fn stun_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

pub(super) fn stun_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x000e_3f9e => {
            c.eax = low8(c.eax, byte(m, c.esi, 0x39d)?);
            cmp(c, c.eax, 1, 8);
            if !above(c) {
                return stun_leave(c, m);
            }
            c.ecx = field(m, c.edi, 0x1f0)?;
            c.ecx = shr(c, c.ecx, 0xa, 32);
            if logic8(c, c.ecx & 1) == 0 {
                return stun_leave(c, m);
            }
            c.ecx = low8(c.ecx, byte(m, c.esi, 0x3dc)?);
            cmp(c, c.ecx, 3, 8);
            c.edi = c.esi.wrapping_add(0x3dc);
            if zero_flag(c) {
                return stun_leave(c, m);
            }
            c.eax = low8(c.eax, shr(c, c.eax, 1, 8));
            logic8(c, c.eax);
            // `test` clears the carry, so `jbe` is `je`.
            if !zero_flag(c) {
                c.edx = m.u32(RANDOM_SEED)?;
                c.ecx = low16(c.ecx, c.eax & 0xff);
                random(c, m, c.edx)?;
                m.set_u32(c.edx, c.eax)?;
                c.edx = sx16(c.ecx as u16);
                c.ecx = low8(c.ecx, byte(m, c.esi, 0x39d)?);
                c.eax = shr(c, c.eax, 0x10, 32);
                c.eax = imul(c, c.eax, c.edx);
                c.eax = shr(c, c.eax, 0x10, 32);
                c.ecx = low8(c.ecx, add8(c, c.ecx, c.eax));
                m.set_u8(c.esi.wrapping_add(0x39d), c.ecx as u8)?;
            }
            push(c, m, c.ebx)?;
            c.edx = low8(c.edx, logic8(c, 0));
            m.call(c, 0x000b_9b90, 0x000e_4008)
        }
        0x000e_4008 => {
            push(c, m, 3)?;
            m.call(c, 0x001e_54d0, 0x000e_400f)
        }
        0x000e_400f => stun_leave(c, m),
        _ => unreachable!("biped stun resume {pc:#x}"),
    }
}

/// `0xe57e0`: marks biped `ecx` airborne for a time.
pub(super) fn force_airborne(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esp = sub(c, c.esp, 8);
    c.edx = m.u32(OBJECTS)?;
    c.edx = field(m, c.edx, 0x44)?;
    c.eax = c.ecx;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.eax = field(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    c.edx = m.u32(GAME_TIME)?;
    let flags = byte(m, c.eax, 0x348)?;
    let flags = logic8(c, flags | 1);
    m.set_u8(c.eax.wrapping_add(0x348), flags as u8)?;
    c.edx = sx16(half(m, c.edx, 2)?);
    ss(c, simd::cvtsi2ss, 0, c.edx, 0x000e_580b)?;
    ss(c, simd::mulss, 0, m.u32(0x0045_df20)?, 0x000e_580f)?;
    round_through(
        c,
        m,
        0,
        0,
        4,
        [at(0x000e_581c, 0xd9, 0x04), at(0x000e_581f, 0xdb, 0x5c)],
    )?;
    c.edx = low8(c.edx, byte(m, c.esp, 4)?);
    m.set_u8(c.eax.wrapping_add(0x399), c.edx as u8)?;
    push(c, m, c.ecx)?;
    c.edx = low8(c.edx, logic8(c, 0));
    m.call(c, 0x000b_9b90, 0x000e_5835)
}

pub(super) fn force_airborne_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Exit {
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}
