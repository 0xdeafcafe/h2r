use super::{
    ATAN2, BUILD_ANGULAR, BUILD_FRICTION, BUILD_HEADER, BUILD_LIMIT, BUILD_POINTS, TURN, ZERO,
};
use crate::havok_math::rotate_columns;
use crate::shape_math::{M, R, Step};
use x87::abi::arith_op;

pub(super) fn build(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_3810 => header(m),
        0x31_3837 => first_angular_row(m),
        0x31_3954 => second_angular_row(m),
        0x31_398e => measure_angle(m),
        0x31_3a3d => limit(m),
        0x31_3a92 => points(m),
        0x31_3aa6 => friction(m),
        0x31_3aee => {
            m.c.esp = m.add(m.c.esp, 12);
            finish(m)
        }
        _ => unreachable!("limited hinge Jacobian entry {pc:#x}"),
    }
}

fn header(m: &mut M) -> Step {
    m.frame(0x31_3810)?;
    m.c.esp = m.sub(m.c.esp, 180);
    m.c.edx = m.arg(0x31_381c, 8)?;
    m.push(0x31_381f, m.c.ebx)?;
    m.push(0x31_3820, m.c.esi)?;
    m.push(0x31_3821, m.c.edi)?;
    m.c.esi = m.c.ecx;
    m.c.ecx = m.arg(0x31_3824, 12)?;
    m.push(0x31_3827, 8)?;
    m.c.eax = m.c.esi.wrapping_add(144);
    m.push(0x31_382f, m.c.eax)?;
    m.push(0x31_3830, m.c.ecx)?;
    m.push(0x31_3831, m.c.edx)?;
    m.call(0x31_3832, BUILD_HEADER, 0x31_3837)
}

fn rotate_local_frame(m: &mut M, pc: u32, first_body: bool) -> R {
    let count = if first_body {
        m.c.ebx = 4;
        4
    } else {
        m.c.edi = 3;
        3
    };
    for _ in 0..count {
        m.load_ps(pc, 0, m.c.ecx)?;
        rotate_columns(m, pc + 3, m.c.eax)?;
        m.store_ps(pc + 50, 0, m.c.edx.wrapping_add(m.c.ecx))?;
        m.c.ecx = m.add(m.c.ecx, 16);
        if first_body {
            m.c.ebx = m.dec(m.c.ebx);
        } else {
            m.c.edi = m.dec(m.c.edi);
        }
    }
    Ok(())
}

fn first_angular_row(m: &mut M) -> Step {
    // Each body contributes a pivot and local axes in world space.
    m.c.edi = m.r32(0x31_3837, m.c.esi.wrapping_add(12))?;
    m.c.eax = m.r32(0x31_383a, m.c.edi.wrapping_add(60))?;
    m.c.ecx = m.c.esi.wrapping_add(32);
    m.c.edx = m.sp(96);
    m.c.esp = m.add(m.c.esp, 16);
    m.c.eax = m.add(m.c.eax, 128);
    m.c.edx = m.sub(m.c.edx, m.c.ecx);
    rotate_local_frame(m, 0x31_3853, true)?;

    m.c.eax = m.r32(0x31_388f, m.c.edi.wrapping_add(60))?;
    m.load_ps(0x31_3892, 0, m.c.eax.wrapping_add(176))?;
    m.load_ps(0x31_3899, 1, m.sp(80))?;
    m.c.eax = m.r32(0x31_389e, m.c.esi.wrapping_add(16))?;
    m.addps(0x31_38a1, 1, 0)?;
    m.store_ps(0x31_38a4, 1, m.sp(80))?;
    m.c.eax = m.r32(0x31_38a9, m.c.eax.wrapping_add(60))?;
    m.c.ecx = m.c.esi.wrapping_add(96);
    m.c.edx = m.sp(144);
    m.c.eax = m.add(m.c.eax, 128);
    m.c.edx = m.sub(m.c.edx, m.c.ecx);
    rotate_local_frame(m, 0x31_38c2, false)?;

    m.c.eax = m.r32(0x31_38fe, m.c.esi.wrapping_add(16))?;
    m.c.ecx = m.r32(0x31_3901, m.c.eax.wrapping_add(60))?;
    m.load_ps(0x31_3904, 0, m.c.ecx.wrapping_add(176))?;
    m.load_ps(0x31_390b, 1, m.sp(144))?;
    m.c.edi = m.arg(0x31_3913, 12)?;
    m.c.ebx = m.arg(0x31_3916, 8)?;
    m.addps(0x31_3919, 1, 0)?;
    m.load_ps(0x31_391c, 0, m.sp(112))?;
    m.store_ps(0x31_3921, 0, m.sp(64))?;
    m.load_ps(0x31_3926, 0, m.sp(128))?;
    m.push(0x31_392e, m.c.edi)?;
    m.c.edx = m.sp(36);
    m.store_ps(0x31_3933, 0, m.sp(36))?;
    m.load_ps(0x31_3938, 0, m.sp(164))?;
    m.push(0x31_3940, m.c.ebx)?;
    m.push(0x31_3941, m.c.edx)?;
    m.store_ps(0x31_3942, 1, m.sp(156))?;
    m.store_ps(0x31_394a, 0, m.sp(60))?;
    m.call(0x31_394f, BUILD_ANGULAR, 0x31_3954)
}

fn second_angular_row(m: &mut M) -> Step {
    m.load_ps(0x31_3954, 0, m.sp(140))?;
    m.load_ps(0x31_395c, 1, m.sp(172))?;
    m.store_ps(0x31_3964, 0, m.sp(76))?;
    m.load_ps(0x31_3969, 0, m.sp(124))?;
    m.push(0x31_396e, m.c.edi)?;
    m.store_ps(0x31_396f, 0, m.sp(48))?;
    m.load_ps(0x31_3974, 0, 0x41_24a0)?;
    m.c.eax = m.sp(48);
    m.push(0x31_397f, m.c.ebx)?;
    m.xorps(1, m.x(0));
    m.push(0x31_3983, m.c.eax)?;
    m.store_ps(0x31_3984, 1, m.sp(72))?;
    m.call(0x31_3989, BUILD_ANGULAR, 0x31_398e)
}

fn measure_angle(m: &mut M) -> Step {
    // Cosine is the dot of the rotated reference and perpendicular axes.
    // Sine comes from projecting their cross-product frame onto A.
    m.load_ps(0x31_398e, 1, m.sp(200))?;
    m.load_ps(0x31_3996, 0, m.sp(120))?;
    m.load_ps(0x31_399b, 2, m.sp(136))?;
    m.c.ecx = m.r32(0x31_39a3, m.c.esi.wrapping_add(200))?;
    m.c.edx = m.r32(0x31_39a9, m.c.esi.wrapping_add(204))?;
    m.store_ps(0x31_39af, 0, m.sp(56))?;
    m.movaps(0, 1);
    m.mulps(0x31_39b7, 0, 2)?;
    m.pick(3, 0, 0x55);
    m.addss(0x31_39c1, 3, 0)?;
    m.pick(4, 0, 0xaa);
    m.load_ps(0x31_39cc, 0, m.sp(184))?;
    m.addss(0x31_39d4, 4, 3)?;
    m.pick(3, 0, 0xc9);
    m.c.eax = m.sp(52);
    m.store_ss(0x31_39e3, 4, m.c.eax)?;
    m.c.eax = m.stack(0x31_39e7, 52)?;
    m.pick(4, 1, 0xd2);
    m.mulps(0x31_39f2, 4, 3)?;
    m.pick(3, 0, 0xd2);
    m.pick(0, 1, 0xc9);
    m.mulps(0x31_3a03, 0, 3)?;
    m.subps(0x31_3a06, 0, 4)?;
    m.mulps(0x31_3a09, 0, 2)?;
    m.movaps(1, 0);
    m.w32(0x31_3a0f, m.sp(72), m.c.ecx)?;
    m.shufps(1, 0, 0x55);
    m.movaps(2, 0);
    m.addss(0x31_3a1a, 1, 0)?;
    m.shufps(2, 0, 0xaa);
    m.c.ecx = m.sp(48);
    m.addss(0x31_3a26, 2, 1)?;
    m.w32(0x31_3a2a, m.sp(76), m.c.edx)?;
    m.store_ss(0x31_3a2e, 2, m.c.ecx)?;
    m.c.edx = m.stack(0x31_3a32, 48)?;
    m.push(0x31_3a36, m.c.edx)?;
    m.push(0x31_3a37, m.c.eax)?;
    m.call(0x31_3a38, ATAN2, 0x31_3a3d)
}

fn limit(m: &mut M) -> Step {
    // Keep the new angle within one turn of the saved angle.
    const WRAP: u32 = 0x41_485c;
    let last = m.c.esi.wrapping_add(212);
    m.fst(0x31_3a3d, 0x154, m.sp(88), false)?;
    m.fld(0x31_3a41, 0x186, last)?;
    m.c.esp = m.add(m.c.esp, 32);
    m.freg(0x31_3a4a, 0x0e1, arith_op::SUB, 0, 1)?;
    m.fcomp(0x31_3a4c, 0x01d, WRAP)?;
    if !m.status_any(0x41) {
        m.farith(0x31_3a59, 0x005, arith_op::ADD, TURN)?;
        m.fst(0x31_3a7c, 0x154, m.sp(56), false)?;
    } else {
        m.fld_top(0x31_3a61)?;
        m.farith(0x31_3a63, 0x0a6, arith_op::SUB, last)?;
        m.fcomp(0x31_3a69, 0x01d, WRAP)?;
        if !m.status_any(0x41) {
            m.farith(0x31_3a76, 0x025, arith_op::SUB, TURN)?;
            m.fst(0x31_3a7c, 0x154, m.sp(56), false)?;
        }
    }

    m.push(0x31_3a80, m.c.edi)?;
    m.fst(0x31_3a81, 0x19e, last, true)?;
    m.c.ecx = m.sp(36);
    m.push(0x31_3a8b, m.c.ebx)?;
    m.push(0x31_3a8c, m.c.ecx)?;
    m.call(0x31_3a8d, BUILD_LIMIT, 0x31_3a92)
}

fn points(m: &mut M) -> Step {
    m.push(0x31_3a92, m.c.edi)?;
    m.push(0x31_3a93, m.c.ebx)?;
    m.c.edx = m.sp(164);
    m.push(0x31_3a9b, m.c.edx)?;
    m.c.eax = m.sp(104);
    m.push(0x31_3aa0, m.c.eax)?;
    m.call(0x31_3aa1, BUILD_POINTS, 0x31_3aa6)
}

fn friction(m: &mut M) -> Step {
    m.fld(0x31_3aa6, 0x105, ZERO)?;
    m.fld(0x31_3aac, 0x186, m.c.esi.wrapping_add(208))?;
    m.c.esp = m.add(m.c.esp, 28);
    m.fucompp(0x31_3ab5)?;
    if !m.status_parity(0x44) {
        return finish(m);
    }

    m.c.edx = m.r32(0x31_3abe, m.c.esi.wrapping_add(208))?;
    m.push(0x31_3ac4, m.c.edi)?;
    m.c.eax = m.sp(36);
    m.c.ecx = m.sp(100);
    m.push(0x31_3acd, m.c.ebx)?;
    m.c.esi = m.add(m.c.esi, 192);
    m.push(0x31_3ad4, m.c.eax)?;
    m.w32(0x31_3ad5, m.sp(44), m.c.ecx)?;
    m.w32(0x31_3ad9, m.sp(52), m.c.edx)?;
    m.w32(0x31_3add, m.sp(56), 1)?;
    m.w32(0x31_3ae5, m.sp(48), m.c.esi)?;
    m.call(0x31_3ae9, BUILD_FRICTION, 0x31_3aee)
}

fn finish(m: &mut M) -> Step {
    m.c.edi = m.pop(0x31_3af1)?;
    m.c.esi = m.pop(0x31_3af2)?;
    m.c.ebx = m.pop(0x31_3af3)?;
    m.leave(0x31_3af4, 8)
}
