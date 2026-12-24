//! The azimuth image of a positioned sound: the angles a listener hears it
//! across, its height and its strength.

use super::x87::{self, arith_op, unary_op};
use super::{Stop, above, load, sse, store};
use crate::sim_sound::callback_abi::cpu::{add, bits, logic8, pop, push, sub, sub_flags};
use runtime::{CpuAbi, Guest, TransferAbi};

pub(super) const AZIMUTH: u32 = 0x0018_ab70;

const ONE: u32 = 0x0045_dbc0;
const TAU: u32 = 0x0043_f17c;

/// `0x18ab70(eax = structure, ecx = cluster row, esi = listener, bl = facing,
/// point, maximum distance, image)`.
pub(super) fn run(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, Stop> {
    match pc {
        AZIMUTH => {
            c.edx = m.u32(c.esp.wrapping_add(4))?;
            c.esp = sub(c, c.esp, 0x14);
            sub_flags(c, c.ecx, u32::MAX, 32);
            push(c, m, c.ebp)?;
            c.ebp = m.u32(c.esp.wrapping_add(0x24))?;
            push(c, m, c.edi)?;
            if c.ecx == u32::MAX {
                return nowhere(c, m);
            }
            c.edi = m.u32(c.eax.wrapping_add(0x60))?;
            load(c, m, 0, c.edx)?;
            load(c, m, 7, c.edx.wrapping_add(4))?;
            c.ecx = c.ecx.wrapping_mul(9);
            let row = c.edi.wrapping_add(c.ecx.wrapping_mul(4));
            sse(c, 0x0018_ab95, simd::subss, 0, m.u32(row.wrapping_add(8))?)?;
            sse(c, 0x0018_ab9b, simd::subss, 7, m.u32(row.wrapping_add(0xc))?)?;
            c.edi = row;
            store(c, m, 0, c.esp.wrapping_add(0x10))?;
            load(c, m, 0, c.edx.wrapping_add(8))?;
            sse(c, 0x0018_abaf, simd::subss, 0, m.u32(c.edi.wrapping_add(0x10))?)?;
            c.ecx = c.edi;
            store(c, m, 0, c.esp.wrapping_add(0x18))?;
            return Ok(m.call(c, 0x0014_b240, 0x0018_abc1)?);
        }
        // XMM0 is the distance. Turn the offset into listener axes.
        0x0018_abc1 => return offset(c, m),
        0x0018_ad0b => return image(c, m),
        _ => unreachable!("no block at {pc:#x}"),
    }
}

/// From the distance's return up to the arc cosine of the spread.
fn offset(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    let [distance, x, y, z, clamped, maximum, spread] =
        [8, 0x10, 0x14, 0x18, 0x20, 0x24, 0x28].map(|at| c.esp.wrapping_add(at));
    load(c, m, 4, z)?;
    load(c, m, 5, x)?;
    let listener = c.esi;
    for (register, offset) in [(1, 0x14), (2, 0x10), (3, 0x20), (6, 0x24)] {
        load(c, m, register, listener.wrapping_add(offset))?;
    }
    sse(c, 0x0018_abe1, simd::mulss, 2, bits(c, 7))?;
    sse(c, 0x0018_abe5, simd::mulss, 1, bits(c, 4))?;
    sse(c, 0x0018_abe9, simd::addss, 1, bits(c, 2))?;
    load(c, m, 2, listener.wrapping_add(0xc))?;
    sse(c, 0x0018_abf2, simd::mulss, 2, bits(c, 5))?;
    sse(c, 0x0018_abf6, simd::addss, 1, bits(c, 2))?;
    load(c, m, 2, listener.wrapping_add(0x18))?;
    sse(c, 0x0018_abff, simd::mulss, 3, bits(c, 4))?;
    sse(c, 0x0018_ac03, simd::mulss, 2, bits(c, 5))?;
    sse(c, 0x0018_ac07, simd::addss, 2, bits(c, 3))?;
    load(c, m, 3, listener.wrapping_add(0x1c))?;
    sse(c, 0x0018_ac10, simd::mulss, 3, bits(c, 7))?;
    sse(c, 0x0018_ac14, simd::addss, 2, bits(c, 3))?;
    load(c, m, 3, listener.wrapping_add(0x28))?;
    sse(c, 0x0018_ac1d, simd::mulss, 6, bits(c, 5))?;
    load(c, m, 5, listener.wrapping_add(0x2c))?;
    sse(c, 0x0018_ac26, simd::mulss, 3, bits(c, 7))?;
    sse(c, 0x0018_ac2a, simd::mulss, 5, bits(c, 4))?;
    sse(c, 0x0018_ac2e, simd::addss, 3, bits(c, 6))?;
    sse(c, 0x0018_ac32, simd::addss, 3, bits(c, 5))?;
    load(c, m, 5, maximum)?;
    let within = above(c, 0x0018_ac3c, bits(c, 5), bits(c, 0))?;
    for (register, at) in [(0, distance), (1, x), (2, y), (3, z)] {
        store(c, m, register, at)?;
    }
    if !within {
        return nowhere(c, m);
    }
    if logic8(c, c.ebx as u8) != 0 {
        c.xmm[1] = [0; 16];
        sse(c, 0x0018_ac64, simd::subss, 1, bits(c, 0))?;
        c.xmm[0] = c.xmm[1];
        store(c, m, 0, distance)?;
    } else {
        c.xmm[4] = [0; 16];
        c.xmm[6] = c.xmm[4];
        sse(c, 0x0018_ac79, simd::subss, 6, bits(c, 1))?;
        c.xmm[1] = c.xmm[4];
        sse(c, 0x0018_ac80, simd::subss, 1, bits(c, 2))?;
        sse(c, 0x0018_ac84, simd::subss, 4, bits(c, 3))?;
        for (register, at) in [(6, x), (1, y), (4, z)] {
            store(c, m, register, at)?;
        }
    }
    // The spread is the distance over the maximum, held to [-1, 1].
    load(c, m, 1, 0x0045_dc70)?;
    if !above(c, 0x0018_aca2, bits(c, 5), bits(c, 1))? {
        c.xmm[5] = c.xmm[1];
    }
    load(c, m, 1, 0x0045_dbcc)?;
    sse(c, 0x0018_acb2, simd::divss, 0, bits(c, 5))?;
    let below = above(c, 0x0018_acb6, bits(c, 1), bits(c, 0))?;
    store(c, m, 0, spread)?;
    let mut held = true;
    if below {
        c.xmm[0] = c.xmm[1];
        store(c, m, 0, spread)?;
    } else {
        load(c, m, 2, ONE)?;
        if above(c, 0x0018_acd4, bits(c, 0), bits(c, 2))? {
            c.xmm[0] = c.xmm[2];
            store(c, m, 0, spread)?;
        } else if above(c, 0x0018_ace4, bits(c, 1), bits(c, 0))? {
            store(c, m, 1, clamped)?;
            held = false;
        } else {
            let over = above(c, 0x0018_acf1, bits(c, 0), bits(c, 2))?;
            store(c, m, 2, clamped)?;
            held = !over;
        }
    }
    if held {
        store(c, m, 0, clamped)?;
    }
    x87::fld(c, m, (0x0018_ad02, 0x144), clamped)?;
    Ok(m.call(c, 0x0032_2bd8, 0x0018_ad0b)?)
}

/// ST0 is the spread's arc cosine: write the image.
fn image(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    let [distance, elevation, x, y, clamped, angle, spread] =
        [8, 0xc, 0x10, 0x14, 0x20, 0x24, 0x28].map(|at| c.esp.wrapping_add(at));
    let facing = c.ebx as u8;
    logic8(c, facing);
    x87::fst(c, m, (0x0018_ad0d, 0x15c), angle, true)?;
    x87::fld(c, m, (0x0018_ad11, 0x147), c.edi.wrapping_add(0x14))?;
    x87::fld(c, m, (0x0018_ad14, 0x144), distance)?;
    x87::unary(c, (0x0018_ad18, 0x1f3), unary_op::PATAN)?;
    x87::fst(c, m, (0x0018_ad1a, 0x15c), distance, true)?;
    x87::fld(c, m, (0x0018_ad1e, 0x144), y)?;
    x87::fld(c, m, (0x0018_ad22, 0x144), x)?;
    x87::unary(c, (0x0018_ad26, 0x1f3), unary_op::PATAN)?;
    x87::fst(c, m, (0x0018_ad28, 0x15c), elevation, true)?;
    if facing != 0 {
        load(c, m, 1, angle)?;
    } else {
        x87::fld(c, m, (0x0018_ad36, 0x144), spread)?;
        x87::unary(c, (0x0018_ad3a, 0x1e1), unary_op::ABS)?;
        x87::arith(c, m, (0x0018_ad3c, 0x02d), arith_op::SUBR, ONE)?;
        x87::fst(c, m, (0x0018_ad42, 0x154), clamped, false)?;
        x87::fld(c, m, (0x0018_ad46, 0x105), 0x0045_dbd8)?;
        x87::fcomip(c, (0x0018_ad4c, 0x7f1))?;
        x87::fstp_st(c, (0x0018_ad4e, 0x5d8), 0)?;
        if c.eflags & 0x41 == 0 {
            c.xmm[0] = [0; 16];
        } else {
            load(c, m, 0, clamped)?;
            load(c, m, 1, ONE)?;
            if above(c, 0x0018_ad65, bits(c, 0), bits(c, 1))? {
                c.xmm[0] = c.xmm[1];
            }
        }
        load(c, m, 1, distance)?;
        load(c, m, 2, angle)?;
        if !above(c, 0x0018_ad79, bits(c, 1), bits(c, 2))? {
            c.xmm[1] = c.xmm[2];
        }
        sse(c, 0x0018_ad81, simd::mulss, 1, bits(c, 0))?;
    }
    // The two ends of the arc, wrapped into range together.
    load(c, m, 2, elevation)?;
    c.xmm[0] = c.xmm[2];
    sse(c, 0x0018_ad8e, simd::subss, 0, bits(c, 1))?;
    sse(c, 0x0018_ad92, simd::addss, 1, bits(c, 2))?;
    load(c, m, 2, 0x0045_e048)?;
    let low = above(c, 0x0018_ad9e, bits(c, 2), bits(c, 0))?;
    load(c, m, 2, TAU)?;
    let image = c.ebp;
    store(c, m, 0, image)?;
    store(c, m, 1, image.wrapping_add(4))?;
    let wrap = if low {
        sse(c, 0x0018_adb5, simd::addss, 0, bits(c, 2))?;
        sse(c, 0x0018_adb9, simd::addss, 1, bits(c, 2))?;
        true
    } else if above(c, 0x0018_adbf, bits(c, 1), bits(c, 2))? {
        sse(c, 0x0018_adc4, simd::subss, 0, bits(c, 2))?;
        sse(c, 0x0018_adc8, simd::subss, 1, bits(c, 2))?;
        true
    } else {
        false
    };
    if wrap {
        store(c, m, 0, image)?;
        store(c, m, 1, image.wrapping_add(4))?;
    }
    logic8(c, facing);
    x87::fld(c, m, (0x0018_add8, 0x144), spread)?;
    x87::unary(c, (0x0018_addc, 0x1e1), unary_op::ABS)?;
    if facing != 0 {
        x87::arith(c, m, (0x0018_ade0, 0x005), arith_op::ADD, ONE)?;
    } else {
        x87::arith(c, m, (0x0018_ade8, 0x02d), arith_op::SUBR, ONE)?;
    }
    x87::arith(c, m, (0x0018_adee, 0x00d), arith_op::MUL, 0x0045_dbbc)?;
    c.edi = pop(c, m)?;
    let [height, strength] = [8, 0xc].map(|at| image.wrapping_add(at));
    x87::fst(c, m, (0x0018_adf5, 0x15d), strength, true)?;
    x87::fld(c, m, (0x0018_adf8, 0x144), c.esp.wrapping_add(0x14))?;
    x87::unary(c, (0x0018_adfc, 0x1e1), unary_op::ABS)?;
    x87::fld_st(c, (0x0018_adfe, 0x1c0), 0)?;
    x87::arith(c, m, (0x0018_ae00, 0x04d), arith_op::MUL, strength)?;
    x87::fst(c, m, (0x0018_ae03, 0x15d), strength, true)?;
    x87::fld(c, m, (0x0018_ae06, 0x105), ONE)?;
    x87::arith_st(c, (0x0018_ae0c, 0x0e1), arith_op::SUB, 0, 1)?;
    x87::fst(c, m, (0x0018_ae0e, 0x15d), height, true)?;
    c.ebp = pop(c, m)?;
    x87::fstp_st(c, (0x0018_ae12, 0x5d8), 0)?;
    c.esp = add(c, c.esp, 0x14);
    Ok(m.ret(c, 0xc)?)
}

/// The image of a sound out of reach or in no cluster.
fn nowhere(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, Stop> {
    let facing = logic8(c, c.ebx as u8);
    load(c, m, 0, TAU)?;
    c.xmm[1] = [0; 16];
    let image = c.ebp;
    store(c, m, 0, image.wrapping_add(4))?;
    load(c, m, 0, ONE)?;
    store(c, m, 1, image)?;
    if facing == 0 {
        c.xmm[0] = c.xmm[1];
    }
    c.edi = pop(c, m)?;
    store(c, m, 0, image.wrapping_add(8))?;
    store(c, m, 1, image.wrapping_add(0xc))?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x14);
    Ok(m.ret(c, 0xc)?)
}
