//! `hkSpatialRigidBodyDeactivator`: the radius and the two rest checks.

use x87::abi::arith_op;

use super::machine::{M, R, Step};

/// One rest check: the sample it compares against and the limit on the
/// orientation change.
struct Check {
    entry: u32,
    radius: (u16, u32),
    position: u32,
    rotation: u32,
    limit: (u16, u32),
}

pub(super) fn high_frequency(m: &mut M, _: u32) -> Step {
    should_deactivate(
        m,
        Check {
            entry: 0x31_44b0,
            radius: (0x141, 0x50),
            position: 0x10,
            rotation: 0x20,
            limit: (0x141, 0x54),
        },
    )
}

pub(super) fn low_frequency(m: &mut M, _: u32) -> Step {
    should_deactivate(
        m,
        Check {
            entry: 0x31_4580,
            radius: (0x141, 0x58),
            position: 0x30,
            rotation: 0x40,
            limit: (0x141, 0x5c),
        },
    )
}

/// A body rests while it stays within `radius * r` of the sampled position
/// and its rotation has moved little; otherwise the sample is retaken.
fn should_deactivate(m: &mut M, check: Check) -> Step {
    let at = |offset: u32| check.entry + offset;
    let body = m.c.ecx;
    m.frame(at(0))?;
    m.c.esp = m.sub(m.c.esp, 0xc);
    m.c.edx = m.arg(at(9), 0xc)?;
    m.fld(at(0x0c), check.radius.0, body.wrapping_add(check.radius.1))?;
    m.c.eax = m.r32(at(0x0f), m.c.edx.wrapping_add(0x3c))?;
    m.fld_st(at(0x12), 0)?;
    m.load_ps(at(0x14), 1, m.c.eax.wrapping_add(0xb0))?;
    m.fmul_st(at(0x1b), 1)?;
    m.load_ps(at(0x1d), 0, body.wrapping_add(check.position))?;
    m.packed(at(0x21), simd::subps, 0, 1)?;
    m.packed(at(0x24), simd::mulps, 0, 0)?;
    // The three squared components summed into xmm2.
    m.movaps(1, 0);
    m.shufps(1, 0, 0x55);
    m.scalar(at(0x2e), simd::addss, 1, 0)?;
    m.movaps(2, 0);
    m.shufps(2, 0, 0xaa);
    m.scalar(at(0x39), simd::addss, 2, 1)?;
    m.load_ps(at(0x3d), 1, body.wrapping_add(check.rotation))?;
    m.push(at(0x41), m.c.esi)?;
    m.c.esi = m.sp(8);
    m.store_ss(at(0x46), 2, m.c.esi)?;
    m.fld(at(0x4a), 0x144, m.sp(8))?;
    m.load_ps(at(0x4e), 2, m.c.eax.wrapping_add(0x30))?;
    m.fcompp(at(0x52), false)?;
    // The squared change of the four rotation components, in every lane.
    m.packed(at(0x54), simd::subps, 1, 2)?;
    m.packed(at(0x57), simd::mulps, 1, 1)?;
    m.movaps(0, 1);
    m.shufps(0, 1, 0x4e);
    m.fdrop(at(0x61))?;
    m.packed(at(0x63), simd::addps, 0, 1)?;
    m.movaps(1, 0);
    m.c.eax = m.sp(0xc);
    m.shufps(1, 0, 0xb1);
    m.packed(at(0x71), simd::addps, 0, 1)?;
    m.store_ss(at(0x74), 0, m.c.eax)?;
    m.fnstsw_test(5);
    if !m.parity() && rotation_rests(m, &check)? {
        m.c.eax = m.arg(at(0x98), 8)?;
        m.w8(at(0x9b), m.c.eax, 1)?;
        m.c.esi = m.pop(at(0x9e))?;
        return m.leave(at(0x9f), 8);
    }
    m.c.eax = m.arg(at(0xa5), 8)?;
    m.store_ps(at(0xa8), 2, body.wrapping_add(check.rotation))?;
    m.c.edx = m.r32(at(0xac), m.c.edx.wrapping_add(0x3c))?;
    m.load_ps(at(0xaf), 0, m.c.edx.wrapping_add(0xb0))?;
    m.store_ps(at(0xb6), 0, body.wrapping_add(check.position))?;
    m.w8(at(0xba), m.c.eax, 0)?;
    m.c.esi = m.pop(at(0xbd))?;
    m.leave(at(0xbe), 8)
}

fn rotation_rests(m: &mut M, check: &Check) -> R<bool> {
    let at = |offset: u32| check.entry + offset;
    let body = m.c.ecx;
    m.fld(at(0x7f), check.limit.0, body.wrapping_add(check.limit.1))?;
    m.fld(at(0x82), 0x144, m.sp(0xc))?;
    m.farith(at(0x86), 0x049, arith_op::MUL, body.wrapping_add(8))?;
    m.fld_st(at(0x89), 1)?;
    m.fmul_st(at(0x8b), 2)?;
    m.fcompp(at(0x8d), false)?;
    m.fnstsw_test(0x41);
    let rests = m.equal();
    // The flags of the test survive the pop.
    m.fdrop(at(0x91))?;
    Ok(rests)
}

/// Takes the radius as half the diagonal of the shape's bounds; `-1` with no
/// shape. Returns it in `st(0)`.
pub(super) fn set_radius_sqrd(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_4650 {
        m.frame(pc)?;
        m.c.esp = m.sub(m.c.esp, 0x2c);
        m.push(0x31_4659, m.c.esi)?;
        m.c.esi = m.c.ecx;
        m.c.ecx = m.arg(0x31_465c, 8)?;
        if !m.test(m.c.ecx) {
            m.w32(0x31_46ce, m.c.esi.wrapping_add(8), 0xbf80_0000)?;
            m.fld(0x31_46d5, 0x146, m.c.esi.wrapping_add(8))?;
            m.c.esi = m.pop(0x31_46d8)?;
            return m.leave(0x31_46d9, 4);
        }
        m.c.eax = m.r32(0x31_4663, m.c.ecx)?;
        m.c.edx = m.sp(0x10);
        m.push(0x31_4669, m.c.edx)?;
        m.push(0x31_466a, 0)?;
        m.push(0x31_466c, 0x46_1ea0)?;
        return m.call_slot(0x31_4671, m.c.eax, 0x18, 0x31_4674);
    }
    m.load_ps(0x31_4674, 1, m.sp(0x10))?;
    m.load_ps(0x31_4679, 2, m.sp(0x20))?;
    m.packed(0x31_467e, simd::subps, 2, 1)?;
    let scratch = m.sp(0xc);
    m.w32(0x31_4681, scratch, 0x3f00_0000)?;
    m.load_ss(0x31_4689, 0, scratch)?;
    m.movaps(1, 0);
    m.shufps(1, 0, 0);
    m.movaps(0, 1);
    m.packed(0x31_4699, simd::mulps, 0, 2)?;
    m.packed(0x31_469c, simd::mulps, 0, 0)?;
    m.movaps(1, 0);
    m.shufps(1, 0, 0x55);
    m.movaps(2, 0);
    m.scalar(0x31_46a9, simd::addss, 1, 0)?;
    m.shufps(2, 0, 0xaa);
    m.c.eax = scratch;
    m.scalar(0x31_46b5, simd::addss, 2, 1)?;
    m.store_ss(0x31_46b9, 2, m.c.eax)?;
    m.c.ecx = m.r32(0x31_46bd, scratch)?;
    m.w32(0x31_46c1, m.c.esi.wrapping_add(8), m.c.ecx)?;
    m.fld(0x31_46c4, 0x146, m.c.esi.wrapping_add(8))?;
    m.c.esi = m.pop(0x31_46c7)?;
    m.leave(0x31_46c8, 4)
}
