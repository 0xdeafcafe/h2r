//! The view's portal flood (`0x00173130`, its walk `0x00172840`, the
//! portal projection `0x00173520` and the window merge `0x00172c70`;
//! docs/engine/native-render/world/native-visibility.md, "The flood"), and the potentially
//! visible set of mode 2 (`0x001733e0`, `0x0016de20`).
//!
//! The flood is breadth first from the camera's cluster. A node is a
//! cluster seen through a window: a convex polygon on the screen and its
//! bounding rectangle, and the portals its path has crossed. Through each
//! of the cluster's portals that faces away from the camera, is open, and
//! has not been crossed on the path, the portal's projected polygon is
//! clipped to the node's window; three or more corners left make a node in
//! the cluster across. A cluster is visible when a node reaches it. Each
//! cluster's windows are then merged pairwise where their union is not much
//! larger than the two, and each window left makes a frustum objects are
//! tested against ([`super::frusta`]).
//!
//! Every pool and list has the guest's size, and a full one drops what
//! does not fit where the guest does; none fails the flood
//! (docs/engine/native-render/world/native-visibility.md, "Limits").
//!
//! The arithmetic is the guest's, operation for operation: the view record's
//! basis and translation (`0x000441b0`, `0x00141590`, `0x00030bf0`), the
//! vertices into view space (`0x001429d0`, SSE single precision), the near
//! clip at depth `0.0078125` (`0x0011fc80`), screen units that are tangents
//! (`x * (-1 / z)`), and the window clip (`0x0023a2b0`, `0x0023a430`: edge
//! normals by x87 `fsqrt`, a `1e-4` tolerance, and a winding it assumes).
//! The differential ([`super::parity`]) holds it to the guest's bits.

use std::collections::VecDeque;

use frame_scene::RenderCamera;

use super::Decline;
use super::graph::{Portal, PortalGraph, portal_flags};

/// A point on the screen, normalised device units (x right, y up).
pub type Point = [f32; 2];

/// Nodes the guest's pool holds (`0x00172840`'s count against `0x100`):
/// a portal met with the pool full makes no node.
pub const MAX_NODES: usize = 256;
/// Nodes its ring queue holds at once (256 slots, one kept free): a node
/// made with the queue full is kept but not walked from.
pub const MAX_QUEUED: usize = 255;
/// The most corners its vertex pools may hold with room for another window
/// (`0x1400`, less the `0x40` each new window reserves): past it a portal
/// makes no node. The projected portals (`0x00173520`) have a pool of the
/// same size, past which a portal not yet projected is skipped.
pub const MAX_WINDOW_CORNERS: usize = 0x1400 - 0x40;
/// Corners a clipped polygon holds (the clips' output capacity, `0x40` to
/// `0x0011fc80` and `0x0023a2b0`): corners past it are dropped.
pub const MAX_CORNERS: usize = 0x40;
/// Visible clusters the region list holds (`0x00172ee0`, `0x001733e0`):
/// the first cluster past it ends the region build.
pub const MAX_REGIONS: usize = 128;
/// Windows the frustum list holds (`0x00172ee0`): the build ends there.
pub const MAX_WINDOWS: usize = 0x200;

/// The pools a flood fills. [`Limits::RETAIL`] is the guest's own, sized
/// for its 70 degree camera; [`Limits::for_window`] scales them for a view
/// that holds several times that solid angle (the headset's cover camera,
/// `native_render::immersive::cover`), so the walk is not cut short while
/// portals are still in view. Retail's pools in a wide view drop the
/// deeper nodes and clusters, which shows as missing geometry along a
/// straight window edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub nodes: usize,
    pub queued: usize,
    pub corners: usize,
    pub regions: usize,
    pub windows: usize,
}

impl Limits {
    pub const RETAIL: Self = Self {
        nodes: MAX_NODES,
        queued: MAX_QUEUED,
        corners: MAX_WINDOW_CORNERS,
        regions: MAX_REGIONS,
        windows: MAX_WINDOWS,
    };

    /// The most clusters a structure holds (the guest's visible-cluster
    /// bits, `0x200`): regions cannot pass it.
    pub const CLUSTERS: usize = 0x200;

    /// The retail pools times `factor`, regions held to [`Self::CLUSTERS`].
    pub const fn scaled(factor: usize) -> Self {
        let r = Self::RETAIL;
        let regions = r.regions * factor;
        Self {
            nodes: r.nodes * factor,
            queued: r.queued * factor + (factor - 1),
            corners: r.corners * factor,
            regions: if regions < Self::CLUSTERS { regions } else { Self::CLUSTERS },
            windows: r.windows * factor,
        }
    }

    /// The pools for a view whose tangent window is `window` (min x, max
    /// x, min y, max y): retail's, scaled by how many times the window's
    /// area holds that of retail's 4:3, 70 degree one (to the next whole
    /// number, at most 16).
    pub fn for_window(window: [f32; 4]) -> Self {
        let width = 2.0 * 35f32.to_radians().tan();
        let retail = width * width * 0.75;
        let area = (window[1] - window[0]) * (window[3] - window[2]);
        if !(area.is_finite() && area > retail) {
            return Self::RETAIL;
        }
        Self::scaled((area / retail).ceil().min(16.0) as usize)
    }
}

/// Values the flood reads from the running image's data, not committed:
/// the scene step reads them each frame (`super::guest::tuning`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// The distance from a portal's plane at or under which the camera
    /// straddles it (the double at `0x0045e060`).
    pub straddle: f64,
    /// How far a straddled portal's rectangle is widened (`0x0045dfa0`).
    pub widen: f32,
    /// Two windows merge when this times the sum of their areas exceeds
    /// the area of their union (`0x0043ff08`).
    pub merge: f32,
    /// The image's projection rows (`0x00440b94`): per row the two axes
    /// the straddle foot test drops the polygon onto (row `2 * axis + 1`
    /// when the plane normal's largest component is positive, else
    /// `2 * axis`).
    pub rows: super::sphere::Rows,
}

/// The tolerance `0x00173910` passes the polygon test `0x0023a220`
/// (`push 0x38d1b717`).
const FOOT_TOLERANCE: f32 = f32::from_bits(0x38d1_b717);

/// A screen rectangle: min x, max x, min y, max y.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect(pub [f32; 4]);

impl Rect {
    /// The whole view.
    pub const SCREEN: Rect = Rect([-1.0, 1.0, -1.0, 1.0]);

    pub fn bounds(points: &[Point]) -> Self {
        let mut r = [
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];
        for &[x, y] in points {
            r = [r[0].min(x), r[1].max(x), r[2].min(y), r[3].max(y)];
        }
        Rect(r)
    }

    /// The guest's overlap test, edges touching included; a NaN edge does
    /// not overlap.
    pub fn overlaps(&self, other: &Rect) -> bool {
        let ([a0, a1, b0, b1], [c0, c1, d0, d1]) = (self.0, other.0);
        a1 >= c0 && c1 >= a0 && b1 >= d0 && d1 >= b0
    }

    pub fn union(&self, other: &Rect) -> Rect {
        let ([a0, a1, b0, b1], [c0, c1, d0, d1]) = (self.0, other.0);
        Rect([a0.min(c0), a1.max(c1), b0.min(d0), b1.max(d1)])
    }

    pub fn area(&self) -> f32 {
        let [x0, x1, y0, y1] = self.0;
        (y1 - y0) * (x1 - x0)
    }

    fn widened(&self, by: f32) -> Rect {
        let [x0, x1, y0, y1] = self.0;
        Rect([x0 - by, x1 + by, y0 - by, y1 + by])
    }

    /// Its corners, counter-clockwise from min x, min y.
    pub fn corners(&self) -> Vec<Point> {
        let [x0, x1, y0, y1] = self.0;
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }
}

/// `0x00030bf0`: a vector scaled to unit length. The length is an x87
/// `fsqrt` of the sum of squares in double precision, stored as a single;
/// a vector shorter than `1e-4` is left as it is.
pub(super) fn retail_normalize(v: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = v.map(f64::from);
    let length = ((x * x + y * y) + z * z).sqrt();
    if f64::from(TOLERANCE) > length.abs() {
        return v;
    }
    let inverse = 1.0f32 / length as f32;
    [v[0] * inverse, inverse * v[1], inverse * v[2]]
}

/// `[0x0045dbdc]`: the guest's length and edge tolerance, `1e-4`.
const TOLERANCE: f32 = f32::from_bits(0x38d1_b717);
/// The depth the flood's near clip keeps portals beyond (`0x3c000000`).
const NEAR_DEPTH: f32 = 0.0078125;

/// The camera as the flood sees it: the view record's matrix
/// (`0x000441b0`'s, which `0x001429d0` applies) and its screen window. View
/// space looks down -z; a screen point is `(x, y) * (-1 / z)`, in tangent
/// units, so the window is the view's tangent extents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub position: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    forward: [f32; 3],
    /// The matrix's rows by input component: the view x, y and z a world
    /// x contributes, then y, then z.
    rows: [[f32; 3]; 3],
    /// The matrix's translation.
    translation: [f32; 3],
    /// The view's tangent extents: min x, max x, min y, max y
    /// (the record's `+0xa0`).
    pub window: [f32; 4],
    pub near: f32,
    pub far: f32,
}

impl Lens {
    pub fn new(camera: &RenderCamera) -> Option<Self> {
        if !camera.is_usable() {
            return None;
        }
        let t = (camera.fov * 0.5).tan();
        let [sx, sy, ox, oy] =
            camera
                .projection_xy
                .unwrap_or([1.0 / (t * camera.aspect()), 1.0 / t, 0.0, 0.0]);
        if !(sx.is_finite() && sy.is_finite() && sx > 0.0 && sy > 0.0) {
            return None;
        }
        let window = [
            (-1.0 + ox) / sx,
            (1.0 + ox) / sx,
            (-1.0 + oy) / sy,
            (1.0 + oy) / sy,
        ];
        let [f0, f1, f2] = camera.forward;
        let up = retail_normalize(camera.up);
        let behind = retail_normalize([0.0 - f0, 0.0 - f1, 0.0 - f2]);
        // `0x000441b0`: right is up x behind, normalised.
        let right = retail_normalize([
            up[1] * behind[2] - up[2] * behind[1],
            up[2] * behind[0] - behind[2] * up[0],
            up[0] * behind[1] - up[1] * behind[0],
        ]);
        let basis = [right, up, behind];
        let finite = basis.iter().flatten().all(|c| c.is_finite());
        finite.then(|| {
            Self::with_basis(camera.position, basis, window, camera.near, camera.far)
        })
    }

    /// `0x00141590`: the matrix of a frame of three axes (view x, y, z in
    /// world terms) at `position`, whose translation is each axis's dot with
    /// the negated position in the guest's order.
    fn with_basis(
        position: [f32; 3],
        [v0, v1, v2]: [[f32; 3]; 3],
        window: [f32; 4],
        near: f32,
        far: f32,
    ) -> Self {
        let [mx, my, mz] = position.map(|c| 0.0 - c);
        let translation = [
            ((v0[2] * mz) + (v0[0] * mx)) + (v0[1] * my),
            ((v1[2] * mz) + (v1[0] * mx)) + (my * v1[1]),
            ((v2[0] * mx) + (v2[2] * mz)) + (v2[1] * my),
        ];
        Self {
            position,
            right: v0,
            up: v1,
            forward: v2.map(|c| 0.0 - c),
            rows: [
                [v0[0], v1[0], v2[0]],
                [v0[1], v1[1], v2[1]],
                [v0[2], v1[2], v2[2]],
            ],
            translation,
            window,
            near,
            far,
        }
    }

    /// A light frustum already supplies its world axes and bounds in tangent units.
    pub(super) fn from_tangents(
        position: [f32; 3],
        [right, up, forward]: [[f32; 3]; 3],
        [left, right_edge, bottom, top]: [f32; 4],
        near: f32,
        far: f32,
    ) -> Option<Self> {
        let finite = [position, right, up, forward].into_iter().flatten().all(f32::is_finite)
            && [left, right_edge, bottom, top].into_iter().all(f32::is_finite)
            && right_edge > left
            && top > bottom;
        (finite && near.is_finite() && near > 0.0 && far.is_finite() && far > 0.0).then(|| {
            Self::with_basis(
                position,
                [right, up, forward.map(|c| 0.0 - c)],
                [left, right_edge, bottom, top],
                near,
                far,
            )
        })
    }

    /// `0x001429d0`: world to view space, as the SSE code adds it.
    pub fn to_view(&self, p: [f32; 3]) -> [f32; 3] {
        let [x, y, z] = self.rows;
        let t = self.translation;
        [0, 1, 2].map(|k| (p[0] * x[k] + p[1] * y[k]) + (p[2] * z[k] + t[k]))
    }

    /// The view's right, up and forward axes.
    pub fn axes(&self) -> [[f32; 3]; 3] {
        [self.right, self.up, self.forward]
    }

    /// The record's frame: the world vectors of the view's x, y and z axes
    /// (right, up and behind), as `0x000441b0` stores them.
    pub fn frame(&self) -> [[f32; 3]; 3] {
        let r = self.rows;
        [0, 1, 2].map(|j| [r[0][j], r[1][j], r[2][j]])
    }

    /// The view's window as a screen rectangle.
    pub fn screen(&self) -> Rect {
        Rect(self.window)
    }
}

/// How the camera stands to a portal's plane (`0x00173890`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facing {
    /// Behind the plane: the portal is crossed from its first cluster.
    Back,
    /// In front: crossed from its second.
    Front,
    /// On the plane, or the portal clipped to one or two corners: crossed
    /// either way.
    Straddle,
}

/// A portal projected for the view (`0x00173520`).
#[derive(Clone, Debug, PartialEq)]
pub struct Projected {
    pub facing: Facing,
    pub rect: Rect,
    pub polygon: Vec<Point>,
}

/// The camera's signed distance from the plane, in the guest's order.
fn plane_distance(plane: [f32; 4], p: [f32; 3]) -> f64 {
    let [nx, ny, nz, d] = plane.map(f64::from);
    let [x, y, z] = p.map(f64::from);
    ((z * nz + y * ny) + nx * x) - d
}

/// `0x0011fc80` with the view's near plane `(0, 0, -1, 0)` and the offset
/// [`NEAR_DEPTH`]: the corners of a view-space polygon at least that deep,
/// each edge that crosses cut where `t = d0 / (d0 - d1)`. The guest stops
/// for good at [`MAX_CORNERS`] corners.
fn clip_near(points: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let depth = |p: &[f32; 3]| (0.0 - p[2]) - NEAR_DEPTH;
    let mut out = Vec::with_capacity(points.len() + 1);
    let Some(mut prev) = points.last() else {
        return out;
    };
    let mut d_prev = depth(prev);
    for cur in points {
        let d_cur = depth(cur);
        let (inside_cur, inside_prev) = (d_cur >= 0.0, d_prev >= 0.0);
        if inside_cur != inside_prev {
            if out.len() >= MAX_CORNERS {
                return out;
            }
            let t = d_prev / (d_prev - d_cur);
            out.push([0, 1, 2].map(|k| (cur[k] - prev[k]) * t + prev[k]));
        }
        if inside_cur {
            if out.len() >= MAX_CORNERS {
                return out;
            }
            out.push(*cur);
        }
        prev = cur;
        d_prev = d_cur;
    }
    out
}

/// Whether the foot of the camera on the portal's plane is inside its
/// polygon (`0x00173910`, whose test is `0x0023a220`). The foot is the eye
/// plus the normal times the negated single-precision distance
/// (`((z·nz + y·ny) + x·nx) − d`). The polygon and the foot are dropped
/// onto the two axes the image's projection row for the normal's largest
/// component and its sign picks (`0x00120850` picks the component). The foot
/// is inside when no edge has it more than the tolerance outside the
/// edge's right: `−tolerance > (py − ay)·(bx − ax) − (px − ax)·(by − ay)`
/// fails for every edge. NaN is inside.
fn foot_inside(portal: &Portal, eye: [f32; 3], rows: &super::sphere::Rows) -> bool {
    let [nx, ny, nz, d] = portal.plane;
    let abs = [nx.abs(), ny.abs(), nz.abs()];
    let axis = if abs[2] >= abs[1] && abs[2] >= abs[0] {
        2
    } else if abs[1] >= abs[0] {
        1
    } else {
        0
    };
    let n = [nx, ny, nz];
    let t = 0.0 - ((((eye[2] * nz) + (eye[1] * ny)) + (eye[0] * nx)) - d);
    let foot = [0, 1, 2].map(|i| n[i] * t + eye[i]);
    let [u, v] = rows[2 * axis + usize::from(n[axis] > 0.0)].map(usize::from);
    let f = [foot[u], foot[v]];
    let points: Vec<Point> = portal.vertices.iter().map(|p| [p[u], p[v]]).collect();
    let tolerance = 0.0 - FOOT_TOLERANCE;
    (0..points.len()).all(|i| {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        let c = (f[1] - a[1]) * (b[0] - a[0]) - (f[0] - a[0]) * (b[1] - a[1]);
        !(tolerance > c)
    })
}

/// Projects `portal` for the view; `None` when it is culled: behind the
/// near plane, beyond the far one, or wholly clipped away with the camera
/// off its plane.
pub fn project(portal: &Portal, lens: &Lens, tuning: &Tuning) -> Option<Projected> {
    project_costed(portal, lens, tuning).0
}

/// [`project`] and the corners it takes from the projection pool: a
/// portal culled before its polygon is filled keeps the [`MAX_CORNERS`]
/// `0x00173520` reserves, any other its polygon's corners.
fn project_costed(portal: &Portal, lens: &Lens, tuning: &Tuning) -> (Option<Projected>, usize) {
    let distance = plane_distance(portal.plane, lens.position);
    let view: Vec<[f32; 3]> = portal.vertices.iter().map(|&v| lens.to_view(v)).collect();
    let clipped = clip_near(&view);
    let (facing, inside) = if distance.abs() > tuning.straddle {
        match clipped.len() {
            0 => return (None, MAX_CORNERS),
            1 | 2 => (Facing::Straddle, false),
            // `0x00173890` stores the x87 sum as a single (`fst dword`) and
            // tests that copy's sign; the straddle compare takes the double.
            _ if (distance as f32) < 0.0 => (Facing::Back, false),
            _ => (Facing::Front, false),
        }
    } else {
        let inside = foot_inside(portal, lens.position, &tuning.rows);
        if !inside && clipped.is_empty() {
            return (None, MAX_CORNERS);
        }
        (Facing::Straddle, inside)
    };
    // `0x00173520`: the nearest depth is the least of `0 - z`, and a corner's
    // tangents are its x and y times `-1 / z`.
    let mut nearest = clipped.iter().map(|v| 0.0 - v[2]).fold(f32::MAX, f32::min);
    let mut polygon: Vec<Point> = clipped
        .iter()
        .map(|&[x, y, z]| {
            let inverse = -1.0f32 / z;
            [x * inverse, y * inverse]
        })
        .collect();
    if facing == Facing::Back {
        polygon.reverse();
    }
    let mut rect = Rect::bounds(&polygon);
    if facing == Facing::Straddle {
        if inside {
            nearest = nearest.min(tuning.straddle as f32);
            rect = lens.screen();
        } else {
            rect = rect.widened(tuning.widen);
        }
        polygon = rect.corners();
    }
    let cost = polygon.len();
    if nearest > lens.far {
        return (None, cost);
    }
    (
        Some(Projected {
            facing,
            rect,
            polygon,
        }),
        cost,
    )
}

/// How a point stands to a clip line: beyond `tolerance` on the inside
/// (1), beyond it on the outside (0), or within it (-1) (`0x0023a430`).
fn side(distance: f32, tolerance: f32) -> i8 {
    if distance > tolerance {
        1
    } else if (0.0 - tolerance) > distance {
        0
    } else {
        -1
    }
}

/// `0x0023a430`: `subject` clipped to the half plane `a x + b y >= c`. All
/// inside or on it returns it whole, none inside nothing; otherwise each
/// edge from an outside corner to an inside one (or back) is cut where
/// the line meets it, but only when the edge is not nearly parallel to the
/// line (`1e-4`). The guest stops adding at `max` corners.
fn clip_half_plane(subject: &[Point], [a, b, c]: [f32; 3], tolerance: f32, max: usize) -> Vec<Point> {
    let n = subject.len();
    let sides: Vec<i8> = subject
        .iter()
        .map(|p| side(((p[1] * b) + (p[0] * a)) - c, tolerance))
        .collect();
    let inside = sides.iter().filter(|&&s| s == 1).count();
    let outside = sides.iter().filter(|&&s| s == 0).count();
    if outside == 0 {
        return subject.to_vec();
    }
    if inside == 0 {
        return Vec::new();
    }
    let parallel = |denominator: f32| !(denominator < -TOLERANCE || denominator > TOLERANCE);
    let mut out = Vec::with_capacity(n + 1);
    for i in 0..n {
        let (cur, prev) = (subject[i], subject[(i + n - 1) % n]);
        let (s_cur, s_prev) = (sides[i], sides[(i + n - 1) % n]);
        if s_cur == 0 {
            if s_prev != 1 {
                continue;
            }
            let (dx, dy) = (cur[0] - prev[0], cur[1] - prev[1]);
            let denominator = (a * dx) + (b * dy);
            if !parallel(denominator) && out.len() < max {
                let t = (((cur[1] * b) + (cur[0] * a)) - c) / denominator;
                out.push([cur[0] - dx * t, cur[1] - dy * t]);
            }
            continue;
        }
        if s_cur == 1 && s_prev == 0 {
            let (dx, dy) = (prev[0] - cur[0], prev[1] - cur[1]);
            let denominator = (a * dx) + (b * dy);
            if !parallel(denominator) && out.len() < max {
                let t = (((prev[0] * a) + (prev[1] * b)) - c) / denominator;
                out.push([prev[0] - dx * t, prev[1] - dy * t]);
            }
        }
        if out.len() < max {
            out.push(cur);
        }
    }
    out
}

/// `0x0023a2b0` as the flood calls it (`0x00173380`): `subject` clipped to
/// the convex `window`, which must wind counter-clockwise. Each of the
/// window's edges, from its previous corner to its own, is normalised by an
/// x87 `fsqrt` (an edge shorter than `1e-4` clips nothing) and clips by its
/// half plane to `1e-4`; at most [`MAX_CORNERS`] corners are kept.
pub fn clip(subject: &[Point], window: &[Point]) -> Vec<Point> {
    let n = window.len();
    let mut points = subject.to_vec();
    for i in 0..n {
        if points.is_empty() {
            break;
        }
        let (previous, edge) = (window[(i + n - 1) % n], window[i]);
        let dy = previous[1] - edge[1];
        let dx_exact = f64::from(edge[0]) - f64::from(previous[0]);
        let dx = dx_exact as f32;
        let length = (dx_exact * f64::from(dx) + f64::from(dy) * f64::from(dy)).sqrt();
        if f64::from(TOLERANCE) > length.abs() || length as f32 == 0.0 {
            continue;
        }
        let inverse = 1.0f32 / length as f32;
        let (a, b) = (inverse * dy, inverse * dx);
        let c = (edge[1] * b) + (a * edge[0]);
        points = clip_half_plane(&points, [a, b, c], TOLERANCE, MAX_CORNERS);
    }
    points
}

/// Which portals are open: the guest's per-portal bits at `[0x004f93a4]`
/// (doors and other devices close them).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenPortals(pub Vec<u32>);

impl OpenPortals {
    pub fn all(portals: usize) -> Self {
        Self(vec![u32::MAX; portals.div_ceil(32)])
    }

    pub fn is_open(&self, portal: u16) -> bool {
        self.0
            .get(usize::from(portal) / 32)
            .is_some_and(|w| w & (1u32 << (portal % 32)) != 0)
    }
}

/// What a flood or a set saw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reached {
    /// Visible clusters, in the guest's region order: for the flood, the
    /// order of each cluster's newest node ([`Walk::add_regions`]).
    pub clusters: Vec<u16>,
    /// The windows left after merging, in the guest's window order, which
    /// the object frusta are built from. A window whose rectangle makes no
    /// frustum is kept: it takes a slot of the guest's list all the same.
    /// Empty for the potentially visible set, which does not clip.
    pub windows: Vec<(u16, Rect)>,
}

struct Node {
    cluster: u16,
    rect: Rect,
    polygon: Vec<Point>,
    crossed: [u32; 16],
}

/// The nodes one flood made, in the order it made them, and each node's
/// window after the merge (`None` once merged into another).
pub struct Walk {
    nodes: Vec<Node>,
    windows: Vec<Option<Rect>>,
}

/// The portal flood from `start` (mode 0): the walk, then its regions.
pub fn flood(
    graph: &PortalGraph,
    lens: &Lens,
    tuning: &Tuning,
    open: &OpenPortals,
    start: u16,
) -> Result<Reached, Decline> {
    flood_with(graph, lens, tuning, open, start, Limits::RETAIL)
}

/// [`flood`] with the pools of `limits`.
pub fn flood_with(
    graph: &PortalGraph,
    lens: &Lens,
    tuning: &Tuning,
    open: &OpenPortals,
    start: u16,
    limits: Limits,
) -> Result<Reached, Decline> {
    let mut reached = Reached::default();
    walk_with(graph, lens, tuning, open, start, limits)?.add_regions_with(&mut reached, limits);
    Ok(reached)
}

/// `0x00172840` and the merge `0x00172c70`: the nodes from `start`. A full
/// pool or queue drops what the guest's walk drops, in its order, and the
/// walk goes on (`0x00173130` does not read the walk's answer).
pub fn walk(
    graph: &PortalGraph,
    lens: &Lens,
    tuning: &Tuning,
    open: &OpenPortals,
    start: u16,
) -> Result<Walk, Decline> {
    walk_with(graph, lens, tuning, open, start, Limits::RETAIL)
}

/// [`walk`] with the pools of `limits`.
pub fn walk_with(
    graph: &PortalGraph,
    lens: &Lens,
    tuning: &Tuning,
    open: &OpenPortals,
    start: u16,
    limits: Limits,
) -> Result<Walk, Decline> {
    if usize::from(start) >= graph.clusters.len() {
        return Err(Decline::layout());
    }
    let root = Node {
        cluster: start,
        rect: lens.screen(),
        polygon: lens.screen().corners(),
        crossed: [0; 16],
    };
    let mut corners = root.polygon.len();
    let mut nodes = vec![root];
    let mut projected: Vec<Option<Option<Projected>>> = vec![None; graph.portals.len()];
    let mut projected_corners = 0usize;
    let mut queue = VecDeque::from([0usize]);
    while let Some(n) = queue.pop_front() {
        let cluster = nodes[n].cluster;
        for &p in &graph.clusters[usize::from(cluster)].portals {
            let portal = &graph.portals[usize::from(p)];
            let slot = &mut projected[usize::from(p)];
            if slot.is_none() {
                // `0x00173520` answers null with its pool full, and caches
                // nothing: the portal is skipped each time it is met.
                if projected_corners > limits.corners {
                    continue;
                }
                let (made, cost) = project_costed(portal, lens, tuning);
                projected_corners += cost;
                *slot = Some(made);
            }
            let Some(Some(view)) = slot.as_ref() else {
                continue;
            };
            let (word, bit) = (usize::from(p) / 32, 1u32 << (p % 32));
            if nodes[n].crossed[word] & bit != 0 || !open.is_open(p) {
                continue;
            }
            let crossable = match view.facing {
                Facing::Back => {
                    portal.flags & portal_flags::CLOSED_FROM_BACK == 0
                        && portal.clusters[0] == cluster
                }
                Facing::Front => {
                    portal.flags & portal_flags::CLOSED_FROM_FRONT == 0
                        && portal.clusters[1] == cluster
                }
                Facing::Straddle => true,
            };
            if !crossable || !view.rect.overlaps(&nodes[n].rect) {
                continue;
            }
            // A full node pool, or a vertex pool without room for another
            // window, makes no node through this portal.
            if nodes.len() >= limits.nodes || corners > limits.corners {
                continue;
            }
            let polygon = clip(&view.polygon, &nodes[n].polygon);
            if polygon.len() < 3 {
                continue;
            }
            let mut crossed = nodes[n].crossed;
            crossed[word] |= bit;
            corners += polygon.len();
            nodes.push(Node {
                cluster: portal.across(cluster),
                rect: Rect::bounds(&polygon),
                polygon,
                crossed,
            });
            // With the ring full the node stays, its cluster reached, but
            // is not walked from.
            if queue.len() < limits.queued {
                queue.push_back(nodes.len() - 1);
            }
        }
    }
    let windows = merge(&nodes, tuning);
    Ok(Walk { nodes, windows })
}

impl Walk {
    /// `0x001730a0` with `0x00172ee0`: for each node in the order made that
    /// is its cluster's newest, the cluster's region (one per cluster in
    /// `into`, which a light's faces share), then its nodes newest first,
    /// each not merged taking a window slot. A new cluster with
    /// [`MAX_REGIONS`] regions, or any node met with [`MAX_WINDOWS`] slots
    /// taken, ends the build: what is left gets neither.
    pub fn add_regions(&self, into: &mut Reached) {
        self.add_regions_with(into, Limits::RETAIL);
    }

    /// [`Self::add_regions`] with the region and window caps of `limits`.
    pub fn add_regions_with(&self, into: &mut Reached, limits: Limits) {
        let nodes = &self.nodes;
        let mut newest = std::collections::HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            newest.insert(node.cluster, i);
        }
        for (i, node) in nodes.iter().enumerate() {
            let cluster = node.cluster;
            if newest[&cluster] != i {
                continue;
            }
            if !into.clusters.contains(&cluster) {
                if into.clusters.len() >= limits.regions {
                    return;
                }
                into.clusters.push(cluster);
            }
            for j in (0..=i).rev().filter(|&j| nodes[j].cluster == cluster) {
                if into.windows.len() >= limits.windows {
                    return;
                }
                if let Some(rect) = self.windows[j] {
                    into.windows.push((cluster, rect));
                }
            }
        }
    }
}

/// `0x00172c70`: per cluster, ascending, its nodes newest first; each node
/// merges into the first later one in that list whose union with it is
/// smaller than `merge` times their two areas, which takes the union. Each
/// node's window, `None` when merged.
fn merge(nodes: &[Node], tuning: &Tuning) -> Vec<Option<Rect>> {
    let mut by_cluster: Vec<(u16, Vec<usize>)> = Vec::new();
    for (i, node) in nodes.iter().enumerate().rev() {
        match by_cluster.iter_mut().find(|(c, _)| *c == node.cluster) {
            Some((_, list)) => list.push(i),
            None => by_cluster.push((node.cluster, vec![i])),
        }
    }
    by_cluster.sort_by_key(|(c, _)| *c);
    let mut rects: Vec<Rect> = nodes.iter().map(|n| n.rect).collect();
    let mut merged = vec![false; nodes.len()];
    for (_, list) in &by_cluster {
        for (i, &a) in list.iter().enumerate() {
            for &b in &list[i + 1..] {
                let union = rects[b].union(&rects[a]);
                if (rects[b].area() + rects[a].area()) * tuning.merge > union.area() {
                    merged[a] = true;
                    rects[b] = union;
                    break;
                }
            }
        }
    }
    rects
        .into_iter()
        .zip(merged)
        .map(|(rect, merged)| (!merged).then_some(rect))
        .collect()
}

/// Mode 2: the start cluster's row of the potentially visible set
/// (`0x0016de20`, computed at run time for a cluster that asks for it:
/// [`super::pvs::row`]), ascending, at most [`MAX_REGIONS`] (`0x001733e0`
/// stops adding there).
pub fn potentially_visible(
    graph: &PortalGraph,
    start: u16,
    open: &OpenPortals,
) -> Result<Reached, Decline> {
    if usize::from(start) >= graph.clusters.len() || graph.pvs.is_empty() {
        return Err(Decline::layout());
    }
    let row = super::pvs::row(graph, open, start)?;
    let clusters = (0..graph.clusters.len() as u16)
        .filter(|&c| row[usize::from(c) / 32] & (1u32 << (c % 32)) != 0)
        .take(MAX_REGIONS)
        .collect();
    Ok(Reached {
        clusters,
        windows: Vec::new(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::visibility::graph::Cluster;

    pub(crate) const TUNING: Tuning = Tuning {
        straddle: 0.01,
        widen: 0.05,
        merge: 0.8,
        rows: [[1, 2], [1, 2], [2, 0], [2, 0], [0, 1], [0, 1]],
    };

    /// At the origin looking down +x, z up, 90 degrees square.
    pub(crate) fn camera_at(position: [f32; 3], forward: [f32; 3]) -> RenderCamera {
        RenderCamera {
            position,
            forward,
            up: [0.0, 0.0, 1.0],
            fov: std::f32::consts::FRAC_PI_2,
            projection_xy: None,
            viewport: [0, 0, 480, 480],
            near: 0.0625,
            far: 1000.0,
        }
    }

    /// A square portal of half size `h` in the plane x = `x`, centred on
    /// (y, z), facing +x, from cluster `back` (x below) to `front`.
    pub(crate) fn wall(x: f32, y: f32, z: f32, h: f32, back: u16, front: u16) -> Portal {
        Portal {
            clusters: [back, front],
            plane: [1.0, 0.0, 0.0, x],
            flags: 0,
            sphere: [x, y, z, h * std::f32::consts::SQRT_2],
            vertices: vec![
                [x, y - h, z - h],
                [x, y + h, z - h],
                [x, y + h, z + h],
                [x, y - h, z + h],
            ],
        }
    }

    /// A row of rooms along +x: room i is x in (4i − 4, 4i), joined to
    /// room i + 1 by portal i at x = 4i, a 2 by 2 square centred on
    /// y = `offsets[i]`.
    pub(crate) fn corridor(offsets: &[f32]) -> PortalGraph {
        let portals: Vec<Portal> = offsets
            .iter()
            .enumerate()
            .map(|(i, &y)| wall(4.0 * i as f32, y, 0.0, 1.0, i as u16, i as u16 + 1))
            .collect();
        let clusters = (0..=offsets.len())
            .map(|c| Cluster {
                portals: [c.checked_sub(1), (c < offsets.len()).then_some(c)]
                    .into_iter()
                    .flatten()
                    .map(|p| p as u16)
                    .collect(),
                computed_pvs: false,
                bounds: None,
            })
            .collect();
        PortalGraph {
            clusters,
            portals,
            pvs_words: 0,
            pvs: Vec::new(),
            pvs_alt: Vec::new(),
        }
    }

    fn reach(graph: &PortalGraph, camera: &RenderCamera, start: u16) -> Result<Reached, Decline> {
        let lens = Lens::new(camera).unwrap();
        flood(
            graph,
            &lens,
            &TUNING,
            &OpenPortals::all(graph.portals.len()),
            start,
        )
    }

    #[test]
    fn a_straight_corridor_is_seen_to_its_end_and_not_behind_the_camera() {
        let g = corridor(&[0.0, 0.0, 0.0]);
        let r = reach(&g, &camera_at([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 1).unwrap();
        assert_eq!(r.clusters, [1, 2, 3], "room 0 is behind the camera");
        let back = reach(&g, &camera_at([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]), 1).unwrap();
        assert_eq!(back.clusters, [1, 0]);
    }

    #[test]
    fn a_portal_outside_the_window_it_is_seen_through_stops_the_flood() {
        // From x = 1 the doorway at x = 4 is a window a third of the screen
        // wide; the one at x = 8, five units to the side, is on the screen
        // but off that window.
        let g = corridor(&[0.0, 0.0, 5.0]);
        let r = reach(&g, &camera_at([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 1).unwrap();
        assert_eq!(r.clusters, [1, 2]);
        // Nearly in line, it is seen through the first.
        let g = corridor(&[0.0, 0.0, 0.3]);
        let r = reach(&g, &camera_at([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 1).unwrap();
        assert_eq!(r.clusters, [1, 2, 3]);
    }

    #[test]
    fn closed_portals_and_one_way_flags_hold_the_flood() {
        let mut g = corridor(&[0.0, 0.0, 0.0]);
        let lens = Lens::new(&camera_at([1.0, 0.0, 0.0], [1.0, 0.0, 0.0])).unwrap();
        let mut open = OpenPortals::all(3);
        open.0[0] &= !(1 << 2);
        assert_eq!(
            flood(&g, &lens, &TUNING, &open, 1).unwrap().clusters,
            [1, 2],
            "the door at x = 8 is shut"
        );
        // The camera is behind portal 2's plane: a portal closed from the
        // back stops it, one closed from the front does not.
        g.portals[2].flags = portal_flags::CLOSED_FROM_FRONT;
        assert_eq!(
            reach(&g, &camera_at([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 1)
                .unwrap()
                .clusters,
            [1, 2, 3]
        );
        g.portals[2].flags = portal_flags::CLOSED_FROM_BACK;
        assert_eq!(
            reach(&g, &camera_at([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 1)
                .unwrap()
                .clusters,
            [1, 2]
        );
    }

    #[test]
    fn a_portal_is_crossed_only_from_the_cluster_on_the_cameras_side() {
        // From room 0 behind portal 0's plane, the portal is crossed from its
        // first cluster; with its clusters swapped that is the far room.
        let mut g = corridor(&[0.0]);
        let cam = camera_at([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert_eq!(reach(&g, &cam, 0).unwrap().clusters, [0, 1]);
        g.portals[0].clusters = [1, 0];
        assert_eq!(reach(&g, &cam, 0).unwrap().clusters, [0]);
    }

    #[test]
    fn standing_in_a_doorway_sees_through_it_whole() {
        let g = corridor(&[0.0, 0.0]);
        // On portal 1's plane (x = 4), inside its square, looking along it.
        let cam = camera_at([4.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let lens = Lens::new(&cam).unwrap();
        let view = project(&g.portals[1], &lens, &TUNING).unwrap();
        assert_eq!((view.facing, view.rect), (Facing::Straddle, Rect::SCREEN));
        assert_eq!(reach(&g, &cam, 1).unwrap().clusters, [1, 2]);
        assert_eq!(reach(&g, &cam, 2).unwrap().clusters, [2, 1]);
    }

    #[test]
    fn a_portal_wholly_behind_the_near_plane_is_culled() {
        let g = corridor(&[0.0]);
        let lens = Lens::new(&camera_at([5.0, 0.0, 0.0], [1.0, 0.0, 0.0])).unwrap();
        assert_eq!(project(&g.portals[0], &lens, &TUNING), None);
        let far = Lens::new(&RenderCamera {
            far: 2.0,
            ..camera_at([-3.0, 0.0, 0.0], [1.0, 0.0, 0.0])
        })
        .unwrap();
        assert_eq!(
            project(&g.portals[0], &far, &TUNING),
            None,
            "beyond the far plane"
        );
    }

    #[test]
    fn a_loop_of_rooms_does_not_cross_a_portal_twice_on_one_path() {
        // Two portals between rooms 0 and 1 side by side, both in view: the
        // flood reaches 1 twice, once through each, and stops.
        let portals = vec![
            wall(4.0, -1.5, 0.0, 1.0, 0, 1),
            wall(4.0, 1.5, 0.0, 1.0, 0, 1),
        ];
        let g = PortalGraph {
            clusters: vec![
                Cluster {
                    portals: vec![0, 1],
                    computed_pvs: false,
                    bounds: None,
                },
                Cluster {
                    portals: vec![0, 1],
                    computed_pvs: false,
                    bounds: None,
                },
            ],
            portals,
            pvs_words: 0,
            pvs: Vec::new(),
            pvs_alt: Vec::new(),
        };
        let r = reach(&g, &camera_at([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 0).unwrap();
        assert_eq!(r.clusters, [0, 1]);
        // The two windows into room 1 are far apart: both stay.
        assert_eq!(r.windows.iter().filter(|(c, _)| *c == 1).count(), 2);
    }

    #[test]
    fn overlapping_windows_merge_into_their_union() {
        let a = Node {
            cluster: 3,
            rect: Rect([0.0, 0.5, 0.0, 0.5]),
            polygon: Vec::new(),
            crossed: [0; 16],
        };
        let b = Node {
            cluster: 3,
            rect: Rect([0.1, 0.6, 0.0, 0.5]),
            polygon: Vec::new(),
            crossed: [0; 16],
        };
        let far = Node {
            cluster: 3,
            rect: Rect([-1.0, -0.9, -1.0, -0.9]),
            polygon: Vec::new(),
            crossed: [0; 16],
        };
        let w = merge(&[a, b, far], &TUNING);
        // Newest first: the far window does not merge with b; b merges into
        // a, which takes the union.
        assert_eq!(
            w,
            [
                Some(Rect([0.0, 0.6, 0.0, 0.5])),
                None,
                Some(Rect([-1.0, -0.9, -1.0, -0.9]))
            ]
        );
    }

    #[test]
    fn mode_two_takes_the_start_clusters_visible_set_row() {
        let mut g = corridor(&[0.0, 0.0, 0.0]);
        g.pvs_words = 1;
        g.pvs = vec![0b0011, 0b1110, 0b0110, 0b1000];
        let open = OpenPortals::all(3);
        assert_eq!(potentially_visible(&g, 1, &open).unwrap().clusters, [1, 2, 3]);
        assert_eq!(potentially_visible(&g, 3, &open).unwrap().clusters, [3]);
        // Room 1's row is computed: from the second table through the open
        // portals that join computed sets, masked by its own row.
        g.clusters[1].computed_pvs = true;
        g.pvs_alt = vec![0b0001, 0b0010, 0b0100, 0b1000];
        g.portals[1].flags = portal_flags::JOINS_COMPUTED_PVS;
        assert_eq!(potentially_visible(&g, 1, &open).unwrap().clusters, [1, 2]);
        assert_eq!(potentially_visible(&g, 9, &open), Err(Decline::layout()));
    }

    #[test]
    fn the_clip_keeps_the_overlap_of_a_counter_clockwise_window() {
        let square = Rect([0.0, 2.0, 0.0, 2.0]).corners();
        let shifted = Rect([1.0, 3.0, 1.0, 3.0]).corners();
        assert_eq!(
            Rect::bounds(&clip(&shifted, &square)),
            Rect([1.0, 2.0, 1.0, 2.0])
        );
        // The guest assumes a counter-clockwise window (an edge's inside is
        // to its left); a clockwise one is not its input.
        assert!(clip(&Rect([5.0, 6.0, 5.0, 6.0]).corners(), &square).len() < 3);
    }

    /// A regular `n`-gon of radius `r` in the plane x = `x`, centred on
    /// (y, z), facing +x, from cluster `back` to `front`.
    fn ngon(x: f32, [y, z]: [f32; 2], r: f32, n: usize, [back, front]: [u16; 2]) -> Portal {
        let mut portal = wall(x, y, z, r, back, front);
        portal.vertices = (0..n)
            .map(|k| {
                let t = std::f32::consts::TAU * k as f32 / n as f32;
                [x, y + r * t.cos(), z + r * t.sin()]
            })
            .collect();
        portal
    }

    /// `count` small `n`-gon doorways in the plane x = `x`, 20 to a row,
    /// 0.4 apart about the x axis: too far apart to merge. Doorway `i`
    /// joins `clusters(i)`.
    fn grid(count: usize, x: f32, n: usize, clusters: impl Fn(usize) -> [u16; 2]) -> Vec<Portal> {
        const COLUMNS: usize = 20;
        let rows = count.div_ceil(COLUMNS) as f32;
        (0..count)
            .map(|i| {
                let y = ((i % COLUMNS) as f32 - (COLUMNS as f32 - 1.0) / 2.0) * 0.4;
                let z = ((i / COLUMNS) as f32 - (rows - 1.0) / 2.0) * 0.4;
                ngon(x, [y, z], 0.1, n, clusters(i))
            })
            .collect()
    }

    /// `clusters` rooms joined by `portals`, each listed in its rooms in
    /// order.
    fn graph(portals: Vec<Portal>, clusters: usize) -> PortalGraph {
        let mut rooms: Vec<Cluster> = (0..clusters).map(|_| Cluster::default()).collect();
        for (i, portal) in portals.iter().enumerate() {
            for c in portal.clusters {
                let room = &mut rooms[usize::from(c)].portals;
                if !room.contains(&(i as u16)) {
                    room.push(i as u16);
                }
            }
        }
        PortalGraph {
            clusters: rooms,
            portals,
            pvs_words: 0,
            pvs: Vec::new(),
            pvs_alt: Vec::new(),
        }
    }

    fn ahead() -> RenderCamera {
        camera_at([0.0; 3], [1.0, 0.0, 0.0])
    }

    /// The rectangle portal `p` projects to from [`ahead`].
    fn rect_of(g: &PortalGraph, p: usize) -> Rect {
        let lens = Lens::new(&ahead()).unwrap();
        project(&g.portals[p], &lens, &TUNING).unwrap().rect
    }

    #[test]
    fn a_full_node_pool_makes_no_more_nodes_and_the_flood_goes_on() {
        // 300 doorways from room 0 into room 1, all in view: the root and
        // the first 255 make the pool's 256 nodes.
        let g = graph(grid(300, 8.0, 4, |_| [0, 1]), 2);
        let r = reach(&g, &ahead(), 0).unwrap();
        assert_eq!(r.clusters, [0, 1]);
        assert_eq!(r.windows.len(), MAX_NODES);
        assert_eq!(r.windows[0], (0, Rect::SCREEN));
        assert_eq!(r.windows[1], (1, rect_of(&g, MAX_NODES - 2)), "room 1's newest first");
        assert_eq!(r.windows[MAX_NODES - 1], (1, rect_of(&g, 0)));
        assert!(
            !r.windows.contains(&(1, rect_of(&g, MAX_NODES - 1))),
            "the 256th doorway makes none"
        );
    }

    #[test]
    fn a_wide_view_scales_the_pools_and_a_retail_one_keeps_them() {
        let retail = 2.0 * 35f32.to_radians().tan();
        let window = |w: f32, h: f32| [-w, w, -h, h];
        assert_eq!(Limits::for_window(window(retail * 0.49, retail * 0.37)), Limits::RETAIL);
        assert_eq!(Limits::for_window([f32::NAN, 1.0, -1.0, 1.0]), Limits::RETAIL);
        // The Quest cover, half angle 0.87 and the head margin: several times retail's area.
        let t = (0.87f32 + 10f32.to_radians()).tan();
        let wide = Limits::for_window(window(t, t));
        assert!(wide.nodes >= 8 * MAX_NODES && wide.windows >= 8 * MAX_WINDOWS, "{wide:?}");
        assert_eq!(wide.regions, Limits::CLUSTERS, "regions stop at the structure's clusters");
        assert!(wide.queued >= wide.nodes - 1);
    }

    #[test]
    fn the_wide_pools_walk_on_where_retails_stop() {
        // 300 doorways from room 0 into room 1, all in view: retail's pool
        // makes 256 nodes, a pool twice its size all 301.
        let g = graph(grid(300, 8.0, 4, |_| [0, 1]), 2);
        let lens = Lens::new(&ahead()).unwrap();
        let open = OpenPortals::all(g.portals.len());
        let retail = flood_with(&g, &lens, &TUNING, &open, 0, Limits::RETAIL).unwrap();
        assert_eq!(retail.windows.len(), MAX_NODES);
        let wide = flood_with(&g, &lens, &TUNING, &open, 0, Limits::scaled(2)).unwrap();
        assert_eq!(wide.windows.len(), 301);
        assert_eq!(wide.clusters, [0, 1]);
    }

    #[test]
    fn a_full_vertex_pool_makes_no_more_nodes() {
        // 64-corner doorways: past the root's 4 corners and 79 windows of
        // 64 the pool has no room for another window.
        let g = graph(grid(100, 8.0, MAX_CORNERS, |_| [0, 1]), 2);
        let made = (MAX_WINDOW_CORNERS - 4) / MAX_CORNERS + 1;
        assert_eq!(made, 79);
        let r = reach(&g, &ahead(), 0).unwrap();
        assert_eq!(r.clusters, [0, 1]);
        assert_eq!(r.windows.len(), 1 + made);
        assert_eq!(r.windows[1], (1, rect_of(&g, made - 1)));
    }

    #[test]
    fn a_full_projection_pool_skips_the_portals_not_yet_projected() {
        // Doorways behind the camera are culled but keep the 64 corners
        // each reserved; then two in view, into rooms 1 and 3.
        let reach_past = |behind: usize| {
            let mut portals = grid(behind, -8.0, 4, |_| [0, 2]);
            portals.extend(grid(2, 8.0, 4, |i| [0, 1 + 2 * i as u16]));
            reach(&graph(portals, 4), &ahead(), 0).unwrap().clusters
        };
        // 79 · 64 corners is not past the pool's mark: the first doorway in
        // view projects, the second does not.
        assert_eq!(reach_past(79), [0, 1]);
        assert_eq!(reach_past(80), [0]);
    }

    #[test]
    fn a_clip_stops_adding_at_its_capacity() {
        let ring: Vec<Point> = (0..70)
            .map(|k| {
                let t = std::f32::consts::TAU * k as f32 / 70.0;
                [0.5 * t.cos(), 0.5 * t.sin()]
            })
            .collect();
        // Nothing outside the window: the guest hands the polygon back whole.
        assert_eq!(clip(&ring, &Rect::SCREEN.corners()), ring);
        // Cut by a line through it, the guest stops adding at its capacity.
        assert_eq!(clip_half_plane(&ring, [1.0, 0.0, -0.4], TOLERANCE, 10).len(), 10);
    }

    #[test]
    fn the_region_list_ends_at_128_clusters() {
        // 200 doorways from room 0, each into a room of its own.
        let g = graph(grid(200, 8.0, 4, |i| [0, 1 + i as u16]), 201);
        let r = reach(&g, &ahead(), 0).unwrap();
        assert_eq!(r.clusters, (0..MAX_REGIONS as u16).collect::<Vec<_>>());
        assert_eq!(r.windows.len(), MAX_REGIONS, "no windows past the last region");
        assert_eq!(r.windows[MAX_REGIONS - 1], (127, rect_of(&g, 126)));
    }

    #[test]
    fn regions_follow_each_clusters_newest_node() {
        let portals = vec![
            wall(8.0, -2.0, 0.0, 0.2, 0, 1),
            wall(8.0, 0.0, 0.0, 0.2, 0, 2),
            wall(8.0, 2.0, 0.0, 0.2, 0, 1),
        ];
        let g = graph(portals, 3);
        let r = reach(&g, &ahead(), 0).unwrap();
        assert_eq!(r.clusters, [0, 2, 1]);
        assert_eq!(
            r.windows,
            [
                (0, Rect::SCREEN),
                (2, rect_of(&g, 1)),
                (1, rect_of(&g, 2)),
                (1, rect_of(&g, 0))
            ]
        );
    }

    #[test]
    fn the_window_list_ends_at_512_and_a_lights_faces_share_it() {
        // Room 2 has no doorways.
        let g = graph(grid(300, 8.0, 4, |_| [0, 1]), 3);
        let lens = Lens::new(&ahead()).unwrap();
        let open = OpenPortals::all(g.portals.len());
        let face = walk(&g, &lens, &TUNING, &open, 0).unwrap();
        let mut r = Reached::default();
        face.add_regions(&mut r);
        face.add_regions(&mut r);
        assert_eq!(r.clusters, [0, 1], "one region per cluster across faces");
        assert_eq!(r.windows.len(), MAX_WINDOWS);
        face.add_regions(&mut r);
        assert_eq!(r.windows.len(), MAX_WINDOWS, "a full list takes no more");
        // A cluster new to the list still gets its region first.
        walk(&g, &lens, &TUNING, &open, 2).unwrap().add_regions(&mut r);
        assert_eq!(r.clusters, [0, 1, 2]);
        assert_eq!(r.windows.len(), MAX_WINDOWS);
    }
}
