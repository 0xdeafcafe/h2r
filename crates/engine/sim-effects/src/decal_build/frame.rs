//! The projection a link clips against, and the small kernels the clip and
//! the gather share (docs/engine/sim-effects/decal-builder-port.md, "The 18
//! functions"):
//!
//! | Rust | Retail | What |
//! |---|---|---|
//! | [`frame_build`] | `0x17d9a0` | the frame's plane, axis, sign, 2D corners, edges and inverse determinant from a basis and four extents |
//! | [`frame_build_own`] | `0x17fcb9` (setup's last call) | [`frame_build`] on the frame's own `basis_in` and `extents_in` |
//! | [`dominant_axis`] | `0x120850` (absorbed) | the axis of a vec3's largest magnitude |
//! | [`plane_point`] | `0x120790` | a 2D point lifted back onto a plane along the dominant axis |
//! | [`angle_between`] | `0x11cf50` (absorbed) | the angle between two unit vectors, through the CRT's `acos` |
//! | [`clamped_acos`] | the tail of `0x11cf50`, inlined twice in gather | `acos` of a dot held to `[-1, 1]` |
//! | [`surface_plane`] | `COLLISION_PLANE_FETCH` `0x14a300`, inlined in gather | a surface's plane, negated when the surface is flipped |
//! | [`surface_plane_reach`] | `0x17d900` | the least distance from a surface's vertices to a plane |
//!
//! Floats follow the lifted operand order: `dest op src` on
//! [`sim_core::det::Fp`], x87 sequences on [`sim_core::det::X87`] with the
//! compare reading what retail's `fcomip` reads.

use level_geo::SurfaceId;
use sim_core::det::St;

use super::{Basis, DecalWorld, Fpu, Frame, SurfaceInfo, above, below, tuning};

/// The projection rows at `0x440b94`: row `2 * axis + sign` holds the two
/// world axes a point on a plane becomes in 2D, then the axis itself.
pub const PROJECTION: [[usize; 3]; 6] = [[2, 1, 0], [1, 2, 0], [0, 2, 1], [2, 0, 1], [1, 0, 2], [0, 1, 2]];

/// The row for a frame's (or a plane's) axis and sign.
pub fn projection(axis: u16, sign: u8) -> [usize; 3] {
    PROJECTION[(2 * usize::from(axis) + usize::from(sign)) % PROJECTION.len()]
}

/// A 3D point's two in-plane coordinates for an axis and sign.
pub fn project(p: [u32; 3], axis: u16, sign: u8) -> [u32; 2] {
    let r = projection(axis, sign);
    [p[r[0]], p[r[1]]]
}

/// `0x120850`: the axis of the largest magnitude. Each magnitude is
/// `fabs` stored to `f32`; z wins ties with y and x, y wins ties with x.
/// The first compare is the x87's (`fcomip`), the others SSE's.
pub fn dominant_axis(fpu: &mut Fpu, v: [u32; 3]) -> u16 {
    let x = &fpu.x87;
    let ax = x.store32(x.abs(x.load32(v[0])));
    let ay = x.store32(x.abs(x.load32(v[1])));
    let az = x.store32(x.abs(x.load32(v[2])));
    let z_below_y = below(x.compare(x.load32(az), x.load32(ay), false));
    let s = &mut fpu.sse;
    if !z_below_y && !below(s.comiss(az, ax)) {
        return 2;
    }
    if !below(s.comiss(ay, ax)) { 1 } else { 0 }
}

/// `FRAME_BUILD` (`0x17d9a0`): writes [`Frame::basis`] to
/// [`Frame::inv_det`] (the frame's first `0x8c` bytes) and nothing else.
/// The plane is the basis's up and its dot with the position; the corners
/// are `(left, top)`, `(right, top)`, `(right, bottom)`, `(left, bottom)` of
/// the extents along forward and left, in the plane's projection.
pub fn frame_build(fpu: &mut Fpu, basis: &Basis, extents: [u32; 4], frame: &mut Frame) {
    frame.basis = *basis;
    frame.extents = extents;
    let n = basis.up;
    let p = basis.position;
    let d = {
        let s = &mut fpu.sse;
        let a = s.mul(n[2], p[2]);
        let b = s.mul(n[1], p[1]);
        let a = s.add(a, b);
        let b = s.mul(n[0], p[0]);
        s.add(a, b)
    };
    frame.plane = [n[0], n[1], n[2], d];
    let axis = dominant_axis(fpu, n);
    frame.axis = axis;
    frame.sign = u8::from(above(fpu.sse.comiss(n[usize::from(axis)], tuning::ZERO)));
    let (f, l, o) = (basis.forward, basis.left, basis.position);
    let [e0, e1, e2, e3] = extents;
    let s = &mut fpu.sse;
    // Each corner's three sums in the lifted operand order (`0x17da3c`,
    // `0x17dad3`, `0x17db6b`, `0x17dc09`).
    let c0 = {
        let a = s.mul(f[0], e0);
        let b = s.mul(e2, l[0]);
        let x = s.add(a, b);
        let x = s.add(x, o[0]);
        let b = s.mul(f[1], e0);
        let a = s.mul(l[1], e2);
        let y = s.add(a, b);
        let y = s.add(y, o[1]);
        let b = s.mul(e0, f[2]);
        let a = s.mul(e2, l[2]);
        let z = s.add(a, b);
        let z = s.add(z, o[2]);
        [x, y, z]
    };
    let c1 = {
        let a = s.mul(e2, l[0]);
        let b = s.mul(e1, f[0]);
        let x = s.add(a, b);
        let x = s.add(x, o[0]);
        let b = s.mul(l[1], e2);
        let a = s.mul(f[1], e1);
        let y = s.add(a, b);
        let y = s.add(y, o[1]);
        let b = s.mul(e1, f[2]);
        let a = s.mul(e2, l[2]);
        let z = s.add(a, b);
        let z = s.add(z, o[2]);
        [x, y, z]
    };
    let c2 = {
        let a = s.mul(e1, f[0]);
        let b = s.mul(l[0], e3);
        let x = s.add(a, b);
        let x = s.add(x, o[0]);
        let b = s.mul(l[1], e3);
        let a = s.mul(f[1], e1);
        let y = s.add(a, b);
        let y = s.add(y, o[1]);
        let a = s.mul(e1, f[2]);
        let b = s.mul(e3, l[2]);
        let z = s.add(a, b);
        let z = s.add(z, o[2]);
        [x, y, z]
    };
    let c3 = {
        let a = s.mul(f[0], e0);
        let b = s.mul(l[0], e3);
        let x = s.add(a, b);
        let x = s.add(x, o[0]);
        let b = s.mul(f[1], e0);
        let a = s.mul(l[1], e3);
        let y = s.add(a, b);
        let y = s.add(y, o[1]);
        let b = s.mul(e0, f[2]);
        let a = s.mul(e3, l[2]);
        let z = s.add(a, b);
        let z = s.add(z, o[2]);
        [x, y, z]
    };
    let sign = frame.sign;
    frame.corners = [project(c0, axis, sign), project(c1, axis, sign), project(c2, axis, sign), project(c3, axis, sign)];
    let [k0, k1, _, k3] = frame.corners;
    frame.edge_a = [s.sub(k1[0], k0[0]), s.sub(k1[1], k0[1])];
    frame.edge_b = [s.sub(k3[0], k0[0]), s.sub(k3[1], k0[1])];
    let [ax, ay] = frame.edge_a;
    let [bx, by] = frame.edge_b;
    let len = |s: &mut sim_core::det::Fp, x: u32, y: u32| {
        let a = s.mul(x, x);
        let b = s.mul(y, y);
        s.add(a, b)
    };
    let la = len(s, ax, ay);
    frame.inv_det = tuning::ZERO;
    if !above(s.comiss(la, tuning::CLOSE)) {
        return;
    }
    let lb = len(s, bx, by);
    if !above(s.comiss(lb, tuning::CLOSE)) {
        return;
    }
    let t = s.mul(ay, bx);
    let det = s.mul(by, ax);
    let det = s.sub(det, t);
    frame.inv_det = s.div(tuning::UNIT, det);
}

/// Setup's last step (`0x17fcb9`): [`frame_build`] from the frame's own
/// [`Frame::basis_in`] and [`Frame::extents_in`]. `add_chain` runs it after
/// [`super::setup::setup`] returns `Ok`.
pub fn frame_build_own(fpu: &mut Fpu, frame: &mut Frame) {
    let basis = frame.basis_in;
    let extents = frame.extents_in;
    frame_build(fpu, &basis, extents, frame);
}

/// `0x120790`: the 3D point on `plane` whose two in-plane coordinates for
/// `axis` and `sign` are `point`. The axis coordinate is
/// `(d - a u - b v) / n[axis]`, or 0 when `|n[axis]|` is below
/// [`tuning::CLOSE`].
pub fn plane_point(fpu: &mut Fpu, point: [u32; 2], plane: [u32; 4], axis: u16, sign: u8) -> [u32; 3] {
    let [r0, r1, k] = projection(axis, sign);
    let mut out = [tuning::ZERO; 3];
    out[r0] = point[0];
    out[r1] = point[1];
    let x = &fpu.x87;
    if above(x.compare(x.load32(tuning::CLOSE), x.abs(x.load32(plane[k])), false)) {
        out[k] = tuning::ZERO;
        return out;
    }
    let s = &mut fpu.sse;
    let t = s.mul(plane[r0], point[0]);
    let a = s.sub(plane[3], t);
    let t = s.mul(plane[r1], point[1]);
    let a = s.sub(a, t);
    out[k] = s.div(a, plane[k]);
    out
}

/// `acos` (`0x322bd8`) of `dot` held to `[-1, 1]` by the compares of
/// `0x11cf90..0x11cfda`, left on the x87 stack: a NaN passes through.
pub fn clamped_acos(fpu: &mut Fpu, dot: u32) -> St {
    let s = &mut fpu.sse;
    let c = if above(s.comiss(tuning::NEG_UNIT, dot)) {
        tuning::NEG_UNIT
    } else if above(s.comiss(dot, tuning::UNIT)) {
        tuning::UNIT
    } else {
        dot
    };
    let x = &fpu.x87;
    x.acos(x.load32(c))
}

/// `0x11cf50` (`ecx` = `a`, `eax` = `b`): 0 when the two are bit-equal,
/// else `acos` of `a.z b.z + a.y b.y + a.x b.x` held to `[-1, 1]`, stored
/// to `f32`.
pub fn angle_between(fpu: &mut Fpu, a: [u32; 3], b: [u32; 3]) -> u32 {
    if a == b {
        return tuning::ZERO;
    }
    let s = &mut fpu.sse;
    let d = s.mul(a[2], b[2]);
    let t = s.mul(a[1], b[1]);
    let d = s.add(d, t);
    let t = s.mul(a[0], b[0]);
    let d = s.add(d, t);
    let r = clamped_acos(fpu, d);
    fpu.x87.store32(r)
}

/// `COLLISION_PLANE_FETCH` (`0x14a300`), and its copy inlined in gather: a
/// surface's plane, each of the four `0.0 - x` (`subss` from zero) when the
/// surface is flipped. `None` when the plane id does not resolve.
pub fn surface_plane<W: DecalWorld + ?Sized>(world: &W, fpu: &mut Fpu, surface: &SurfaceInfo) -> Option<[u32; 4]> {
    let p = world.plane(surface.plane)?;
    if !surface.flipped {
        return Some(p);
    }
    let s = &mut fpu.sse;
    Some([s.sub(tuning::ZERO, p[0]), s.sub(tuning::ZERO, p[1]), s.sub(tuning::ZERO, p[2]), s.sub(tuning::ZERO, p[3])])
}

/// `0x17d900`: the least `|v . n - d|` over the surface's vertices in its
/// ring's order, each on the x87 (`(v.z c + v.y b) + v.x a - d`, `fabs`,
/// stored to `f32`) and kept when not above the least so far, which starts
/// at [`tuning::FAR`]. A ring that does not resolve is a gap and answers
/// [`tuning::FAR`], which no reach test passes.
pub fn surface_plane_reach<W: DecalWorld + ?Sized>(world: &W, fpu: &mut Fpu, surface: SurfaceId, plane: [u32; 4]) -> u32 {
    let mut ring = Vec::new();
    if !world.surface_vertices(surface, &mut ring) {
        return logging::gap!(tuning::FAR, "decal clip: surface {}'s edge ring does not resolve (0x17d900 walks it)", surface.get());
    }
    let x = &fpu.x87;
    let mut best = tuning::FAR;
    for v in ring {
        let Some(p) = world.vertex(v) else {
            return logging::gap!(tuning::FAR, "decal clip: vertex {} of surface {} does not resolve (0x17d951 reads it)", v.get(), surface.get());
        };
        let a = x.mul(x.load32(p[2]), x.load32(plane[2]));
        let b = x.mul(x.load32(p[1]), x.load32(plane[1]));
        let a = x.add(a, b);
        let b = x.mul(x.load32(p[0]), x.load32(plane[0]));
        let a = x.add(a, b);
        let a = x.sub(a, x.load32(plane[3]));
        let dist = x.store32(x.abs(a));
        if !above(x.compare(x.load32(dist), x.load32(best), false)) {
            best = dist;
        }
    }
    best
}
