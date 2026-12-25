//! `hkSphereBoxAgent`: the sphere's centre in the box's space, which
//! `0x2da660` transforms it into, against the half extents at `[box + 10h]`.

use x87::abi::{arith_op, unary_op};

use super::frame::{self, Close, EAX, EBX, END, HEAD, Record};
use super::manifold;
use crate::shape_math::{M, R, Step};

/// `hkTransform::inverseTransformPosition`.
const TO_LOCAL: u32 = 0x2d_a660;
/// Four sign bits, and four absolute value masks.
const SIGNS: u32 = 0x41_24a0;
const MAGNITUDES: u32 = 0x45_5940;
/// Zero.
const ZERO: u32 = 0x45_dbd8;
/// The timer record's label.
const LABEL: u32 = 0x41_2de0;

/// From `movaps xmm0, xmm2` at `pc`, with the centre's excess over the half
/// extents in XMM2 and the radii in ST0: leave the reciprocal length in
/// XMM1, the length less the radii in ST0 and the length in `[esp + slot]`.
fn separation(m: &mut M, pc: u32, slot: u32) -> R {
    m.movaps(0, 2);
    m.mulps(pc + 0x3, 0, 2)?;
    m.pick(1, 0, 0x55);
    m.addss(pc + 0xd, 1, 0)?;
    m.pick(4, 0, 0xaa);
    m.movaps(0, 4);
    m.addss(pc + 0x1b, 0, 1)?;
    m.store_ps(pc + 0x1f, 0, m.sp(0x20))?;
    m.rsqrtss(1, 0);
    m.store_ss(pc + 0x28, 1, m.sp(0x20))?;
    m.load_ps(pc + 0x2e, 1, m.sp(0x20))?;
    m.movaps(4, 0);
    m.mulss(pc + 0x36, 4, 1)?;
    m.mulss(pc + 0x3a, 4, 1)?;
    m.constant_ss([pc + 0x3e, pc + 0x46], 5, m.sp(slot), 3.0)?;
    m.subss(pc + 0x4c, 5, 4)?;
    m.constant_ss([pc + 0x50, pc + 0x58], 4, m.sp(slot), 0.5)?;
    m.mulss(pc + 0x5e, 4, 1)?;
    m.movaps(1, 4);
    m.mulss(pc + 0x65, 1, 5)?;
    m.c.eax = m.sp(slot);
    m.shufps(1, 1, 0);
    m.mulss(pc + 0x71, 0, 1)?;
    m.store_ss(pc + 0x75, 0, m.c.eax)?;
    m.farith(pc + 0x79, 0x06c, arith_op::SUBR, m.sp(slot))
}

/// From the `movaps xmm0, [signs]` at `pc`: the unit excess with the
/// centre's signs taken away, rotated into world space and left in XMM0.
/// `body` is the box's body, and `into` the register its motion goes in.
fn outward(m: &mut M, pc: u32, body: u32, into: frame::Reg) -> R {
    m.load_ps(pc, 0, SIGNS)?;
    *into(m.c) = m.r32(pc + 0x7, body.wrapping_add(8))?;
    m.load_ps(pc + 0xa, 4, SIGNS)?;
    m.andps(3, m.x(0));
    m.mulps(pc + 0x14, 1, 2)?;
    let columns = *into(m.c);
    m.load_ps(pc + 0x17, 2, columns.wrapping_add(0x40))?;
    m.xorps(1, m.x(3));
    m.load_ps(pc + 0x1e, 3, columns.wrapping_add(0x30))?;
    m.movaps(0, 1);
    m.xorps(0, m.x(4));
    m.pick(1, 0, 0xaa);
    *into(m.c) = m.add(columns, 0x20);
    m.mulps(pc + 0x32, 2, 1)?;
    m.pick(1, 0, 0x55);
    m.mulps(pc + 0x3c, 3, 1)?;
    m.pick(1, 0, 0);
    let first = *into(m.c);
    m.load_ps(pc + 0x46, 0, first)?;
    m.mulps(pc + 0x49, 0, 1)?;
    m.addps(pc + 0x4c, 0, 3)?;
    m.addps(pc + 0x4f, 0, 2)
}

const PAIR_OPEN: Record = Record::new(0x2f_23da, 0x18, frame::ECX, frame::EAX);
const PAIR_CLOSE: Close = Close::new(0x2f_24ce, 0x1c, frame::EDX, 0);
const CLOSE: Close = Close::new(0x2f_1e6b, 0x1c, frame::EAX, 0x10);
const OPEN: Record = Record::new(0x2f_1b9f, 0x14, frame::ECX, frame::EAX);

/// From the `fld [esp+20h]` at `pc`, for a centre inside the box: the face
/// it is nearest, its column in XMM0 and its index in EAX, leaving the
/// centre's depth below that face in ST0 and then loading the centre's
/// coordinate. `shape` is in ECX, `body` holds the box's body and the
/// depths pass through `[esp + x]` and `[esp + x + 4]`.
fn face(m: &mut M, pc: u32, body: u32, x: u32) -> R {
    let y = x + 4;
    let depth = |m: &mut M, at: u32, from: u32, half: u32| -> R {
        m.fld(at, 0x144, m.sp(from))?;
        m.farith(at + 4, 0x061, arith_op::SUB, m.c.ecx.wrapping_add(half))
    };
    m.fld(pc, 0x144, m.sp(0x20))?;
    m.c.edx = m.r32(pc + 0x4, body.wrapping_add(8))?;
    m.farith(pc + 0x7, 0x061, arith_op::SUB, m.c.ecx.wrapping_add(0x10))?;
    m.fst(pc + 0xa, 0x15c, m.sp(x), true)?;
    depth(m, pc + 0xe, 0x24, 0x14)?;
    m.fst(pc + 0x15, 0x15c, m.sp(y), true)?;
    depth(m, pc + 0x19, 0x28, 0x18)?;
    m.fld(pc + 0x20, 0x144, m.sp(x))?;
    m.fcomp(pc + 0x24, 0x05c, m.sp(y))?;
    let mut column = None;
    if !m.status_any(0x41) {
        m.fld(pc + 0x2f, 0x144, m.sp(x))?;
        m.fcomp_next(pc + 0x33)?;
        if !m.status_any(0x41) {
            m.load_ps(pc + 0x3c, 0, m.c.edx.wrapping_add(0x20))?;
            m.fdrop(pc + 0x40)?;
            m.fld(pc + 0x42, 0x144, m.sp(x))?;
            m.c.eax = m.or(0, 0);
            column = Some(0);
        }
    } else {
        m.fld(pc + 0x4a, 0x144, m.sp(y))?;
        m.fcomp_next(pc + 0x4e)?;
        if !m.status_any(0x41) {
            m.load_ps(pc + 0x57, 0, m.c.edx.wrapping_add(0x30))?;
            m.fdrop(pc + 0x5b)?;
            m.fld(pc + 0x5d, 0x144, m.sp(y))?;
            m.c.eax = 1;
            column = Some(1);
        }
    }
    if column.is_none() {
        m.load_ps(pc + 0x68, 0, m.c.edx.wrapping_add(0x40))?;
        m.c.eax = 2;
    }
    let coordinate = m.sp(0x30).wrapping_add(m.c.eax * 4);
    m.fld(pc + 0x71, 0x144, coordinate)
}

pub(super) fn closest_method(m: &mut M, pc: u32) -> Step {
    closest(m, pc, 0x2f_1ea0, 0x10)
}

pub(super) fn closest_static(m: &mut M, pc: u32) -> Step {
    closest(m, pc, 0x2f_2130, 0)
}

/// `getClosestPoints` and its static form, one body at two addresses.
fn closest(m: &mut M, pc: u32, base: u32, pops: u32) -> Step {
    let close = Close::new(base + 0x258, 0x1c, frame::EAX, pops);
    match pc - base {
        0 => {
            m.frame(base)?;
            m.c.esp = m.sub(m.c.esp, 0x64);
            m.c.ecx = m.r32(base + 0x9, HEAD)?;
            let end = m.r32(base + 0xf, END)?;
            m.cmp(m.c.ecx, end);
            m.push(base + 0x15, m.c.ebx)?;
            m.push(base + 0x16, m.c.esi)?;
            m.push(base + 0x17, m.c.edi)?;
            let open = Record::new(base + 0x1a, 0x1c, frame::ECX, frame::EAX);
            open.open(m, LABEL)?;
            locate(m, base)
        }
        0x22 => {
            Record::new(base + 0x1a, 0x1c, frame::ECX, frame::EAX).commit(m)?;
            locate(m, base)
        }
        0x5b => report(m, base, close),
        0x26e => close.resumed(m),
        _ => close.run(m),
    }
}

fn locate(m: &mut M, base: u32) -> Step {
    m.c.ebx = m.arg(base + 0x36, 8)?;
    m.c.esi = m.arg(base + 0x39, 0xc)?;
    m.c.edi = m.r32(base + 0x3c, m.c.ebx.wrapping_add(8))?;
    m.c.ecx = m.r32(base + 0x3f, m.c.esi.wrapping_add(8))?;
    m.c.edi = m.add(m.c.edi, 0x50);
    m.c.ecx = m.add(m.c.ecx, 0x20);
    m.push(base + 0x48, m.c.edi)?;
    m.push(base + 0x49, m.c.ecx)?;
    m.c.ecx = m.sp(0x38);
    m.w32(base + 0x4e, m.sp(0x68), m.c.ebx)?;
    m.w32(base + 0x52, m.sp(0x6c), m.c.esi)?;
    m.call(base + 0x56, TO_LOCAL, base + 0x5b)
}

fn report(m: &mut M, base: u32, close: Close) -> Step {
    m.load_ps(base + 0x5b, 1, MAGNITUDES)?;
    m.load_ps(base + 0x62, 3, m.sp(0x30))?;
    m.c.ecx = m.r32(base + 0x67, m.c.esi)?;
    m.c.ebx = m.r32(base + 0x69, m.c.ebx)?;
    m.movaps(0, 3);
    m.andps(0, m.x(1));
    m.load_ps(base + 0x71, 1, m.c.ecx.wrapping_add(0x10))?;
    m.movaps(2, 0);
    m.minps(base + 0x78, 2, 1)?;
    m.subps(base + 0x7b, 2, 0)?;
    m.c.edx = m.movmskps(2);
    let outside = m.test8(m.c.edx as u8 & 7);
    m.store_ps(base + 0x84, 0, m.sp(0x20))?;
    if outside {
        m.fld(base + 0x8f, 0x141, m.c.ecx.wrapping_add(0xc))?;
        m.c.ecx = m.arg(base + 0x92, 0x10)?;
        m.farith(base + 0x95, 0x043, arith_op::ADD, m.c.ebx.wrapping_add(0xc))?;
        separation(m, base + 0x98, 0x1c)?;
        m.fld_top(base + 0x115)?;
        m.fcomp(base + 0x117, 0x059, m.c.ecx.wrapping_add(8))?;
        if !m.status_any(0x41) {
            m.fdrop(base + 0x256)?;
            return close.run(m);
        }
        let body = m.c.esi;
        outward(m, base + 0x125, body, frame::ESI)?;
        m.store_ps(base + 0x177, 0, m.sp(0x50))?;
    } else {
        let body = m.c.esi;
        face(m, base + 0x181, body, 0x18)?;
        m.store_ps(base + 0x1f6, 0, m.sp(0x50))?;
        m.fcomp(base + 0x1fb, 0x01d, ZERO)?;
        if !m.status_parity(5) {
            m.load_ps(base + 0x208, 1, SIGNS)?;
            m.xorps(0, m.x(1));
            m.store_ps(base + 0x212, 0, m.sp(0x50))?;
        }
        m.farith(
            base + 0x217,
            0x061,
            arith_op::SUB,
            m.c.ecx.wrapping_add(0xc),
        )?;
        m.farith(
            base + 0x21a,
            0x063,
            arith_op::SUB,
            m.c.ebx.wrapping_add(0xc),
        )?;
    }
    m.c.ecx = m.arg(base + 0x21d, 0x14)?;
    m.fld_top(base + 0x220)?;
    m.c.eax = m.r32(base + 0x222, m.c.ecx)?;
    m.funary(base + 0x224, 0x1e0, unary_op::CHS)?;
    m.farith(
        base + 0x226,
        0x063,
        arith_op::SUB,
        m.c.ebx.wrapping_add(0xc),
    )?;
    m.c.edx = m.sp(0x40);
    m.push(base + 0x22d, m.c.edx)?;
    m.fst(base + 0x22e, 0x15c, m.sp(0x20), true)?;
    m.load_ss(base + 0x232, 1, m.sp(0x20))?;
    m.pick(2, 1, 0);
    m.mulps(base + 0x23f, 2, 0)?;
    m.load_ps(base + 0x242, 0, m.c.edi)?;
    m.addps(base + 0x245, 0, 2)?;
    m.store_ps(base + 0x248, 0, m.sp(0x44))?;
    m.fst(base + 0x24d, 0x15c, m.sp(0x50), true)?;
    let add = m.r32(base + 0x251, m.c.eax.wrapping_add(4))?;
    m.call(base + 0x251, add, base + 0x254)
}

pub(super) fn penetrations(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_23c0 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x24);
            m.c.ecx = m.r32(0x2f_23c9, HEAD)?;
            let end = m.r32(0x2f_23cf, END)?;
            m.cmp(m.c.ecx, end);
            m.push(0x2f_23d5, m.c.ebx)?;
            m.push(0x2f_23d6, m.c.esi)?;
            m.push(0x2f_23d7, m.c.edi)?;
            PAIR_OPEN.open(m, LABEL)?;
            localise_pair(m)
        }
        0x2f_23e2 => {
            PAIR_OPEN.commit(m)?;
            localise_pair(m)
        }
        0x2f_241b => overlap(m),
        0x2f_24e4 => PAIR_CLOSE.resumed(m),
        _ => PAIR_CLOSE.run(m),
    }
}

fn localise_pair(m: &mut M) -> Step {
    m.c.eax = m.arg(0x2f_23f6, 8)?;
    m.c.edi = m.arg(0x2f_23f9, 0xc)?;
    m.c.esi = m.r32(0x2f_23fc, m.c.eax.wrapping_add(8))?;
    m.c.ecx = m.r32(0x2f_23ff, m.c.eax)?;
    m.c.edx = m.r32(0x2f_2401, m.c.edi.wrapping_add(8))?;
    m.c.ebx = m.r32(0x2f_2404, m.c.edi)?;
    m.c.esi = m.add(m.c.esi, 0x50);
    m.push(0x2f_2409, m.c.esi)?;
    m.c.edx = m.add(m.c.edx, 0x20);
    m.w32(0x2f_240d, m.sp(0x1c), m.c.ecx)?;
    m.push(0x2f_2411, m.c.edx)?;
    m.c.ecx = m.sp(0x28);
    m.call(0x2f_2416, TO_LOCAL, 0x2f_241b)
}

/// Report the pair when the box's nearest point is within the radii.
fn overlap(m: &mut M) -> Step {
    m.fld(0x2f_241b, 0x143, m.c.ebx.wrapping_add(0xc))?;
    m.load_ps(0x2f_241e, 0, m.sp(0x20))?;
    m.load_ps(0x2f_2423, 1, SIGNS)?;
    m.load_ps(0x2f_242a, 3, MAGNITUDES)?;
    m.c.eax = m.r32(0x2f_2431, m.c.edi.wrapping_add(8))?;
    m.load_ps(0x2f_2434, 4, m.c.eax.wrapping_add(0x40))?;
    m.c.ecx = m.stack(0x2f_2438, 0x18)?;
    m.farith(0x2f_243c, 0x041, arith_op::ADD, m.c.ecx.wrapping_add(0xc))?;
    m.movaps(2, 0);
    m.andps(2, m.x(1));
    m.load_ps(0x2f_2445, 1, m.c.ebx.wrapping_add(0x10))?;
    m.andps(0, m.x(3));
    m.fld_top(0x2f_244c)?;
    m.minps(0x2f_244e, 0, 1)?;
    m.fmul_next(0x2f_2451)?;
    m.load_ps(0x2f_2453, 1, m.c.esi)?;
    m.xorps(0, m.x(2));
    m.load_ps(0x2f_2459, 2, m.c.eax.wrapping_add(0x50))?;
    m.c.eax = m.add(m.c.eax, 0x20);
    m.pick(3, 0, 0xaa);
    m.mulps(0x2f_2467, 4, 3)?;
    m.load_ps(0x2f_246a, 3, m.c.eax.wrapping_add(0x10))?;
    m.addps(0x2f_246e, 4, 2)?;
    m.pick(2, 0, 0x55);
    m.mulps(0x2f_2478, 3, 2)?;
    m.pick(2, 0, 0);
    m.load_ps(0x2f_2482, 0, m.c.eax)?;
    m.mulps(0x2f_2485, 0, 2)?;
    m.addps(0x2f_2488, 0, 3)?;
    m.addps(0x2f_248b, 0, 4)?;
    m.subps(0x2f_248e, 0, 1)?;
    m.mulps(0x2f_2491, 0, 0)?;
    m.pick(1, 0, 0x55);
    m.movaps(2, 0);
    m.c.eax = m.sp(0x1c);
    m.addss(0x2f_24a2, 1, 0)?;
    m.shufps(2, 0, 0xaa);
    m.addss(0x2f_24aa, 2, 1)?;
    m.store_ss(0x2f_24ae, 2, m.c.eax)?;
    m.fld(0x2f_24b2, 0x144, m.sp(0x1c))?;
    m.fcompp(0x2f_24b6)?;
    m.fnstsw();
    m.fdrop(0x2f_24ba)?;
    m.test_ah(5);
    if m.parity() {
        return PAIR_CLOSE.run(m);
    }
    m.c.ecx = m.arg(0x2f_24c1, 0x14)?;
    m.c.eax = m.arg(0x2f_24c4, 8)?;
    m.c.edx = m.r32(0x2f_24c7, m.c.ecx)?;
    m.push(0x2f_24c9, m.c.edi)?;
    m.push(0x2f_24ca, m.c.eax)?;
    let add = m.r32(0x2f_24cb, m.c.edx.wrapping_add(4))?;
    m.call(0x2f_24cb, add, 0x2f_24ce)
}

pub(super) fn process(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2f_1b80 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x34);
            m.c.eax = m.r32(0x2f_1b89, END)?;
            m.push(0x2f_1b8e, m.c.ebx)?;
            m.w32(0x2f_1b8f, m.sp(0x10), m.c.ecx)?;
            m.c.ecx = m.r32(0x2f_1b93, HEAD)?;
            m.cmp(m.c.ecx, m.c.eax);
            m.push(0x2f_1b9b, m.c.esi)?;
            m.push(0x2f_1b9c, m.c.edi)?;
            OPEN.open(m, LABEL)?;
            enter(m)
        }
        0x2f_1ba7 => {
            OPEN.commit(m)?;
            enter(m)
        }
        0x2f_1bd8 => {
            m.c.esp = m.add(m.c.esp, 8);
            localise(m)
        }
        0x2f_1c09 => contact(m),
        0x2f_1e1f => {
            manifold::settle(m, pc, EBX, EAX)?;
            CLOSE.run(m)
        }
        0x2f_1e81 => CLOSE.resumed(m),
        _ => {
            m.w16(pc, m.c.esi.wrapping_add(0xc), 0xffff)?;
            CLOSE.run(m)
        }
    }
}

fn enter(m: &mut M) -> Step {
    if let Some(grow) = manifold::reserve(m, 0x2f_1bbb)? {
        return grow;
    }
    localise(m)
}

/// Claim a contact and take the sphere's centre into the box's space.
fn localise(m: &mut M) -> Step {
    m.c.eax = m.r32(0x2f_1bdb, m.c.edi.wrapping_add(4))?;
    m.c.edx = m.r32(0x2f_1bde, m.c.edi)?;
    m.c.esi = m.c.eax.wrapping_mul(3);
    m.c.esi = m.shl(m.c.esi, 4);
    m.c.esi = m.add(m.c.esi, m.c.edx);
    m.c.eax = m.inc(m.c.eax);
    m.w32(0x2f_1be9, m.c.edi.wrapping_add(4), m.c.eax)?;
    m.c.eax = m.arg(0x2f_1bec, 8)?;
    m.c.ebx = m.r32(0x2f_1bef, m.c.eax.wrapping_add(8))?;
    m.c.edi = m.arg(0x2f_1bf2, 0xc)?;
    m.c.ecx = m.r32(0x2f_1bf5, m.c.edi.wrapping_add(8))?;
    m.c.ebx = m.add(m.c.ebx, 0x50);
    m.c.ecx = m.add(m.c.ecx, 0x20);
    m.push(0x2f_1bfe, m.c.ebx)?;
    m.push(0x2f_1bff, m.c.ecx)?;
    m.c.ecx = m.sp(0x38);
    m.call(0x2f_1c04, TO_LOCAL, 0x2f_1c09)
}

/// Fill the claimed contact and give it to the manager, or give it back.
fn contact(m: &mut M) -> Step {
    m.load_ps(0x2f_1c09, 1, MAGNITUDES)?;
    m.load_ps(0x2f_1c10, 3, m.sp(0x30))?;
    m.c.ecx = m.r32(0x2f_1c15, m.c.edi)?;
    m.c.edx = m.arg(0x2f_1c17, 8)?;
    m.c.edx = m.r32(0x2f_1c1a, m.c.edx)?;
    m.movaps(0, 3);
    m.andps(0, m.x(1));
    m.load_ps(0x2f_1c22, 1, m.c.ecx.wrapping_add(0x10))?;
    m.movaps(2, 0);
    m.minps(0x2f_1c29, 2, 1)?;
    m.subps(0x2f_1c2c, 2, 0)?;
    m.c.eax = m.movmskps(2);
    let outside = m.test8(m.c.eax as u8 & 7);
    m.w32(0x2f_1c34, m.sp(0x1c), m.c.edx)?;
    m.store_ps(0x2f_1c38, 0, m.sp(0x20))?;
    if outside {
        m.fld(0x2f_1c43, 0x141, m.c.ecx.wrapping_add(0xc))?;
        m.c.ecx = m.arg(0x2f_1c46, 0x10)?;
        m.farith(0x2f_1c49, 0x042, arith_op::ADD, m.c.edx.wrapping_add(0xc))?;
        separation(m, 0x2f_1c4c, 0x14)?;
        m.fld_top(0x2f_1cc9)?;
        m.fcomp(0x2f_1ccb, 0x059, m.c.ecx.wrapping_add(8))?;
        if !m.status_any(0x41) {
            return manifold::release(m, 0x2f_1e3e, frame::ECX, CLOSE);
        }
        let body = m.c.edi;
        outward(m, 0x2f_1cd9, body, EAX)?;
        m.store_ps(0x2f_1d2b, 0, m.c.esi.wrapping_add(0x10))?;
    } else {
        let body = m.c.edi;
        face(m, 0x2f_1d34, body, 0x10)?;
        let normal = m.c.esi.wrapping_add(0x10);
        m.store_ps(0x2f_1da9, 0, normal)?;
        m.fcomp(0x2f_1dad, 0x01d, ZERO)?;
        if !m.status_parity(5) {
            m.load_ps(0x2f_1dba, 0, SIGNS)?;
            m.load_ps(0x2f_1dc1, 1, normal)?;
            m.xorps(1, m.x(0));
            m.store_ps(0x2f_1dc8, 1, normal)?;
        }
        m.farith(0x2f_1dcc, 0x061, arith_op::SUB, m.c.ecx.wrapping_add(0xc))?;
        m.c.edx = m.stack(0x2f_1dcf, 0x1c)?;
        m.farith(0x2f_1dd3, 0x062, arith_op::SUB, m.c.edx.wrapping_add(0xc))?;
    }
    place(m)
}

/// The contact's point and distance, then the manager.
fn place(m: &mut M) -> Step {
    m.load_ps(0x2f_1dd6, 1, m.c.esi.wrapping_add(0x10))?;
    m.fld_top(0x2f_1dda)?;
    m.funary(0x2f_1ddc, 0x1e0, unary_op::CHS)?;
    m.farith(0x2f_1dde, 0x062, arith_op::SUB, m.c.edx.wrapping_add(0xc))?;
    m.fst(0x2f_1de1, 0x15c, m.sp(0x1c), true)?;
    m.load_ss(0x2f_1de5, 0, m.sp(0x1c))?;
    m.pick(2, 0, 0);
    m.load_ps(0x2f_1df2, 0, m.c.ebx)?;
    m.c.ebx = m.stack(0x2f_1df5, 0x18)?;
    m.mulps(0x2f_1df9, 2, 1)?;
    m.addps(0x2f_1dfc, 0, 2)?;
    m.store_ps(0x2f_1dff, 0, m.c.esi)?;
    m.fst(0x2f_1e02, 0x15e, m.c.esi.wrapping_add(0xc), true)?;
    let id = m.r16(0x2f_1e05, m.c.ebx.wrapping_add(0xc))?;
    m.cmp16(id, 0xffff);
    if !m.zero_flag() {
        manifold::publish(m, 0x2f_1e1f, EBX, EAX)?;
        return CLOSE.run(m);
    }
    m.c.edx = m.arg(0x2f_1e0d, 0x10)?;
    m.c.ecx = m.r32(0x2f_1e10, m.c.ebx.wrapping_add(8))?;
    m.c.eax = m.r32(0x2f_1e13, m.c.ecx)?;
    m.push(0x2f_1e15, m.c.esi)?;
    m.push(0x2f_1e16, m.c.edx)?;
    m.c.edx = m.arg(0x2f_1e17, 8)?;
    m.push(0x2f_1e1a, m.c.edi)?;
    m.push(0x2f_1e1b, m.c.edx)?;
    let add = m.r32(0x2f_1e1c, m.c.eax.wrapping_add(4))?;
    m.call(0x2f_1e1c, add, 0x2f_1e1f)
}
