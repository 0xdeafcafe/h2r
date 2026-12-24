//! `matrix_math`. A matrix is thirteen reals: the scale, the forward, left
//! and up axes, and the position. A 3x3 matrix is the axes alone.

use runtime::{GuestFault, TransferAbi};

use super::cpu::*;

type Exit = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

/// `0x1416c0(ecx = point, eax = out)`: the identity rotation at a point.
pub(super) fn translation(o: &mut Op<'_>) -> Exit {
    o.zero(0);
    o.load(1, ONE, 0)?;
    let out = o.c.eax;
    for (i, r) in [1, 1, 0, 0, 0, 1, 0, 0, 0, 1].into_iter().enumerate() {
        o.store(out, 4 * i as u32, r)?;
    }
    let from = o.c.ecx;
    let v = o.word(from, 0)?;
    o.c.edx = v;
    o.add_to(eax, 0x28);
    let to = o.c.eax;
    o.set(to, 0, v)?;
    o.copy(edx, (from, 4), (to, 4))?;
    o.copy(ecx, (from, 8), (to, 8))?;
    o.ret(0)
}

/// The left axis as `up x forward`, from `xmm2` on: both constructors load
/// and multiply the first product themselves, in their own order.
fn left_axis(o: &mut Op<'_>, forward: u32, up: u32, out: u32) -> Done {
    o.load(2, forward, 8)?;
    o.mulm(2, up, 0)?;
    o.load(3, up, 8)?;
    o.mulm(3, forward, 4)?;
    o.sub(0, 1)?;
    o.load(1, up, 8)?;
    o.mulm(1, forward, 0)?;
    o.sub(1, 2)?;
    o.load(2, forward, 8)?;
    o.mulm(2, up, 4)?;
    o.store(out, 0x18, 0)?;
    o.zero(0);
    o.store(out, 0x14, 1)?;
    o.sub(2, 3)?;
    o.store(out, 0x10, 2)
}

/// `0x141710(ecx = out, edx = forward, eax = up)`.
pub(super) fn rotation_from_vectors(o: &mut Op<'_>) -> Exit {
    o.load(0, ONE, 0)?;
    let out = o.c.ecx;
    o.store(out, 0, 0)?;
    for value in [o.c.ebx, o.c.esi, o.c.edi] {
        o.push(value)?;
    }
    o.c.edi = o.c.edx;
    let from = o.c.edi;
    let v = o.word(from, 0)?;
    o.c.ebx = v;
    o.c.esi = out.wrapping_add(4);
    let axis = o.c.esi;
    o.set(axis, 0, v)?;
    o.copy(ebx, (from, 4), (axis, 4))?;
    o.copy(edi, (from, 8), (axis, 8))?;
    let (forward, up) = (o.c.edx, o.c.eax);
    o.load(0, forward, 4)?;
    o.mulm(0, up, 0)?;
    o.load(1, forward, 0)?;
    o.mulm(1, up, 4)?;
    left_axis(o, forward, up, out)?;
    let v = o.word(up, 0)?;
    o.c.esi = v;
    o.c.edx = out.wrapping_add(0x1c);
    let to = o.c.edx;
    o.set(to, 0, v)?;
    o.copy(esi, (up, 4), (to, 4))?;
    let v = o.word(up, 8)?;
    o.c.eax = v;
    o.c.edi = o.pop()?;
    o.set(to, 8, v)?;
    o.c.esi = o.pop()?;
    for off in [0x28, 0x2c, 0x30] {
        o.store(out, off, 0)?;
    }
    o.c.ebx = o.pop()?;
    o.ret(0)
}

/// `0x1420f0(ecx = forward, eax = up, edx = out, esi = point)`.
pub(super) fn from_point_and_vectors(o: &mut Op<'_>) -> Exit {
    o.load(0, ONE, 0)?;
    let out = o.c.edx;
    o.store(out, 0, 0)?;
    for value in [o.c.ebx, o.c.ebp, o.c.edi] {
        o.push(value)?;
    }
    o.c.ebx = o.c.ecx;
    let from = o.c.ebx;
    let v = o.word(from, 0)?;
    o.c.ebp = v;
    o.c.edi = out.wrapping_add(4);
    let axis = o.c.edi;
    o.set(axis, 0, v)?;
    o.copy(ebp, (from, 4), (axis, 4))?;
    o.copy(ebx, (from, 8), (axis, 8))?;
    let (forward, up) = (o.c.ecx, o.c.eax);
    o.load(0, forward, 4)?;
    o.load(1, forward, 0)?;
    o.mulm(1, up, 4)?;
    o.mulm(0, up, 0)?;
    left_axis(o, forward, up, out)?;
    let v = o.word(up, 0)?;
    o.c.edi = v;
    o.c.ecx = out.wrapping_add(0x1c);
    let to = o.c.ecx;
    o.set(to, 0, v)?;
    o.copy(edi, (up, 4), (to, 4))?;
    o.copy(eax, (up, 8), (to, 8))?;
    o.c.eax = out.wrapping_add(0x28);
    let position = o.c.eax;
    for off in [0, 4, 8] {
        o.store(position, off, 0)?;
    }
    let point = o.c.esi;
    o.copy(ecx, (point, 0), (position, 0))?;
    let v = o.word(point, 4)?;
    o.c.edx = v;
    o.c.edi = o.pop()?;
    o.set(position, 4, v)?;
    let v = o.word(point, 8)?;
    o.c.ecx = v;
    o.c.ebp = o.pop()?;
    o.set(position, 8, v)?;
    o.c.ebx = o.pop()?;
    o.ret(0)
}

/// `0x1421b0(edx = out, ecx = quaternion, esi = point)`.
pub(super) fn from_point_and_quaternion(o: &mut Op<'_>) -> Exit {
    o.c.eax = o.c.edx.wrapping_add(4);
    o.call(0x0014_1e10, 0x0014_21b8)
}

pub(super) fn from_point_and_quaternion_after(o: &mut Op<'_>) -> Exit {
    o.zero(0);
    let out = o.c.edx;
    o.c.eax = out.wrapping_add(0x28);
    let position = o.c.eax;
    o.store(position, 0, 0)?;
    o.store(out, 0x2c, 0)?;
    o.store(out, 0x30, 0)?;
    o.load(0, ONE, 0)?;
    o.store(out, 0, 0)?;
    let point = o.c.esi;
    o.copy(ecx, (point, 0), (position, 0))?;
    o.copy(edx, (point, 4), (position, 4))?;
    o.copy(ecx, (point, 8), (position, 8))?;
    o.ret(0)
}

/// `0x142360(eax = out, esi = matrix)`: rotation, translation and scale.
pub(super) fn to_orientation(o: &mut Op<'_>) -> Exit {
    o.push(o.c.ebx)?;
    o.c.ebx = o.c.eax;
    o.c.ecx = o.c.esi.wrapping_add(4);
    o.call(0x0014_1f60, 0x0014_236b)
}

pub(super) fn to_orientation_after(o: &mut Op<'_>) -> Exit {
    let matrix = o.c.esi;
    o.c.eax = matrix.wrapping_add(0x28);
    let position = o.c.eax;
    let v = o.word(position, 0)?;
    o.c.edx = v;
    o.c.ecx = o.c.ebx.wrapping_add(0x10);
    let to = o.c.ecx;
    o.set(to, 0, v)?;
    o.copy(edx, (position, 4), (to, 4))?;
    o.copy(eax, (position, 8), (to, 8))?;
    let out = o.c.ebx;
    o.copy(ecx, (matrix, 0), (out, 0x1c))?;
    o.c.ebx = o.pop()?;
    o.ret(0)
}

/// `0x141590(ecx = matrix, eax = out)`. A zero scale gives the zero matrix.
pub(super) fn inverse(o: &mut Op<'_>) -> Exit {
    let from = o.c.ecx;
    o.load(0, from, 0)?;
    o.zero(3);
    o.push(o.c.edi)?;
    o.ucomiss(0, o.lane(3))?;
    o.c.edi = o.c.eax;
    let out = o.c.edi;
    if o.equal() {
        o.c.ecx = 13;
        o.c.eax = 0;
        logic_flags(o.c, 0);
        while o.c.ecx != 0 {
            o.set(o.c.edi, 0, 0)?;
            o.c.edi = o.c.edi.wrapping_add(4);
            o.c.ecx -= 1;
        }
        o.c.edi = o.pop()?;
        return o.ret(0);
    }
    o.load(4, from, 0)?;
    o.load(2, ONE, 0)?;
    o.ucomiss(4, o.lane(2))?;
    let unit = o.equal();
    // The negated position, rotated below.
    o.mov(0, 3);
    o.subm(0, from, 0x28)?;
    o.mov(1, 3);
    o.subm(1, from, 0x2c)?;
    o.subm(3, from, 0x30)?;
    if !unit {
        o.div(2, 4)?;
        o.mov(4, 2);
        o.mul(4, 0)?;
        o.mov(0, 4);
        o.mov(4, 2);
        o.store(out, 0, 2)?;
        o.mul(4, 1)?;
        o.mul(2, 3)?;
        o.mov(1, 4);
        o.mov(3, 2);
    } else {
        o.store(out, 0, 2)?;
    }
    o.copy(eax, (from, 4), (out, 4))?;
    let v = o.word(from, 0x14)?;
    o.c.edx = v;
    o.load(5, out, 4)?;
    o.set(out, 0x14, v)?;
    o.copy(eax, (from, 0x24), (out, 0x24))?;
    o.load(2, from, 0x10)?;
    let v = o.word(from, 8)?;
    o.c.edx = v;
    o.store(out, 8, 2)?;
    o.set(out, 0x10, v)?;
    o.load(2, from, 0x1c)?;
    let v = o.word(from, 0xc)?;
    o.c.eax = v;
    o.mul(5, 0)?;
    o.set(out, 0x1c, v)?;
    o.load(4, out, 0x1c)?;
    o.mul(4, 3)?;
    o.add(4, 5)?;
    o.load(5, out, 0x10)?;
    o.store(out, 0xc, 2)?;
    o.load(2, from, 0x20)?;
    let v = o.word(from, 0x18)?;
    o.c.ecx = v;
    o.mul(5, 1)?;
    o.add(4, 5)?;
    o.load(5, out, 8)?;
    o.store(out, 0x28, 4)?;
    o.mul(5, 0)?;
    o.set(out, 0x20, v)?;
    o.load(4, out, 0x20)?;
    o.mul(4, 3)?;
    o.add(4, 5)?;
    o.mov(5, 1);
    o.mulm(5, out, 0x14)?;
    o.add(4, 5)?;
    o.store(out, 0x2c, 4)?;
    o.load(4, out, 0xc)?;
    o.mul(4, 0)?;
    o.load(0, out, 0x24)?;
    o.store(out, 0x18, 2)?;
    o.mul(0, 3)?;
    o.add(4, 0)?;
    o.mul(2, 1)?;
    o.add(4, 2)?;
    o.store(out, 0x30, 4)?;
    o.c.edi = o.pop()?;
    o.ret(0)
}

/// `0x141e10(ecx = quaternion, eax = out)`: the 3x3 rotation of a
/// quaternion of any length.
pub(super) fn rotation_from_quaternion(o: &mut Op<'_>) -> Exit {
    let q = o.c.ecx;
    o.load(3, q, 4)?;
    o.load(2, q, 8)?;
    o.load(0, q, 0xc)?;
    o.load(1, q, 0)?;
    o.mov(4, 3);
    o.mul(4, 3)?;
    o.mov(3, 2);
    o.mul(1, 1)?;
    o.mul(3, 2)?;
    o.add(1, 4)?;
    o.mov(2, 0);
    o.add(1, 3)?;
    o.mul(2, 0)?;
    o.sub_from(esp, 0xc);
    o.add(1, 2)?;
    if o.above(1, o.word(EPSILON, 0)?)? {
        o.load(0, TWO, 0)?;
        o.div(0, 1)?;
    } else {
        o.zero(0);
    }
    let (out, sp) = (o.c.eax, o.c.esp);
    o.load(1, q, 0)?;
    o.load(4, q, 4)?;
    o.load(3, q, 4)?;
    o.load(7, ONE, 0)?;
    o.mul(1, 0)?;
    o.mul(4, 0)?;
    o.mulm(0, q, 8)?;
    o.mov(2, 0);
    o.mulm(2, q, 0xc)?;
    o.mov(5, 1);
    o.mulm(5, q, 0xc)?;
    o.store(sp, 4, 2)?;
    o.load(2, q, 0)?;
    o.mul(2, 1)?;
    o.load(1, q, 0)?;
    o.mul(1, 4)?;
    o.store(sp, 0, 2)?;
    o.load(2, q, 0)?;
    o.mul(2, 0)?;
    o.mul(3, 4)?;
    o.mov(6, 4);
    o.load(4, q, 4)?;
    o.mulm(6, q, 0xc)?;
    o.mul(4, 0)?;
    o.mulm(0, q, 8)?;
    o.store(sp, 8, 0)?;
    o.add(0, 3)?;
    o.addm(3, sp, 0)?;
    o.sub(7, 0)?;
    o.load(0, sp, 4)?;
    o.store(out, 0, 7)?;
    o.mov(7, 1);
    o.sub(7, 0)?;
    o.add(1, 0)?;
    o.load(0, ONE, 0)?;
    o.store(out, 0xc, 7)?;
    o.store(out, 4, 1)?;
    o.load(1, sp, 8)?;
    o.addm(1, sp, 0)?;
    o.mov(7, 2);
    o.add(7, 6)?;
    o.store(out, 0x18, 7)?;
    o.mov(7, 0);
    o.sub(7, 1)?;
    o.mov(1, 4);
    o.sub(1, 5)?;
    o.sub(2, 6)?;
    o.add(4, 5)?;
    o.sub(0, 3)?;
    for (off, r) in [(0x10, 7), (0x1c, 1), (8, 2), (0x14, 4), (0x20, 0)] {
        o.store(out, off, r)?;
    }
    o.add_to(esp, 0xc);
    o.ret(0)
}

/// The point or vector in `xmm0..2`, scaled by `xmm3` when the scale is not
/// one, rotated and, for a point, translated.
fn transform(o: &mut Op<'_>, scaled: bool, translate: bool) -> Done {
    let (matrix, out) = (o.c.ecx, o.c.edx);
    if scaled {
        o.mul(3, 0)?;
        o.mov(0, 3);
        o.load(3, matrix, 0)?;
        o.mul(3, 1)?;
        o.mov(1, 3);
        o.load(3, matrix, 0)?;
        o.mul(3, 2)?;
        o.mov(2, 3);
    }
    for (row, to, position) in [(4, 0, 0x28), (8, 4, 0x2c)] {
        // The up, left and forward axes' component for this output.
        o.load(3, matrix, row + 0x18)?;
        o.load(4, matrix, row + 0xc)?;
        o.mul(3, 2)?;
        o.mul(4, 1)?;
        o.add(3, 4)?;
        o.load(4, matrix, row)?;
        o.mul(4, 0)?;
        o.add(3, 4)?;
        if translate {
            o.addm(3, matrix, position)?;
        }
        o.store(out, to, 3)?;
    }
    o.load(3, matrix, 0x24)?;
    o.mul(3, 2)?;
    o.load(2, matrix, 0x18)?;
    o.mul(2, 1)?;
    o.load(1, matrix, 0xc)?;
    o.add(3, 2)?;
    o.mul(1, 0)?;
    o.add(3, 1)?;
    if translate {
        o.addm(3, matrix, 0x30)?;
    }
    o.store(out, 8, 3)?;
    o.c.eax = out;
    Ok(())
}

/// Load the scale and the argument at `eax`; whether the scale is not one.
fn scale_and_argument(o: &mut Op<'_>) -> Result<bool, GuestFault> {
    let (matrix, from) = (o.c.ecx, o.c.eax);
    o.load(3, matrix, 0)?;
    o.ucomiss(3, o.word(ONE, 0)?)?;
    o.load(0, from, 0)?;
    o.load(1, from, 4)?;
    o.load(2, from, 8)?;
    Ok(!o.equal())
}

/// `0x142570(matrix, eax = point, edx = out)`.
pub(super) fn transform_point(o: &mut Op<'_>) -> Exit {
    o.c.ecx = o.word(o.c.esp, 4)?;
    let scaled = scale_and_argument(o)?;
    transform(o, scaled, true)?;
    o.ret(4)
}

/// `0x142640(ecx = matrix, eax = vector, edx = out)`.
pub(super) fn transform_vector(o: &mut Op<'_>) -> Exit {
    let scaled = scale_and_argument(o)?;
    transform(o, scaled, false)?;
    o.ret(0)
}

/// `0x142700(ecx = matrix, esi = point, edx = out)`.
pub(super) fn inverse_transform_point(o: &mut Op<'_>) -> Exit {
    let (matrix, point, out) = (o.c.ecx, o.c.esi, o.c.edx);
    o.load(1, matrix, 0)?;
    o.zero(0);
    o.ucomiss(1, o.lane(0))?;
    if o.equal() {
        for off in [0, 4, 8] {
            o.store(out, off, 0)?;
        }
        o.c.eax = out;
        return o.ret(0);
    }
    o.load(4, matrix, 0)?;
    o.load(3, ONE, 0)?;
    for (r, off) in [(0, 0), (1, 4), (2, 8)] {
        o.load(r, point, off)?;
    }
    for (r, off) in [(0, 0x28), (1, 0x2c), (2, 0x30)] {
        o.subm(r, matrix, off)?;
    }
    o.ucomiss(4, o.lane(3))?;
    if !o.equal() {
        o.div(3, 4)?;
        o.mov(4, 3);
        o.mul(4, 0)?;
        o.mov(0, 4);
        o.mov(4, 3);
        o.mul(4, 1)?;
        o.mul(3, 2)?;
        o.mov(1, 4);
        o.mov(2, 3);
    }
    for (axis, to) in [(4, 0), (0x10, 4)] {
        o.load(3, matrix, axis + 8)?;
        o.load(4, matrix, axis + 4)?;
        o.mul(3, 2)?;
        o.mul(4, 1)?;
        o.add(3, 4)?;
        o.load(4, matrix, axis)?;
        o.mul(4, 0)?;
        o.add(3, 4)?;
        o.store(out, to, 3)?;
    }
    o.load(3, matrix, 0x24)?;
    o.mul(3, 2)?;
    o.load(2, matrix, 0x20)?;
    o.mul(2, 1)?;
    o.load(1, matrix, 0x1c)?;
    o.add(3, 2)?;
    o.mul(1, 0)?;
    o.add(3, 1)?;
    o.store(out, 8, 3)?;
    o.c.eax = out;
    o.ret(0)
}

/// Divide the vector in `xmm1..3` by the scale in `xmm4`, when it is not
/// the one in `xmm0`, and rotate it by the inverse rotation into `out`.
fn inverse_rotate(o: &mut Op<'_>, out: u32) -> Done {
    let matrix = o.c.ecx;
    o.ucomiss(4, o.lane(0))?;
    if !o.equal() {
        o.div(0, 4)?;
        o.mov(4, 0);
        o.mul(4, 1)?;
        o.mov(1, 4);
        o.mov(4, 0);
        o.mul(4, 2)?;
        o.mul(0, 3)?;
        o.mov(2, 4);
        o.mov(3, 0);
    }
    for (axis, to) in [(4, 0), (0x10, 4)] {
        o.load(0, matrix, axis + 8)?;
        o.load(4, matrix, axis + 4)?;
        o.mul(0, 3)?;
        o.mul(4, 2)?;
        o.add(0, 4)?;
        o.load(4, matrix, axis)?;
        o.mul(4, 1)?;
        o.add(0, 4)?;
        o.store(out, to, 0)?;
    }
    o.load(0, matrix, 0x24)?;
    o.mul(0, 3)?;
    o.load(3, matrix, 0x20)?;
    o.mul(3, 2)?;
    o.load(2, matrix, 0x1c)?;
    o.add(0, 3)?;
    o.mul(2, 1)?;
    o.add(0, 2)?;
    o.store(out, 8, 0)
}

/// `0x1427f0(ecx = matrix, eax = vector, edx = out)`.
pub(super) fn inverse_transform_vector(o: &mut Op<'_>) -> Exit {
    let (matrix, from, out) = (o.c.ecx, o.c.eax, o.c.edx);
    o.load(4, matrix, 0)?;
    o.load(0, ONE, 0)?;
    for (r, off) in [(1, 0), (2, 4), (3, 8)] {
        o.load(r, from, off)?;
    }
    inverse_rotate(o, out)?;
    o.c.eax = out;
    o.ret(0)
}

/// `0x1428b0(ecx = matrix, edx = plane, esi = out)`: a plane is its normal
/// and distance. A zero scale leaves the distance zero.
pub(super) fn inverse_transform_plane(o: &mut Op<'_>) -> Exit {
    let (matrix, plane, out) = (o.c.ecx, o.c.edx, o.c.esi);
    o.load(0, matrix, 0)?;
    o.zero(1);
    o.ucomiss(0, o.lane(1))?;
    o.load(0, ONE, 0)?;
    // A zero scale stores the zero distance; a divided one is stored again.
    let store = if !o.equal() {
        o.load(2, matrix, 0x30)?;
        o.mulm(2, plane, 8)?;
        o.load(1, matrix, 0x2c)?;
        o.mulm(1, plane, 4)?;
        o.add(2, 1)?;
        o.load(1, matrix, 0x28)?;
        o.mulm(1, plane, 0)?;
        o.add(2, 1)?;
        o.load(1, plane, 0xc)?;
        o.sub(1, 2)?;
        o.store(out, 0xc, 1)?;
        o.load(2, matrix, 0)?;
        o.ucomiss(2, o.lane(0))?;
        let divide = !o.equal();
        if divide {
            o.div(1, 2)?;
        }
        divide
    } else {
        true
    };
    if store {
        o.store(out, 0xc, 1)?;
    }
    o.load(4, matrix, 0)?;
    for (r, off) in [(1, 0), (2, 4), (3, 8)] {
        o.load(r, plane, off)?;
    }
    inverse_rotate(o, out)?;
    o.c.eax = out;
    o.ret(0)
}

/// `0x1429d0(matrix, count, points, out)`: the rotation and position, four
/// lanes at a time and without the scale.
pub(super) fn transform_points(o: &mut Op<'_>) -> Exit {
    o.push(o.c.ebp)?;
    o.c.ebp = o.c.esp;
    let frame = o.c.ebp;
    o.c.ecx = o.word(frame, 8)?;
    let matrix = o.c.ecx;
    for r in 0..4 {
        o.load(r, matrix, 4 + 0xc * r as u32)?;
    }
    for r in 0..4 {
        o.load_high(r, matrix, 8 + 0xc * r as u32)?;
    }
    o.load(4, matrix, 0)?;
    o.splat(4);
    for r in 0..3 {
        o.ps(simd::mulps, r, 4)?;
    }
    o.c.ecx = o.word(frame, 0xc)?;
    sub_flags(o.c, o.c.ecx, 0, 32);
    if o.c.ecx as i32 > 0 {
        o.c.edx = o.word(frame, 0x10)?;
        o.c.eax = o.word(frame, 0x14)?;
        o.sub_from(eax, o.c.edx);
        loop {
            let point = o.c.edx;
            for (r, off) in [(4, 0), (5, 4), (6, 8)] {
                o.load(r, point, off)?;
            }
            for r in 4..7 {
                o.splat(r);
            }
            for (d, s) in [(4, 0), (5, 1), (6, 2)] {
                o.ps(simd::mulps, d, s)?;
            }
            o.ps(simd::addps, 4, 5)?;
            o.ps(simd::addps, 6, 3)?;
            o.ps(simd::addps, 4, 6)?;
            let to = point.wrapping_add(o.c.eax);
            o.store(to, 0, 4)?;
            o.store_high(to, 4, 4)?;
            o.add_to(edx, 0xc);
            o.dec(ecx);
            if o.c.ecx == 0 {
                break;
            }
        }
    }
    o.c.ebp = o.pop()?;
    o.ret(0x10)
}

/// `0x142b80(ecx = matrix, eax = out)`: a 3x3 transpose, also in place.
pub(super) fn transpose(o: &mut Op<'_>) -> Exit {
    let (from, out) = (o.c.ecx, o.c.eax);
    sub_flags(o.c, from, out, 32);
    if from == out {
        o.c.edx = o.word(from, 0xc)?;
        o.load(0, from, 4)?;
        o.set(out, 4, o.c.edx)?;
        o.store(out, 0xc, 0)?;
        o.load(0, from, 8)?;
        o.c.edx = o.word(from, 0x18)?;
        o.set(out, 8, o.c.edx)?;
        o.store(out, 0x18, 0)?;
        o.load(0, from, 0x14)?;
        o.c.ecx = o.word(from, 0x1c)?;
        o.set(out, 0x14, o.c.ecx)?;
        o.store(out, 0x1c, 0)?;
    } else {
        for (a, b) in [
            (0, 0),
            (0xc, 4),
            (0x18, 8),
            (4, 0xc),
            (0x10, 0x10),
            (0x1c, 0x14),
            (8, 0x18),
            (0x14, 0x1c),
        ] {
            o.copy(edx, (from, a), (out, b))?;
        }
        o.copy(ecx, (from, 0x20), (out, 0x20))?;
    }
    o.ret(0)
}

/// `0x142d10(edx = forward, ecx = up, eax = out)`: the 3x3 axes.
pub(super) fn from_forward_and_up(o: &mut Op<'_>) -> Exit {
    for value in [o.c.ebx, o.c.esi, o.c.edi] {
        o.push(value)?;
    }
    o.c.esi = o.c.edx;
    let from = o.c.esi;
    let v = o.word(from, 0)?;
    o.c.ebx = v;
    o.c.edi = o.c.eax;
    let out = o.c.edi;
    o.set(out, 0, v)?;
    o.copy(ebx, (from, 4), (out, 4))?;
    o.copy(esi, (from, 8), (out, 8))?;
    let (forward, up) = (o.c.edx, o.c.ecx);
    o.load(0, forward, 4)?;
    o.load(1, up, 4)?;
    o.mulm(1, forward, 0)?;
    o.mulm(0, up, 0)?;
    o.load(2, up, 0)?;
    o.mulm(2, forward, 8)?;
    o.load(3, forward, 4)?;
    o.mulm(3, up, 8)?;
    o.sub(0, 1)?;
    o.load(1, forward, 0)?;
    o.mulm(1, up, 8)?;
    o.sub(1, 2)?;
    o.load(2, up, 4)?;
    o.mulm(2, forward, 8)?;
    o.store(out, 0x10, 1)?;
    o.store(out, 0x14, 0)?;
    o.sub(2, 3)?;
    o.store(out, 0xc, 2)?;
    let v = o.word(up, 0)?;
    o.c.esi = v;
    o.c.edx = out.wrapping_add(0x18);
    let to = o.c.edx;
    o.set(to, 0, v)?;
    o.copy(esi, (up, 4), (to, 4))?;
    let v = o.word(up, 8)?;
    o.c.ecx = v;
    o.c.edi = o.pop()?;
    o.c.esi = o.pop()?;
    o.set(to, 8, v)?;
    o.c.ebx = o.pop()?;
    o.ret(0)
}

/// Copy the nine reals at `esi` to the stack.
fn copy_to_stack(o: &mut Op<'_>) -> Done {
    o.c.ecx = 9;
    o.c.edi = o.c.esp.wrapping_add(0xc);
    o.rep_movsd()
}

/// `0x142eb0(edx = a, ecx = b, eax = out)`: a 3x3 product. An operand that
/// is also the output is copied aside first.
pub(super) fn multiply(o: &mut Op<'_>) -> Exit {
    o.sub_from(esp, 0x24);
    sub_flags(o.c, o.c.edx, o.c.eax, 32);
    let same = o.c.edx == o.c.eax;
    for value in [o.c.ebx, o.c.esi, o.c.edi] {
        o.push(value)?;
    }
    o.c.ebx = o.c.ecx;
    if same {
        o.c.esi = o.c.edx;
        copy_to_stack(o)?;
        o.c.edx = o.c.esp.wrapping_add(0xc);
    }
    sub_flags(o.c, o.c.ebx, o.c.eax, 32);
    if o.c.ebx == o.c.eax {
        o.c.esi = o.c.ebx;
        copy_to_stack(o)?;
        o.c.ebx = o.c.esp.wrapping_add(0xc);
    }
    let (a, b, out) = (o.c.edx, o.c.ebx, o.c.eax);
    let add: Scalar = simd::addss;
    // Each element's terms as retail loads and multiplies them.
    macro_rules! element {
        ($to:expr, $([$x:expr, $y:expr]),+) => {
            o.products([$((add, $x, $y)),+])?;
            o.store(out, $to, 0)?;
        };
    }
    element!(
        0x00,
        [(a, 0x00), (b, 0x00)],
        [(a, 0x0c), (b, 0x04)],
        [(b, 0x08), (a, 0x18)]
    );
    element!(
        0x04,
        [(a, 0x10), (b, 0x04)],
        [(a, 0x04), (b, 0x00)],
        [(a, 0x1c), (b, 0x08)]
    );
    element!(
        0x08,
        [(a, 0x14), (b, 0x04)],
        [(a, 0x08), (b, 0x00)],
        [(a, 0x20), (b, 0x08)]
    );
    element!(
        0x0c,
        [(a, 0x0c), (b, 0x10)],
        [(b, 0x0c), (a, 0x00)],
        [(b, 0x14), (a, 0x18)]
    );
    element!(
        0x10,
        [(a, 0x1c), (b, 0x14)],
        [(a, 0x10), (b, 0x10)],
        [(a, 0x04), (b, 0x0c)]
    );
    element!(
        0x14,
        [(a, 0x20), (b, 0x14)],
        [(a, 0x14), (b, 0x10)],
        [(a, 0x08), (b, 0x0c)]
    );
    element!(
        0x18,
        [(a, 0x00), (b, 0x18)],
        [(a, 0x0c), (b, 0x1c)],
        [(a, 0x18), (b, 0x20)]
    );
    element!(
        0x1c,
        [(a, 0x1c), (b, 0x20)],
        [(a, 0x10), (b, 0x1c)],
        [(a, 0x04), (b, 0x18)]
    );
    element!(
        0x20,
        [(a, 0x20), (b, 0x20)],
        [(a, 0x14), (b, 0x1c)],
        [(a, 0x08), (b, 0x18)]
    );
    o.c.edi = o.pop()?;
    o.c.esi = o.pop()?;
    o.c.ebx = o.pop()?;
    o.add_to(esp, 0x24);
    o.ret(0)
}

/// `0x143070(ecx = vector, edx = 3x3 matrix, eax = out)`, also in place.
pub(super) fn transform_vector3(o: &mut Op<'_>) -> Exit {
    o.sub_from(esp, 0xc);
    sub_flags(o.c, o.c.ecx, o.c.eax, 32);
    if o.c.ecx == o.c.eax {
        o.push(o.c.esi)?;
        let (from, sp) = (o.c.ecx, o.c.esp);
        o.copy(esi, (from, 0), (sp, 4))?;
        let v = o.word(from, 4)?;
        o.c.esi = v;
        o.c.ecx = o.word(from, 8)?;
        o.set(sp, 8, v)?;
        o.set(sp, 0xc, o.c.ecx)?;
        o.c.ecx = sp.wrapping_add(4);
        o.c.esi = o.pop()?;
    }
    let (v, a, out) = (o.c.ecx, o.c.edx, o.c.eax);
    let add: Scalar = simd::addss;
    for (to, terms) in [
        (
            0,
            [((a, 0x18), (v, 8)), ((a, 0x0c), (v, 4)), ((a, 0), (v, 0))],
        ),
        (
            4,
            [((a, 0x1c), (v, 8)), ((a, 4), (v, 0)), ((a, 0x10), (v, 4))],
        ),
        (
            8,
            [((a, 0x20), (v, 8)), ((a, 8), (v, 0)), ((a, 0x14), (v, 4))],
        ),
    ] {
        o.products(terms.map(|(x, y)| (add, x, y)))?;
        o.store(out, to, 0)?;
    }
    o.add_to(esp, 0xc);
    o.ret(0)
}

/// `0x1424f0(ecx, matrix, eax = vector)`: the rotation from the matrix at
/// `ecx` to the argument, as an axis scaled by its angle.
pub(super) fn vector_between_matrices(o: &mut Op<'_>) -> Exit {
    o.sub_from(esp, 0x7c);
    o.push(o.c.ebx)?;
    o.push(o.c.esi)?;
    o.c.esi = o.c.eax;
    o.push(o.c.edi)?;
    o.c.eax = o.c.esp.wrapping_add(0x20);
    o.call(0x0014_1590, 0x0014_2501)
}

pub(super) fn vector_between_matrices_after(o: &mut Op<'_>) -> Exit {
    match o.pc {
        0x0014_2501 => {
            o.c.ecx = o.word(o.c.esp, 0x8c)?;
            o.c.eax = o.c.esp.wrapping_add(0x54);
            o.push(o.c.eax)?;
            o.c.edx = o.c.esp.wrapping_add(0x24);
            o.call(0x0014_2a60, 0x0014_2516)
        }
        0x0014_2516 => {
            o.c.ebx = o.c.esp.wrapping_add(0x10);
            o.c.ecx = o.c.esp.wrapping_add(0x58);
            o.call(0x0014_1f60, 0x0014_2523)
        }
        0x0014_2523 => {
            o.c.edi = o.c.esp.wrapping_add(0xc);
            o.c.eax = o.c.ebx;
            o.call(0x0011_d790, 0x0014_252e)
        }
        _ => {
            let out = o.c.esi;
            o.load(1, out, 0)?;
            o.load(0, o.c.esp, 0xc)?;
            o.mul(1, 0)?;
            o.store(out, 0, 1)?;
            o.load(1, out, 4)?;
            o.mul(1, 0)?;
            o.store(out, 4, 1)?;
            o.load(1, out, 8)?;
            o.c.edi = o.pop()?;
            o.mul(1, 0)?;
            o.store(out, 8, 1)?;
            o.c.eax = out;
            o.c.esi = o.pop()?;
            o.c.ebx = o.pop()?;
            o.add_to(esp, 0x7c);
            o.ret(4)
        }
    }
}
