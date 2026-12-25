//! The stiff spring's cinfo, lifetime and Jacobian callback. Its builder
//! emits one linear row along the separation of the two world-space pivots,
//! then replaces that row's right-hand side with the rest-length error.

use crate::callback_abi::{Site, site};
use crate::shape_math::{M, Step};
use x87::abi::arith_op;

#[cfg(test)]
mod tests;

macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| crate::shape_math::run($body, pc, cpu, mem)
    };
}

const TRANSFORM_POSITION: u32 = 0x2d_a610;
const BASE_CINFO: u32 = 0x31_b950;
const BASE_UPDATE: u32 = 0x31_b960;
const BASE_GET: u32 = 0x31_b970;
const BASE_DESTROY: u32 = 0x31_b9e0;
const BASE_CONSTRUCT: u32 = 0x31_bbd0;
const REPLACE_RHS: u32 = 0x31_e740;
const BUILD_HEADER: u32 = 0x31_e770;
const BUILD_LINEAR: u32 = 0x31_ec30;

pub(crate) const CALLEES: [(u32, u32); 9] = [
    (TRANSFORM_POSITION, 8),
    (BASE_CINFO, 0),
    (BASE_UPDATE, 4),
    (BASE_GET, 4),
    (BASE_DESTROY, 0),
    (BASE_CONSTRUCT, 4),
    (REPLACE_RHS, 0),
    (BUILD_HEADER, 0),
    (BUILD_LINEAR, 0),
];

// The type records contain the two serialization callbacks.
pub(crate) const REFERENCES: [u32; 2] = [0x2d_7210, 0x2d_7240];

pub(crate) static SITES: [Site; 7] = [
    site(
        0x31_4860,
        30,
        0x279fc093120837f8,
        body!(cinfo),
        &[0x31_4868],
    ),
    site(0x31_4960, 32, 0x792accd51071e318, body!(valid), &[]),
    site(
        0x31_4980,
        41,
        0xf563e0a64395ed2d,
        body!(get_cinfo),
        &[0x31_498e],
    ),
    site(
        0x31_49e0,
        285,
        0x3307cbef561618d0,
        body!(jacobian),
        &[0x31_4a01, 0x31_4a25, 0x31_4a40, 0x31_4ada, 0x31_4af1],
    ),
    site(
        0x31_4b00,
        64,
        0x73caa9371123615f,
        body!(construct),
        &[0x31_4b0e],
    ),
    site(0x31_4b40, 5, 0xf5dbf34886b67821, body!(destroy), &[]),
    site(
        0x31_4b50,
        41,
        0x3f29f82f39426c5a,
        body!(update_cinfo),
        &[0x31_4b5e],
    ),
];

fn cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_4860 {
        m.push(pc, m.c.esi)?;
        m.c.esi = m.c.ecx;
        return m.call(0x31_4863, BASE_CINFO, 0x31_4868);
    }
    let record = m.c.esi;
    m.set_x(0, 0);
    m.store_ps(0x31_486b, 0, record.wrapping_add(16))?;
    m.store_ps(0x31_486f, 0, record.wrapping_add(32))?;
    m.w32(0x31_4873, record.wrapping_add(48), 0)?;
    m.c.eax = record;
    m.c.esi = m.pop(0x31_487c)?;
    m.ret(0x31_487d, 0)
}

fn valid(m: &mut M, _: u32) -> Step {
    m.fld(0x31_4960, 0x141, m.c.ecx.wrapping_add(64))?;
    m.fcomp(0x31_4963, 0x01d, 0x45_dbd8)?;
    let positive = m.status_parity(0x41);
    m.c.eax = m.stack(0x31_496e, 4)?;
    let (store, ret) = if positive {
        (0x31_497a, 0x31_497d)
    } else {
        (0x31_4974, 0x31_4977)
    };
    m.w8(store, m.c.eax, u8::from(positive))?;
    m.ret(ret, 4)
}

/// The three methods that first delegate the common constraint record to
/// the base class share the same two saved operands.
fn record_call(m: &mut M, entry: u32, target: u32) -> Step {
    m.push(entry, m.c.esi)?;
    m.push(entry + 1, m.c.edi)?;
    m.c.edi = m.stack(entry + 2, 12)?;
    m.push(entry + 6, m.c.edi)?;
    m.c.esi = m.c.ecx;
    m.call(entry + 9, target, entry + 14)
}

fn get_cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_4980 {
        return record_call(m, pc, BASE_GET);
    }
    let (body, record) = (m.c.esi, m.c.edi);
    m.load_ps(0x31_498e, 0, body.wrapping_add(32))?;
    m.store_ps(0x31_4992, 0, record.wrapping_add(16))?;
    m.load_ps(0x31_4996, 0, body.wrapping_add(48))?;
    m.store_ps(0x31_499a, 0, record.wrapping_add(32))?;
    m.c.eax = m.r32(0x31_499e, body.wrapping_add(64))?;
    m.w32(0x31_49a1, record.wrapping_add(48), m.c.eax)?;
    m.c.edi = m.pop(0x31_49a4)?;
    m.c.esi = m.pop(0x31_49a5)?;
    m.ret(0x31_49a6, 4)
}

fn jacobian(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_49e0 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x44);
            m.push(0x31_49e9, m.c.ebx)?;
            m.c.ebx = m.arg(0x31_49ea, 8)?;
            m.push(0x31_49ed, m.c.esi)?;
            m.push(0x31_49ee, m.c.edi)?;
            m.c.edi = m.arg(0x31_49ef, 12)?;
            m.c.esi = m.c.ecx;
            m.push(0x31_49f4, 8)?;
            m.c.eax = m.c.esi.wrapping_add(0x44);
            m.push(0x31_49f9, m.c.eax)?;
            m.push(0x31_49fa, m.c.edi)?;
            m.push(0x31_49fb, m.c.ebx)?;
            m.call(0x31_49fc, BUILD_HEADER, 0x31_4a01)
        }
        0x31_4a01 => {
            m.c.ecx = m.r32(pc, m.c.esi.wrapping_add(16))?;
            m.c.eax = m.r32(0x31_4a04, m.c.esi.wrapping_add(12))?;
            m.w32(0x31_4a07, m.sp(28), m.c.ecx)?;
            m.c.ecx = m.r32(0x31_4a0b, m.c.eax.wrapping_add(60))?;
            m.c.esp = m.add(m.c.esp, 16);
            m.c.edx = m.c.esi.wrapping_add(32);
            m.c.ecx = m.add(m.c.ecx, 0x80);
            m.push(0x31_4a1a, m.c.edx)?;
            m.push(0x31_4a1b, m.c.ecx)?;
            m.c.ecx = m.sp(40);
            m.call(0x31_4a20, TRANSFORM_POSITION, 0x31_4a25)
        }
        0x31_4a25 => {
            m.c.eax = m.stack(pc, 12)?;
            m.c.ecx = m.r32(0x31_4a29, m.c.eax.wrapping_add(60))?;
            m.c.edx = m.c.esi.wrapping_add(48);
            m.c.ecx = m.add(m.c.ecx, 0x80);
            m.push(0x31_4a35, m.c.edx)?;
            m.push(0x31_4a36, m.c.ecx)?;
            m.c.ecx = m.sp(56);
            m.call(0x31_4a3b, TRANSFORM_POSITION, 0x31_4a40)
        }
        0x31_4a40 => build_linear_row(m),
        0x31_4ada => {
            m.fld(pc, 0x146, m.c.esi.wrapping_add(64))?;
            m.farith(0x31_4add, 0x064, arith_op::SUB, m.sp(24))?;
            m.c.esp = m.add(m.c.esp, 12);
            m.push(0x31_4ae4, 1)?;
            m.push(0x31_4ae6, m.c.edi)?;
            m.push(0x31_4ae7, m.c.ebx)?;
            m.push(0x31_4ae8, m.c.ecx)?;
            m.fst(0x31_4ae9, 0x11c, m.c.esp, true)?;
            m.call(0x31_4aec, REPLACE_RHS, 0x31_4af1)
        }
        0x31_4af1 => {
            m.c.esp = m.add(m.c.esp, 16);
            m.c.edi = m.pop(0x31_4af4)?;
            m.c.esi = m.pop(0x31_4af5)?;
            m.c.ebx = m.pop(0x31_4af6)?;
            m.leave(0x31_4af7, 8)
        }
        _ => unreachable!("stiff spring Jacobian entry {pc:#x}"),
    }
}

fn build_linear_row(m: &mut M) -> Step {
    // The squared separation uses the XYZ lanes. Keep the hardware's
    // reciprocal-square-root approximation and its one Newton refinement.
    m.load_ps(0x31_4a40, 0, m.sp(48))?;
    m.load_ps(0x31_4a45, 2, m.sp(32))?;
    m.subps(0x31_4a4a, 2, 0)?;
    m.movaps(0, 2);
    m.mulps(0x31_4a50, 0, 2)?;
    m.pick(1, 0, 0x55);
    m.addss(0x31_4a5a, 1, 0)?;
    m.pick(3, 0, 0xaa);
    m.movaps(0, 3);
    m.addss(0x31_4a68, 0, 1)?;
    let estimate = m.sp(16);
    m.store_ps(0x31_4a6c, 0, estimate)?;
    m.rsqrtss(1, 0);
    m.store_ss(0x31_4a75, 1, estimate)?;
    m.load_ps(0x31_4a7b, 1, estimate)?;
    m.movaps(3, 0);
    m.mulss(0x31_4a83, 3, 1)?;
    m.mulss(0x31_4a87, 3, 1)?;
    let scratch = m.sp(12);
    m.constant_ss([0x31_4a8b, 0x31_4a93], 4, scratch, 3.0)?;
    m.subss(0x31_4a99, 4, 3)?;
    m.constant_ss([0x31_4a9d, 0x31_4aa5], 3, scratch, 0.5)?;
    m.mulss(0x31_4aab, 3, 1)?;
    m.movaps(1, 3);
    m.mulss(0x31_4ab2, 1, 4)?;

    m.push(0x31_4ab6, m.c.edi)?;
    m.shufps(1, 1, 0);
    m.mulss(0x31_4abb, 0, 1)?;
    m.c.eax = m.sp(36);
    m.c.edx = m.sp(16);
    m.push(0x31_4ac7, m.c.ebx)?;
    m.mulps(0x31_4ac8, 1, 2)?;
    m.push(0x31_4acb, m.c.eax)?;
    m.store_ss(0x31_4acc, 0, m.c.edx)?;
    m.store_ps(0x31_4ad0, 1, m.sp(76))?;
    m.call(0x31_4ad5, BUILD_LINEAR, 0x31_4ada)
}

fn construct(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_4b00 {
        return record_call(m, pc, BASE_CONSTRUCT);
    }
    let (body, record) = (m.c.esi, m.c.edi);
    m.w32(0x31_4b0e, body, 0x41_4b4c)?;
    m.w32(0x31_4b14, body.wrapping_add(8), 0x41_46ec)?;
    m.test(0);
    m.c.eax = 0;
    m.w32(0x31_4b1d, body.wrapping_add(68), 0)?;
    m.w32(0x31_4b20, body.wrapping_add(72), 0)?;
    m.load_ps(0x31_4b23, 0, record.wrapping_add(16))?;
    m.store_ps(0x31_4b27, 0, body.wrapping_add(32))?;
    m.load_ps(0x31_4b2b, 0, record.wrapping_add(32))?;
    m.store_ps(0x31_4b2f, 0, body.wrapping_add(48))?;
    m.c.eax = m.r32(0x31_4b33, record.wrapping_add(48))?;
    m.w32(0x31_4b36, body.wrapping_add(64), m.c.eax)?;
    m.c.edi = m.pop(0x31_4b39)?;
    m.c.eax = body;
    m.c.esi = m.pop(0x31_4b3c)?;
    m.ret(0x31_4b3d, 4)
}

fn destroy(m: &mut M, pc: u32) -> Step {
    // The classes that share this destructor all tail-call hkConstraint.
    m.jump(pc, BASE_DESTROY)
}

fn update_cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_4b50 {
        return record_call(m, pc, BASE_UPDATE);
    }
    let (body, record) = (m.c.esi, m.c.edi);
    m.load_ps(0x31_4b5e, 0, record.wrapping_add(16))?;
    m.store_ps(0x31_4b62, 0, body.wrapping_add(32))?;
    m.load_ps(0x31_4b66, 0, record.wrapping_add(32))?;
    m.store_ps(0x31_4b6a, 0, body.wrapping_add(48))?;
    m.c.eax = m.r32(0x31_4b6e, record.wrapping_add(48))?;
    m.c.edi = m.pop(0x31_4b71)?;
    m.w32(0x31_4b72, body.wrapping_add(64), m.c.eax)?;
    m.c.esi = m.pop(0x31_4b75)?;
    m.ret(0x31_4b76, 4)
}
