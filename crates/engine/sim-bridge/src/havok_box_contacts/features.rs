//! A contact's validation data and world point, from a cached feature id or
//! from a feature index; and the edge-edge validity test.

use super::cpu::*;

/// Rotate and translate the point at `[src]` (or already in `xmm0`) by the
/// transform at `base`, into `xmm0`.
fn transform(m: &mut M, pc: u32, base: u32, src: Option<u32>) -> Fault {
    m.load(1, base.wrapping_add(0x30))?;
    m.load(3, base.wrapping_add(0x20))?;
    if let Some(src) = src {
        m.load(0, src)?;
    }
    m.spread(2, 0, 0xaa);
    m.mulps(pc, 3, 2)?;
    m.load(2, base.wrapping_add(0x10))?;
    m.addps(pc + 10, 3, 1)?;
    m.spread(1, 0, 0x55);
    m.mulps(pc + 20, 2, 1)?;
    m.spread(1, 0, 0);
    m.load(0, base)?;
    m.mulps(pc + 34, 0, 1)?;
    m.addps(pc + 37, 0, 2)?;
    m.addps(pc + 40, 0, 3)
}

/// Multiply `xmm0` by the transpose of the columns in `xmm2`, `xmm5` and
/// `xmm3`, into `xmm1`.
fn unrotate(m: &mut M, pc: [u32; 3]) -> Fault {
    m.spread(4, 3, 0x44);
    m.mov(7, 3);
    m.mov(1, 2);
    m.shuf(1, 5, 0x44);
    m.shuf(7, 3, 0xee);
    m.shuf(2, 5, 0xee);
    m.mov(5, 1);
    m.spread(3, 0, 0x55);
    m.shuf(5, 4, 0xdd);
    m.mulps(pc[0], 5, 3)?;
    m.shuf(1, 4, 0x88);
    m.mov(3, 0);
    m.mov(6, 0);
    m.shuf(3, 0, 0);
    m.mulps(pc[1], 1, 3)?;
    m.shuf(6, 0, 0xaa);
    m.shuf(2, 7, 0x88);
    m.mulps(pc[2], 2, 6)?;
    m.addps(pc[2] + 3, 1, 5)?;
    m.addps(pc[2] + 6, 1, 2)
}

/// The id's face word, the depth sign it packs and the vertex's octant signs,
/// into `[out+0x38]`, `[out+0x30]`; leaves `edx` at the octant row.
fn id_header(m: &mut M, vertex: usize, source: u32) -> Fault {
    m.c.eax = m.arg(8)?;
    m.push(m.c.esi)?;
    m.c.esi = m.arg(0xc)?;
    m.c.edx = m.c.edx & !0xffff | u32::from(m.r16(m.c.esi)?);
    m.w16(m.c.eax.wrapping_add(0x38), m.c.edx)?;
    m.c.edx = u32::from(m.r16(m.c.esi.wrapping_add(2))?);
    m.c.edx = m.and(m.c.edx, 0xffff_ff00);
    m.c.edx = m.shl(m.c.edx, 0x14);
    m.push(m.c.edi)?;
    m.w32(m.sp(0xc), 0x3f80_0000)?;
    m.c.edi = m.r32(m.sp(0xc))?;
    m.c.edi = m.or(m.c.edi, m.c.edx);
    m.c.edx = m.c.edi;
    m.w32(m.c.eax.wrapping_add(0x30), m.c.edx)?;
    m.load(vertex, m.c.ecx.wrapping_add(source))?;
    m.c.edx = m.xor(m.c.edx, m.c.edx);
    m.c.edx = u32::from(m.r8(m.c.esi.wrapping_add(2))?);
    m.w32(m.sp(0xc), m.c.edi)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.edx = m.and(m.c.edx, 0xf0);
    m.c.edx = m.add(m.c.edx, 0x41_3610);
    Ok(())
}

/// `0x305bf0(this, out, id)`: a vertex of B against a face of A.
pub(super) fn face_a_from_id(m: &mut M, _: u32) -> Step {
    m.frame(8)?;
    m.at(0x0030_5c28);
    id_header(m, 1, 0x30)?;
    m.load(0, m.c.edx)?;
    m.mulps(0x305c46, 1, 0)?;
    m.at(0x0030_5c49);
    m.store(m.c.eax.wrapping_add(0x10), 1)?;
    m.load(0, m.c.eax.wrapping_add(0x10))?;
    let arg0 = m.c.ecx.wrapping_add(0x70);
    transform(m, 0x305c66, arg0, None)?;
    m.store(m.c.eax, 0)?;
    m.leave(8)
}

/// `0x305d40(this, out, id)`: a vertex of A against a face of B.
pub(super) fn face_b_from_id(m: &mut M, _: u32) -> Step {
    m.frame(8)?;
    m.at(0x0030_5d78);
    id_header(m, 0, 0x20)?;
    m.load(1, m.c.edx)?;
    m.mulps(0x305d96, 0, 1)?;
    m.at(0x0030_5d99);
    m.store(m.c.eax, 0)?;
    let t = m.c.ecx;
    m.load(3, t.wrapping_add(0x90))?;
    m.load(1, t.wrapping_add(0xa0))?;
    m.load(2, t.wrapping_add(0x70))?;
    m.load(5, t.wrapping_add(0x80))?;
    m.subps(0x305db5, 0, 1)?;
    unrotate(m, [0x305ddf, 0x305df0, 0x305dfb])?;
    m.store(m.c.eax.wrapping_add(0x10), 1)?;
    m.leave(8)
}

/// The shared head of the two face contact points: the face index to the
/// manifold, `eax` the face and `esi` the result, `edx` the owning body.
fn point_head(m: &mut M, body: u32) -> Fault {
    m.frame(8)?;
    m.c.edx = m.arg(0xc)?;
    m.c.eax = u32::from(m.r16(m.c.edx)?);
    m.c.edx = m.c.edx & !0xffff | u32::from(m.r16(m.c.edx.wrapping_add(4))?);
    m.push(m.c.esi)?;
    m.c.esi = m.arg(8)?;
    m.w16(m.c.esi.wrapping_add(0x20), m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(body))?;
    Ok(())
}

/// `0x305e10`'s tail: the other body's face normal, scaled by the depth.
fn point_tail(m: &mut M) -> Step {
    m.load_ss(0, m.sp(0xc))?;
    m.c.eax = m.shl(m.c.eax, 4);
    m.at(0x0030_5e86);
    m.load(1, m.c.eax.wrapping_add(m.c.edx))?;
    m.c.eax = m.add(m.c.eax, m.c.edx);
    m.spread(2, 0, 0);
    m.mulps(0x305e93, 2, 1)?;
    m.store(m.c.esi.wrapping_add(0x10), 2)?;
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x34))?;
    m.c.edi = m.pop()?;
    m.w32(m.c.esi.wrapping_add(0xc), m.c.eax)?;
    m.c.esi = m.pop()?;
    m.leave(0xc)
}

/// `0x305ca0(this, out, ids, data)`.
pub(super) fn face_a_point(m: &mut M, _: u32) -> Step {
    point_head(m, 0x18)?;
    let body = m.c.edx;
    m.at(0x0030_5cbe);
    m.load(1, body.wrapping_add(0x30))?;
    m.load(3, body.wrapping_add(0x20))?;
    m.push(m.c.edi)?;
    m.c.edi = m.arg(0x10)?;
    m.at(0x0030_5cca);
    m.load(0, m.c.edi.wrapping_add(0x10))?;
    m.spread(2, 0, 0xaa);
    m.mulps(0x305cd5, 3, 2)?;
    m.load(2, body.wrapping_add(0x10))?;
    m.addps(0x305cdc, 3, 1)?;
    m.spread(1, 0, 0x55);
    m.mulps(0x305ce6, 2, 1)?;
    m.spread(1, 0, 0);
    m.load(0, body)?;
    m.mulps(0x305cf3, 0, 1)?;
    m.addps(0x305cf6, 0, 2)?;
    m.addps(0x305cf9, 0, 3)?;
    m.at(0x0030_5cfc);
    m.store(m.c.esi, 0)?;
    m.fld((0x305cff, 0x147), m.c.edi.wrapping_add(0x30))?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(0x14))?;
    m.fchs((0x305d05, 0x1e0))?;
    m.c.eax = m.shl(m.c.eax, 4);
    m.fstp((0x305d0a, 0x15c), m.sp(0xc))?;
    m.load_ss(0, m.sp(0xc))?;
    m.at(0x0030_5d14);
    m.load(1, m.c.eax.wrapping_add(m.c.edx))?;
    m.c.eax = m.add(m.c.eax, m.c.edx);
    m.spread(2, 0, 0);
    m.mulps(0x305d21, 2, 1)?;
    m.store(m.c.esi.wrapping_add(0x10), 2)?;
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x34))?;
    m.c.edi = m.pop()?;
    m.w32(m.c.esi.wrapping_add(0xc), m.c.eax)?;
    m.c.esi = m.pop()?;
    m.leave(0xc)
}

/// `0x305e10(this, out, ids, data)`.
pub(super) fn face_b_point(m: &mut M, _: u32) -> Step {
    point_head(m, 0x14)?;
    let body = m.c.edx;
    m.at(0x0030_5e2e);
    m.load(1, body.wrapping_add(0x30))?;
    m.load(3, body.wrapping_add(0x20))?;
    m.push(m.c.edi)?;
    m.c.edi = m.arg(0x10)?;
    m.at(0x0030_5e3a);
    m.load(0, m.c.edi)?;
    m.spread(2, 0, 0xaa);
    m.mulps(0x305e44, 3, 2)?;
    m.load(2, body.wrapping_add(0x10))?;
    m.addps(0x305e4b, 3, 1)?;
    m.spread(1, 0, 0x55);
    m.mulps(0x305e55, 2, 1)?;
    m.spread(1, 0, 0);
    m.load(0, body)?;
    m.mulps(0x305e62, 0, 1)?;
    m.addps(0x305e65, 0, 2)?;
    m.addps(0x305e68, 0, 3)?;
    m.at(0x0030_5e6b);
    m.store(m.c.esi, 0)?;
    m.fld((0x305e6e, 0x147), m.c.edi.wrapping_add(0x30))?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(0x18))?;
    m.fchs((0x305e74, 0x1e0))?;
    m.c.eax = m.sub(m.c.eax, 3);
    m.fstp((0x305e79, 0x15c), m.sp(0xc))?;
    point_tail(m)
}

/// `0x305eb0(this, out, ids, data)`: an edge-edge contact point.
pub(super) fn edge_point(m: &mut M, _: u32) -> Step {
    m.frame(0xc)?;
    m.c.eax = m.arg(0xc)?;
    m.c.eax = m.c.eax & !0xffff | u32::from(m.r16(m.c.eax.wrapping_add(4))?);
    m.c.edx = m.arg(8)?;
    m.w16(m.c.edx.wrapping_add(0x20), m.c.eax)?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0x14))?;
    let body = m.c.eax;
    m.at(0x0030_5eca);
    m.load(1, body.wrapping_add(0x30))?;
    m.load(3, body.wrapping_add(0x20))?;
    m.push(m.c.esi)?;
    m.c.esi = m.arg(0x10)?;
    m.at(0x0030_5ed6);
    m.load(0, m.c.esi)?;
    m.spread(2, 0, 0xaa);
    m.mulps(0x305ee0, 3, 2)?;
    m.load(2, body.wrapping_add(0x10))?;
    m.addps(0x305ee7, 3, 1)?;
    m.spread(1, 0, 0x55);
    m.mulps(0x305ef1, 2, 1)?;
    m.spread(1, 0, 0);
    m.load(0, body)?;
    m.mulps(0x305efe, 0, 1)?;
    m.addps(0x305f01, 0, 2)?;
    m.addps(0x305f04, 0, 3)?;
    m.at(0x0030_5f07);
    m.store(m.c.edx, 0)?;
    m.load(0, m.c.esi.wrapping_add(0x20))?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0x14))?;
    let body = m.c.eax;
    m.load(2, body.wrapping_add(0x20))?;
    m.load(3, body.wrapping_add(0x10))?;
    m.spread(1, 0, 0xaa);
    m.mulps(0x305f20, 2, 1)?;
    m.spread(1, 0, 0x55);
    m.mulps(0x305f2a, 3, 1)?;
    m.spread(1, 0, 0);
    m.load(0, body)?;
    m.mulps(0x305f37, 0, 1)?;
    m.addps(0x305f3a, 0, 3)?;
    m.addps(0x305f3d, 0, 2)?;
    m.store(m.c.edx.wrapping_add(0x10), 0)?;
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x34))?;
    m.w32(m.c.edx.wrapping_add(0xc), m.c.ecx)?;
    m.c.esi = m.pop()?;
    m.leave(0xc)
}

/// `0x306400(this)`: the relative rotation and translation of the two boxes.
pub(super) fn init_work(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0x14))?;
    let a = m.c.eax;
    m.at(0x0030_6403);
    m.load(2, a.wrapping_add(0x20))?;
    m.load(1, a)?;
    m.load(3, a.wrapping_add(0x10))?;
    m.mov(0, 1);
    m.shuf(0, 3, 0x44);
    m.shuf(1, 3, 0xee);
    m.spread(3, 2, 0x44);
    m.push(m.c.esi)?;
    m.c.esi = m.r32(m.c.ecx.wrapping_add(0x18))?;
    m.mov(4, 0);
    m.shuf(4, 3, 0x88);
    m.shuf(0, 3, 0xdd);
    m.mov(3, 2);
    m.push(m.c.edi)?;
    m.shuf(3, 2, 0xee);
    m.c.edi = m.c.ecx.wrapping_add(0x70);
    m.shuf(1, 3, 0x88);
    m.c.edx = m.c.edi;
    m.mov(2, 1);
    m.c.eax = 4;
    loop {
        m.at(0x0030_6450);
        m.load(1, m.c.esi)?;
        m.spread(3, 1, 0xaa);
        m.mov(5, 2);
        m.mulps(0x30645d, 5, 3)?;
        m.spread(3, 1, 0x55);
        m.mov(6, 0);
        m.mulps(0x30646a, 6, 3)?;
        m.spread(3, 1, 0);
        m.mov(1, 4);
        m.mulps(0x306477, 1, 3)?;
        m.addps(0x30647a, 1, 6)?;
        m.addps(0x30647d, 1, 5)?;
        m.at(0x0030_6480);
        m.store(m.c.edx, 1)?;
        m.c.edx = m.add(m.c.edx, 0x10);
        m.c.esi = m.add(m.c.esi, 0x10);
        m.c.eax = m.dec(m.c.eax);
        if m.zf() {
            break;
        }
    }
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0x14))?;
    let a = m.c.eax;
    let t = m.c.ecx;
    m.load(3, a.wrapping_add(0x20))?;
    m.load(1, a.wrapping_add(0x30))?;
    m.load(2, a)?;
    m.load(5, a.wrapping_add(0x10))?;
    m.spread(4, 3, 0x44);
    m.spread(7, 3, 0xee);
    m.mov(0, 2);
    m.shuf(0, 5, 0x44);
    m.shuf(2, 5, 0xee);
    m.mov(5, 0);
    m.shuf(0, 4, 0x88);
    m.shuf(5, 4, 0xdd);
    m.spread(3, 1, 0x55);
    m.mulps(0x3064c9, 5, 3)?;
    m.spread(6, 1, 0xaa);
    m.shuf(2, 7, 0x88);
    m.spread(3, 1, 0);
    m.load(1, t.wrapping_add(0xa0))?;
    m.mulps(0x3064e5, 0, 3)?;
    m.addps(0x3064e8, 0, 5)?;
    m.store(t.wrapping_add(0xb0), 1)?;
    m.load(1, t.wrapping_add(0xb0))?;
    m.mulps(0x3064f9, 2, 6)?;
    m.addps(0x3064fc, 0, 2)?;
    m.subps(0x3064ff, 1, 0)?;
    m.store(t.wrapping_add(0xb0), 1)?;
    m.load(0, t.wrapping_add(0xb0))?;
    m.store(t.wrapping_add(0xa0), 0)?;
    m.load(3, m.c.edi.wrapping_add(0x20))?;
    m.load(1, t.wrapping_add(0xb0))?;
    m.load(2, m.c.edi)?;
    m.load(5, m.c.edi.wrapping_add(0x10))?;
    m.spread(4, 3, 0x44);
    m.mov(7, 3);
    m.mov(0, 2);
    m.shuf(0, 5, 0x44);
    m.shuf(7, 3, 0xee);
    m.shuf(2, 5, 0xee);
    m.mov(5, 0);
    m.spread(3, 1, 0x55);
    m.shuf(5, 4, 0xdd);
    m.mulps(0x306550, 5, 3)?;
    m.shuf(0, 4, 0x88);
    m.mov(3, 1);
    m.mov(6, 1);
    m.shuf(3, 1, 0);
    m.mulps(0x306561, 0, 3)?;
    m.shuf(6, 1, 0xaa);
    m.shuf(2, 7, 0x88);
    m.mulps(0x30656c, 2, 6)?;
    m.addps(0x30656f, 0, 5)?;
    m.c.edi = m.pop()?;
    m.addps(0x306573, 0, 2)?;
    m.store(t.wrapping_add(0xc0), 0)?;
    m.c.esi = m.pop()?;
    m.ret(0)
}

/// Spread the dword at `[esp+offset]`, after storing `bits` there.
fn constant(m: &mut M, r: usize, offset: u32, bits: u32) -> Fault {
    m.w32(m.sp(offset), bits)?;
    m.load_ss(r, m.sp(offset))
}

/// `0x306b90(this, out, index)`: a face of A against B's deepest vertex.
pub(super) fn face_a_from_index(m: &mut M, _: u32) -> Step {
    m.frame(0x30)?;
    let t = m.c.ecx;
    m.c.eax = m.arg(0xc)?;
    m.c.edx = m.arg(8)?;
    let (i, out) = (m.c.eax.wrapping_mul(4), m.c.edx);
    m.w16(out.wrapping_add(0x38), m.c.eax)?;
    m.fld((0x306ba3, 0x144), t.wrapping_add(i).wrapping_add(0x70))?;
    m.fstp((0x306ba7, 0x15c), m.sp(0x20))?;
    m.w32(m.sp(0x2c), 0)?;
    m.fld((0x306bb3, 0x184), t.wrapping_add(i).wrapping_add(0x80))?;
    m.fstp((0x306bba, 0x15c), m.sp(0x24))?;
    m.fld((0x306bbe, 0x184), t.wrapping_add(i).wrapping_add(0x90))?;
    m.fstp((0x306bc5, 0x15c), m.sp(0x28))?;
    m.fld((0x306bc9, 0x184), t.wrapping_add(i).wrapping_add(0xb0))?;
    m.fcom((0x306bd0, 0x01d), 0x0045_dbd8, 1)?;
    m.status(5);
    if !m.pf() {
        m.w32(out.wrapping_add(0x30), 0xbf80_0000)?;
        m.at(0x0030_6be4);
        m.load(0, t.wrapping_add(0x30))?;
        m.at(0x0030_6be8);
        m.store(out.wrapping_add(0x10), 0)?;
    } else {
        m.w32(out.wrapping_add(0x30), 0x3f80_0000)?;
        m.load(0, SIGN)?;
        m.at(0x0030_6bfc);
        m.load(1, t.wrapping_add(0x30))?;
        m.xorps(1, m.x(0));
        m.at(0x0030_6c03);
        m.store(out.wrapping_add(0x10), 1)?;
    }
    m.c.eax = m.r32(out.wrapping_add(0x30))?;
    constant(m, 0, 0xc, 0)?;
    m.spread(2, 0, 0);
    m.mov(0, 2);
    m.load(2, t.wrapping_add(0xc0))?;
    m.cmpltps(0x306c29, 0, 2)?;
    m.mov(4, 0);
    constant(m, 1, 0xc, 0x3727_c5ac)?;
    for at in [0x10, 0x14, 0x18] {
        m.w32(m.sp(at), 0xb727_c5ac)?;
    }
    m.w32(m.sp(0x1c), 0)?;
    m.load(3, m.sp(0x10))?;
    m.andnps(4, m.x(3));
    m.spread(3, 1, 0);
    m.andps(0, m.x(3));
    m.orps(0, m.x(4));
    m.w32(m.sp(0xc), m.c.eax)?;
    m.load_ss(2, m.sp(0xc))?;
    m.spread(1, 2, 0);
    m.mulps(0x306c84, 1, 0)?;
    m.load(0, m.sp(0x20))?;
    m.addps(0x306c8c, 0, 1)?;
    m.load(1, SIGN)?;
    m.andps(0, m.x(1));
    m.load(1, out.wrapping_add(0x10))?;
    m.xorps(1, m.x(0));
    m.store(out.wrapping_add(0x10), 1)?;
    m.load(0, out.wrapping_add(0x10))?;
    transform(m, 0x306cbd, t.wrapping_add(0x70), None)?;
    m.store(out, 0)?;
    m.leave(8)
}

/// `0x306d00(this, out, index)`: a face of B against A's deepest vertex.
pub(super) fn face_b_from_index(m: &mut M, _: u32) -> Step {
    m.frame(0x1c)?;
    let t = m.c.ecx;
    m.c.eax = m.arg(0xc)?;
    m.c.edx = m.arg(8)?;
    let out = m.c.edx;
    m.push(m.c.esi)?;
    m.c.esi = m.c.eax.wrapping_add(3);
    m.w16(out.wrapping_add(0x38), m.c.esi)?;
    m.fld(
        (0x306d17, 0x184),
        t.wrapping_add(m.c.eax.wrapping_mul(4)).wrapping_add(0xc0),
    )?;
    m.fcom((0x306d1e, 0x01d), 0x0045_dbd8, 1)?;
    m.c.esi = m.c.eax.wrapping_add(7);
    m.c.esi = m.shl(m.c.esi, 4);
    m.at(0x0030_6d2a);
    m.load(1, m.c.esi.wrapping_add(t))?;
    m.status(5);
    if !m.pf() {
        m.w32(out.wrapping_add(0x30), 0xbf80_0000)?;
        m.load(0, SIGN)?;
        m.load(2, t.wrapping_add(0x20))?;
        m.xorps(2, m.x(0));
        m.at(0x0030_6d4a);
        m.store(out, 2)?;
    } else {
        m.w32(out.wrapping_add(0x30), 0x3f80_0000)?;
        m.load(0, t.wrapping_add(0x20))?;
        m.at(0x0030_6d5a);
        m.store(out, 0)?;
    }
    m.fld((0x306d5d, 0x142), out.wrapping_add(0x30))?;
    constant(m, 0, 0xc, 0)?;
    m.fchs((0x306d6e, 0x1e0))?;
    m.spread(3, 0, 0);
    m.mov(0, 3);
    m.load(3, t.wrapping_add(0xb0))?;
    m.cmpltps(0x306d81, 0, 3)?;
    m.mov(5, 0);
    constant(m, 2, 0xc, 0xb727_c5ac)?;
    m.fstp((0x306d96, 0x15c), m.sp(0xc))?;
    m.load_ss(3, m.sp(0xc))?;
    for at in [0x10, 0x14, 0x18] {
        m.w32(m.sp(at), 0x3727_c5ac)?;
    }
    m.w32(m.sp(0x1c), 0)?;
    m.load(4, m.sp(0x10))?;
    m.andnps(5, m.x(4));
    m.spread(4, 2, 0);
    m.andps(0, m.x(4));
    m.orps(0, m.x(5));
    m.mov(2, 0);
    m.spread(0, 3, 0);
    m.mulps(0x306ddf, 0, 2)?;
    m.load(2, SIGN)?;
    m.addps(0x306de9, 1, 0)?;
    m.load(0, out)?;
    m.andps(1, m.x(2));
    m.xorps(0, m.x(1));
    m.store(out, 0)?;
    m.load(3, t.wrapping_add(0x90))?;
    m.load(1, t.wrapping_add(0xa0))?;
    m.load(2, t.wrapping_add(0x70))?;
    m.load(5, t.wrapping_add(0x80))?;
    m.subps(0x306e11, 0, 1)?;
    unrotate(m, [0x306e3b, 0x306e4c, 0x306e57])?;
    m.store(out.wrapping_add(0x10), 1)?;
    m.c.esi = m.pop()?;
    m.leave(8)
}

/// `0x306e70(this, out)`: the separating normal of two edges, both ways.
pub(super) fn edges_from_index(m: &mut M, _: u32) -> Step {
    m.frame(0x20)?;
    let t = m.c.ecx;
    m.c.edx = m.arg(8)?;
    let out = m.c.edx;
    m.c.eax = u32::from(m.r16(out.wrapping_add(0x38))?);
    m.set_x(0, 0);
    m.store(m.sp(0x10), 0)?;
    m.w32(
        m.sp(0x10).wrapping_add(m.c.eax.wrapping_mul(4)),
        0x3f80_0000,
    )?;
    m.c.eax = u32::from(m.r16(out.wrapping_add(0x3a))?);
    m.c.eax = m.add(m.c.eax, 7);
    m.c.eax = m.shl(m.c.eax, 4);
    m.at(0x0030_6e9a);
    m.load(0, m.c.eax.wrapping_add(t))?;
    m.spread(1, 0, 0xc9);
    m.mov(2, 1);
    m.load(1, m.sp(0x10))?;
    m.spread(3, 1, 0xd2);
    m.mulps(0x306eb4, 3, 2)?;
    m.spread(2, 0, 0xd2);
    m.spread(0, 1, 0xc9);
    m.mulps(0x306ec5, 0, 2)?;
    m.load(2, t.wrapping_add(0xb0))?;
    m.subps(0x306ecf, 0, 3)?;
    m.mov(1, 0);
    m.mulps(0x306ed5, 1, 2)?;
    m.c.eax = m.sp(0xc);
    m.sum3([0x306ee6, 0x306eee], 1, 2, 3)?;
    m.store_ss(m.c.eax, 3)?;
    m.fld((0x306ef6, 0x144), m.sp(0xc))?;
    m.fcom((0x306efa, 0x01d), 0x0045_dbd8, 1)?;
    m.status(5);
    if !m.pf() {
        m.load(1, SIGN)?;
        m.xorps(0, m.x(1));
    }
    m.load(3, t.wrapping_add(0x90))?;
    m.load(2, t.wrapping_add(0x70))?;
    m.load(5, t.wrapping_add(0x80))?;
    unrotate(m, [0x306f4a, 0x306f5b, 0x306f66])?;
    m.at(0x0030_6f6f);
    m.store(out, 0)?;
    m.store(out.wrapping_add(0x10), 1)?;
    m.leave(4)
}

/// Fail the edge-edge test, popping x87 state first if `drop`.
fn not_an_edge(m: &mut M, drop: bool) -> Step {
    if drop {
        m.fdrop((0x3072d9, 0x5d8))?;
    }
    m.c.eax = m.arg(8)?;
    m.c.edi = m.pop()?;
    m.w8(m.c.eax, 0)?;
    m.c.esi = m.pop()?;
    m.leave(8)
}

/// `0x306f80(this, out, data)`: whether the two edges of `data` make a
/// contact, filling its point, normal and depth.
pub(super) fn is_valid_edge_edge(m: &mut M, _: u32) -> Step {
    m.frame(0x58)?;
    let t = m.c.ecx;
    m.at(0x0030_6f89);
    m.load(0, t.wrapping_add(0x20))?;
    m.push(m.c.esi)?;
    m.push(m.c.edi)?;
    m.c.edi = m.arg(0xc)?;
    let data = m.c.edi;
    m.c.eax = u32::from(m.r16(data.wrapping_add(0x38))?);
    m.c.edx = m.c.eax;
    m.c.eax = m.and(m.c.eax, 0xf0);
    m.c.eax = m.add(m.c.eax, 0x41_3610);
    m.load(5, m.c.eax)?;
    m.c.eax = u32::from(m.r16(data.wrapping_add(0x3a))?);
    m.c.esi = m.c.eax;
    m.c.esi = m.and(m.c.esi, 0xf);
    m.c.eax = m.and(m.c.eax, 0xf0);
    m.c.eax = m.add(m.c.eax, 0x41_3610);
    let edge_b = m.c.esi.wrapping_mul(4);
    m.fld((0x306fb8, 0x144), t.wrapping_add(edge_b).wrapping_add(0x30))?;
    m.load(1, m.c.eax)?;
    m.fdouble((0x306fbf, 0x4c0))?;
    m.load(6, t.wrapping_add(0x90))?;
    m.c.edx = m.and(m.c.edx, 0xf);
    let edge_a = m.c.edx.wrapping_mul(4);
    m.mov(2, 5);
    m.fstp((0x306fce, 0x15c), m.sp(0x2c))?;
    m.mulps(0x306fd2, 2, 0)?;
    m.load(0, t.wrapping_add(0x30))?;
    m.fld((0x306fd9, 0x144), t.wrapping_add(edge_a).wrapping_add(0x20))?;
    m.fmul((0x306fdd, 0x00d), 0x0045_df10)?;
    m.mulps(0x306fe3, 1, 0)?;
    m.load_ss(0, m.sp(0x2c))?;
    m.c.eax = m.c.esi.wrapping_add(7);
    m.fst((0x306fef, 0x154), m.sp(0x18))?;
    m.spread(4, 0, 0);
    m.mov(0, 4);
    m.c.eax = m.shl(m.c.eax, 4);
    m.load(3, m.c.eax.wrapping_add(t))?;
    m.mulps(0x307004, 0, 3)?;
    m.load(3, t.wrapping_add(0xa0))?;
    m.store(m.sp(0x40), 0)?;
    m.fmul((0x307013, 0x04c), m.sp(0x40).wrapping_add(edge_a))?;
    m.spread(4, 1, 0xaa);
    m.fstp((0x30701e, 0x15c), m.sp(0x1c))?;
    m.mulps(0x307022, 6, 4)?;
    m.fld((0x307025, 0x144), t.wrapping_add(edge_b).wrapping_add(0x30))?;
    m.load(4, t.wrapping_add(0x80))?;
    m.fld_st((0x307030, 0x1c0), 0)?;
    m.addps(0x307032, 6, 3)?;
    m.fmul_st((0x307035, 0x0c9), 1)?;
    m.spread(3, 1, 0x55);
    m.mulps(0x30703e, 4, 3)?;
    m.fmul((0x307041, 0x00d), 0x0045_dc10)?;
    m.spread(3, 1, 0);
    m.load(1, t.wrapping_add(0x70))?;
    m.fstp((0x307052, 0x15c), m.sp(0x20))?;
    m.mulps(0x307056, 1, 3)?;
    m.addps(0x307059, 1, 4)?;
    m.fdrop((0x30705c, 0x5d8))?;
    m.mov(4, 1);
    m.fld((0x307061, 0x144), m.sp(0x18))?;
    m.store(m.sp(0x30), 2)?;
    m.fmul((0x30706a, 0x04c), m.sp(0x18))?;
    m.addps(0x30706e, 4, 6)?;
    m.subps(0x307071, 4, 2)?;
    m.mov(1, 0);
    m.fmul((0x307077, 0x04c), m.sp(0x20))?;
    m.fld((0x30707b, 0x144), m.sp(0x1c))?;
    m.mulps(0x30707f, 1, 4)?;
    m.fmul((0x307082, 0x04c), m.sp(0x1c))?;
    m.spread(2, 1, 0x55);
    m.mov(3, 1);
    m.fsubp((0x307090, 0x6e9))?;
    m.addss(0x307092, 2, 1)?;
    m.shuf(3, 1, 0xaa);
    m.c.eax = m.sp(0x28);
    m.addss(0x30709e, 3, 2)?;
    m.fabs((0x3070a2, 0x1e1))?;
    m.store(m.sp(0x50), 4)?;
    m.store_ss(m.c.eax, 3)?;
    m.fstp((0x3070ad, 0x15c), m.sp(0x24))?;
    m.fld((0x3070b1, 0x144), m.sp(0x18))?;
    m.fmul((0x3070b5, 0x04c), m.sp(0x50).wrapping_add(edge_a))?;
    m.fmul((0x3070b9, 0x04c), m.sp(0x20))?;
    m.fld((0x3070bd, 0x144), m.sp(0x28))?;
    m.fmul((0x3070c1, 0x04c), m.sp(0x1c))?;
    m.fsubp((0x3070c5, 0x6e9))?;
    m.fstp((0x3070c7, 0x15c), m.sp(0x14))?;
    m.fld((0x3070cb, 0x105), 0x0046_1f10)?;
    m.fmul((0x3070d1, 0x04c), m.sp(0x24))?;
    m.fcom((0x3070d5, 0x05c), m.sp(0x14), 1)?;
    m.status(1);
    if m.zf() {
        return not_an_edge(m, false);
    }
    m.fld((0x3070e4, 0x105), 0x0045_dbc0)?;
    m.fsub((0x3070ea, 0x025), 0x0046_1f10)?;
    m.fst((0x3070f0, 0x154), m.sp(0x2c))?;
    m.fmul((0x3070f4, 0x04c), m.sp(0x24))?;
    m.fcom((0x3070f8, 0x05c), m.sp(0x14), 1)?;
    m.status(0x41);
    if !m.pf() {
        return not_an_edge(m, false);
    }
    m.fld((0x307107, 0x144), m.sp(0x14))?;
    m.fdiv((0x30710b, 0x074), m.sp(0x24))?;
    m.fst((0x30710f, 0x154), m.sp(0x14))?;
    m.fmul((0x307113, 0x04c), m.sp(0x1c))?;
    m.fsub((0x307117, 0x064), m.sp(0x28))?;
    m.fld((0x30711b, 0x105), 0x0046_1f10)?;
    m.fmul((0x307121, 0x04c), m.sp(0x20))?;
    m.fld_st((0x307125, 0x1c1), 1)?;
    m.fcompp((0x307127, 0x6d9))?;
    m.status(0x41);
    if !m.pf() {
        return not_an_edge(m, true);
    }
    m.fld((0x307134, 0x144), m.sp(0x2c))?;
    m.fmul((0x307138, 0x04c), m.sp(0x20))?;
    m.fxch((0x30713c, 0x1c9))?;
    m.fcompp((0x30713e, 0x6d9))?;
    m.status(1);
    if m.zf() {
        return not_an_edge(m, false);
    }
    m.fld((0x30714b, 0x144), m.sp(0x14))?;
    m.set_x(1, 0);
    m.fmul((0x307152, 0x04c), m.sp(0x18))?;
    m.store(m.sp(0x40), 1)?;
    m.spread(1, 0, 0xc9);
    m.fadd((0x307162, 0x044), m.sp(0x30).wrapping_add(edge_a))?;
    m.mov(2, 1);
    constant(m, 6, 0x2c, 0x4040_0000)?;
    m.fstp((0x307177, 0x15c), m.sp(0x30).wrapping_add(edge_a))?;
    m.w32(m.sp(0x2c), 0x3f00_0000)?;
    m.fld((0x307183, 0x144), m.sp(0x18))?;
    m.fmul((0x307187, 0x00d), 0x0045_dbbc)?;
    m.fstp((0x30718d, 0x15c), m.sp(0x40).wrapping_add(edge_a))?;
    m.load(1, m.sp(0x40))?;
    m.spread(3, 1, 0xd2);
    m.mulps(0x30719d, 3, 2)?;
    m.spread(2, 0, 0xd2);
    m.spread(0, 1, 0xc9);
    m.mov(1, 0);
    m.mulps(0x3071b1, 1, 2)?;
    m.subps(0x3071b4, 1, 3)?;
    m.mov(0, 1);
    m.mulps(0x3071ba, 0, 1)?;
    m.spread(2, 0, 0x55);
    m.addss(0x3071c4, 2, 0)?;
    m.spread(3, 0, 0xaa);
    m.mov(0, 3);
    m.addss(0x3071d2, 0, 2)?;
    // One Newton step on the reciprocal square root.
    m.store(m.sp(0x40), 0)?;
    m.rsqrtss(2, 0);
    m.store_ss(m.sp(0x40), 2)?;
    m.load(2, m.sp(0x40))?;
    m.mov(3, 0);
    m.mulss(0x3071ed, 3, 2)?;
    m.mulss(0x3071f1, 3, 2)?;
    m.subss(0x3071f5, 6, 3)?;
    m.load_ss(3, m.sp(0x2c))?;
    m.mulss(0x3071ff, 3, 2)?;
    m.mov(2, 3);
    m.mulss(0x307206, 2, 6)?;
    m.shuf(2, 2, 0);
    m.c.edx = m.sp(0x2c);
    m.mulss(0x307212, 0, 2)?;
    m.store_ss(m.c.edx, 0)?;
    m.fld((0x30721a, 0x144), m.sp(0x2c))?;
    m.fcom((0x30721e, 0x059), t.wrapping_add(0x64), 1)?;
    m.mov(3, 2);
    m.mulps(0x307224, 3, 1)?;
    m.status(5);
    if !m.pf() {
        return not_an_edge(m, false);
    }
    m.mov(0, 3);
    m.mulps(0x307235, 0, 5)?;
    m.c.eax = m.sp(0x2c);
    m.sum3([0x307246, 0x30724e], 0, 1, 2)?;
    m.store_ss(m.c.eax, 2)?;
    m.fld((0x307256, 0x144), m.sp(0x2c))?;
    m.fcom((0x30725a, 0x01d), 0x0045_dbd8, 1)?;
    m.status(5);
    if !m.pf() {
        m.load(0, SIGN)?;
        m.xorps(3, m.x(0));
    }
    m.mov(0, 3);
    m.mulps(0x307274, 0, 4)?;
    m.spread(1, 0, 0x55);
    m.mov(2, 0);
    m.addss(0x307281, 1, 0)?;
    m.shuf(2, 0, 0xaa);
    m.mov(0, 2);
    m.c.edx = m.sp(0x2c);
    m.addss(0x307290, 0, 1)?;
    m.store_ss(m.c.edx, 0)?;
    m.fld((0x307298, 0x144), m.sp(0x2c))?;
    m.fcom((0x30729c, 0x059), t.wrapping_add(0x60), 1)?;
    m.status(0x41);
    if m.zf() {
        return not_an_edge(m, false);
    }
    m.load(1, m.sp(0x30))?;
    m.c.eax = m.sp(0x2c);
    m.at(0x0030_72af);
    m.store(data, 1)?;
    m.load(1, SIGN)?;
    m.store_ss(m.c.eax, 0)?;
    m.c.ecx = m.r32(m.sp(0x2c))?;
    m.c.eax = m.arg(8)?;
    m.xorps(3, m.x(1));
    m.store(data.wrapping_add(0x20), 3)?;
    m.w32(data.wrapping_add(0x34), m.c.ecx)?;
    m.w8(m.c.eax, 1)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.leave(8)
}
