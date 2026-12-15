//! Gather (`0x17fd20`, docs/engine/sim-effects/decal-builder-port.md, "The
//! 18 functions"): every surface a link's decal lands on, clipped into the
//! work list. In retail order:
//!
//! 1. The work list is emptied, and the seed surface clipped with
//!    neighbours queued ([`clip_surface`] with lists). Every surface queued
//!    is clipped in turn, in the order it was reached, until the list runs
//!    out.
//! 2. For a kind that [`DecalKind::bends`], the bend list (surfaces too
//!    steep or too far to clip) is taken in groups: its first surface left,
//!    with every later one within [`DecalKind::clip_angle`] of it and each
//!    within reach of the other's plane.
//! 3. For each group, the edge of its surfaces nearest the frame's plane
//!    (its two vertices' distances, least then greatest, no worse than the
//!    best so far; ties go to the later) is the hinge. The frame's basis is
//!    turned about it by the angle between the hinge surface and the frame,
//!    the frame is rebuilt from the turned basis, the frame's normal range
//!    is widened by the turned normal, and each surface of the group is
//!    clipped against the bent frame with nothing queued. A hinge shorter
//!    than [`tuning::CLOSE`] leaves the frame as it was.

use level_geo::SurfaceId;
use sim_core::det::St;

use super::clip::{ClipArgs, DecalKind, SurfaceLists, clip_surface, tuning};
use super::frame::{clamped_acos, frame_build, surface_plane, surface_plane_reach};
use super::{Basis, ClipScratch, DecalTag, DecalWorld, Fpu, Frame, WorkList, above, below};
use crate::decals::DecalLimits;

/// What gather needs of the link besides the world and the float state.
pub struct GatherArgs<'a> {
    /// The link's tag: gather reads its type (`+2`), the kind.
    pub tag: &'a DecalTag,
    /// The placement's surface (`+0x50`), where the flood starts.
    pub seed: SurfaceId,
}

/// `DECAL_GATHER` (`0x17fd20`): see the module's steps. Reads the frame's
/// projection, [`Frame::basis_in`], [`Frame::extents_in`] and
/// [`Frame::radius`]; writes [`Frame::normal_range`] and the work list.
#[allow(clippy::too_many_arguments)]
pub fn gather<W: DecalWorld + ?Sized>(
    world: &W,
    fpu: &mut Fpu,
    args: &GatherArgs<'_>,
    frame: &mut Frame,
    soup: &mut WorkList,
    scratch: &mut ClipScratch,
    limits: &DecalLimits,
) {
    soup.clear();
    let Some(kind) = DecalKind::of(args.tag.kind) else {
        return logging::gap!((), "decal gather: type {} is past the kind table (0x17fdd2 reads 0x444a38 past its four rows)", args.tag.kind);
    };
    let mut lists = SurfaceLists { reached: Vec::with_capacity(limits.work_surfaces), bend: Vec::new() };
    lists.reached.push(args.seed);
    let mut i = 0;
    while i < lists.reached.len() {
        let clip = ClipArgs { surface: lists.reached[i], radius: frame.radius, kind };
        i += 1;
        clip_surface(world, fpu, frame, soup, scratch, &clip, Some(&mut lists), limits);
    }
    if !kind.bends || lists.bend.is_empty() {
        return;
    }
    bend_all(world, fpu, kind, &lists.bend, frame, soup, scratch, limits);
}

/// `0x17fdf1..0x180b50`: the bend list in groups. Retail restarts its scan
/// from the list's head after each group; the surfaces taken are struck
/// out, so the scan finds the next one left.
#[allow(clippy::too_many_arguments)]
fn bend_all<W: DecalWorld + ?Sized>(
    world: &W,
    fpu: &mut Fpu,
    kind: &DecalKind,
    bend: &[SurfaceId],
    frame: &mut Frame,
    soup: &mut WorkList,
    scratch: &mut ClipScratch,
    limits: &DecalLimits,
) {
    let mut left: Vec<Option<SurfaceId>> = bend.iter().map(|&s| Some(s)).collect();
    let mut remaining = bend.len();
    let mut group = Vec::with_capacity(bend.len());
    while remaining > 0 {
        group.clear();
        let Some(j) = left.iter().position(Option::is_some) else {
            // Every entry struck out with some still counted: retail would
            // scan for ever. Each surface is clipped once, so the bend list
            // holds no repeats and this does not arise.
            return logging::gap!((), "decal gather: the bend list ran out with {remaining} left (0x180b4a would loop)");
        };
        let Some(s) = left[j].take() else { return };
        group.push(s);
        if !form_group(world, fpu, kind, frame, s, j, &mut left, &mut group) {
            return;
        }
        bend_group(world, fpu, kind, &group, frame, soup, scratch, limits);
        remaining -= group.len();
    }
}

/// `0x17fe29..0x1800b7`: the later bend surfaces that join `s`'s group, in
/// list order. `false` when `s`'s own plane does not resolve.
#[allow(clippy::too_many_arguments)]
fn form_group<W: DecalWorld + ?Sized>(
    world: &W,
    fpu: &mut Fpu,
    kind: &DecalKind,
    frame: &Frame,
    s: SurfaceId,
    j: usize,
    left: &mut [Option<SurfaceId>],
    group: &mut Vec<SurfaceId>,
) -> bool {
    let Some(p) = plane_of(world, fpu, s) else { return false };
    for slot in left.iter_mut().skip(j + 1) {
        let Some(t) = *slot else { continue };
        let Some(q) = plane_of(world, fpu, t) else { continue };
        let angle = if q[..3] == p[..3] {
            tuning::ZERO
        } else {
            let sse = &mut fpu.sse;
            let d = sse.mul(q[0], p[0]);
            let e = sse.mul(q[2], p[2]);
            let d = sse.add(d, e);
            let e = sse.mul(q[1], p[1]);
            let d = sse.add(d, e);
            let r = clamped_acos(fpu, d);
            fpu.x87.store32(r)
        };
        let limit = fpu.sse.mul(kind.clip_angle, tuning::RADIANS_PER_DEGREE);
        if below(fpu.sse.comiss(limit, angle)) {
            continue;
        }
        let r = fpu.sse.mul(frame.radius, tuning::REACH_FRACTION);
        let reach = surface_plane_reach(world, fpu, t, p);
        if !above(fpu.sse.comiss(r, reach)) {
            continue;
        }
        let reach = surface_plane_reach(world, fpu, s, q);
        if !above(fpu.sse.comiss(r, reach)) {
            continue;
        }
        group.push(t);
        *slot = None;
    }
    true
}

/// A surface's plane as gather fetches it inline (`0x17fe2f`, the same
/// steps as `0x14a300`); a gap when it does not resolve.
fn plane_of<W: DecalWorld + ?Sized>(world: &W, fpu: &mut Fpu, s: SurfaceId) -> Option<[u32; 4]> {
    let plane = world.surface(s).and_then(|info| surface_plane(world, fpu, &info));
    if plane.is_none() {
        return logging::gap!(None, "decal gather: surface {}'s plane does not resolve (0x17fe2f reads it)", s.get());
    }
    plane
}

/// The hinge: the edge of a group nearest the frame's plane.
#[derive(Clone, Copy, Debug)]
struct Hinge {
    /// The hinge surface's plane, fetched again at each edge taken.
    plane: [u32; 4],
    /// The edge's two points in the hinge surface's walk: its end (`a`,
    /// retail's `[esp+0x58]`) and start (`b`, `[esp+0xd4]`).
    a: [u32; 3],
    b: [u32; 3],
    near: u32,
    far: u32,
}

/// `0x180100..0x1802e0`: over the group's surfaces in order and each one's
/// ring, the edge whose endpoint distances to the frame's plane (on the
/// x87, `|((c z + b y) + a x) - d|`) are no worse than the best's, least
/// against least and greatest against greatest.
fn find_hinge<W: DecalWorld + ?Sized>(world: &W, fpu: &mut Fpu, frame: &Frame, group: &[SurfaceId]) -> Option<Hinge> {
    let fp = frame.plane;
    let mut best: Option<Hinge> = None;
    for &g in group {
        let Some(info) = world.surface(g) else {
            return logging::gap!(best, "decal gather: surface {} does not resolve (0x18010a reads it)", g.get());
        };
        let mut e = info.first_edge;
        loop {
            let Some(edge) = world.edge(e) else {
                return logging::gap!(best, "decal gather: an edge of surface {}'s ring does not resolve (0x180120 walks it)", g.get());
            };
            let right = edge.right == g;
            let (to, from, next) = if right { (edge.start, edge.end, edge.reverse) } else { (edge.end, edge.start, edge.forward) };
            let (Some(a), Some(b)) = (world.vertex(to), world.vertex(from)) else {
                return logging::gap!(best, "decal gather: a vertex of surface {} does not resolve (0x18014f reads it)", g.get());
            };
            let x = &fpu.x87;
            let l = |v: u32| x.load32(v);
            let d1 = x.add(x.mul(l(fp[2]), l(a[2])), x.mul(l(fp[1]), l(a[1])));
            let d1 = x.add(d1, x.mul(l(fp[0]), l(a[0])));
            let d1 = x.store32(x.abs(x.sub(d1, l(fp[3]))));
            let d0 = x.add(x.mul(l(b[2]), l(fp[2])), x.mul(l(b[1]), l(fp[1])));
            let d0 = x.add(d0, x.mul(l(fp[0]), l(b[0])));
            let d0 = x.abs(x.sub(d0, l(fp[3])));
            let d0_32 = x.store32(d0);
            let (near, far) = if above(x.compare(l(d1), d0, false)) { (d0_32, d1) } else { (d1, d0_32) };
            let worse = best.is_some_and(|h| below(fpu.sse.comiss(h.near, near)) || below(fpu.sse.comiss(h.far, far)));
            if !worse {
                let Some(plane) = surface_plane(world, fpu, &info) else {
                    return logging::gap!(best, "decal gather: plane {} of surface {} does not resolve (0x1801fd reads it)", info.plane.get(), g.get());
                };
                best = Some(Hinge { plane, a, b, near, far });
            }
            if next == info.first_edge {
                break;
            }
            e = next;
        }
    }
    best
}

/// `0x1802e6..0x1809e4`: [`Frame::basis_in`] turned about the hinge line
/// through `a`, by the angle between the hinge surface's normal `G` and the
/// frame's `F`, signed by `(G x F) . axis` (negative turns forward, else
/// back). The turn is Rodrigues' matrix of the axis, the angle's sine and
/// cosine on the x87 stored to `f32`; each row sums `z`, `y`, then `x`.
/// `None` when the hinge is shorter than [`tuning::CLOSE`] or its length is
/// not above zero.
pub fn bend_basis(fpu: &mut Fpu, frame: &Frame, g: [u32; 4], a: [u32; 3], b: [u32; 3]) -> Option<Basis> {
    let x = &fpu.x87;
    let l = |v: u32| x.load32(v);
    let ux = x.store32(x.sub(l(b[0]), l(a[0])));
    let uy = x.store32(x.sub(l(b[1]), l(a[1])));
    let uz = x.store32(x.sub(l(b[2]), l(a[2])));
    let sum = x.add(x.add(x.mul(l(ux), l(ux)), x.mul(l(uz), l(uz))), x.mul(l(uy), l(uy)));
    let len = x.sqrt(sum);
    let len32 = x.store32(len);
    if above(x.compare(l(tuning::CLOSE), x.abs(len), false)) {
        return None;
    }
    let s = &mut fpu.sse;
    let positive = above(s.comiss(len32, tuning::ZERO));
    let inv = s.div(tuning::UNIT, len32);
    let ux = s.mul(inv, ux);
    let uy = s.mul(uy, inv);
    let uz = s.mul(uz, inv);
    if !positive {
        return None;
    }

    let f = frame.plane;
    let cx = s.mul(g[1], f[2]);
    let t = s.mul(g[2], f[1]);
    let cy = s.mul(g[2], f[0]);
    let cx = s.sub(cx, t);
    let t = s.mul(g[0], f[2]);
    let cy = s.sub(cy, t);
    let t = s.mul(g[1], f[0]);
    let cz = s.mul(g[0], f[1]);
    let cz = s.sub(cz, t);
    let t = s.mul(cz, uz);
    let side = s.mul(cx, ux);
    let side = s.add(side, t);
    let t = s.mul(cy, uy);
    let side = s.add(side, t);
    let sign = if above(s.comiss(tuning::ZERO, side)) { tuning::UNIT } else { tuning::NEG_UNIT };

    let angle: St = if g[..3] == f[..3] {
        fpu.x87.load32(tuning::ZERO)
    } else {
        let s = &mut fpu.sse;
        let d = s.mul(f[2], g[2]);
        let t = s.mul(f[1], g[1]);
        let d = s.add(d, t);
        let t = s.mul(f[0], g[0]);
        let d = s.add(d, t);
        clamped_acos(fpu, d)
    };
    let x = &fpu.x87;
    let theta = x.mul(angle, x.load32(sign));
    let sin = x.store32(x.sin(theta));
    let cos = x.store32(x.cos(theta));
    let uxs = x.store32(x.mul(x.load32(ux), x.load32(sin)));

    let s = &mut fpu.sse;
    let uz2 = s.mul(uz, uz);
    let ux2 = s.mul(ux, ux);
    let uy2 = s.mul(uy, uy);
    let uzs = s.mul(uz, sin);
    let uys = s.mul(uy, sin);
    let m00 = s.sub(tuning::UNIT, ux2);
    let omc = s.sub(tuning::UNIT, cos);
    let m00 = s.mul(m00, cos);
    let m00 = s.add(m00, ux2);
    let tz = s.mul(omc, uz);
    let txy = s.mul(omc, uy);
    let txy = s.mul(txy, ux);
    let m_a = s.add(txy, uzs);
    let m_b = s.sub(txy, uzs);
    let m11 = s.sub(tuning::UNIT, uy2);
    let m11 = s.mul(m11, cos);
    let m11 = s.add(m11, uy2);
    let txz = s.mul(tz, ux);
    let m_c = s.sub(txz, uys);
    let m22 = s.sub(tuning::UNIT, uz2);
    let m22 = s.mul(m22, cos);
    let m_d = s.add(txz, uys);
    let m22 = s.add(m22, uz2);
    let tyz = s.mul(tz, uy);
    let m_e = s.add(tyz, uxs);
    let m_f = s.sub(tyz, uxs);

    // Rows `(m00, m_b, m_d)`, `(m_a, m11, m_f)`, `(m_c, m_e, m22)`, each
    // summed `z`, `y`, `x` (`0x180648..0x180963`).
    let turn = |s: &mut sim_core::det::Fp, v: [u32; 3]| {
        let row = |s: &mut sim_core::det::Fp, mx: u32, my: u32, mz: u32| {
            let r = s.mul(mz, v[2]);
            let t = s.mul(my, v[1]);
            let r = s.add(r, t);
            let t = s.mul(mx, v[0]);
            s.add(r, t)
        };
        [row(s, m00, m_b, m_d), row(s, m_a, m11, m_f), row(s, m_c, m_e, m22)]
    };
    let bi = &frame.basis_in;
    let p = [s.sub(bi.position[0], a[0]), s.sub(bi.position[1], a[1]), s.sub(bi.position[2], a[2])];
    let p = turn(s, p);
    let forward = turn(s, bi.forward);
    let left = turn(s, bi.left);
    let up = turn(s, bi.up);
    let position = [s.add(p[0], a[0]), s.add(p[1], a[1]), s.add(p[2], a[2])];
    Some(Basis { scale: tuning::UNIT, forward, left, up, position })
}

/// `0x1802e6..0x180b1b`: one group bent onto and clipped.
#[allow(clippy::too_many_arguments)]
fn bend_group<W: DecalWorld + ?Sized>(
    world: &W,
    fpu: &mut Fpu,
    kind: &DecalKind,
    group: &[SurfaceId],
    frame: &mut Frame,
    soup: &mut WorkList,
    scratch: &mut ClipScratch,
    limits: &DecalLimits,
) {
    let Some(hinge) = find_hinge(world, fpu, frame, group) else {
        return logging::gap!((), "decal gather: no hinge edge for a group of {} (0x1802e6 reads stale words)", group.len());
    };
    let mut bent = Frame::default();
    match bend_basis(fpu, frame, hinge.plane, hinge.a, hinge.b) {
        Some(basis) => {
            frame_build(fpu, &basis, frame.extents_in, &mut bent);
            widen_normal_range(fpu, frame, basis.up);
        }
        // `0x180aab`: the frame's first `0x8c` bytes, as they are.
        None => bent = *frame,
    }
    for &m in group {
        let clip = ClipArgs { surface: m, radius: frame.radius, kind };
        clip_surface(world, fpu, &bent, soup, scratch, &clip, None, limits);
    }
}

/// `0x1809e9..0x180aa9`: each axis's least and greatest normal component
/// widened by the bent normal. A NaN replaces the least and leaves the
/// greatest.
fn widen_normal_range(fpu: &mut Fpu, frame: &mut Frame, up: [u32; 3]) {
    let s = &mut fpu.sse;
    for (k, &u) in up.iter().enumerate() {
        let [lo, hi] = frame.normal_range[k];
        let lo = if above(s.comiss(u, lo)) { lo } else { u };
        let hi = if above(s.comiss(u, hi)) { u } else { hi };
        frame.normal_range[k] = [lo, hi];
    }
}
