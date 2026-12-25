//! `hkSphereCapsuleAgent`: the sphere's centre against the capsule's axis
//! segment, which `0x308830` finds the closest point of.

use x87::abi::{arith_op, unary_op};

use super::frame::{self, Close, EBX, ECX, EDI, EDX, END, HEAD, Record, Reg};
use super::manifold;
use crate::shape_math::{M, R, Step};

/// The closest point of a segment to a point.
const SEGMENT: u32 = 0x30_8830;
/// The squared length below which the direction is made up.
const TINY: u32 = 0x45_dbd8;

const PAIR_OPEN: Record = Record::new(0x2f_09ca, 0x0c, frame::ECX, frame::EAX);
const OPEN: Record = Record::new(0x2f_011f, 0x14, frame::ECX, frame::EAX);
const PAIR_CLOSE: Close = Close::new(0x2f_0ac4, 0x0c, frame::EDX, 0);
const CLOSE: Close = Close::new(0x2f_041c, 0x1c, frame::EAX, 0x10);

/// With the segment's direction in `[esp+40h]` and `[esp+50h]`: its largest
/// component's index in ECX, another in EDX and the last in `third`, leaving
/// the second largest magnitude in `[esp+scratch]`.
fn major_axis(m: &mut M, pc: u32, scratch: u32, third: Reg) -> R {
    m.load_ps(pc, 0, m.sp(0x40))?;
    m.fld_abs(pc + 0x5, TINY)?;
    m.load_ps(pc + 0xb, 1, m.sp(0x50))?;
    m.subps(pc + 0x10, 1, 0)?;
    m.store_ps(pc + 0x13, 1, m.sp(0x20))?;
    m.fld(pc + 0x18, 0x144, m.sp(0x20))?;
    m.funary(pc + 0x1c, 0x1e1, unary_op::ABS)?;
    m.c.ecx = m.or(0, 0);
    m.fld(pc + 0x20, 0x144, m.sp(0x24))?;
    m.funary(pc + 0x24, 0x1e1, unary_op::ABS)?;
    m.c.edx = 1;
    m.fst(pc + 0x2b, 0x154, m.sp(scratch), false)?;
    m.fld(pc + 0x2f, 0x144, m.sp(0x28))?;
    *third(m.c) = 2;
    m.funary(pc + 0x38, 0x1e1, unary_op::ABS)?;
    m.fst(pc + 0x3a, 0x15c, m.sp(0x1c), true)?;
    m.fcomp_next(pc + 0x3e)?;
    if !m.status_parity(5) {
        m.fdrop(pc + 0x47)?;
        m.c.edx = m.or(0, 0);
        m.fld(pc + 0x4b, 0x144, m.sp(scratch))?;
        m.c.ecx = 1;
    }
    m.fld(pc + 0x54, 0x144, m.sp(0x1c))?;
    m.fcomp_next(pc + 0x58)?;
    m.fnstsw();
    m.fdrop(pc + 0x5c)?;
    m.test_ah(5);
    if !m.parity() {
        *third(m.c) = m.c.ecx;
        m.c.ecx = 2;
    }
    Ok(())
}

pub(super) fn closest_method(m: &mut M, pc: u32) -> Step {
    closest(m, pc, 0x2f_0450, 0x10)
}

pub(super) fn closest_static(m: &mut M, pc: u32) -> Step {
    closest(m, pc, 0x2f_0700, 0)
}

/// `getClosestPoints` and its static form, one body at two addresses.
fn closest(m: &mut M, pc: u32, base: u32, pops: u32) -> Step {
    let close = Close::new(base + 0x27a, 0x1c, frame::EDX, pops);
    match pc - base {
        0 => query(m, base),
        0x25 => {
            Record::new(base + 0x1d, 0x18, frame::ECX, frame::EAX).commit(m)?;
            locate(m, base)
        }
        0xc8 => report(m, base, close),
        0x290 => close.resumed(m),
        _ => close.run(m),
    }
}

fn query(m: &mut M, base: u32) -> Step {
    m.frame(base)?;
    m.c.esp = m.sub(m.c.esp, 0x84);
    m.c.ecx = m.r32(base + 0xc, HEAD)?;
    let end = m.r32(base + 0x12, END)?;
    m.cmp(m.c.ecx, end);
    m.push(base + 0x18, m.c.ebx)?;
    m.push(base + 0x19, m.c.esi)?;
    m.push(base + 0x1a, m.c.edi)?;
    let open = Record::new(base + 0x1d, 0x18, frame::ECX, frame::EAX);
    open.open(m, 0x41_2d34)?;
    locate(m, base)
}

fn locate(m: &mut M, base: u32) -> Step {
    m.c.eax = m.arg(base + 0x39, 8)?;
    m.c.edx = m.arg(base + 0x3c, 0xc)?;
    m.c.ecx = m.r32(base + 0x3f, m.c.eax)?;
    m.c.ebx = m.r32(base + 0x41, m.c.edx)?;
    m.c.esi = m.r32(base + 0x43, m.c.eax.wrapping_add(8))?;
    m.w32(base + 0x46, m.sp(0x80), m.c.eax)?;
    m.c.eax = m.r32(base + 0x4d, m.c.edx.wrapping_add(8))?;
    m.w32(base + 0x50, m.sp(0x84), m.c.edx)?;
    m.w32(base + 0x57, m.sp(0x18), m.c.ecx)?;
    m.c.ecx = m.c.ebx.wrapping_add(0x10);
    m.c.edx = m.sp(0x40);
    m.c.esi = m.add(m.c.esi, 0x50);
    m.c.eax = m.add(m.c.eax, 0x20);
    m.c.edx = m.sub(m.c.edx, m.c.ecx);
    m.c.edi = 2;
    frame::transform(m, base + 0x70, [ECX, EDX, EDI])?;
    m.c.edx = m.sp(0x30);
    m.push(base + 0xb7, m.c.edx)?;
    m.c.eax = m.sp(0x54);
    m.push(base + 0xbc, m.c.eax)?;
    m.c.ecx = m.sp(0x48);
    m.push(base + 0xc1, m.c.ecx)?;
    m.push(base + 0xc2, m.c.esi)?;
    m.call(base + 0xc3, SEGMENT, base + 0xc8)
}

/// Report the point to the collector when it is within tolerance.
fn report(m: &mut M, base: u32, close: Close) -> Step {
    m.c.edx = m.stack(base + 0xc8, 0x28)?;
    m.fld(base + 0xcc, 0x142, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.arg(base + 0xcf, 0x10)?;
    m.farith(base + 0xd2, 0x043, arith_op::ADD, m.c.ebx.wrapping_add(0xc))?;
    m.load_ps(base + 0xd5, 0, m.sp(0x40))?;
    m.load_ps(base + 0xda, 2, m.c.esi)?;
    m.subps(base + 0xdd, 2, 0)?;
    m.fld_top(base + 0xe0)?;
    m.movaps(0, 2);
    m.farith(base + 0xe5, 0x040, arith_op::ADD, m.c.eax.wrapping_add(8))?;
    m.mulps(base + 0xe8, 0, 2)?;
    m.pick(1, 0, 0x55);
    m.fld_top(base + 0xf2)?;
    m.movaps(3, 0);
    m.fmul_next(base + 0xf7)?;
    m.addss(base + 0xf9, 1, 0)?;
    m.shufps(3, 0, 0xaa);
    m.c.ecx = m.sp(0x28);
    m.addss(base + 0x105, 3, 1)?;
    m.store_ss(base + 0x109, 3, m.c.ecx)?;
    m.fld(base + 0x10d, 0x144, m.sp(0x28))?;
    m.fcompp(base + 0x111)?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.fnstsw();
    m.fdrop(base + 0x118)?;
    if !m.test_ah(1) {
        m.fdrop(base + 0x278)?;
        return close.run(m);
    }
    m.fld(base + 0x123, 0x144, m.sp(0x18))?;
    m.fcomp(base + 0x127, 0x01d, TINY)?;
    if !m.status_any(0x41) {
        m.fld(base + 0x134, 0x144, m.sp(0x18))?;
        m.funary(base + 0x138, 0x1fa, unary_op::SQRT)?;
    } else {
        major_axis(m, base + 0x13f, 0x18, EDI)?;
        let pick = m.sp(0x20).wrapping_add(m.c.edx.wrapping_mul(4));
        m.fld(base + 0x1a9, 0x144, pick)?;
        m.c.eax = m.r32(base + 0x1ad, m.sp(0x20).wrapping_add(m.c.edi * 4))?;
        m.w32(base + 0x1b1, m.sp(0x70).wrapping_add(m.c.ecx * 4), 0)?;
        m.funary(base + 0x1b9, 0x1e0, unary_op::CHS)?;
        m.w32(base + 0x1bb, m.sp(0x70).wrapping_add(m.c.edx * 4), m.c.eax)?;
        let to = m.sp(0x70).wrapping_add(m.c.edi * 4);
        m.fst(base + 0x1bf, 0x15c, to, true)?;
        m.load_ps(base + 0x1c3, 2, m.sp(0x70))?;
    }
    m.movaps(0, 2);
    m.mulps(base + 0x1cb, 0, 2)?;
    m.pick(1, 0, 0x55);
    m.addss(base + 0x1d5, 1, 0)?;
    m.pick(3, 0, 0xaa);
    m.movaps(0, 3);
    m.addss(base + 0x1e3, 0, 1)?;
    m.store_ps(base + 0x1e7, 0, m.sp(0x20))?;
    m.rsqrtss(1, 0);
    m.c.ecx = m.arg(base + 0x1f0, 0x14)?;
    m.store_ss(base + 0x1f3, 1, m.sp(0x20))?;
    m.load_ps(base + 0x1f9, 1, m.sp(0x20))?;
    m.mulss(base + 0x1fe, 0, 1)?;
    m.mulss(base + 0x202, 0, 1)?;
    m.c.edx = m.r32(base + 0x206, m.c.ecx)?;
    m.constant_ss([base + 0x208, base + 0x210], 3, m.sp(0x1c), 3.0)?;
    m.subss(base + 0x216, 3, 0)?;
    m.constant_ss([base + 0x21a, base + 0x222], 0, m.sp(0x1c), 0.5)?;
    m.mulss(base + 0x228, 0, 1)?;
    m.mulss(base + 0x22c, 0, 3)?;
    m.pick(1, 0, 0);
    m.movaps(0, 1);
    m.mulps(base + 0x23a, 0, 2)?;
    m.store_ps(base + 0x23d, 0, m.sp(0x70))?;
    m.fld(base + 0x242, 0x143, m.c.ebx.wrapping_add(0xc))?;
    m.freg(base + 0x245, 0x0e1, arith_op::SUB, 0, 1)?;
    m.c.eax = m.sp(0x60);
    m.push(base + 0x24b, m.c.eax)?;
    m.fst(base + 0x24c, 0x15c, m.sp(0x20), true)?;
    m.load_ss(base + 0x250, 1, m.sp(0x20))?;
    m.pick(2, 1, 0);
    m.freg(base + 0x25d, 0x0e1, arith_op::SUB, 0, 1)?;
    m.mulps(base + 0x25f, 2, 0)?;
    m.load_ps(base + 0x262, 0, m.c.esi)?;
    m.addps(base + 0x265, 0, 2)?;
    m.store_ps(base + 0x268, 0, m.sp(0x64))?;
    m.fst(base + 0x26d, 0x15c, m.sp(0x70), true)?;
    m.fdrop(base + 0x271)?;
    let add = m.r32(base + 0x273, m.c.edx.wrapping_add(4))?;
    m.call(base + 0x273, add, base + 0x276)
}

pub(super) fn penetrations(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_09b0 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x34);
            m.c.ecx = m.r32(0x2f_09b9, HEAD)?;
            let end = m.r32(0x2f_09bf, END)?;
            m.cmp(m.c.ecx, end);
            m.push(0x2f_09c5, m.c.ebx)?;
            m.push(0x2f_09c6, m.c.esi)?;
            m.push(0x2f_09c7, m.c.edi)?;
            PAIR_OPEN.open(m, 0x41_2d34)?;
            locate_pair(m)
        }
        0x2f_09d2 => {
            PAIR_OPEN.commit(m)?;
            locate_pair(m)
        }
        0x2f_0a68 => {
            m.fld(pc, 0x143, m.c.ebx.wrapping_add(0xc))?;
            m.c.edx = m.stack(0x2f_0a6b, 0x1c)?;
            m.farith(0x2f_0a6f, 0x042, arith_op::ADD, m.c.edx.wrapping_add(0xc))?;
            m.load_ps(0x2f_0a72, 1, m.c.esi)?;
            m.load_ps(0x2f_0a75, 0, m.sp(0x20))?;
            m.subps(0x2f_0a7a, 0, 1)?;
            m.mulps(0x2f_0a7d, 0, 0)?;
            m.fld_top(0x2f_0a80)?;
            m.movaps(1, 0);
            m.fmul_next(0x2f_0a85)?;
            m.shufps(1, 0, 0x55);
            m.movaps(2, 0);
            m.c.eax = m.sp(0x1c);
            m.addss(0x2f_0a92, 1, 0)?;
            m.shufps(2, 0, 0xaa);
            m.addss(0x2f_0a9a, 2, 1)?;
            m.store_ss(0x2f_0a9e, 2, m.c.eax)?;
            m.fld(0x2f_0aa2, 0x144, m.sp(0x1c))?;
            m.fcompp(0x2f_0aa6)?;
            m.c.esp = m.add(m.c.esp, 0x10);
            m.fnstsw();
            m.fdrop(0x2f_0aad)?;
            m.test_ah(5);
            if m.parity() {
                return PAIR_CLOSE.run(m);
            }
            m.c.eax = m.arg(0x2f_0ab4, 0xc)?;
            m.c.ecx = m.arg(0x2f_0ab7, 0x14)?;
            m.c.edx = m.r32(0x2f_0aba, m.c.ecx)?;
            m.push(0x2f_0abc, m.c.eax)?;
            m.c.eax = m.arg(0x2f_0abd, 8)?;
            m.push(0x2f_0ac0, m.c.eax)?;
            let add = m.r32(0x2f_0ac1, m.c.edx.wrapping_add(4))?;
            m.call(0x2f_0ac1, add, 0x2f_0ac4)
        }
        0x2f_0ada => PAIR_CLOSE.resumed(m),
        _ => PAIR_CLOSE.run(m),
    }
}

fn locate_pair(m: &mut M) -> Step {
    m.c.eax = m.arg(0x2f_09e6, 8)?;
    m.c.ecx = m.r32(0x2f_09e9, m.c.eax)?;
    m.c.edx = m.arg(0x2f_09eb, 0xc)?;
    m.c.ebx = m.r32(0x2f_09ee, m.c.edx)?;
    m.c.esi = m.r32(0x2f_09f0, m.c.eax.wrapping_add(8))?;
    m.c.eax = m.r32(0x2f_09f3, m.c.edx.wrapping_add(8))?;
    m.w32(0x2f_09f6, m.sp(0xc), m.c.ecx)?;
    m.c.ecx = m.c.ebx.wrapping_add(0x10);
    m.c.edx = m.sp(0x20);
    m.c.esi = m.add(m.c.esi, 0x50);
    m.c.eax = m.add(m.c.eax, 0x20);
    m.c.edx = m.sub(m.c.edx, m.c.ecx);
    m.c.edi = 2;
    frame::transform(m, 0x2f_0a10, [ECX, EDX, EDI])?;
    m.c.edx = m.sp(0x10);
    m.push(0x2f_0a57, m.c.edx)?;
    m.c.eax = m.sp(0x34);
    m.push(0x2f_0a5c, m.c.eax)?;
    m.c.ecx = m.sp(0x28);
    m.push(0x2f_0a61, m.c.ecx)?;
    m.push(0x2f_0a62, m.c.esi)?;
    m.call(0x2f_0a63, SEGMENT, 0x2f_0a68)
}

pub(super) fn process(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_0100 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x54);
            m.c.eax = m.r32(0x2f_0109, END)?;
            m.push(0x2f_010e, m.c.ebx)?;
            m.w32(0x2f_010f, m.sp(0x10), m.c.ecx)?;
            m.c.ecx = m.r32(0x2f_0113, HEAD)?;
            m.cmp(m.c.ecx, m.c.eax);
            m.push(0x2f_011b, m.c.esi)?;
            m.push(0x2f_011c, m.c.edi)?;
            OPEN.open(m, 0x41_2d34)?;
            enter(m)
        }
        0x2f_0127 => {
            OPEN.commit(m)?;
            enter(m)
        }
        0x2f_0158 => {
            m.c.esp = m.add(m.c.esp, 8);
            segment(m)
        }
        0x2f_01f8 => contact(m),
        0x2f_03d0 => {
            manifold::settle(m, pc, EDI, ECX)?;
            CLOSE.run(m)
        }
        0x2f_0432 => CLOSE.resumed(m),
        _ => {
            m.w16(pc, m.c.esi.wrapping_add(0xc), 0xffff)?;
            CLOSE.run(m)
        }
    }
}

fn enter(m: &mut M) -> Step {
    if let Some(grow) = manifold::reserve(m, 0x2f_013b)? {
        return grow;
    }
    segment(m)
}

/// Claim a contact and find the closest point of the capsule's axis.
fn segment(m: &mut M) -> Step {
    m.c.eax = m.r32(0x2f_015b, m.c.edi.wrapping_add(4))?;
    m.c.ecx = m.r32(0x2f_015e, m.c.edi)?;
    m.c.edx = m.arg(0x2f_0160, 0xc)?;
    m.c.esi = m.c.eax.wrapping_mul(3);
    m.c.esi = m.shl(m.c.esi, 4);
    m.c.esi = m.add(m.c.esi, m.c.ecx);
    m.c.eax = m.inc(m.c.eax);
    m.w32(0x2f_016c, m.c.edi.wrapping_add(4), m.c.eax)?;
    m.c.eax = m.arg(0x2f_016f, 8)?;
    m.c.ecx = m.r32(0x2f_0172, m.c.eax)?;
    m.c.edi = m.r32(0x2f_0174, m.c.eax.wrapping_add(8))?;
    m.c.eax = m.r32(0x2f_0177, m.c.edx.wrapping_add(8))?;
    m.w32(0x2f_017a, m.sp(0x10), m.c.ecx)?;
    m.c.ecx = m.r32(0x2f_017e, m.c.edx)?;
    m.w32(0x2f_0180, m.sp(0x14), m.c.ecx)?;
    m.c.ecx = m.add(m.c.ecx, 0x10);
    m.c.edx = m.sp(0x40);
    m.c.edi = m.add(m.c.edi, 0x50);
    m.c.eax = m.add(m.c.eax, 0x20);
    m.c.edx = m.sub(m.c.edx, m.c.ecx);
    m.c.ebx = 2;
    frame::transform(m, 0x2f_01a0, [ECX, EDX, EBX])?;
    m.c.edx = m.sp(0x30);
    m.push(0x2f_01e7, m.c.edx)?;
    m.c.eax = m.sp(0x54);
    m.push(0x2f_01ec, m.c.eax)?;
    m.c.ecx = m.sp(0x48);
    m.push(0x2f_01f1, m.c.ecx)?;
    m.push(0x2f_01f2, m.c.edi)?;
    m.call(0x2f_01f3, SEGMENT, 0x2f_01f8)
}

/// Fill the claimed contact and give it to the manager, or give it back.
fn contact(m: &mut M) -> Step {
    m.c.edx = m.stack(0x2f_01f8, 0x20)?;
    m.fld(0x2f_01fc, 0x142, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.stack(0x2f_01ff, 0x24)?;
    m.farith(0x2f_0203, 0x040, arith_op::ADD, m.c.eax.wrapping_add(0xc))?;
    m.load_ps(0x2f_0206, 0, m.sp(0x40))?;
    m.c.ecx = m.arg(0x2f_020b, 0x10)?;
    m.load_ps(0x2f_020e, 1, m.c.edi)?;
    m.fld_top(0x2f_0211)?;
    m.subps(0x2f_0213, 1, 0)?;
    m.farith(0x2f_0216, 0x041, arith_op::ADD, m.c.ecx.wrapping_add(8))?;
    m.movaps(0, 1);
    m.mulps(0x2f_021c, 0, 1)?;
    m.movaps(2, 0);
    m.fld_top(0x2f_0222)?;
    m.shufps(2, 0, 0x55);
    m.movaps(3, 0);
    m.fmul_next(0x2f_022b)?;
    m.addss(0x2f_022d, 2, 0)?;
    m.shufps(3, 0, 0xaa);
    m.c.edx = m.sp(0x20);
    m.addss(0x2f_0239, 3, 2)?;
    m.store_ss(0x2f_023d, 3, m.c.edx)?;
    m.fld(0x2f_0241, 0x144, m.sp(0x20))?;
    m.fcompp(0x2f_0245)?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.fnstsw();
    m.fdrop(0x2f_024c)?;
    if !m.test_ah(1) {
        return manifold::release(m, 0x2f_03ef, EDX, CLOSE);
    }
    m.fld(0x2f_0257, 0x144, m.sp(0x10))?;
    m.fcomp(0x2f_025b, 0x01d, TINY)?;
    if !m.status_any(0x41) {
        m.fld(0x2f_0268, 0x144, m.sp(0x10))?;
        m.store_ps(0x2f_026c, 1, m.c.esi.wrapping_add(0x10))?;
        m.funary(0x2f_0270, 0x1fa, unary_op::SQRT)?;
    } else {
        perpendicular(m)?;
    }
    normal(m)?;
    let id = m.r16(0x2f_03b1, m.c.edi.wrapping_add(0xc))?;
    m.cmp16(id, 0xffff);
    m.fdrop(0x2f_03b7)?;
    if !m.zero_flag() {
        manifold::publish(m, 0x2f_03d0, EDI, ECX)?;
        return CLOSE.run(m);
    }
    m.c.eax = m.arg(0x2f_03bb, 0x10)?;
    m.c.ecx = m.r32(0x2f_03be, m.c.edi.wrapping_add(8))?;
    m.c.edx = m.r32(0x2f_03c1, m.c.ecx)?;
    m.push(0x2f_03c3, m.c.esi)?;
    m.push(0x2f_03c4, m.c.eax)?;
    m.c.eax = m.arg(0x2f_03c5, 0xc)?;
    m.push(0x2f_03c8, m.c.eax)?;
    m.c.eax = m.arg(0x2f_03c9, 8)?;
    m.push(0x2f_03cc, m.c.eax)?;
    let add = m.r32(0x2f_03cd, m.c.edx.wrapping_add(4))?;
    m.call(0x2f_03cd, add, 0x2f_03d0)
}

/// Any direction across the axis, for a centre on it.
fn perpendicular(m: &mut M) -> R {
    major_axis(m, 0x2f_0277, 0x10, EBX)?;
    let normal = m.c.esi.wrapping_add(0x10);
    m.w32(0x2f_02e1, normal.wrapping_add(m.c.ecx * 4), 0)?;
    m.c.ecx = m.c.edx.wrapping_mul(4);
    m.fld(0x2f_02f0, 0x144, m.sp(0x20).wrapping_add(m.c.ecx))?;
    m.c.eax = m.c.ebx.wrapping_mul(4);
    m.c.edx = m.r32(0x2f_02fb, m.sp(0x20).wrapping_add(m.c.eax))?;
    m.funary(0x2f_02ff, 0x1e0, unary_op::CHS)?;
    m.w32(0x2f_0301, normal.wrapping_add(m.c.ecx), m.c.edx)?;
    m.fst(0x2f_0305, 0x15c, normal.wrapping_add(m.c.eax), true)
}

/// Normalise the contact's direction and place its point and distance.
fn normal(m: &mut M) -> R {
    m.load_ps(0x2f_0309, 1, m.c.esi.wrapping_add(0x10))?;
    m.c.eax = m.stack(0x2f_030d, 0x14)?;
    m.movaps(0, 1);
    m.mulps(0x2f_0314, 0, 1)?;
    m.pick(2, 0, 0x55);
    m.addss(0x2f_031e, 2, 0)?;
    m.pick(3, 0, 0xaa);
    m.movaps(0, 3);
    m.addss(0x2f_032c, 0, 2)?;
    m.store_ps(0x2f_0330, 0, m.sp(0x20))?;
    m.rsqrtss(2, 0);
    m.store_ss(0x2f_0339, 2, m.sp(0x20))?;
    m.load_ps(0x2f_033f, 2, m.sp(0x20))?;
    m.mulss(0x2f_0344, 0, 2)?;
    m.mulss(0x2f_0348, 0, 2)?;
    m.constant_ss([0x2f_034c, 0x2f_0354], 3, m.sp(0x1c), 3.0)?;
    m.subss(0x2f_035a, 3, 0)?;
    m.constant_ss([0x2f_035e, 0x2f_0366], 0, m.sp(0x1c), 0.5)?;
    m.mulss(0x2f_036c, 0, 2)?;
    m.mulss(0x2f_0370, 0, 3)?;
    m.pick(2, 0, 0);
    m.mulps(0x2f_037b, 2, 1)?;
    m.store_ps(0x2f_037e, 2, m.c.esi.wrapping_add(0x10))?;
    m.fld(0x2f_0382, 0x140, m.c.eax.wrapping_add(0xc))?;
    m.load_ps(0x2f_0385, 1, m.c.esi.wrapping_add(0x10))?;
    m.freg(0x2f_0389, 0x0e1, arith_op::SUB, 0, 1)?;
    m.fst(0x2f_038b, 0x15c, m.sp(0x1c), true)?;
    m.load_ss(0x2f_038f, 0, m.sp(0x1c))?;
    m.pick(2, 0, 0);
    m.freg(0x2f_039c, 0x0e1, arith_op::SUB, 0, 1)?;
    m.load_ps(0x2f_039e, 0, m.c.edi)?;
    m.c.edi = m.stack(0x2f_03a1, 0x18)?;
    m.mulps(0x2f_03a5, 2, 1)?;
    m.addps(0x2f_03a8, 0, 2)?;
    m.store_ps(0x2f_03ab, 0, m.c.esi)?;
    m.fst(0x2f_03ae, 0x15e, m.c.esi.wrapping_add(0xc), true)
}
