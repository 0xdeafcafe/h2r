//! Construction, mass and inertia, transforms and state copies.

use super::cpu::{Fault, M, ONE, ONE_AT, Step, ZERO_AT};

/// The quaternion product of the two arguments, written to `ecx`.
pub(super) fn quaternion_product(m: &mut M, _: u32) -> Step {
    m.frame(0xc)?;
    m.c.eax = m.arg(0xc)?;
    m.at(0x31_930c);
    m.load(0, m.c.eax)?;
    m.c.edx = m.arg(8)?;
    m.at(0x31_9312);
    m.load(1, m.c.edx)?;
    m.spread(2, 0, 0xc9);
    m.spread(3, 1, 0xd2);
    m.mulps(0x31_9323, 3, 2)?;
    m.spread(2, 0, 0xd2);
    m.spread(0, 1, 0xc9);
    m.mulps(0x31_9334, 0, 2)?;
    m.subps(0x31_9337, 0, 3)?;
    m.at(0x31_933a);
    m.store(m.c.ecx, 0)?;
    m.load(2, m.c.eax)?;
    m.push(m.c.esi)?;
    let source = m.c.edx;
    scaled(m, source, [0x31_9355, 0x31_9358])?;
    m.c.esi = m.r32(m.c.eax.wrapping_add(0xc))?;
    m.load(2, m.c.edx)?;
    let w = m.c.esi;
    scaled_by(m, w, [0x31_9375, 0x31_9378])?;
    m.fld((0x31_937e, 0x142), m.c.edx.wrapping_add(0xc))?;
    m.load(1, m.c.eax)?;
    m.fmul((0x31_9384, 0x048), m.c.eax.wrapping_add(0xc))?;
    m.load(0, m.c.edx)?;
    m.mulps(0x31_938a, 0, 1)?;
    m.spread(1, 0, 0x55);
    m.mov(2, 0);
    m.c.esi = m.sp(0xc);
    m.addss(0x31_939b, 1, 0)?;
    m.shuf(2, 0, 0xaa);
    m.addss(0x31_93a3, 2, 1)?;
    m.store_ss(m.c.esi, 2)?;
    m.fsub((0x31_93ab, 0x064), m.sp(0xc))?;
    m.c.esi = m.pop()?;
    m.fstp((0x31_93b0, 0x159), m.c.ecx.wrapping_add(0xc))?;
    m.leave(8)
}

/// Add `xmm2` scaled by `source`'s `w` to the vector at `ecx`.
fn scaled(m: &mut M, source: u32, pcs: [u32; 2]) -> Fault {
    let w = m.r32(source.wrapping_add(0xc))?;
    m.c.esi = w;
    scaled_by(m, w, pcs)
}

fn scaled_by(m: &mut M, w: u32, [multiply, add]: [u32; 2]) -> Fault {
    m.w32(m.sp(0xc), w)?;
    m.load_ss(1, m.sp(0xc))?;
    m.spread(3, 1, 0);
    m.mulps(multiply, 3, 2)?;
    m.addps(add, 0, 3)?;
    m.store(m.c.ecx, 0)
}

/// The SEH frame, base construction and return the two constructors share.
struct Constructor {
    handler: u32,
    base: u32,
    resumes: [u32; 2],
    vtable: u32,
    /// Retail also clears the accumulated force.
    clears_force: bool,
}

fn construct(m: &mut M, pc: u32, of: Constructor) -> Step {
    if pc == of.resumes[0] {
        m.c.eax = m.xor(m.c.eax, m.c.eax);
        m.push(m.c.eax)?;
        m.c.ecx = m.c.esi;
        m.w32(m.sp(0x14), m.c.eax)?;
        m.w32(m.c.esi, of.vtable)?;
        if of.clears_force {
            m.w32(m.c.esi.wrapping_add(0xc0), m.c.eax)?;
        }
        m.w32(m.c.esi.wrapping_add(0x10), m.c.eax)?;
        return m.call(0x31_9740, of.resumes[1]);
    }
    if pc == of.resumes[1] {
        m.c.ecx = m.r32(m.sp(8))?;
        m.w32(m.c.esi.wrapping_add(0x7c), ONE)?;
        m.c.eax = m.c.esi;
        m.c.esi = m.pop()?;
        m.w32(m.c.fs_base, m.c.ecx)?;
        m.c.esp = m.add(m.c.esp, 0x10);
        return m.ret(8);
    }
    m.push(u32::MAX)?;
    m.push(of.handler)?;
    m.c.eax = m.r32(m.c.fs_base)?;
    m.push(m.c.eax)?;
    m.w32(m.c.fs_base, m.c.esp)?;
    m.push(m.c.ecx)?;
    m.c.eax = m.r32(m.sp(0x18))?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.c.ecx = m.r32(m.sp(0x18))?;
    m.push(m.c.eax)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.c.esi;
    m.w32(m.sp(0xc), m.c.esi)?;
    m.call(of.base, of.resumes[0])
}

pub(super) fn construct_rigid(m: &mut M, pc: u32) -> Step {
    construct(
        m,
        pc,
        Constructor {
            handler: 0x37_5e28,
            base: 0x31_14d0,
            resumes: [0x31_93ee, 0x31_940b],
            vtable: 0x41_5130,
            clears_force: true,
        },
    )
}

pub(super) fn construct_sphere(m: &mut M, pc: u32) -> Step {
    construct(
        m,
        pc,
        Constructor {
            handler: 0x37_5e48,
            base: 0x31_93c0,
            resumes: [0x31_a6de, 0x31_a6f5],
            vtable: 0x41_51b0,
            clears_force: false,
        },
    )
}

pub(super) fn construct_stabilized(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_a884 {
        m.w32(m.c.esi, 0x41_5230)?;
        m.c.eax = m.c.esi;
        m.c.esi = m.pop()?;
        return m.ret(8);
    }
    m.c.eax = m.r32(m.sp(8))?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.c.ecx = m.r32(m.sp(8))?;
    m.push(m.c.eax)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.c.esi;
    m.call(0x31_ad80, 0x31_a884)
}

pub(super) fn construct_box(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_ad9b {
        m.c.eax = ONE;
        m.w32(m.c.esi, 0x41_52b0)?;
        for offset in [0xe0, 0xe4, 0xe8, 0xec] {
            m.w32(m.c.esi.wrapping_add(offset), m.c.eax)?;
        }
        m.zero(0);
        m.at(0x31_adc1);
        for offset in [0xf0, 0x100, 0xc0, 0xd0] {
            m.store(m.c.esi.wrapping_add(offset), 0)?;
        }
        m.w32(m.c.esi.wrapping_add(0x10), 0xbf80_0000)?;
        m.c.eax = m.c.esi;
        m.c.esi = m.pop()?;
        return m.leave(8);
    }
    m.frame(0xc)?;
    m.c.eax = m.arg(0xc)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.c.ecx = m.arg(8)?;
    m.push(m.c.eax)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.c.esi;
    m.call(0x31_14d0, 0x31_ad9b)
}

pub(super) fn set_mass(m: &mut M, _: u32) -> Step {
    let mass = m.sp(4);
    m.fld((0x31_9700, 0x105), ZERO_AT)?;
    m.fld((0x31_9706, 0x144), mass)?;
    m.fucompp((0x31_970a, 0x2e9))?;
    m.status(0x44);
    if m.pf() {
        m.fld((0x31_971d, 0x105), ONE_AT)?;
        m.fdiv((0x31_9723, 0x074), mass)?;
        m.fstp((0x31_9727, 0x15c), mass)?;
    } else {
        m.w32(mass, 0)?;
    }
    m.c.edx = m.r32(mass)?;
    m.c.eax = m.r32(m.c.ecx)?;
    m.w32(mass, m.c.edx)?;
    let target = m.r32(m.c.eax.wrapping_add(0x20))?;
    Ok(runtime::TransferAbi::jump(target))
}

pub(super) fn set_mass_by_inverse(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_aab3 {
        return m.ret(4);
    }
    m.fld((0x31_aaa0, 0x105), ONE_AT)?;
    m.c.eax = m.r32(m.c.ecx)?;
    m.fdiv((0x31_aaa8, 0x074), m.sp(4))?;
    m.push(m.c.ecx)?;
    m.fstp((0x31_aaad, 0x11c), m.c.esp)?;
    let target = m.r32(m.c.eax.wrapping_add(0x20))?;
    m.call(target, 0x31_aab3)
}

pub(super) fn set_inverse_mass(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r32(m.sp(4))?;
    m.w32(m.c.ecx.wrapping_add(0x2c), m.c.eax)?;
    m.ret(4)
}

pub(super) fn set_box_inverse_mass(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r32(m.sp(4))?;
    m.c.edx = m.c.eax;
    m.w32(m.c.ecx.wrapping_add(0x2c), m.c.eax)?;
    m.w32(m.c.ecx.wrapping_add(0xec), m.c.edx)?;
    m.ret(4)
}

pub(super) fn set_position(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_9789 {
        m.c.ecx = m.r32(m.sp(8))?;
        m.w32(m.c.esi.wrapping_add(0x7c), m.c.ecx)?;
        m.c.esi = m.pop()?;
        return m.ret(4);
    }
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.fld((0x31_9753, 0x146), m.c.esi.wrapping_add(0x6c))?;
    m.c.ecx = m.r32(m.sp(8))?;
    m.fadd((0x31_975a, 0x005), 0x41_1e20)?;
    m.c.eax = m.c.esi.wrapping_add(0x20);
    m.push(m.c.eax)?;
    m.fstp((0x31_9764, 0x15e), m.c.esi.wrapping_add(0x6c))?;
    m.at(0x31_9767);
    m.load(0, m.c.ecx)?;
    m.fld((0x31_976a, 0x146), m.c.esi.wrapping_add(0x2c))?;
    m.c.edx = m.r32(m.c.esi.wrapping_add(0x7c))?;
    m.at(0x31_9770);
    m.store(m.c.eax, 0)?;
    m.fstp((0x31_9773, 0x15e), m.c.esi.wrapping_add(0x2c))?;
    m.c.eax = m.c.esi.wrapping_add(0x80);
    m.push(m.c.eax)?;
    m.c.ecx = m.c.esi.wrapping_add(0x70);
    m.w32(m.sp(0x10), m.c.edx)?;
    m.call(0x2d_a610, 0x31_9789)
}

pub(super) fn set_rotation(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_97c7 {
        m.at(0x31_97c7);
        m.load(0, m.c.edi)?;
        m.store(m.c.esi.wrapping_add(0x60), 0)?;
        m.fld((0x31_97ce, 0x146), m.c.esi.wrapping_add(0x6c))?;
        m.fadd((0x31_97d1, 0x005), 0x41_1e20)?;
        m.c.edi = m.pop()?;
        m.fstp((0x31_97d8, 0x15e), m.c.esi.wrapping_add(0x6c))?;
        m.w32(m.c.esi.wrapping_add(0x7c), 0)?;
        m.c.esi = m.pop()?;
        return m.ret(4);
    }
    m.c.eax = m.r32(m.sp(4))?;
    m.at(0x31_97a4);
    m.load(0, m.c.eax)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.push(m.c.edi)?;
    m.c.ecx = m.c.esi.wrapping_add(0x20);
    m.push(m.c.ecx)?;
    m.c.edx = m.c.esi.wrapping_add(0x80);
    m.c.edi = m.c.esi.wrapping_add(0x70);
    m.push(m.c.edx)?;
    m.c.ecx = m.c.edi;
    m.at(0x31_97bb);
    m.store(m.c.esi.wrapping_add(0xb0), 0)?;
    m.call(0x2d_a610, 0x31_97c7)
}

/// The two setters that place the body and rebuild its transform; they
/// differ in which argument is the position.
struct Placement {
    resumes: [u32; 2],
    pcs: [u32; 3],
    /// `esp` offset of the rotation argument before the first call, when the
    /// setter takes one.
    rotation: bool,
}

fn place(m: &mut M, pc: u32, of: Placement) -> Step {
    if pc == of.resumes[0] {
        if of.rotation {
            m.c.edx = m.r32(m.sp(0xc))?;
            m.at(0x31_986f);
            m.load(0, m.c.edx)?;
            m.c.eax = m.c.esi.wrapping_add(0x20);
            m.push(m.c.eax)?;
        } else {
            m.at(0x31_981b);
            m.load(0, m.c.esi.wrapping_add(0xb0))?;
            m.c.edx = m.c.esi.wrapping_add(0x20);
            m.push(m.c.edx)?;
        }
        m.push(m.c.edi)?;
        m.c.ecx = m.c.esi.wrapping_add(0x70);
        m.at(if of.rotation { 0x31_987a } else { 0x31_982a });
        m.store(m.c.edi.wrapping_add(0x30), 0)?;
        return m.call(0x2d_a610, of.resumes[1]);
    }
    if pc == of.resumes[1] {
        m.c.edi = m.pop()?;
        m.w32(m.c.esi.wrapping_add(0x7c), 0)?;
        m.c.esi = m.pop()?;
        return m.ret(if of.rotation { 8 } else { 4 });
    }
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.fld((of.pcs[0], 0x146), m.c.esi.wrapping_add(0x6c))?;
    m.c.ecx = m.r32(m.sp(if of.rotation { 0xc } else { 8 }))?;
    m.fadd((of.pcs[1], 0x005), 0x41_1e20)?;
    m.push(m.c.edi)?;
    m.c.eax = m.c.esi.wrapping_add(0x30);
    m.c.edi = m.c.esi.wrapping_add(0x80);
    m.fstp((of.pcs[2], 0x15e), m.c.esi.wrapping_add(0x6c))?;
    m.at(if of.rotation { 0x31_985d } else { 0x31_980d });
    m.load(0, m.c.ecx)?;
    m.push(m.c.eax)?;
    m.c.ecx = m.c.edi;
    m.at(if of.rotation { 0x31_9863 } else { 0x31_9813 });
    m.store(m.c.eax, 0)?;
    m.call(0x37_2500, of.resumes[0])
}

pub(super) fn set_position_of_origin(m: &mut M, pc: u32) -> Step {
    place(
        m,
        pc,
        Placement {
            resumes: [0x31_981b, 0x31_9833],
            pcs: [0x31_97f3, 0x31_97fa, 0x31_980a],
            rotation: false,
        },
    )
}

pub(super) fn set_position_and_rotation(m: &mut M, pc: u32) -> Step {
    place(
        m,
        pc,
        Placement {
            resumes: [0x31_986b, 0x31_9883],
            pcs: [0x31_9843, 0x31_984a, 0x31_985a],
            rotation: true,
        },
    )
}

pub(super) fn set_transform(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_9a01 => {
            m.c.eax = m.c.esi.wrapping_add(0x20);
            m.push(m.c.eax)?;
            m.push(m.c.edi)?;
            m.c.ecx = m.c.esi.wrapping_add(0x70);
            m.call(0x2d_a610, 0x31_9a0e)
        }
        0x31_9a0e => {
            m.c.edi = m.pop()?;
            m.w32(m.c.esi.wrapping_add(0x7c), 0)?;
            m.c.esi = m.pop()?;
            m.ret(4)
        }
        _ => {
            m.c.eax = m.r32(m.sp(4))?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.fld((0x31_99c7, 0x146), m.c.esi.wrapping_add(0x6c))?;
            m.push(m.c.edi)?;
            m.fadd((0x31_99cb, 0x005), 0x41_1e20)?;
            m.c.edi = m.c.esi.wrapping_add(0x80);
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi.wrapping_add(0x30);
            m.fstp((0x31_99db, 0x15e), m.c.esi.wrapping_add(0x6c))?;
            m.at(0x31_99de);
            m.load(0, m.c.eax)?;
            m.at(0x31_99e1);
            m.store(m.c.edi, 0)?;
            for offset in [0x10, 0x20, 0x30] {
                m.load(0, m.c.eax.wrapping_add(offset))?;
                m.store(m.c.edi.wrapping_add(offset), 0)?;
            }
            m.call(0x2d_a2d0, 0x31_9a01)
        }
    }
}

pub(super) fn copy_state(m: &mut M, _: u32) -> Step {
    m.at(0x31_9950);
    m.load(0, m.c.ecx.wrapping_add(0x30))?;
    m.c.eax = m.r32(m.sp(4))?;
    m.at(0x31_9958);
    m.store(m.c.eax.wrapping_add(0x30), 0)?;
    for offset in (0x40..=0xb0).step_by(0x10) {
        m.load(0, m.c.ecx.wrapping_add(offset))?;
        m.store(m.c.eax.wrapping_add(offset), 0)?;
    }
    m.ret(4)
}

/// A fixed motion reports the placement with no velocity.
pub(super) fn fixed_state(m: &mut M, _: u32) -> Step {
    m.enter()?;
    m.at(0x31_a7f3);
    m.load(0, m.c.ecx.wrapping_add(0x30))?;
    m.c.eax = m.arg(8)?;
    m.at(0x31_a7fa);
    m.store(m.c.eax.wrapping_add(0x30), 0)?;
    m.zero(0);
    m.store(m.c.eax.wrapping_add(0x40), 0)?;
    m.store(m.c.eax.wrapping_add(0x50), 0)?;
    for offset in (0x60..=0xa0).step_by(0x10) {
        m.load(0, m.c.ecx.wrapping_add(offset))?;
        m.store(m.c.eax.wrapping_add(offset), 0)?;
    }
    m.load(0, m.c.ecx.wrapping_add(0xb0))?;
    m.align();
    m.store(m.c.eax.wrapping_add(0xb0), 0)?;
    m.leave(4)
}

/// Take another motion's placement, or stop following.
pub(super) fn follow(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r32(m.sp(4))?;
    m.test(m.c.eax);
    m.w32(m.c.ecx.wrapping_add(0xc0), m.c.eax)?;
    if !m.zf() {
        m.c.edx = m.r32(m.c.eax.wrapping_add(0xc))?;
        m.w32(m.c.ecx.wrapping_add(0xc), m.c.edx)?;
        m.at(0x31_a7c4);
        m.load(0, m.c.eax.wrapping_add(0x20))?;
        m.at(0x31_a7c8);
        m.store(m.c.ecx.wrapping_add(0x20), 0)?;
        m.w32(m.c.ecx.wrapping_add(0x2c), 0)?;
        for offset in [0x70, 0x60] {
            m.load(0, m.c.eax.wrapping_add(offset))?;
            m.store(m.c.ecx.wrapping_add(offset), 0)?;
        }
    }
    m.ret(4)
}

pub(super) fn past_solver_data(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r32(m.sp(0xc))?;
    m.c.eax = m.add(m.c.eax, 0x80);
    m.ret(0xc)
}

/// The rigid body's record for the constraint solver.
pub(super) fn solver_data(m: &mut M, _: u32) -> Step {
    m.enter()?;
    m.c.eax = m.arg(0x10)?;
    m.w8(m.c.eax, 2)?;
    m.zero(0);
    m.at(0x31_943c);
    m.store(m.c.eax.wrapping_add(0x30), 0)?;
    for (at, from, to) in [
        (0x31_9440, 0x70, 0x40),
        (0x31_9448, 0x50, 0x20),
        (0x31_9450, 0x40, 0x10),
    ] {
        m.at(at);
        m.load(1, m.c.ecx.wrapping_add(from))?;
        m.store(m.c.eax.wrapping_add(to), 1)?;
    }
    for offset in [0x50, 0x60, 0x70] {
        m.store(m.c.eax.wrapping_add(offset), 0)?;
    }
    m.c.ecx = ONE;
    for offset in [0x50, 0x64, 0x78] {
        m.w32(m.c.eax.wrapping_add(offset), m.c.ecx)?;
    }
    m.align();
    m.w8(m.c.eax.wrapping_add(0xc), 1)?;
    m.c.eax = m.add(m.c.eax, 0x80);
    m.leave(0xc)
}

pub(super) fn zero_solver_data(m: &mut M, _: u32) -> Step {
    m.enter()?;
    m.c.eax = m.arg(0x10)?;
    m.zero(0);
    m.w8(m.c.eax, 2)?;
    m.at(0x31_a77c);
    for offset in [0x30, 0x10, 0x20, 0x40, 0x50, 0x60] {
        m.store(m.c.eax.wrapping_add(offset), 0)?;
    }
    m.align();
    m.store(m.c.eax.wrapping_add(0x70), 0)?;
    m.c.eax = m.add(m.c.eax, 0x80);
    m.leave(0xc)
}

/// Clear a 3x4 matrix argument.
fn clear_matrix(m: &mut M, at: u32) -> Fault {
    m.zero(0);
    m.at(at);
    for offset in [0, 0x10, 0x20] {
        m.store(m.c.eax.wrapping_add(offset), 0)?;
    }
    Ok(())
}

pub(super) fn zero_inertia(m: &mut M, _: u32) -> Step {
    m.enter()?;
    m.c.eax = m.arg(8)?;
    m.zero(0);
    m.at(0x31_a759);
    m.store(m.c.eax, 0)?;
    m.store(m.c.eax.wrapping_add(0x10), 0)?;
    m.align();
    m.store(m.c.eax.wrapping_add(0x20), 0)?;
    m.leave(4)
}

pub(super) fn sphere_inertia_inverse(m: &mut M, _: u32) -> Step {
    m.enter()?;
    m.fld((0x31_9a23, 0x105), ONE_AT)?;
    m.c.eax = m.arg(8)?;
    m.fdiv((0x31_9a2c, 0x071), m.c.ecx.wrapping_add(0x10))?;
    clear_matrix(m, 0x31_9a32)?;
    m.align();
    m.fst((0x31_9a40, 0x110), m.c.eax)?;
    m.fst((0x31_9a42, 0x150), m.c.eax.wrapping_add(0x14))?;
    m.fstp((0x31_9a45, 0x158), m.c.eax.wrapping_add(0x28))?;
    m.leave(4)
}

pub(super) fn sphere_inverse_inertia(m: &mut M, _: u32) -> Step {
    m.enter()?;
    let inertia = m.c.ecx.wrapping_add(0x10);
    m.fld((0x31_9af3, 0x141), inertia)?;
    m.c.eax = m.arg(8)?;
    m.fld((0x31_9af9, 0x141), inertia)?;
    m.zero(0);
    m.fld((0x31_9aff, 0x141), inertia)?;
    m.at(0x31_9b02);
    for offset in [0, 0x10, 0x20] {
        m.store(m.c.eax.wrapping_add(offset), 0)?;
    }
    m.fstp((0x31_9b0d, 0x118), m.c.eax)?;
    m.align();
    m.fstp((0x31_9b12, 0x158), m.c.eax.wrapping_add(0x14))?;
    m.fstp((0x31_9b15, 0x158), m.c.eax.wrapping_add(0x28))?;
    m.leave(4)
}

/// The sphere's inverse inertia from the largest diagonal entry of a tensor.
pub(super) fn set_sphere_inertia_max(m: &mut M, _: u32) -> Step {
    let slot = m.sp(4);
    m.c.edx = m.r32(slot)?;
    m.fld((0x31_9a54, 0x142), m.c.edx.wrapping_add(0x14))?;
    m.fld((0x31_9a57, 0x102), m.c.edx)?;
    m.fst((0x31_9a59, 0x154), slot)?;
    m.fcomp_st1((0x31_9a5d, 0x0d9))?;
    m.status(0x41);
    if m.zf() {
        m.fdrop((0x31_9a66, 0x5d8))?;
        m.fld((0x31_9a68, 0x144), slot)?;
    }
    m.c.eax = m.r32(m.c.edx.wrapping_add(0x28))?;
    m.w32(slot, m.c.eax)?;
    m.fcom((0x31_9a73, 0x054), slot, 0)?;
    m.status(0x41);
    if !m.zf() {
        m.fdrop((0x31_9a7e, 0x5d8))?;
        m.fld((0x31_9a80, 0x144), slot)?;
    }
    m.fcom((0x31_9a84, 0x015), ZERO_AT, 0)?;
    m.status(0x41);
    if m.zf() {
        m.fld((0x31_9a91, 0x105), ONE_AT)?;
        m.fdiv_st1((0x31_9a97, 0x0f1))?;
        m.fstp((0x31_9a99, 0x159), m.c.ecx.wrapping_add(0x10))?;
        m.fdrop((0x31_9a9c, 0x5d8))?;
    } else {
        m.w32(m.c.ecx.wrapping_add(0x10), 0)?;
        m.fdrop((0x31_9aa8, 0x5d8))?;
    }
    m.ret(4)
}

/// The sphere's inverse inertia from the smallest diagonal entry.
pub(super) fn set_sphere_inverse_inertia_min(m: &mut M, _: u32) -> Step {
    let slot = m.sp(4);
    m.c.edx = m.r32(slot)?;
    m.fld((0x31_9ab4, 0x142), m.c.edx.wrapping_add(0x14))?;
    m.fld((0x31_9ab7, 0x102), m.c.edx)?;
    m.fst((0x31_9ab9, 0x154), slot)?;
    m.fcomp_st1((0x31_9abd, 0x0d9))?;
    m.status(5);
    if !m.pf() {
        m.fdrop((0x31_9ac6, 0x5d8))?;
        m.fld((0x31_9ac8, 0x144), slot)?;
    }
    m.c.eax = m.r32(m.c.edx.wrapping_add(0x28))?;
    m.w32(slot, m.c.eax)?;
    m.fcom((0x31_9ad3, 0x054), slot, 0)?;
    m.status(5);
    if !m.pf() {
        m.fstp((0x31_9ade, 0x159), m.c.ecx.wrapping_add(0x10))?;
    } else {
        m.c.edx = m.r32(slot)?;
        m.fdrop((0x31_9ae8, 0x5d8))?;
        m.w32(m.c.ecx.wrapping_add(0x10), m.c.edx)?;
    }
    m.ret(4)
}

pub(super) fn box_inertia_inverse(m: &mut M, _: u32) -> Step {
    m.frame(0x10)?;
    m.fld((0x31_aad9, 0x105), ONE_AT)?;
    m.c.eax = m.arg(8)?;
    m.fdiv((0x31_aae2, 0x0b1), m.c.ecx.wrapping_add(0xe0))?;
    m.zero(0);
    m.fld((0x31_aaeb, 0x105), ONE_AT)?;
    m.fdiv((0x31_aaf1, 0x0b1), m.c.ecx.wrapping_add(0xe4))?;
    m.fld((0x31_aaf7, 0x105), ONE_AT)?;
    m.fdiv((0x31_aafd, 0x0b1), m.c.ecx.wrapping_add(0xe8))?;
    m.at(0x31_ab03);
    for offset in [0, 0x10, 0x20] {
        m.store(m.c.eax.wrapping_add(offset), 0)?;
    }
    m.fstp((0x31_ab0e, 0x15c), m.sp(0xc))?;
    m.fxch((0x31_ab12, 0x1c9))?;
    m.fstp((0x31_ab14, 0x118), m.c.eax)?;
    m.c.ecx = m.r32(m.sp(0xc))?;
    m.fstp((0x31_ab1a, 0x158), m.c.eax.wrapping_add(0x14))?;
    m.w32(m.c.eax.wrapping_add(0x28), m.c.ecx)?;
    m.leave(4)
}

pub(super) fn box_inverse_inertia(m: &mut M, _: u32) -> Step {
    m.frame(0x10)?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0xe8))?;
    m.fld((0x31_ab3f, 0x181), m.c.ecx.wrapping_add(0xe0))?;
    m.fld((0x31_ab45, 0x181), m.c.ecx.wrapping_add(0xe4))?;
    m.w32(m.sp(0xc), m.c.eax)?;
    m.c.eax = m.arg(8)?;
    m.fxch((0x31_ab52, 0x1c9))?;
    m.c.ecx = m.r32(m.sp(0xc))?;
    clear_matrix(m, 0x31_ab5b)?;
    m.fstp((0x31_ab66, 0x118), m.c.eax)?;
    m.fstp((0x31_ab68, 0x158), m.c.eax.wrapping_add(0x14))?;
    m.w32(m.c.eax.wrapping_add(0x28), m.c.ecx)?;
    m.leave(4)
}

/// Scale the rotation's columns by the inertia and rotate them back.
pub(super) fn box_inertia_world(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_ac0f {
        return m.leave(4);
    }
    m.frame(0x40)?;
    let this = m.c.ecx;
    m.c.eax = m.r32(this.wrapping_add(0xe0))?;
    m.c.edx = m.r32(this.wrapping_add(0xe4))?;
    m.at(0x31_ab95);
    m.load(1, this.wrapping_add(0x80))?;
    m.w32(m.sp(0xc), m.c.eax)?;
    m.load_ss(0, m.sp(0xc))?;
    m.c.eax = this.wrapping_add(0x80);
    m.spread(2, 0, 0);
    m.mulps(0x31_abb3, 2, 1)?;
    m.load(1, this.wrapping_add(0x90))?;
    m.store(m.sp(0x10), 2)?;
    m.w32(m.sp(0xc), m.c.edx)?;
    m.load_ss(0, m.sp(0xc))?;
    m.c.edx = m.r32(this.wrapping_add(0xe8))?;
    m.spread(2, 0, 0);
    m.mulps(0x31_abd9, 2, 1)?;
    m.load(1, this.wrapping_add(0xa0))?;
    m.c.ecx = m.arg(8)?;
    m.store(m.sp(0x20), 2)?;
    m.w32(m.sp(0xc), m.c.edx)?;
    m.load_ss(0, m.sp(0xc))?;
    m.push(m.c.eax)?;
    m.mov(2, 0);
    m.c.eax = m.sp(0x14);
    m.shuf(2, 0, 0);
    m.mulps(0x31_ac01, 2, 1)?;
    m.push(m.c.eax)?;
    m.store(m.sp(0x38), 2)?;
    m.call(0x2d_a930, 0x31_ac0f)
}

pub(super) fn box_inertia_inverse_world(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_ac78 {
        return m.leave(4);
    }
    m.frame(0x10)?;
    m.fld((0x31_ac29, 0x105), ONE_AT)?;
    m.c.eax = m.arg(8)?;
    m.fdiv((0x31_ac32, 0x0b1), m.c.ecx.wrapping_add(0xe0))?;
    m.zero(0);
    m.c.ecx = m.add(m.c.ecx, 0x80);
    m.push(m.c.ecx)?;
    m.fld((0x31_ac42, 0x105), ONE_AT)?;
    m.fdiv((0x31_ac48, 0x071), m.c.ecx.wrapping_add(0x64))?;
    m.fld((0x31_ac4b, 0x105), ONE_AT)?;
    m.fdiv((0x31_ac51, 0x071), m.c.ecx.wrapping_add(0x68))?;
    m.at(0x31_ac54);
    for offset in [0, 0x10, 0x20] {
        m.store(m.c.eax.wrapping_add(offset), 0)?;
    }
    m.c.ecx = m.c.eax;
    m.fstp((0x31_ac61, 0x15c), m.sp(0x10))?;
    m.fxch((0x31_ac65, 0x1c9))?;
    m.fstp((0x31_ac67, 0x118), m.c.eax)?;
    m.c.edx = m.r32(m.sp(0x10))?;
    m.fstp((0x31_ac6d, 0x158), m.c.eax.wrapping_add(0x14))?;
    m.w32(m.c.eax.wrapping_add(0x28), m.c.edx)?;
    m.call(0x2d_a9a0, 0x31_ac78)
}

/// Store the inverse of a tensor's diagonal.
pub(super) fn set_box_inertia(m: &mut M, _: u32) -> Step {
    let slot = m.sp(4);
    m.c.eax = m.r32(slot)?;
    m.fld((0x31_adf4, 0x105), ONE_AT)?;
    m.fdiv((0x31_adfa, 0x070), m.c.eax.wrapping_add(0x14))?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(0xec))?;
    m.w32(slot, m.c.edx)?;
    m.fld((0x31_ae07, 0x105), ONE_AT)?;
    m.fdiv((0x31_ae0d, 0x070), m.c.eax.wrapping_add(0x28))?;
    m.fld((0x31_ae10, 0x105), ONE_AT)?;
    m.fdiv((0x31_ae16, 0x030), m.c.eax)?;
    m.c.eax = m.c.edx;
    m.fstp((0x31_ae1a, 0x199), m.c.ecx.wrapping_add(0xe0))?;
    m.fxch((0x31_ae20, 0x1c9))?;
    m.fstp((0x31_ae22, 0x199), m.c.ecx.wrapping_add(0xe4))?;
    m.fstp((0x31_ae28, 0x199), m.c.ecx.wrapping_add(0xe8))?;
    m.w32(m.c.ecx.wrapping_add(0xec), m.c.eax)?;
    m.ret(4)
}

pub(super) fn set_box_inverse_inertia(m: &mut M, _: u32) -> Step {
    m.fld((0x31_ae40, 0x181), m.c.ecx.wrapping_add(0xec))?;
    m.c.eax = m.r32(m.sp(4))?;
    m.fld((0x31_ae4a, 0x140), m.c.eax.wrapping_add(0x28))?;
    m.fld((0x31_ae4d, 0x140), m.c.eax.wrapping_add(0x14))?;
    m.c.eax = m.r32(m.c.eax)?;
    m.w32(m.c.ecx.wrapping_add(0xe0), m.c.eax)?;
    m.fstp((0x31_ae58, 0x199), m.c.ecx.wrapping_add(0xe4))?;
    m.fstp((0x31_ae5e, 0x199), m.c.ecx.wrapping_add(0xe8))?;
    m.fstp((0x31_ae64, 0x199), m.c.ecx.wrapping_add(0xec))?;
    m.ret(4)
}
