use super::{
    BUILD_ANGULAR, BUILD_FRICTION, BUILD_HEADER, BUILD_LIMIT, BUILD_LINEAR, MULTIPLY_MATRICES,
    ROTATE_DIRECTION, TRANSFORM_POSITION,
};
use crate::shape_math::{M, Step};

pub(super) fn build(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_4fc0 => header(m),
        0x31_4fe7 => basis(m),
        0x31_501d => first_rotation_row(m),
        0x31_5056 => second_rotation_row(m),
        0x31_5089 => third_rotation_row(m),
        0x31_50b8 => first_pivot(m),
        0x31_50d5 => second_pivot(m),
        0x31_50f2 => slide_axis(m),
        0x31_510c => slide_pivot(m),
        0x31_5171 => first_cross_axis_row(m),
        0x31_517d => second_cross_axis_row(m),
        0x31_51c0 => slide_limit(m),
        0x31_5213 => slide_friction(m),
        0x31_5266 => {
            m.c.esp = m.add(m.c.esp, 12);
            finish(m)
        }
        _ => unreachable!("prismatic Jacobian entry {pc:#x}"),
    }
}

fn header(m: &mut M) -> Step {
    m.frame(0x31_4fc0)?;
    m.c.esp = m.sub(m.c.esp, 0xe4);
    m.push(0x31_4fcc, m.c.ebx)?;
    m.c.ebx = m.arg(0x31_4fcd, 8)?;
    m.push(0x31_4fd0, m.c.esi)?;
    m.push(0x31_4fd1, m.c.edi)?;
    m.c.edi = m.arg(0x31_4fd2, 12)?;
    m.c.esi = m.c.ecx;
    m.push(0x31_4fd7, 8)?;
    m.c.eax = m.c.esi.wrapping_add(172);
    m.push(0x31_4fdf, m.c.eax)?;
    m.push(0x31_4fe0, m.c.edi)?;
    m.push(0x31_4fe1, m.c.ebx)?;
    m.call(0x31_4fe2, BUILD_HEADER, 0x31_4fe7)
}

fn basis(m: &mut M) -> Step {
    // Transform the relative orientation by B's motion basis.
    m.c.eax = m.r32(0x31_4fe7, m.c.esi.wrapping_add(16))?;
    m.c.ecx = m.r32(0x31_4fea, m.c.esi.wrapping_add(12))?;
    m.w32(0x31_4fed, m.sp(40), m.c.eax)?;
    m.c.eax = m.r32(0x31_4ff1, m.c.eax.wrapping_add(60))?;
    m.c.eax = m.add(m.c.eax, 128);
    m.w32(0x31_4ff9, m.sp(36), m.c.eax)?;
    m.c.eax = m.r32(0x31_4ffd, m.c.ecx.wrapping_add(60))?;
    m.c.esp = m.add(m.c.esp, 16);
    m.c.edx = m.c.esi.wrapping_add(112);
    m.push(0x31_5006, m.c.edx)?;
    m.c.eax = m.add(m.c.eax, 128);
    m.w32(0x31_500c, m.sp(32), m.c.ecx)?;
    m.push(0x31_5010, m.c.eax)?;
    m.c.ecx = m.sp(184);
    m.call(0x31_5018, MULTIPLY_MATRICES, 0x31_501d)
}

fn first_rotation_row(m: &mut M) -> Step {
    m.load_ps(0x31_501d, 0, m.sp(176))?;
    m.c.ecx = m.stack(0x31_5025, 20)?;
    m.store_ps(0x31_5029, 0, m.sp(112))?;
    m.load_ps(0x31_502e, 0, m.c.ecx.wrapping_add(16))?;
    m.push(0x31_5032, m.c.edi)?;
    m.c.edx = m.sp(116);
    m.store_ps(0x31_5037, 0, m.sp(132))?;
    m.load_ps(0x31_503f, 0, m.sp(212))?;
    m.push(0x31_5047, m.c.ebx)?;
    m.push(0x31_5048, m.c.edx)?;
    m.store_ps(0x31_5049, 0, m.sp(156))?;
    m.call(0x31_5051, BUILD_ANGULAR, 0x31_5056)
}

fn second_rotation_row(m: &mut M) -> Step {
    m.load_ps(0x31_5056, 0, m.sp(204))?;
    m.c.eax = m.stack(0x31_505e, 32)?;
    m.store_ps(0x31_5062, 0, m.sp(44))?;
    m.load_ps(0x31_5067, 0, m.c.eax.wrapping_add(32))?;
    m.push(0x31_506b, m.c.edi)?;
    m.c.ecx = m.sp(48);
    m.store_ps(0x31_5070, 0, m.sp(64))?;
    m.load_ps(0x31_5075, 0, m.sp(128))?;
    m.push(0x31_507d, m.c.ebx)?;
    m.push(0x31_507e, m.c.ecx)?;
    m.store_ps(0x31_507f, 0, m.sp(88))?;
    m.call(0x31_5084, BUILD_ANGULAR, 0x31_5089)
}

fn third_rotation_row(m: &mut M) -> Step {
    m.load_ps(0x31_5089, 0, m.sp(56))?;
    m.c.edx = m.stack(0x31_508e, 44)?;
    m.store_ps(0x31_5092, 0, m.sp(88))?;
    m.load_ps(0x31_5097, 0, m.sp(168))?;
    m.push(0x31_509f, m.c.edi)?;
    m.c.eax = m.sp(60);
    m.store_ps(0x31_50a4, 0, m.sp(60))?;
    m.load_ps(0x31_50a9, 0, m.c.edx)?;
    m.push(0x31_50ac, m.c.ebx)?;
    m.push(0x31_50ad, m.c.eax)?;
    m.store_ps(0x31_50ae, 0, m.sp(84))?;
    m.call(0x31_50b3, BUILD_ANGULAR, 0x31_50b8)
}

fn first_pivot(m: &mut M) -> Step {
    m.c.edx = m.stack(0x31_50b8, 64)?;
    m.c.eax = m.r32(0x31_50bc, m.c.edx.wrapping_add(60))?;
    m.c.esp = m.add(m.c.esp, 36);
    m.c.ecx = m.c.esi.wrapping_add(32);
    m.push(0x31_50c5, m.c.ecx)?;
    m.c.eax = m.add(m.c.eax, 128);
    m.push(0x31_50cb, m.c.eax)?;
    m.c.ecx = m.sp(104);
    m.call(0x31_50d0, TRANSFORM_POSITION, 0x31_50d5)
}

fn second_pivot(m: &mut M) -> Step {
    m.c.edx = m.stack(0x31_50d5, 24)?;
    m.c.eax = m.r32(0x31_50d9, m.c.edx.wrapping_add(60))?;
    m.c.ecx = m.c.esi.wrapping_add(48);
    m.push(0x31_50df, m.c.ecx)?;
    m.c.eax = m.add(m.c.eax, 128);
    m.push(0x31_50e5, m.c.eax)?;
    m.c.ecx = m.sp(168);
    m.call(0x31_50ed, TRANSFORM_POSITION, 0x31_50f2)
}

fn slide_axis(m: &mut M) -> Step {
    m.c.ecx = m.c.esi.wrapping_add(80);
    m.c.edx = m.stack(0x31_50f5, 24)?;
    m.c.eax = m.r32(0x31_50f9, m.c.edx.wrapping_add(60))?;
    m.push(0x31_50fc, m.c.ecx)?;
    m.c.eax = m.add(m.c.eax, 128);
    m.push(0x31_5102, m.c.eax)?;
    m.c.ecx = m.sp(88);
    m.call(0x31_5107, ROTATE_DIRECTION, 0x31_510c)
}

fn slide_pivot(m: &mut M) -> Step {
    // Project the relative pivot onto the slide axis and move B's pivot
    // along the slide before forming the two perpendicular rows.
    m.load_ps(0x31_510c, 3, m.sp(96))?;
    m.load_ps(0x31_5111, 1, m.sp(160))?;
    m.load_ps(0x31_5119, 2, m.sp(80))?;
    m.c.edx = m.stack(0x31_511e, 24)?;
    m.c.eax = m.r32(0x31_5122, m.c.edx.wrapping_add(60))?;
    m.movaps(0, 3);
    m.subps(0x31_5128, 0, 1)?;
    m.mulps(0x31_512b, 0, 2)?;
    m.pick(4, 0, 0x55);
    m.movaps(5, 0);
    m.addss(0x31_5138, 4, 0)?;
    m.shufps(5, 0, 0xaa);
    m.store_ps(0x31_5140, 3, m.sp(32))?;
    m.movaps(0, 5);
    m.addss(0x31_5148, 0, 4)?;
    m.c.ecx = m.c.esi.wrapping_add(96);
    m.movaps(3, 0);
    m.push(0x31_5152, m.c.ecx)?;
    m.shufps(3, 0, 0);
    m.c.eax = m.add(m.c.eax, 128);
    m.mulps(0x31_515c, 3, 2)?;
    m.addps(0x31_515f, 1, 3)?;
    m.push(0x31_5162, m.c.eax)?;
    m.c.ecx = m.sp(72);
    m.store_ps(0x31_5167, 1, m.sp(56))?;
    m.call(0x31_516c, ROTATE_DIRECTION, 0x31_5171)
}

fn first_cross_axis_row(m: &mut M) -> Step {
    m.push(0x31_5171, m.c.edi)?;
    m.c.ecx = m.sp(36);
    m.push(0x31_5176, m.c.ebx)?;
    m.push(0x31_5177, m.c.ecx)?;
    m.call(0x31_5178, BUILD_LINEAR, 0x31_517d)
}

fn second_cross_axis_row(m: &mut M) -> Step {
    // Cross the rotated perpendicular and slide directions.
    m.load_ps(0x31_517d, 0, m.sp(76))?;
    m.pick(1, 0, 0xc9);
    m.movaps(2, 1);
    m.load_ps(0x31_518c, 1, m.sp(92))?;
    m.pick(3, 1, 0xd2);
    m.mulps(0x31_5198, 3, 2)?;
    m.pick(2, 0, 0xd2);
    m.push(0x31_51a2, m.c.edi)?;
    m.pick(0, 1, 0xc9);
    m.c.edx = m.sp(48);
    m.mulps(0x31_51ae, 0, 2)?;
    m.push(0x31_51b1, m.c.ebx)?;
    m.subps(0x31_51b2, 0, 3)?;
    m.push(0x31_51b5, m.c.edx)?;
    m.store_ps(0x31_51b6, 0, m.sp(88))?;
    m.call(0x31_51bb, BUILD_LINEAR, 0x31_51c0)
}

fn slide_limit(m: &mut M) -> Step {
    m.load_ps(0x31_51c0, 0, m.sp(120))?;
    m.c.eax = m.r32(0x31_51c5, m.c.esi.wrapping_add(160))?;
    m.c.ecx = m.r32(0x31_51cb, m.c.esi.wrapping_add(164))?;
    m.store_ps(0x31_51d1, 0, m.sp(200))?;
    m.load_ps(0x31_51d9, 0, m.sp(184))?;
    m.push(0x31_51e1, m.c.edi)?;
    m.c.edx = m.sp(204);
    m.store_ps(0x31_51e9, 0, m.sp(220))?;
    m.load_ps(0x31_51f1, 0, m.sp(108))?;
    m.push(0x31_51f6, m.c.ebx)?;
    m.push(0x31_51f7, m.c.edx)?;
    m.w32(0x31_51f8, m.sp(260), m.c.eax)?;
    m.w32(0x31_51ff, m.sp(264), m.c.ecx)?;
    m.store_ps(0x31_5206, 0, m.sp(244))?;
    m.call(0x31_520e, BUILD_LIMIT, 0x31_5213)
}

fn slide_friction(m: &mut M) -> Step {
    m.fld(0x31_5213, 0x186, m.c.esi.wrapping_add(168))?;
    m.fcomp(0x31_5219, 0x01d, 0x45_dbd8)?;
    m.c.esp = m.add(m.c.esp, 36);
    if m.status_any(0x41) {
        return finish(m);
    }

    m.load_ps(0x31_5229, 0, m.sp(96))?;
    m.c.eax = m.r32(0x31_522e, m.c.esi.wrapping_add(168))?;
    m.push(0x31_5234, m.c.edi)?;
    m.c.ecx = m.sp(116);
    m.store_ps(0x31_5239, 0, m.sp(116))?;
    m.load_ps(0x31_523e, 0, m.sp(84))?;
    m.push(0x31_5243, m.c.ebx)?;
    m.c.esi = m.add(m.c.esi, 220);
    m.push(0x31_524a, m.c.ecx)?;
    m.store_ps(0x31_524b, 0, m.sp(140))?;
    m.w32(0x31_5253, m.sp(156), m.c.eax)?;
    m.w32(0x31_525a, m.sp(160), m.c.esi)?;
    m.call(0x31_5261, BUILD_FRICTION, 0x31_5266)
}

fn finish(m: &mut M) -> Step {
    m.c.edi = m.pop(0x31_5269)?;
    m.c.esi = m.pop(0x31_526a)?;
    m.c.ebx = m.pop(0x31_526b)?;
    m.leave(0x31_526c, 8)
}
