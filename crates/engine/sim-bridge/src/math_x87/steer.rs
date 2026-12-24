//! Turning a facing toward a target at a limited rate, and the two-bone
//! reach that moves a limb's matrices to a goal.

use runtime::{GuestFault, TransferAbi};

use super::fpu::*;
use super::sse::*;

type Exit = Result<TransferAbi, GuestFault>;

const ACOS: u32 = 0x0032_2bd8;
const NORMALIZE: u32 = 0x0003_0bf0;
/// A pointer to the zero vector.
const NONE: u32 = 0x0046_87a4;

/// No spin, and the facing is the target.
fn arrive(o: &mut Op<'_>, zero: Reg, from: [Reg; 3]) -> Exit {
    let (spin, out, target) = (o.c.ebx, o.c.esi, o.c.edi);
    *zero(o.c) = o.word(NONE, 0)?;
    let none = *zero(o.c);
    for (reg, off) in from.into_iter().zip([0, 4, 8]) {
        o.copy(reg, (none, off), (spin, off))?;
    }
    for (reg, off) in from.into_iter().zip([0, 4, 8]) {
        o.copy(reg, (target, off), (out, off))?;
    }
    done(o)
}

fn done(o: &mut Op<'_>) -> Exit {
    o.add_to(esp, 0x1c);
    o.ret(0xc)
}

/// `0x11f0d0(esi = facing, edi = target, ebx = spin, dt, rate,
/// acceleration)`.
pub(super) fn turn(o: &mut Op<'_>) -> Exit {
    let (facing, target) = (o.c.esi, o.c.edi);
    o.zero(0);
    o.sub_from(esp, 0x1c);
    let sp = o.c.esp;
    o.comiss(0, o.word(sp, 0x28)?)?;
    if o.c.eflags & 1 == 0 {
        o.comiss(0, o.word(sp, 0x24)?)?;
        if o.c.eflags & 1 == 0 {
            o.c.eax = o.word(NONE, 0)?;
            let none = o.c.eax;
            let spin = o.c.ebx;
            o.copy(ecx, (none, 0), (spin, 0))?;
            o.copy(edx, (none, 4), (spin, 4))?;
            o.copy(eax, (none, 8), (spin, 8))?;
            o.copy(ecx, (target, 0), (facing, 0))?;
            o.copy(edx, (target, 4), (facing, 4))?;
            o.copy(eax, (target, 8), (facing, 8))?;
            return done(o);
        }
    }
    o.load(0, target, 8)?;
    o.mulm(0, facing, 8)?;
    o.load(1, target, 4)?;
    o.mulm(1, facing, 4)?;
    o.add(0, 1)?;
    o.load(1, facing, 0)?;
    o.mulm(1, target, 0)?;
    o.add(0, 1)?;
    o.load(1, 0x0045_dbcc, 0)?;
    // The cosine of the angle, clamped to `[-1, 1]`, into `[esp]`.
    if o.above(1, o.lane(0))? {
        o.mov(0, 1);
        o.store(sp, 0, 0)?;
    } else {
        o.load(2, ONE, 0)?;
        if o.above(0, o.lane(2))? {
            o.mov(0, 2);
            o.store(sp, 0, 0)?;
        } else if o.above(1, o.lane(0))? {
            o.store(sp, 0, 1)?;
        } else {
            let over = o.above(0, o.lane(2))?;
            o.store(sp, 0, 2)?;
            if !over {
                o.store(sp, 0, 0)?;
            }
        }
    }
    o.fld(0x0011_f172, sp, 0)?;
    o.call(ACOS, 0x0011_f17a)
}

/// Twice the angle times the acceleration, against the rate squared: the
/// speed to brake from, then the axis to turn about.
fn braking_speed(o: &mut Op<'_>) -> Exit {
    let (facing, target, sp) = (o.c.esi, o.c.edi, o.c.esp);
    o.fop_m(0x0011_f17a, arith_op::MUL, sp, 0x28)?;
    o.fop_st(0x0011_f17e, arith_op::ADD, 0, 0, false)?;
    o.fld(0x0011_f180, sp, 0x24)?;
    o.fop_m(0x0011_f184, arith_op::MUL, sp, 0x24)?;
    o.fld_st(0x0011_f188, 1)?;
    o.fcomip(0x0011_f18a)?;
    o.fstp_st(0x0011_f18c, 0)?;
    if o.jb() {
        o.funary(0x0011_f1a0, unary_op::SQRT)?;
        o.fstp(0x0011_f1a2, sp, 0x24)?;
    } else {
        o.load(0, sp, 0x24)?;
        o.fstp_st(0x0011_f196, 0)?;
        o.store(sp, 0x24, 0)?;
    }
    // `target x facing`.
    o.load(0, target, 8)?;
    o.mulm(0, facing, 4)?;
    o.load(1, facing, 8)?;
    o.mulm(1, target, 4)?;
    o.sub(0, 1)?;
    o.load(1, target, 8)?;
    o.mulm(1, facing, 0)?;
    o.store(sp, 4, 0)?;
    o.load(0, target, 0)?;
    o.mulm(0, facing, 8)?;
    o.sub(0, 1)?;
    o.load(1, target, 0)?;
    o.mulm(1, facing, 4)?;
    o.store(sp, 8, 0)?;
    o.load(0, facing, 0)?;
    o.mulm(0, target, 4)?;
    o.sub(0, 1)?;
    o.c.eax = sp.wrapping_add(4);
    o.store(sp, 0xc, 0)?;
    o.call(NORMALIZE, 0x0011_f205)
}

/// The change of spin, limited to the acceleration over the step.
fn change_spin(o: &mut Op<'_>) -> Exit {
    let (spin, sp) = (o.c.ebx, o.c.esp);
    o.load(3, sp, 0x24)?;
    o.load(1, sp, 8)?;
    o.load(0, sp, 4)?;
    o.load(2, sp, 0xc)?;
    o.mul(1, 3)?;
    o.store(sp, 8, 1)?;
    o.subm(1, spin, 4)?;
    o.mul(2, 3)?;
    o.mov(4, 1);
    o.mul(0, 3)?;
    o.mul(4, 1)?;
    o.store(sp, 0xc, 2)?;
    o.subm(2, spin, 8)?;
    o.store(sp, 0x14, 1)?;
    o.store(sp, 4, 0)?;
    o.subm(0, spin, 0)?;
    o.store(sp, 0x18, 2)?;
    o.mov(1, 0);
    o.mul(1, 0)?;
    o.store(sp, 0x10, 0)?;
    o.load(0, sp, 0x20)?;
    o.mulm(0, sp, 0x28)?;
    o.mul(2, 2)?;
    o.add(2, 4)?;
    o.add(2, 1)?;
    o.mov(1, 0);
    o.mul(1, 0)?;
    o.mulm(1, 0x0045_dbf0, 0)?;
    o.comiss(1, o.lane(2))?;
    let close = o.c.eflags & 0x41 == 0;
    o.store(sp, 0x24, 2)?;
    o.store(sp, 0x28, 0)?;
    if close {
        if o.above(0, o.lane(3))? {
            return arrive(o, ecx, [edx, eax, ecx]);
        }
        o.c.eax = o.word(sp, 4)?;
        o.c.ecx = o.word(sp, 8)?;
        o.c.edx = spin;
        o.set(spin, 0, o.c.eax)?;
        o.c.eax = o.word(sp, 0xc)?;
        o.set(spin, 4, o.c.ecx)?;
        o.set(spin, 8, o.c.eax)?;
    } else {
        o.fld(0x0011_f2ea, sp, 0x24)?;
        o.funary(0x0011_f2ee, unary_op::SQRT)?;
        o.fop_m(0x0011_f2f0, arith_op::DIVR, sp, 0x28)?;
        for (at, from, off) in [
            (0x0011_f2f4, 0x10, 0),
            (0x0011_f2fe, 0x14, 4),
            (0x0011_f30a, 0x18, 8),
        ] {
            o.fld(at, sp, from)?;
            o.fop_st(at + 4, arith_op::MUL, 0, 1, false)?;
            o.fop_m(at + 6, arith_op::ADD, spin, off)?;
            // `fadd` is a byte shorter without a displacement.
            o.fstp(at + if off == 0 { 8 } else { 9 }, spin, off)?;
        }
        o.fstp_st(0x0011_f316, 0)?;
    }
    o.c.eax = o.word(spin, 8)?;
    o.c.ecx = o.word(spin, 0)?;
    o.c.edx = o.word(spin, 4)?;
    o.set(sp, 0xc, o.c.eax)?;
    o.c.eax = sp.wrapping_add(4);
    o.set(sp, 4, o.c.ecx)?;
    o.set(sp, 8, o.c.edx)?;
    o.call(NORMALIZE, 0x0011_f335)
}

/// Rotate the facing about the spin's axis by this step's angle.
fn rotate(o: &mut Op<'_>) -> Exit {
    let (v, sp) = (o.c.esi, o.c.esp);
    o.mulm(0, sp, 0x20)?;
    o.ucomiss(0, o.word(ZERO, 0)?)?;
    let still = o.equal();
    o.store(sp, 0x24, 0)?;
    if still {
        return done(o);
    }
    o.fld(0x0011_f352, sp, 0x24)?;
    o.load(3, sp, 0xc)?;
    o.funary(0x0011_f35c, unary_op::SIN)?;
    o.load(4, sp, 8)?;
    o.load(0, v, 8)?;
    o.load(1, v, 4)?;
    o.load(5, sp, 4)?;
    o.load(2, v, 0)?;
    o.load(7, v, 4)?;
    o.mul(1, 4)?;
    o.mul(0, 3)?;
    o.add(0, 1)?;
    o.load(1, v, 0)?;
    o.mul(1, 5)?;
    o.add(0, 1)?;
    o.load(1, ONE, 0)?;
    o.mul(7, 5)?;
    o.mul(2, 3)?;
    o.c.eax = v;
    o.fstp(0x0011_f3a7, sp, 0x28)?;
    o.fld(0x0011_f3ab, sp, 0x24)?;
    o.funary(0x0011_f3af, unary_op::COS)?;
    o.fstp(0x0011_f3b1, sp, 0x24)?;
    o.load(6, sp, 0x24)?;
    o.sub(1, 6)?;
    o.mul(0, 1)?;
    o.load(1, v, 8)?;
    o.mul(1, 5)?;
    o.sub(1, 2)?;
    o.load(2, v, 0)?;
    o.mul(2, 4)?;
    o.sub(2, 7)?;
    o.load(7, v, 0)?;
    o.mul(7, 6)?;
    o.load(6, v, 4)?;
    o.mul(5, 0)?;
    o.add(7, 5)?;
    o.load(5, v, 8)?;
    o.mul(6, 3)?;
    o.mul(5, 4)?;
    o.sub(6, 5)?;
    o.load(5, sp, 0x28)?;
    o.mul(6, 5)?;
    o.sub(7, 6)?;
    o.load(6, sp, 0x24)?;
    o.store(v, 0, 7)?;
    o.load(7, v, 4)?;
    o.mul(1, 5)?;
    o.mul(7, 6)?;
    o.mul(4, 0)?;
    o.add(7, 4)?;
    o.sub(7, 1)?;
    o.load(1, v, 8)?;
    o.mul(1, 6)?;
    o.mul(3, 0)?;
    o.add(1, 3)?;
    o.mul(2, 5)?;
    o.sub(1, 2)?;
    o.store(v, 4, 7)?;
    o.store(v, 8, 1)?;
    o.call(NORMALIZE, 0x0011_f45b)
}

pub(super) fn turn_after(o: &mut Op<'_>) -> Exit {
    match o.pc {
        0x0011_f17a => braking_speed(o),
        0x0011_f205 => change_spin(o),
        0x0011_f335 => rotate(o),
        _ => done(o),
    }
}

/// Store `xmm{x}, xmm{y}, xmm{z}` at `eax = out` and normalize it.
fn store_and_normalize(o: &mut Op<'_>, out: u32, [x, y, z]: [usize; 3], resume: u32) -> Exit {
    o.c.eax = out;
    for (off, r) in [(0, x), (4, y), (8, z)] {
        o.store(out, off, r)?;
    }
    o.call(NORMALIZE, resume)
}

fn leave_reach(o: &mut Op<'_>) -> Exit {
    o.c.edi = o.pop()?;
    o.c.esi = o.pop()?;
    o.c.ebx = o.pop()?;
    o.add_to(esp, 0x30);
    o.ret(8)
}

/// `0x120220(eax = end matrix, ecx = root matrix, joint, out joint)`: bend
/// the two bones so the end reaches its goal, rebuilding the root's and the
/// joint's axes.
pub(super) fn reach(o: &mut Op<'_>) -> Exit {
    o.sub_from(esp, 0x30);
    o.push(o.c.ebx)?;
    o.c.ebx = o.c.ecx;
    o.c.ecx = o.word(o.c.esp, 0x3c)?;
    o.push(o.c.esi)?;
    o.c.esi = o.c.eax;
    let (end, root, goal) = (o.c.esi, o.c.ebx, o.c.ecx);
    o.load(2, end, 0x2c)?;
    o.subm(2, root, 0x2c)?;
    o.load(0, end, 0x30)?;
    o.subm(0, root, 0x30)?;
    o.load(1, end, 0x28)?;
    o.subm(1, root, 0x28)?;
    o.c.eax = end.wrapping_add(0x28);
    let position = o.c.eax;
    o.mov(3, 2);
    o.mul(3, 2)?;
    o.mov(2, 1);
    o.mul(2, 1)?;
    o.load(1, goal, 0x30)?;
    o.subm(1, position, 8)?;
    o.mul(0, 0)?;
    o.add(0, 3)?;
    o.load(3, goal, 0x2c)?;
    o.subm(3, position, 4)?;
    o.add(0, 2)?;
    o.load(2, goal, 0x28)?;
    o.subm(2, position, 0)?;
    o.mov(4, 3);
    o.mul(4, 3)?;
    o.mov(3, 2);
    o.mul(3, 2)?;
    o.load(2, root, 0x30)?;
    o.mul(1, 1)?;
    o.add(1, 4)?;
    o.load(4, root, 0x2c)?;
    o.push(o.c.edi)?;
    o.c.edi = o.word(o.c.esp, 0x40)?;
    let (joint, sp) = (o.c.edi, o.c.esp);
    o.subm(4, joint, 0x2c)?;
    o.subm(2, joint, 0x30)?;
    o.add(1, 3)?;
    o.load(3, root, 0x28)?;
    o.subm(3, joint, 0x28)?;
    o.mov(5, 4);
    o.mul(5, 4)?;
    o.mov(4, 3);
    o.mul(2, 2)?;
    o.mul(4, 3)?;
    o.load(3, EPSILON, 0)?;
    o.comiss(0, o.lane(3))?;
    let first = o.c.eflags & 0x41 == 0;
    o.add(2, 5)?;
    o.add(2, 4)?;
    o.set(sp, 0x20, position)?;
    o.store(sp, 0x14, 0)?;
    o.store(sp, 0xc, 1)?;
    o.store(sp, 0x18, 2)?;
    if !first || !o.above(1, o.lane(3))? || !o.above(2, o.lane(3))? {
        return leave_reach(o);
    }
    o.fld(0x0012_0315, sp, 0x14)?;
    o.load(3, ONE, 0)?;
    o.funary(0x0012_0321, unary_op::SQRT)?;
    for (r, from, off) in [
        (0, joint, 0x28),
        (1, joint, 0x2c),
        (2, joint, 0x30),
        (5, end, 0x2c),
        (6, end, 0x30),
    ] {
        o.load(r, from, off)?;
        o.subm(r, root, off)?;
    }
    o.load(4, position, 0)?;
    o.subm(4, root, 0x28)?;
    o.c.eax = sp.wrapping_add(0x30);
    o.fstp(0x0012_0362, sp, 0x10)?;
    o.fld(0x0012_0366, sp, 0xc)?;
    o.funary(0x0012_036a, unary_op::SQRT)?;
    o.fstp(0x0012_036c, sp, 0x14)?;
    o.fld(0x0012_0370, sp, 0x18)?;
    o.funary(0x0012_0374, unary_op::SQRT)?;
    o.fstp(0x0012_0376, sp, 0xc)?;
    o.with(simd::divss, 3, sp, 0xc)?;
    o.mul(2, 3)?;
    o.mul(0, 3)?;
    o.mul(1, 3)?;
    // The normal of the plane through the root, joint and end.
    o.mov(7, 2);
    o.mov(3, 1);
    o.mul(3, 6)?;
    o.mul(7, 5)?;
    o.sub(3, 7)?;
    o.store(sp, 0x30, 3)?;
    o.mov(3, 0);
    o.store(sp, 0x24, 0)?;
    o.store(sp, 0x2c, 2)?;
    o.store(sp, 0x28, 1)?;
    o.mul(2, 4)?;
    o.mul(3, 6)?;
    o.mul(0, 5)?;
    o.mul(1, 4)?;
    o.sub(2, 3)?;
    o.sub(0, 1)?;
    o.store(sp, 0x34, 2)?;
    o.store(sp, 0x38, 0)?;
    o.call(NORMALIZE, 0x0012_03e2)
}

/// Place the joint where the two bone lengths meet, then point the root's
/// forward axis at it.
fn place_joint(o: &mut Op<'_>) -> Exit {
    let (root, joint, sp) = (o.c.ebx, o.c.edi, o.c.esp);
    o.load(4, sp, 0x34)?;
    o.load(0, sp, 0x38)?;
    o.load(7, sp, 0x2c)?;
    o.load(6, sp, 0x28)?;
    o.load(5, sp, 0x24)?;
    o.mov(2, 0);
    o.mov(1, 4);
    o.mul(2, 6)?;
    o.mul(1, 7)?;
    o.sub(1, 2)?;
    o.load(2, sp, 0x30)?;
    o.mul(0, 5)?;
    o.mov(3, 2);
    o.mul(3, 7)?;
    o.sub(0, 3)?;
    o.mov(3, 0);
    o.load(0, sp, 0x14)?;
    o.addm(0, sp, 0x10)?;
    o.mulm(0, 0x0045_dc9c, 0)?;
    o.mul(4, 5)?;
    o.mul(2, 6)?;
    o.sub(2, 4)?;
    o.load(4, sp, 0xc)?;
    // A goal past the reach pulls the joint along toward it.
    if o.above(4, o.lane(0))? {
        for (dir, off) in [(5, 0x28), (6, 0x2c), (7, 0x30)] {
            o.mov(4, 0);
            o.mul(4, dir)?;
            o.addm(4, root, off)?;
            o.store(joint, off, 4)?;
        }
        o.store(sp, 0xc, 0)?;
        o.mov(4, 0);
    }
    o.load(7, sp, 0x10)?;
    o.mul(7, 7)?;
    o.store(sp, 0x18, 7)?;
    o.mov(0, 4);
    o.mul(0, 4)?;
    o.load(4, sp, 0x14)?;
    o.add(0, 7)?;
    o.mov(7, 4);
    o.mul(7, 4)?;
    o.load(4, sp, 0xc)?;
    o.sub(0, 7)?;
    o.mov(7, 4);
    o.mulm(7, TWO, 0)?;
    o.div(0, 7)?;
    o.sub(4, 0)?;
    o.store(sp, 0x14, 4)?;
    o.load(4, sp, 0x18)?;
    o.mov(7, 0);
    o.mul(7, 0)?;
    o.sub(4, 7)?;
    o.comiss(4, o.word(EPSILON, 0)?)?;
    let flat = o.c.eflags & 1 != 0;
    o.store(sp, 0x18, 4)?;
    if flat {
        o.zero(4);
    } else {
        o.fld(0x0012_04fc, sp, 0x18)?;
        o.funary(0x0012_0500, unary_op::SQRT)?;
        o.fstp(0x0012_0502, sp, 0x18)?;
        o.load(4, sp, 0x18)?;
    }
    o.mul(1, 4)?;
    o.mov(7, 0);
    o.store(sp, 0x18, 1)?;
    o.mul(7, 5)?;
    o.add(7, 1)?;
    o.mov(1, 0);
    o.mulm(0, sp, 0x2c)?;
    o.push(o.c.ebp)?;
    let sp = o.c.esp;
    o.c.ebp = root.wrapping_add(4);
    let forward = o.c.ebp;
    o.mul(3, 4)?;
    o.mul(2, 4)?;
    o.mul(1, 6)?;
    o.add(1, 3)?;
    o.add(0, 2)?;
    o.c.eax = forward;
    o.c.edi = root.wrapping_add(0x1c);
    o.store(forward, 0, 7)?;
    o.store(sp, 0x10, 3)?;
    o.store(forward, 4, 1)?;
    o.store(sp, 0x20, 2)?;
    o.store(forward, 8, 0)?;
    o.call(NORMALIZE, 0x0012_056c)
}

/// The root's up axis from its forward and old left.
fn root_up(o: &mut Op<'_>) -> Exit {
    let (root, forward) = (o.c.ebx, o.c.ebp);
    o.load(0, root, 0x14)?;
    o.load(1, forward, 4)?;
    o.mulm(1, root, 0x10)?;
    o.mulm(0, forward, 0)?;
    o.load(2, root, 0x18)?;
    o.mulm(2, forward, 0)?;
    o.load(3, forward, 8)?;
    o.mulm(3, root, 0x14)?;
    o.sub(0, 1)?;
    o.load(1, forward, 8)?;
    o.mulm(1, root, 0x10)?;
    o.sub(1, 2)?;
    o.load(2, forward, 4)?;
    o.mulm(2, root, 0x18)?;
    o.sub(2, 3)?;
    store_and_normalize(o, o.c.edi, [2, 1, 0], 0x0012_05c9)
}

/// The root's left axis, then the end's goal and the joint's forward axis.
fn root_left(o: &mut Op<'_>) -> Exit {
    let (root, forward, up, sp) = (o.c.ebx, o.c.ebp, o.c.edi, o.c.esp);
    o.load(1, up, 4)?;
    o.mulm(1, forward, 0)?;
    o.load(0, forward, 4)?;
    o.mulm(0, up, 0)?;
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
    o.store(root, 0x14, 1)?;
    o.store(root, 0x18, 0)?;
    o.load(0, sp, 0x14)?;
    o.sub(2, 3)?;
    o.store(root, 0x10, 2)?;
    o.mov(1, 0);
    o.mulm(1, forward, 0)?;
    o.addm(1, root, 0x28)?;
    o.store(sp, 0x34, 1)?;
    for (off, to, at) in [(4, 0x2c, 0x38), (8, 0x30, 0x3c)] {
        o.load(1, forward, off)?;
        o.mul(1, 0)?;
        o.addm(1, root, to)?;
        if at == 0x3c {
            o.load(0, sp, 0x18)?;
        }
        o.store(sp, at, 1)?;
    }
    let end = o.c.esi;
    o.mov(1, 0);
    o.mulm(1, sp, 0x28)?;
    o.subm(1, sp, 0x1c)?;
    o.c.ebx = end.wrapping_add(4);
    let forward = o.c.ebx;
    o.store(forward, 0, 1)?;
    o.c.edi = end.wrapping_add(0x1c);
    o.mov(1, 0);
    o.mulm(1, sp, 0x2c)?;
    o.mulm(0, sp, 0x30)?;
    o.subm(1, sp, 0x10)?;
    o.subm(0, sp, 0x20)?;
    o.c.eax = forward;
    o.store(forward, 4, 1)?;
    o.store(forward, 8, 0)?;
    o.call(NORMALIZE, 0x0012_06aa)
}

fn joint_up(o: &mut Op<'_>) -> Exit {
    let (end, forward) = (o.c.esi, o.c.ebx);
    o.load(0, forward, 0)?;
    o.load(1, end, 0x10)?;
    o.mulm(1, forward, 4)?;
    o.mulm(0, end, 0x14)?;
    o.load(2, forward, 0)?;
    o.mulm(2, end, 0x18)?;
    o.load(3, forward, 8)?;
    o.mulm(3, end, 0x14)?;
    o.sub(0, 1)?;
    o.load(1, end, 0x10)?;
    o.mulm(1, forward, 8)?;
    o.sub(1, 2)?;
    o.load(2, forward, 4)?;
    o.mulm(2, end, 0x18)?;
    o.sub(2, 3)?;
    store_and_normalize(o, o.c.edi, [2, 1, 0], 0x0012_0705)
}

/// The joint's left axis, its position, and the joint matrix copied out.
fn finish(o: &mut Op<'_>) -> Exit {
    let (end, forward, up, sp) = (o.c.esi, o.c.ebx, o.c.edi, o.c.esp);
    o.load(0, forward, 4)?;
    o.mulm(0, up, 0)?;
    o.load(1, forward, 0)?;
    o.mulm(1, up, 4)?;
    o.load(2, forward, 8)?;
    o.mulm(2, up, 0)?;
    o.load(3, forward, 4)?;
    o.mulm(3, up, 8)?;
    o.c.eax = o.word(sp, 0x24)?;
    o.c.ecx = o.word(sp, 0x34)?;
    o.c.edx = o.word(sp, 0x38)?;
    o.sub(0, 1)?;
    o.load(1, forward, 0)?;
    o.mulm(1, up, 8)?;
    o.sub(1, 2)?;
    o.load(2, forward, 8)?;
    o.mulm(2, up, 4)?;
    o.c.edi = o.word(sp, 0x48)?;
    o.store(end, 0x14, 1)?;
    o.store(end, 0x18, 0)?;
    o.sub(2, 3)?;
    o.store(end, 0x10, 2)?;
    o.c.esi = o.word(sp, 0x44)?;
    let position = o.c.eax;
    o.set(position, 0, o.c.ecx)?;
    o.c.ecx = o.word(sp, 0x3c)?;
    o.set(position, 4, o.c.edx)?;
    o.set(position, 8, o.c.ecx)?;
    o.c.ecx = 13;
    o.rep_movsd()?;
    o.c.ebp = o.pop()?;
    leave_reach(o)
}

pub(super) fn reach_after(o: &mut Op<'_>) -> Exit {
    match o.pc {
        0x0012_03e2 => place_joint(o),
        0x0012_056c => root_up(o),
        0x0012_05c9 => root_left(o),
        0x0012_06aa => joint_up(o),
        _ => finish(o),
    }
}
