//! `real_math`: vectors, quaternions and bounds.

use runtime::{GuestFault, TransferAbi};

use super::cpu::*;

type Exit = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

/// `0x11d580(edx = vector, ecx = axis, eax = along?, esi = across?)`: the
/// vector's components along a unit axis and across it.
pub(super) fn component_vectors(o: &mut Op<'_>) -> Exit {
    let (vector, axis) = (o.c.edx, o.c.ecx);
    o.load(0, vector, 4)?;
    o.mulm(0, axis, 4)?;
    o.load(1, axis, 8)?;
    o.mulm(1, vector, 8)?;
    o.add(0, 1)?;
    o.load(1, vector, 0)?;
    o.mulm(1, axis, 0)?;
    o.sub_from(esp, 0xc);
    logic_flags(o.c, o.c.eax);
    o.add(0, 1)?;
    if o.c.eax == 0 {
        o.c.eax = o.c.esp;
    }
    let along = o.c.eax;
    logic_flags(o.c, o.c.esi);
    o.load(1, axis, 0)?;
    o.mul(1, 0)?;
    o.store(along, 0, 1)?;
    o.mov(1, 0);
    o.mulm(1, axis, 4)?;
    o.store(along, 4, 1)?;
    o.load(1, axis, 8)?;
    o.mul(1, 0)?;
    o.store(along, 8, 1)?;
    if o.c.esi != 0 {
        let across = o.c.esi;
        for off in [0, 4, 8] {
            o.load(0, vector, off)?;
            o.subm(0, along, off)?;
            o.store(across, off, 0)?;
        }
    }
    o.add_to(esp, 0xc);
    o.ret(0)
}

/// Move the quaternion at `from` to `esp + 4`: retail keeps one slot for
/// whichever operand is also the output.
fn copy_quaternion(o: &mut Op<'_>, from: Reg) -> Done {
    let (at, sp) = (*from(o.c), o.c.esp);
    o.copy(esi, (at, 0), (sp, 4))?;
    o.copy(esi, (at, 4), (sp, 8))?;
    let v = o.word(at, 8)?;
    o.c.esi = v;
    let last = o.word(at, 0xc)?;
    *from(o.c) = last;
    o.set(sp, 0x10, last)?;
    o.set(sp, 0xc, v)?;
    *from(o.c) = sp.wrapping_add(4);
    Ok(())
}

/// `0x11d820(ecx = a, eax = b, edx = out)`: `a * b`, the real part last.
pub(super) fn quaternions_multiply(o: &mut Op<'_>) -> Exit {
    o.sub_from(esp, 0x10);
    sub_flags(o.c, o.c.ecx, o.c.edx, 32);
    let same = o.c.ecx == o.c.edx;
    o.push(o.c.esi)?;
    if same {
        copy_quaternion(o, ecx)?;
    }
    sub_flags(o.c, o.c.eax, o.c.edx, 32);
    if o.c.eax == o.c.edx {
        copy_quaternion(o, eax)?;
    }
    let (a, b, out) = (o.c.ecx, o.c.eax, o.c.edx);
    let add: Scalar = simd::addss;
    let sub: Scalar = simd::subss;
    for (to, terms) in [
        (
            0,
            [
                (add, (b, 0xc), (a, 0)),
                (add, (b, 8), (a, 4)),
                (add, (a, 0xc), (b, 0)),
                (sub, (b, 4), (a, 8)),
            ],
        ),
        (
            4,
            [
                (add, (a, 8), (b, 0)),
                (add, (b, 0xc), (a, 4)),
                (add, (a, 0xc), (b, 4)),
                (sub, (a, 0), (b, 8)),
            ],
        ),
        (
            8,
            [
                (add, (b, 0xc), (a, 8)),
                (add, (b, 4), (a, 0)),
                (add, (a, 0xc), (b, 8)),
                (sub, (b, 0), (a, 4)),
            ],
        ),
        (
            0xc,
            [
                (add, (b, 0xc), (a, 0xc)),
                (sub, (a, 0), (b, 0)),
                (sub, (b, 4), (a, 4)),
                (sub, (a, 8), (b, 8)),
            ],
        ),
    ] {
        o.products(terms)?;
        o.store(out, to, 0)?;
    }
    o.c.esi = o.pop()?;
    o.add_to(esp, 0x10);
    o.ret(0)
}

/// Copy the orientation at `esi` to the stack.
fn copy_orientation(o: &mut Op<'_>) -> Done {
    o.c.ecx = 8;
    o.c.edi = o.c.esp.wrapping_add(0x10);
    o.rep_movsd()
}

/// `0x11dbb0(a, b, edx = out)`: an orientation is a rotation quaternion, a
/// translation and a scale.
pub(super) fn orientations_multiply(o: &mut Op<'_>) -> Exit {
    o.sub_from(esp, 0x20);
    o.push(o.c.ebx)?;
    o.c.ebx = o.word(o.c.esp, 0x28)?;
    sub_flags(o.c, o.c.ebx, o.c.edx, 32);
    let same = o.c.ebx == o.c.edx;
    o.push(o.c.ebp)?;
    o.c.ebp = o.word(o.c.esp, 0x30)?;
    o.push(o.c.esi)?;
    o.push(o.c.edi)?;
    if same {
        o.c.esi = o.c.ebx;
        copy_orientation(o)?;
        o.c.ebx = o.c.esp.wrapping_add(0x10);
    }
    sub_flags(o.c, o.c.ebp, o.c.edx, 32);
    if o.c.ebp == o.c.edx {
        o.c.esi = o.c.ebp;
        copy_orientation(o)?;
        o.c.ebp = o.c.esp.wrapping_add(0x10);
    }
    o.c.eax = o.c.ebp;
    o.c.ecx = o.c.ebx;
    o.call(0x0011_d820, 0x0011_dbf2)
}

pub(super) fn orientations_multiply_after(o: &mut Op<'_>) -> Exit {
    let (a, b, out) = (o.c.ebx, o.c.ebp, o.c.edx);
    o.load(0, a, 4)?;
    o.mulm(0, b, 0x14)?;
    o.load(3, b, 0x10)?;
    o.mulm(3, a, 0)?;
    o.load(1, a, 0xc)?;
    o.load(2, TWO, 0)?;
    o.load(4, a, 0xc)?;
    o.load(6, a, 4)?;
    o.mulm(6, b, 0x10)?;
    o.load(7, b, 0x14)?;
    o.mulm(7, a, 8)?;
    o.load(5, ONE, 0)?;
    o.add(0, 3)?;
    o.load(3, b, 0x18)?;
    o.mulm(3, a, 8)?;
    o.mul(4, 2)?;
    o.add(0, 3)?;
    o.load(3, a, 0)?;
    o.mulm(3, b, 0x18)?;
    o.mul(0, 2)?;
    o.mul(1, 1)?;
    o.mul(1, 2)?;
    o.load(2, b, 0x10)?;
    o.mulm(2, a, 8)?;
    o.sub(2, 3)?;
    o.load(3, a, 0)?;
    o.mulm(3, b, 0x14)?;
    o.sub(3, 6)?;
    o.load(6, a, 4)?;
    o.mulm(6, b, 0x18)?;
    o.sub(6, 7)?;
    o.load(7, b, 0x10)?;
    o.mul(6, 4)?;
    o.sub(1, 5)?;
    o.mul(7, 1)?;
    o.add(6, 7)?;
    o.load(7, a, 0)?;
    o.mul(7, 0)?;
    o.add(6, 7)?;
    o.store(out, 0x10, 6)?;
    o.load(6, a, 4)?;
    o.mul(2, 4)?;
    o.mul(6, 0)?;
    o.add(6, 2)?;
    o.mov(2, 1);
    o.mulm(2, b, 0x14)?;
    o.add(6, 2)?;
    o.store(out, 0x14, 6)?;
    o.load(2, b, 0x18)?;
    o.mulm(0, a, 8)?;
    o.mul(2, 1)?;
    o.mul(3, 4)?;
    o.add(2, 3)?;
    o.add(2, 0)?;
    o.store(out, 0x18, 2)?;
    o.load(0, a, 0x1c)?;
    o.ucomiss(0, o.lane(5))?;
    if !o.equal() {
        for off in [0x10, 0x14, 0x18] {
            o.load(1, out, off)?;
            o.mul(1, 0)?;
            o.store(out, off, 1)?;
        }
        o.load(0, b, 0x1c)?;
        o.mulm(0, a, 0x1c)?;
        o.store(out, 0x1c, 0)?;
    } else {
        o.copy(eax, (b, 0x1c), (out, 0x1c))?;
    }
    o.load(0, a, 0x10)?;
    o.addm(0, out, 0x10)?;
    o.store(out, 0x10, 0)?;
    o.load(0, a, 0x14)?;
    o.addm(0, out, 0x14)?;
    o.c.edi = o.pop()?;
    o.c.esi = o.pop()?;
    o.store(out, 0x14, 0)?;
    o.load(0, a, 0x18)?;
    o.addm(0, out, 0x18)?;
    o.c.ebp = o.pop()?;
    o.store(out, 0x18, 0)?;
    o.c.ebx = o.pop()?;
    o.add_to(esp, 0x20);
    o.ret(8)
}

/// Reserve the matrix `0x141ce0` builds and keep `esi`.
fn angles_frame(o: &mut Op<'_>) -> Done {
    o.sub_from(esp, 0x34);
    o.push(o.c.esi)
}

/// `0x11df60(eax = yaw, pitch and roll, edx = forward, ecx = up)`.
pub(super) fn vectors_from_angles3(o: &mut Op<'_>) -> Exit {
    angles_frame(o)?;
    let from = o.c.eax;
    o.c.esi = o.word(from, 8)?;
    o.push(o.c.esi)?;
    o.c.esi = o.word(from, 4)?;
    o.c.eax = o.word(from, 0)?;
    o.push(o.c.esi)?;
    o.push(o.c.eax)?;
    o.c.eax = o.c.esp.wrapping_add(0x10);
    o.call(0x0014_1ce0, 0x0011_df78)
}

/// `0x11dfb0`: the same from yaw and pitch, with no roll.
pub(super) fn vectors_from_angles2(o: &mut Op<'_>) -> Exit {
    angles_frame(o)?;
    let from = o.c.eax;
    o.c.esi = o.word(from, 4)?;
    o.c.eax = o.word(from, 0)?;
    o.push(0)?;
    o.push(o.c.esi)?;
    o.push(o.c.eax)?;
    o.c.eax = o.c.esp.wrapping_add(0x10);
    o.call(0x0014_1ce0, 0x0011_dfc6)
}

pub(super) fn vectors_from_angles_after(o: &mut Op<'_>) -> Exit {
    let (sp, forward, up) = (o.c.esp, o.c.edx, o.c.ecx);
    o.copy3(eax, (sp, 8), (forward, 0))?;
    o.c.edx = o.word(sp, 0x20)?;
    o.c.eax = o.word(sp, 0x24)?;
    o.set(up, 0, o.c.edx)?;
    o.c.edx = o.word(sp, 0x28)?;
    o.set(up, 4, o.c.eax)?;
    o.set(up, 8, o.c.edx)?;
    o.c.esi = o.pop()?;
    o.add_to(esp, 0x34);
    o.ret(0)
}

/// `0x11e000(ecx = point, edx = line's point, eax = line's direction)`, in
/// `xmm0`. A direction too short to have one gives the distance to the point.
pub(super) fn point_to_line_distance_squared(o: &mut Op<'_>) -> Exit {
    let (point, start, along) = (o.c.ecx, o.c.edx, o.c.eax);
    o.load(1, along, 4)?;
    o.load(0, along, 8)?;
    o.load(6, along, 0)?;
    o.mov(2, 1);
    o.mul(2, 1)?;
    o.mov(1, 0);
    o.mul(1, 0)?;
    o.mul(6, 6)?;
    o.add(2, 1)?;
    o.add(2, 6)?;
    if !o.above(2, o.word(EPSILON, 0)?)? {
        o.load(2, point, 4)?;
        o.subm(2, start, 4)?;
        o.load(1, point, 0)?;
        o.subm(1, start, 0)?;
        o.load(0, point, 8)?;
        o.subm(0, start, 8)?;
        o.mov(3, 2);
        o.mul(3, 2)?;
        o.mul(0, 0)?;
        o.mov(2, 1);
        o.add(0, 3)?;
        o.mul(2, 1)?;
        o.add(0, 2)?;
        return o.ret(0);
    }
    o.load(5, start, 8)?;
    o.load(3, start, 0)?;
    o.subm(5, point, 8)?;
    o.subm(3, point, 0)?;
    o.load(2, along, 4)?;
    o.load(1, along, 0)?;
    o.load(4, start, 4)?;
    o.subm(4, point, 4)?;
    o.mul(1, 3)?;
    o.mov(7, 5);
    o.mul(7, 0)?;
    o.add(1, 7)?;
    o.mov(7, 4);
    o.mul(7, 2)?;
    o.add(1, 7)?;
    o.mov(7, 2);
    o.mul(7, 2)?;
    o.mov(2, 0);
    o.mul(2, 0)?;
    o.zero(0);
    o.add(7, 2)?;
    o.add(7, 6)?;
    o.div(1, 7)?;
    // The parameter, clamped to the segment.
    if o.above(0, o.lane(1))? {
        o.mov(1, 0);
    } else {
        o.load(2, ONE, 0)?;
        if o.above(1, o.lane(2))? {
            o.mov(1, 2);
        }
    }
    o.load(2, along, 0)?;
    o.sub(0, 1)?;
    o.mov(1, 0);
    o.mulm(1, along, 4)?;
    o.mul(2, 0)?;
    o.mulm(0, along, 8)?;
    o.add(2, 3)?;
    o.add(1, 4)?;
    o.mov(3, 1);
    o.add(0, 5)?;
    o.mul(3, 1)?;
    o.mul(0, 0)?;
    o.mov(1, 2);
    o.add(0, 3)?;
    o.mul(1, 2)?;
    o.add(0, 1)?;
    o.ret(0)
}

/// `0x11f580(eax = out, ebx = bounds, cl = bits, quantized)`: three reals,
/// each between its axis's bounds.
pub(super) fn dequantize_point(o: &mut Op<'_>) -> Exit {
    o.push(o.c.ebp)?;
    o.c.edx = 1;
    let count = o.c.ecx & 31;
    if count != 0 {
        let r = 1u32 << count;
        let carry = (1u32 >> (32 - count)) & 1;
        o.c.edx = r;
        o.shifted(r, carry, (count == 1).then_some(0));
    }
    o.push(o.c.esi)?;
    o.push(o.c.edi)?;
    o.c.edi = o.word(o.c.esp, 0x10)?;
    o.c.esi = o.c.eax;
    o.c.eax = 0;
    logic_flags(o.c, 0);
    o.dec(edx);
    o.sub_from(edi, o.c.esi);
    loop {
        o.c.ecx = o.word(o.c.edi, o.c.esi)?;
        logic_flags(o.c, o.c.ecx);
        let axis = o.c.ebx.wrapping_add(o.c.eax.wrapping_mul(8));
        o.load(1, axis, 4)?;
        o.load(2, axis, 0)?;
        if o.c.ecx == 0 {
            o.mov(0, 2);
        } else {
            sub_flags(o.c, o.c.ecx, o.c.edx, 32);
            if (o.c.ecx as i32) < o.c.edx as i32 {
                o.c.ebp = o.c.edx;
                o.sub_from(ebp, o.c.ecx);
                o.ss(simd::cvtsi2ss, 0, o.c.ebp)?;
                o.mul(0, 2)?;
                o.ss(simd::cvtsi2ss, 2, o.c.ecx)?;
                o.mul(2, 1)?;
                o.add(0, 2)?;
                o.ss(simd::cvtsi2ss, 1, o.c.edx)?;
                o.div(0, 1)?;
            } else {
                o.mov(0, 1);
            }
        }
        o.store(o.c.esi, 0, 0)?;
        o.inc(eax);
        o.add_to(esi, 4);
        sub_flags(o.c, o.c.eax, 3, 32);
        if o.c.eax as i32 >= 3 {
            break;
        }
    }
    o.c.edi = o.pop()?;
    o.c.esi = o.pop()?;
    o.c.ebp = o.pop()?;
    o.ret(4)
}

/// Widen one axis's `[low, high]` bounds at `bounds` to hold `value`.
fn widen(o: &mut Op<'_>, bounds: u32, value: u32, through: Reg) -> Done {
    o.load(0, bounds, 0)?;
    if o.above(0, o.word(value, 0)?)? {
        o.copy(through, (value, 0), (bounds, 0))?;
    }
    o.load(0, value, 0)?;
    if o.above(0, o.word(bounds, 4)?)? {
        o.copy(through, (value, 0), (bounds, 4))?;
    }
    Ok(())
}

/// Widen `dimensions` bounds at `eax` by the point at `point`.
fn enclose(o: &mut Op<'_>, point: u32, dimensions: u32, through: Reg) -> Done {
    for axis in 0..dimensions {
        let bounds = o.c.eax.wrapping_add(8 * axis);
        widen(o, bounds, point.wrapping_add(4 * axis), through)?;
    }
    Ok(())
}

/// The unrolled loop's count, `(n - 4) / 4 + 1`, in `counter`.
fn quads(o: &mut Op<'_>, counter: Reg, count: u32) {
    let n = count.wrapping_sub(4);
    *counter(o.c) = n >> 2;
    o.shifted(n >> 2, (n >> 1) & 1, None);
    o.inc(counter);
}

/// `0x11f5f0(eax = rectangle, esi = points, ebx = count)`.
pub(super) fn enclose_points2(o: &mut Op<'_>) -> Exit {
    o.c.edx = 0;
    logic_flags(o.c, 0);
    sub_flags(o.c, o.c.ebx, 4, 32);
    if o.c.ebx as i32 >= 4 {
        o.push(o.c.ebp)?;
        o.push(o.c.edi)?;
        let count = o.c.ebx;
        quads(o, edi, count);
        o.c.ecx = o.c.esi.wrapping_add(0x14);
        o.c.edx = o.c.edi.wrapping_mul(4);
        loop {
            let first = o.c.ecx.wrapping_sub(0x14);
            for i in 0..4 {
                enclose(o, first.wrapping_add(8 * i), 2, ebp)?;
            }
            o.add_to(ecx, 0x20);
            o.dec(edi);
            if o.c.edi == 0 {
                break;
            }
        }
        o.c.edi = o.pop()?;
        o.c.ebp = o.pop()?;
    }
    sub_flags(o.c, o.c.edx, o.c.ebx, 32);
    if (o.c.edx as i32) < o.c.ebx as i32 {
        loop {
            let point = o.c.esi.wrapping_add(o.c.edx.wrapping_mul(8));
            enclose(o, point, 2, ecx)?;
            o.inc(edx);
            sub_flags(o.c, o.c.edx, o.c.ebx, 32);
            if (o.c.edx as i32) >= o.c.ebx as i32 {
                break;
            }
        }
    }
    o.ret(0)
}

/// `0x11f770(eax = box, ebx = points, edx = count)`.
pub(super) fn enclose_points3(o: &mut Op<'_>) -> Exit {
    o.push(o.c.esi)?;
    o.push(o.c.edi)?;
    o.c.edi = 0;
    logic_flags(o.c, 0);
    sub_flags(o.c, o.c.edx, 4, 32);
    if o.c.edx as i32 >= 4 {
        let count = o.c.edx;
        quads(o, esi, count);
        o.c.ecx = o.c.ebx.wrapping_add(0x14);
        o.c.edi = o.c.esi.wrapping_mul(4);
        o.push(o.c.ebp)?;
        loop {
            let first = o.c.ecx.wrapping_sub(0x14);
            for i in 0..4 {
                enclose(o, first.wrapping_add(0xc * i), 3, ebp)?;
            }
            o.add_to(ecx, 0x30);
            o.dec(esi);
            if o.c.esi == 0 {
                break;
            }
        }
        o.c.ebp = o.pop()?;
    }
    sub_flags(o.c, o.c.edi, o.c.edx, 32);
    if (o.c.edi as i32) < o.c.edx as i32 {
        o.c.ecx = o.c.edi.wrapping_mul(3);
        o.c.ecx =
            o.c.ebx
                .wrapping_add(o.c.ecx.wrapping_mul(4))
                .wrapping_add(8);
        o.sub_from(edx, o.c.edi);
        loop {
            let point = o.c.ecx.wrapping_sub(8);
            enclose(o, point, 3, esi)?;
            o.add_to(ecx, 0xc);
            o.dec(edx);
            if o.c.edx == 0 {
                break;
            }
        }
    }
    o.c.edi = o.pop()?;
    o.c.esi = o.pop()?;
    o.ret(0)
}

/// `0x11d3b0(eax = vector, edi = axis, esi = out, cos, sin)`: `al` is
/// whether the vector was outside the cone and was turned onto it.
pub(super) fn pin_to_cone(o: &mut Op<'_>) -> Exit {
    let (v, axis) = (o.c.eax, o.c.edi);
    o.load(0, v, 4)?;
    o.mulm(0, axis, 4)?;
    o.load(1, v, 0)?;
    o.mulm(1, axis, 0)?;
    o.add(0, 1)?;
    o.load(1, axis, 8)?;
    o.mulm(1, v, 8)?;
    o.sub_from(esp, 0xc);
    o.add(0, 1)?;
    o.comiss(0, o.word(o.c.esp, 0x14)?)?;
    // `jb`: CF set is below, or unordered.
    if o.c.eflags & 1 == 0 {
        let out = o.c.esi;
        o.copy(ecx, (v, 0), (out, 0))?;
        o.copy(edx, (v, 4), (out, 4))?;
        o.copy(eax, (v, 8), (out, 8))?;
        o.c.eax &= !0xff;
        logic_flags(o.c, 0);
        o.add_to(esp, 0xc);
        return o.ret(8);
    }
    // The normal of the plane holding the axis and the vector.
    let sp = o.c.esp;
    o.load(0, v, 8)?;
    o.mulm(0, axis, 4)?;
    o.load(1, v, 4)?;
    o.mulm(1, axis, 8)?;
    o.sub(0, 1)?;
    o.load(1, axis, 0)?;
    o.mulm(1, v, 8)?;
    o.store(sp, 0, 0)?;
    o.load(0, v, 0)?;
    o.mulm(0, axis, 8)?;
    o.sub(0, 1)?;
    o.load(1, v, 0)?;
    o.mulm(1, axis, 4)?;
    o.store(sp, 4, 0)?;
    o.load(0, v, 4)?;
    o.mulm(0, axis, 0)?;
    o.sub(0, 1)?;
    o.c.eax = sp;
    o.store(sp, 8, 0)?;
    o.call(0x0003_0bf0, 0x0011_d453)
}

pub(super) fn pin_to_cone_after(o: &mut Op<'_>) -> Exit {
    match o.pc {
        // A normal of no length: any perpendicular of the axis serves.
        0x0011_d453 => {
            o.ucomiss(0, o.word(ZERO, 0)?)?;
            if o.equal() {
                o.c.eax = o.c.esp;
                o.c.ecx = o.c.edi;
                o.call(0x0011_d000, 0x0011_d46a)
            } else {
                turn_onto_cone(o)
            }
        }
        0x0011_d46a => o.call(0x0003_0bf0, 0x0011_d46f),
        _ => turn_onto_cone(o),
    }
}

/// Rotate the axis about the unit normal at `esp` by the cone's angle.
fn turn_onto_cone(o: &mut Op<'_>) -> Exit {
    let (sp, axis, out) = (o.c.esp, o.c.edi, o.c.esi);
    o.c.edx = o.word(axis, 0)?;
    for (r, off) in [(3, 8), (4, 4), (5, 0), (6, 0x14)] {
        o.load(r, sp, off)?;
    }
    o.c.ecx = out;
    o.set(out, 0, o.c.edx)?;
    o.copy(eax, (axis, 4), (out, 4))?;
    o.copy(edx, (axis, 8), (out, 8))?;
    for (r, off) in [(0, 8), (1, 4), (2, 0), (7, 4)] {
        o.load(r, out, off)?;
    }
    o.mul(1, 4)?;
    o.mul(0, 3)?;
    o.add(0, 1)?;
    o.load(1, out, 0)?;
    o.mul(1, 5)?;
    o.add(0, 1)?;
    o.load(1, ONE, 0)?;
    o.sub(1, 6)?;
    o.mul(0, 1)?;
    o.load(1, out, 8)?;
    o.mul(1, 5)?;
    o.mul(7, 5)?;
    o.mul(2, 3)?;
    o.sub(1, 2)?;
    o.load(2, out, 0)?;
    o.mul(2, 4)?;
    o.sub(2, 7)?;
    o.load(7, out, 0)?;
    o.mul(7, 6)?;
    o.mov(6, 0);
    o.mul(6, 5)?;
    o.load(5, out, 8)?;
    o.add(7, 6)?;
    o.load(6, out, 4)?;
    o.mul(6, 3)?;
    o.mul(5, 4)?;
    o.sub(6, 5)?;
    o.load(5, sp, 0x10)?;
    o.mul(6, 5)?;
    o.sub(7, 6)?;
    o.load(6, out, 4)?;
    o.mulm(6, sp, 0x14)?;
    o.store(out, 0, 7)?;
    o.mul(1, 5)?;
    o.mov(7, 0);
    o.mul(7, 4)?;
    o.add(6, 7)?;
    o.sub(6, 1)?;
    o.load(1, out, 8)?;
    o.mulm(1, sp, 0x14)?;
    o.mul(0, 3)?;
    o.add(1, 0)?;
    o.mul(2, 5)?;
    o.sub(1, 2)?;
    o.store(out, 4, 6)?;
    o.store(out, 8, 1)?;
    o.c.eax = (o.c.eax & !0xff) | 1;
    o.add_to(esp, 0xc);
    o.ret(8)
}
