//! `units`: tossing an item a unit held.

use super::{Exit, Trap, cpu::*};
use runtime::{CpuAbi, Guest};

const RANDOM_SEED: u32 = 0x004e_7408;
const GAME_OPTIONS: u32 = 0x004e_6948;
/// The global zero vector's pointer.
const ZERO_VECTOR: u32 = 0x0046_87a4;

/// `0xce6b0`: unit `ecx` throws item `[esp+4]` at speed `[esp+8]`, with the
/// message named by `eax`.
pub(super) fn toss(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esp = sub(c, c.esp, 0x98);
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = local(c, m, 0xa4)?;
    push(c, m, c.esi)?;
    c.esi = c.ecx;
    c.ecx = m.u32(OBJECTS)?;
    c.edx = field(m, c.ecx, 0x44)?;
    c.ecx = c.esi;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx *= 3;
    c.ecx = field(m, c.edx.wrapping_add(c.ecx * 4), 8)?;
    set_local(c, m, 0x20, c.ecx)?;
    c.ecx = c.ebp;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx *= 3;
    c.ecx = shl(c, c.ecx, 2);
    cmp(c, c.eax, u32::MAX, 32);
    let unnamed = zero_flag(c);
    push(c, m, c.edi)?;
    c.edi = field(m, c.ecx.wrapping_add(c.edx), 8)?;
    set_local(c, m, 0x28, c.ecx)?;
    set_local(c, m, 0x20, c.edi)?;
    if unnamed || logic(c, c.eax) == 0 {
        push(c, m, 1)?;
        push(c, m, 0x0400_0023)?;
        push(c, m, c.esi)?;
        c.ecx = low8(c.ecx, logic8(c, 0));
        c.ebx = c.esp.wrapping_add(0x44);
        return m.call(c, 0x000b_8d30, 0x000c_e715).map_err(Trap::from);
    }
    message(c, m)
}

fn message(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    push(c, m, c.ebp)?;
    push(c, m, c.eax)?;
    push(c, m, c.esi)?;
    c.eax = logic(c, 0);
    m.call(c, 0x000b_8ee0, 0x000c_e72e).map_err(Trap::from)
}

fn leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x98);
    m.ret(c, 8).map_err(Trap::from)
}

/// Picks a random spin, stops the item and asks for its direction.
fn launch(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edx = m.u32(RANDOM_SEED)?;
    c.eax = m.u32(c.edx)?;
    c.eax = imul(c, c.eax, 0x19_660d);
    c.eax = add(c, c.eax, 0x3c6e_f35f);
    m.set_u32(c.edx, c.eax)?;
    c.eax = shr(c, c.eax, 0x10, 32);
    logic(c, c.eax);
    set_local(c, m, 0x10, c.eax)?;
    fild(c, (0xce759, 0x344), m, c.esp, 0x10)?;
    if (c.eax as i32) < 0 {
        fadd_m(c, (0xce75f, 0x005), m, 0x0045_dbb8, 0)?;
    }
    c.eax = m.u32(ZERO_VECTOR)?;
    fmul_m(c, (0xce76a, 0x00d), m, 0x0045_dc50, 0)?;
    load_ss(c, m, 0, c.esp, 0xb0)?;
    ss(c, 0xce779, simd::mulss, 0, m.u32(0x0045_e474)?)?;
    c.edi = add(c, c.edi, 0x88);
    c.ecx = c.eax;
    let (from, to) = (c.ecx, c.edi);
    copy3(c, m, from, to, [ebx, ebx, ecx])?;
    c.edi = m.u32(c.eax)?;
    c.ecx = local(c, m, 0x20)?;
    c.ecx = add(c, c.ecx, 0x94);
    m.set_u32(c.ecx, c.edi)?;
    c.edi = field(m, c.eax, 4)?;
    set_field(m, c.ecx, 4, c.edi)?;
    c.eax = field(m, c.eax, 8)?;
    fmul_m(c, (0xce7b0, 0x00d), m, 0x0045_e5bc, 0)?;
    push(c, m, c.ecx)?;
    set_field(m, c.ecx, 8, c.eax)?;
    fadd_m(c, (0xce7ba, 0x005), m, 0x0044_ae88, 0)?;
    c.ecx = local(c, m, 0x28)?;
    store_ss(c, m, 0, c.esp, 0)?;
    push(c, m, 0)?;
    fstp(c, (0xce7cb, 0x15c), m, c.esp, 0x18)?;
    c.ecx = add(c, c.ecx, 0x168);
    c.eax = c.esp.wrapping_add(0x1c);
    c.edi = c.edx;
    m.call(c, 0x0014_6320, 0x000c_e7e0).map_err(Trap::from)
}

/// Scales the direction by the spin and speed, then asks for the unit's
/// velocity.
fn velocity(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    load_ss(c, m, 0, c.esp, 0x10)?;
    ss(c, 0xce7e6, simd::mulss, 0, field(m, c.esp, 0xb0)?)?;
    for (r, off) in [(2, 0x14), (3, 0x18), (4, 0x1c)] {
        load_ss(c, m, r, c.esp, off)?;
    }
    push(c, m, 0)?;
    c.ecx = c.esp.wrapping_add(0x30);
    c.eax = c.esi;
    for (r, pc) in [(2, 0xce809), (3, 0xce80d), (4, 0xce811)] {
        ss(c, pc, simd::mulss, r, low_ss(c, 0))?;
    }
    m.call(c, 0x000b_a1d0, 0x000c_e81a).map_err(Trap::from)
}

/// Adds the unit's velocity and caps the throw of a solid item.
fn throw(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = local(c, m, 0x24)?;
    c.edx = low8(c.edx, byte(m, c.ecx, 0xc0)?);
    load_ss(c, m, 0, c.esp, 0x2c)?;
    load_ss(c, m, 1, c.esp, 0x30)?;
    ss(c, 0xce830, simd::addss, 0, low_ss(c, 2))?;
    load_ss(c, m, 2, c.esp, 0x34)?;
    c.edx = low8(c.edx, shr(c, c.edx, 1, 8));
    let weightless = logic8(c, c.edx & 1) != 0;
    ss(c, 0xce83f, simd::addss, 1, low_ss(c, 3))?;
    ss(c, 0xce843, simd::addss, 2, low_ss(c, 4))?;
    for (r, off) in [(0, 0x14), (1, 0x18), (2, 0x1c)] {
        store_ss(c, m, r, c.esp, off)?;
    }
    if !weightless {
        movaps(c, 3, 2);
        ss(c, 0xce85e, simd::mulss, 3, low_ss(c, 2))?;
        ss(c, 0xce862, simd::mulss, 1, low_ss(c, 1))?;
        movaps(c, 2, 0);
        ss(c, 0xce869, simd::addss, 1, low_ss(c, 3))?;
        ss(c, 0xce86d, simd::mulss, 2, low_ss(c, 0))?;
        ss(c, 0xce871, simd::addss, 1, low_ss(c, 2))?;
        compare(c, 0xce875, simd::comiss, 1, m.u32(0x0044_541c)?)?;
        store_ss(c, m, 1, c.esp, 0x10)?;
        if above(c) {
            fld(c, (0xce884, 0x144), m, c.esp, 0x10)?;
            fsqrt(c, (0xce888, 0x1fa))?;
            fdivr_m(c, (0xce88a, 0x03d), m, 0x0045_dc10, 0)?;
            for (off, pc) in [(0x14, 0xce890), (0x18, 0xce89a)] {
                fld(c, (pc, 0x144), m, c.esp, off)?;
                fmul_st(c, (pc + 4, 0x0c9), 1)?;
                fstp(c, (pc + 6, 0x15c), m, c.esp, off)?;
            }
            fmul_m(c, (0xce8a4, 0x04c), m, c.esp, 0x1c)?;
            fstp(c, (0xce8a8, 0x15c), m, c.esp, 0x1c)?;
        }
    }
    c.eax = local(c, m, 0x20)?;
    push(c, m, 0)?;
    set_field(m, c.eax, 0x14c, c.esi)?;
    push(c, m, c.ebp)?;
    c.eax = c.esp.wrapping_add(0x1c);
    m.call(c, 0x0010_cf80, 0x000c_e8c2).map_err(Trap::from)
}

/// An item that did not land is deleted where that is allowed.
fn discard(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if logic8(c, c.eax) != 0 {
        return leave(c, m);
    }
    c.ecx = m.u32(GAME_OPTIONS)?;
    cmp(c, byte(m, c.ecx, 0xc)?, 4, 8);
    if zero_flag(c) {
        c.edx = m.u32(OBJECTS)?;
        c.eax = field(m, c.edx, 0x44)?;
        c.edx = local(c, m, 0x28)?;
        c.eax = field(m, c.eax.wrapping_add(c.edx), 8)?;
        cmp(c, field(m, c.eax, 0xd4)?, u32::MAX, 32);
        c.eax = low8(c.eax, u32::from(!zero_flag(c)));
        if logic8(c, c.eax) != 0 {
            return leave(c, m);
        }
    }
    cmp(c, field(m, c.ecx, 8)?, 1, 32);
    if !zero_flag(c) {
        return leave(c, m);
    }
    push(c, m, c.ebp)?;
    m.call(c, 0x000b_8540, 0x000c_e912).map_err(Trap::from)
}

pub(super) fn toss_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x000c_e715 => {
            // `neg ax; sbb eax,eax`: all ones when the marker was found.
            c.eax = if c.eax & 0xffff == 0 { 0 } else { u32::MAX };
            c.eax = logic(c, c.eax & 0xf9ff_f88b);
            c.eax = add(c, c.eax, 0x0a00_0798);
            message(c, m)
        }
        0x000c_e72e => {
            c.ebx = c.ebp;
            m.call(c, 0x000b_9a90, 0x000c_e735).map_err(Trap::from)
        }
        0x000c_e735 => {
            push(c, m, c.ebp)?;
            m.call(c, 0x0010_b360, 0x000c_e73b).map_err(Trap::from)
        }
        0x000c_e73b => launch(c, m),
        0x000c_e7e0 => velocity(c, m),
        0x000c_e81a => throw(c, m),
        0x000c_e8c2 => {
            push(c, m, c.esi)?;
            c.ecx = c.esp.wrapping_add(0x30);
            c.eax = c.esi;
            m.call(c, 0x000b_9ef0, 0x000c_e8ce).map_err(Trap::from)
        }
        0x000c_e8ce => {
            c.ecx = c.eax;
            c.edi = c.ebp;
            m.call(c, 0x000b_c1d0, 0x000c_e8d7).map_err(Trap::from)
        }
        0x000c_e8d7 => discard(c, m),
        0x000c_e912 => leave(c, m),
        _ => unreachable!("item toss resume {pc:#x}"),
    }
}
