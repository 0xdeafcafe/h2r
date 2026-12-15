//! The geometry's behaviour as the lifted bodies have it: `frame_build`
//! (`0x17d9a0`), `clip_polygon` (`0x23a6f0`), the sphere test (`0x11e5e0`),
//! `clip_surface` (`0x17dd80`) and gather (`0x17fd20`) over small meshes.
//!
//! Every expected value is worked by hand from the lifted operations, in
//! their operand order: the doc comment of each test gives the steps. The
//! decal is the standard frame below unless a test says otherwise: forward
//! `+x`, left `+y`, up `+z`, at the origin, extents `(-1, 1, -1, 1)`,
//! radius 1. `frame_build` gives it the plane `z = 0`, axis 2, sign 1
//! (the `(x, y)` projection), corners `(-1,-1) (1,-1) (1,1) (-1,1)`, edges
//! `(2, 0)` and `(0, 2)` and the inverse determinant `1 / (2 * 2 - 0) =
//! 0.25`, so a point's `(u, v)` is `((x + 1) / 2, (y + 1) / 2)`.

use level_geo::{ClusterId, EdgeId, PlaneId, SurfaceId, VertexId};

use super::clip::{ClipArgs, DecalKind, KINDS, Line, SurfaceLists, clip_polygon, clip_surface, segment_reaches_sphere};
use super::frame::{angle_between, dominant_axis, frame_build, frame_build_own, plane_point, surface_plane, surface_plane_reach};
use super::gather::{GatherArgs, bend_basis, gather};
use super::tests::{f, fpu};
use super::*;
use crate::decals::DecalLimits;

const LIFT: f32 = 1.0 / 256.0;

fn v(bits: u32) -> f32 {
    f32::from_bits(bits)
}

fn p2(x: f32, y: f32) -> [u32; 2] {
    [f(x), f(y)]
}

/// A collision mesh built from vertex rings. A ring is counter-clockwise
/// about its surface's normal; an edge a later ring walks backwards gets
/// that surface on its right and the ring's next edge as its reverse, as a
/// BSP's edges are shared.
#[derive(Default)]
struct Mesh {
    vertices: Vec<[u32; 3]>,
    edges: Vec<EdgeInfo>,
    surfaces: Vec<SurfaceInfo>,
    planes: Vec<[u32; 4]>,
}

impl Mesh {
    fn new(points: &[[f32; 3]]) -> Self {
        Self { vertices: points.iter().map(|p| p.map(f)).collect(), ..Self::default() }
    }

    fn add_surface(&mut self, ring: &[u32], plane: [f32; 4]) -> SurfaceId {
        let id = SurfaceId::new(self.surfaces.len() as u32);
        let pid = PlaneId::new(self.planes.len() as u32);
        self.planes.push(plane.map(f));
        let mut steps = Vec::new();
        for (i, &a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            let (a, b) = (VertexId::new(a), VertexId::new(b));
            if let Some(k) = self.edges.iter().position(|e| e.start == b && e.end == a) {
                self.edges[k].right = id;
                steps.push((k, true));
            } else {
                self.edges.push(EdgeInfo {
                    start: a,
                    end: b,
                    forward: EdgeId::NONE,
                    reverse: EdgeId::NONE,
                    left: id,
                    right: SurfaceId::NONE,
                });
                steps.push((self.edges.len() - 1, false));
            }
        }
        for (i, &(k, right)) in steps.iter().enumerate() {
            let next = EdgeId::new(steps[(i + 1) % steps.len()].0 as u32);
            if right {
                self.edges[k].reverse = next;
            } else {
                self.edges[k].forward = next;
            }
        }
        self.surfaces.push(SurfaceInfo {
            plane: pid,
            flipped: false,
            first_edge: EdgeId::new(steps[0].0 as u32),
            flags: 0,
            material: 0,
            cluster: ClusterId::new(0),
        });
        id
    }
}

impl DecalWorld for Mesh {
    fn surface(&self, s: SurfaceId) -> Option<SurfaceInfo> {
        self.surfaces.get(s.get() as usize).copied()
    }
    fn edge(&self, e: EdgeId) -> Option<EdgeInfo> {
        self.edges.get(e.get() as usize).copied()
    }
    fn vertex(&self, x: VertexId) -> Option<[u32; 3]> {
        self.vertices.get(x.get() as usize).copied()
    }
    fn plane(&self, p: PlaneId) -> Option<[u32; 4]> {
        self.planes.get(p.get() as usize).copied()
    }
    fn edge_count(&self) -> usize {
        self.edges.len()
    }
    fn flood_clusters(&self, _: ClusterId, _: [u32; 3], _: u32, _: usize, _: &mut Vec<ClusterId>) {}
    fn decal_tag(&self, _: u32) -> Option<DecalTag> {
        None
    }
    fn bitmap(&self, _: u32) -> Option<&Bitmap> {
        None
    }
    fn image_resident(&self, _: u32, _: i16) -> bool {
        true
    }
    fn time(&self) -> Option<GameTime> {
        None
    }
    fn caller_words(&self) -> CallerWords {
        CallerWords::default()
    }
}

const FLOOR: [f32; 4] = [0.0, 0.0, 1.0, 0.0];

/// A square of half-side `l` at `z = 0`, facing up.
fn square(l: f32) -> (Mesh, SurfaceId) {
    let mut m = Mesh::new(&[[-l, -l, 0.0], [l, -l, 0.0], [l, l, 0.0], [-l, l, 0.0]]);
    let s = m.add_surface(&[0, 1, 2, 3], FLOOR);
    (m, s)
}

/// Floor A (`x` in `[-2, 0]`, `y` in `[-2, 2]`) and B beside it: the floor
/// `x` in `[0, 2]` when `angled` is false, else the wall at `x = 0` rising to
/// `z = 2`, facing `-x`. B's ring starts on the edge leaving `(0, -2, 0)`
/// and ends on the shared edge, which it walks from `(0, 2, 0)` to
/// `(0, -2, 0)` as its right surface.
fn pair(angled: bool) -> (Mesh, SurfaceId, SurfaceId) {
    let far = if angled { [0.0, -2.0, 2.0] } else { [2.0, -2.0, 0.0] };
    let far2 = if angled { [0.0, 2.0, 2.0] } else { [2.0, 2.0, 0.0] };
    let mut m = Mesh::new(&[[-2.0, -2.0, 0.0], [0.0, -2.0, 0.0], [0.0, 2.0, 0.0], [-2.0, 2.0, 0.0], far, far2]);
    let a = m.add_surface(&[0, 1, 2, 3], FLOOR);
    let b = m.add_surface(&[1, 4, 5, 2], if angled { [-1.0, 0.0, 0.0, 0.0] } else { FLOOR });
    (m, a, b)
}

/// An inside corner at the origin: floor A (`x`, `y` in `[-2, 0]`), wall B
/// at `x = 0` facing `-x`, wall C at `y = 0` facing `-y`, both up to
/// `z = 2`.
fn corner() -> (Mesh, [SurfaceId; 3]) {
    let mut m = Mesh::new(&[
        [-2.0, -2.0, 0.0],
        [0.0, -2.0, 0.0],
        [0.0, 0.0, 0.0],
        [-2.0, 0.0, 0.0],
        [0.0, -2.0, 2.0],
        [0.0, 0.0, 2.0],
        [-2.0, 0.0, 2.0],
    ]);
    let a = m.add_surface(&[0, 1, 2, 3], FLOOR);
    let b = m.add_surface(&[1, 4, 5, 2], [-1.0, 0.0, 0.0, 0.0]);
    let c = m.add_surface(&[3, 2, 5, 6], [0.0, -1.0, 0.0, 0.0]);
    (m, [a, b, c])
}

/// The standard frame, built as setup leaves it and `frame_build` finishes
/// it.
fn standard_frame() -> Frame {
    let mut fr = Frame {
        radius: f(1.0),
        basis_in: Basis {
            scale: 0,
            forward: [f(1.0), f(0.0), f(0.0)],
            left: [f(0.0), f(1.0), f(0.0)],
            up: [f(0.0), f(0.0), f(1.0)],
            position: [f(0.0); 3],
        },
        extents_in: [f(-1.0), f(1.0), f(-1.0), f(1.0)],
        normal_range: [[f(0.0); 2], [f(0.0); 2], [f(1.0); 2]],
        ..Frame::default()
    };
    frame_build_own(&mut fpu(), &mut fr);
    fr
}

fn tag(kind: u16) -> DecalTag {
    DecalTag { kind, ..DecalTag::default() }
}

fn run(mesh: &Mesh, frame: &mut Frame, seed: SurfaceId, kind: u16, limits: &DecalLimits) -> WorkList {
    let t = tag(kind);
    let mut soup = WorkList::new(limits);
    let mut scratch = ClipScratch::new(limits);
    gather(mesh, &mut fpu(), &GatherArgs { tag: &t, seed }, frame, &mut soup, &mut scratch, limits);
    soup
}

fn wv(x: f32, y: f32, z: f32, u: f32, w: f32) -> WorkVertex {
    WorkVertex { position: [f(x), f(y), f(z)], u: f(u), v: f(w) }
}

/// Floor A's polygon beside B in [`pair`]: clipped to `x <= 0` by the shared
/// edge, the two points the clip made (on the edge) left on the plane, the
/// two corners raised by [`LIFT`].
fn floor_a() -> Vec<WorkVertex> {
    vec![
        wv(-1.0, -1.0, LIFT, 0.0, 0.0),
        wv(0.0, -1.0, 0.0, 0.5, 0.0),
        wv(0.0, 1.0, 0.0, 0.5, 1.0),
        wv(-1.0, 1.0, LIFT, 0.0, 1.0),
    ]
}

#[test]
fn frame_build_projects_the_standard_frame() {
    let fr = standard_frame();
    assert_eq!(fr.plane, [f(0.0), f(0.0), f(1.0), f(0.0)]);
    assert_eq!((fr.axis, fr.sign), (2, 1));
    assert_eq!(fr.corners, [p2(-1.0, -1.0), p2(1.0, -1.0), p2(1.0, 1.0), p2(-1.0, 1.0)]);
    assert_eq!((fr.edge_a, fr.edge_b), (p2(2.0, 0.0), p2(0.0, 2.0)));
    assert_eq!(fr.inv_det, f(0.25));
    assert_eq!(fr.basis, fr.basis_in);
    assert_eq!(fr.extents, fr.extents_in);
    assert_eq!(fr.normal_range, [[f(0.0); 2], [f(0.0); 2], [f(1.0); 2]], "frame_build leaves the normal range");
}

/// A zero extent makes `edge_b` `(0, 0)`, its length squared not above
/// `1e-4`: the inverse determinant is 0 (`0x17dd66`).
#[test]
fn frame_build_zeroes_a_degenerate_determinant() {
    let mut fr = standard_frame();
    let basis = fr.basis_in;
    frame_build(&mut fpu(), &basis, [f(-1.0), f(1.0), f(0.0), f(0.0)], &mut fr);
    assert_eq!(fr.edge_b, p2(0.0, 0.0));
    assert_eq!(fr.inv_det, 0);
}

/// `0x120850`: z wins ties with y and x, y wins ties with x.
#[test]
fn dominant_axis_takes_retail_ties() {
    let a = |x: f32, y: f32, z: f32| dominant_axis(&mut fpu(), [f(x), f(y), f(z)]);
    assert_eq!(a(1.0, 1.0, 1.0), 2);
    assert_eq!(a(1.0, -1.0, 0.5), 1);
    assert_eq!(a(-1.0, 0.5, 0.5), 0);
    assert_eq!(a(-0.0, 0.0, -0.0), 2);
}

/// `0x120790` on the floor at `z = 3`, axis 2 sign 1: `z = (3 - 0 x - 0 y)
/// / 1`. With `|n.z|` below `1e-4` the axis coordinate is 0.
#[test]
fn plane_point_lifts_onto_the_plane() {
    let p = plane_point(&mut fpu(), p2(2.0, -5.0), [f(0.0), f(0.0), f(1.0), f(3.0)], 2, 1);
    assert_eq!(p, [f(2.0), f(-5.0), f(3.0)]);
    // Axis 0 sign 0 is the `(z, y)` row: `x = (4 - 1 * 1 - 0 * 2) / 2`.
    let p = plane_point(&mut fpu(), p2(1.0, 2.0), [f(2.0), f(0.0), f(1.0), f(4.0)], 0, 0);
    assert_eq!(p, [f(1.5), f(2.0), f(1.0)]);
    let p = plane_point(&mut fpu(), p2(2.0, -5.0), [f(1.0), f(0.0), f(0.00001), f(3.0)], 2, 1);
    assert_eq!(p, [f(2.0), f(-5.0), 0]);
}

/// `0x11cf50`: 0 for bit-equal vectors; `acos(-1)` is the x87's `pi`
/// rounded to `f32`, `acos(0)` half of it; a dot above 1 is held to 1.
#[test]
fn angle_between_is_acos_of_the_clamped_dot() {
    let n = |x: f32, y: f32, z: f32| [f(x), f(y), f(z)];
    assert_eq!(angle_between(&mut fpu(), n(0.0, 0.0, 1.0), n(0.0, 0.0, 1.0)), 0);
    assert_eq!(angle_between(&mut fpu(), n(0.0, 0.0, 1.0), n(0.0, 0.0, -1.0)), 0x4049_0fdb);
    assert_eq!(angle_between(&mut fpu(), n(1.0, 0.0, 0.0), n(0.0, 1.0, 0.0)), 0x3fc9_0fdb);
    assert_eq!(angle_between(&mut fpu(), n(1.0, 0.0, 0.0), n(1.5, 0.0, 0.0)), 0);
}

/// `0x14a300`: a flipped surface's plane is `0.0 - x` for each of the four,
/// so a zero stays `+0`.
#[test]
fn surface_plane_negates_a_flipped_surface() {
    let (mut m, s) = square(1.0);
    m.planes[0] = [f(0.0), f(0.0), f(1.0), f(2.0)];
    m.surfaces[0].flipped = true;
    let info = m.surface(s).unwrap();
    assert_eq!(surface_plane(&m, &mut fpu(), &info), Some([f(0.0), f(0.0), f(-1.0), f(-2.0)]));
}

/// `0x17d900`: the least `|v . n - d|`. Against `z = 0.5` every vertex of
/// the square is 0.5 off; against the tilted `x = 0.5` they are 0.5 and
/// 1.5, the least 0.5.
#[test]
fn surface_plane_reach_is_the_nearest_vertex() {
    let (m, s) = square(1.0);
    assert_eq!(surface_plane_reach(&m, &mut fpu(), s, [f(0.0), f(0.0), f(1.0), f(0.5)]), f(0.5));
    assert_eq!(surface_plane_reach(&m, &mut fpu(), s, [f(1.0), f(0.0), f(0.0), f(0.5)]), f(0.5));
}

/// The square `(0,0) (2,0) (2,2) (0,2)` by `x <= 1` (`n = (-1, 0)`,
/// `c = -1`). `(0,0)` is inside (`d = 0 + -0 - -1 = 1`) and kept with its
/// input bit; `(2,0)` is outside (`d = -1`): the crossing has `denom =
/// (-1)(-2) + 0 = 2`, `t = -((0 + -2) - -1) / 2 = 0.5`, the point
/// `(0.5 * -2 + 2, 0 * 0.5 + 0) = (1, 0)`, its bit set. `(2,2)` is outside;
/// `(0,2)` crosses back at `(1, 2)` and is kept with its input bit.
#[test]
fn clip_polygon_cuts_by_a_half_plane() {
    let input = [p2(0.0, 0.0), p2(2.0, 0.0), p2(2.0, 2.0), p2(0.0, 2.0)];
    let line = Line { n: [f(-1.0), f(0.0)], c: f(-1.0) };
    let (mut mask, mut crossed, mut out) = (0b0001u32, false, Vec::new());
    let n = clip_polygon(&mut fpu(), &input, &line, 12, &mut mask, &mut crossed, 0, &mut out);
    assert_eq!(n, 4);
    assert_eq!(out, [p2(0.0, 0.0), p2(1.0, 0.0), p2(1.0, 2.0), p2(0.0, 2.0)]);
    assert_eq!(mask, 0b0111, "bit 0 and 3 from the input's bits 0 and 3, 1 and 2 made");
    assert!(crossed);
}

/// Every point more than epsilon inside: the input comes back unchanged
/// and nothing crossed. No point inside: the count is 0.
#[test]
fn clip_polygon_keeps_or_drops_whole_polygons() {
    let input = [p2(0.0, 0.0), p2(2.0, 0.0), p2(2.0, 2.0)];
    let (mut mask, mut crossed, mut out) = (0b101u32, true, Vec::new());
    let keep = Line { n: [f(-1.0), f(0.0)], c: f(-3.0) };
    assert_eq!(clip_polygon(&mut fpu(), &input, &keep, 12, &mut mask, &mut crossed, 0, &mut out), 3);
    assert_eq!(out, input);
    assert_eq!(mask, 0b101);
    assert!(!crossed);
    let drop = Line { n: [f(-1.0), f(0.0)], c: f(1.0) };
    assert_eq!(clip_polygon(&mut fpu(), &input, &drop, 12, &mut mask, &mut crossed, 0, &mut out), 0);
    assert!(out.is_empty());
}

/// A triangle with one edge on the line and the rest behind it: no point is
/// strictly inside, so the count is 0 although three points are kept.
#[test]
fn clip_polygon_needs_a_point_strictly_inside() {
    let input = [p2(1.0, 0.0), p2(2.0, 1.0), p2(1.0, 2.0)];
    let line = Line { n: [f(-1.0), f(0.0)], c: f(-1.0) };
    let (mut mask, mut crossed, mut out) = (0, false, Vec::new());
    assert_eq!(clip_polygon(&mut fpu(), &input, &line, 12, &mut mask, &mut crossed, 0, &mut out), 0);
}

/// The cut of [`clip_polygon_cuts_by_a_half_plane`] with room for three:
/// the fourth point (`(0,2)` kept) finds the count at the cap, so the clip
/// answers -1 and `out` is the input; the mask holds the three written.
#[test]
fn clip_polygon_refuses_past_its_cap() {
    let input = [p2(0.0, 0.0), p2(2.0, 0.0), p2(2.0, 2.0), p2(0.0, 2.0)];
    let line = Line { n: [f(-1.0), f(0.0)], c: f(-1.0) };
    let (mut mask, mut crossed, mut out) = (0b0001u32, false, Vec::new());
    assert_eq!(clip_polygon(&mut fpu(), &input, &line, 3, &mut mask, &mut crossed, 0, &mut out), -1);
    assert_eq!(out, input);
    assert_eq!(mask, 0b0111);
}

/// With epsilon 0.5, `(0,0) (2,0) (1,0.25) (0,1)` by `x <= 1`: the crossing
/// into `(1, 0.25)` is at `t = -((0 + -1) - -1) / -1 = 0`, the point
/// `(1, 0.25)`, within 0.5 of the previous `(1, 0)` on both axes, so it is
/// dropped; `(1, 0.25)` itself (`d = 0`, inside) is dropped the same way.
/// `(0,1)` lands at index 2 with its input bit (3), over the dropped
/// points' bit.
#[test]
fn clip_polygon_drops_points_within_epsilon() {
    let input = [p2(0.0, 0.0), p2(2.0, 0.0), p2(1.0, 0.25), p2(0.0, 1.0)];
    let line = Line { n: [f(-1.0), f(0.0)], c: f(-1.0) };
    let (mut mask, mut crossed, mut out) = (0b1000u32, false, Vec::new());
    assert_eq!(clip_polygon(&mut fpu(), &input, &line, 12, &mut mask, &mut crossed, f(0.5), &mut out), 3);
    assert_eq!(out, [p2(0.0, 0.0), p2(1.0, 0.0), p2(0.0, 1.0)]);
    assert_eq!(mask, 0b0110);
}

/// `0x11e5e0` with the unit sphere at the origin. From `(-3, 0, 0)`:
/// `c = 9 - 1 = 8`, `b = -3 L`, `a = L^2` for a segment of length `L` along
/// `+x`. `L = 1`: `disc = 9 - 8 = 1`, `e = -1 + 3 = 2`, `1 > 4` fails.
/// `L = 2` (touching): `disc = 36 - 32 = 4`, `e = 2`, `4 > 4` fails.
/// `L = 3`: `disc = 81 - 72 = 9`, `e = 0`, `9 > 0` holds. Heading away
/// (`b >= 0`) fails; starting inside holds at once.
#[test]
fn segment_reaches_sphere_as_retail() {
    let t = |s: [f32; 3], d: [f32; 3]| segment_reaches_sphere(&mut fpu(), s.map(f), d.map(f), [f(0.0); 3], f(1.0));
    assert!(!t([-3.0, 0.0, 0.0], [1.0, 0.0, 0.0]));
    assert!(!t([-3.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
    assert!(t([-3.0, 0.0, 0.0], [3.0, 0.0, 0.0]));
    assert!(!t([-3.0, 0.0, 0.0], [-3.0, 0.0, 0.0]));
    assert!(t([0.5, 0.0, 0.0], [5.0, 5.0, 0.0]));
    assert!(!t([-3.0, 2.0, 0.0], [6.0, 0.0, 0.0]), "passes 2 from the centre");
}

/// A flat wall larger than the decal (half-side 4): every corner is
/// strictly inside every edge, so each clip returns the corners unchanged,
/// none crosses and nothing is queued. The four corners are lifted
/// (`z = 1 * LIFT + 0`), their `(u, v)` the frame's own.
#[test]
fn flat_wall_larger_than_the_decal() {
    let (m, s) = square(4.0);
    let mut fr = standard_frame();
    let soup = run(&m, &mut fr, s, 0, &DecalLimits::RETAIL);
    assert_eq!(soup.polygons, [4]);
    assert_eq!(
        soup.vertices,
        [wv(-1.0, -1.0, LIFT, 0.0, 0.0), wv(1.0, -1.0, LIFT, 1.0, 0.0), wv(1.0, 1.0, LIFT, 1.0, 1.0), wv(-1.0, 1.0, LIFT, 0.0, 1.0)]
    );
    assert_eq!(fr.normal_range, [[f(0.0); 2], [f(0.0); 2], [f(1.0); 2]], "no bend, no widening");
}

/// A flat wall smaller than the decal (half-side 0.5): the four edges cut
/// the corners down to the square itself. Edge 1 (`y >= -0.5`) gives
/// `(-1,-0.5) (1,-0.5) (1,1) (-1,1)`; edge 2 (`x <= 0.5`) `(-1,-0.5)
/// (0.5,-0.5) (0.5,1) (-1,1)`; edge 3 (`y <= 0.5`) crosses at
/// `t = 1 / 1.5 = 0.6666667`, `1.5 t` rounding to exactly 1, giving
/// `(-1,0.5) (-1,-0.5) (0.5,-0.5) (0.5,0.5)`; edge 4 (`x >= -0.5`) the
/// square. Every point was made by a clip (mask `0b1111`), so none is
/// lifted; `(u, v)` is `((x + 1) / 2, (y + 1) / 2)`.
#[test]
fn flat_wall_smaller_than_the_decal() {
    let (m, s) = square(0.5);
    let mut fr = standard_frame();
    let soup = run(&m, &mut fr, s, 0, &DecalLimits::RETAIL);
    assert_eq!(soup.polygons, [4]);
    assert_eq!(
        soup.vertices,
        [
            wv(-0.5, 0.5, 0.0, 0.25, 0.75),
            wv(-0.5, -0.5, 0.0, 0.25, 0.25),
            wv(0.5, -0.5, 0.0, 0.75, 0.25),
            wv(0.5, 0.5, 0.0, 0.75, 0.75),
        ]
    );
}

/// Two coplanar floors meeting at `x = 0`. A's shared edge cuts the decal to
/// `x <= 0` (`c = 0 * 2 + -1 * 0 = 0`), crossing, so the sphere test runs
/// from `(0, 2, 0)` along `(0, -4, 0)`: `c = 4 - 1.5^2 = 1.75`, `b = -8`,
/// `a = 16`, `disc = 64 - 28 = 36`, `e = -16 + 8 = -8 < 0`: B is queued.
/// B (angle 0, reach 0) is clipped to `x >= 0` from the other side; its
/// own crossing finds A already listed. The fold points carry `u = 0.5` on
/// both sides and stay on the plane.
#[test]
fn edge_between_two_coplanar_surfaces() {
    let (m, a, _) = pair(false);
    let mut fr = standard_frame();
    let soup = run(&m, &mut fr, a, 0, &DecalLimits::RETAIL);
    assert_eq!(soup.polygons, [4, 4]);
    let mut want = floor_a();
    want.extend([wv(0.0, -1.0, 0.0, 0.5, 0.0), wv(1.0, -1.0, LIFT, 1.0, 0.0), wv(1.0, 1.0, LIFT, 1.0, 1.0), wv(0.0, 1.0, 0.0, 0.5, 1.0)]);
    assert_eq!(soup.vertices, want);
}

/// The lists [`clip_surface`] builds for A of [`pair`]: B reached (A is the
/// seed, already listed), nothing to bend. For the wall B: rejected (its
/// angle `acos(0) = pi / 2` is above 40 degrees, `0.6981317`), so its ring's
/// neighbours are tested (only A across the shared edge, already listed)
/// and it goes on the bend list (within 110 degrees).
#[test]
fn clip_surface_queues_neighbours_and_bend_candidates() {
    let (m, a, b) = pair(true);
    let fr = standard_frame();
    let l = DecalLimits::RETAIL;
    let (mut soup, mut scratch) = (WorkList::new(&l), ClipScratch::new(&l));
    let mut lists = SurfaceLists { reached: vec![a], bend: Vec::new() };
    let kind = &KINDS[0];
    clip_surface(&m, &mut fpu(), &fr, &mut soup, &mut scratch, &ClipArgs { surface: a, radius: fr.radius, kind }, Some(&mut lists), &l);
    assert_eq!(lists, SurfaceLists { reached: vec![a, b], bend: vec![] });
    assert_eq!(soup.vertices, floor_a());
    clip_surface(&m, &mut fpu(), &fr, &mut soup, &mut scratch, &ClipArgs { surface: b, radius: fr.radius, kind }, Some(&mut lists), &l);
    assert_eq!(lists, SurfaceLists { reached: vec![a, b], bend: vec![b] });
    assert_eq!(soup.polygons, [4], "the wall is not clipped against the flat frame");
}

/// Expected for B of [`pair`]`(true)` and B of [`corner`] after the bend:
/// the hinge is the shared edge, from `(0,-2,0)` to the other end, axis
/// `(0, 1, 0)`. `G x F = (-1,0,0) x (0,0,1) = (0, 1, 0)`, `. axis = 1`, not
/// below 0, so the sign is -1 and the turn is `-acos(0)`: `sin = -1`, `cos`
/// a residue of the x87's `pi / 2` (below `1e-15`). Up turns to
/// `(-1, 0, cos)`, forward to `(cos, 0, 1)`, left stays `(0, 1, 0)`, the
/// position stays the origin; the bent frame is axis 0 sign 0, the `(z, y)`
/// projection, with the standard corners.
fn assert_bent_onto_wall_b(b: &Basis) {
    let close = |a: [u32; 3], w: [f32; 3]| a.iter().zip(w).all(|(&x, w)| (v(x) - w).abs() < 1e-15);
    assert!(close(b.up, [-1.0, 0.0, 0.0]), "{:?}", b.up.map(v));
    assert!(close(b.forward, [0.0, 0.0, 1.0]), "{:?}", b.forward.map(v));
    assert_eq!(b.left.map(v), [0.0, 1.0, 0.0]);
    assert_eq!(b.position.map(v), [0.0, 0.0, 0.0]);
    assert_eq!((b.up[0], b.forward[2], b.scale), (f(-1.0), f(1.0), f(1.0)), "the exact entries");
}

#[test]
fn bend_basis_turns_about_the_hinge() {
    let fr = standard_frame();
    let b = bend_basis(&mut fpu(), &fr, [f(-1.0), f(0.0), f(0.0), f(0.0)], [f(0.0), f(-2.0), f(0.0)], [f(0.0), f(2.0), f(0.0)]).unwrap();
    assert_bent_onto_wall_b(&b);
    let mut bent = Frame::default();
    frame_build(&mut fpu(), &b, fr.extents_in, &mut bent);
    assert_eq!((bent.axis, bent.sign), (0, 0));
    assert_eq!(bent.corners, fr.corners);
    assert_eq!(bent.inv_det, f(0.25));
    // A hinge of two equal points is shorter than 1e-4: no bend.
    assert!(bend_basis(&mut fpu(), &fr, [f(-1.0), f(0.0), f(0.0), f(0.0)], [f(0.0); 3], [f(0.0); 3]).is_none());
}

/// B of [`pair`]`(true)` against the bent frame, in `(z, y)`: its first
/// three edges hold every corner strictly inside; the shared edge (from
/// `(0, 2)` to `(0, -2)`, `n = (1, 0)`, `c = 0`) cuts to `z >= 0`, giving
/// `(0,-1) (1,-1) (1,1) (0,1)`, mask `0b1001`. On B's plane
/// `(-1, 0, 0, 0)`, `x = (0 - 0 z - 0 y) / -1 = -0`; the two corners are
/// lifted to `x = -1 * LIFT + -0`.
fn wall_b() -> [WorkVertex; 4] {
    [wv(-0.0, -1.0, 0.0, 0.5, 0.0), wv(-LIFT, -1.0, 1.0, 1.0, 0.0), wv(-LIFT, 1.0, 1.0, 1.0, 1.0), wv(-0.0, 1.0, 0.0, 0.5, 1.0)]
}

/// A floor and a wall meeting at `x = 0`: A as in the coplanar case; B
/// rejected and bent onto (see [`assert_bent_onto_wall_b`]). B's hinge: its
/// ring's edges score `(0, 2)` (taken), `(2, 2)`, `(0, 2)` (a tie, taken),
/// then the shared edge `(0, 0)` (taken). The texture runs on round the
/// fold: `u = 0.5` on the edge, 1 at the wall's top corners.
#[test]
fn edge_between_two_angled_surfaces() {
    let (m, a, _) = pair(true);
    let mut fr = standard_frame();
    let soup = run(&m, &mut fr, a, 0, &DecalLimits::RETAIL);
    assert_eq!(soup.polygons, [4, 4]);
    let mut want = floor_a();
    want.extend(wall_b());
    assert_eq!(soup.vertices, want);
    assert_eq!(fr.normal_range[0], [f(-1.0), f(0.0)]);
    assert_eq!(fr.normal_range[1], [f(0.0), f(0.0)]);
    assert_eq!(fr.normal_range[2][1], f(1.0));
    assert!(v(fr.normal_range[2][0]).abs() < 1e-15, "the bent normal's z, cos(-pi/2)");
}

/// An inside corner: A clipped to the quadrant `x, y <= 0` by its two
/// shared edges (B queued from the first, C from the second: from
/// `(-2, 0, 0)` along `(2, 0, 0)`, `c = 1.75`, `b = -4`, `a = 4`,
/// `disc = 9`, `e = 0`, `9 > 0`). The walls are 90 degrees from each
/// other, so they are two groups, B first. B bends as in
/// [`edge_between_two_angled_surfaces`] and is cut to `z >= 0`, `y <= 0`.
/// C's hinge is A's edge walked from `(0,0,0)` to `(-2,0,0)`, axis
/// `(-1, 0, 0)`; `G x F = (-1, 0, 0)`, `. axis = 1`, sign -1: up turns to
/// `(0, -1, cos)`, left to `(0, cos, 1)`, the `(x, z)` projection; C is
/// cut to `x <= 0`, `z >= 0`, its `y = (0 - 0 x - 0 z) / -1 = -0`.
#[test]
fn inside_corner_bends_onto_both_walls() {
    let (m, [a, ..]) = corner();
    let mut fr = standard_frame();
    let soup = run(&m, &mut fr, a, 0, &DecalLimits::RETAIL);
    assert_eq!(soup.polygons, [4, 4, 4]);
    let want = [
        // A: `(-1,0) (-1,-1) (0,-1) (0,0)`, mask `0b1101`.
        wv(-1.0, 0.0, 0.0, 0.0, 0.5),
        wv(-1.0, -1.0, LIFT, 0.0, 0.0),
        wv(0.0, -1.0, 0.0, 0.5, 0.0),
        wv(0.0, 0.0, 0.0, 0.5, 0.5),
        // B in `(z, y)`: `(0,0) (0,-1) (1,-1) (1,0)`, mask `0b1011`.
        wv(-0.0, 0.0, 0.0, 0.5, 0.5),
        wv(-0.0, -1.0, 0.0, 0.5, 0.0),
        wv(-LIFT, -1.0, 1.0, 1.0, 0.0),
        wv(-0.0, 0.0, 1.0, 1.0, 0.5),
        // C in `(x, z)`: `(-1,0) (0,0) (0,1) (-1,1)`, mask `0b0111`.
        wv(-1.0, -0.0, 0.0, 0.0, 0.5),
        wv(0.0, -0.0, 0.0, 0.5, 0.5),
        wv(0.0, -0.0, 1.0, 0.5, 1.0),
        wv(-1.0, -LIFT, 1.0, 0.0, 1.0),
    ];
    assert_eq!(soup.vertices, want);
    assert_eq!(fr.normal_range[0], [f(-1.0), f(0.0)]);
    assert_eq!(fr.normal_range[1], [f(-1.0), f(0.0)]);
    assert_eq!(fr.normal_range[2][1], f(1.0));
}

/// The work list full: with room for 6 vertices A's 4 fit and B's 4 do not
/// (`4 > 6 - 4`), so B's polygon is dropped whole. With 8 both fit.
#[test]
fn full_work_list_drops_the_polygon() {
    let (m, a, _) = pair(false);
    let six = DecalLimits { work_vertices: 6, ..DecalLimits::RETAIL };
    let soup = run(&m, &mut standard_frame(), a, 0, &six);
    assert_eq!(soup.polygons, [4]);
    assert_eq!(soup.vertices, floor_a());
    let eight = DecalLimits { work_vertices: 8, ..DecalLimits::RETAIL };
    assert_eq!(run(&m, &mut standard_frame(), a, 0, &eight).polygons, [4, 4]);
}

/// The surface list full: with room for one surface (the seed) the shared
/// edge's crossing queues nothing, so B is never clipped.
#[test]
fn full_surface_list_queues_nothing() {
    let (m, a, _) = pair(false);
    let one = DecalLimits { work_surfaces: 1, ..DecalLimits::RETAIL };
    let soup = run(&m, &mut standard_frame(), a, 0, &one);
    assert_eq!(soup.polygons, [4]);
    assert_eq!(soup.vertices, floor_a());
}

/// A surface flagged within `0x2b` takes no decal (`0x17e150`), but its
/// neighbours are queued: the coplanar pair with A flagged builds B only.
#[test]
fn flagged_surface_refuses_but_still_queues() {
    let (mut m, a, _) = pair(false);
    m.surfaces[a.get() as usize].flags = 0x01;
    let soup = run(&m, &mut standard_frame(), a, 0, &DecalLimits::RETAIL);
    assert_eq!(soup.polygons, [4]);
    assert_eq!(soup.vertices[0], wv(0.0, -1.0, 0.0, 0.5, 0.0));
    m.surfaces[a.get() as usize].flags = 0x04;
    assert_eq!(run(&m, &mut standard_frame(), a, 0, &DecalLimits::RETAIL).polygons, [4, 4], "bit 2 is not one of 0x2b");
}

/// A surface 1 below the frame's plane: angle 0, but every vertex is 1 off,
/// not under `1 * 0.05`, so it is not clipped and goes on the bend list.
/// Its bend is by angle 0 (the normals are bit-equal), leaving the plane 1
/// off, so the bent clip refuses it the same way: nothing is built.
#[test]
fn out_of_reach_surface_builds_nothing() {
    let mut m = Mesh::new(&[[-4.0, -4.0, -1.0], [4.0, -4.0, -1.0], [4.0, 4.0, -1.0], [-4.0, 4.0, -1.0]]);
    let s = m.add_surface(&[0, 1, 2, 3], [0.0, 0.0, 1.0, -1.0]);
    let fr = standard_frame();
    let l = DecalLimits::RETAIL;
    let (mut soup, mut scratch) = (WorkList::new(&l), ClipScratch::new(&l));
    let mut lists = SurfaceLists { reached: vec![s], bend: Vec::new() };
    clip_surface(&m, &mut fpu(), &fr, &mut soup, &mut scratch, &ClipArgs { surface: s, radius: fr.radius, kind: &KINDS[0] }, Some(&mut lists), &l);
    assert_eq!(lists.bend, [s]);
    assert!(soup.polygons.is_empty());
    let mut fr = standard_frame();
    assert!(run(&m, &mut fr, s, 0, &l).vertices.is_empty());
}

/// A zero-length edge in the ring (two vertices at `(4, -4, 0)`): its
/// length is below `1e-4`, so the clip's count drops to 0 and the ring walk
/// stops there (`0x17e0c5`): no polygon, though every corner was inside.
#[test]
fn degenerate_edge_empties_the_polygon() {
    let mut m = Mesh::new(&[[-4.0, -4.0, 0.0], [4.0, -4.0, 0.0], [4.0, -4.0, 0.0], [4.0, 4.0, 0.0], [-4.0, 4.0, 0.0]]);
    let s = m.add_surface(&[0, 1, 2, 3, 4], FLOOR);
    assert!(run(&m, &mut standard_frame(), s, 0, &DecalLimits::RETAIL).polygons.is_empty());
}

/// A painted sign (type 3) neither bends nor takes surfaces past 10
/// degrees: the floor and wall build the floor's polygon only.
#[test]
fn painted_sign_does_not_bend() {
    assert!(!KINDS[3].bends);
    let (m, a, _) = pair(true);
    let mut fr = standard_frame();
    let soup = run(&m, &mut fr, a, 3, &DecalLimits::RETAIL);
    assert_eq!(soup.vertices, floor_a());
    assert_eq!(fr.normal_range[0], [f(0.0), f(0.0)]);
}

#[test]
fn kind_table_holds_the_image_rows() {
    assert_eq!(KINDS[0], DecalKind { clip_angle: f(40.0), bend_angle: f(110.0), neighbour_reach: f(1.5), bends: true });
    assert_eq!(KINDS[3], DecalKind { clip_angle: f(10.0), bend_angle: f(10.0), neighbour_reach: f(1.5), bends: false });
    assert_eq!(DecalKind::of(4), None);
}

/// A type past the table is a gap (it panics under `H2_GAPS=panic`, which
/// every xtask run sets) and otherwise builds nothing.
#[test]
fn unknown_kind_is_a_gap() {
    let (m, s) = square(4.0);
    let result = std::panic::catch_unwind(|| run(&m, &mut standard_frame(), s, 4, &DecalLimits::RETAIL));
    if let Ok(soup) = result {
        assert!(soup.vertices.is_empty());
    }
}

/// Gather empties the work list first (`0x17fd4d`), so a link never sees the
/// last link's polygons.
#[test]
fn gather_starts_from_an_empty_work_list() {
    let (m, s) = square(4.0);
    let l = DecalLimits::RETAIL;
    let t = tag(0);
    let mut soup = WorkList::new(&l);
    soup.vertices.push(WorkVertex::default());
    soup.polygons.push(1);
    let mut scratch = ClipScratch::new(&l);
    gather(&m, &mut fpu(), &GatherArgs { tag: &t, seed: s }, &mut standard_frame(), &mut soup, &mut scratch, &l);
    assert_eq!(soup.polygons, [4]);
}
