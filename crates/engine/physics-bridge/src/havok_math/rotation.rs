//! Rotation conversion and the scalar approximation used by the constraint
//! solver. Intermediate values stay on the guest x87 stack until the
//! original single-precision spill or store.

use crate::shape_math::{M, R, Step};
use x87::abi::{self as fp, ARITH_POP, arith_op as arith, src_kind, unary_op as unary};

const HALF: u32 = 0x45_dbbc;
const ONE: u32 = 0x45_dbc0;
const ZERO: u32 = 0x45_dbd8;

fn exchange_top(m: &mut M, pc: u32) -> R {
    let code = fp::xch(&mut m.c.x87, 1);
    m.mark(pc, 0x1c9, None, code)
}

/// Replace the top expression with half divided by the square root of
/// one plus that expression. Leave the root underneath the quotient.
fn quaternion_scale(m: &mut M, pc: u32) -> R {
    m.farith(pc, 0x005, arith::ADD, ONE)?;
    m.funary(pc + 6, 0x1fa, unary::SQRT)?;
    m.fld(pc + 8, 0x105, HALF)?;
    m.freg(pc + 14, 0x0f1, arith::DIV, 0, 1)
}

pub(super) fn quaternion_from_matrix(m: &mut M, _: u32) -> Step {
    m.c.esp = m.sub(m.c.esp, 16);
    m.c.edx = m.stack(0x2d_a2d3, 20)?;
    let matrix = m.c.edx;
    let out = m.c.ecx;
    m.fld(0x2d_a2d7, 0x142, matrix.wrapping_add(20))?;
    m.w32(0x2d_a2da, m.c.esp, out)?;
    m.farith(0x2d_a2dd, 0x002, arith::ADD, matrix)?;
    m.farith(0x2d_a2df, 0x042, arith::ADD, matrix.wrapping_add(40))?;
    let zero = m.operand(0x2d_a2e2, ZERO)?;
    let code = fp::cmp(&mut m.c.x87, 0, src_kind::F32, zero.into(), 0, false);
    m.mark(0x2d_a2e2, 0x015, Some(ZERO), code)?;

    if !m.status_any(0x41) {
        // Positive trace: W is the full root scaled by half. XYZ are
        // the off-diagonal differences scaled by half over that root.
        quaternion_scale(m, 0x2d_a2ef)?;
        for (fld, sub, mul, store, fops, lhs, rhs, output) in [
            (
                0x2d_a2ff,
                0x2d_a302,
                0x2d_a305,
                0x2d_a307,
                [0x142, 0x062, 0x119],
                24,
                36,
                0,
            ),
            (
                0x2d_a309,
                0x2d_a30c,
                0x2d_a30f,
                0x2d_a311,
                [0x142, 0x062, 0x159],
                32,
                8,
                4,
            ),
            (
                0x2d_a314,
                0x2d_a317,
                0x2d_a31a,
                0x2d_a31c,
                [0x142, 0x062, 0x159],
                4,
                16,
                8,
            ),
        ] {
            m.fld(fld, fops[0], matrix.wrapping_add(lhs))?;
            m.farith(sub, fops[1], arith::SUB, matrix.wrapping_add(rhs))?;
            m.fmul_next(mul)?;
            m.fst(store, fops[2], out.wrapping_add(output), true)?;
        }
        m.fdrop(0x2d_a31f)?;
        m.farith(0x2d_a321, 0x00d, arith::MUL, HALF)?;
        m.fst(0x2d_a327, 0x159, out.wrapping_add(12), true)?;
        m.c.esp = m.add(m.c.esp, 16);
        return m.ret(0x2d_a32d, 4);
    }

    // Nonpositive trace: pick the largest diagonal and use the cyclic
    // order of the other components. The retail comparisons keep the first
    // component on ties.
    m.fdrop(0x2d_a330)?;
    m.push(0x2d_a332, m.c.ebx)?;
    m.fld(0x2d_a333, 0x142, matrix.wrapping_add(20))?;
    m.push(0x2d_a336, m.c.ebp)?;
    m.fcomp(0x2d_a337, 0x01a, matrix)?;
    m.push(0x2d_a339, m.c.esi)?;
    m.test(0);
    m.c.esi = 0;
    m.push(0x2d_a33c, m.c.edi)?;
    m.w32(0x2d_a33d, m.sp(20), 1)?;
    m.fnstsw();
    m.w32(0x2d_a347, m.sp(24), 2)?;
    m.w32(0x2d_a34f, m.sp(28), 0)?;
    if !m.test8(((m.c.eax >> 8) as u8) & 0x41) {
        m.c.esi = 1;
    }
    m.fld(0x2d_a35d, 0x142, matrix.wrapping_add(40))?;
    m.c.eax = m.c.esi * 5;
    m.fcomp(0x2d_a363, 0x01c, matrix.wrapping_add(m.c.eax * 4))?;
    if !m.status_any(0x41) {
        m.c.esi = 2;
    }
    let largest = m.c.esi;
    m.c.eax = m.stack(0x2d_a372, 20 + largest * 4)?;
    let next = m.c.eax;
    m.c.edi = m.stack(0x2d_a376, 20 + next * 4)?;
    let last = m.c.edi;

    m.c.ebx = last * 5;
    m.fld(0x2d_a37d, 0x104, matrix.wrapping_add(m.c.ebx * 4))?;
    m.c.ebp = next * 5;
    m.farith(
        0x2d_a383,
        0x004,
        arith::ADD,
        matrix.wrapping_add(m.c.ebp * 4),
    )?;
    m.c.ecx = largest * 5;
    m.c.ebx = last + next * 4;
    m.c.ebp = next + last * 4;
    m.farith(
        0x2d_a38f,
        0x02c,
        arith::SUBR,
        matrix.wrapping_add(m.c.ecx * 4),
    )?;
    m.c.ecx = m.stack(0x2d_a392, 16)?;
    let out = m.c.ecx;
    quaternion_scale(m, 0x2d_a396)?;
    exchange_top(m, 0x2d_a3a6)?;
    m.farith(0x2d_a3a8, 0x00d, arith::MUL, HALF)?;
    m.fst(0x2d_a3ae, 0x11c, out.wrapping_add(largest * 4), true)?;

    m.fld(0x2d_a3b1, 0x104, matrix.wrapping_add(m.c.ebx * 4))?;
    m.c.ebx = largest + next * 4;
    m.farith(
        0x2d_a3b7,
        0x024,
        arith::SUB,
        matrix.wrapping_add(m.c.ebp * 4),
    )?;
    m.c.ebp = next + largest * 4;
    m.fmul_next(0x2d_a3bd)?;
    m.fst(0x2d_a3bf, 0x159, out.wrapping_add(12), true)?;

    m.fld(0x2d_a3c2, 0x104, matrix.wrapping_add(m.c.ebx * 4))?;
    m.farith(
        0x2d_a3c5,
        0x004,
        arith::ADD,
        matrix.wrapping_add(m.c.ebp * 4),
    )?;
    m.fmul_next(0x2d_a3c8)?;
    m.fst(0x2d_a3ca, 0x11c, out.wrapping_add(next * 4), true)?;

    m.c.eax = largest + last * 4;
    m.fld(0x2d_a3d0, 0x104, matrix.wrapping_add(m.c.eax * 4))?;
    m.c.esi = last + largest * 4;
    m.farith(
        0x2d_a3d6,
        0x004,
        arith::ADD,
        matrix.wrapping_add(m.c.esi * 4),
    )?;
    m.fmul_next(0x2d_a3d9)?;
    m.fst(0x2d_a3db, 0x11c, out.wrapping_add(last * 4), true)?;

    m.c.edi = m.pop(0x2d_a3de)?;
    m.c.esi = m.pop(0x2d_a3df)?;
    m.c.ebp = m.pop(0x2d_a3e0)?;
    m.fdrop(0x2d_a3e1)?;
    m.c.ebx = m.pop(0x2d_a3e3)?;
    m.c.esp = m.add(m.c.esp, 16);
    m.ret(0x2d_a3e7, 4)
}

pub(super) fn matrix_from_quaternion(m: &mut M, _: u32) -> Step {
    m.c.esp = m.sub(m.c.esp, 28);
    m.c.eax = m.stack(0x37_2503, 32)?;
    let q = m.c.eax;
    let out = m.c.ecx;
    // Keep 2X and 2Y on the stack, while 2Z and the products spill at
    // single precision into the same scratch words as the original.
    m.fld(0x37_2507, 0x100, q)?;
    m.freg(0x37_2509, 0x4c0, arith::ADD, 0, 0)?;
    m.fld(0x37_250b, 0x140, q.wrapping_add(4))?;
    m.freg(0x37_250e, 0x4c0, arith::ADD, 0, 0)?;
    m.fld(0x37_2510, 0x140, q.wrapping_add(8))?;
    m.freg(0x37_2513, 0x4c0, arith::ADD, 0, 0)?;
    m.fst(0x37_2515, 0x15c, m.sp(32), true)?;

    m.fld_st(0x37_2519, 1)?;
    m.farith(0x37_251b, 0x008, arith::MUL, q)?;
    m.fst(0x37_251d, 0x15c, m.sp(24), true)?;
    m.fld_top(0x37_2521)?;
    m.farith(0x37_2523, 0x008, arith::MUL, q)?;
    m.fst(0x37_2525, 0x11c, m.sp(0), true)?;
    m.fld(0x37_2528, 0x144, m.sp(32))?;
    m.farith(0x37_252c, 0x008, arith::MUL, q)?;
    m.fst(0x37_252e, 0x15c, m.sp(8), true)?;
    m.fld_top(0x37_2532)?;
    m.farith(0x37_2534, 0x048, arith::MUL, q.wrapping_add(4))?;
    m.fst(0x37_2537, 0x15c, m.sp(20), true)?;
    m.fld(0x37_253b, 0x144, m.sp(32))?;
    m.farith(0x37_253f, 0x048, arith::MUL, q.wrapping_add(4))?;
    m.fst(0x37_2542, 0x15c, m.sp(12), true)?;
    m.fld(0x37_2546, 0x144, m.sp(32))?;
    m.farith(0x37_254a, 0x048, arith::MUL, q.wrapping_add(8))?;
    m.fst(0x37_254d, 0x15c, m.sp(4), true)?;
    exchange_top(m, 0x37_2551)?;
    m.farith(0x37_2553, 0x048, arith::MUL, q.wrapping_add(12))?;
    m.fst(0x37_2556, 0x15c, m.sp(16), true)?;
    m.farith(0x37_255a, 0x048, arith::MUL, q.wrapping_add(12))?;
    m.fld(0x37_255d, 0x144, m.sp(32))?;
    m.farith(0x37_2561, 0x048, arith::MUL, q.wrapping_add(12))?;
    m.test(0);
    m.c.eax = 0;

    // First column: [1 - (2ZZ + 2YY), 2XY + 2ZW, 2XZ - 2YW, 0].
    m.fld(0x37_2566, 0x144, m.sp(4))?;
    m.farith(0x37_256a, 0x044, arith::ADD, m.sp(20))?;
    m.farith(0x37_256e, 0x02d, arith::SUBR, ONE)?;
    m.fst(0x37_2574, 0x119, out, true)?;
    m.fld(0x37_2576, 0x104, m.sp(0))?;
    m.freg(0x37_2579, 0x0c1, arith::ADD, 0, 1)?;
    m.fst(0x37_257b, 0x159, out.wrapping_add(4), true)?;
    m.fld(0x37_257e, 0x144, m.sp(8))?;
    m.freg(0x37_2582, 0x0e2, arith::SUB, 0, 2)?;
    m.fst(0x37_2584, 0x159, out.wrapping_add(8), true)?;
    m.w32(0x37_2587, out.wrapping_add(12), 0)?;

    // Second column: [2XY - 2ZW, 1 - (2ZZ + 2XX), 2XW + 2YZ, 0].
    m.fld(0x37_258a, 0x104, m.sp(0))?;
    m.freg(0x37_258d, 0x0e1, arith::SUB, 0, 1)?;
    m.fst(0x37_258f, 0x159, out.wrapping_add(16), true)?;
    m.fdrop(0x37_2592)?;
    m.fld(0x37_2594, 0x144, m.sp(4))?;
    m.farith(0x37_2598, 0x044, arith::ADD, m.sp(24))?;
    m.farith(0x37_259c, 0x02d, arith::SUBR, ONE)?;
    m.fst(0x37_25a2, 0x159, out.wrapping_add(20), true)?;
    m.fld(0x37_25a5, 0x144, m.sp(16))?;
    m.farith(0x37_25a9, 0x044, arith::ADD, m.sp(12))?;
    m.fst(0x37_25ad, 0x159, out.wrapping_add(24), true)?;
    m.w32(0x37_25b0, out.wrapping_add(28), 0)?;

    // Third column: [2YW + 2XZ, 2YZ - 2XW, 1 - (2YY + 2XX), 0].
    m.farith(0x37_25b3, 0x044, arith::ADD, m.sp(8))?;
    m.fst(0x37_25b7, 0x159, out.wrapping_add(32), true)?;
    m.fld(0x37_25ba, 0x144, m.sp(12))?;
    m.farith(0x37_25be, 0x064, arith::SUB, m.sp(16))?;
    m.fst(0x37_25c2, 0x159, out.wrapping_add(36), true)?;
    m.fld(0x37_25c5, 0x144, m.sp(20))?;
    m.farith(0x37_25c9, 0x044, arith::ADD, m.sp(24))?;
    m.farith(0x37_25cd, 0x02d, arith::SUBR, ONE)?;
    m.fst(0x37_25d3, 0x159, out.wrapping_add(40), true)?;
    m.w32(0x37_25d6, out.wrapping_add(44), 0)?;
    m.c.esp = m.add(m.c.esp, 28);
    m.ret(0x37_25dc, 4)
}

/// Evaluate the angle cubic in the smaller over the larger magnitude, with
/// the image's additive guard on the denominator.
fn angle_cubic(m: &mut M, pc: u32) -> R {
    m.farith(pc, 0x005, arith::ADD, 0x43_e50c)?;
    m.freg(pc + 6, 0x6f9, arith::DIV | ARITH_POP, 1, 0)?;
    m.fld_top(pc + 8)?;
    m.fmul_next(pc + 10)?;
    m.fld(pc + 12, 0x105, 0x43_e518)?;
    m.fmul_next(pc + 18)?;
    m.freg(pc + 20, 0x0ea, arith::SUBR, 0, 2)?;
    exchange_top(m, pc + 22)?;
    m.freg(pc + 24, 0x0ca, arith::MUL, 0, 2)?;
    m.farith(pc + 26, 0x00d, arith::MUL, 0x43_e514)?;
    m.freg(pc + 32, 0x6e9, arith::SUB | ARITH_POP, 1, 0)
}

pub(super) fn atan2_approximation(m: &mut M, _: u32) -> Step {
    m.fld(0x37_25e0, 0x144, m.sp(4))?;
    m.funary(0x37_25e4, 0x1e1, unary::ABS)?;
    m.fld(0x37_25e6, 0x144, m.sp(8))?;
    m.funary(0x37_25ea, 0x1e1, unary::ABS)?;
    m.fld_st(0x37_25ec, 1)?;
    m.fcomp_next(0x37_25ee)?;

    if m.status_parity(0x41) {
        exchange_top(m, 0x37_261b)?;
        angle_cubic(m, 0x37_261d)?;
        m.farith(0x37_263f, 0x02d, arith::SUBR, 0x41_23ec)?;
    } else {
        angle_cubic(m, 0x37_25f7)?;
    }

    // Reconstruct the quadrant and sign from the original arguments.
    let code = fp::st_st(&mut m.c.x87, 1, true);
    m.mark(0x37_2645, 0x5d9, None, code)?;
    m.fld(0x37_2647, 0x144, m.sp(8))?;
    m.fcomp(0x37_264b, 0x01d, ZERO)?;
    if !m.status_parity(5) {
        m.farith(0x37_2658, 0x02d, arith::SUBR, 0x43_e510)?;
    }
    m.fld(0x37_265e, 0x144, m.sp(4))?;
    m.fcomp(0x37_2662, 0x01d, ZERO)?;
    if !m.status_parity(5) {
        m.funary(0x37_266f, 0x1e0, unary::CHS)?;
    }
    m.ret(0x37_2671, 0)
}
