//! `0x306580`: the separating-axis test over the two boxes' fifteen axes,
//! with `0x305b30`, the cross-axis projection it feeds on.

use super::cpu::*;

const START: u32 = 0x0030_6580;
const PROJ_X: u32 = 0x0030_6811;
const ROOT_X: u32 = 0x0030_68a7;
const PICK_X: u32 = 0x0030_690a;
const PROJ_Y: u32 = 0x0030_693b;
const ROOT_Y: u32 = 0x0030_69d1;
const PICK_Y: u32 = 0x0030_6a34;
const PROJ_Z: u32 = 0x0030_6a65;
const ROOT_Z: u32 = 0x0030_6afe;
const ABOVE: u32 = 0x0030_6b28;
const PICK_Z: u32 = 0x0030_6b60;
pub(super) const RESUMES: &[u32] = &[
    PROJ_X, ROOT_X, PICK_X, PROJ_Y, ROOT_Y, PICK_Y, PROJ_Z, ROOT_Z, ABOVE, PICK_Z,
];

/// `0x305b30(this, out, i, j)`: the axis pair's projected rotation terms.
pub(super) fn set_projection(m: &mut M, _: u32) -> Step {
    m.frame(0x20)?;
    let t = m.c.ecx;
    m.c.eax = m.arg(0xc)?;
    let i = t.wrapping_add(m.c.eax.wrapping_mul(4));
    m.fld((0x305b3c, 0x144), i.wrapping_add(0x70))?;
    m.c.edx = m.arg(0x10)?;
    let j = t.wrapping_add(m.c.edx.wrapping_mul(4));
    m.fstp((0x305b43, 0x15c), m.sp(0x10))?;
    m.w32(m.sp(0x1c), 0)?;
    m.fld((0x305b4f, 0x184), i.wrapping_add(0x80))?;
    m.fstp((0x305b56, 0x15c), m.sp(0x14))?;
    m.fld((0x305b5a, 0x184), i.wrapping_add(0x90))?;
    m.fstp((0x305b61, 0x15c), m.sp(0x18))?;
    m.load(1, m.sp(0x10))?;
    m.fld((0x305b6a, 0x184), j.wrapping_add(0xb0))?;
    m.w32(m.sp(0x1c), 0)?;
    m.fstp((0x305b79, 0x15c), m.sp(0xc))?;
    m.fld((0x305b7d, 0x144), j.wrapping_add(0x70))?;
    m.load_ss(0, m.sp(0xc))?;
    m.fstp((0x305b87, 0x15c), m.sp(0x10))?;
    m.mov(2, 0);
    m.fld((0x305b8e, 0x184), j.wrapping_add(0x80))?;
    m.shuf(2, 0, 0);
    m.fstp((0x305b99, 0x15c), m.sp(0x14))?;
    m.mov(0, 2);
    m.fld((0x305ba0, 0x184), j.wrapping_add(0x90))?;
    m.mulps(0x305ba7, 0, 1)?;
    m.fstp((0x305baa, 0x15c), m.sp(0x18))?;
    m.load(2, m.sp(0x10))?;
    m.fld((0x305bb3, 0x184), i.wrapping_add(0xb0))?;
    m.c.eax = m.arg(8)?;
    m.fstp((0x305bbd, 0x15c), m.sp(0xc))?;
    m.load_ss(1, m.sp(0xc))?;
    m.spread(3, 1, 0);
    m.mov(1, 3);
    m.mulps(0x305bd1, 1, 2)?;
    m.subps(0x305bd4, 0, 1)?;
    m.at(0x0030_5bd7);
    m.store(m.c.eax, 0)?;
    m.load(1, MAGNITUDE)?;
    m.andps(0, m.x(1));
    m.store(m.c.eax, 0)?;
    m.leave(0xc)
}

/// The boxes are apart: store `false`.
fn apart(m: &mut M) -> Step {
    m.c.eax = m.arg(8)?;
    m.w8(m.c.eax, 0)?;
    finish(m)
}

fn finish(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.leave(4)
}

/// `[esp+offset] += st0 = a*r[x] + b*r[y] + ...`: each term is the stack slot
/// of an absolute rotation entry and the offset of an extent.
fn radius(m: &mut M, start: u32, terms: [(u32, u32); 4], to: u32) -> Fault {
    for (n, (slot, extent)) in terms.into_iter().enumerate() {
        let pc = start + [0, 7, 16, 25][n];
        m.fld((pc, 0x144), m.sp(slot))?;
        m.fmul((pc + 4, 0x04e), m.c.esi.wrapping_add(extent))?;
        if n != 0 {
            m.faddp((pc + 7, 0x6c1))?;
        }
    }
    m.fstp((start + 34, 0x15c), m.sp(to))
}

type Reg = fn(&mut runtime::CpuAbi) -> &mut u32;

/// The distance on the three axes of one row against its radius, keeping the
/// lanes above the tolerance: true when an axis separates. `limit` holds the
/// tolerance and `mask` the separating lanes.
fn separates(m: &mut M, pc: u32, limit: Reg, mask: Reg) -> Fault<bool> {
    m.load(0, m.sp(0x14))?;
    m.load(1, m.sp(0x24))?;
    let tolerance = m.r32(m.c.edi)?;
    *limit(m.c) = tolerance;
    m.subps(pc, 1, 0)?;
    m.load(0, m.sp(0x44))?;
    m.mulps(pc + 8, 0, 1)?;
    m.w32(m.sp(0x10), tolerance)?;
    m.load_ss(1, m.sp(0x10))?;
    m.spread(2, 1, 0);
    m.cmpltps(pc + 28, 2, 0)?;
    m.c.esp = m.add(m.c.esp, 4);
    let bits = m.movmskps(2);
    let lanes = m.and(bits, 7);
    *mask(m.c) = lanes;
    m.store(m.sp(0x20), 0)?;
    m.w32(m.sp(0xc), lanes)?;
    Ok(lanes != 0)
}

/// Push the four arguments of the per-lane select and call it.
fn pick(m: &mut M, resume: u32) -> Step {
    m.c.ecx = m.sp(0xa0);
    m.push(m.c.ecx)?;
    m.c.edx = m.sp(0x44);
    m.push(m.c.edx)?;
    m.c.eax = m.sp(0xb8);
    m.push(m.c.eax)?;
    m.c.ecx = m.sp(0x2c);
    m.push(m.c.ecx)?;
    m.call(0x0030_5990, resume)
}

/// The six face axes, then the first cross row's projection.
fn faces(m: &mut M) -> Step {
    m.frame(0xb8)?;
    m.load(2, MAGNITUDE)?;
    m.w32(m.sp(4), 0x4479_ffff)?;
    m.load_ss(0, m.sp(4))?;
    m.store(m.sp(0x98), 0)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    let t = m.c.esi;
    m.at(0x0030_65ac);
    m.load(4, t.wrapping_add(0x80))?;
    m.load(1, t.wrapping_add(0x90))?;
    m.load(3, t.wrapping_add(0x20))?;
    m.c.eax = m.r32(t.wrapping_add(0x60))?;
    m.andps(4, m.x(2));
    m.andps(1, m.x(2));
    m.w32(m.sp(8), 0xdbb1_a2bc)?;
    m.load_ss(0, m.sp(8))?;
    m.store(m.sp(0xac), 0)?;
    m.load(0, t.wrapping_add(0x70))?;
    m.andps(0, m.x(2));
    m.load(2, t.wrapping_add(0x30))?;
    m.spread(5, 2, 0xaa);
    m.mov(6, 1);
    m.mulps(0x3065f2, 6, 5)?;
    m.spread(5, 2, 0x55);
    m.mov(7, 4);
    m.mulps(0x3065ff, 7, 5)?;
    m.spread(5, 2, 0);
    m.mov(2, 0);
    m.mulps(0x30660c, 2, 5)?;
    m.addps(0x30660f, 2, 7)?;
    m.addps(0x306612, 2, 6)?;
    m.addps(0x306615, 2, 3)?;
    m.mov(3, 2);
    m.load(2, t.wrapping_add(0xb0))?;
    m.andps(2, m.m128(MAGNITUDE)?);
    m.push(m.c.edi)?;
    m.c.edi = t.wrapping_add(0x60);
    m.subps(0x30662d, 2, 3)?;
    m.w32(m.sp(0xc), m.c.eax)?;
    m.load_ss(3, m.sp(0xc))?;
    m.spread(5, 3, 0);
    m.cmpltps(0x306641, 5, 2)?;
    m.c.ecx = m.movmskps(5);
    m.c.ecx = m.and(m.c.ecx, 7);
    m.store(m.sp(0x50), 0)?;
    m.store(m.sp(0x60), 4)?;
    m.store(m.sp(0x70), 1)?;
    m.store(m.sp(0x10), 2)?;
    m.store(m.sp(0x20), 3)?;
    let separated = !m.zf();
    m.w32(m.sp(0xc), m.c.ecx)?;
    if separated {
        return apart(m);
    }
    m.c.edx = m.r32(m.sp(0x10))?;
    m.c.eax = m.r32(m.sp(0x14))?;
    m.c.ecx = m.r32(m.sp(0x18))?;
    m.load(5, t.wrapping_add(0x30))?;
    m.mov(2, 0);
    m.shuf(0, 4, 0xee);
    m.spread(3, 1, 0x44);
    m.shuf(2, 4, 0x44);
    m.w32(t.wrapping_add(0xd0), m.c.edx)?;
    m.spread(7, 1, 0xee);
    m.shuf(0, 7, 0x88);
    m.w32(t.wrapping_add(0xd4), m.c.eax)?;
    m.w32(t.wrapping_add(0xd8), m.c.ecx)?;
    m.store(m.sp(0x40), 3)?;
    m.load(3, t.wrapping_add(0x20))?;
    m.spread(6, 3, 0xaa);
    m.mulps(0x3066bd, 0, 6)?;
    m.mov(1, 0);
    m.mov(6, 2);
    m.spread(0, 3, 0x55);
    m.mov(4, 0);
    m.load(0, m.sp(0x40))?;
    m.shuf(2, 0, 0x88);
    m.shuf(6, 0, 0xdd);
    m.load(0, MAGNITUDE)?;
    m.mulps(0x3066e4, 6, 4)?;
    m.spread(4, 3, 0);
    m.mulps(0x3066ee, 2, 4)?;
    m.addps(0x3066f1, 2, 6)?;
    m.addps(0x3066f4, 2, 1)?;
    m.load(1, t.wrapping_add(0xc0))?;
    m.addps(0x3066fe, 2, 5)?;
    m.andps(1, m.x(0));
    m.mov(0, 1);
    m.load(1, m.sp(0x20))?;
    m.subps(0x30670c, 0, 2)?;
    m.spread(2, 1, 0);
    m.cmpltps(0x306716, 2, 0)?;
    m.c.edx = m.movmskps(2);
    m.c.edx = m.and(m.c.edx, 7);
    m.store(m.sp(0x10), 0)?;
    let separated = !m.zf();
    m.w32(m.sp(0xc), m.c.edx)?;
    if separated {
        return apart(m);
    }
    m.c.eax = m.r32(m.sp(0x10))?;
    m.c.ecx = m.r32(m.sp(0x14))?;
    m.c.edx = m.r32(m.sp(0x18))?;
    m.w32(t.wrapping_add(0xdc), m.c.eax)?;
    m.w32(t.wrapping_add(0xe0), m.c.ecx)?;
    m.w32(t.wrapping_add(0xe4), m.c.edx)?;
    // The squares of the rotation's columns, for the cross axes' lengths.
    m.c.eax = m.r32(t.wrapping_add(0x70))?;
    m.c.ecx = m.r32(t.wrapping_add(0x80))?;
    m.c.edx = m.r32(t.wrapping_add(0x90))?;
    m.w32(m.sp(0x80), m.c.eax)?;
    m.c.eax = m.r32(t.wrapping_add(0x74))?;
    m.w32(m.sp(0x84), m.c.ecx)?;
    m.c.ecx = m.r32(t.wrapping_add(0x84))?;
    m.w32(m.sp(0x88), m.c.edx)?;
    m.c.edx = m.r32(t.wrapping_add(0x94))?;
    m.w32(m.sp(0x90), m.c.eax)?;
    m.c.eax = m.r32(t.wrapping_add(0x78))?;
    m.w32(m.sp(0x8c), 0)?;
    m.load(0, m.sp(0x80))?;
    m.mulps(0x30679d, 0, 0)?;
    m.w32(m.sp(0x94), m.c.ecx)?;
    m.c.ecx = m.r32(t.wrapping_add(0x88))?;
    m.store(m.sp(0x80), 0)?;
    m.w32(m.sp(0x98), m.c.edx)?;
    m.c.edx = m.r32(t.wrapping_add(0x98))?;
    m.w32(m.sp(0x9c), 0)?;
    m.load(0, m.sp(0x90))?;
    m.w32(m.sp(0x30), m.c.eax)?;
    m.mulps(0x3067d9, 0, 0)?;
    m.push(2)?;
    m.w32(m.sp(0x38), m.c.ecx)?;
    m.w32(m.sp(0x3c), m.c.edx)?;
    m.store(m.sp(0x94), 0)?;
    m.w32(m.sp(0x40), 0)?;
    m.load(0, m.sp(0x34))?;
    m.push(1)?;
    m.c.eax = m.sp(0x28);
    m.mulps(0x306801, 0, 0)?;
    m.push(m.c.eax)?;
    m.c.ecx = m.c.esi;
    m.store(m.sp(0x3c), 0)?;
    m.call(0x0030_5b30, PROJ_X)
}

/// `0x306580(this, out)`.
pub(super) fn check_intersection(m: &mut M, pc: u32) -> Step {
    match pc {
        START => faces(m),
        PROJ_X => {
            m.fld((0x306811, 0x144), m.sp(0x58))?;
            m.fmul((0x306815, 0x04e), m.c.esi.wrapping_add(0x24))?;
            m.load(0, m.sp(0x30))?;
            m.fld((0x30681d, 0x144), m.sp(0x54))?;
            m.addps_m(0x306821, 0, m.sp(0x90))?;
            m.fmul((0x306829, 0x04e), m.c.esi.wrapping_add(0x28))?;
            m.w32(m.sp(0x1c), 0)?;
            m.faddp((0x306834, 0x6c1))?;
            for (slot, extent, pc) in [(0x60, 0x38, 0x306836), (0x70, 0x34, 0x306836 + 9)] {
                m.fld((pc, 0x144), m.sp(slot))?;
                m.fmul((pc + 4, 0x04e), m.c.esi.wrapping_add(extent))?;
                m.faddp((pc + 7, 0x6c1))?;
            }
            m.fstp((0x306848, 0x15c), m.sp(0x10))?;
            radius(
                m,
                0x30684c,
                [(0x68, 0x24), (0x64, 0x28), (0x70, 0x30), (0x50, 0x38)],
                0x14,
            )?;
            radius(
                m,
                0x306872,
                [(0x78, 0x24), (0x74, 0x28), (0x60, 0x30), (0x50, 0x34)],
                0x18,
            )?;
            m.c.ecx = m.sp(0x40);
            m.push(m.c.ecx)?;
            m.store(m.sp(0x44), 0)?;
            m.call(0x0030_5940, ROOT_X)
        }
        ROOT_X => {
            if separates(m, 0x3068b3, |c| &mut c.edx, |c| &mut c.eax)? {
                return apart(m);
            }
            pick(m, PICK_X)
        }
        PICK_X => {
            m.c.edx = m.r32(m.sp(0x30))?;
            m.c.ecx = m.r32(m.sp(0x38))?;
            m.c.eax = m.r32(m.sp(0x34))?;
            m.c.esp = m.add(m.c.esp, 0x10);
            m.push(0)?;
            m.w32(m.c.esi.wrapping_add(0xe8), m.c.edx)?;
            m.push(2)?;
            m.c.edx = m.sp(0x28);
            m.w32(m.c.esi.wrapping_add(0x100), m.c.ecx)?;
            m.push(m.c.edx)?;
            m.c.ecx = m.c.esi;
            m.w32(m.c.esi.wrapping_add(0xf4), m.c.eax)?;
            m.call(0x0030_5b30, PROJ_Y)
        }
        PROJ_Y => {
            m.fld((0x30693b, 0x144), m.sp(0x64))?;
            m.fmul((0x30693f, 0x04e), m.c.esi.wrapping_add(0x38))?;
            m.load(0, m.sp(0x30))?;
            m.fld((0x306947, 0x144), m.sp(0x50))?;
            m.addps_m(0x30694b, 0, m.sp(0x80))?;
            m.fmul((0x306953, 0x04e), m.c.esi.wrapping_add(0x28))?;
            m.c.eax = m.sp(0x40);
            m.push(m.c.eax)?;
            m.w32(m.sp(0x20), 0)?;
            m.faddp((0x306963, 0x6c1))?;
            m.store(m.sp(0x44), 0)?;
            for (slot, extent, pc) in [(0x5c, 0x20, 0x30696a), (0x78, 0x34, 0x30696a + 9)] {
                m.fld((pc, 0x144), m.sp(slot))?;
                m.fmul((pc + 4, 0x04e), m.c.esi.wrapping_add(extent))?;
                m.faddp((pc + 7, 0x6c1))?;
            }
            m.fstp((0x30697c, 0x15c), m.sp(0x14))?;
            radius(
                m,
                0x306980,
                [(0x58, 0x38), (0x78, 0x30), (0x64, 0x28), (0x6c, 0x20)],
                0x18,
            )?;
            radius(
                m,
                0x3069a6,
                [(0x68, 0x30), (0x74, 0x28), (0x58, 0x34), (0x7c, 0x20)],
                0x1c,
            )?;
            m.call(0x0030_5940, ROOT_Y)
        }
        ROOT_Y => {
            if separates(m, 0x3069dd, |c| &mut c.ecx, |c| &mut c.edx)? {
                return apart(m);
            }
            m.c.eax = m.sp(0xa0);
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0x44);
            m.push(m.c.ecx)?;
            m.c.edx = m.sp(0xb8);
            m.push(m.c.edx)?;
            m.c.eax = m.sp(0x2c);
            m.push(m.c.eax)?;
            m.call(0x0030_5990, PICK_Y)
        }
        PICK_Y => {
            m.c.ecx = m.r32(m.sp(0x30))?;
            m.c.edx = m.r32(m.sp(0x34))?;
            m.c.eax = m.r32(m.sp(0x38))?;
            m.c.esp = m.add(m.c.esp, 0x10);
            m.push(1)?;
            m.w32(m.c.esi.wrapping_add(0xec), m.c.ecx)?;
            m.push(0)?;
            m.c.ecx = m.sp(0x38);
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.esi;
            m.w32(m.c.esi.wrapping_add(0xf8), m.c.edx)?;
            m.w32(m.c.esi.wrapping_add(0x104), m.c.eax)?;
            m.call(0x0030_5b30, PROJ_Z)
        }
        PROJ_Z => {
            m.fld((0x306a65, 0x144), m.sp(0x68))?;
            m.fmul((0x306a69, 0x04e), m.c.esi.wrapping_add(0x38))?;
            m.load(0, m.sp(0x90))?;
            m.fld((0x306a74, 0x144), m.sp(0x50))?;
            m.addps_m(0x306a78, 0, m.sp(0x80))?;
            m.fmul((0x306a80, 0x04e), m.c.esi.wrapping_add(0x24))?;
            m.c.edx = m.sp(0x40);
            m.push(m.c.edx)?;
            m.w32(m.sp(0x20), 0)?;
            m.faddp((0x306a90, 0x6c1))?;
            m.store(m.sp(0x44), 0)?;
            for (slot, extent, pc) in [(0x58, 0x20, 0x306a97), (0x7c, 0x34, 0x306a97 + 9)] {
                m.fld((pc, 0x144), m.sp(slot))?;
                m.fmul((pc + 4, 0x04e), m.c.esi.wrapping_add(extent))?;
                m.faddp((pc + 7, 0x6c1))?;
            }
            m.fstp((0x306aa9, 0x15c), m.sp(0x14))?;
            radius(
                m,
                0x306aad,
                [(0x5c, 0x38), (0x7c, 0x30), (0x64, 0x24), (0x68, 0x20)],
                0x18,
            )?;
            radius(
                m,
                0x306ad3,
                [(0x6c, 0x30), (0x74, 0x24), (0x5c, 0x34), (0x78, 0x20)],
                0x1c,
            )?;
            m.call(0x0030_5940, ROOT_Z)
        }
        ROOT_Z => {
            m.load(0, m.sp(0x14))?;
            m.load(1, m.sp(0x34))?;
            m.c.eax = m.sp(0x10);
            m.push(m.c.eax)?;
            m.subps(0x306b0d, 1, 0)?;
            m.load(0, m.sp(0x48))?;
            m.c.ecx = m.sp(0x38);
            m.push(m.c.edi)?;
            m.mulps(0x306b1a, 0, 1)?;
            m.push(m.c.ecx)?;
            m.store(m.sp(0x40), 0)?;
            m.call(0x0030_5900, ABOVE)
        }
        ABOVE => {
            m.c.eax = m.r32(m.sp(0x1c))?;
            m.c.esp = m.add(m.c.esp, 0x10);
            m.test(m.c.eax);
            if !m.zf() {
                return apart(m);
            }
            m.c.edx = m.sp(0xa0);
            m.push(m.c.edx)?;
            m.c.eax = m.sp(0x44);
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0xb8);
            m.push(m.c.ecx)?;
            m.c.edx = m.sp(0x3c);
            m.push(m.c.edx)?;
            m.call(0x0030_5990, PICK_Z)
        }
        _ => {
            m.c.eax = m.r32(m.sp(0x40))?;
            m.c.ecx = m.r32(m.sp(0x44))?;
            m.c.edx = m.r32(m.sp(0x48))?;
            m.c.esp = m.add(m.c.esp, 0x10);
            m.w32(m.c.esi.wrapping_add(0xf0), m.c.eax)?;
            m.c.eax = m.arg(8)?;
            m.w32(m.c.esi.wrapping_add(0xfc), m.c.ecx)?;
            m.w32(m.c.esi.wrapping_add(0x108), m.c.edx)?;
            m.c.edi = m.pop()?;
            m.w8(m.c.eax, 1)?;
            m.c.esi = m.pop()?;
            m.leave(4)
        }
    }
}
