//! hkMatrix3 operations on three packed columns.

use super::{MATRIX_MUL, MATRIX_MUL_INVERSE, rotate_columns};
use crate::shape_math::{M, Step};

pub(super) fn transpose(m: &mut M, _: u32) -> Step {
    let dst = m.c.ecx;
    let src = m.stack(0x2d_a7a0, 4)?;
    m.c.eax = src;

    // Copy the diagonal, zero the three padding lanes, then exchange the
    // off-diagonal entries in the order the caller can observe.
    for (read, write, offset) in [
        (0x2d_a7a4, 0x2d_a7a6, 0),
        (0x2d_a7a8, 0x2d_a7ab, 20),
        (0x2d_a7ae, 0x2d_a7b1, 40),
    ] {
        m.c.edx = m.r32(read, src.wrapping_add(offset))?;
        m.w32(write, dst.wrapping_add(offset), m.c.edx)?;
    }
    m.test(0);
    m.c.edx = 0;
    for (write, offset) in [(0x2d_a7b6, 12), (0x2d_a7b9, 28), (0x2d_a7bc, 44)] {
        m.w32(write, dst.wrapping_add(offset), 0)?;
    }
    for (read, write, from, to) in [
        (0x2d_a7bf, 0x2d_a7c2, 16, 4),
        (0x2d_a7c5, 0x2d_a7c8, 4, 16),
        (0x2d_a7cb, 0x2d_a7ce, 32, 8),
        (0x2d_a7d1, 0x2d_a7d4, 8, 32),
        (0x2d_a7d7, 0x2d_a7da, 36, 24),
    ] {
        m.c.edx = m.r32(read, src.wrapping_add(from))?;
        m.w32(write, dst.wrapping_add(to), m.c.edx)?;
    }
    m.c.eax = m.r32(0x2d_a7dd, src.wrapping_add(24))?;
    m.w32(0x2d_a7e0, dst.wrapping_add(36), m.c.eax)?;
    m.ret(0x2d_a7e3, 4)
}

pub(super) fn approximately_equal(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_a7f0)?;
    m.c.esp = m.sub(m.c.esp, 16);
    m.c.eax = m.arg(0x2d_a7f9, 16)?;
    let lhs = m.c.ecx;
    m.load_ps(0x2d_a7fc, 3, lhs)?;
    m.load_ps(0x2d_a7ff, 1, 0x45_5940)?;
    let tolerance = m.sp(12);
    m.w32(0x2d_a806, tolerance, m.c.eax)?;
    let rhs = m.arg(0x2d_a80a, 12)?;
    m.c.eax = rhs;
    m.load_ps(0x2d_a80d, 2, rhs)?;
    m.load_ss(0x2d_a810, 0, tolerance)?;
    m.subps(0x2d_a816, 3, 2)?;
    m.shufps(0, 0, 0);

    // Check just the XYZ lanes. The first failing column determines which
    // comparisons have executed and which mask register the caller sees.
    let mut equal = true;
    for (column, abs, cmp) in [
        (0, 0x2d_a81d, 0x2d_a823),
        (1, 0x2d_a83a, 0x2d_a840),
        (2, 0x2d_a857, 0x2d_a85a),
    ] {
        if column != 0 {
            let load = abs - 11;
            m.load_ps(load, 2, rhs.wrapping_add(column * 16))?;
            m.load_ps(load + 4, 3, lhs.wrapping_add(column * 16))?;
            m.subps(abs - 3, 3, 2)?;
        }
        m.andps(3, m.x(1));
        let mask_register = if column == 2 {
            0
        } else {
            m.movaps(2, 0);
            2
        };
        m.cmpltps(cmp, mask_register, 3)?;
        let mask = m.movmskps(mask_register);
        if column == 2 {
            m.c.eax = mask;
        } else {
            m.c.edx = mask;
        }
        if m.test8(mask as u8 & 7) {
            equal = false;
            break;
        }
    }

    if equal {
        m.c.eax = m.arg(0x2d_a865, 8)?;
        m.c.ecx = (m.c.ecx & !0xff) | 1;
        m.w8(0x2d_a86a, m.c.eax, 1)?;
        m.leave(0x2d_a86c, 12)
    } else {
        m.c.eax = m.arg(0x2d_a872, 8)?;
        m.test8(0);
        m.c.ecx &= !0xff;
        m.w8(0x2d_a877, m.c.eax, 0)?;
        m.leave(0x2d_a879, 12)
    }
}

pub(super) fn add(m: &mut M, _: u32) -> Step {
    m.push(0x2d_a880, m.c.ebp)?;
    m.c.ebp = m.c.esp;
    m.c.eax = m.arg(0x2d_a883, 8)?;
    for (offset, rhs, lhs, add, write) in [
        (0, 0x2d_a886, 0x2d_a889, 0x2d_a88c, 0x2d_a88f),
        (16, 0x2d_a892, 0x2d_a896, 0x2d_a89a, 0x2d_a89d),
        (32, 0x2d_a8a1, 0x2d_a8a5, 0x2d_a8a9, 0x2d_a8af),
    ] {
        m.load_ps(rhs, 0, m.c.eax.wrapping_add(offset))?;
        m.load_ps(lhs, 1, m.c.ecx.wrapping_add(offset))?;
        m.addps(add, 1, 0)?;
        if offset == 32 {
            m.c.esp = m.and(m.c.esp, !15);
        }
        m.store_ps(write, 1, m.c.ecx.wrapping_add(offset))?;
    }
    m.leave(0x2d_a8b3, 4)
}

pub(super) fn multiply(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_a8c0)?;
    m.c.esp = m.sub(m.c.esp, 12);
    m.c.eax = m.arg(0x2d_a8c9, 12)?;
    m.c.edx = m.arg(0x2d_a8cc, 8)?;
    m.push(0x2d_a8cf, m.c.esi)?;
    m.c.ecx = m.sub(m.c.ecx, m.c.eax);
    m.c.esi = 3;
    for _ in 0..3 {
        m.load_ps(0x2d_a8e0, 0, m.c.eax)?;
        rotate_columns(m, 0x2d_a8e3, m.c.edx)?;
        m.store_ps(0x2d_a912, 0, m.c.ecx.wrapping_add(m.c.eax))?;
        m.c.eax = m.add(m.c.eax, 16);
        m.c.esi = m.dec(m.c.esi);
    }
    m.c.esi = m.pop(0x2d_a91c)?;
    m.leave(0x2d_a91d, 8)
}

pub(super) fn multiply_inverse(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_a992 {
        return m.leave(pc, 8);
    }

    // Copy the right operand to aligned stack storage and transpose its
    // off-diagonal elements before multiplying. The float round-trips go
    // through x87, as in the two-stage retail operation.
    m.frame(0x2d_a930)?;
    m.c.esp = m.sub(m.c.esp, 48);
    m.c.eax = m.arg(0x2d_a939, 12)?;
    m.load_ps(0x2d_a93c, 0, m.c.eax)?;
    m.store_ps(0x2d_a93f, 0, m.sp(0))?;
    m.load_ps(0x2d_a943, 0, m.c.eax.wrapping_add(16))?;
    m.c.edx = m.stack(0x2d_a947, 8)?;
    m.store_ps(0x2d_a94b, 0, m.sp(16))?;
    m.fld(0x2d_a950, 0x144, m.sp(16))?;
    m.load_ps(0x2d_a954, 0, m.c.eax.wrapping_add(32))?;
    m.c.eax = m.stack(0x2d_a958, 4)?;
    m.fst(0x2d_a95c, 0x15c, m.sp(4), true)?;
    m.store_ps(0x2d_a960, 0, m.sp(32))?;
    m.fld(0x2d_a965, 0x144, m.sp(32))?;
    m.w32(0x2d_a969, m.sp(16), m.c.eax)?;
    m.fst(0x2d_a96d, 0x15c, m.sp(8), true)?;
    m.c.eax = m.stack(0x2d_a971, 24)?;
    m.fld(0x2d_a975, 0x144, m.sp(36))?;
    m.w32(0x2d_a979, m.sp(32), m.c.edx)?;
    m.fst(0x2d_a97d, 0x15c, m.sp(24), true)?;
    m.c.edx = m.c.esp;
    m.w32(0x2d_a984, m.sp(36), m.c.eax)?;
    m.c.eax = m.arg(0x2d_a988, 8)?;
    m.push(0x2d_a98b, m.c.edx)?;
    m.push(0x2d_a98c, m.c.eax)?;
    m.call(0x2d_a98d, MATRIX_MUL, 0x2d_a992)
}

pub(super) fn change_basis(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_a9a0 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 56);
            m.push(0x2d_a9a9, m.c.esi)?;
            m.push(0x2d_a9aa, m.c.edi)?;
            m.c.edi = m.arg(0x2d_a9ab, 8)?;
            m.c.esi = m.c.ecx;
            m.push(0x2d_a9b0, m.c.edi)?;
            m.push(0x2d_a9b1, m.c.esi)?;
            m.c.ecx = m.sp(24);
            m.call(0x2d_a9b6, MATRIX_MUL_INVERSE, 0x2d_a9bb)
        }
        0x2d_a9bb => {
            m.c.eax = m.sp(16);
            m.push(0x2d_a9bf, m.c.eax)?;
            m.push(0x2d_a9c0, m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call(0x2d_a9c3, MATRIX_MUL, 0x2d_a9c8)
        }
        0x2d_a9c8 => {
            m.c.edi = m.pop(pc)?;
            m.c.esi = m.pop(0x2d_a9c9)?;
            m.leave(0x2d_a9ca, 4)
        }
        _ => unreachable!("change-basis entry {pc:#x}"),
    }
}
