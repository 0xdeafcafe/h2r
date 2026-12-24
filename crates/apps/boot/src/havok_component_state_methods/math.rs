//! `calcAABB`, `setInBodySpace` and the vector normalise.

use super::*;
use ir::SseOp::{self, AddPs, AddSs, MulPs, MulSs, RsqrtSs, SubPs, SubSs};

/// Every bit but the sign, and the sign bits, sixteen bytes each.
const ABS_MASK: u32 = 0x455940;
const NEGATE: u32 = 0x4124a0;
/// `0.5` and `3.0`, the Newton step over `rsqrtss`.
const HALF: u32 = 0x45dbbc;
const THREE: u32 = 0x45dbd4;

/// Register-to-register SSE instructions in order, each at its address.
fn run(m: &mut M, steps: &[(u32, SseOp, usize, usize)]) -> Fault {
    for &(pc, op, to, from) in steps {
        m.sse(pc, op, to, from)?;
    }
    Ok(())
}

pub(super) fn calc_aabb(_: u32, m: &mut M) -> Step {
    m.align_frame()?;
    m.c.eax = m.arg(8)?;
    m.c.edx = m.arg(0x0c)?;
    m.load(0x1ce21c, 0, m.c.edx)?;
    m.load(0x1ce21f, 3, ABS_MASK)?;
    m.load(0x1ce226, 2, m.c.eax.wrapping_add(0x20))?;
    m.load_ss(1, m.c.ebp.wrapping_add(0x14))?;
    m.c.ecx = m.arg(0x18)?;
    m.c.edx = m.arg(0x10)?;
    // The rotated, absolute half extents plus the radius.
    m.spread(4, 0, 0, 0xaa);
    m.shuf(1, 1, 0);
    m.sse(0x1ce240, MulPs, 4, 2)?;
    m.spread(5, 0, 0, 0);
    m.mov(2, 4);
    m.spread(4, 0, 0, 0x55);
    m.andps(2, 3);
    m.sse(0x1ce257, AddPs, 2, 1)?;
    m.load(0x1ce25a, 1, m.c.eax.wrapping_add(0x10))?;
    m.sse(0x1ce25e, MulPs, 4, 1)?;
    m.load(0x1ce261, 1, m.c.eax)?;
    m.sse(0x1ce264, MulPs, 5, 1)?;
    m.andps(5, 3);
    m.andps(4, 3);
    m.mov(0, 5);
    run(m, &[(0x1ce270, AddPs, 0, 4), (0x1ce273, AddPs, 0, 2)])?;
    m.store(0x1ce276, m.c.ecx.wrapping_add(0x10), 0)?;
    m.load(0x1ce27a, 1, NEGATE)?;
    m.set_x(0, m.x(0) ^ m.x(1));
    m.store(0x1ce284, m.c.ecx, 0)?;
    // The centre in world space, added to both corners.
    m.load(0x1ce287, 0, m.c.edx)?;
    m.load(0x1ce28a, 1, m.c.eax.wrapping_add(0x30))?;
    m.load(0x1ce28e, 3, m.c.eax.wrapping_add(0x20))?;
    m.spread(2, 0, 0, 0xaa);
    m.sse(0x1ce299, MulPs, 3, 2)?;
    m.load(0x1ce29c, 2, m.c.eax.wrapping_add(0x10))?;
    m.sse(0x1ce2a0, AddPs, 3, 1)?;
    m.spread(1, 0, 0, 0x55);
    m.sse(0x1ce2aa, MulPs, 2, 1)?;
    m.spread(1, 0, 0, 0);
    m.load(0x1ce2b4, 0, m.c.eax)?;
    m.sse(0x1ce2b7, MulPs, 0, 1)?;
    m.load(0x1ce2ba, 1, m.c.ecx.wrapping_add(0x10))?;
    run(
        m,
        &[
            (0x1ce2be, AddPs, 0, 2),
            (0x1ce2c1, AddPs, 0, 3),
            (0x1ce2c4, AddPs, 1, 0),
        ],
    )?;
    m.store(0x1ce2c7, m.c.ecx.wrapping_add(0x10), 1)?;
    m.load(0x1ce2cb, 1, m.c.ecx)?;
    m.sse(0x1ce2ce, AddPs, 1, 0)?;
    m.store(0x1ce2d1, m.c.ecx, 1)?;
    m.leave(0)
}

/// `movaps xmm0,[from]; movaps [eax+to],xmm0`.
fn copy(m: &mut M, load: u32, from: u32, store: u32, to: u32) -> Fault {
    m.load(load, 0, from)?;
    m.store(store, m.c.eax.wrapping_add(to), 0)
}

/// `movaps [esp],xmm0; rsqrtss xmm<x>,xmm0; movss [esp],xmm<x>;
/// movaps xmm<x>,[esp]`.
fn estimate(m: &mut M, spill: u32, root: u32, x: usize) -> Fault {
    m.store(spill, m.c.esp, 0)?;
    m.sse(root, RsqrtSs, x, 0)?;
    m.w32(m.c.esp, m.x(x) as u32)
}

/// `constraint frame`: the pivots copied, the four axes normalised and the
/// third row the cross product of the two at `+0x30` and `+0x60`.
pub(super) fn set_in_body_space(_: u32, m: &mut M) -> Step {
    m.align_frame()?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.c.edx = m.arg(8)?;
    m.w32(m.c.eax, m.c.ecx)?;
    m.c.ecx = m.arg(0x0c)?;
    m.w32(m.c.eax.wrapping_add(4), m.c.edx)?;
    m.load(0x1ce304, 0, m.c.ecx)?;
    m.c.edx = m.arg(0x10)?;
    m.c.ecx = m.arg(0x14)?;
    m.store(0x1ce30d, m.c.eax.wrapping_add(0x10), 0)?;
    m.load(0x1ce311, 0, m.c.edx)?;
    m.c.edx = m.arg(0x18)?;
    m.store(0x1ce317, m.c.eax.wrapping_add(0x20), 0)?;
    copy(m, 0x1ce31b, m.c.ecx, 0x1ce31e, 0x30)?;
    copy(m, 0x1ce322, m.c.edx, 0x1ce325, 0x40)?;

    // +0x30: the constants load between the spill and the estimate.
    m.load(0x1ce329, 3, m.c.eax.wrapping_add(0x30))?;
    m.mov(0, 3);
    m.sse(0x1ce330, MulPs, 0, 3)?;
    m.spread(1, 0, 0, 0x55);
    m.sse(0x1ce33a, AddSs, 1, 0)?;
    m.spread(2, 0, 0, 0xaa);
    m.mov(0, 2);
    m.load_ss(2, HALF)?;
    m.sse(0x1ce350, AddSs, 0, 1)?;
    estimate(m, 0x1ce354, 0x1ce358, 1)?;
    m.load(0x1ce361, 4, m.c.esp)?;
    m.load_ss(1, THREE)?;
    run(m, &[(0x1ce36d, MulSs, 0, 4), (0x1ce371, MulSs, 0, 4)])?;
    m.c.ecx = m.arg(0x1c)?;
    m.mov(5, 1);
    m.sse(0x1ce37b, SubSs, 5, 0)?;
    m.mov(0, 2);
    run(m, &[(0x1ce382, MulSs, 0, 4), (0x1ce386, MulSs, 0, 5)])?;
    m.spread(4, 0, 0, 0);
    m.sse(0x1ce391, MulPs, 4, 3)?;
    m.store(0x1ce394, m.c.eax.wrapping_add(0x30), 4)?;

    // +0x40.
    m.load(0x1ce398, 3, m.c.eax.wrapping_add(0x40))?;
    m.mov(0, 3);
    m.sse(0x1ce39f, MulPs, 0, 3)?;
    m.spread(4, 0, 0, 0x55);
    m.sse(0x1ce3a9, AddSs, 4, 0)?;
    m.spread(5, 0, 0, 0xaa);
    m.mov(0, 5);
    m.sse(0x1ce3b7, AddSs, 0, 4)?;
    estimate(m, 0x1ce3bb, 0x1ce3bf, 4)?;
    m.load(0x1ce3c8, 4, m.c.esp)?;
    run(m, &[(0x1ce3cc, MulSs, 0, 4), (0x1ce3d0, MulSs, 0, 4)])?;
    m.mov(5, 1);
    m.sse(0x1ce3d7, SubSs, 5, 0)?;
    m.mov(0, 2);
    run(m, &[(0x1ce3de, MulSs, 0, 4), (0x1ce3e2, MulSs, 0, 5)])?;
    m.spread(4, 0, 0, 0);
    m.sse(0x1ce3ed, MulPs, 4, 3)?;
    m.store(0x1ce3f0, m.c.eax.wrapping_add(0x40), 4)?;

    // +0x60.
    copy(m, 0x1ce3f4, m.c.ecx, 0x1ce3f7, 0x60)?;
    m.load(0x1ce3fb, 3, m.c.eax.wrapping_add(0x60))?;
    m.mov(0, 3);
    m.sse(0x1ce402, MulPs, 0, 3)?;
    m.spread(4, 0, 0, 0x55);
    m.mov(5, 0);
    m.sse(0x1ce40f, AddSs, 4, 0)?;
    m.shuf(5, 0, 0xaa);
    m.mov(0, 5);
    m.sse(0x1ce41a, AddSs, 0, 4)?;
    m.store(0x1ce41e, m.c.esp, 0)?;
    m.sse(0x1ce422, RsqrtSs, 4, 0)?;
    m.c.edx = m.arg(0x20)?;
    m.w32(m.c.esp, m.x(4) as u32)?;
    m.load(0x1ce42e, 4, m.c.esp)?;
    run(m, &[(0x1ce432, MulSs, 0, 4), (0x1ce436, MulSs, 0, 4)])?;
    m.mov(5, 1);
    m.sse(0x1ce43d, SubSs, 5, 0)?;
    m.mov(0, 2);
    run(m, &[(0x1ce444, MulSs, 0, 4), (0x1ce448, MulSs, 0, 5)])?;
    m.spread(4, 0, 0, 0);
    m.sse(0x1ce453, MulPs, 4, 3)?;
    m.store(0x1ce456, m.c.eax.wrapping_add(0x60), 4)?;

    // +0x70.
    copy(m, 0x1ce45a, m.c.edx, 0x1ce45d, 0x70)?;
    m.load(0x1ce461, 3, m.c.eax.wrapping_add(0x70))?;
    m.mov(0, 3);
    m.sse(0x1ce468, MulPs, 0, 3)?;
    m.spread(4, 0, 0, 0x55);
    m.sse(0x1ce472, AddSs, 4, 0)?;
    m.spread(5, 0, 0, 0xaa);
    m.mov(0, 5);
    m.sse(0x1ce480, AddSs, 0, 4)?;
    estimate(m, 0x1ce484, 0x1ce488, 4)?;
    m.load(0x1ce491, 4, m.c.esp)?;
    run(
        m,
        &[
            (0x1ce495, MulSs, 0, 4),
            (0x1ce499, MulSs, 0, 4),
            (0x1ce49d, SubSs, 1, 0),
            (0x1ce4a1, MulSs, 2, 4),
            (0x1ce4a5, MulSs, 2, 1),
        ],
    )?;
    m.spread(0, 2, 2, 0);
    m.sse(0x1ce4b0, MulPs, 0, 3)?;
    m.store(0x1ce4b3, m.c.eax.wrapping_add(0x70), 0)?;

    m.load(0x1ce4b7, 0, m.c.eax.wrapping_add(0x30))?;
    m.load(0x1ce4bb, 1, m.c.eax.wrapping_add(0x60))?;
    m.spread(2, 0, 0, 0xc9);
    m.spread(3, 1, 1, 0xd2);
    m.sse(0x1ce4cd, MulPs, 3, 2)?;
    m.spread(2, 0, 0, 0xd2);
    m.spread(0, 1, 1, 0xc9);
    run(m, &[(0x1ce4de, MulPs, 0, 2), (0x1ce4e1, SubPs, 0, 3)])?;
    m.store(0x1ce4e4, m.c.eax.wrapping_add(0x50), 0)?;
    m.leave(0x1c)
}

/// Normalise the vector at ECX by the refined reciprocal square root.
pub(super) fn normalize(_: u32, m: &mut M) -> Step {
    m.align_frame()?;
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.load(0x1d8d69, 2, m.c.ecx)?;
    m.load_ss(3, THREE)?;
    m.mov(1, 2);
    m.sse(0x1d8d77, MulPs, 1, 2)?;
    m.spread(0, 1, 1, 0x4e);
    m.sse(0x1d8d81, AddPs, 0, 1)?;
    m.spread(1, 0, 0, 0xb1);
    m.sse(0x1d8d8b, AddPs, 0, 1)?;
    estimate(m, 0x1d8d8e, 0x1d8d92, 1)?;
    m.load(0x1d8d9b, 1, m.c.esp)?;
    run(
        m,
        &[
            (0x1d8d9f, MulSs, 0, 1),
            (0x1d8da3, MulSs, 0, 1),
            (0x1d8da7, SubSs, 3, 0),
        ],
    )?;
    m.load_ss(0, HALF)?;
    run(m, &[(0x1d8db3, MulSs, 0, 1), (0x1d8db7, MulSs, 0, 3)])?;
    m.spread(1, 0, 0, 0);
    m.sse(0x1d8dc2, MulPs, 1, 2)?;
    m.store(0x1d8dc5, m.c.ecx, 1)?;
    m.leave(0)
}
