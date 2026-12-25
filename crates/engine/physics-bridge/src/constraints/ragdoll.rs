//! `hkRagdollConstraint`: validation, the cone limits and the Jacobian.

use x87::abi::{arith_op, unary_op};

use super::machine::{M, R, Step};
use super::{
    ATAN2, BUILD_ANGULAR_SCHEMA, BUILD_FRICTION_SCHEMA, BUILD_LIMIT_SCHEMA, BUILD_LIMITS,
    BUILD_SHARED_SCHEMA,
};

const ONE: u32 = 0x45_dbc0;
const UNIT_TOLERANCE: u32 = 0x41_22dc;

/// The instructions of one unit-length check that can fault.
struct UnitCheck {
    vector: u32,
    load: u32,
    mulps: u32,
    addss: [u32; 2],
    store: u32,
    fld: u32,
    fsub: u32,
    fabs: u32,
    fcomp: u32,
    /// The store address goes through `edx` instead of `eax`, and its `lea`
    /// comes before the first `addss`.
    through_edx: bool,
    early_lea: bool,
}

const UNIT_CHECKS: [UnitCheck; 4] = [
    UnitCheck {
        vector: 0x30,
        load: 0x31_2bf9,
        mulps: 0x31_2bfd,
        addss: [0x31_2c0e, 0x31_2c16],
        store: 0x31_2c1a,
        fld: 0x31_2c1e,
        fsub: 0x31_2c22,
        fabs: 0x31_2c28,
        fcomp: 0x31_2c2a,
        through_edx: false,
        early_lea: true,
    },
    UnitCheck {
        vector: 0x60,
        load: 0x31_2c3b,
        mulps: 0x31_2c3f,
        addss: [0x31_2c4c, 0x31_2c58],
        store: 0x31_2c5c,
        fld: 0x31_2c60,
        fsub: 0x31_2c64,
        fabs: 0x31_2c6a,
        fcomp: 0x31_2c6c,
        through_edx: true,
        early_lea: false,
    },
    UnitCheck {
        vector: 0x40,
        load: 0x31_2c7d,
        mulps: 0x31_2c81,
        addss: [0x31_2c92, 0x31_2c9a],
        store: 0x31_2c9e,
        fld: 0x31_2ca2,
        fsub: 0x31_2ca6,
        fabs: 0x31_2cac,
        fcomp: 0x31_2cae,
        through_edx: false,
        early_lea: true,
    },
    UnitCheck {
        vector: 0x70,
        load: 0x31_2cbb,
        mulps: 0x31_2cbf,
        addss: [0x31_2ccc, 0x31_2cd8],
        store: 0x31_2cdc,
        fld: 0x31_2ce0,
        fsub: 0x31_2ce4,
        fabs: 0x31_2cea,
        fcomp: 0x31_2cec,
        through_edx: true,
        early_lea: false,
    },
];

/// Whether the frame vector's squared length is within tolerance of one.
fn is_unit(m: &mut M, check: &UnitCheck) -> R<bool> {
    m.load_ps(check.load, 0, m.c.ecx.wrapping_add(check.vector))?;
    m.packed(check.mulps, simd::mulps, 0, 0)?;
    m.movaps(1, 0);
    m.shufps(1, 0, 0x55);
    m.movaps(2, 0);
    let slot = m.sp(0xc);
    let lea = |m: &mut M| {
        if check.through_edx {
            m.c.edx = slot;
        } else {
            m.c.eax = slot;
        }
    };
    if check.early_lea {
        lea(m);
    }
    m.scalar(check.addss[0], simd::addss, 1, 0)?;
    m.shufps(2, 0, 0xaa);
    lea(m);
    m.scalar(check.addss[1], simd::addss, 2, 1)?;
    m.store_ss(check.store, 2, slot)?;
    m.fld(check.fld, 0x144, slot)?;
    m.farith(check.fsub, 0x025, arith_op::SUB, ONE)?;
    m.funary(check.fabs, 0x1e1, unary_op::ABS)?;
    m.fcomp(check.fcomp, 0x01d, UNIT_TOLERANCE)?;
    m.fnstsw_test(5);
    Ok(!m.parity())
}

/// Frames of unit length, a cone angle within one radian, and ordered twist
/// and plane limits.
pub(super) fn is_valid(m: &mut M, _: u32) -> Step {
    m.frame(0x31_2bf0)?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    for check in &UNIT_CHECKS {
        if !is_unit(m, check)? {
            return reject(m);
        }
    }
    let body = m.c.ecx;
    m.fld(0x31_2cf9, 0x181, body.wrapping_add(0x80))?;
    m.funary(0x31_2cff, 0x1e1, unary_op::ABS)?;
    m.fcomp(0x31_2d01, 0x01d, ONE)?;
    m.fnstsw_test(0x41);
    if m.equal() {
        return reject(m);
    }
    m.fld(0x31_2d0e, 0x181, body.wrapping_add(0x84))?;
    m.fcomp(0x31_2d14, 0x099, body.wrapping_add(0x88))?;
    m.fnstsw_test(0x41);
    if m.equal() {
        return reject(m);
    }
    m.fld(0x31_2d2d, 0x181, body.wrapping_add(0x8c))?;
    m.fcomp(0x31_2d33, 0x099, body.wrapping_add(0x90))?;
    m.fnstsw_test(0x41);
    m.c.eax = m.arg(0x31_2d3e, 8)?;
    if m.equal() {
        return answer(m, false);
    }
    answer(m, true)
}

fn reject(m: &mut M) -> Step {
    m.c.eax = m.arg(0x31_2d21, 8)?;
    answer(m, false)
}

fn answer(m: &mut M, valid: bool) -> Step {
    let (store, end) = if valid {
        (0x31_2d43, 0x31_2d46)
    } else {
        (0x31_2d24, 0x31_2d27)
    };
    m.w8(store, m.c.eax, valid.into())?;
    m.leave(end, 4)
}

/// `buildLimits` handles two limits the same way; these are the instructions
/// where they differ.
struct Cone {
    /// The start of the cross product.
    cross: u32,
    /// The cross product's first `addss`, after or before the `lea`.
    sum: u32,
    /// The start of the dot product.
    dot: u32,
}

const CONES: [Cone; 2] = [
    Cone {
        cross: 0x31_2e1c,
        sum: 0x31_2e57,
        dot: 0x31_2e8c,
    },
    Cone {
        cross: 0x31_2efb,
        sum: 0x31_2f3a,
        dot: 0x31_2f67,
    },
];

/// `b x a` in `xmm3` from `a` in `xmm0` and `b` in `xmm2`, with its squared
/// length in `xmm5`.
fn cross(m: &mut M, cone: &Cone) -> R {
    let at = cone.cross;
    m.movaps(1, 2);
    m.shufps(1, 2, 0xc9);
    m.movaps(3, 0);
    m.shufps(3, 0, 0xd2);
    m.packed(at + 0x0e, simd::mulps, 3, 1)?;
    m.movaps(1, 3);
    m.movaps(3, 2);
    m.shufps(3, 2, 0xd2);
    m.movaps(4, 0);
    m.shufps(4, 0, 0xc9);
    m.packed(at + 0x22, simd::mulps, 4, 3)?;
    m.movaps(3, 4);
    m.packed(at + 0x28, simd::subps, 3, 1)?;
    m.movaps(1, 3);
    m.packed(at + 0x2e, simd::mulps, 1, 3)?;
    m.movaps(4, 1);
    m.shufps(4, 1, 0x55);
    m.movaps(5, 1);
    m.scalar(cone.sum, simd::addss, 4, 1)?;
    m.shufps(5, 1, 0xaa);
    m.scalar(at + 0x47, simd::addss, 5, 4)
}

/// `a . b` in `xmm2` from `a` in `xmm0` and `b` in `xmm2`.
fn dot(m: &mut M, at: u32) -> R {
    m.packed(at, simd::mulps, 0, 2)?;
    m.movaps(1, 0);
    m.shufps(1, 0, 0x55);
    m.scalar(at + 0x0a, simd::addss, 1, 0)?;
    m.movaps(2, 0);
    m.shufps(2, 0, 0xaa);
    m.scalar(at + 0x15, simd::addss, 2, 1)
}

/// The reciprocal of the cross product's length, through `[esp + slot]`,
/// scales it into the limit's axis in `xmm1`.
fn normalised_axis(m: &mut M, pcs: [u32; 4], slot: u32) -> R {
    let [fdivr, fstp, movss, mulps] = pcs;
    m.farith(fdivr, 0x03d, arith_op::DIVR, ONE)?;
    let at = m.sp(slot);
    m.fstp(fstp, 0x15c, at)?;
    m.load_ss(movss, 0, at)?;
    m.movaps(1, 0);
    m.shufps(1, 0, 0);
    m.packed(mulps, simd::mulps, 1, 3)
}

/// `buildLimits(a, b, c, in, out)`: for each pair of axes that are not
/// parallel, one limit row about their common normal.
pub(super) fn build_limits(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_2e00 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x34);
            m.c.eax = m.arg(0x31_2e09, 0xc)?;
            m.load_ps(0x31_2e0c, 2, m.c.eax)?;
            m.push(0x31_2e0f, m.c.ebx)?;
            m.push(0x31_2e10, m.c.esi)?;
            m.c.ebx = m.arg(0x31_2e11, 0x14)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.arg(0x31_2e16, 8)?;
            m.load_ps(0x31_2e19, 0, m.c.ecx)?;
            first_limit(m)
        }
        0x31_2eec => {
            m.c.esp = m.add(m.c.esp, 0xc);
            second_limit(m)
        }
        _ => {
            m.c.esp = m.add(m.c.esp, 0xc);
            limits_return(m)
        }
    }
}

fn first_limit(m: &mut M) -> Step {
    cross(m, &CONES[0])?;
    m.c.edx = m.sp(0x10);
    m.store_ss(0x31_2e67, 5, m.c.edx)?;
    m.fld(0x31_2e6b, 0x144, m.sp(0x10))?;
    m.fcomp(0x31_2e6f, 0x01d, 0x41_46e4)?;
    m.push(0x31_2e75, m.c.edi)?;
    m.c.edi = m.arg(0x31_2e76, 0x18)?;
    m.fnstsw_test(5);
    if !m.parity() {
        return second_limit(m);
    }
    m.fld(0x31_2e80, 0x144, m.sp(0x14))?;
    m.c.edx = m.r32(0x31_2e84, m.c.esi.wrapping_add(0x80))?;
    m.funary(0x31_2e8a, 0x1fa, unary_op::SQRT)?;
    dot(m, CONES[0].dot)?;
    m.c.eax = m.sp(0x18);
    m.store_ss(0x31_2ea9, 2, m.c.eax)?;
    m.c.ecx = m.stack(0x31_2ead, 0x18)?;
    m.push(0x31_2eb1, m.c.edi)?;
    m.c.eax = m.sp(0x24);
    m.push(0x31_2eb6, m.c.ebx)?;
    m.push(0x31_2eb7, m.c.eax)?;
    for (pc, offset, value) in [
        (0x31_2eb8, 0x44, m.c.ecx),
        (0x31_2ebc, 0x3c, m.c.edx),
        (0x31_2ec0, 0x40, 0x42c8_0000),
    ] {
        m.w32(pc, m.sp(offset), value)?;
    }
    normalised_axis(m, [0x31_2ec8, 0x31_2ece, 0x31_2ed2, 0x31_2edf], 0x20)?;
    m.store_ps(0x31_2ee2, 1, m.sp(0x2c))?;
    m.call(0x31_2ee7, BUILD_LIMIT_SCHEMA, 0x31_2eec)
}

fn second_limit(m: &mut M) -> Step {
    m.c.ecx = m.arg(0x31_2eef, 0x10)?;
    m.load_ps(0x31_2ef2, 2, m.c.ecx)?;
    m.c.edx = m.arg(0x31_2ef5, 8)?;
    m.load_ps(0x31_2ef8, 0, m.c.edx)?;
    cross(m, &CONES[1])?;
    m.c.eax = m.sp(0x14);
    m.store_ss(0x31_2f46, 5, m.c.eax)?;
    m.fld(0x31_2f4a, 0x144, m.sp(0x14))?;
    m.fcomp(0x31_2f4e, 0x01d, 0x41_46e4)?;
    m.fnstsw_test(5);
    if !m.parity() {
        return limits_return(m);
    }
    m.fld(0x31_2f5b, 0x144, m.sp(0x14))?;
    m.c.eax = m.r32(0x31_2f5f, m.c.esi.wrapping_add(0x84))?;
    m.funary(0x31_2f65, 0x1fa, unary_op::SQRT)?;
    dot(m, CONES[1].dot)?;
    m.c.ecx = m.sp(0x1c);
    m.store_ss(0x31_2f84, 2, m.c.ecx)?;
    m.c.edx = m.stack(0x31_2f88, 0x1c)?;
    m.c.ecx = m.r32(0x31_2f8c, m.c.esi.wrapping_add(0x88))?;
    m.push(0x31_2f92, m.c.edi)?;
    m.w32(0x31_2f93, m.sp(0x3c), m.c.edx)?;
    m.c.edx = m.sp(0x24);
    m.push(0x31_2f9b, m.c.ebx)?;
    m.push(0x31_2f9c, m.c.edx)?;
    m.w32(0x31_2f9d, m.sp(0x3c), m.c.eax)?;
    m.w32(0x31_2fa1, m.sp(0x40), m.c.ecx)?;
    normalised_axis(m, [0x31_2fa5, 0x31_2fab, 0x31_2faf, 0x31_2fbc], 0x24)?;
    m.store_ps(0x31_2fbf, 1, m.sp(0x2c))?;
    m.call(0x31_2fc4, BUILD_LIMIT_SCHEMA, 0x31_2fc9)
}

fn limits_return(m: &mut M) -> Step {
    m.c.edi = m.pop(0x31_2fcc)?;
    m.c.esi = m.pop(0x31_2fcd)?;
    m.c.ebx = m.pop(0x31_2fce)?;
    m.leave(0x31_2fcf, 0x14)
}

/// Rotates the three axes at `[ecx]` by the basis at `[eax]` into
/// `[edx + ecx]`. The loop body starts at `top`; `ebx` counts the axes.
fn rotate_axes(m: &mut M, top: u32) -> R {
    for _ in 0..3 {
        m.load_ps(top, 0, m.c.ecx)?;
        m.load_ps(top + 3, 2, m.c.eax.wrapping_add(0x20))?;
        m.load_ps(top + 7, 3, m.c.eax.wrapping_add(0x10))?;
        m.movaps(1, 0);
        m.shufps(1, 0, 0xaa);
        m.packed(top + 0x12, simd::mulps, 2, 1)?;
        m.movaps(1, 0);
        m.shufps(1, 0, 0x55);
        m.packed(top + 0x1c, simd::mulps, 3, 1)?;
        m.movaps(1, 0);
        m.shufps(1, 0, 0);
        m.load_ps(top + 0x26, 0, m.c.eax)?;
        m.packed(top + 0x29, simd::mulps, 0, 1)?;
        m.packed(top + 0x2c, simd::addps, 0, 3)?;
        m.packed(top + 0x2f, simd::addps, 0, 2)?;
        m.store_ps(top + 0x32, 0, m.c.edx.wrapping_add(m.c.ecx))?;
        m.c.ecx = m.add(m.c.ecx, 0x10);
        m.c.ebx = m.dec(m.c.ebx);
    }
    Ok(())
}

/// `buildJacobian(in, out)`.
pub(super) fn build_jacobian(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_2fe0 => shared_schema(m),
        0x31_3007 => limit_schemas(m),
        0x31_3119 => twist_axis(m),
        0x31_325a => twist_schema(m),
        0x31_3277 => angular_schema(m),
        0x31_328e => friction_schema(m),
        _ => {
            m.c.esp = m.add(m.c.esp, 0xc);
            jacobian_return(m)
        }
    }
}

fn shared_schema(m: &mut M) -> Step {
    m.frame(0x31_2fe0)?;
    m.c.esp = m.sub(m.c.esp, 0xa4);
    m.c.edx = m.arg(0x31_2fec, 8)?;
    m.push(0x31_2fef, m.c.ebx)?;
    m.push(0x31_2ff0, m.c.esi)?;
    m.push(0x31_2ff1, m.c.edi)?;
    m.c.esi = m.c.ecx;
    m.c.ecx = m.arg(0x31_2ff4, 0xc)?;
    m.push(0x31_2ff7, 8)?;
    m.c.eax = m.c.esi.wrapping_add(0x98);
    m.push(0x31_2fff, m.c.eax)?;
    m.push(0x31_3000, m.c.ecx)?;
    m.push(0x31_3001, m.c.edx)?;
    m.call(0x31_3002, BUILD_SHARED_SCHEMA, 0x31_3007)
}

/// Takes both bodies' axes and pivots to world space and builds the cone and
/// plane limits.
fn limit_schemas(m: &mut M) -> Step {
    m.c.edi = m.r32(0x31_3007, m.c.esi.wrapping_add(0xc))?;
    m.c.eax = m.r32(0x31_300a, m.c.edi.wrapping_add(0x3c))?;
    m.c.ecx = m.c.esi.wrapping_add(0x20);
    m.c.edx = m.sp(0x90);
    m.c.esp = m.add(m.c.esp, 0x10);
    m.c.eax = m.add(m.c.eax, 0x80);
    m.c.edx = m.sub(m.c.edx, m.c.ecx);
    m.c.ebx = 3;
    rotate_axes(m, 0x31_3030)?;

    m.c.eax = m.r32(0x31_306c, m.c.edi.wrapping_add(0x3c))?;
    m.load_ps(0x31_306f, 0, m.c.eax.wrapping_add(0xb0))?;
    m.load_ps(0x31_3076, 1, m.sp(0x80))?;
    m.c.eax = m.r32(0x31_307e, m.c.esi.wrapping_add(0x10))?;
    m.packed(0x31_3081, simd::addps, 1, 0)?;
    m.store_ps(0x31_3084, 1, m.sp(0x80))?;
    m.c.eax = m.r32(0x31_308c, m.c.eax.wrapping_add(0x3c))?;
    m.c.ecx = m.c.esi.wrapping_add(0x50);
    m.c.edx = m.sp(0x50);
    m.c.eax = m.add(m.c.eax, 0x80);
    m.c.edx = m.sub(m.c.edx, m.c.ecx);
    m.c.ebx = 3;
    rotate_axes(m, 0x31_30a2)?;

    m.c.eax = m.r32(0x31_30de, m.c.esi.wrapping_add(0x10))?;
    m.c.ecx = m.r32(0x31_30e1, m.c.eax.wrapping_add(0x3c))?;
    m.c.ebx = m.arg(0x31_30e4, 0xc)?;
    m.load_ps(0x31_30e7, 0, m.c.ecx.wrapping_add(0xb0))?;
    m.c.edx = m.arg(0x31_30ee, 8)?;
    m.load_ps(0x31_30f1, 1, m.sp(0x50))?;
    m.push(0x31_30f6, m.c.ebx)?;
    m.push(0x31_30f7, m.c.edx)?;
    m.c.eax = m.sp(0x68);
    m.push(0x31_30fc, m.c.eax)?;
    m.c.ecx = m.sp(0x7c);
    m.push(0x31_3101, m.c.ecx)?;
    m.c.edx = m.sp(0xb0);
    m.packed(0x31_3109, simd::addps, 1, 0)?;
    m.push(0x31_310c, m.c.edx)?;
    m.c.ecx = m.c.esi;
    m.store_ps(0x31_310f, 1, m.sp(0x64))?;
    m.call(0x31_3114, BUILD_LIMITS, 0x31_3119)
}

/// The twist axis is the normalised sum of both bodies' twist axes, and the
/// twist angle comes from the other axes through `atan2`.
fn twist_axis(m: &mut M) -> Step {
    m.load_ps(0x31_3119, 0, m.sp(0xa0))?;
    m.load_ps(0x31_3121, 1, m.sp(0x70))?;
    m.packed(0x31_3126, simd::addps, 1, 0)?;
    m.store_ps(0x31_3129, 0, m.sp(0x30))?;
    m.movaps(0, 1);
    m.packed(0x31_3131, simd::mulps, 0, 1)?;
    m.movaps(2, 0);
    m.shufps(2, 0, 0x55);
    m.scalar(0x31_313b, simd::addss, 2, 0)?;
    m.movaps(3, 0);
    m.shufps(3, 0, 0xaa);
    m.movaps(0, 3);
    m.scalar(0x31_3149, simd::addss, 0, 2)?;
    m.store_ps(0x31_314d, 0, m.sp(0x10))?;
    m.rsqrtss(2, 0);
    m.store_ss(0x31_3156, 2, m.sp(0x10))?;
    // One Newton step: 0.5 * y * (3 - x * y * y).
    m.load_ps(0x31_315c, 2, m.sp(0x10))?;
    m.scalar(0x31_3161, simd::mulss, 0, 2)?;
    m.scalar(0x31_3165, simd::mulss, 0, 2)?;
    m.c.eax = m.r32(0x31_3169, m.c.esi.wrapping_add(0x8c))?;
    m.c.ecx = m.r32(0x31_316f, m.c.esi.wrapping_add(0x90))?;
    let scratch = m.sp(0xc);
    m.w32(0x31_3175, scratch, 0x4040_0000)?;
    m.load_ss(0x31_317d, 3, scratch)?;
    m.scalar(0x31_3183, simd::subss, 3, 0)?;
    m.w32(0x31_3187, scratch, 0x3f00_0000)?;
    m.load_ss(0x31_318f, 0, scratch)?;
    m.scalar(0x31_3195, simd::mulss, 0, 2)?;
    m.scalar(0x31_3199, simd::mulss, 0, 3)?;
    m.movaps(2, 0);
    m.shufps(2, 0, 0);
    m.movaps(0, 2);
    m.packed(0x31_31a7, simd::mulps, 0, 1)?;
    m.movaps(1, 0);
    m.shufps(1, 0, 0xd2);
    m.movaps(2, 0);
    m.shufps(2, 0, 0xc9);
    m.store_ps(0x31_31b8, 0, m.sp(0x10))?;
    m.load_ps(0x31_31bd, 0, m.sp(0x60))?;
    m.movaps(3, 0);
    m.shufps(3, 0, 0xc9);
    m.movaps(4, 1);
    m.packed(0x31_31cc, simd::mulps, 4, 3)?;
    m.movaps(3, 0);
    m.shufps(3, 0, 0xd2);
    m.movaps(0, 2);
    m.packed(0x31_31d9, simd::mulps, 0, 3)?;
    m.packed(0x31_31dc, simd::subps, 0, 4)?;
    m.movaps(3, 0);
    m.shufps(3, 0, 0xd2);
    m.packed(0x31_31e6, simd::mulps, 3, 2)?;
    m.movaps(2, 0);
    m.shufps(2, 0, 0xc9);
    m.packed(0x31_31f0, simd::mulps, 2, 1)?;
    m.movaps(1, 2);
    m.load_ps(0x31_31f6, 2, m.sp(0x90))?;
    m.packed(0x31_31fe, simd::mulps, 0, 2)?;
    m.packed(0x31_3201, simd::subps, 1, 3)?;
    m.movaps(3, 0);
    m.shufps(3, 0, 0x55);
    m.w32(0x31_320b, m.sp(0x40), m.c.eax)?;
    m.w32(0x31_320f, m.sp(0x44), m.c.ecx)?;
    m.scalar(0x31_3213, simd::addss, 3, 0)?;
    m.movaps(4, 0);
    m.packed(0x31_321a, simd::mulps, 1, 2)?;
    m.shufps(4, 0, 0xaa);
    m.movaps(0, 1);
    m.shufps(0, 1, 0x55);
    m.movaps(2, 1);
    m.scalar(0x31_322b, simd::addss, 0, 1)?;
    m.shufps(2, 1, 0xaa);
    m.c.eax = m.sp(0xc);
    m.scalar(0x31_3237, simd::addss, 2, 0)?;
    m.c.edx = m.sp(0x2c);
    m.store_ss(0x31_323f, 2, m.c.eax)?;
    m.c.ecx = m.stack(0x31_3243, 0xc)?;
    m.scalar(0x31_3247, simd::addss, 4, 3)?;
    m.store_ss(0x31_324b, 4, m.c.edx)?;
    m.c.edx = m.stack(0x31_324f, 0x2c)?;
    m.push(0x31_3253, m.c.ecx)?;
    m.push(0x31_3254, m.c.edx)?;
    m.call(0x31_3255, ATAN2, 0x31_325a)
}

fn twist_schema(m: &mut M) -> Step {
    m.fstp(0x31_325a, 0x15c, m.sp(0x50))?;
    m.c.eax = m.arg(0x31_325e, 8)?;
    m.load_ps(0x31_3261, 0, m.sp(0x18))?;
    m.push(0x31_3266, m.c.ebx)?;
    m.push(0x31_3267, m.c.eax)?;
    m.c.ecx = m.sp(0x40);
    m.push(0x31_326c, m.c.ecx)?;
    m.store_ps(0x31_326d, 0, m.sp(0x44))?;
    m.call(0x31_3272, BUILD_LIMIT_SCHEMA, 0x31_3277)
}

fn angular_schema(m: &mut M) -> Step {
    m.c.edx = m.arg(0x31_3277, 8)?;
    m.push(0x31_327a, m.c.ebx)?;
    m.push(0x31_327b, m.c.edx)?;
    m.c.eax = m.sp(0x6c);
    m.push(0x31_3280, m.c.eax)?;
    m.c.ecx = m.sp(0xa0);
    m.push(0x31_3288, m.c.ecx)?;
    m.call(0x31_3289, BUILD_ANGULAR_SCHEMA, 0x31_328e)
}

/// Friction rows only with a positive friction torque.
fn friction_schema(m: &mut M) -> Step {
    m.fld(0x31_328e, 0x186, m.c.esi.wrapping_add(0x94))?;
    m.fcomp(0x31_3294, 0x01d, 0x45_dbd8)?;
    m.c.esp = m.add(m.c.esp, 0x24);
    m.fnstsw_test(0x41);
    if !m.equal() {
        return jacobian_return(m);
    }
    m.c.edx = m.r32(0x31_32a4, m.c.esi.wrapping_add(0x94))?;
    m.c.ecx = m.arg(0x31_32aa, 8)?;
    m.c.eax = m.r32(0x31_32ad, m.c.edi.wrapping_add(0x3c))?;
    m.push(0x31_32b0, m.c.ebx)?;
    m.w32(0x31_32b1, m.sp(0x1c), m.c.edx)?;
    m.push(0x31_32b5, m.c.ecx)?;
    m.c.edx = m.sp(0x18);
    m.c.eax = m.add(m.c.eax, 0x80);
    m.c.esi = m.add(m.c.esi, 0xc8);
    m.push(0x31_32c5, m.c.edx)?;
    m.w32(0x31_32c6, m.sp(0x1c), m.c.eax)?;
    m.w32(0x31_32ca, m.sp(0x28), 3)?;
    m.w32(0x31_32d2, m.sp(0x20), m.c.esi)?;
    m.call(0x31_32d6, BUILD_FRICTION_SCHEMA, 0x31_32db)
}

fn jacobian_return(m: &mut M) -> Step {
    m.c.edi = m.pop(0x31_32de)?;
    m.c.esi = m.pop(0x31_32df)?;
    m.c.ebx = m.pop(0x31_32e0)?;
    m.leave(0x31_32e1, 8)
}
