//! The response modifiers: the solver callbacks that scale masses and add a
//! surface velocity, and the collision dispatchers that schedule them.

use super::cpu::{M, Step};
use super::families::POOL;

/// The callbacks' one-time registrations.
const MASS_CHANGER: u32 = 0x0048_0770;
const SURFACE_VELOCITY: u32 = 0x0048_0880;
const SOLVER_RESULTS: u32 = 0x0048_0990;
const ONE_AT: u32 = 0x0045_dbc0;
/// The surface velocity's sign for the second body.
const REVERSED_AT: u32 = 0x0045_dbcc;

/// `hkConstraintOwner`-style helpers the callbacks use.
const SCHEMA: u32 = 0x0031_bdf0;
const SCHEMA_APPEND: u32 = 0x0032_0290;
const CONTACT_INDEX: u32 = 0x001c_f380;
const BUILD_BASE: u32 = 0x0031_f5e0;
const INFO_BASE: u32 = 0x0031_bd90;
const BASE_DATA: u32 = 0x0031_c000;
const RELEASE_BASE: u32 = 0x0031_b9e0;
const AT_EXIT: u32 = 0x0032_0fb4;

/// Scale both bodies' inverse masses by the stored factors.
pub(super) fn scale<const E: u32>(m: &mut M, _: u32) -> Step {
    m.c.eax = m.s(8)?;
    // The body pointer's slot, its factor's, and retail's offset.
    const GROUPS: [(u32, u32, u32); 2] = [(0x28, 0x20, 0), (0x2c, 0x24, 0x30)];
    for (body, factor, base) in GROUPS {
        for (i, field) in [0x30, 0x34, 0x38, 0x3c].into_iter().enumerate() {
            m.c.ecx = m.r32(m.c.eax.wrapping_add(body))?;
            let at = E + base + 4 + 0x0c * i as u32;
            let (factor, field) = (m.c.eax.wrapping_add(factor), m.c.ecx.wrapping_add(field));
            // Retail loads the third word of the first body the other way
            // round.
            if base == 0 && i == 2 {
                m.fld((at + 3, 0x141), field)?;
                m.fmul((at + 6, 0x048), factor)?;
            } else {
                m.fld((at + 3, 0x140), factor)?;
                m.fmul((at + 6, 0x049), field)?;
            }
            m.fstp((at + 9, 0x159), field)?;
        }
    }
    m.ret(0)
}

/// Put the saved inverse masses back.
pub(super) fn restore_masses<const E: u32>(m: &mut M, _: u32) -> Step {
    m.c.eax = m.s(8)?;
    for (body, saved) in [(0x28, 0), (0x2c, 0x10)] {
        for i in 0..4 {
            m.c.ecx = m.r32(m.c.eax.wrapping_add(body))?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(saved + 4 * i))?;
            m.w32(m.c.ecx.wrapping_add(0x30 + 4 * i), m.c.edx)?;
        }
    }
    m.ret(0)
}

/// Ask the contact's solver for another callback, `[esi+14]`'s slot 8.
fn request(m: &mut M, resume: u32) -> Step {
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.esi)?;
    m.call_at(m.c.edx.wrapping_add(8), resume)
}

/// `setInvMassScalingForContact(manager, body, a, b)`.
pub(super) fn set_mass_scaling<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc != E {
        m.c.ecx = m.r32(MASS_CHANGER)?;
        m.w32(m.c.esi, m.c.ecx)?;
        return mass_set(m);
    }
    m.c.ecx = m.r32(SOLVER_RESULTS)?;
    m.sub_esp(0x14);
    m.push(m.c.esi)?;
    m.c.esi = m.s(0x1c)?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x10))?;
    m.c.esi = m.add(m.c.esi, 0x10);
    m.cmp(m.c.eax, m.c.ecx);
    if !m.zf() {
        return mass_set(m);
    }
    m.c.ecx = m.s(0x20)?;
    m.cmp(m.c.ecx, m.r32(m.c.esi.wrapping_add(0x0c))?);
    if m.zf() {
        m.c.eax = m.s(0x2c)?;
        m.c.edx = m.s(0x28)?;
        m.set_s(4, m.c.eax)?;
    } else {
        m.c.ecx = m.s(0x28)?;
        m.c.edx = m.s(0x2c)?;
        m.set_s(4, m.c.ecx)?;
    }
    m.c.ecx = m.s(4)?;
    m.c.eax = m.c.edx;
    m.w32(m.c.esi.wrapping_add(0x40), m.c.eax)?;
    m.c.eax = m.xor(m.c.eax, m.c.eax);
    m.set_s(8, m.c.eax)?;
    m.set_s(0x0c, m.c.eax)?;
    m.set_s(0x14, m.c.eax)?;
    m.w32(m.c.esi.wrapping_add(0x44), m.c.ecx)?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x14))?;
    m.c.eax = m.sp(8);
    m.push(m.c.eax)?;
    m.set_s(0x20, m.c.edx)?;
    m.set_s(0x14, 0x88)?;
    request(m, E + 0x6f)
}

fn mass_set(m: &mut M) -> Step {
    m.c.esi = m.pop()?;
    m.add_esp(0x14);
    m.ret(0)
}

/// `setSurfaceVelocity(manager, body, velocity)`, reversed for the second
/// body.
pub(super) fn set_surface_velocity<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc != E {
        m.c.ecx = m.r32(SURFACE_VELOCITY)?;
        m.w32(m.c.esi, m.c.ecx)?;
        m.c.esi = m.pop()?;
        m.add_esp(0x10);
        return m.ret(0);
    }
    m.c.ecx = m.s(8)?;
    m.fld((E + 4, 0x105), ONE_AT)?;
    m.sub_esp(0x10);
    m.push(m.c.esi)?;
    m.c.esi = m.s(0x18)?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x1c))?;
    m.c.esi = m.add(m.c.esi, 0x10);
    m.cmp(m.c.eax, m.c.ecx);
    if m.zf() {
        m.fdrop((E + 0x1c, 0x5d8))?;
        m.fld((E + 0x1e, 0x105), REVERSED_AT)?;
    }
    m.c.ecx = m.r32(m.c.esi)?;
    m.cmp(m.c.ecx, m.r32(SOLVER_RESULTS)?);
    if !m.zf() {
        m.fdrop((E + 0x71, 0x5d8))?;
        m.c.esi = m.pop()?;
        m.add_esp(0x10);
        return m.ret(0);
    }
    m.c.edx = m.s(0x20)?;
    m.fstp((E + 0x32, 0x15c), m.sp(0x18))?;
    m.c.eax = m.s(0x18)?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x14))?;
    m.w32(m.c.esi.wrapping_add(0x44), m.c.eax)?;
    m.c.eax = m.xor(m.c.eax, m.c.eax);
    m.set_s(4, m.c.eax)?;
    m.set_s(8, m.c.eax)?;
    m.set_s(0x10, m.c.eax)?;
    m.c.eax = m.sp(4);
    m.push(m.c.eax)?;
    m.w32(m.c.esi.wrapping_add(0x40), m.c.edx)?;
    m.set_s(0x10, 0x28)?;
    request(m, E + 0x64)
}

/// The surface velocity's solver callback: add the velocity along the
/// contact's linear and angular axes to the solver's right-hand sides.
pub(super) fn velocity_callback<const E: u32>(m: &mut M, _: u32) -> Step {
    m.align_frame()?;
    m.sub_esp(0x40);
    m.c.ecx = m.arg(0x0c)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0x10))?;
    m.set_s(0x10, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(4))?;
    m.set_s(0x14, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(8))?;
    m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
    m.set_s(0x18, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax)?;
    m.set_s(0x1c, m.c.ecx)?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(4))?;
    m.at(E + 0xaf);
    m.load(1, m.sp(0x10))?;
    m.set_s(0x20, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
    m.set_s(0x24, m.c.ecx)?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x0c))?;
    m.set_s(0x28, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(0x30))?;
    m.set_s(0x2c, m.c.ecx)?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x34))?;
    m.at(E + 0xd0);
    m.load(0, m.sp(0x20))?;
    m.mulps(E + 0x55, 0, 1)?;
    m.set_s(0x30, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(0x38))?;
    m.mov(2, 0);
    m.shuf(2, 0, 0x55);
    m.addss(E + 0x66, 2, 0)?;
    m.set_s(0x34, m.c.ecx)?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x3c))?;
    m.mov(3, 0);
    m.set_s(0x38, m.c.edx)?;
    m.shuf(3, 0, 0xaa);
    m.addss(E + 0x7c, 3, 2)?;
    m.c.edx = m.sp(8);
    m.set_s(0x3c, m.c.ecx)?;
    m.at(E + 0x108);
    m.load(0, m.sp(0x30))?;
    m.mulps(E + 0x8d, 0, 1)?;
    m.store_ss(m.c.edx, 3)?;
    m.fld((E + 0x94, 0x144), m.sp(8))?;
    m.fadd((E + 0x98, 0x040), m.c.eax.wrapping_add(0x0c))?;
    m.mov(1, 0);
    m.shuf(1, 0, 0x55);
    m.mov(2, 0);
    m.fstp((E + 0xa5, 0x158), m.c.eax.wrapping_add(0x0c))?;
    m.addss(E + 0xa8, 1, 0)?;
    m.shuf(2, 0, 0xaa);
    m.c.ecx = m.sp(0x0c);
    m.addss(E + 0xb4, 2, 1)?;
    m.store_ss(m.c.ecx, 2)?;
    m.fld((E + 0xbc, 0x144), m.sp(0x0c))?;
    m.fadd((E + 0xc0, 0x040), m.c.eax.wrapping_add(0x3c))?;
    m.fstp((E + 0xc3, 0x158), m.c.eax.wrapping_add(0x3c))?;
    m.leave(0)
}

/// Append the surface-velocity callback to the contact's constraint.
pub(super) fn build_velocity<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.push(m.c.ebp)?;
            m.c.ebp = m.s(0x0c)?;
            m.c.eax = m.r32(m.c.ebp)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.c.ecx = m.s(0x10)?;
            m.push(m.c.ebp)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.edi;
            m.set_s(0x1c, m.c.eax)?;
            m.call(SCHEMA, E + 0x1d)
        }
        0x1d => {
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.push(m.c.eax)?;
            m.call(CONTACT_INDEX, E + 0x26)
        }
        0x26 => {
            m.c.esi = m.c.eax;
            m.add_esp(4);
            m.test(m.c.esi);
            if m.zf() {
                return built(m);
            }
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x38))?;
            m.c.edx = m.r32(m.c.ebp)?;
            m.c.ecx = m.s(0x14)?;
            m.push(m.c.ebx)?;
            m.c.ebx = m.c.eax.wrapping_add(m.c.eax.wrapping_mul(2));
            m.c.ebx = m.shl(m.c.ebx, 4);
            m.c.edx = m.sub(m.c.edx, m.c.ecx);
            m.cmp(m.c.edx, m.c.ebx);
            if m.zf() {
                m.c.ebx = m.pop()?;
                return built(m);
            }
            m.c.eax = m.s(0x14)?;
            m.push(m.c.ebp)?;
            m.push(m.c.eax)?;
            m.push(0x20)?;
            m.push(E - 0x1e0)?;
            m.call(SCHEMA_APPEND, E + 0x58)
        }
        _ => {
            m.c.ecx = m.r32(m.c.edi.wrapping_add(0x44))?;
            m.c.edx = m.s(0x28)?;
            m.set_s(0x24, m.c.ecx)?;
            m.fld((E + 0x63, 0x144), m.sp(0x24))?;
            m.add_esp(0x10);
            m.fmul((E + 0x6a, 0x00e), m.c.esi)?;
            m.c.ebx = m.add(m.c.ebx, m.c.edx);
            m.fstp((E + 0x6e, 0x118), m.c.eax)?;
            for (i, at) in [(1, 0x70), (2, 0x7a), (3, 0x84)] {
                m.fld((E + at, 0x144), m.sp(0x14))?;
                m.fmul((E + at + 4, 0x04e), m.c.esi.wrapping_add(4 * i))?;
                m.fstp((E + at + 7, 0x158), m.c.eax.wrapping_add(4 * i))?;
            }
            m.w32(m.c.eax.wrapping_add(0x10), m.c.ebx)?;
            m.c.ebx = m.pop()?;
            built(m)
        }
    }
}

fn built(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.ret(8)
}

/// The mass changer's `buildJacobian`: scale the inverse masses, build the
/// base constraint, and append the callbacks that put them back.
pub(super) fn build_mass<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x34);
            m.c.eax = m.arg(0x0c)?;
            m.push(m.c.ebx)?;
            m.c.ebx = m.arg(8)?;
            m.push(m.c.esi)?;
            m.c.esi = m.r32(m.c.ebx)?;
            m.push(m.c.edi)?;
            m.c.edi = m.r32(m.c.ebx.wrapping_add(4))?;
            m.push(m.c.eax)?;
            m.push(m.c.ebx)?;
            m.set_s(0x24, m.c.ecx)?;
            m.call(BUILD_BASE, E + 0x22)
        }
        0x22 => {
            m.c.eax = m.s(0x24)?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(0x40))?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(0x44))?;
            m.c.eax = m.arg(0x0c)?;
            m.push(m.c.eax)?;
            m.push(m.c.ebx)?;
            m.push(0x30)?;
            m.push(E - 0x4c0)?;
            m.set_s(0x2c, m.c.ecx)?;
            m.set_s(0x30, m.c.edx)?;
            m.call(SCHEMA_APPEND, E + 0x45)
        }
        0x45 => scale_and_save::<E>(m),
        0xf2 => {
            m.c.eax = m.arg(0x0c)?;
            m.push(m.c.eax)?;
            m.push(m.c.ebx)?;
            m.push(0x30)?;
            m.push(E - 0x450)?;
            m.call(SCHEMA_APPEND, E + 0x103)
        }
        _ => mass_saved(m),
    }
}

fn scale_and_save<const E: u32>(m: &mut M) -> Step {
    m.fld((E + 0x45, 0x144), m.sp(0x2c))?;
    m.c.ecx = m.s(0x2c)?;
    m.c.edx = m.s(0x30)?;
    m.w32(m.c.eax.wrapping_add(0x20), m.c.ecx)?;
    m.w32(m.c.eax.wrapping_add(0x24), m.c.edx)?;
    m.w32(m.c.eax.wrapping_add(0x28), m.c.esi)?;
    m.w32(m.c.eax.wrapping_add(0x2c), m.c.edi)?;
    m.fmul((E + 0x5d, 0x04e), m.c.esi.wrapping_add(0x30))?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x30))?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x34))?;
    m.c.edx = m.r32(m.c.esi.wrapping_add(0x38))?;
    m.set_s(0x3c, m.c.ecx)?;
    m.c.ecx = m.r32(m.c.edi.wrapping_add(0x30))?;
    m.set_s(0x38, m.c.eax)?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x3c))?;
    m.set_s(0x40, m.c.edx)?;
    m.c.edx = m.r32(m.c.edi.wrapping_add(0x34))?;
    m.set_s(0x48, m.c.ecx)?;
    m.c.ecx = m.r32(m.c.edi.wrapping_add(0x3c))?;
    m.set_s(0x44, m.c.eax)?;
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x38))?;
    m.fstp((E + 0x8c, 0x15e), m.c.esi.wrapping_add(0x30))?;
    m.fld((E + 0x8f, 0x144), m.sp(0x2c))?;
    m.add_esp(0x18);
    m.fmul((E + 0x96, 0x04e), m.c.esi.wrapping_add(0x34))?;
    m.set_s(0x34, m.c.edx)?;
    m.c.edx = m.arg(0x0c)?;
    m.push(m.c.edx)?;
    m.fstp((E + 0xa1, 0x15e), m.c.esi.wrapping_add(0x34))?;
    m.set_s(0x40, m.c.ecx)?;
    m.fld((E + 0xa8, 0x144), m.sp(0x18))?;
    m.c.ecx = m.s(0x20)?;
    m.fmul((E + 0xb0, 0x04e), m.c.esi.wrapping_add(0x38))?;
    m.push(m.c.ebx)?;
    m.set_s(0x40, m.c.eax)?;
    m.fstp((E + 0xb8, 0x15e), m.c.esi.wrapping_add(0x38))?;
    m.fld((E + 0xbb, 0x144), m.sp(0x1c))?;
    m.fmul((E + 0xbf, 0x04e), m.c.esi.wrapping_add(0x3c))?;
    m.fstp((E + 0xc2, 0x15e), m.c.esi.wrapping_add(0x3c))?;
    for (i, at) in [0xc5, 0xcf, 0xd9, 0xe3].into_iter().enumerate() {
        let field = m.c.edi.wrapping_add(0x30 + 4 * i as u32);
        m.fld((E + at, 0x144), m.sp(0x20))?;
        m.fmul((E + at + 4, 0x04f), field)?;
        m.fstp((E + at + 7, 0x15f), field)?;
    }
    m.call(SCHEMA, E + 0xf2)
}

/// Put the saved masses in the restoring callback's record, give the bodies
/// their own inverse masses back, and return.
fn mass_saved(m: &mut M) -> Step {
    m.add_esp(0x10);
    let targets = (0..8)
        .map(|i| (0, 4 * i))
        .chain((0..4).map(|i| (1, 0x30 + 4 * i)))
        .chain((0..4).map(|i| (2, 0x30 + 4 * i)));
    // Retail loads the next word before it stores this one.
    let mut value = m.s(0x20)?;
    m.c.ecx = value;
    for (k, (base, offset)) in (0u32..).zip(targets) {
        let held = value;
        if k < 15 {
            value = m.s(0x20 + 4 * ((k + 1) % 8))?;
            if k % 2 == 0 {
                m.c.edx = value;
            } else {
                m.c.ecx = value;
            }
        }
        let base = [m.c.eax, m.c.esi, m.c.edi][base];
        m.w32(base.wrapping_add(offset), held)?;
    }
    m.w32(m.c.eax.wrapping_add(0x2c), m.c.edi)?;
    m.c.edi = m.pop()?;
    m.w32(m.c.eax.wrapping_add(0x28), m.c.esi)?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(8)
}

/// `0x315510`: free the dispatcher's three arrays and release its base.
pub(super) fn destroy<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.seh(0x0037_5c3e)?;
            m.push(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.push(m.c.edi)?;
            m.set_s(8, m.c.esi)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x98))?;
            m.test(m.c.eax);
            m.set_s(0x14, 2)?;
            if m.sf() {
                return free_second(m, E);
            }
            m.c.edx = m.r32(m.c.esi.wrapping_add(0x90))?;
            m.c.ecx = m.r32(POOL)?;
            m.c.edi = m.r32(m.c.ecx)?;
            m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
            m.c.eax = m.imul(m.c.eax, 0x1c);
            m.push(0x12)?;
            m.push(m.c.eax)?;
            m.push(m.c.edx)?;
            m.call_at(m.c.edi.wrapping_add(0x14), E + 0x4d)
        }
        0x4d => free_second(m, E),
        0x73 => free_third(m, E),
        0x96 => release(m, E),
        _ => {
            m.c.ecx = m.s(0x0c)?;
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.unlink()?;
            m.add_esp(0x10);
            m.ret(0)
        }
    }
}

fn free_second(m: &mut M, e: u32) -> Step {
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x3c))?;
    m.test(m.c.eax);
    m.w8(m.sp(0x14), 1)?;
    if m.sf() {
        return free_third(m, e);
    }
    m.c.edx = m.r32(m.c.esi.wrapping_add(0x34))?;
    m.c.ecx = m.r32(POOL)?;
    m.c.edi = m.r32(m.c.ecx)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.push(0x12)?;
    m.c.eax = m.shl(m.c.eax, 5);
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    m.call_at(m.c.edi.wrapping_add(0x14), e + 0x73)
}

fn free_third(m: &mut M, e: u32) -> Step {
    m.c.eax = m.r32(m.c.esi.wrapping_add(0x28))?;
    m.test(m.c.eax);
    m.w8(m.sp(0x14), 0)?;
    if m.sf() {
        return release(m, e);
    }
    m.c.edx = m.r32(m.c.esi.wrapping_add(0x20))?;
    m.c.ecx = m.r32(POOL)?;
    m.c.edi = m.r32(m.c.ecx)?;
    m.push(0x12)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    m.call_at(m.c.edi.wrapping_add(0x14), e + 0x96)
}

fn release(m: &mut M, e: u32) -> Step {
    m.c.ecx = m.c.esi;
    m.set_s(0x14, u32::MAX)?;
    m.call(RELEASE_BASE, e + 0xa5)
}

/// Destroy, and free the object when asked to.
pub(super) fn delete<const E: u32, const TARGET: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.call(TARGET, E + 8)
        }
        8 => {
            let flags = m.r8(m.sp(8))?;
            m.test8(flags & 1);
            if m.zf() {
                return deleted(m);
            }
            m.c.edx = u32::from(m.r16(m.c.esi.wrapping_add(4))?);
            m.c.ecx = m.r32(POOL)?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.push(0x27)?;
            m.push(m.c.edx)?;
            m.push(m.c.esi)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0x22)
        }
        _ => deleted(m),
    }
}

fn deleted(m: &mut M) -> Step {
    m.c.eax = m.c.esi;
    m.c.esi = m.pop()?;
    m.ret(4)
}

/// A dispatcher's constructor: the base, then its two vtables.
pub(super) fn construct<const E: u32, const VTABLE: u32>(m: &mut M, pc: u32) -> Step {
    if pc == E {
        m.push(m.c.esi)?;
        m.c.esi = m.c.ecx;
        return m.call(BASE_DATA, E + 8);
    }
    m.w32(m.c.esi, VTABLE)?;
    m.w32(m.c.esi.wrapping_add(8), 0x0041_4cd0)?;
    m.c.eax = m.c.esi;
    m.c.esi = m.pop()?;
    m.ret(0)
}

/// `getConstraintInfo`: the base's, with `EXTRA` more bytes of schema.
pub(super) fn info<const E: u32, const EXTRA: u32>(m: &mut M, pc: u32) -> Step {
    if pc == E {
        m.push(m.c.esi)?;
        m.c.esi = m.s(8)?;
        m.push(m.c.esi)?;
        return m.call(INFO_BASE, E + 0x0b);
    }
    let size = m.r32(m.c.esi.wrapping_add(8))?;
    let size = m.add(size, EXTRA);
    m.w32(m.c.esi.wrapping_add(8), size)?;
    m.c.esi = m.pop()?;
    m.ret(4)
}

/// A CRT initialiser: construct the callback at `OBJECT` and register its
/// destructor.
pub(super) fn initialise<const E: u32, const OBJECT: u32, const CTOR: u32, const DTOR: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    match pc - E {
        0 => {
            m.c.ecx = OBJECT;
            m.call(CTOR, E + 0x0a)
        }
        0x0a => {
            m.push(DTOR)?;
            m.call(AT_EXIT, E + 0x14)
        }
        _ => {
            m.c.ecx = m.pop()?;
            m.ret(0)
        }
    }
}
