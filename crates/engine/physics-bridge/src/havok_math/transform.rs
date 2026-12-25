//! Transform composition, inverse composition and vector operations. The
//! affine representation extends hkMatrix3 with a translation column.

use super::{MATRIX_TRANSPOSE, TRANSFORM_MUL, rotate_columns};
use crate::shape_math::{M, Step};

pub(super) fn inverse(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_a3f0 {
        m.frame(pc)?;
        m.c.esp = m.sub(m.c.esp, 8);
        m.push(0x2d_a3f9, m.c.esi)?;
        m.push(0x2d_a3fa, m.c.edi)?;
        m.c.edi = m.arg(0x2d_a3fb, 8)?;
        m.push(0x2d_a3fe, m.c.edi)?;
        m.c.esi = m.c.ecx;
        return m.call(0x2d_a401, MATRIX_TRANSPOSE, 0x2d_a406);
    }

    // -transpose(R) * translation, after the callee transposes R.
    let output = m.c.esi;
    m.load_ps(0x2d_a406, 1, 0x41_24a0)?;
    m.load_ps(0x2d_a40d, 0, m.c.edi.wrapping_add(48))?;
    m.load_ps(0x2d_a411, 2, output.wrapping_add(32))?;
    m.load_ps(0x2d_a415, 3, output.wrapping_add(16))?;
    m.xorps(0, m.x(1));
    m.pick(1, 0, 0xaa);
    m.mulps(0x2d_a423, 2, 1)?;
    m.pick(1, 0, 0x55);
    m.mulps(0x2d_a42d, 3, 1)?;
    m.pick(1, 0, 0);
    m.load_ps(0x2d_a437, 0, output)?;
    m.mulps(0x2d_a43a, 0, 1)?;
    m.addps(0x2d_a43d, 0, 3)?;
    m.addps(0x2d_a440, 0, 2)?;
    m.c.edi = m.pop(0x2d_a443)?;
    m.store_ps(0x2d_a444, 0, output.wrapping_add(48))?;
    m.c.esi = m.pop(0x2d_a448)?;
    m.leave(0x2d_a449, 4)
}

pub(super) fn multiply(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_a450)?;
    m.c.esp = m.sub(m.c.esp, 8);
    m.c.eax = m.arg(0x2d_a459, 12)?;
    m.c.edx = m.arg(0x2d_a45c, 8)?;
    m.push(0x2d_a45f, m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.push(0x2d_a462, m.c.edi)?;
    m.c.esi = m.sub(m.c.esi, m.c.eax);
    m.c.edi = 4;
    for _ in 0..4 {
        m.load_ps(0x2d_a470, 0, m.c.eax)?;
        rotate_columns(m, 0x2d_a473, m.c.edx)?;
        m.store_ps(0x2d_a4a2, 0, m.c.esi.wrapping_add(m.c.eax))?;
        m.c.eax = m.add(m.c.eax, 16);
        m.c.edi = m.dec(m.c.edi);
    }

    m.load_ps(0x2d_a4ac, 0, m.c.edx.wrapping_add(48))?;
    let translation = m.c.ecx.wrapping_add(48);
    m.load_ps(0x2d_a4b0, 1, translation)?;
    m.c.edi = m.pop(0x2d_a4b4)?;
    m.addps(0x2d_a4b5, 1, 0)?;
    m.store_ps(0x2d_a4b8, 1, translation)?;
    m.c.esi = m.pop(0x2d_a4bc)?;
    m.leave(0x2d_a4bd, 8)
}

pub(super) fn inverse_multiply(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_a4d0)?;
    m.c.esp = m.sub(m.c.esp, 8);
    m.c.edx = m.arg(0x2d_a4d9, 8)?;
    let lhs = m.c.edx;
    // Form the columns of the inverse rotation.
    m.load_ps(0x2d_a4dc, 2, lhs.wrapping_add(32))?;
    m.load_ps(0x2d_a4e0, 1, lhs)?;
    m.load_ps(0x2d_a4e3, 3, lhs.wrapping_add(16))?;
    m.c.eax = m.arg(0x2d_a4e7, 12)?;
    m.movaps(0, 1);
    m.shufps(0, 3, 0x44);
    m.shufps(1, 3, 0xee);
    m.pick(3, 2, 0x44);
    m.movaps(4, 0);
    m.push(0x2d_a4ff, m.c.esi)?;
    m.shufps(4, 3, 0x88);
    m.shufps(0, 3, 0xdd);
    m.pick(3, 2, 0xee);
    m.c.esi = m.c.ecx;
    m.push(0x2d_a511, m.c.edi)?;
    m.shufps(1, 3, 0x88);
    m.movaps(2, 1);
    m.c.esi = m.sub(m.c.esi, m.c.eax);
    m.c.edi = 4;
    for _ in 0..4 {
        m.load_ps(0x2d_a520, 1, m.c.eax)?;
        m.pick(3, 1, 0xaa);
        m.movaps(5, 2);
        m.mulps(0x2d_a52d, 5, 3)?;
        m.pick(3, 1, 0x55);
        m.movaps(6, 0);
        m.mulps(0x2d_a53a, 6, 3)?;
        m.pick(3, 1, 0);
        m.movaps(1, 4);
        m.mulps(0x2d_a547, 1, 3)?;
        m.addps(0x2d_a54a, 1, 6)?;
        m.addps(0x2d_a54d, 1, 5)?;
        m.store_ps(0x2d_a550, 1, m.c.esi.wrapping_add(m.c.eax))?;
        m.c.eax = m.add(m.c.eax, 16);
        m.c.edi = m.dec(m.c.edi);
    }

    // Subtract the left operand's translation in the inverse basis. Reload
    // the left columns here so a destination that aliases lhs sees the
    // same updated memory as the original.
    m.load_ps(0x2d_a55a, 3, lhs.wrapping_add(32))?;
    m.load_ps(0x2d_a55e, 1, lhs.wrapping_add(48))?;
    m.load_ps(0x2d_a562, 2, lhs)?;
    m.load_ps(0x2d_a565, 5, lhs.wrapping_add(16))?;
    m.pick(4, 3, 0x44);
    m.movaps(7, 3);
    m.movaps(0, 2);
    m.shufps(0, 5, 0x44);
    m.shufps(7, 3, 0xee);
    m.shufps(2, 5, 0xee);
    m.movaps(5, 0);
    m.pick(3, 1, 0x55);
    m.shufps(5, 4, 0xdd);
    m.mulps(0x2d_a590, 5, 3)?;
    m.movaps(3, 1);
    m.movaps(6, 1);
    m.shufps(3, 1, 0);
    m.shufps(0, 4, 0x88);
    m.shufps(6, 1, 0xaa);
    let translation = m.c.ecx.wrapping_add(48);
    m.load_ps(0x2d_a5a5, 1, translation)?;
    m.mulps(0x2d_a5a9, 0, 3)?;
    m.shufps(2, 7, 0x88);
    m.mulps(0x2d_a5b0, 2, 6)?;
    m.addps(0x2d_a5b3, 0, 5)?;
    m.addps(0x2d_a5b6, 0, 2)?;
    m.c.edi = m.pop(0x2d_a5b9)?;
    m.subps(0x2d_a5ba, 1, 0)?;
    m.store_ps(0x2d_a5bd, 1, translation)?;
    m.c.esi = m.pop(0x2d_a5c1)?;
    m.leave(0x2d_a5c2, 8)
}

pub(super) fn multiply_in_place(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_a609 {
        return m.leave(pc, 4);
    }

    // The left operand is the destination. Copy its four columns into
    // aligned stack storage before invoking setMul.
    m.frame(0x2d_a5d0)?;
    m.c.esp = m.sub(m.c.esp, 64);
    let left = m.c.ecx;
    m.load_ps(0x2d_a5d9, 0, left)?;
    m.c.eax = m.arg(0x2d_a5dc, 8)?;
    m.store_ps(0x2d_a5df, 0, m.sp(0))?;
    m.load_ps(0x2d_a5e3, 0, left.wrapping_add(16))?;
    m.store_ps(0x2d_a5e7, 0, m.sp(16))?;
    m.load_ps(0x2d_a5ec, 0, left.wrapping_add(32))?;
    m.push(0x2d_a5f0, m.c.eax)?;
    m.c.edx = m.sp(4);
    m.store_ps(0x2d_a5f5, 0, m.sp(36))?;
    m.load_ps(0x2d_a5fa, 0, left.wrapping_add(48))?;
    m.push(0x2d_a5fe, m.c.edx)?;
    m.store_ps(0x2d_a5ff, 0, m.sp(56))?;
    m.call(0x2d_a604, TRANSFORM_MUL, 0x2d_a609)
}

pub(super) fn position(m: &mut M, _: u32) -> Step {
    m.push(0x2d_a610, m.c.ebp)?;
    m.c.ebp = m.c.esp;
    m.c.eax = m.arg(0x2d_a613, 12)?;
    m.load_ps(0x2d_a616, 0, m.c.eax)?;
    m.c.eax = m.arg(0x2d_a619, 8)?;
    let basis = m.c.eax;
    m.load_ps(0x2d_a61c, 1, basis.wrapping_add(48))?;
    m.load_ps(0x2d_a620, 3, basis.wrapping_add(32))?;
    m.pick(2, 0, 0xaa);
    m.mulps(0x2d_a62b, 3, 2)?;
    m.load_ps(0x2d_a62e, 2, basis.wrapping_add(16))?;
    m.addps(0x2d_a632, 3, 1)?;
    m.pick(1, 0, 0x55);
    m.mulps(0x2d_a63c, 2, 1)?;
    m.pick(1, 0, 0);
    m.load_ps(0x2d_a646, 0, basis)?;
    m.mulps(0x2d_a649, 0, 1)?;
    m.addps(0x2d_a64c, 0, 2)?;
    m.addps(0x2d_a64f, 0, 3)?;
    m.c.esp = m.and(m.c.esp, !15);
    m.store_ps(0x2d_a655, 0, m.c.ecx)?;
    m.leave(0x2d_a658, 8)
}

pub(super) fn inverse_position(m: &mut M, _: u32) -> Step {
    m.frame(0x2d_a660)?;
    m.c.eax = m.arg(0x2d_a666, 8)?;
    let basis = m.c.eax;
    m.load_ps(0x2d_a669, 3, basis.wrapping_add(32))?;
    m.load_ps(0x2d_a66d, 1, basis.wrapping_add(48))?;
    m.c.edx = m.arg(0x2d_a671, 12)?;
    m.load_ps(0x2d_a674, 0, m.c.edx)?;
    m.load_ps(0x2d_a677, 2, basis)?;
    m.load_ps(0x2d_a67a, 5, basis.wrapping_add(16))?;
    m.subps(0x2d_a67e, 0, 1)?;

    // Multiply the shifted vector by the transposed rotation.
    m.pick(4, 3, 0x44);
    m.movaps(7, 3);
    m.movaps(1, 2);
    m.shufps(1, 5, 0x44);
    m.shufps(7, 3, 0xee);
    m.shufps(2, 5, 0xee);
    m.movaps(5, 1);
    m.pick(3, 0, 0x55);
    m.shufps(5, 4, 0xdd);
    m.mulps(0x2d_a6a8, 5, 3)?;
    m.shufps(1, 4, 0x88);
    m.movaps(3, 0);
    m.movaps(6, 0);
    m.shufps(3, 0, 0);
    m.mulps(0x2d_a6b9, 1, 3)?;
    m.shufps(6, 0, 0xaa);
    m.shufps(2, 7, 0x88);
    m.mulps(0x2d_a6c4, 2, 6)?;
    m.addps(0x2d_a6c7, 1, 5)?;
    m.addps(0x2d_a6ca, 1, 2)?;
    m.store_ps(0x2d_a6cd, 1, m.c.ecx)?;
    m.leave(0x2d_a6d0, 8)
}

pub(super) fn direction(m: &mut M, _: u32) -> Step {
    m.push(0x2d_a6e0, m.c.ebp)?;
    m.c.ebp = m.c.esp;
    m.c.eax = m.arg(0x2d_a6e3, 12)?;
    m.load_ps(0x2d_a6e6, 0, m.c.eax)?;
    m.c.eax = m.arg(0x2d_a6e9, 8)?;
    rotate_columns(m, 0x2d_a6ec, m.c.eax)?;
    m.c.esp = m.and(m.c.esp, !15);
    m.store_ps(0x2d_a71e, 0, m.c.ecx)?;
    m.leave(0x2d_a721, 8)
}
