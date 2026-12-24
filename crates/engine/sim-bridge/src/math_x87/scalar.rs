//! Euler angles, quantization, normalization and the dominant axis.

use runtime::{GuestFault, TransferAbi};

use super::fpu::*;
use super::sse::*;

type Exit = Result<TransferAbi, GuestFault>;

/// `0x11df30(ecx = vector, eax = out)`: its yaw and pitch.
pub(super) fn euler_angles(o: &mut Op<'_>) -> Exit {
    let (v, out) = (o.c.ecx, o.c.eax);
    o.fld(0x0011_df30, v, 4)?;
    o.fld(0x0011_df33, v, 0)?;
    o.funary(0x0011_df35, unary_op::PATAN)?;
    o.fstp(0x0011_df37, out, 0)?;
    o.fld(0x0011_df39, v, 4)?;
    o.fld(0x0011_df3c, v, 0)?;
    o.fld(0x0011_df3e, v, 8)?;
    o.fld_st(0x0011_df41, 2)?;
    o.fop_st(0x0011_df43, arith_op::MUL, 3, 0, true)?;
    o.fld_st(0x0011_df45, 1)?;
    o.fop_st(0x0011_df47, arith_op::MUL, 0, 2, false)?;
    o.fop_st(0x0011_df49, arith_op::ADD, 3, 0, true)?;
    o.fxch(0x0011_df4b, 2)?;
    o.funary(0x0011_df4d, unary_op::SQRT)?;
    o.fxch(0x0011_df4f, 2)?;
    o.fxch(0x0011_df51, 1)?;
    o.fxch(0x0011_df53, 2)?;
    o.funary(0x0011_df55, unary_op::PATAN)?;
    o.fstp_st(0x0011_df57, 1)?;
    o.fstp(0x0011_df59, out, 4)?;
    o.ret(0)
}

/// `0x11f470(value, minimum, maximum)`: the largest byte whose value in the
/// range is at most `value`. `0x322b0c` truncates `st(0)` into `eax`.
pub(super) fn quantize_lower_bound(o: &mut Op<'_>) -> Exit {
    o.push(o.c.ecx)?;
    let sp = o.c.esp;
    o.load(0, sp, 0xc)?;
    o.subm(0, sp, 8)?;
    o.comiss(0, o.word(EPSILON, 0)?)?;
    o.store(sp, 0, 0)?;
    if !(o.c.eflags & 0x41 == 0) {
        o.c.eax &= !0xff;
        logic_flags(o.c, 0);
        o.c.ecx = o.pop()?;
        return o.ret(0xc);
    }
    o.fld(0x0011_f48b, sp, 0x10)?;
    o.fop_m(0x0011_f48f, arith_op::SUB, sp, 8)?;
    o.fop_m(0x0011_f493, arith_op::DIV, sp, 0)?;
    o.fop_m(0x0011_f496, arith_op::MUL, 0x0045_dc38, 0)?;
    o.call(0x0032_2b0c, 0x0011_f4a1)
}

pub(super) fn quantize_lower_bound_after(o: &mut Op<'_>) -> Exit {
    let sp = o.c.esp;
    let al = o.c.eax as u8;
    logic_flags(o.c, al as i8 as u32);
    if al != 0 {
        o.load(2, sp, 0x10)?;
        o.load(1, 0x0045_dbb4, 0)?;
        loop {
            let al = o.c.eax as u8;
            sub_flags(o.c, al.into(), 0xff, 8);
            if al == 0xff {
                o.load(0, sp, 0xc)?;
            } else {
                o.c.ecx = al.into();
                o.ss(simd::cvtsi2ss, 0, o.c.ecx)?;
                o.mul(0, 1)?;
                o.mulm(0, sp, 0)?;
                o.addm(0, sp, 8)?;
            }
            // `comiss; jbe`: stop at the first value not above the target.
            if !o.above(0, o.lane(2))? {
                break;
            }
            // `dec al`, which keeps CF.
            let al = o.c.eax as u8;
            let carry = o.c.eflags & 1;
            sub_flags(o.c, al.into(), 1, 8);
            o.c.eflags = (o.c.eflags & !1) | carry;
            let next = al.wrapping_sub(1);
            o.c.eax = (o.c.eax & !0xff) | u32::from(next);
            if next == 0 {
                break;
            }
        }
    }
    o.c.ecx = o.pop()?;
    o.ret(0xc)
}

/// `0x11f4f0(cl = bits, eax = point, edx = bounds, out)`: three integers,
/// each the point's place in its axis's bounds.
pub(super) fn quantize_point(o: &mut Op<'_>) -> Exit {
    o.push(o.c.ecx)?;
    o.push(o.c.esi)?;
    o.push(o.c.edi)?;
    o.c.edi = 1;
    let count = o.c.ecx & 31;
    if count != 0 {
        let r = 1u32 << count;
        o.c.edi = r;
        o.shifted(r, (1u32 >> (32 - count)) & 1, (count == 1).then_some(0));
    }
    o.c.esi = o.c.eax;
    o.c.eax = 0;
    logic_flags(o.c, 0);
    o.c.ecx = o.c.esi;
    o.dec(edi);
    o.ss(simd::cvtsi2ss, 2, o.c.edi)?;
    o.c.edi = o.word(o.c.esp, 0x10)?;
    o.sub_from(edi, o.c.esi);
    loop {
        let axis = o.c.edx.wrapping_add(o.c.eax.wrapping_mul(8));
        let sp = o.c.esp;
        o.load(0, axis, 0)?;
        // Clamp the component to its bounds.
        if !o.above(0, o.word(o.c.ecx, 0)?)? {
            o.load(0, o.c.ecx, 0)?;
            let over = o.above(0, o.word(axis, 4)?)?;
            if over {
                o.load(0, axis, 4)?;
            } else {
                o.load(0, o.c.ecx, 0)?;
            }
        }
        o.load(1, axis, 0)?;
        o.load(3, axis, 4)?;
        o.sub(3, 1)?;
        o.sub(0, 1)?;
        o.div(3, 2)?;
        o.div(0, 3)?;
        o.store(sp, 0x10, 0)?;
        o.fld(0x0011_f554, sp, 0x10)?;
        o.fistp(0x0011_f558, sp, 8)?;
        o.c.esi = o.word(sp, 8)?;
        o.set(o.c.edi, o.c.ecx, o.c.esi)?;
        o.inc(eax);
        o.add_to(ecx, 4);
        sub_flags(o.c, o.c.eax, 3, 32);
        if o.c.eax as i32 >= 3 {
            break;
        }
    }
    o.c.edi = o.pop()?;
    o.c.esi = o.pop()?;
    o.c.ecx = o.pop()?;
    o.ret(4)
}

/// `0x1201a0(eax = vector, ecx = default)`: the vector to unit length in
/// place, or the default when it has none.
pub(super) fn normalize_or(o: &mut Op<'_>) -> Exit {
    o.push(o.c.ecx)?;
    let (v, fallback, sp) = (o.c.eax, o.c.ecx, o.c.esp);
    o.fld(0x0012_01a1, v, 8)?;
    o.fld(0x0012_01a4, v, 4)?;
    o.fld(0x0012_01a7, v, 0)?;
    o.fld_st(0x0012_01a9, 0)?;
    o.fop_st(0x0012_01ab, arith_op::MUL, 0, 1, false)?;
    o.fld_st(0x0012_01ad, 2)?;
    o.fop_st(0x0012_01af, arith_op::MUL, 0, 3, false)?;
    o.fop_st(0x0012_01b1, arith_op::ADD, 1, 0, true)?;
    o.fld_st(0x0012_01b3, 3)?;
    o.fop_st(0x0012_01b5, arith_op::MUL, 0, 4, false)?;
    o.fop_st(0x0012_01b7, arith_op::ADD, 1, 0, true)?;
    o.funary(0x0012_01b9, unary_op::SQRT)?;
    o.fstp_st(0x0012_01bb, 3)?;
    o.fstp_st(0x0012_01bd, 0)?;
    o.fstp_st(0x0012_01bf, 0)?;
    o.fst(0x0012_01c1, sp, 0)?;
    o.funary(0x0012_01c4, unary_op::ABS)?;
    o.bound(0x0012_01c6, EPSILON)?;
    if o.ja() {
        o.c.edx = o.word(fallback, 0)?;
        o.zero(0);
        o.set(v, 0, o.c.edx)?;
        o.copy(edx, (fallback, 4), (v, 4))?;
        o.copy(ecx, (fallback, 8), (v, 8))?;
    } else {
        o.load(1, ONE, 0)?;
        o.load(0, sp, 0)?;
        o.load(2, v, 0)?;
        o.div(1, 0)?;
        o.mul(2, 1)?;
        o.store(v, 0, 2)?;
        o.mov(2, 1);
        o.mulm(2, v, 4)?;
        o.mulm(1, v, 8)?;
        o.store(v, 4, 2)?;
        o.store(v, 8, 1)?;
    }
    o.c.ecx = o.pop()?;
    o.ret(0)
}

/// `0x120850(eax = vector)`: in `ax`, the axis of its largest component.
pub(super) fn projection_axis(o: &mut Op<'_>) -> Exit {
    let v = o.c.eax;
    o.sub_from(esp, 0xc);
    let sp = o.c.esp;
    o.fld(0x0012_0853, v, 0)?;
    o.funary(0x0012_0855, unary_op::ABS)?;
    o.fstp(0x0012_0857, sp, 8)?;
    o.fld(0x0012_085b, v, 4)?;
    o.load(0, sp, 8)?;
    o.funary(0x0012_0864, unary_op::ABS)?;
    o.fstp(0x0012_0866, sp, 4)?;
    o.fld(0x0012_086a, v, 8)?;
    o.funary(0x0012_086d, unary_op::ABS)?;
    o.fstp(0x0012_086f, sp, 0)?;
    o.fld(0x0012_0872, sp, 4)?;
    o.fld(0x0012_0876, sp, 0)?;
    o.fcomip(0x0012_0879)?;
    o.fstp_st(0x0012_087b, 0)?;
    let mut axis = None;
    if !o.jb() {
        o.load(1, sp, 0)?;
        o.comiss(1, o.lane(0))?;
        if !o.jb() {
            axis = Some(2);
        }
    }
    if axis.is_none() {
        o.load(1, sp, 4)?;
        o.comiss(1, o.lane(0))?;
        if !o.jb() {
            axis = Some(1);
        }
    }
    let ax = axis.unwrap_or_else(|| {
        logic_flags(o.c, 0);
        0
    });
    o.c.eax = (o.c.eax & 0xffff_0000) | ax;
    o.add_to(esp, 0xc);
    o.ret(0)
}
