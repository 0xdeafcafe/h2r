//! The clip (docs/engine/sim-effects/decal-builder-port.md, "The 18
//! functions"): one surface against a link's frame.
//!
//! | Rust | Retail | What |
//! |---|---|---|
//! | [`clip_surface`] | `0x17dd80` | the angle and distance tests, the clip by each edge of the surface, the polygon written to the work list, the neighbours queued |
//! | [`clip_polygon`] | `0x23a6f0` | a 2D polygon of at most [`DecalLimits::clip_points`] points clipped by one half-plane |
//! | [`segment_reaches_sphere`] | `COLLISION_GEOMETRY_TEST` `0x11e5e0` | whether a segment comes within a sphere |
//!
//! [`clip_surface`]'s steps, in retail order:
//!
//! 1. The surface's plane and its angle to the frame's (`0x11cf50`). Above
//!    the kind's [`DecalKind::clip_angle`], or with every vertex at least a
//!    twentieth of the radius off the frame's plane (`0x17d900`), the
//!    surface is not clipped: its neighbours a sphere reaches are queued,
//!    and the surface goes on the bend list when the angle is within
//!    [`DecalKind::bend_angle`].
//! 2. Otherwise the frame's four corners are clipped by each edge of the
//!    surface's ring in turn, ping-ponging between [`ClipScratch`]'s two
//!    buffers. After each edge that crossed the polygon, the surface across
//!    it is queued when the decal's sphere reaches the edge.
//! 3. A polygon of 3 or more points that fits the work list, on a surface
//!    without a flag of [`NO_DECALS`], is written: each point's texture
//!    coordinates from the frame's corners, its position lifted back onto
//!    the surface's plane, and the points the clip did not make raised off
//!    it by [`tuning::LIFT`].

use level_geo::SurfaceId;

use super::frame::{angle_between, plane_point, project, surface_plane, surface_plane_reach};
use super::{ClipScratch, DecalWorld, Fpu, Frame, WorkList, WorkVertex, above, below, equal};
use crate::decals::DecalLimits;

/// The image's floats the clip and the gather read besides
/// [`super::tuning`]'s, each with the address retail reads it from.
pub mod tuning {
    pub use super::super::tuning::*;
    /// `pi / 180`, `[0x45dc54]`: the kind table's angles are degrees.
    pub const RADIANS_PER_DEGREE: u32 = 0x3c8e_fa35;
    /// `0.05`, `[0x45dc1c]`: a surface is in reach when one vertex is
    /// within this fraction of the radius of the frame's plane.
    pub const REACH_FRACTION: u32 = 0x3d4c_cccd;
    /// `1 / 256`, `[0x45dfa0]`: how far a point the clip did not make is
    /// raised off its surface, along the normal.
    pub const LIFT: u32 = 0x3b80_0000;
}

/// A collision surface flag (`+4`) of `0x2b` refuses a decal: the surface
/// is tested and its neighbours queued, but no polygon is written
/// (`0x17e150`).
pub const NO_DECALS: u8 = 0x2b;

/// One row of the kind table at `0x444a38`, 16 bytes, read by the `deca`
/// tag's type (`+2`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecalKind {
    /// `+0`, degrees: the widest angle between a surface and the frame
    /// that is clipped, and between two surfaces bent onto together.
    pub clip_angle: u32,
    /// `+4`, degrees: the widest angle of a surface that is not clipped
    /// but goes on the bend list.
    pub bend_angle: u32,
    /// `+8`: the neighbour sphere's radius over the decal's.
    pub neighbour_reach: u32,
    /// `+0xc`'s low byte: whether gather bends the frame onto the bend
    /// list's surfaces.
    pub bends: bool,
}

/// The table's four rows, by `deca` type: scratch, splatter, burn, painted
/// sign (bytes read from the image at `0x444a38..0x444a78`).
pub const KINDS: [DecalKind; 4] = {
    const BENDS: DecalKind = DecalKind { clip_angle: 0x4220_0000, bend_angle: 0x42dc_0000, neighbour_reach: 0x3fc0_0000, bends: true };
    [
        BENDS,
        BENDS,
        BENDS,
        DecalKind { clip_angle: 0x4120_0000, bend_angle: 0x4120_0000, neighbour_reach: 0x3fc0_0000, bends: false },
    ]
};

impl DecalKind {
    /// The row for a `deca` type; `None` past the table, which retail reads
    /// past regardless.
    pub fn of(kind: u16) -> Option<&'static Self> {
        KINDS.get(usize::from(kind))
    }
}

/// The half-plane `n . p - c >= 0` one edge of a surface keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub n: [u32; 2],
    pub c: u32,
}

/// The two surface lists gather keeps, each of at most
/// [`DecalLimits::work_surfaces`]: the surfaces to clip, from the seed, in
/// the order they were reached (`0x17fd20`'s first `0x400` words), and the
/// surfaces that were not clipped but may be bent onto (its second).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SurfaceLists {
    pub reached: Vec<SurfaceId>,
    pub bend: Vec<SurfaceId>,
}

/// One point written by [`clip_polygon`]: at `n` it overwrites a point the
/// dedupe dropped.
fn put(out: &mut Vec<[u32; 2]>, n: usize, p: [u32; 2]) {
    if n < out.len() {
        out[n] = p;
    } else {
        out.push(p);
    }
}

/// Whether the point just written at `m - 1` is within `epsilon` of the
/// first or of the one before it (`0x23a8ce..0x23a91a`, each difference on
/// the x87, unrounded, and `fcomip` against the epsilon).
fn duplicate(fpu: &Fpu, out: &[[u32; 2]], m: usize, epsilon: u32) -> bool {
    let x = &fpu.x87;
    let close = |a: u32, b: u32| above(x.compare(x.load32(epsilon), x.abs(x.sub(x.load32(a), x.load32(b))), false));
    let last = out[m - 1];
    let first = out[0];
    let before = out[m - 2];
    (close(last[0], first[0]) && close(last[1], first[1])) || (close(last[0], before[0]) && close(last[1], before[1]))
}

/// `0x23a6f0`: `input` clipped by `line` into `out`, at most `cap` points.
/// Returns the new count, or -1 when the clip would pass `cap` (`out` then
/// holds a copy of `input`).
///
/// A point is inside when `n . p - c >= 0`. Each crossing writes the edge's
/// point at the line (its parameter held to `[0, 1]`, 0 when the edge runs
/// along the line) and sets `crossed`. `mask` carries one bit a point: set
/// for a point a clip made, copied from the input's bit for a point kept.
/// The count is 0 when under 3, or when no point is more than `epsilon`
/// inside; when none is more than `epsilon` outside, `out` is the input
/// unchanged. A point within `epsilon` of the first or the previous is
/// dropped, its bit left set.
#[allow(clippy::too_many_arguments)]
pub fn clip_polygon(
    fpu: &mut Fpu,
    input: &[[u32; 2]],
    line: &Line,
    cap: usize,
    mask: &mut u32,
    crossed: &mut bool,
    epsilon: u32,
    out: &mut Vec<[u32; 2]>,
) -> i32 {
    *crossed = false;
    out.clear();
    let count = input.len();
    if count == 0 {
        *mask = 0;
        return 0;
    }
    let mask_in = *mask;
    let mut out_mask: u32 = 0;
    let mut any_above = false;
    let mut any_below = false;
    let [nx, ny] = line.n;
    let c = line.c;
    let mut prev = input[count - 1];
    let mut prev_inside = {
        let s = &mut fpu.sse;
        let a = s.mul(prev[1], ny);
        let b = s.mul(prev[0], nx);
        let a = s.add(a, b);
        let d = s.sub(a, c);
        !below(s.comiss(d, tuning::ZERO))
    };
    let mut n: usize = 0;
    let overflow = |out: &mut Vec<[u32; 2]>, mask: &mut u32, out_mask: u32| {
        out.clear();
        out.extend_from_slice(input);
        *mask = out_mask;
        -1
    };
    for (i, &cur) in input.iter().enumerate() {
        let s = &mut fpu.sse;
        let a = s.mul(cur[1], ny);
        let b = s.mul(nx, cur[0]);
        let a = s.add(a, b);
        let d = s.sub(a, c);
        let cur_inside = !below(s.comiss(d, tuning::ZERO));
        if above(s.comiss(d, epsilon)) {
            any_above = true;
        } else {
            let lo = s.sub(tuning::ZERO, epsilon);
            if above(s.comiss(lo, d)) {
                any_below = true;
            }
        }
        if cur_inside != prev_inside {
            if n == cap {
                return overflow(out, mask, out_mask);
            }
            *crossed = true;
            let s = &mut fpu.sse;
            let dy = s.sub(prev[1], cur[1]);
            let dx = s.sub(prev[0], cur[0]);
            let t6 = s.mul(dy, ny);
            let denom = s.mul(nx, dx);
            let denom = s.add(denom, t6);
            let t = if equal(s.ucomiss(denom, tuning::ZERO)) {
                tuning::ZERO
            } else {
                let a = s.mul(cur[1], ny);
                let b = s.mul(nx, cur[0]);
                let a = s.add(a, b);
                let a = s.sub(a, c);
                let a = s.div(a, denom);
                let t = s.sub(tuning::ZERO, a);
                if above(s.comiss(tuning::ZERO, t)) {
                    tuning::ZERO
                } else if above(s.comiss(t, tuning::UNIT)) {
                    tuning::UNIT
                } else {
                    t
                }
            };
            let px = s.mul(t, dx);
            let px = s.add(px, cur[0]);
            let py = s.mul(dy, t);
            let py = s.add(py, cur[1]);
            put(out, n, [px, py]);
            out_mask |= 1u32.wrapping_shl(n as u32);
            n += 1;
            if n != 1 && duplicate(fpu, out, n, epsilon) {
                n -= 1;
            }
        }
        if cur_inside {
            if n == cap {
                return overflow(out, mask, out_mask);
            }
            put(out, n, cur);
            let bit = 1u32.wrapping_shl(n as u32);
            if mask_in & 1u32.wrapping_shl(i as u32) != 0 {
                out_mask |= bit;
            } else {
                out_mask &= !bit;
            }
            n += 1;
            if n != 1 && duplicate(fpu, out, n, epsilon) {
                n -= 1;
            }
        }
        prev = cur;
        prev_inside = cur_inside;
    }
    if n < 3 {
        n = 0;
    }
    if !any_above {
        n = 0;
    } else if !any_below {
        out.clear();
        out.extend_from_slice(input);
        n = count;
    }
    *mask = out_mask;
    out.truncate(n);
    n as i32
}

/// `COLLISION_GEOMETRY_TEST` (`0x11e5e0`, `ecx` the start, `edx` the
/// vector, `eax` the centre, the radius on the stack): whether the segment
/// from `start` along `vector` comes within `radius` of `centre`. With
/// `w = start - centre`: inside at the start when `w . w - r^2 < 0`;
/// otherwise it must head towards the centre (`b = v . w < 0`), reach it
/// (`b^2 - (v . v)(w . w - r^2) > 0`) and do so within the segment.
pub fn segment_reaches_sphere(fpu: &mut Fpu, start: [u32; 3], vector: [u32; 3], centre: [u32; 3], radius: u32) -> bool {
    let s = &mut fpu.sse;
    let wy = s.sub(start[1], centre[1]);
    let wz = s.sub(start[2], centre[2]);
    let wx = s.sub(start[0], centre[0]);
    let c = s.mul(wz, wz);
    let t = s.mul(wy, wy);
    let c = s.add(c, t);
    let t = s.mul(wx, wx);
    let c = s.add(c, t);
    let r2 = s.mul(radius, radius);
    let c = s.sub(c, r2);
    if above(s.comiss(tuning::ZERO, c)) {
        return true;
    }
    let [vx, vy, vz] = vector;
    let b = s.mul(vz, wz);
    let t = s.mul(vy, wy);
    let b = s.add(b, t);
    let t = s.mul(vx, wx);
    let b = s.add(b, t);
    if !below(s.comiss(b, tuning::ZERO)) {
        return false;
    }
    let a = s.mul(vz, vz);
    let t = s.mul(vy, vy);
    let a = s.add(a, t);
    let t = s.mul(vx, vx);
    let a = s.add(a, t);
    let disc = s.mul(b, b);
    let t = s.mul(a, c);
    let disc = s.sub(disc, t);
    let o = s.comiss(tuning::ZERO, disc);
    if matches!(o, Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)) {
        return false;
    }
    let e = s.sub(tuning::ZERO, a);
    let e = s.sub(e, b);
    if above(s.comiss(tuning::ZERO, e)) {
        return true;
    }
    let e2 = s.mul(e, e);
    above(s.comiss(disc, e2))
}

/// What [`clip_surface`] needs of the link besides the frame.
#[derive(Clone, Copy, Debug)]
pub struct ClipArgs<'a> {
    pub surface: SurfaceId,
    /// The drawn radius ([`Frame::radius`] of the link's frame, also for a
    /// bent frame).
    pub radius: u32,
    pub kind: &'a DecalKind,
}

/// One edge of a surface's ring as the clip walks it: from `from` to `to`,
/// and the surface on the other side.
struct RingStep {
    from: [u32; 3],
    to: [u32; 3],
    other: SurfaceId,
    next: level_geo::EdgeId,
}

/// Retail's walk (`0x17de70`, `0x17e310`): an edge whose right surface is
/// this one runs from its end to its start and goes on by its reverse edge;
/// any other from its start to its end, by its forward edge.
fn ring_step<W: DecalWorld + ?Sized>(world: &W, surface: SurfaceId, edge: level_geo::EdgeId) -> Option<RingStep> {
    let e = world.edge(edge)?;
    let right = e.right == surface;
    let (from, to, other, next) = if right { (e.end, e.start, e.left, e.reverse) } else { (e.start, e.end, e.right, e.forward) };
    Some(RingStep { from: world.vertex(from)?, to: world.vertex(to)?, other, next })
}

/// `0x17e01c..0x17e1b1`: the surface across an edge, queued when the
/// decal's sphere reaches the edge and it is not on the list yet. The list
/// is checked for room before the test, once an edge.
fn queue_across(fpu: &mut Fpu, frame: &Frame, step: &RingStep, args: &ClipArgs<'_>, reached: &mut Vec<SurfaceId>, limits: &DecalLimits) {
    if reached.len() >= limits.work_surfaces {
        return;
    }
    let s = &mut fpu.sse;
    let d = [s.sub(step.from[0], step.to[0]), s.sub(step.from[1], step.to[1]), s.sub(step.from[2], step.to[2])];
    let r = s.mul(args.kind.neighbour_reach, args.radius);
    if !segment_reaches_sphere(fpu, step.to, d, frame.basis.position, r) {
        return;
    }
    if !step.other.is_none() && !reached.contains(&step.other) {
        reached.push(step.other);
    }
}

/// `DECAL_CLIP_SURFACE` (`0x17dd80`): see the module's steps. `lists` is
/// `Some` for gather's first pass (retail's flag byte set), which queues
/// neighbours and bend candidates; `None` for a bent frame's clips.
#[allow(clippy::too_many_arguments)]
pub fn clip_surface<W: DecalWorld + ?Sized>(
    world: &W,
    fpu: &mut Fpu,
    frame: &Frame,
    soup: &mut WorkList,
    scratch: &mut ClipScratch,
    args: &ClipArgs<'_>,
    mut lists: Option<&mut SurfaceLists>,
    limits: &DecalLimits,
) {
    let surface = args.surface;
    if surface.is_none() {
        return;
    }
    let Some(info) = world.surface(surface) else {
        return logging::gap!((), "decal clip: surface {} does not resolve (0x17dda1 reads it)", surface.get());
    };
    let Some(plane) = surface_plane(world, fpu, &info) else {
        return logging::gap!((), "decal clip: plane {} of surface {} does not resolve (0x14a300 reads it)", info.plane.get(), surface.get());
    };
    let normal = [plane[0], plane[1], plane[2]];
    let frame_normal = [frame.plane[0], frame.plane[1], frame.plane[2]];
    let angle = angle_between(fpu, normal, frame_normal);
    let limit = fpu.sse.mul(args.kind.clip_angle, tuning::RADIANS_PER_DEGREE);
    let clipped = !below(fpu.sse.comiss(limit, angle)) && {
        let reach = surface_plane_reach(world, fpu, surface, frame.plane);
        let r = fpu.sse.mul(args.radius, tuning::REACH_FRACTION);
        above(fpu.sse.comiss(r, reach))
    };
    if !clipped {
        let Some(lists) = lists else { return };
        let mut e = info.first_edge;
        loop {
            let Some(step) = ring_step(world, surface, e) else {
                return logging::gap!((), "decal clip: an edge of surface {}'s ring does not resolve (0x17e310 walks it)", surface.get());
            };
            queue_across(fpu, frame, &step, args, &mut lists.reached, limits);
            if step.next == info.first_edge {
                break;
            }
            e = step.next;
        }
        let limit = fpu.sse.mul(args.kind.bend_angle, tuning::RADIANS_PER_DEGREE);
        if !below(fpu.sse.comiss(limit, angle)) && lists.bend.len() < limits.work_surfaces {
            lists.bend.push(surface);
        }
        return;
    }

    let mut mask: u32 = 0;
    let mut count: i32 = 4;
    let mut pass: usize = 0;
    let mut prev = [tuning::ZERO; 2];
    let mut e = info.first_edge;
    let (axis, sign) = (frame.axis, frame.sign);
    loop {
        let Some(step) = ring_step(world, surface, e) else {
            return logging::gap!((), "decal clip: an edge of surface {}'s ring does not resolve (0x17de70 walks it)", surface.get());
        };
        let q = project(step.to, axis, sign);
        let p = if pass == 0 { project(step.from, axis, sign) } else { prev };
        let a = fpu.sse.sub(p[1], q[1]);
        let b = fpu.sse.sub(q[0], p[0]);
        let x = &fpu.x87;
        let sum = x.add(x.mul(x.load32(b), x.load32(b)), x.mul(x.load32(a), x.load32(a)));
        let len = x.sqrt(sum);
        let len32 = x.store32(len);
        let short = above(x.compare(x.load32(tuning::CLOSE), x.abs(len), false));
        let degenerate = short || {
            let s = &mut fpu.sse;
            let zero = s.ucomiss(len32, tuning::ZERO);
            let inv = s.div(tuning::UNIT, len32);
            let nx = s.mul(inv, a);
            let ny = s.mul(b, inv);
            if equal(zero) {
                true
            } else {
                let t = s.mul(ny, q[1]);
                let u = s.mul(nx, q[0]);
                let line = Line { n: [nx, ny], c: s.add(t, u) };
                let mut crossed = false;
                let out_index = pass & 1;
                let [b0, b1] = &mut scratch.buffers;
                let (input, out): (&[[u32; 2]], &mut Vec<[u32; 2]>) = match (pass, out_index) {
                    (0, _) => (&frame.corners[..], b0),
                    (_, 0) => (&b1[..], b0),
                    _ => (&b0[..], b1),
                };
                let input = &input[..usize::try_from(count).unwrap_or(0).min(input.len())];
                count = clip_polygon(fpu, input, &line, limits.clip_points, &mut mask, &mut crossed, tuning::ZERO, out);
                if crossed && let Some(lists) = lists.as_deref_mut() {
                    queue_across(fpu, frame, &step, args, &mut lists.reached, limits);
                }
                false
            }
        };
        if degenerate {
            count = 0;
        }
        let last = pass & 1;
        pass += 1;
        prev = q;
        if step.next == info.first_edge || count <= 0 {
            write_polygon(fpu, frame, soup, &scratch.buffers[last], &info, plane, count, mask, limits);
            return;
        }
        e = step.next;
    }
}

/// `0x17e11e..0x17e2f0`: the clipped polygon into the work list. Each
/// point's `(u, v)` solves `p - c0 = u edge_a + v edge_b` by the frame's
/// inverse determinant; its position is [`plane_point`] on the surface's
/// plane, raised by [`tuning::LIFT`] along the normal unless the clip made
/// it.
#[allow(clippy::too_many_arguments)]
fn write_polygon(
    fpu: &mut Fpu,
    frame: &Frame,
    soup: &mut WorkList,
    points: &[[u32; 2]],
    info: &super::SurfaceInfo,
    plane: [u32; 4],
    count: i32,
    mask: u32,
    limits: &DecalLimits,
) {
    if count < 3 {
        return;
    }
    let n = count as usize;
    // Retail tests the vertices only (`count > 0x400 - vertices`); the
    // polygon counts' room (`0x400` words) is never short of it.
    if soup.vertices.len() + n > limits.work_vertices || info.flags & NO_DECALS != 0 {
        return;
    }
    soup.polygons.push(count as u16);
    let [c0x, c0y] = frame.corners[0];
    let [ax, ay] = frame.edge_a;
    let [bx, by] = frame.edge_b;
    for (i, &pt) in points.iter().take(n).enumerate() {
        let s = &mut fpu.sse;
        let dx = s.sub(pt[0], c0x);
        let dy = s.sub(pt[1], c0y);
        let t3 = s.mul(ay, dx);
        let u = s.mul(dx, by);
        let t2 = s.mul(ax, dy);
        let t3 = s.sub(t3, t2);
        let t3 = s.mul(t3, frame.inv_det);
        let v = s.sub(tuning::ZERO, t3);
        let t3 = s.mul(bx, dy);
        let u = s.sub(u, t3);
        let u = s.mul(u, frame.inv_det);
        let mut position = plane_point(fpu, pt, plane, frame.axis, frame.sign);
        if mask & 1u32.wrapping_shl(i as u32) == 0 {
            let s = &mut fpu.sse;
            for k in 0..3 {
                let t = s.mul(plane[k], tuning::LIFT);
                position[k] = s.add(t, position[k]);
            }
        }
        soup.vertices.push(WorkVertex { position, u, v });
    }
}
