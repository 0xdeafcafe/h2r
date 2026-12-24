//! Rotations: quaternions, Euler angles and the rotation between two vectors.

use runtime::{GuestFault, TransferAbi};

use super::fpu::*;
use super::sse::*;

type Exit = Result<TransferAbi, GuestFault>;

const NORMALIZE: u32 = 0x0003_0bf0;
const HALF: u32 = 0x0045_dbbc;
const MINUS_ONE: u32 = 0x0045_dbcc;

/// `0x11d790(eax = quaternion, esi = out axis, edi = out angle)`.
pub(super) fn to_angle_and_axis(o: &mut Op<'_>) -> Exit {
    let (q, axis) = (o.c.eax, o.c.esi);
    o.sub_from(esp, 8);
    o.c.ecx = q;
    o.push(o.c.ebx)?;
    o.c.ebx = o.word(q, 0)?;
    o.c.edx = axis;
    o.set(axis, 0, o.c.ebx)?;
    o.copy(ebx, (q, 4), (axis, 4))?;
    o.copy(ecx, (q, 8), (axis, 8))?;
    o.c.edx = o.word(q, 0xc)?;
    o.c.eax = axis;
    o.set(o.c.esp, 8, o.c.edx)?;
    o.call(NORMALIZE, 0x0011_d7b6)
}

pub(super) fn to_angle_and_axis_after(o: &mut Op<'_>) -> Exit {
    let (axis, angle) = (o.c.esi, o.c.edi);
    o.store(o.c.esp, 4, 0)?;
    o.fld(0x0011_d7bc, o.c.esp, 4)?;
    o.c.ebx = o.pop()?;
    o.fld(0x0011_d7c1, o.c.esp, 4)?;
    o.funary(0x0011_d7c5, unary_op::PATAN)?;
    o.fop_st(0x0011_d7c7, arith_op::ADD, 0, 0, false)?;
    o.fst(0x0011_d7c9, angle, 0)?;
    o.fld(0x0011_d7cb, 0x0054_76c4, 0)?;
    o.fxch(0x0011_d7d1, 1)?;
    o.fcomip(0x0011_d7d3)?;
    o.fstp_st(0x0011_d7d5, 0)?;
    // Over half a turn: the other way about the opposite axis.
    if o.ja() {
        o.zero(0);
        o.mov(1, 0);
        o.subm(1, axis, 0)?;
        o.store(axis, 0, 1)?;
        o.mov(1, 0);
        o.subm(0, axis, 8)?;
        o.subm(1, axis, 4)?;
        o.store(axis, 8, 0)?;
        o.load(0, 0x0054_76c8, 0)?;
        o.store(axis, 4, 1)?;
        o.subm(0, angle, 0)?;
        o.store(angle, 0, 0)?;
    }
    o.add_to(esp, 8);
    o.ret(0)
}

/// `0x11da10(esi = from, edi = to, ebx = out, t)`: spherical interpolation.
pub(super) fn slerp(o: &mut Op<'_>) -> Exit {
    let (a, b) = (o.c.esi, o.c.edi);
    o.sub_from(esp, 0xc);
    let sp = o.c.esp;
    o.load(1, ONE, 0)?;
    o.load(2, a, 4)?;
    o.mulm(2, b, 4)?;
    o.mov(0, 1);
    o.subm(0, sp, 0x10)?;
    o.store(sp, 4, 0)?;
    o.load(0, a, 8)?;
    o.mulm(0, b, 8)?;
    o.add(0, 2)?;
    o.load(2, b, 0)?;
    o.mulm(2, a, 0)?;
    o.add(0, 2)?;
    o.load(2, a, 0xc)?;
    o.mulm(2, b, 0xc)?;
    o.add(0, 2)?;
    o.comiss(0, o.lane(1))?;
    o.store(sp, 0, 0)?;
    let mut clamped = o.c.eflags & 0x41 == 0;
    if !clamped {
        o.load(1, MINUS_ONE, 0)?;
        clamped = o.above(1, o.lane(0))?;
    }
    if clamped {
        o.store(sp, 0, 1)?;
    }
    o.fld(0x0011_da78, sp, 0)?;
    o.call(0x0032_2bd8, 0x0011_da80)
}

/// The linear weights, for quaternions too close for their sines: `t` is
/// rounded to an end when it lies outside `0..1`.
fn end_weights(o: &mut Op<'_>) -> Result<(), GuestFault> {
    let sp = o.c.esp;
    o.fstp_st(0x0011_dad5, 0)?;
    o.fld(0x0011_dad7, sp, 0x10)?;
    o.fistp(0x0011_dadb, sp, 8)?;
    o.ss(simd::cvtsi2ss, 1, o.word(sp, 8)?)?;
    o.zero(0);
    if o.above(0, o.lane(1))? {
        o.load(1, ONE, 0)?;
        return o.sub(1, 0);
    }
    o.fld(0x0011_dafb, sp, 0x10)?;
    o.fistp(0x0011_daff, sp, 8)?;
    o.ss(simd::cvtsi2ss, 0, o.word(sp, 8)?)?;
    o.load(1, ONE, 0)?;
    if o.above(0, o.lane(1))? {
        o.mov(0, 1);
        return o.sub(1, 0);
    }
    o.fld(0x0011_db1f, sp, 0x10)?;
    o.fistp(0x0011_db23, sp, 8)?;
    o.ss(simd::cvtsi2ss, 0, o.word(sp, 8)?)?;
    o.sub(1, 0)
}

pub(super) fn slerp_after(o: &mut Op<'_>) -> Exit {
    let (a, b, out, sp) = (o.c.esi, o.c.edi, o.c.ebx, o.c.esp);
    o.fst(0x0011_da80, sp, 8)?;
    o.funary(0x0011_da84, unary_op::SIN)?;
    o.fld_st(0x0011_da86, 0)?;
    o.funary(0x0011_da88, unary_op::ABS)?;
    o.bound(0x0011_da8a, EPSILON)?;
    if o.ja() {
        end_weights(o)?;
    } else {
        o.fop_m(0x0011_da96, arith_op::DIVR, ONE, 0)?;
        o.zero(0);
        o.comiss(0, o.word(sp, 0)?)?;
        let obtuse = o.c.eflags & 0x41 == 0;
        o.fld(0x0011_daa3, sp, 8)?;
        o.fop_m(0x0011_daa7, arith_op::MUL, sp, 0x10)?;
        o.funary(0x0011_daab, unary_op::SIN)?;
        o.fop_st(0x0011_daad, arith_op::MUL, 0, 1, false)?;
        o.fstp(0x0011_daaf, sp, 0x10)?;
        o.fld(0x0011_dab3, sp, 8)?;
        o.fop_m(0x0011_dab7, arith_op::MUL, sp, 4)?;
        o.funary(0x0011_dabb, unary_op::SIN)?;
        o.fop_st(0x0011_dabd, arith_op::MUL, 0, 1, false)?;
        o.fstp(0x0011_dabf, sp, 4)?;
        o.load(1, sp, 4)?;
        o.fstp_st(0x0011_dac9, 0)?;
        if obtuse {
            o.subm(0, sp, 0x10)?;
        } else {
            o.load(0, sp, 0x10)?;
        }
    }
    o.load(2, b, 0)?;
    o.load(3, a, 0)?;
    o.mul(2, 1)?;
    o.mul(3, 0)?;
    o.add(2, 3)?;
    o.store(out, 0, 2)?;
    for off in [4, 8] {
        o.load(2, a, off)?;
        o.mul(2, 0)?;
        o.mov(3, 1);
        o.mulm(3, b, off)?;
        o.add(2, 3)?;
        o.store(out, off, 2)?;
    }
    o.load(2, a, 0xc)?;
    o.mul(2, 0)?;
    o.load(0, b, 0xc)?;
    o.mul(0, 1)?;
    o.add(2, 0)?;
    o.store(out, 0xc, 2)?;
    o.add_to(esp, 0xc);
    o.ret(4)
}

/// `fld [esp+off]; op; fstp [esp+to]` from the angle at `esp + 0x10..`.
fn trig(
    o: &mut Op<'_>,
    fld: u32,
    off: u32,
    op: (u32, u32),
    fstp: (u32, u32),
) -> Result<(), GuestFault> {
    o.fld(fld, o.c.esp, off)?;
    o.funary(op.0, op.1)?;
    o.fstp(fstp.0, o.c.esp, fstp.1)
}

/// `0x141ce0(eax = out, yaw, pitch, roll)`: the matrix of three angles.
pub(super) fn from_angles(o: &mut Op<'_>) -> Exit {
    let out = o.c.eax;
    o.sub_from(esp, 0xc);
    let sp = o.c.esp;
    o.fld(0x0014_1ce3, sp, 0x18)?;
    o.load(2, ONE, 0)?;
    o.funary(0x0014_1cef, unary_op::COS)?;
    o.store(out, 0, 2)?;
    o.fstp(0x0014_1cf5, sp, 4)?;
    o.fld(0x0014_1cf9, sp, 0x18)?;
    o.load(3, sp, 4)?;
    o.funary(0x0014_1d03, unary_op::SIN)?;
    o.fstp(0x0014_1d05, sp, 8)?;
    o.fld(0x0014_1d09, sp, 0x14)?;
    o.load(4, sp, 8)?;
    o.funary(0x0014_1d13, unary_op::COS)?;
    o.fstp(0x0014_1d15, sp, 0x18)?;
    trig(
        o,
        0x0014_1d19,
        0x14,
        (0x0014_1d1d, unary_op::SIN),
        (0x0014_1d1f, 0),
    )?;
    o.fld(0x0014_1d22, sp, 0x10)?;
    o.load(0, sp, 0)?;
    o.funary(0x0014_1d2b, unary_op::COS)?;
    o.mov(1, 0);
    o.mul(0, 4)?;
    o.mov(7, 0);
    o.mul(1, 3)?;
    o.fstp(0x0014_1d3b, sp, 0x14)?;
    o.fld(0x0014_1d3f, sp, 0x10)?;
    o.load(2, sp, 0x14)?;
    o.funary(0x0014_1d49, unary_op::SIN)?;
    o.mul(7, 2)?;
    o.fstp(0x0014_1d4f, sp, 0x10)?;
    o.load(5, sp, 0x10)?;
    o.fld(0x0014_1d59, sp, 0x14)?;
    o.fop_m(0x0014_1d5d, arith_op::MUL, sp, 0x18)?;
    o.mov(6, 5);
    o.mul(6, 3)?;
    o.sub(6, 7)?;
    o.store(out, 8, 6)?;
    o.fstp(0x0014_1d71, out, 4)?;
    o.fld(0x0014_1d74, sp, 0x10)?;
    o.mov(6, 1);
    o.fop_m(0x0014_1d7b, arith_op::MUL, sp, 0x18)?;
    o.mul(6, 2)?;
    o.mov(7, 5);
    o.mul(7, 4)?;
    o.add(6, 7)?;
    o.funary(0x0014_1d8e, unary_op::CHS)?;
    o.store(out, 0xc, 6)?;
    o.fstp(0x0014_1d95, out, 0x10)?;
    o.mov(6, 2);
    o.mul(2, 4)?;
    o.mul(1, 5)?;
    o.sub(2, 1)?;
    o.mul(0, 5)?;
    o.mul(6, 3)?;
    o.add(0, 6)?;
    o.store(out, 0x14, 0)?;
    o.zero(0);
    o.mov(1, 0);
    o.subm(1, sp, 0)?;
    o.store(out, 0x1c, 1)?;
    o.load(1, sp, 0x18)?;
    o.store(out, 0x18, 2)?;
    o.mov(2, 1);
    o.mul(2, 4)?;
    o.mov(4, 0);
    o.sub(4, 2)?;
    o.mul(1, 3)?;
    o.store(out, 0x20, 4)?;
    o.store(out, 0x24, 1)?;
    for off in [0x28, 0x2c, 0x30] {
        o.store(out, off, 0)?;
    }
    o.add_to(esp, 0xc);
    o.ret(0xc)
}

/// `0x142da0(eax = out, yaw, pitch, roll)`: the 3x3 axes of three angles.
pub(super) fn from_angles3(o: &mut Op<'_>) -> Exit {
    let out = o.c.eax;
    o.sub_from(esp, 0xc);
    let sp = o.c.esp;
    trig(
        o,
        0x0014_2da3,
        0x18,
        (0x0014_2da7, unary_op::COS),
        (0x0014_2da9, 0),
    )?;
    o.fld(0x0014_2dac, sp, 0x18)?;
    o.load(4, sp, 0)?;
    o.funary(0x0014_2db5, unary_op::SIN)?;
    o.fstp(0x0014_2db7, sp, 4)?;
    o.fld(0x0014_2dbb, sp, 0x14)?;
    o.load(6, sp, 4)?;
    o.funary(0x0014_2dc5, unary_op::COS)?;
    o.fstp(0x0014_2dc7, sp, 0x18)?;
    trig(
        o,
        0x0014_2dcb,
        0x14,
        (0x0014_2dcf, unary_op::SIN),
        (0x0014_2dd1, 8),
    )?;
    trig(
        o,
        0x0014_2dd5,
        0x10,
        (0x0014_2dd9, unary_op::COS),
        (0x0014_2ddb, 0x14),
    )?;
    o.fld(0x0014_2ddf, sp, 0x10)?;
    o.load(3, sp, 0x14)?;
    o.funary(0x0014_2de9, unary_op::SIN)?;
    o.mov(0, 3);
    o.mul(0, 4)?;
    o.mul(3, 6)?;
    o.fstp(0x0014_2df6, sp, 0x10)?;
    o.load(2, sp, 0x10)?;
    o.fld(0x0014_2e00, sp, 0x14)?;
    o.fop_m(0x0014_2e04, arith_op::MUL, sp, 0x18)?;
    o.mov(1, 2);
    o.mul(1, 4)?;
    o.mov(4, 3);
    o.load(3, sp, 8)?;
    o.fstp(0x0014_2e18, out, 0)?;
    o.fld(0x0014_2e1a, sp, 0x10)?;
    o.mov(5, 4);
    o.fop_m(0x0014_2e21, arith_op::MUL, sp, 0x18)?;
    o.store(sp, 4, 4)?;
    o.zero(4);
    o.mul(5, 3)?;
    o.mov(7, 4);
    o.fstp(0x0014_2e35, out, 4)?;
    o.sub(7, 5)?;
    o.sub(7, 1)?;
    o.store(out, 0xc, 7)?;
    o.mul(2, 6)?;
    o.mov(5, 2);
    o.mul(5, 3)?;
    o.mov(7, 0);
    o.sub(7, 5)?;
    o.load(5, sp, 0x18)?;
    o.store(out, 0x10, 7)?;
    o.mov(7, 5);
    o.mulm(5, sp, 0)?;
    o.mul(1, 3)?;
    o.mul(0, 3)?;
    o.sub(4, 1)?;
    o.subm(4, sp, 4)?;
    o.mul(7, 6)?;
    o.sub(2, 0)?;
    for (off, r) in [(8, 3), (0x14, 7), (0x18, 2), (0x1c, 4), (0x20, 5)] {
        o.store(out, off, r)?;
    }
    o.add_to(esp, 0xc);
    o.ret(0xc)
}

/// Negate the quaternion at `ebx` when its real part is negative.
fn positive_real(o: &mut Op<'_>) -> Result<(), GuestFault> {
    let out = o.c.ebx;
    o.comiss(1, o.word(out, 0xc)?)?;
    let negative = o.c.eflags & 0x41 == 0;
    o.c.eax = out;
    if negative {
        o.mov(0, 1);
        o.subm(0, out, 0xc)?;
        o.store(out, 0xc, 0)?;
        o.mov(0, 1);
        o.subm(0, out, 0)?;
        o.store(out, 0, 0)?;
        o.mov(0, 1);
        o.subm(0, out, 4)?;
        o.subm(1, out, 8)?;
        o.store(out, 4, 0)?;
        o.store(out, 8, 1)?;
    }
    Ok(())
}

/// `0x141f60(ecx = 3x3 matrix, ebx = out quaternion)`.
pub(super) fn to_quaternion(o: &mut Op<'_>) -> Exit {
    let (m, out) = (o.c.ecx, o.c.ebx);
    o.push(o.c.ecx)?;
    o.load(0, m, 0x10)?;
    o.addm(0, m, 0)?;
    o.addm(0, m, 0x20)?;
    o.zero(1);
    o.comiss(0, o.lane(1))?;
    let by_trace = o.c.eflags & 0x41 == 0;
    let sp = o.c.esp;
    o.store(sp, 0, 0)?;
    if by_trace {
        o.fld(0x0014_1f7c, sp, 0)?;
        o.load(0, 0x0045_dc20, 0)?;
        o.fop_m(0x0014_1f87, arith_op::ADD, ONE, 0)?;
        o.funary(0x0014_1f8d, unary_op::SQRT)?;
        o.fop_m(0x0014_1f8f, arith_op::MUL, HALF, 0)?;
        o.fst(0x0014_1f95, sp, 0)?;
        o.with(simd::divss, 0, sp, 0)?;
        o.fstp(0x0014_1f9d, out, 0xc)?;
        for (a, b, to) in [(0x14, 0x1c, 0), (0x18, 8, 4), (4, 0xc, 8)] {
            o.load(2, m, a)?;
            o.subm(2, m, b)?;
            o.mul(2, 0)?;
            o.store(out, to, 2)?;
        }
    } else {
        largest_diagonal(o)?;
    }
    positive_real(o)?;
    o.c.ecx = o.pop()?;
    o.ret(0)
}

/// The quaternion from the largest diagonal element `i`, with `j` and `k`
/// the two after it.
fn largest_diagonal(o: &mut Op<'_>) -> Result<(), GuestFault> {
    let (m, out) = (o.c.ecx, o.c.ebx);
    o.load(0, m, 0x10)?;
    o.push(o.c.ebp)?;
    o.push(o.c.esi)?;
    o.c.esi = 0;
    logic_flags(o.c, 0);
    o.comiss(0, o.word(m, 0)?)?;
    o.push(o.c.edi)?;
    if o.c.eflags & 0x41 == 0 {
        o.c.esi = 1;
    }
    o.load(0, m, 0x20)?;
    let i = o.c.esi;
    o.c.eax = i << 4;
    o.shifted(o.c.eax, 0, None);
    o.comiss(0, o.word(m, o.c.eax)?)?;
    if o.c.eflags & 0x41 == 0 {
        o.c.esi = 2;
    }
    let i = o.c.esi;
    let (j, k) = ((i + 1) % 3, (i + 2) % 3);
    o.load(0, 0x0045_dc20, 0)?;
    o.c.edi = j;
    o.c.edx = k;
    o.c.ebp = 3;
    o.c.eax = i << 4;
    o.c.ebp = j << 4;
    o.shifted(o.c.ebp, 0, None);
    let sp = o.c.esp;
    o.fld(0x0014_2030, m, o.c.eax)?;
    o.fop_m(0x0014_2033, arith_op::SUB, m, o.c.ebp)?;
    o.c.eax = k << 4;
    o.shifted(o.c.eax, 0, None);
    o.fop_m(0x0014_203b, arith_op::SUB, m, o.c.eax)?;
    add_flags(o.c, j * 3, k);
    o.c.eax = j * 3 + k;
    o.c.ebp = k * 3;
    o.fop_m(0x0014_2046, arith_op::ADD, ONE, 0)?;
    add_flags(o.c, o.c.ebp, j);
    o.c.ebp += j;
    o.funary(0x0014_204e, unary_op::SQRT)?;
    o.fop_m(0x0014_2050, arith_op::MUL, HALF, 0)?;
    o.fst(0x0014_2056, sp, 0xc)?;
    o.with(simd::divss, 0, sp, 0xc)?;
    o.fstp(0x0014_2060, out, i * 4)?;
    o.load(2, m, o.c.eax * 4)?;
    o.subm(2, m, o.c.ebp * 4)?;
    o.mul(2, 0)?;
    o.store(out, 0xc, 2)?;
    o.c.ebp = i * 3 + j;
    o.load(2, m, o.c.ebp * 4)?;
    add_flags(o.c, j * 3, i);
    o.c.eax = j * 3 + i;
    o.addm(2, m, o.c.eax * 4)?;
    o.mul(2, 0)?;
    o.store(out, j * 4, 2)?;
    o.c.edi = i * 3 + k;
    o.c.eax = i * 3;
    o.load(2, m, o.c.edi * 4)?;
    add_flags(o.c, k * 3, i);
    o.c.eax = k * 3 + i;
    o.addm(2, m, o.c.eax * 4)?;
    o.c.edi = o.pop()?;
    o.c.esi = o.pop()?;
    o.mul(2, 0)?;
    o.store(out, k * 4, 2)?;
    o.c.ebp = o.pop()?;
    Ok(())
}

/// Store `xmm2, xmm1, xmm0` at `out` and normalize it.
fn store_and_normalize(o: &mut Op<'_>, out: u32, resume: u32) -> Exit {
    o.c.eax = out;
    for (off, r) in [(0, 2), (4, 1), (8, 0)] {
        o.store(out, off, r)?;
    }
    o.call(NORMALIZE, resume)
}

/// `0x1417b0(ecx = from, edx = to, out)`: the matrix turning one unit vector
/// onto another.
pub(super) fn between_vectors(o: &mut Op<'_>) -> Exit {
    let (from, to) = (o.c.ecx, o.c.edx);
    o.sub_from(esp, 0x24);
    o.load(0, from, 4)?;
    o.mulm(0, to, 4)?;
    o.load(1, from, 0)?;
    o.mulm(1, to, 0)?;
    o.load(7, ONE, 0)?;
    o.add(0, 1)?;
    o.load(1, to, 8)?;
    o.mulm(1, from, 8)?;
    o.push(o.c.ebx)?;
    o.push(o.c.ebp)?;
    o.c.ebp = o.word(o.c.esp, 0x30)?;
    o.add(0, 1)?;
    o.load(1, MINUS_ONE, 0)?;
    o.comiss(1, o.lane(0))?;
    let low = o.c.eflags & 0x41 == 0;
    o.push(o.c.esi)?;
    o.push(o.c.edi)?;
    let sp = o.c.esp;
    o.store(sp, 0x38, 0)?;
    if low {
        o.mov(0, 1);
        o.store(sp, 0x38, 0)?;
    } else if o.above(0, o.lane(7))? {
        o.mov(0, 7);
        o.store(sp, 0x38, 0)?;
    }
    o.fld(0x0014_180d, sp, 0x38)?;
    o.load(6, TWO, 0)?;
    o.fop_m(0x0014_1819, arith_op::ADD, ONE, 0)?;
    o.zero(2);
    o.fop_m(0x0014_1822, arith_op::MUL, HALF, 0)?;
    o.funary(0x0014_1828, unary_op::SQRT)?;
    o.fstp(0x0014_182a, sp, 0x10)?;
    o.fld(0x0014_182e, ONE, 0)?;
    o.load(5, sp, 0x10)?;
    o.fop_m(0x0014_183a, arith_op::SUB, sp, 0x38)?;
    o.fop_m(0x0014_183e, arith_op::MUL, HALF, 0)?;
    o.funary(0x0014_1844, unary_op::SQRT)?;
    o.fstp(0x0014_1846, sp, 0x38)?;
    o.load(3, sp, 0x38)?;
    o.mov(4, 3);
    o.mul(4, 5)?;
    o.mul(4, 6)?;
    o.ucomiss(4, o.lane(2))?;
    if !o.equal() {
        // The axis is `from x to`, over the sine of the angle.
        o.load(2, from, 4)?;
        o.mulm(2, to, 8)?;
        o.load(0, from, 8)?;
        o.mulm(0, to, 4)?;
        o.load(1, to, 0)?;
        o.mulm(1, from, 8)?;
        o.load(7, from, 4)?;
        o.mulm(7, to, 0)?;
        o.sub(2, 0)?;
        o.load(0, to, 8)?;
        o.mulm(0, from, 0)?;
        o.sub(1, 0)?;
        o.load(0, from, 0)?;
        o.mulm(0, to, 4)?;
        o.div(3, 4)?;
        o.sub(0, 7)?;
        o.load(7, ONE, 0)?;
        o.mul(2, 3)?;
        o.mul(1, 3)?;
        o.mul(0, 3)?;
        return quaternion_matrix(o);
    }
    if o.above(2, o.lane(0))? {
        o.c.eax = sp.wrapping_add(0x24);
        return o.call(0x0011_d000, 0x0014_18d0);
    }
    o.c.eax = o.word(0x0046_87cc, 0)?;
    let identity = o.c.eax;
    o.c.ecx = o.word(identity, 0)?;
    o.c.edx = o.word(identity, 4)?;
    o.set(sp, 0x24, o.c.ecx)?;
    o.c.ecx = o.word(identity, 8)?;
    o.set(sp, 0x28, o.c.edx)?;
    o.c.edx = o.word(identity, 0xc)?;
    o.set(sp, 0x30, o.c.edx)?;
    o.load(5, sp, 0x30)?;
    o.set(sp, 0x2c, o.c.ecx)?;
    stored_quaternion(o)
}

fn stored_quaternion(o: &mut Op<'_>) -> Exit {
    let sp = o.c.esp;
    for (r, off) in [(0, 0x2c), (1, 0x28), (2, 0x24)] {
        o.load(r, sp, off)?;
    }
    quaternion_matrix(o)
}

/// The identity, its axes turned by the quaternion `(xmm2, xmm1, xmm0,
/// xmm5)`, then checked.
fn quaternion_matrix(o: &mut Op<'_>) -> Exit {
    let (out, sp) = (o.c.ebp, o.c.esp);
    o.c.esi = o.word(0x0046_87d0, 0)?;
    o.mov(4, 5);
    o.mul(4, 5)?;
    o.mul(4, 6)?;
    o.sub(4, 7)?;
    o.c.ecx = 13;
    o.c.edi = out;
    o.rep_movsd()?;
    // Forward.
    o.load(3, out, 4)?;
    o.load(7, out, 0xc)?;
    o.mul(7, 0)?;
    o.c.esi = out.wrapping_add(4);
    let row = o.c.esi;
    o.mul(3, 2)?;
    o.add(3, 7)?;
    o.load(7, row, 4)?;
    o.mul(7, 1)?;
    o.add(3, 7)?;
    o.load(7, TWO, 0)?;
    o.mul(5, 7)?;
    o.mul(3, 7)?;
    o.load(7, row, 8)?;
    o.store(sp, 0x38, 5)?;
    o.store(sp, 0x10, 5)?;
    o.load(5, row, 0)?;
    o.mul(7, 2)?;
    o.mul(5, 0)?;
    o.sub(5, 7)?;
    o.load(7, row, 0)?;
    o.store(sp, 0x14, 5)?;
    o.load(5, row, 4)?;
    o.mul(7, 1)?;
    o.mul(5, 2)?;
    o.sub(5, 7)?;
    o.load(7, row, 4)?;
    o.store(sp, 0x1c, 5)?;
    o.load(5, row, 8)?;
    o.mul(7, 0)?;
    o.mul(5, 1)?;
    o.sub(5, 7)?;
    o.mulm(5, sp, 0x10)?;
    o.load(7, row, 0)?;
    o.mov(6, 4);
    o.mul(7, 6)?;
    o.add(5, 7)?;
    o.mov(7, 3);
    o.mul(7, 2)?;
    o.add(5, 7)?;
    o.store(row, 0, 5)?;
    o.load(7, row, 4)?;
    o.mul(7, 6)?;
    o.store(sp, 0x18, 6)?;
    o.load(6, sp, 0x14)?;
    o.mov(5, 1);
    o.mul(5, 3)?;
    o.add(7, 5)?;
    o.load(5, sp, 0x38)?;
    o.mul(6, 5)?;
    o.add(7, 6)?;
    o.store(row, 4, 7)?;
    o.load(6, row, 8)?;
    o.mul(6, 4)?;
    o.mov(7, 0);
    o.mul(7, 3)?;
    o.load(3, sp, 0x1c)?;
    o.mul(3, 5)?;
    o.store(sp, 0x20, 4)?;
    o.c.ebx = out.wrapping_add(0x1c);
    let row = o.c.ebx;
    o.mov(5, 4);
    o.add(6, 7)?;
    o.add(6, 3)?;
    o.store(o.c.esi, 8, 6)?;
    // Up.
    o.load(4, row, 0)?;
    o.mul(4, 2)?;
    o.mov(3, 0);
    o.mulm(3, row, 8)?;
    o.add(4, 3)?;
    o.mov(3, 1);
    o.mulm(3, row, 4)?;
    o.add(4, 3)?;
    o.mulm(4, TWO, 0)?;
    o.load(3, row, 0)?;
    o.mul(3, 0)?;
    o.mov(6, 2);
    o.mulm(6, row, 8)?;
    o.sub(3, 6)?;
    o.load(6, row, 0)?;
    o.mul(6, 1)?;
    o.store(sp, 0x1c, 3)?;
    o.mov(3, 2);
    o.mulm(3, row, 4)?;
    o.sub(3, 6)?;
    o.mov(7, 1);
    o.mulm(7, row, 8)?;
    o.mov(6, 0);
    o.mulm(6, row, 4)?;
    o.sub(7, 6)?;
    o.load(6, sp, 0x38)?;
    o.mul(7, 6)?;
    o.load(6, row, 0)?;
    o.mul(6, 5)?;
    o.add(7, 6)?;
    o.mov(6, 4);
    o.mul(6, 2)?;
    o.add(7, 6)?;
    o.load(6, sp, 0x1c)?;
    o.store(row, 0, 7)?;
    o.load(7, sp, 0x38)?;
    o.mul(6, 7)?;
    o.mov(7, 1);
    o.mul(7, 4)?;
    o.add(6, 7)?;
    o.mov(7, 5);
    o.mulm(7, row, 4)?;
    o.add(6, 7)?;
    o.load(7, sp, 0x38)?;
    o.store(row, 4, 6)?;
    o.mulm(5, row, 8)?;
    o.mov(6, 7);
    o.mul(3, 6)?;
    o.c.edi = out.wrapping_add(0x10);
    let left = o.c.edi;
    o.mov(6, 0);
    o.mul(6, 4)?;
    o.add(3, 6)?;
    o.load(6, sp, 0x20)?;
    o.add(3, 5)?;
    o.store(row, 8, 3)?;
    // Left.
    o.load(3, left, 8)?;
    o.load(4, left, 4)?;
    o.load(5, left, 8)?;
    o.mul(4, 1)?;
    o.mul(5, 2)?;
    o.mul(3, 0)?;
    o.add(3, 4)?;
    o.load(4, left, 0)?;
    o.mul(4, 2)?;
    o.store(sp, 0x38, 7)?;
    o.load(7, left, 0)?;
    o.add(3, 4)?;
    o.load(4, left, 0)?;
    o.mulm(3, TWO, 0)?;
    o.mul(7, 1)?;
    o.mul(4, 0)?;
    o.sub(4, 5)?;
    o.load(5, left, 4)?;
    o.mul(5, 2)?;
    o.sub(5, 7)?;
    o.load(7, left, 4)?;
    o.store(sp, 0x20, 5)?;
    o.load(5, left, 8)?;
    o.mul(7, 0)?;
    o.mul(5, 1)?;
    o.sub(5, 7)?;
    o.load(7, left, 0)?;
    o.mulm(5, sp, 0x38)?;
    o.mul(7, 6)?;
    o.add(5, 7)?;
    o.mov(7, 3);
    o.mul(7, 2)?;
    o.add(5, 7)?;
    o.store(left, 0, 5)?;
    o.load(2, left, 4)?;
    o.mul(2, 6)?;
    o.mul(1, 3)?;
    o.add(2, 1)?;
    o.load(1, sp, 0x38)?;
    o.mul(4, 1)?;
    o.add(2, 4)?;
    o.store(left, 4, 2)?;
    o.load(2, left, 8)?;
    o.mul(0, 3)?;
    o.mul(2, 6)?;
    o.add(2, 0)?;
    o.load(0, sp, 0x20)?;
    o.mul(0, 1)?;
    o.add(2, 0)?;
    o.store(left, 8, 2)?;
    o.call(0x0014_3120, 0x0014_1c11)
}

fn leave(o: &mut Op<'_>) -> Exit {
    o.c.edi = o.pop()?;
    o.c.esi = o.pop()?;
    o.c.ebp = o.pop()?;
    o.c.ebx = o.pop()?;
    o.add_to(esp, 0x24);
    o.ret(4)
}

/// The axes that failed the check are made orthogonal again: forward `esi`,
/// left `edi`, up `ebx`.
pub(super) fn between_vectors_after(o: &mut Op<'_>) -> Exit {
    let (forward, left, up) = (o.c.esi, o.c.edi, o.c.ebx);
    match o.pc {
        // A half turn, about any axis perpendicular to `from`.
        0x0014_18d0 => {
            o.mov(5, 2);
            stored_quaternion(o)
        }
        0x0014_1c11 => {
            let al = o.c.eax as u8;
            logic_flags(o.c, al as i8 as u32);
            if al != 0 {
                return leave(o);
            }
            o.c.eax = up;
            o.call(NORMALIZE, 0x0014_1c20)
        }
        0x0014_1c20 => {
            o.load(0, up, 0)?;
            o.load(1, forward, 0)?;
            o.mulm(1, up, 4)?;
            o.mulm(0, forward, 4)?;
            o.load(2, up, 0)?;
            o.mulm(2, forward, 8)?;
            o.load(3, up, 8)?;
            o.mulm(3, forward, 4)?;
            o.sub(0, 1)?;
            o.load(1, forward, 0)?;
            o.mulm(1, up, 8)?;
            o.sub(1, 2)?;
            o.load(2, up, 4)?;
            o.mulm(2, forward, 8)?;
            o.sub(2, 3)?;
            store_and_normalize(o, left, 0x0014_1c79)
        }
        _ => {
            o.load(0, up, 4)?;
            o.load(1, up, 0)?;
            o.mulm(1, left, 4)?;
            o.mulm(0, left, 0)?;
            o.load(2, up, 8)?;
            o.mulm(2, left, 0)?;
            o.load(3, left, 8)?;
            o.mulm(3, up, 4)?;
            o.sub(0, 1)?;
            o.load(1, left, 8)?;
            o.mulm(1, up, 0)?;
            o.sub(1, 2)?;
            o.load(2, up, 8)?;
            o.mulm(2, left, 4)?;
            o.sub(2, 3)?;
            for (off, r) in [(0, 2), (4, 1), (8, 0)] {
                o.store(forward, off, r)?;
            }
            leave(o)
        }
    }
}
