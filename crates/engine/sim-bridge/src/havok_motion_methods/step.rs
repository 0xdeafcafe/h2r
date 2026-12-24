//! The integration step: move by the velocity, turn the orientation by half
//! the angular velocity, renormalise, rebuild the transform and keep the
//! centre's offset.

use super::cpu::{Fault, HALF, M, MAGNITUDE, ONE, Step};

const PRODUCT: u32 = 0x31_9300;
const NORMALIZE: u32 = 0x1d_8d60;
const TO_MATRIX: u32 = 0x37_2500;
const ROTATE: u32 = 0x2d_b7a0;

#[derive(Clone, Copy)]
enum Reg {
    Eax,
    Ecx,
    Edx,
    Ebx,
    Edi,
}

fn set(m: &mut M, register: Reg, value: u32) {
    *match register {
        Reg::Eax => &mut m.c.eax,
        Reg::Ecx => &mut m.c.ecx,
        Reg::Edx => &mut m.c.edx,
        Reg::Ebx => &mut m.c.ebx,
        Reg::Edi => &mut m.c.edi,
    } = value;
}

/// The three lanes of `xmm0` summed into `xmm0`, through `xmm1` and `xmm2`.
/// `reload` is the vector the substepping bodies fetch again midway.
fn sum3(m: &mut M, [first, second]: [u32; 2], reload: Option<u32>) -> Fault {
    m.spread(1, 0, 0x55);
    m.mov(2, 0);
    m.addss(first, 1, 0)?;
    m.shuf(2, 0, 0xaa);
    m.mov(0, 2);
    if let Some(at) = reload {
        m.load(2, at)?;
    }
    m.addss(second, 0, 1)
}

/// From the angular velocity to the call of the quaternion product.
struct Spin {
    /// `fld`, `fmul dt`, `mulps`, `addss`, `addss`, `sqrtss`, `fmul`,
    /// `fstp` and the half-velocity's `mulps`.
    at: [u32; 9],
    /// `dt` is read through `ebx` (else `eax`).
    ebx_dt: bool,
    /// The registers left pointing at the angle and the half-velocity, and
    /// the one holding the quaternion.
    angle: Reg,
    half: Reg,
    quaternion: Reg,
    /// The body saved `edi` before this block.
    saved: bool,
    resume: u32,
}

fn spin(m: &mut M, of: &Spin) -> Step {
    let this = m.c.esi;
    let [
        fld,
        fmul,
        square,
        add_a,
        add_b,
        root_at,
        by_angle,
        store,
        halve,
    ] = of.at;
    m.fld((fld, 0x146), this.wrapping_add(0xc))?;
    m.load(0, this.wrapping_add(0x50))?;
    let (dt, fop) = if of.ebx_dt {
        (m.c.ebx, 0x00b)
    } else {
        (m.c.eax, 0x008)
    };
    m.fmul((fmul, fop), dt)?;
    m.mulps(square, 0, 0)?;
    sum3(m, [add_a, add_b], None)?;
    let shift = if of.saved { 4 } else { 0 };
    let root = m.sp(0xc + shift);
    m.store(root, 0)?;
    m.sqrtss(root_at, 0, 0)?;
    m.store_ss(root, 0)?;
    m.load(0, root)?;
    let angle = m.sp(8 + shift);
    set(m, of.angle, angle);
    m.store_ss(angle, 0)?;
    m.fmul((by_angle, 0x04c), angle)?;
    if !of.saved {
        m.push(m.c.edi)?;
    }
    m.w32(m.sp(0xc), HALF)?;
    m.load_ss(0, m.sp(0xc))?;
    m.fstp((store, 0x15e), this.wrapping_add(0x6c))?;
    m.load(2, this.wrapping_add(0x50))?;
    m.load(1, MAGNITUDE)?;
    m.spread(3, 0, 0);
    let quaternion = this.wrapping_add(0x30);
    set(m, of.quaternion, quaternion);
    m.push(quaternion)?;
    let half = m.sp(0x14);
    set(m, of.half, half);
    m.mulps(halve, 3, 2)?;
    m.andps(3, 1);
    m.push(half)?;
    m.c.ecx = m.sp(0x28);
    m.store(m.sp(0x18), 3)?;
    m.call(PRODUCT, of.resume)
}

/// Add the product to the quaternion and normalise it.
fn blend(m: &mut M, register: Reg, value: u32, quaternion: u32, at: [u32; 2], resume: u32) -> Step {
    m.load(1, m.sp(0x20))?;
    set(m, register, value);
    m.w32(m.sp(0xc), value)?;
    m.load_ss(0, m.sp(0xc))?;
    m.spread(2, 0, 0);
    m.load(0, quaternion)?;
    m.mulps(at[0], 2, 1)?;
    m.addps(at[1], 0, 2)?;
    m.c.ecx = quaternion;
    m.store(quaternion, 0)?;
    m.call(NORMALIZE, resume)
}

/// Keep the previous velocities and position, then move by `dt`, read
/// through `ebx` or `eax`. `xmm0` and `xmm1` hold the velocities.
fn advance(m: &mut M, ebx_dt: bool, prior: u32, slot: u32, at: [u32; 2]) -> Fault {
    let this = m.c.esi;
    m.store(this.wrapping_add(prior), 0)?;
    m.store(this.wrapping_add(prior + 0x10), 1)?;
    m.load(1, this.wrapping_add(0x70))?;
    m.store(this.wrapping_add(0x60), 1)?;
    let value = if ebx_dt {
        m.c.eax = m.r32(m.c.ebx)?;
        m.c.eax
    } else {
        m.c.ecx = m.r32(m.c.eax)?;
        m.c.ecx
    };
    m.w32(m.sp(slot), value)?;
    m.load_ss(1, m.sp(slot))?;
    m.spread(2, 1, 0);
    m.mulps(at[0], 2, 0)?;
    m.load(0, this.wrapping_add(0x70))?;
    m.addps(at[1], 0, 2)?;
    m.store(this.wrapping_add(0x70), 0)
}

/// Clear the sign of every lane of both velocities, as retail does.
fn magnitudes(m: &mut M) -> Fault {
    for offset in [0x40, 0x50] {
        let at = m.c.esi.wrapping_add(offset);
        m.load(0, MAGNITUDE)?;
        m.load(1, at)?;
        m.andps(1, 0);
        m.store(at, 1)?;
    }
    Ok(())
}

/// Keep how far the centre moved from the vector at `from`.
fn offset(m: &mut M, from: u32, at: u32) -> Fault {
    let this = m.c.esi;
    m.load(1, this.wrapping_add(0x70))?;
    m.load(0, from)?;
    m.subps(at, 1, 0)?;
    m.store(this.wrapping_add(0xb0), 1)
}

/// The same offset with the rotation at `base` applied here.
fn offset_inline(m: &mut M, base: u32, at: [u32; 6]) -> Fault {
    let this = m.c.esi;
    let [a, b, c, d, e, subtract] = at;
    m.load(0, this.wrapping_add(0x20))?;
    super::impulse::rotate(m, base, [a, b, c, d, e])?;
    m.load(1, this.wrapping_add(0x70))?;
    m.subps(subtract, 1, 0)?;
    m.store(this.wrapping_add(0xb0), 1)
}

fn done(m: &mut M) -> Fault {
    m.w32(m.c.esi.wrapping_add(0x7c), ONE)
}

/// Call the callee that rotates the centre of mass, its address left in
/// `through`.
fn rotate_call(m: &mut M, through: Reg, out: u32, resume: u32) -> Step {
    let centre = m.c.esi.wrapping_add(0x20);
    set(m, through, centre);
    m.push(centre)?;
    m.push(m.c.edi)?;
    m.c.ecx = m.sp(out);
    m.call(ROTATE, resume)
}

/// `push edi; lea ecx,[esi+0x80]; call`.
fn matrix_call(m: &mut M, resume: u32) -> Step {
    m.push(m.c.edi)?;
    m.c.ecx = m.c.esi.wrapping_add(0x80);
    m.call(TO_MATRIX, resume)
}

/// The plain step, with and without the solver record return.
fn plain_body(m: &mut M, pc: u32, base: u32, solver: bool) -> Step {
    // `base` is the entry; every instruction sits where the longer body has
    // it, moved by the distance between the two.
    let p = |at: u32| at - 0x31_9490 + base;
    if pc == p(0x31_9553) {
        let value = m.r32(m.c.ebx)?;
        let quaternion = m.c.edi;
        return blend(
            m,
            Reg::Eax,
            value,
            quaternion,
            [p(0x31_956e), p(0x31_9571)],
            p(0x31_957e),
        );
    }
    if pc == p(0x31_957e) {
        return matrix_call(m, p(0x31_958a));
    }
    if pc == p(0x31_958a) {
        return rotate_call(m, Reg::Ecx, 0x28, p(0x31_9598));
    }
    if pc == p(0x31_9598) {
        m.at(p(0x31_9598));
        m.load(1, m.c.esi.wrapping_add(0x70))?;
        m.load(0, m.sp(0x20))?;
        if solver {
            m.c.eax = m.arg(0x10)?;
        }
        m.subps(p(0x31_95a4), 1, 0)?;
        m.store(m.c.esi.wrapping_add(0xb0), 1)?;
        m.c.edi = m.pop()?;
        done(m)?;
        m.c.esi = m.pop()?;
        if solver {
            m.c.eax = m.add(m.c.eax, 0x80);
        }
        m.c.ebx = m.pop()?;
        return m.leave(if solver { 0xc } else { 4 });
    }
    m.frame(0x24)?;
    m.push(m.c.ebx)?;
    m.c.ebx = m.arg(8)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    let this = m.c.esi;
    m.at(p(0x31_94a0));
    m.load(0, this.wrapping_add(0x70))?;
    m.load(1, this.wrapping_add(0x40))?;
    m.store(this.wrapping_add(0x60), 0)?;
    m.c.eax = m.r32(m.c.ebx)?;
    m.w32(m.sp(8), m.c.eax)?;
    m.load_ss(0, m.sp(8))?;
    m.spread(2, 0, 0);
    m.load(0, this.wrapping_add(0x70))?;
    m.mulps(p(0x31_94c3), 2, 1)?;
    m.addps(p(0x31_94c6), 0, 2)?;
    m.store(this.wrapping_add(0x70), 0)?;
    spin(
        m,
        &Spin {
            at: [
                0x31_94cd, 0x31_94d4, 0x31_94d6, 0x31_94e3, 0x31_94ee, 0x31_94f7, 0x31_950e,
                0x31_9521, 0x31_953e,
            ]
            .map(p),
            ebx_dt: true,
            angle: Reg::Ecx,
            half: Reg::Edx,
            quaternion: Reg::Edi,
            saved: false,
            resume: p(0x31_9553),
        },
    )
}

pub(super) fn plain(m: &mut M, pc: u32) -> Step {
    plain_body(m, pc, 0x31_9490, true)
}

pub(super) fn plain_step(m: &mut M, pc: u32) -> Step {
    plain_body(m, pc, 0x31_95d0, false)
}

/// The sphere and stabilised-sphere steps: the plain step with the previous
/// velocities kept and the offset applied inline.
fn saved_body(m: &mut M, pc: u32, base: u32, prior: u32) -> Step {
    let p = |at: u32| at - 0x31_9f70 + base;
    if pc == p(0x31_a045) {
        let value = m.r32(m.c.ebx)?;
        let quaternion = m.c.edi;
        return blend(
            m,
            Reg::Eax,
            value,
            quaternion,
            [p(0x31_a060), p(0x31_a063)],
            p(0x31_a070),
        );
    }
    if pc == p(0x31_a070) {
        m.c.ebx = m.c.esi.wrapping_add(0x80);
        m.push(m.c.edi)?;
        m.c.ecx = m.c.ebx;
        return m.call(TO_MATRIX, p(0x31_a07e));
    }
    if pc == p(0x31_a07e) {
        let rotation = m.c.ebx;
        m.at(p(0x31_a07e));
        offset_inline(
            m,
            rotation,
            [
                0x31_a091, 0x31_a09b, 0x31_a0a8, 0x31_a0af, 0x31_a0b2, 0x31_a0b5,
            ]
            .map(p),
        )?;
        m.c.edi = m.pop()?;
        done(m)?;
        m.c.esi = m.pop()?;
        m.c.ebx = m.pop()?;
        return m.leave(4);
    }
    m.frame(0x24)?;
    m.push(m.c.ebx)?;
    m.c.ebx = m.arg(8)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.at(p(0x31_9f80));
    m.load(1, m.c.esi.wrapping_add(0x50))?;
    m.load(0, m.c.esi.wrapping_add(0x40))?;
    advance(m, true, prior, 8, [p(0x31_9fb1), p(0x31_9fb8)])?;
    spin(
        m,
        &Spin {
            at: [
                0x31_9fbf, 0x31_9fc6, 0x31_9fc8, 0x31_9fd5, 0x31_9fe0, 0x31_9fe9, 0x31_a000,
                0x31_a013, 0x31_a030,
            ]
            .map(p),
            ebx_dt: true,
            angle: Reg::Ecx,
            half: Reg::Edx,
            quaternion: Reg::Edi,
            saved: false,
            resume: p(0x31_a045),
        },
    )
}

pub(super) fn sphere(m: &mut M, pc: u32) -> Step {
    saved_body(m, pc, 0x31_9f70, 0xe0)
}

pub(super) fn stabilized(m: &mut M, pc: u32) -> Step {
    saved_body(m, pc, 0x31_b060, 0xc0)
}

/// `dt` in `xmm0` and the solver's two velocity changes scaled into the
/// motion, the entry of the `*_solved` sphere steps.
fn take_solved(m: &mut M, at: [u32; 2]) -> Fault {
    m.frame(0x24)?;
    m.c.eax = m.arg(0xc)?;
    m.push(m.c.ebx)?;
    m.c.ebx = m.arg(0x10)?;
    m.at(at[0]);
    m.load(1, m.c.ebx.wrapping_add(0x40))?;
    m.w32(m.sp(4), m.c.eax)?;
    m.load_ss(0, m.sp(4))?;
    m.c.eax = m.arg(8)?;
    m.spread(2, 0, 0);
    m.mulps(at[1], 2, 1)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.at(at[0] + 0x1e);
    m.store(m.c.esi.wrapping_add(0x40), 2)?;
    m.load(1, m.c.ebx.wrapping_add(0x50))?;
    m.spread(2, 0, 0);
    Ok(())
}

pub(super) fn sphere_solved(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_a1d9 => {
            m.c.ecx = m.arg(8)?;
            let value = m.r32(m.c.ecx)?;
            let quaternion = m.c.edi;
            blend(
                m,
                Reg::Edx,
                value,
                quaternion,
                [0x31_a1f7, 0x31_a1fa],
                0x31_a207,
            )
        }
        0x31_a207 => {
            m.c.ecx = m.c.esi.wrapping_add(0x80);
            m.push(m.c.edi)?;
            m.call(TO_MATRIX, 0x31_a213)
        }
        0x31_a213 => {
            let this = m.c.esi;
            m.at(0x31_a213);
            offset_inline(
                m,
                this.wrapping_add(0x80),
                [
                    0x31_a22c, 0x31_a236, 0x31_a247, 0x31_a24e, 0x31_a251, 0x31_a254,
                ],
            )?;
            done(m)?;
            for (from, to) in [(0x10, 0x40), (0x20, 0x50)] {
                m.load(0, m.c.ebx.wrapping_add(from))?;
                m.store(this.wrapping_add(to), 0)?;
            }
            magnitudes(m)?;
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.c.eax = m.c.ebx.wrapping_add(0x80);
            m.c.ebx = m.pop()?;
            m.leave(0xc)
        }
        _ => {
            take_solved(m, [0x31_a0e0, 0x31_a0f8])?;
            m.load(0, m.c.esi.wrapping_add(0x40))?;
            m.mulps(0x31_a111, 2, 1)?;
            m.store(m.c.esi.wrapping_add(0x50), 2)?;
            m.load(1, m.c.esi.wrapping_add(0x50))?;
            advance(m, false, 0xe0, 8, [0x31_a145, 0x31_a14c])?;
            spin(
                m,
                &Spin {
                    at: [
                        0x31_a153, 0x31_a15a, 0x31_a15c, 0x31_a169, 0x31_a174, 0x31_a17d,
                        0x31_a194, 0x31_a1a7, 0x31_a1c4,
                    ],
                    ebx_dt: false,
                    angle: Reg::Edx,
                    half: Reg::Eax,
                    quaternion: Reg::Edi,
                    saved: false,
                    resume: 0x31_a1d9,
                },
            )
        }
    }
}

pub(super) fn plain_solved(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_a62d => {
            m.c.ecx = m.arg(8)?;
            let value = m.r32(m.c.ecx)?;
            let quaternion = m.c.edi;
            blend(
                m,
                Reg::Edx,
                value,
                quaternion,
                [0x31_a64b, 0x31_a64e],
                0x31_a65b,
            )
        }
        0x31_a65b => matrix_call(m, 0x31_a667),
        0x31_a667 => rotate_call(m, Reg::Eax, 0x28, 0x31_a675),
        0x31_a675 => {
            m.at(0x31_a675);
            let product = m.sp(0x20);
            offset(m, product, 0x31_a67e)?;
            m.c.edi = m.pop()?;
            done(m)?;
            m.c.esi = m.pop()?;
            m.c.eax = m.c.ebx.wrapping_add(0x80);
            m.c.ebx = m.pop()?;
            m.leave(0xc)
        }
        _ => {
            take_solved(m, [0x31_a510, 0x31_a528])?;
            m.mulps(0x31_a53d, 2, 1)?;
            m.store(m.c.esi.wrapping_add(0x50), 2)?;
            magnitudes(m)?;
            m.load(1, m.c.esi.wrapping_add(0x50))?;
            m.load(0, m.c.esi.wrapping_add(0x40))?;
            advance(m, false, 0xe0, 8, [0x31_a599, 0x31_a5a0])?;
            spin(
                m,
                &Spin {
                    at: [
                        0x31_a5a7, 0x31_a5ae, 0x31_a5b0, 0x31_a5bd, 0x31_a5c8, 0x31_a5d1,
                        0x31_a5e8, 0x31_a5fb, 0x31_a618,
                    ],
                    ebx_dt: false,
                    angle: Reg::Edx,
                    half: Reg::Eax,
                    quaternion: Reg::Edi,
                    saved: false,
                    resume: 0x31_a62d,
                },
            )
        }
    }
}

/// The entry of the box and stabilised-box solved steps up to the rows'
/// loads.
fn take_solved_box(m: &mut M, multiply: u32) -> Fault {
    m.frame(0x24)?;
    m.c.eax = m.arg(0xc)?;
    m.w32(m.c.esp, m.c.eax)?;
    m.load_ss(1, m.c.esp)?;
    m.c.eax = m.arg(0x10)?;
    m.at(multiply - 0xb);
    m.load(0, m.c.eax.wrapping_add(0x40))?;
    m.spread(2, 1, 0);
    m.mulps(multiply, 2, 0)?;
    m.push(m.c.ebx)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.at(multiply + 7);
    m.store(m.c.esi.wrapping_add(0x40), 2)?;
    m.load(0, m.c.eax.wrapping_add(0x50))?;
    m.load(3, m.c.esi.wrapping_add(0xa0))?;
    m.load(4, m.c.esi.wrapping_add(0x90))
}

pub(super) fn stabilized_solved(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_aa2a => {
            m.c.ecx = m.arg(8)?;
            let value = m.r32(m.c.ecx)?;
            let quaternion = m.c.edi;
            blend(
                m,
                Reg::Edx,
                value,
                quaternion,
                [0x31_aa48, 0x31_aa4b],
                0x31_aa58,
            )
        }
        0x31_aa58 => {
            m.push(m.c.edi)?;
            m.c.ecx = m.c.ebx;
            m.call(TO_MATRIX, 0x31_aa60)
        }
        0x31_aa60 => rotate_call(m, Reg::Eax, 0x28, 0x31_aa6e),
        0x31_aa6e => {
            m.at(0x31_aa6e);
            m.load(1, m.c.esi.wrapping_add(0x70))?;
            m.load(0, m.sp(0x20))?;
            m.c.eax = m.arg(0x10)?;
            m.subps(0x31_aa7a, 1, 0)?;
            m.store(m.c.esi.wrapping_add(0xb0), 1)?;
            m.c.edi = m.pop()?;
            done(m)?;
            m.c.esi = m.pop()?;
            m.c.eax = m.add(m.c.eax, 0x80);
            m.c.ebx = m.pop()?;
            m.leave(0xc)
        }
        _ => {
            take_solved_box(m, 0x31_a8e2)?;
            m.spread(2, 0, 0xaa);
            m.mulps(0x31_a906, 3, 2)?;
            m.spread(2, 0, 0x55);
            m.c.eax = m.arg(8)?;
            m.mulps(0x31_a913, 4, 2)?;
            m.spread(2, 0, 0);
            m.load(0, m.c.esi.wrapping_add(0x80))?;
            m.mulps(0x31_a924, 0, 2)?;
            m.c.ebx = m.c.esi.wrapping_add(0x80);
            m.addps(0x31_a92d, 0, 4)?;
            m.addps(0x31_a930, 0, 3)?;
            m.spread(2, 1, 0);
            m.mulps(0x31_a93a, 2, 0)?;
            m.store(m.c.esi.wrapping_add(0x50), 2)?;
            magnitudes(m)?;
            m.load(1, m.c.esi.wrapping_add(0x50))?;
            m.load(0, m.c.esi.wrapping_add(0x40))?;
            advance(m, false, 0xc0, 8, [0x31_a996, 0x31_a99d])?;
            spin(
                m,
                &Spin {
                    at: [
                        0x31_a9a4, 0x31_a9ab, 0x31_a9ad, 0x31_a9ba, 0x31_a9c5, 0x31_a9ce,
                        0x31_a9e5, 0x31_a9f7, 0x31_aa15,
                    ],
                    ebx_dt: false,
                    angle: Reg::Edx,
                    half: Reg::Eax,
                    quaternion: Reg::Edi,
                    saved: false,
                    resume: 0x31_aa2a,
                },
            )
        }
    }
}

pub(super) fn box_solved(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_b606 => {
            m.c.ecx = m.arg(8)?;
            let value = m.r32(m.c.ecx)?;
            let quaternion = m.c.ebx;
            blend(
                m,
                Reg::Edx,
                value,
                quaternion,
                [0x31_b624, 0x31_b627],
                0x31_b634,
            )
        }
        0x31_b634 => {
            m.push(m.c.ebx)?;
            m.c.ecx = m.c.edi;
            m.call(TO_MATRIX, 0x31_b63c)
        }
        0x31_b63c => box_solved_tail(m),
        _ => {
            take_solved_box(m, 0x31_b4e2)?;
            m.c.eax = m.arg(8)?;
            m.spread(2, 0, 0xaa);
            m.mulps(0x31_b509, 3, 2)?;
            m.spread(2, 0, 0x55);
            m.mulps(0x31_b513, 4, 2)?;
            m.spread(2, 0, 0);
            m.load(0, m.c.esi.wrapping_add(0x80))?;
            m.mulps(0x31_b524, 0, 2)?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.esi.wrapping_add(0x80);
            m.addps(0x31_b52e, 0, 4)?;
            m.addps(0x31_b531, 0, 3)?;
            m.spread(2, 1, 0);
            m.mulps(0x31_b53b, 2, 0)?;
            m.load(0, m.c.esi.wrapping_add(0x40))?;
            m.store(m.c.esi.wrapping_add(0x50), 2)?;
            m.load(1, m.c.esi.wrapping_add(0x50))?;
            advance(m, false, 0xc0, 0xc, [0x31_b573, 0x31_b57a])?;
            spin(
                m,
                &Spin {
                    at: [
                        0x31_b581, 0x31_b588, 0x31_b58a, 0x31_b597, 0x31_b5a2, 0x31_b5ab,
                        0x31_b5c2, 0x31_b5d4, 0x31_b5ec,
                    ],
                    ebx_dt: false,
                    angle: Reg::Edx,
                    half: Reg::Eax,
                    quaternion: Reg::Ebx,
                    saved: true,
                    resume: 0x31_b606,
                },
            )
        }
    }
}

fn box_solved_tail(m: &mut M) -> Step {
    let (this, rotation) = (m.c.esi, m.c.edi);
    m.at(0x31_b63c);
    m.load(0, this.wrapping_add(0x20))?;
    m.c.eax = m.arg(0x10)?;
    super::impulse::rotate(
        m,
        rotation,
        [0x31_b652, 0x31_b65c, 0x31_b669, 0x31_b670, 0x31_b673],
    )?;
    m.load(1, this.wrapping_add(0x70))?;
    m.subps(0x31_b676, 1, 0)?;
    m.store(this.wrapping_add(0xb0), 1)?;
    done(m)?;
    m.at(0x31_b687);
    m.load(0, m.c.eax.wrapping_add(0x10))?;
    m.store(this.wrapping_add(0x40), 0)?;
    m.load(0, m.c.eax.wrapping_add(0x20))?;
    super::impulse::rotate(
        m,
        rotation,
        [0x31_b6a2, 0x31_b6ac, 0x31_b6b9, 0x31_b6bc, 0x31_b6bf],
    )?;
    m.store(this.wrapping_add(0x50), 0)?;
    magnitudes(m)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.eax = m.add(m.c.eax, 0x80);
    m.c.ebx = m.pop()?;
    m.leave(0xc)
}

/// The two-substep bodies of the sphere and box kinds: step back to the
/// start of the frame, turn, then step forward again. `previous` holds the
/// velocities kept by the last step.
struct Substeps {
    entry: u32,
    previous: u32,
}

/// Move the centre by the `dt` at `dt_slot` times the previous velocity in
/// `xmm1`, keeping the splat at `splat`.
fn kick(m: &mut M, dt_slot: u32, splat: u32, at: [u32; 2]) -> Fault {
    let centre = m.c.esi.wrapping_add(0x70);
    m.load_ss(0, m.sp(dt_slot))?;
    m.spread(2, 0, 0);
    m.store(m.sp(splat), 0)?;
    m.load(0, centre)?;
    m.mulps(at[0], 2, 1)?;
    m.addps(at[1], 0, 2)?;
    m.store(centre, 0)
}

/// The previous angular speed into `[angle]`, through `[root]`.
fn speed(m: &mut M, previous: u32, root: u32, angle: Reg, to: u32, at: [u32; 4]) -> Fault {
    let spin = m.c.esi.wrapping_add(previous + 0x10);
    m.load(0, spin)?;
    m.mulps(at[0], 0, 0)?;
    sum3(m, [at[1], at[2]], Some(spin))?;
    let root = m.sp(root);
    m.store(root, 0)?;
    m.sqrtss(at[3], 0, 0)?;
    m.store_ss(root, 0)?;
    m.load(0, root)?;
    let target = m.sp(to);
    set(m, angle, target);
    m.store_ss(target, 0)
}

fn substeps(m: &mut M, pc: u32, of: &Substeps) -> Step {
    let p = |at: u32| at - 0x31_a2b0 + of.entry;
    let this = m.c.esi;
    if pc == p(0x31_a38b) || pc == p(0x31_a49f) {
        let second = pc == p(0x31_a49f);
        let (splat, product, at, resume) = if second {
            (0x20, 0x30, [0x31_a4b3, 0x31_a4b6], 0x31_a4c3)
        } else {
            (0x30, 0x20, [0x31_a39f, 0x31_a3a2], 0x31_a3af)
        };
        m.load(0, m.sp(splat))?;
        m.load(1, m.sp(product))?;
        m.spread(2, 0, 0);
        m.load(0, m.c.edi)?;
        m.mulps(p(at[0]), 2, 1)?;
        m.addps(p(at[1]), 0, 2)?;
        m.c.ecx = m.c.edi;
        m.store(m.c.edi, 0)?;
        return m.call(NORMALIZE, p(resume));
    }
    if pc == p(0x31_a3af) {
        m.c.ebx = this.wrapping_add(0x80);
        m.push(m.c.edi)?;
        m.c.ecx = m.c.ebx;
        return m.call(TO_MATRIX, p(0x31_a3bd));
    }
    if pc == p(0x31_a3bd) {
        return rotate_call(m, Reg::Eax, 0x38, p(0x31_a3cb));
    }
    if pc == p(0x31_a4c3) {
        m.push(m.c.edi)?;
        m.c.ecx = m.c.ebx;
        return m.call(TO_MATRIX, p(0x31_a4cb));
    }
    if pc == p(0x31_a4cb) {
        return rotate_call(m, Reg::Eax, 0x48, p(0x31_a4d9));
    }
    if pc == p(0x31_a4d9) {
        m.at(p(0x31_a4d9));
        m.load(1, this.wrapping_add(0x70))?;
        m.load(0, m.sp(0x40))?;
        m.c.ecx = m.arg(8)?;
        m.c.edi = m.pop()?;
        m.subps(p(0x31_a4e6), 1, 0)?;
        m.store(this.wrapping_add(0xb0), 1)?;
        m.w32(this.wrapping_add(0x7c), m.c.ecx)?;
        m.c.esi = m.pop()?;
        m.c.ebx = m.pop()?;
        return m.leave(8);
    }
    if pc == p(0x31_a3cb) {
        return forward(m, of);
    }
    m.frame(0x44)?;
    m.fld((p(0x31_a2b9), 0x145), m.c.ebp.wrapping_add(0xc))?;
    m.push(m.c.ebx)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    let this = m.c.esi;
    m.fmul((p(0x31_a2c0), 0x04e), this.wrapping_add(0x7c))?;
    m.at(p(0x31_a2c3));
    m.load(0, this.wrapping_add(0x70))?;
    m.load(1, this.wrapping_add(of.previous))?;
    m.store(this.wrapping_add(0x60), 0)?;
    m.fchs((p(0x31_a2d2), 0x1e0))?;
    m.c.eax = m.sp(8);
    m.fst((p(0x31_a2d8), 0x154), m.sp(8))?;
    kick(m, 8, 0x2c, [p(0x31_a2f2), p(0x31_a2f5)])?;
    speed(
        m,
        of.previous,
        0xc,
        Reg::Eax,
        8,
        [0x31_a303, 0x31_a310, 0x31_a322, 0x31_a32b].map(p),
    )?;
    m.fld((p(0x31_a33e), 0x144), m.sp(8))?;
    m.fmul((p(0x31_a342), 0x04e), this.wrapping_add(0xc))?;
    m.push(m.c.edi)?;
    m.w32(m.sp(0xc), HALF)?;
    m.load_ss(0, m.sp(0xc))?;
    m.fmul_st1((p(0x31_a354), 0x0c9))?;
    m.c.edi = this.wrapping_add(0x30);
    m.spread(3, 0, 0);
    m.fstp((p(0x31_a360), 0x15e), this.wrapping_add(0x6c))?;
    m.load(1, MAGNITUDE)?;
    m.push(m.c.edi)?;
    m.c.ecx = m.sp(0x14);
    m.fdrop((p(0x31_a36f), 0x5d8))?;
    m.mulps(p(0x31_a371), 3, 2)?;
    m.push(m.c.ecx)?;
    m.andps(3, 1);
    m.c.ecx = m.sp(0x28);
    m.store(m.sp(0x48), 0)?;
    m.store(m.sp(0x18), 3)?;
    m.call(PRODUCT, p(0x31_a38b))
}

/// The second substep: forward by the real `dt`.
fn forward(m: &mut M, of: &Substeps) -> Step {
    let p = |at: u32| at - 0x31_a2b0 + of.entry;
    let this = m.c.esi;
    m.fld((p(0x31_a3cb), 0x145), m.c.ebp.wrapping_add(8))?;
    m.at(p(0x31_a3ce));
    m.load(1, this.wrapping_add(0x70))?;
    m.fmul((p(0x31_a3d2), 0x04d), m.c.ebp.wrapping_add(0xc))?;
    m.load(0, m.sp(0x30))?;
    m.subps(p(0x31_a3da), 1, 0)?;
    m.store(this.wrapping_add(0xb0), 1)?;
    done(m)?;
    m.load(0, this.wrapping_add(0x70))?;
    m.fst((p(0x31_a3ef), 0x154), m.sp(0xc))?;
    m.load(1, this.wrapping_add(of.previous))?;
    m.store(this.wrapping_add(0x60), 0)?;
    kick(m, 0xc, 0x20, [p(0x31_a414), p(0x31_a417)])?;
    speed(
        m,
        of.previous,
        0x10,
        Reg::Edx,
        0xc,
        [0x31_a425, 0x31_a432, 0x31_a444, 0x31_a44d].map(p),
    )?;
    m.fld((p(0x31_a464), 0x144), m.sp(0xc))?;
    m.fmul((p(0x31_a468), 0x04e), this.wrapping_add(0xc))?;
    m.load(0, m.sp(0x40))?;
    m.spread(3, 0, 0);
    m.fmul_st1((p(0x31_a477), 0x0c9))?;
    m.push(m.c.edi)?;
    m.c.eax = m.sp(0x44);
    m.mulps(p(0x31_a47e), 3, 2)?;
    m.fstp((p(0x31_a481), 0x15e), this.wrapping_add(0x6c))?;
    m.load(1, MAGNITUDE)?;
    m.andps(3, 1);
    m.push(m.c.eax)?;
    m.fdrop((p(0x31_a48f), 0x5d8))?;
    m.c.ecx = m.sp(0x38);
    m.store(m.sp(0x48), 3)?;
    m.call(PRODUCT, p(0x31_a49f))
}

pub(super) fn sphere_substeps(m: &mut M, pc: u32) -> Step {
    substeps(
        m,
        pc,
        &Substeps {
            entry: 0x31_a2b0,
            previous: 0xe0,
        },
    )
}

pub(super) fn stabilized_substeps(m: &mut M, pc: u32) -> Step {
    substeps(
        m,
        pc,
        &Substeps {
            entry: 0x31_b700,
            previous: 0xc0,
        },
    )
}
