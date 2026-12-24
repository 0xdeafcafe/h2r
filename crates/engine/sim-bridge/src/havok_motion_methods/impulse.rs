//! Velocities, impulses, accumulated forces and the damping that turns them
//! into velocity.

use super::cpu::{Fault, M, ONE, ONE_AT, Step, ZERO_AT};

/// `xmm0` = `a × b` over the first three lanes, `a` in `xmm[a]` and `b` in
/// `xmm[b]`, through the two free registers the site uses.
fn cross(m: &mut M, [a, b, c, d]: [usize; 4], pcs: [u32; 3]) -> Fault {
    m.spread(c, a, 0xc9);
    m.spread(d, b, 0xd2);
    m.mulps(pcs[0], d, c)?;
    m.spread(c, a, 0xd2);
    m.spread(a, b, 0xc9);
    m.mulps(pcs[1], a, c)?;
    m.subps(pcs[2], a, d)
}

/// The argument vector into the field at `ecx + to`.
fn assign(m: &mut M, at: u32, to: u32) -> Step {
    m.c.eax = m.r32(m.sp(4))?;
    m.at(at);
    m.load(0, m.c.eax)?;
    m.at(at + 3);
    m.store(m.c.ecx.wrapping_add(to), 0)?;
    m.ret(4)
}

pub(super) fn set_linear_velocity(m: &mut M, _: u32) -> Step {
    assign(m, 0x31_9894, 0x40)
}

pub(super) fn set_angular_velocity(m: &mut M, _: u32) -> Step {
    assign(m, 0x31_98a4, 0x50)
}

/// `v + w × (point - centre)`.
pub(super) fn point_velocity(m: &mut M, _: u32) -> Step {
    m.enter()?;
    m.at(0x31_98b3);
    m.load(1, m.c.ecx.wrapping_add(0x70))?;
    m.c.eax = m.arg(8)?;
    m.at(0x31_98ba);
    m.load(0, m.c.eax)?;
    m.c.eax = m.arg(0xc)?;
    m.subps(0x31_98c0, 0, 1)?;
    m.load(1, m.c.ecx.wrapping_add(0x50))?;
    cross(m, [0, 1, 2, 3], [0x31_98d5, 0x31_98e6, 0x31_98e9])?;
    m.at(0x31_98ec);
    m.store(m.c.eax, 0)?;
    m.load(1, m.c.ecx.wrapping_add(0x40))?;
    m.addps(0x31_98f3, 0, 1)?;
    m.align();
    m.store(m.c.eax, 0)?;
    m.leave(8)
}

/// `[ecx+to] += argument * [ecx+scale]`.
fn scaled_add(m: &mut M, scale: u32, to: u32, pcs: [u32; 4]) -> Step {
    m.frame(0x10)?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(scale))?;
    m.c.edx = m.arg(8)?;
    m.at(pcs[0]);
    m.load(1, m.c.edx)?;
    m.w32(m.sp(0xc), m.c.eax)?;
    m.load_ss(0, m.sp(0xc))?;
    m.spread(2, 0, 0);
    m.at(pcs[1]);
    m.load(0, m.c.ecx.wrapping_add(to))?;
    m.mulps(pcs[2], 2, 1)?;
    m.addps(pcs[3], 0, 2)?;
    m.store(m.c.ecx.wrapping_add(to), 0)?;
    m.leave(4)
}

pub(super) fn linear_impulse(m: &mut M, _: u32) -> Step {
    scaled_add(m, 0x2c, 0x40, [0x31_991f, 0x31_9933, 0x31_9937, 0x31_993a])
}

pub(super) fn sphere_angular_impulse(m: &mut M, _: u32) -> Step {
    scaled_add(m, 0x10, 0x50, [0x31_9bbf, 0x31_9bd3, 0x31_9bd7, 0x31_9bda])
}

pub(super) fn sphere_point_impulse(m: &mut M, _: u32) -> Step {
    m.frame(0x10)?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0x2c))?;
    m.c.edx = m.arg(0xc)?;
    m.w32(m.sp(0xc), m.c.eax)?;
    m.load_ss(0, m.sp(0xc))?;
    m.c.eax = m.arg(8)?;
    m.at(0x31_9b3c);
    m.load(1, m.c.eax)?;
    m.spread(2, 0, 0);
    m.at(0x31_9b46);
    m.load(0, m.c.ecx.wrapping_add(0x40))?;
    m.mulps(0x31_9b4a, 2, 1)?;
    m.addps(0x31_9b4d, 0, 2)?;
    m.store(m.c.ecx.wrapping_add(0x40), 0)?;
    m.load(1, m.c.ecx.wrapping_add(0x70))?;
    m.at(0x31_9b58);
    m.load(0, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(0x10))?;
    m.subps(0x31_9b5e, 0, 1)?;
    m.load(1, m.c.eax)?;
    m.spread(3, 1, 0xc9);
    m.spread(4, 0, 0xd2);
    m.mulps(0x31_9b72, 4, 3)?;
    m.spread(3, 1, 0xd2);
    m.spread(1, 0, 0xc9);
    m.w32(m.sp(0xc), m.c.edx)?;
    m.load_ss(2, m.sp(0xc))?;
    m.mulps(0x31_9b8d, 1, 3)?;
    m.subps(0x31_9b90, 1, 4)?;
    m.spread(0, 2, 0);
    m.mulps(0x31_9b9a, 0, 1)?;
    m.load(1, m.c.ecx.wrapping_add(0x50))?;
    m.addps(0x31_9ba1, 1, 0)?;
    m.store(m.c.ecx.wrapping_add(0x50), 1)?;
    m.leave(8)
}

pub(super) fn add_force(m: &mut M, _: u32) -> Step {
    m.enter()?;
    m.c.eax = m.arg(8)?;
    m.at(0x31_9bf6);
    m.load(0, m.c.eax)?;
    m.at(0x31_9bf9);
    m.load(1, m.c.ecx.wrapping_add(0xc0))?;
    m.addps(0x31_9c00, 1, 0)?;
    m.align();
    m.store(m.c.ecx.wrapping_add(0xc0), 1)?;
    m.leave(4)
}

pub(super) fn box_add_force(m: &mut M, _: u32) -> Step {
    m.enter()?;
    m.c.eax = m.arg(8)?;
    m.at(0x31_aca6);
    m.load(0, m.c.eax)?;
    m.at(0x31_aca9);
    m.load(1, m.c.ecx.wrapping_add(0xf0))?;
    m.addps(0x31_acb0, 1, 0)?;
    m.align();
    m.store(m.c.ecx.wrapping_add(0xf0), 1)?;
    m.leave(4)
}

/// A force at a point: the force and its moment about the centre.
fn force_at(m: &mut M, base: u32, force: u32, torque: u32) -> Step {
    let w = torque + 0xc;
    m.enter()?;
    m.c.eax = m.arg(8)?;
    m.at(base + 6);
    m.load(0, m.c.eax)?;
    m.at(base + 9);
    m.load(1, m.c.ecx.wrapping_add(force))?;
    m.c.edx = m.arg(0xc)?;
    m.addps(base + 0x13, 1, 0)?;
    m.store(m.c.ecx.wrapping_add(force), 1)?;
    m.load(1, m.c.ecx.wrapping_add(0x70))?;
    m.at(base + 0x21);
    m.load(0, m.c.edx)?;
    m.subps(base + 0x24, 0, 1)?;
    m.load(1, m.c.eax)?;
    m.spread(2, 1, 0xc9);
    m.spread(3, 0, 0xd2);
    m.mulps(base + 0x38, 3, 2)?;
    m.spread(2, 1, 0xd2);
    m.spread(1, 0, 0xc9);
    m.load(0, m.c.ecx.wrapping_add(torque))?;
    m.mulps(base + 0x50, 1, 2)?;
    m.subps(base + 0x53, 1, 3)?;
    m.addps(base + 0x56, 0, 1)?;
    m.store(m.c.ecx.wrapping_add(torque), 0)?;
    m.align();
    m.w32(m.c.ecx.wrapping_add(w), ONE)?;
    m.leave(8)
}

pub(super) fn add_force_at(m: &mut M, _: u32) -> Step {
    force_at(m, 0x31_9c20, 0xc0, 0xd0)
}

pub(super) fn box_add_force_at(m: &mut M, _: u32) -> Step {
    force_at(m, 0x31_acd0, 0xf0, 0x100)
}

fn torque(m: &mut M, at: u32, to: u32, add: u32) -> Step {
    m.enter()?;
    m.c.eax = m.arg(8)?;
    m.at(at);
    m.load(0, m.c.eax)?;
    m.at(at + 3);
    m.load(1, m.c.ecx.wrapping_add(to))?;
    m.addps(add, 1, 0)?;
    m.store(m.c.ecx.wrapping_add(to), 1)?;
    m.align();
    m.w32(m.c.ecx.wrapping_add(to + 0xc), ONE)?;
    m.leave(4)
}

pub(super) fn add_torque(m: &mut M, _: u32) -> Step {
    torque(m, 0x31_9ca6, 0xd0, 0x31_9cb0)
}

pub(super) fn box_add_torque(m: &mut M, _: u32) -> Step {
    torque(m, 0x31_ad56, 0x100, 0x31_ad60)
}

/// The damping factor `max(0, 1 - dt * [ecx+damping])`, `dt` on the x87 stack.
struct Decay {
    damping: u32,
    /// `fmul`, `fsubr`, `fld 0`, `fcomp`, `fstp st(0)`, `fld 0`.
    x87: [u32; 6],
}

fn decay_factor(m: &mut M, of: &Decay) -> Fault {
    let damping = m.c.ecx.wrapping_add(of.damping);
    m.fmul((of.x87[0], 0x049), damping)?;
    m.fsubr((of.x87[1], 0x02d), ONE_AT)?;
    m.fld((of.x87[2], 0x105), ZERO_AT)?;
    m.fcomp_st1((of.x87[3], 0x0d9))?;
    m.status(0x41);
    if m.zf() {
        m.fdrop((of.x87[4], 0x5d8))?;
        m.fld((of.x87[5], 0x105), ZERO_AT)?;
    }
    Ok(())
}

/// Store the factor on top of the stack and spread it into `xmm[to]`
/// through `xmm[through]`.
fn spread_top(m: &mut M, at: u32, to: usize, through: usize) -> Fault {
    m.fstp((at, 0x15c), m.sp(0xc))?;
    m.load_ss(through, m.sp(0xc))?;
    m.spread(to, through, 0);
    Ok(())
}

/// The sphere's force step, up to where the two callers part.
fn sphere_forces(m: &mut M, base: u32) -> Fault {
    let p = |offset: u32| base + offset;
    m.frame(0x10)?;
    m.c.eax = m.arg(8)?;
    let dt = m.c.eax;
    m.fld((p(0xc), 0x100), dt)?;
    let this = m.c.ecx;
    m.at(p(0xe));
    m.load(1, this.wrapping_add(0xc0))?;
    m.c.edx = m.arg(0xc)?;
    m.fdup((p(0x18), 0x1c0))?;
    m.fmul((p(0x1a), 0x049), this.wrapping_add(0x2c))?;
    m.fstp((p(0x1d), 0x15c), m.sp(0xc))?;
    m.load_ss(0, m.sp(0xc))?;
    m.mov(2, 0);
    m.fst((p(0x2a), 0x154), m.sp(0xc))?;
    m.shuf(2, 0, 0);
    m.fdup((p(0x32), 0x1c0))?;
    m.load(0, this.wrapping_add(0x40))?;
    m.mulps(p(0x38), 2, 1)?;
    m.addps(p(0x3b), 0, 2)?;
    m.store(this.wrapping_add(0x40), 0)?;
    m.load_ss(0, m.sp(0xc))?;
    m.at(p(0x48));
    m.load(1, m.c.edx)?;
    m.mov(2, 0);
    m.shuf(2, 0, 0);
    m.load(0, this.wrapping_add(0x40))?;
    m.mulps(p(0x56), 2, 1)?;
    m.addps(p(0x59), 0, 2)?;
    m.store(this.wrapping_add(0x40), 0)?;
    decay_factor(
        m,
        &Decay {
            damping: 0x14,
            x87: [p(0x60), p(0x63), p(0x69), p(0x6f), p(0x78), p(0x7a)],
        },
    )?;
    m.load(1, this.wrapping_add(0x40))?;
    m.fstp((p(0x84), 0x15c), m.sp(0xc))?;
    m.load_ss(0, m.sp(0xc))?;
    m.fdup((p(0x8e), 0x1c0))?;
    m.spread(2, 0, 0);
    m.mulps(p(0x97), 2, 1)?;
    m.store(this.wrapping_add(0x40), 2)?;
    m.fmul((p(0x9e), 0x049), this.wrapping_add(0x10))?;
    m.load(2, this.wrapping_add(0xd0))?;
    m.zero(0);
    m.fstp((p(0xab), 0x15c), m.sp(0xc))?;
    m.store(this.wrapping_add(0xc0), 0)?;
    m.load_ss(1, m.sp(0xc))?;
    m.spread(3, 1, 0);
    m.load(1, this.wrapping_add(0x50))?;
    m.mulps(p(0xc7), 3, 2)?;
    m.addps(p(0xca), 1, 3)?;
    m.store(this.wrapping_add(0x50), 1)?;
    m.fmul((p(0xd1), 0x049), this.wrapping_add(0x18))?;
    m.store(this.wrapping_add(0xd0), 0)?;
    m.fsubr((p(0xdb), 0x02d), ONE_AT)?;
    m.fld((p(0xe1), 0x105), ZERO_AT)?;
    m.fcomp_st1((p(0xe7), 0x0d9))?;
    m.status(0x41);
    if m.zf() {
        m.fdrop((p(0xf0), 0x5d8))?;
        m.fld((p(0xf2), 0x105), ZERO_AT)?;
    }
    Ok(())
}

pub(super) fn forces(m: &mut M, _: u32) -> Step {
    sphere_forces(m, 0x31_9cd0)?;
    let this = m.c.ecx;
    m.load(1, this.wrapping_add(0x50))?;
    m.fstp((0x31_9dcc, 0x15c), m.sp(0xc))?;
    m.load_ss(0, m.sp(0xc))?;
    m.spread(2, 0, 0);
    m.mulps(0x31_9ddd, 2, 1)?;
    m.store(this.wrapping_add(0x50), 2)?;
    m.leave(8)
}

pub(super) fn forces_to_solver(m: &mut M, _: u32) -> Step {
    sphere_forces(m, 0x31_9df0)?;
    let this = m.c.ecx;
    m.load(2, this.wrapping_add(0x50))?;
    m.fstp((0x31_9eec, 0x15c), m.sp(0xc))?;
    m.c.eax = m.arg(0x10)?;
    m.load_ss(1, m.sp(0xc))?;
    m.spread(3, 1, 0);
    m.mulps(0x31_9f00, 3, 2)?;
    m.store(this.wrapping_add(0x50), 3)?;
    let out = m.c.eax;
    m.w8(out, 2)?;
    m.c.edx = m.r32(this.wrapping_add(0x10))?;
    m.w32(m.sp(0xc), m.c.edx)?;
    m.load_ss(1, m.sp(0xc))?;
    m.shuf(1, 1, 0);
    m.at(0x31_9f1b);
    m.store(out.wrapping_add(0x30), 1)?;
    m.c.edx = m.r32(this.wrapping_add(0x2c))?;
    m.w32(out.wrapping_add(0x3c), m.c.edx)?;
    for (from, to) in [(0x70, 0x40), (0x50, 0x20), (0x40, 0x10)] {
        m.load(1, this.wrapping_add(from))?;
        m.store(out.wrapping_add(to), 1)?;
    }
    for offset in [0x50, 0x60, 0x70] {
        m.store(out.wrapping_add(offset), 0)?;
    }
    m.c.ecx = ONE;
    for offset in [0x50, 0x64, 0x78] {
        m.w32(out.wrapping_add(offset), m.c.ecx)?;
    }
    m.w8(out.wrapping_add(0xc), 1)?;
    m.c.eax = m.add(m.c.eax, 0x80);
    m.leave(0xc)
}

pub(super) fn box_forces(m: &mut M, pc: u32) -> Step {
    if pc != 0x31_b2ac {
        m.frame(0x30)?;
        m.c.edx = m.arg(8)?;
        m.fld((0x31_b1cc, 0x102), m.c.edx)?;
        let this = m.c.ecx;
        m.at(0x31_b1ce);
        m.load(1, this.wrapping_add(0xf0))?;
        m.c.eax = m.arg(0xc)?;
        m.fdup((0x31_b1d8, 0x1c0))?;
        m.fmul((0x31_b1da, 0x049), this.wrapping_add(0x2c))?;
        m.fstp((0x31_b1dd, 0x15c), m.sp(0xc))?;
        m.load_ss(0, m.sp(0xc))?;
        m.mov(2, 0);
        m.fst((0x31_b1ea, 0x154), m.sp(0xc))?;
        m.shuf(2, 0, 0);
        m.fdup((0x31_b1f2, 0x1c0))?;
        m.load(0, this.wrapping_add(0x40))?;
        m.mulps(0x31_b1f8, 2, 1)?;
        m.addps(0x31_b1fb, 0, 2)?;
        m.store(this.wrapping_add(0x40), 0)?;
        m.load_ss(0, m.sp(0xc))?;
        m.at(0x31_b208);
        m.load(1, m.c.eax)?;
        m.mov(2, 0);
        m.shuf(2, 0, 0);
        m.load(0, this.wrapping_add(0x40))?;
        m.mulps(0x31_b216, 2, 1)?;
        m.addps(0x31_b219, 0, 2)?;
        m.store(this.wrapping_add(0x40), 0)?;
        decay_factor(
            m,
            &Decay {
                damping: 0x14,
                x87: [
                    0x31_b220, 0x31_b223, 0x31_b229, 0x31_b22f, 0x31_b238, 0x31_b23a,
                ],
            },
        )?;
        m.load(1, this.wrapping_add(0x40))?;
        m.fstp((0x31_b244, 0x15c), m.sp(0xc))?;
        m.load_ss(0, m.sp(0xc))?;
        m.fld((0x31_b24e, 0x105), ZERO_AT)?;
        m.spread(2, 0, 0);
        m.mulps(0x31_b25b, 2, 1)?;
        m.store(this.wrapping_add(0x40), 2)?;
        m.fld((0x31_b262, 0x181), this.wrapping_add(0x10c))?;
        m.fucompp((0x31_b268, 0x2e9))?;
        m.zero(0);
        m.store(m.sp(0x20), 0)?;
        m.store(this.wrapping_add(0xf0), 0)?;
        m.status(0x44);
        if m.pf() {
            m.c.edx = m.r32(m.c.edx)?;
            m.load(1, this.wrapping_add(0x100))?;
            m.w32(m.sp(0xc), m.c.edx)?;
            m.load_ss(0, m.sp(0xc))?;
            m.mov(2, 0);
            m.c.eax = m.sp(0x10);
            m.shuf(2, 0, 0);
            m.mulps(0x31_b29e, 2, 1)?;
            m.push(m.c.eax)?;
            m.store(m.sp(0x14), 2)?;
            return m.call(0x31_af90, 0x31_b2ac);
        }
    } else {
        m.load(0, m.sp(0x20))?;
        m.store(m.c.ecx.wrapping_add(0x100), 0)?;
    }
    m.fmul((0x31_b2b8, 0x049), m.c.ecx.wrapping_add(0x18))?;
    m.fsubr((0x31_b2bb, 0x02d), ONE_AT)?;
    m.fld((0x31_b2c1, 0x105), ZERO_AT)?;
    m.fcomp_st1((0x31_b2c7, 0x0d9))?;
    m.status(0x41);
    if m.zf() {
        m.fdrop((0x31_b2d0, 0x5d8))?;
        m.fld((0x31_b2d2, 0x105), ZERO_AT)?;
    }
    let angular = m.c.ecx.wrapping_add(0x50);
    m.load(1, angular)?;
    spread_top(m, 0x31_b2dc, 2, 0)?;
    m.mulps(0x31_b2ed, 2, 1)?;
    m.store(angular, 2)?;
    m.leave(8)
}

pub(super) fn box_forces_to_solver(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_b44f => return solver_record(m),
        0x31_b3f3 => {
            m.load(0, m.sp(0x20))?;
            m.store(m.c.esi.wrapping_add(0x100), 0)?;
        }
        _ => {
            m.frame(0x24)?;
            m.c.eax = m.arg(0xc)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.arg(8)?;
            let this = m.c.esi;
            m.fld((0x31_b313, 0x101), m.c.ecx)?;
            m.at(0x31_b315);
            m.load(1, this.wrapping_add(0xf0))?;
            m.fdup((0x31_b31c, 0x1c0))?;
            m.push(m.c.edi)?;
            m.fmul((0x31_b31f, 0x04e), this.wrapping_add(0x2c))?;
            m.fstp((0x31_b322, 0x15c), m.sp(0xc))?;
            m.load_ss(0, m.sp(0xc))?;
            m.mov(2, 0);
            m.fst((0x31_b32f, 0x154), m.sp(0xc))?;
            m.shuf(2, 0, 0);
            m.fdup((0x31_b337, 0x1c0))?;
            m.load(0, this.wrapping_add(0x40))?;
            m.mulps(0x31_b33d, 2, 1)?;
            m.addps(0x31_b340, 0, 2)?;
            m.store(this.wrapping_add(0x40), 0)?;
            m.load_ss(0, m.sp(0xc))?;
            m.at(0x31_b34d);
            m.load(1, m.c.eax)?;
            m.mov(2, 0);
            m.shuf(2, 0, 0);
            m.load(0, this.wrapping_add(0x40))?;
            m.mulps(0x31_b35b, 2, 1)?;
            m.addps(0x31_b35e, 0, 2)?;
            m.store(this.wrapping_add(0x40), 0)?;
            m.fmul((0x31_b365, 0x04e), this.wrapping_add(0x14))?;
            m.fsubr((0x31_b368, 0x02d), ONE_AT)?;
            m.fld((0x31_b36e, 0x105), ZERO_AT)?;
            m.fcomp_st1((0x31_b374, 0x0d9))?;
            m.status(0x41);
            if m.zf() {
                m.fdrop((0x31_b37d, 0x5d8))?;
                m.fld((0x31_b37f, 0x105), ZERO_AT)?;
            }
            m.load(1, this.wrapping_add(0x40))?;
            m.fstp((0x31_b389, 0x15c), m.sp(0xc))?;
            m.load_ss(0, m.sp(0xc))?;
            m.fld((0x31_b393, 0x105), ZERO_AT)?;
            m.spread(2, 0, 0);
            m.mulps(0x31_b3a0, 2, 1)?;
            m.store(this.wrapping_add(0x40), 2)?;
            m.fld((0x31_b3a7, 0x186), this.wrapping_add(0x10c))?;
            m.fucompp((0x31_b3ad, 0x2e9))?;
            m.zero(0);
            m.store(m.sp(0x20), 0)?;
            m.store(this.wrapping_add(0xf0), 0)?;
            m.status(0x44);
            if m.pf() {
                m.c.ecx = m.r32(m.c.ecx)?;
                m.load(1, this.wrapping_add(0x100))?;
                m.w32(m.sp(0xc), m.c.ecx)?;
                m.load_ss(0, m.sp(0xc))?;
                m.mov(2, 0);
                m.shuf(2, 0, 0);
                m.c.edx = m.sp(0x10);
                m.mulps(0x31_b3e3, 2, 1)?;
                m.push(m.c.edx)?;
                m.c.ecx = m.c.esi;
                m.store(m.sp(0x14), 2)?;
                return m.call(0x31_af90, 0x31_b3f3);
            }
        }
    }
    m.fmul((0x31_b3ff, 0x04e), m.c.esi.wrapping_add(0x18))?;
    m.fsubr((0x31_b402, 0x02d), ONE_AT)?;
    m.fld((0x31_b408, 0x105), ZERO_AT)?;
    m.fcomp_st1((0x31_b40e, 0x0d9))?;
    m.status(0x41);
    if m.zf() {
        m.fdrop((0x31_b417, 0x5d8))?;
        m.fld((0x31_b419, 0x105), ZERO_AT)?;
    }
    m.c.edi = m.arg(0x10)?;
    m.fstp((0x31_b422, 0x15c), m.sp(0xc))?;
    m.load_ss(0, m.sp(0xc))?;
    m.load(1, m.c.esi.wrapping_add(0x50))?;
    m.mov(2, 0);
    m.c.eax = m.c.esi.wrapping_add(0x80);
    m.shuf(2, 0, 0);
    m.c.ebx = m.c.edi.wrapping_add(0x50);
    m.mulps(0x31_b440, 2, 1)?;
    m.push(m.c.eax)?;
    m.c.ecx = m.c.ebx;
    m.store(m.c.esi.wrapping_add(0x50), 2)?;
    m.call(0x2d_a7a0, 0x31_b44f)
}

/// Fill the solver's record once the world inertia is in place at `+0x50`.
fn solver_record(m: &mut M) -> Step {
    let (this, out, inertia) = (m.c.esi, m.c.edi, m.c.ebx);
    m.w8(out, 2)?;
    m.at(0x31_b459);
    for (from, to) in [(0xe0, 0x30), (0x40, 0x10), (0x70, 0x40)] {
        m.load(0, this.wrapping_add(from))?;
        m.store(out.wrapping_add(to), 0)?;
    }
    m.load(0, this.wrapping_add(0x50))?;
    rotate(
        m,
        inertia,
        [0x31_b480, 0x31_b48a, 0x31_b497, 0x31_b49a, 0x31_b49d],
    )?;
    m.store(out.wrapping_add(0x20), 0)?;
    m.w8(out.wrapping_add(0xc), 0)?;
    m.c.eax = out.wrapping_add(0x80);
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0xc)
}

/// `xmm0` = the 3x3 at `base` times the vector in `xmm0`.
pub(super) fn rotate(m: &mut M, base: u32, pcs: [u32; 5]) -> Fault {
    m.load(2, base.wrapping_add(0x20))?;
    m.load(3, base.wrapping_add(0x10))?;
    m.spread(1, 0, 0xaa);
    m.mulps(pcs[0], 2, 1)?;
    m.spread(1, 0, 0x55);
    m.mulps(pcs[1], 3, 1)?;
    m.spread(1, 0, 0);
    m.load(0, base)?;
    m.mulps(pcs[2], 0, 1)?;
    m.addps(pcs[3], 0, 3)?;
    m.addps(pcs[4], 0, 2)
}

/// The inertia tensor held at `+0x80..+0xb0`, applied to an impulse at
/// `point`.
pub(super) fn box_point_impulse(m: &mut M, _: u32) -> Step {
    m.frame(0x10)?;
    let this = m.c.ecx;
    m.c.eax = m.r32(this.wrapping_add(0x2c))?;
    m.c.edx = m.arg(0xc)?;
    m.w32(m.sp(0xc), m.c.eax)?;
    m.load_ss(0, m.sp(0xc))?;
    m.c.eax = m.arg(8)?;
    m.at(0x31_ae8c);
    m.load(1, m.c.eax)?;
    m.spread(2, 0, 0);
    m.at(0x31_ae96);
    m.load(0, this.wrapping_add(0x40))?;
    m.mulps(0x31_ae9a, 2, 1)?;
    m.addps(0x31_ae9d, 0, 2)?;
    m.store(this.wrapping_add(0x40), 0)?;
    m.load(1, this.wrapping_add(0x70))?;
    m.at(0x31_aea8);
    m.load(0, m.c.edx)?;
    m.subps(0x31_aeab, 0, 1)?;
    m.load(1, m.c.eax)?;
    m.load(5, this.wrapping_add(0x90))?;
    m.spread(2, 1, 0xc9);
    m.spread(3, 0, 0xd2);
    m.mulps(0x31_aec6, 3, 2)?;
    m.spread(2, 1, 0xd2);
    m.spread(1, 0, 0xc9);
    m.mov(0, 1);
    m.mulps(0x31_aeda, 0, 2)?;
    m.load(2, this.wrapping_add(0x80))?;
    m.subps(0x31_aee4, 0, 3)?;
    m.load(3, this.wrapping_add(0xa0))?;
    m.spread(4, 3, 0x44);
    m.mov(7, 3);
    m.spread(1, 2, 0x44);
    m.shuf(1, 5, 0x44);
    m.shuf(7, 3, 0xee);
    m.shuf(2, 5, 0xee);
    m.mov(5, 1);
    m.spread(3, 0, 0x55);
    m.shuf(1, 4, 0x88);
    m.spread(6, 0, 0xaa);
    m.shuf(5, 4, 0xdd);
    m.mulps(0x31_af20, 5, 3)?;
    m.spread(3, 0, 0);
    m.load(0, this.wrapping_add(0xe0))?;
    m.mulps(0x31_af31, 1, 3)?;
    m.load(3, this.wrapping_add(0x90))?;
    m.addps(0x31_af3b, 1, 5)?;
    m.shuf(2, 7, 0x88);
    m.mulps(0x31_af42, 2, 6)?;
    m.addps(0x31_af45, 1, 2)?;
    m.load(2, this.wrapping_add(0xa0))?;
    m.mulps(0x31_af4f, 0, 1)?;
    world_angular(
        m,
        this,
        [
            0x31_af59, 0x31_af63, 0x31_af74, 0x31_af7b, 0x31_af7e, 0x31_af81,
        ],
    )?;
    m.leave(8)
}

/// Rotate the body-space change in `xmm0` to the world and add it to the
/// angular velocity; `xmm2` and `xmm3` hold two columns already.
fn world_angular(m: &mut M, this: u32, pcs: [u32; 6]) -> Fault {
    m.spread(1, 0, 0xaa);
    m.mulps(pcs[0], 2, 1)?;
    m.spread(1, 0, 0x55);
    m.mulps(pcs[1], 3, 1)?;
    m.spread(1, 0, 0);
    m.load(0, this.wrapping_add(0x80))?;
    m.mulps(pcs[2], 0, 1)?;
    m.load(1, this.wrapping_add(0x50))?;
    m.addps(pcs[3], 0, 3)?;
    m.addps(pcs[4], 0, 2)?;
    m.addps(pcs[5], 1, 0)?;
    m.store(this.wrapping_add(0x50), 1)
}

pub(super) fn box_angular_impulse(m: &mut M, _: u32) -> Step {
    m.enter()?;
    m.align();
    let this = m.c.ecx;
    m.at(0x31_af96);
    m.load(3, this.wrapping_add(0xa0))?;
    m.load(2, this.wrapping_add(0x80))?;
    m.load(5, this.wrapping_add(0x90))?;
    m.c.eax = m.arg(8)?;
    m.at(0x31_afae);
    m.load(1, m.c.eax)?;
    m.spread(4, 3, 0x44);
    m.mov(7, 3);
    m.spread(0, 2, 0x44);
    m.shuf(0, 5, 0x44);
    m.shuf(7, 3, 0xee);
    m.spread(3, 1, 0x55);
    m.shuf(2, 5, 0xee);
    m.mov(5, 0);
    m.spread(6, 1, 0xaa);
    m.shuf(0, 4, 0x88);
    m.shuf(5, 4, 0xdd);
    m.mulps(0x31_afe3, 5, 3)?;
    m.spread(3, 1, 0);
    m.mulps(0x31_afed, 0, 3)?;
    m.load(3, this.wrapping_add(0x90))?;
    m.addps(0x31_aff7, 0, 5)?;
    m.shuf(2, 7, 0x88);
    m.mulps(0x31_affe, 2, 6)?;
    m.addps(0x31_b001, 0, 2)?;
    m.load(2, this.wrapping_add(0xa0))?;
    m.mov(1, 0);
    m.load(0, this.wrapping_add(0xe0))?;
    m.mulps(0x31_b015, 0, 1)?;
    world_angular(
        m,
        this,
        [
            0x31_b01f, 0x31_b029, 0x31_b03a, 0x31_b041, 0x31_b044, 0x31_b047,
        ],
    )?;
    m.leave(4)
}
