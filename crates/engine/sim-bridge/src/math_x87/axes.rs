//! Building and checking orthogonal axes.

use runtime::{GuestFault, TransferAbi};

use super::fpu::*;
use super::sse::*;

type Exit = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

const NORMALIZE: u32 = 0x0003_0bf0;
/// Pointers to the image's global axes.
const UP: u32 = 0x0046_87a8;

/// `0x11d090(ecx = forward, edx = out)`: an up vector for a forward one, the
/// global up when it points straight up or down.
pub(super) fn generate_up(o: &mut Op<'_>) -> Exit {
    let (forward, out) = (o.c.ecx, o.c.edx);
    o.sub_from(esp, 0x10);
    let sp = o.c.esp;
    o.fld(0x0011_d093, forward, 0)?;
    o.c.eax = o.word(forward, 4)?;
    o.funary(0x0011_d098, unary_op::CHS)?;
    o.set(sp, 4, o.c.eax)?;
    o.fst(0x0011_d09e, sp, 8)?;
    o.fop_m(0x0011_d0a2, arith_op::MUL, sp, 8)?;
    o.fld(0x0011_d0a6, sp, 4)?;
    o.fop_m(0x0011_d0aa, arith_op::MUL, sp, 4)?;
    o.fop_st(0x0011_d0ae, arith_op::ADD, 1, 0, true)?;
    o.funary(0x0011_d0b0, unary_op::SQRT)?;
    o.fst(0x0011_d0b2, sp, 0)?;
    o.funary(0x0011_d0b5, unary_op::ABS)?;
    o.bound(0x0011_d0b7, EPSILON)?;
    let mut global = o.ja();
    if !global {
        o.load(1, sp, 0)?;
        o.zero(4);
        o.load(0, ONE, 0)?;
        o.ucomiss(1, o.lane(4))?;
        o.div(0, 1)?;
        let none = o.equal();
        o.mov(3, 0);
        o.mulm(3, sp, 4)?;
        o.mov(2, 0);
        o.mulm(2, sp, 8)?;
        o.mul(0, 4)?;
        global = none;
    }
    if global {
        o.c.eax = o.word(UP, 0)?;
        o.push(o.c.esi)?;
        let (sp, up) = (o.c.esp, o.c.eax);
        o.copy(esi, (up, 0), (sp, 8))?;
        o.c.esi = o.word(up, 4)?;
        o.c.eax = o.word(up, 8)?;
        o.load(3, sp, 8)?;
        o.set(sp, 0xc, o.c.esi)?;
        o.load(2, sp, 0xc)?;
        o.set(sp, 0x10, o.c.eax)?;
        o.load(0, sp, 0x10)?;
        o.c.esi = o.pop()?;
    }
    o.load(4, forward, 0)?;
    o.load(5, forward, 8)?;
    o.mov(1, 3);
    o.mulm(1, forward, 4)?;
    o.mul(4, 2)?;
    o.sub(1, 4)?;
    o.load(4, forward, 0)?;
    o.mul(5, 3)?;
    o.load(3, forward, 8)?;
    o.mul(4, 0)?;
    o.mulm(0, forward, 4)?;
    o.mul(3, 2)?;
    o.sub(4, 5)?;
    o.sub(3, 0)?;
    o.store(out, 0, 3)?;
    o.store(out, 4, 4)?;
    o.store(out, 8, 1)?;
    o.c.eax = out;
    o.add_to(esp, 0x10);
    o.ret(0)
}

/// Store `xmm2, xmm1, xmm0` at `eax = out` and normalize it.
fn store_and_normalize(o: &mut Op<'_>, out: u32, resume: u32) -> Exit {
    o.c.eax = out;
    for (off, r) in [(0, 2), (4, 1), (8, 0)] {
        o.store(out, off, r)?;
    }
    o.call(NORMALIZE, resume)
}

/// `hint x forward` into `edi`, then normalize.
fn left_from_hint(o: &mut Op<'_>) -> Exit {
    let (hint, forward) = (o.c.ebx, o.c.esi);
    o.load(0, hint, 0)?;
    o.load(1, hint, 4)?;
    o.mulm(1, forward, 0)?;
    o.mulm(0, forward, 4)?;
    o.load(2, hint, 0)?;
    o.mulm(2, forward, 8)?;
    o.load(3, hint, 8)?;
    o.mulm(3, forward, 4)?;
    o.sub(0, 1)?;
    o.load(1, forward, 0)?;
    o.mulm(1, hint, 8)?;
    o.sub(1, 2)?;
    o.load(2, hint, 4)?;
    o.mulm(2, forward, 8)?;
    o.sub(2, 3)?;
    store_and_normalize(o, o.c.edi, 0x0011_d21f)
}

/// `0x11d180(eax = forward, ebx = up hint, esi = out forward, edi = out
/// left, out up)`: unit axes from a forward vector.
pub(super) fn build_axes(o: &mut Op<'_>) -> Exit {
    let (from, forward) = (o.c.eax, o.c.esi);
    o.c.edx = o.word(from, 0)?;
    o.c.ecx = forward;
    o.set(forward, 0, o.c.edx)?;
    o.copy(edx, (from, 4), (forward, 4))?;
    o.c.eax = o.word(from, 8)?;
    o.sub_from(esp, 0xc);
    o.set(forward, 8, o.c.eax)?;
    o.push(o.c.ebp)?;
    o.c.ebp = o.word(o.c.esp, 0x14)?;
    o.c.eax = forward;
    o.call(NORMALIZE, 0x0011_d1a1)
}

/// Whether the component's distance from a global axis is under the
/// threshold. `fld` and `fsub` are those instructions' addresses; `axis`
/// runs between them, as retail's load of the pointer does.
fn near_component(
    o: &mut Op<'_>,
    [fld, fsub]: [u32; 2],
    off: u32,
    axis: impl FnOnce(&mut Op<'_>) -> Result<u32, GuestFault>,
) -> Done {
    o.fld(fld, o.c.esi, off)?;
    let axis = axis(o)?;
    o.fop_m(fsub, arith_op::SUB, axis, off)?;
    // `fsub` is a byte shorter without a displacement.
    let fabs = fsub + if off == 0 { 2 } else { 3 };
    o.funary(fabs, unary_op::ABS)?;
    o.bound(fabs + 2, EPSILON)
}

/// Whether the forward axis is all but the global axis whose pointer at
/// `pointer` is loaded into `reg`.
fn parallel(o: &mut Op<'_>, at: [[u32; 2]; 3], reg: Reg, pointer: u32) -> Result<bool, GuestFault> {
    for (pcs, off) in at.into_iter().zip([0, 4, 8]) {
        near_component(o, pcs, off, |o| {
            if off == 0 {
                *reg(o.c) = o.word(pointer, 0)?;
            }
            Ok(*reg(o.c))
        })?;
        if !o.ja() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The forward axis runs along the hint: cross it with another global axis.
fn left_from_global(o: &mut Op<'_>) -> Exit {
    let first = [
        [0x0011_d230, 0x0011_d238],
        [0x0011_d248, 0x0011_d24b],
        [0x0011_d25c, 0x0011_d25f],
    ];
    let second = [
        [0x0011_d270, 0x0011_d277],
        [0x0011_d287, 0x0011_d28a],
        [0x0011_d29b, 0x0011_d29e],
    ];
    let up = parallel(o, first, ecx, 0x0046_87b0)? || parallel(o, second, eax, 0x0046_87bc)?;
    let sp = o.c.esp;
    if up {
        o.c.eax = o.word(UP, 0)?;
        let v = o.c.eax;
        o.c.edx = o.word(v, 0)?;
        o.c.ecx = o.word(v, 4)?;
        o.set(sp, 4, o.c.edx)?;
        o.c.edx = o.word(v, 8)?;
        o.set(sp, 8, o.c.ecx)?;
        o.set(sp, 0xc, o.c.edx)?;
    } else {
        let v = o.c.ecx;
        o.c.eax = o.word(v, 0)?;
        o.c.edx = o.word(v, 4)?;
        o.set(sp, 4, o.c.eax)?;
        o.c.eax = o.word(v, 8)?;
        o.set(sp, 8, o.c.edx)?;
        o.set(sp, 0xc, o.c.eax)?;
    }
    let forward = o.c.esi;
    o.load(3, sp, 4)?;
    o.load(1, forward, 0)?;
    o.load(4, sp, 8)?;
    o.load(5, forward, 8)?;
    o.load(2, sp, 0xc)?;
    o.mov(0, 3);
    o.mulm(0, forward, 4)?;
    o.mul(1, 4)?;
    o.sub(0, 1)?;
    o.load(1, forward, 0)?;
    o.mul(5, 3)?;
    o.load(3, forward, 8)?;
    o.mul(1, 2)?;
    o.mulm(2, forward, 4)?;
    o.mul(3, 4)?;
    o.sub(1, 5)?;
    o.sub(3, 2)?;
    o.c.eax = o.c.edi;
    let out = o.c.edi;
    for (off, r) in [(0, 3), (4, 1), (8, 0)] {
        o.store(out, off, r)?;
    }
    o.call(NORMALIZE, 0x0011_d340)
}

/// `forward x left` into `ebp`, then normalize.
fn up_from_left(o: &mut Op<'_>) -> Exit {
    let (forward, left) = (o.c.esi, o.c.edi);
    o.load(0, left, 4)?;
    o.load(1, left, 0)?;
    o.mulm(1, forward, 4)?;
    o.mulm(0, forward, 0)?;
    o.load(2, forward, 0)?;
    o.mulm(2, left, 8)?;
    o.load(3, left, 4)?;
    o.mulm(3, forward, 8)?;
    o.sub(0, 1)?;
    o.load(1, forward, 8)?;
    o.mulm(1, left, 0)?;
    o.sub(1, 2)?;
    o.load(2, forward, 4)?;
    o.mulm(2, left, 8)?;
    o.sub(2, 3)?;
    store_and_normalize(o, o.c.ebp, 0x0011_d39a)
}

pub(super) fn build_axes_after(o: &mut Op<'_>) -> Exit {
    match o.pc {
        0x0011_d1a1 => {
            o.ucomiss(0, o.word(ZERO, 0)?)?;
            if o.equal() {
                o.c.ecx = o.word(UP, 0)?;
                let v = o.c.ecx;
                o.c.eax = o.word(v, 0)?;
                o.c.edx = o.c.esi;
                o.set(o.c.edx, 0, o.c.eax)?;
                o.copy(eax, (v, 4), (o.c.edx, 4))?;
                o.copy(ecx, (v, 8), (o.c.edx, 8))?;
            }
            left_from_hint(o)
        }
        0x0011_d21f => {
            o.ucomiss(0, o.word(ZERO, 0)?)?;
            if o.equal() {
                left_from_global(o)
            } else {
                up_from_left(o)
            }
        }
        0x0011_d340 => up_from_left(o),
        _ => {
            o.c.ebp = o.pop()?;
            o.add_to(esp, 0xc);
            o.ret(4)
        }
    }
}

/// `0x143120(esi = forward, edi = left, ebx = up)`: whether the three are
/// finite unit and orthogonal axes.
pub(super) fn valid_axes(o: &mut Op<'_>) -> Exit {
    let v = o.c.esi;
    o.sub_from(esp, 8);
    let sp = o.c.esp;
    o.load(2, v, 4)?;
    o.load(1, v, 8)?;
    o.load(0, v, 0)?;
    o.mov(3, 2);
    o.mul(3, 2)?;
    o.mul(0, 0)?;
    o.add(0, 3)?;
    o.mov(2, 1);
    o.mul(2, 1)?;
    o.add(0, 2)?;
    o.subm(0, ONE, 0)?;
    o.store(sp, 0, 0)?;
    o.c.eax = o.word(sp, 0)? & 0x7f80_0000;
    logic_flags(o.c, o.c.eax);
    sub_flags(o.c, o.c.eax, 0x7f80_0000, 32);
    let finite = o.c.eax != 0x7f80_0000;
    o.store(sp, 4, 0)?;
    if !finite {
        return invalid(o);
    }
    o.fld(0x0014_3171, sp, 4)?;
    o.funary(0x0014_3175, unary_op::ABS)?;
    o.bound(0x0014_3177, 0x0045_dc70)?;
    if !o.ja() {
        return invalid(o);
    }
    o.c.eax = o.c.edi;
    o.call(0x000a_0190, 0x0014_318e)
}

fn invalid(o: &mut Op<'_>) -> Exit {
    o.c.eax = 0;
    logic_flags(o.c, 0);
    o.add_to(esp, 8);
    o.ret(0)
}

/// The dot product of two axes, handed to `0xa0200` to be checked against
/// zero.
fn orthogonal(o: &mut Op<'_>, terms: [((u32, u32), (u32, u32)); 3], resume: u32) -> Exit {
    let add: Scalar = simd::addss;
    let [(a, b), (c, d), (e, f)] = terms;
    o.products([(add, a, b), (add, c, d)])?;
    o.load(1, e.0, e.1)?;
    o.mulm(1, f.0, f.1)?;
    o.push(0)?;
    o.add(0, 1)?;
    o.call(0x000a_0200, resume)
}

pub(super) fn valid_axes_after(o: &mut Op<'_>) -> Exit {
    let al = o.c.eax as u8;
    logic_flags(o.c, al as i8 as u32);
    if al == 0 {
        return invalid(o);
    }
    let (forward, left, up) = (o.c.esi, o.c.edi, o.c.ebx);
    match o.pc {
        0x0014_318e => {
            o.c.eax = up;
            o.call(0x000a_0190, 0x0014_319d)
        }
        0x0014_319d => orthogonal(
            o,
            [
                ((forward, 0), (left, 0)),
                ((left, 8), (forward, 8)),
                ((forward, 4), (left, 4)),
            ],
            0x0014_31d0,
        ),
        0x0014_31d0 => orthogonal(
            o,
            [
                ((left, 0), (up, 0)),
                ((up, 4), (left, 4)),
                ((left, 8), (up, 8)),
            ],
            0x0014_31ff,
        ),
        0x0014_31ff => orthogonal(
            o,
            [
                ((forward, 0), (up, 0)),
                ((up, 8), (forward, 8)),
                ((up, 4), (forward, 4)),
            ],
            0x0014_322e,
        ),
        _ => {
            o.c.eax = 1;
            o.add_to(esp, 8);
            o.ret(0)
        }
    }
}
