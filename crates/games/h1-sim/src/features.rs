//! Halo 1's collision features (docs/games/h1/physics.md, "Collision
//! queries"): the structure surfaces near a point, Minkowski-grown by the
//! query radius into spheres (vertices), cylinders (edges) and prisms
//! (faces), and the point test against them.
//!
//! Construction is `0x868f0` over the lists `0x88110` gathers
//! (`sim_collision::queries::features::in_sphere`): vertices through
//! `0x86440` and `0x855f0`, edges through `0x862a0` and `0x851e0`, faces
//! through `0x86170`, `0x86a40`, `0x11690` and `0x85020`. The tests are
//! `0x86720` over `0x84f50` (sphere), `0x85fe0` (cylinder, with the
//! normalise `0x11120`) and `0x85ea0` (prism); the sweep is `0x864c0`
//! over `0x85d10` (sphere), `0x85a00` (cylinder, with `0x111a0`) and
//! `0x85720` (prism).
//!
//! Float rule: Halo 1's x87 runs at 53-bit precision, so each chain is an
//! `f64` local in the executable's operation order, rounded to `f32` only
//! where the routine stores a dword.
use crate::instances::Placement;
use sim_collision::queries::features::{FLIP, Gathered, Geometry, H1_PROJECTION, MAX_LIST, dominant_axis};
use sim_collision::{Bail, GuestRead};

/// Vertices a prism holds (`0x68`-byte feature, points from `+0x28`).
pub const MAX_PRISM_POINTS: usize = 8;
/// `0x1f0a68`, `0x1f0a78`, `0x1f0af8` (`f64`), `0x1f0c24`, `0x1f0b08`
/// in Halo 1's `default.xbe`.
const ZERO: f64 = 0.0;
const ONE: f64 = 1.0;
const TINY: f64 = 9.999_999_747_378_752e-5;
const CONVEX: f64 = -9.999_999_747_378_752e-5;
const COPLANAR: f64 = 9.999_999_747_378_752e-5;
/// `0x86720`'s starting depth, `-FLT_MAX` (`0xff7fffff`).
const NO_DEPTH: f32 = f32::MIN;

/// A feature's `0xc`-byte header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// `+0`: the owning object, `u32::MAX` for the structure.
    pub owner: u32,
    /// `+4`: the structure surface, `u32::MAX` for an object's.
    pub surface: u32,
    /// `+8`: the surface's flags byte (bit 0 two-sided, 1 invisible, 2
    /// climbable, 3 breakable).
    pub flags: u8,
    /// `+9`: the breakable index.
    pub breakable: u8,
    /// `+0xa`: the surface's material, as the BSP holds it.
    pub material: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub header: Header,
    pub center: [f32; 3],
    pub radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cylinder {
    pub header: Header,
    pub origin: [f32; 3],
    /// Not unit: the edge.
    pub direction: [f32; 3],
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prism {
    pub header: Header,
    /// `nx, ny, nz, d`.
    pub plane: [f32; 4],
    /// `+0x1c`: the slab's thickness, the query radius.
    pub radius: f32,
    /// `+0x20`, `+0x22`: the projection's axis and sign.
    pub axis: u16,
    pub sign: u8,
    /// The face's points projected to `u, v` (at most
    /// [`MAX_PRISM_POINTS`]).
    pub points: Vec<[f32; 2]>,
}

/// The gathered features, each list at most [`MAX_LIST`] long.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Features {
    pub spheres: Vec<Sphere>,
    pub cylinders: Vec<Cylinder>,
    pub prisms: Vec<Prism>,
}

/// A point inside a feature (`0x86720`'s answer): how deep, the plane
/// pushing out, the feature's header.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub depth: f32,
    pub plane: [f32; 4],
    pub header: Header,
}

/// Why features could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The collision data could not be read.
    Collision(Bail),
    /// A case the port does not cover, named.
    Gap(&'static str),
}

impl From<Bail> for Error {
    fn from(b: Bail) -> Self {
        Error::Collision(b)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Collision(b) => write!(f, "structure collision data: {b:?}"),
            Error::Gap(g) => write!(f, "Halo 1 collision feature gap: {g}"),
        }
    }
}

impl std::error::Error for Error {}

/// No surface on one side of an edge (Halo 2's `0xffff`).
const NO_SURFACE: u16 = u16::MAX;

fn header(geo: &Geometry<'_, impl GuestRead>, surface: u32) -> Result<Header, Error> {
    let s = geo.surface(surface)?;
    Ok(Header { owner: u32::MAX, surface, flags: s.flags, breakable: s.breakable, material: s.material })
}

/// `0x868f0` for the structure (no object, no transform): spheres from the
/// vertices, cylinders from the edges, prisms from the surfaces, each with
/// the feature radius `radius` and the vertical extent `height`.
pub fn build(
    geo: &Geometry<'_, impl GuestRead>,
    gathered: &Gathered,
    radius: f32,
    height: f32,
) -> Result<Features, Error> {
    let mut out = Features::default();
    append(geo, gathered, radius, height, &mut out, None)?;
    Ok(out)
}

/// Transform *before* growing the features so height stays vertical even
/// when a definition has been rotated or uniformly scaled.
pub(crate) fn append(
    geo: &Geometry<'_, impl GuestRead>,
    gathered: &Gathered,
    radius: f32,
    height: f32,
    out: &mut Features,
    placement: Option<Placement>,
) -> Result<(), Error> {
    for &v in &gathered.vertices {
        vertex(geo, out, v, radius, height, placement)?;
    }
    for &e in &gathered.edges {
        edge(geo, out, e, radius, height, placement)?;
    }
    for &s in &gathered.surfaces {
        face(geo, out, s, radius, height, placement)?;
    }
    Ok(())
}

/// `0x86440`: the vertex's first edge's left surface gives the header;
/// then `0x855f0`.
fn vertex(
    geo: &Geometry<'_, impl GuestRead>,
    out: &mut Features,
    index: u32,
    radius: f32,
    height: f32,
    placement: Option<Placement>,
) -> Result<(), Error> {
    let v = geo.vertex(index)?;
    let left = geo.edge(u32::from(v.edge))?.surface[0];
    if left == NO_SURFACE {
        return Err(Error::Gap(
            "a vertex whose first edge has no left surface (0x86440 reads one)",
        ));
    }
    let mut h = header(geo, u32::from(left))?;
    let mut point = v.point;
    if let Some(p) = placement {
        h.surface = p.surface(h.surface);
        point = p.point(point);
    }
    sphere(out, h, point, radius, height);
    Ok(())
}

/// `0x855f0`: the sphere; with a height above zero, a second sphere
/// `height` lower and the upright cylinder joining them.
pub fn sphere(out: &mut Features, header: Header, center: [f32; 3], radius: f32, height: f32) {
    if out.spheres.len() < MAX_LIST {
        out.spheres.push(Sphere { header, center, radius });
    }
    if !(f64::from(height) > ZERO) {
        return;
    }
    let low = (f64::from(center[2]) - f64::from(height)) as f32;
    let base = [center[0], center[1], low];
    if out.spheres.len() < MAX_LIST {
        out.spheres.push(Sphere { header, center: base, radius });
    }
    if out.cylinders.len() < MAX_LIST {
        out.cylinders.push(Cylinder { header, origin: base, direction: [0.0, 0.0, height], radius });
    }
}

/// `0x862a0`: an edge between two surfaces on one plane (same side) makes
/// no cylinder; opposite sides of one plane always make one; otherwise the
/// edge must be convex: with `c = nL x nR` and `d = end - start` (stored),
/// `(dz*cz + cx*dx) + cy*dy > -1e-4` when both sides agree, and
/// `0x116f0`'s `((cz*dz) + cy*dy) + cx*dx < 1e-4` when they differ. The
/// header is the left surface's.
fn edge(
    geo: &Geometry<'_, impl GuestRead>,
    out: &mut Features,
    index: u32,
    radius: f32,
    height: f32,
    placement: Option<Placement>,
) -> Result<(), Error> {
    let e = geo.edge(index)?;
    let [left, right] = e.surface;
    if left == NO_SURFACE || right == NO_SURFACE {
        return Err(Error::Gap("an edge with no surface on one side (0x862a0 reads both)"));
    }
    let pl = geo.surface(u32::from(left))?.plane;
    let pr = geo.surface(u32::from(right))?.plane;
    if pl == pr {
        return Ok(());
    }
    let start = geo.vertex(u32::from(e.vertex[0]))?.point;
    let end = geo.vertex(u32::from(e.vertex[1]))?.point;
    let d: [f32; 3] = std::array::from_fn(|i| (f64::from(end[i]) - f64::from(start[i])) as f32);
    let (il, ir) = (pl & !FLIP, pr & !FLIP);
    if il != ir {
        let a = geo.plane(il)?.map(f64::from);
        let b = geo.plane(ir)?.map(f64::from);
        let [dx, dy, dz] = d.map(f64::from);
        let keep = if (pl & FLIP != 0) == (pr & FLIP != 0) {
            let cx = a[1] * b[2] - a[2] * b[1];
            let cy = a[2] * b[0] - a[0] * b[2];
            let cz = a[0] * b[1] - a[1] * b[0];
            let s = (dz * cz + cx * dx) + cy * dy;
            s > CONVEX
        } else {
            s_116f0(a, b, [dx, dy, dz]) < COPLANAR
        };
        if !keep {
            return Ok(());
        }
    }
    let mut h = header(geo, u32::from(left))?;
    let (start, d) = if let Some(p) = placement {
        h.surface = p.surface(h.surface);
        let (a, b) = (p.point(start), p.point(end));
        (a, std::array::from_fn(|i| b[i] - a[i]))
    } else {
        (start, d)
    };
    cylinder(out, h, start, d, radius, height);
    Ok(())
}

/// `0x116f0`: `(a x b) . v` summed z, y, x.
fn s_116f0(a: [f64; 4], b: [f64; 4], v: [f64; 3]) -> f64 {
    let t1 = b[2] * a[1] - a[2] * b[1];
    let t2 = a[2] * b[0] - a[0] * b[2];
    let t3 = a[0] * b[1] - b[0] * a[1];
    (t3 * v[2] + t2 * v[1]) + t1 * v[0]
}

/// `0x851e0`: the cylinder along the edge; with a height above zero, a
/// second cylinder `height` lower and the two upright prisms joining them,
/// one facing each way across the edge (`0x8527d` to `0x855d4`).
pub fn cylinder(out: &mut Features, header: Header, origin: [f32; 3], direction: [f32; 3], radius: f32, height: f32) {
    if out.cylinders.len() < MAX_LIST {
        out.cylinders.push(Cylinder { header, origin, direction, radius });
    }
    if !(f64::from(height) > ZERO) {
        return;
    }
    let h = f64::from(height);
    let lowered = |p: [f32; 3]| [p[0], p[1], (f64::from(p[2]) - h) as f32];
    if out.cylinders.len() < MAX_LIST {
        out.cylinders.push(Cylinder { header, origin: lowered(origin), direction, radius });
    }
    // The horizontal normal across the edge, `(-dy, dx, 0)` normalised
    // (`0x852fa` to `0x85357`).
    let (a, b) = (-direction[1], direction[0]);
    let len = (f64::from(a) * f64::from(a) + f64::from(b) * f64::from(b)).sqrt();
    if len.abs() < TINY {
        return;
    }
    let inv = ONE / len;
    let a = (f64::from(a) * inv) as f32;
    let b = (inv * f64::from(b)) as f32;
    if len == ZERO {
        return;
    }
    let d = (f64::from(b) * f64::from(origin[1]) + f64::from(a) * f64::from(origin[0])) as f32;
    let end: [f32; 3] = std::array::from_fn(|i| (f64::from(origin[i]) + f64::from(direction[i])) as f32);
    let quad = [origin, end, lowered(end), lowered(origin)];
    push_prism(out, header, [a, b, 0.0, d], radius, &quad);
    let back = [quad[0], quad[3], quad[2], quad[1]];
    push_prism(out, header, [-a, -b, 0.0, -d], radius, &back);
}

/// A prism on `plane` with `points` projected by the plane's dominant axis
/// and sign (`0x11840`, the row of `0x1eaf30`), as `0x85020` and
/// `0x851e0` lay one out; none when the list is full.
fn push_prism(out: &mut Features, header: Header, plane: [f32; 4], radius: f32, points: &[[f32; 3]]) {
    if out.prisms.len() >= MAX_LIST {
        return;
    }
    let n = [plane[0], plane[1], plane[2]];
    let axis = dominant_axis(n);
    let sign = u8::from(n[axis] > 0.0);
    let [u, v] = H1_PROJECTION[2 * axis + usize::from(sign)];
    out.prisms.push(Prism {
        header,
        plane,
        radius,
        axis: axis as u16,
        sign,
        points: points.iter().map(|q| [q[u], q[v]]).collect(),
    });
}

/// `0x86170`: the surface's points (`0x86a40`) and its signed plane
/// (`0x11690`) into `0x85020`.
fn face(
    geo: &Geometry<'_, impl GuestRead>,
    out: &mut Features,
    index: u32,
    radius: f32,
    height: f32,
    placement: Option<Placement>,
) -> Result<(), Error> {
    let mut points = geo.surface_points(index)?;
    let mut plane = geo.signed_plane(geo.surface(index)?.plane)?;
    let mut h = header(geo, index)?;
    if let Some(p) = placement {
        h.surface = p.surface(h.surface);
        plane = p.plane(plane)?;
        for v in &mut points {
            *v = p.point(*v);
        }
    }
    prism(out, h, &points, plane, radius, height)
}

/// `0x85020`: the prism on `plane`, its points projected by the plane's
/// dominant axis and sign. With a height above zero and a downward normal,
/// the plane and the points' `z` drop by the height.
pub fn prism(
    out: &mut Features,
    header: Header,
    points: &[[f32; 3]],
    plane: [f32; 4],
    radius: f32,
    height: f32,
) -> Result<(), Error> {
    if out.prisms.len() >= MAX_LIST {
        return Ok(());
    }
    if points.len() > MAX_PRISM_POINTS {
        return Err(Error::Gap("a face of more than 8 points (0x85020 holds 8)"));
    }
    let n = [plane[0], plane[1], plane[2]];
    let axis = dominant_axis(n);
    let sign = u8::from(n[axis] > 0.0);
    let row = 2 * axis + usize::from(sign);
    let [u, v] = H1_PROJECTION[row];
    let mut p = Prism {
        header,
        plane,
        radius,
        axis: axis as u16,
        sign,
        points: points.iter().map(|q| [q[u], q[v]]).collect(),
    };
    if f64::from(height) > ZERO && plane[2] < 0.0 {
        p.plane[3] = (f64::from(plane[3]) - f64::from(height) * f64::from(plane[2])) as f32;
        if axis != 2 {
            let k = usize::from(v == 2);
            for q in &mut p.points {
                q[k] = (f64::from(q[k]) - f64::from(height)) as f32;
            }
        }
    }
    out.prisms.push(p);
    Ok(())
}

/// `0x11120`: normalise in place; the length, or 0 (and `v` untouched)
/// when `|len| < 1e-4`.
fn normalize(v: &mut [f32; 3]) -> f64 {
    let [x, y, z] = v.map(f64::from);
    let len = ((x * x + y * y) + z * z).sqrt();
    if len.abs() < TINY {
        return ZERO;
    }
    let inv = ONE / len;
    *v = [(inv * x) as f32, (inv * y) as f32, (inv * z) as f32];
    len
}

/// `0x84f50`: inside when `|p - c|² < r²`; the normal points from the
/// centre (up when the point is the centre), depth `r - |p - c|`.
pub fn test_sphere(s: &Sphere, p: [f32; 3]) -> Option<(f32, [f32; 4])> {
    let dz64 = f64::from(p[2]) - f64::from(s.center[2]);
    let d = [
        (f64::from(p[0]) - f64::from(s.center[0])) as f32,
        (f64::from(p[1]) - f64::from(s.center[1])) as f32,
        dz64 as f32,
    ];
    let [dx, dy, dzf] = d.map(f64::from);
    let len2 = (dz64 * dzf + dx * dx) + dy * dy;
    let r = f64::from(s.radius);
    if !(len2 < r * r) {
        return None;
    }
    let dist = len2.sqrt();
    let n = if dist > ZERO {
        let inv = ONE / dist;
        [(dx * inv) as f32, (dy * inv) as f32, (dzf * inv) as f32]
    } else {
        [0.0, 0.0, 1.0]
    };
    let c = s.center.map(f64::from);
    let [nx, ny, nz] = n.map(f64::from);
    let pd = (((c[2] * nz + c[1] * ny) + c[0] * nx) + r) as f32;
    Some(((r - dist) as f32, [n[0], n[1], n[2], pd]))
}

/// `0x85fe0`: inside when the point projects onto the segment
/// (`0 <= t <= |dir|²`) and lies within the radius of it; the normal
/// points from the axis, depth `r - distance`.
pub fn test_cylinder(c: &Cylinder, p: [f32; 3]) -> Option<(f32, [f32; 4])> {
    let dz64 = f64::from(p[2]) - f64::from(c.origin[2]);
    let d = [
        (f64::from(p[0]) - f64::from(c.origin[0])) as f32,
        (f64::from(p[1]) - f64::from(c.origin[1])) as f32,
        dz64 as f32,
    ];
    let [dx, dy, dzf] = d.map(f64::from);
    let [ax, ay, az] = c.direction.map(f64::from);
    let t64 = (dz64 * az + dy * ay) + dx * ax;
    let t = t64 as f32;
    if !(t64 >= ZERO) {
        return None;
    }
    let l = ((ax * ax + ay * ay) + az * az) as f32;
    if !(t <= l) {
        return None;
    }
    let r = f64::from(c.radius);
    let (tf, lf) = (f64::from(t), f64::from(l));
    let q = ((dzf * dzf + dy * dy) + dx * dx) * lf - tf * tf;
    if !(r * r * lf > q) {
        return None;
    }
    let mut n = if lf > ZERO {
        let s = tf / lf;
        let px = s * ax;
        let py = (s * ay) as f32;
        let pz = (s * az) as f32;
        [(dx - px) as f32, (dy - f64::from(py)) as f32, (dzf - f64::from(pz)) as f32]
    } else {
        d
    };
    let len = normalize(&mut n);
    if len == ZERO {
        n = [0.0, 0.0, 1.0];
    }
    let o = c.origin.map(f64::from);
    let [nx, ny, nz] = n.map(f64::from);
    let pd = (((o[2] * nz + o[1] * ny) + o[0] * nx) + r) as f32;
    Some(((r - len) as f32, [n[0], n[1], n[2], pd]))
}

/// `0x85ea0`: inside when `0 <= h < r` above the plane and the point's
/// projection is inside the face (every edge's cross product `>= 0`);
/// the plane moves out by `r`, depth `r - h`.
pub fn test_prism(pr: &Prism, p: [f32; 3]) -> Option<(f32, [f32; 4])> {
    let [nx, ny, nz, d] = pr.plane.map(f64::from);
    let [px, py, pz] = p.map(f64::from);
    let h64 = ((ny * py + nz * pz) + nx * px) - d;
    let h = h64 as f32;
    if !(h64 >= ZERO) {
        return None;
    }
    if !(h < pr.radius) {
        return None;
    }
    let k = -f64::from(h);
    let proj = [(k * nx + px) as f32, (k * ny + py) as f32, (k * nz + pz) as f32];
    let [u, v] = H1_PROJECTION[2 * usize::from(pr.axis) + usize::from(pr.sign)];
    let (pu, pv) = (f64::from(proj[u]), f64::from(proj[v]));
    let n = pr.points.len();
    for i in 0..n {
        let j = if i + 1 >= n { 0 } else { i + 1 };
        let ax = f64::from(pr.points[i][0]) - pu;
        let ay = f64::from(pr.points[i][1]) - pv;
        let bx = f64::from(pr.points[j][0]) - pu;
        let by = f64::from(pr.points[j][1]) - pv;
        if by * ax - ay * bx < ZERO {
            return None;
        }
    }
    let r = f64::from(pr.radius);
    Some(((r - f64::from(h)) as f32, [pr.plane[0], pr.plane[1], pr.plane[2], (d + r) as f32]))
}

/// `0x86720`: the deepest feature holding `p` (spheres, then cylinders,
/// then prisms; a tie keeps the first).
pub fn test(features: &Features, p: [f32; 3]) -> Option<Contact> {
    let mut best: Option<Contact> = None;
    let mut depth = NO_DEPTH;
    let mut take = |hit: Option<(f32, [f32; 4])>, header: Header| {
        if let Some((d, plane)) = hit
            && depth < d
        {
            depth = d;
            best = Some(Contact { depth: d, plane, header });
        }
    };
    for s in &features.spheres {
        take(test_sphere(s, p), s.header);
    }
    for c in &features.cylinders {
        take(test_cylinder(c, p), c.header);
    }
    for pr in &features.prisms {
        take(test_prism(pr, p), pr.header);
    }
    best
}

/// `0x1f0c24`: `0x864c0` takes a feature only when the motion runs into
/// its plane, `n . delta` below this.
const FACING: f64 = -9.999_999_747_378_752e-5;

/// What `0x864c0` answers (its `0x2c`-byte result): how far along the
/// motion the sphere stops, where its centre is then, and the feature it
/// meets. With no feature met, `t` is 1 and the point is the motion's end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swept {
    pub t: f32,
    pub point: [f32; 3],
    /// The feature's plane pushed out by the radius, and its header.
    pub hit: Option<([f32; 4], Header)>,
}

/// `0x864c0`: the sphere of the gathered radius moved from `origin` by
/// `delta` against every feature (spheres, then cylinders, then prisms);
/// the earliest `t` of a feature whose plane faces the motion wins, a tie
/// keeping the first.
pub fn sweep(features: &Features, origin: [f32; 3], delta: [f32; 3]) -> Swept {
    let mut best = f32::MAX;
    let mut hit: Option<([f32; 4], Header)> = None;
    let mut take = |found: Option<(f32, [f32; 4])>, header: Header| {
        let Some((t, plane)) = found else { return };
        if !(f64::from(best) > f64::from(t)) {
            return;
        }
        if facing(plane, delta) {
            best = t;
            hit = Some((plane, header));
        }
    };
    for s in &features.spheres {
        take(sweep_sphere(s, origin, delta), s.header);
    }
    for c in &features.cylinders {
        take(sweep_cylinder(c, origin, delta), c.header);
    }
    for p in &features.prisms {
        take(sweep_prism(p, origin, delta), p.header);
    }
    match hit {
        Some(_) => {
            let t = f64::from(best);
            Swept {
                t: best,
                point: std::array::from_fn(|i| (t * f64::from(delta[i]) + f64::from(origin[i])) as f32),
                hit,
            }
        }
        None => Swept {
            t: 1.0,
            point: std::array::from_fn(|i| (f64::from(origin[i]) + f64::from(delta[i])) as f32),
            hit: None,
        },
    }
}

/// `0x864c0`'s test of a found plane: `(ny*dy + nz*dz) + nx*dx` below
/// [`FACING`].
pub fn facing(plane: [f32; 4], delta: [f32; 3]) -> bool {
    let [nx, ny, nz, _] = plane.map(f64::from);
    let [dx, dy, dz] = delta.map(f64::from);
    (ny * dy + nz * dz) + nx * dx < FACING
}

/// `0x85d10`: the sphere's centre against the sphere feature: `t` 0 when
/// it starts inside, else the first root of `|m - t d|² = r²` for
/// `m = c - origin` while it closes (`m . d > 0`) within the motion; the
/// plane through the contact, its normal from the feature's centre.
pub fn sweep_sphere(s: &Sphere, origin: [f32; 3], delta: [f32; 3]) -> Option<(f32, [f32; 4])> {
    let m: [f32; 3] = std::array::from_fn(|i| (f64::from(s.center[i]) - f64::from(origin[i])) as f32);
    let [mx, my, mz] = m.map(f64::from);
    let [dx, dy, dz] = delta.map(f64::from);
    let r = f64::from(s.radius);
    let c0 = (((mz * mz + mx * mx) + my * my) - r * r) as f32;
    let t = if f64::from(c0) <= ZERO {
        0.0
    } else {
        let b64 = (mx * dx + mz * dz) + my * dy;
        if !(b64 > ZERO) {
            return None;
        }
        let b = f64::from(b64 as f32);
        let a = f64::from(((dx * dx + dy * dy) + dz * dz) as f32);
        let disc = b * b - a * f64::from(c0);
        if !(disc >= ZERO) {
            return None;
        }
        let near = b - disc.sqrt();
        if !(near <= a) {
            return None;
        }
        (near / a) as f32
    };
    let tt = f64::from(t);
    let px = tt * dx;
    let py = (tt * dy) as f32;
    let pz = (tt * dz) as f32;
    let mut n = [(px - mx) as f32, (f64::from(py) - my) as f32, (f64::from(pz) - mz) as f32];
    if normalize(&mut n) == ZERO {
        n = [0.0, 0.0, 1.0];
    }
    let c = s.center.map(f64::from);
    let [nx, ny, nz] = n.map(f64::from);
    Some((t, [n[0], n[1], n[2], (((c[2] * nz + c[1] * ny) + c[0] * nx) + r) as f32]))
}

/// `0x85a00`: the sphere's centre against the cylinder feature: the times
/// the moving point is within the radius of the infinite axis, clamped to
/// the motion and to the span over the segment (`0 <= (p - o) . a <=
/// |a|²`); the plane through the contact (`0x111a0` for the points), its
/// normal from the axis (`+x` when on it).
pub fn sweep_cylinder(c: &Cylinder, origin: [f32; 3], delta: [f32; 3]) -> Option<(f32, [f32; 4])> {
    let [ax, ay, az] = c.direction.map(f64::from);
    let [dx, dy, dz] = delta.map(f64::from);
    let aa = f64::from(((ax * ax + ay * ay) + az * az) as f32);
    let ad = f64::from(((az * dz + ay * dy) + ax * dx) as f32);
    let quad = f64::from((((dx * dx + dy * dy) + dz * dz) * aa - ad * ad) as f32);
    if quad == ZERO {
        return None;
    }
    let mx = f64::from((f64::from(origin[0]) - f64::from(c.origin[0])) as f32);
    let my = f64::from((f64::from(origin[1]) - f64::from(c.origin[1])) as f32);
    let mz64 = f64::from(origin[2]) - f64::from(c.origin[2]);
    let mz = f64::from(mz64 as f32);
    let am64 = (mz64 * az + my * ay) + mx * ax;
    let am = f64::from(am64 as f32);
    let md = (my * dy + mx * dx) + mz * dz;
    let b = am64 * ad - md * aa;
    let r = f64::from(c.radius);
    let mm = (mz * mz + my * my) + mx * mx;
    let cc = (mm - r * r) * aa - am * am;
    let disc = b * b - cc * quad;
    if disc < ZERO {
        return None;
    }
    let s = disc.sqrt();
    let inv = ONE / quad;
    let mut t0 = ((b - s) * inv) as f32;
    let mut t1 = (b + s) * inv;
    if f64::from(t0) > ONE || t1 < ZERO {
        return None;
    }
    if f64::from(t0) < ZERO {
        t0 = 0.0;
    }
    if t1 > ONE {
        t1 = ONE;
    }
    if ad == ZERO {
        if am < ZERO || am > aa {
            return None;
        }
    } else {
        let inv = ONE / ad;
        let e0 = (-(am * inv)) as f32;
        let e1 = ((aa - am) * inv) as f32;
        let (low, high) = if ad > ZERO { (e0, e1) } else { (e1, e0) };
        if f64::from(t0) < f64::from(low) {
            t0 = low;
        }
        if t1 > f64::from(high) {
            t1 = f64::from(high);
        }
        if f64::from(t0) > t1 {
            return None;
        }
    }
    let t = f64::from(t0);
    let m = [mx, my, mz];
    let d = [dx, dy, dz];
    let q: [f32; 3] = std::array::from_fn(|i| (t * d[i] + m[i]) as f32);
    let [qx, qy, qz] = q.map(f64::from);
    let along = f64::from((-(((qy * ay + qz * az) + qx * ax) / aa)) as f32);
    let a = [ax, ay, az];
    let mut n: [f32; 3] = std::array::from_fn(|i| (along * a[i] + f64::from(q[i])) as f32);
    if normalize(&mut n) == ZERO {
        n = [1.0, 0.0, 0.0];
    }
    let o = c.origin.map(f64::from);
    let [nx, ny, nz] = n.map(f64::from);
    Some((t0, [n[0], n[1], n[2], (((o[2] * nz + o[1] * ny) + o[0] * nx) + r) as f32]))
}

/// The slab half of `0x85720` (`0x85720` to `0x85847`): the times `t0`,
/// `t1` the moving point is `0 <= h < r` above `plane`, clamped to the
/// motion, with the start's height `h` and `n . delta` (both as stored);
/// `None` when it never is. A motion along the plane takes the start's
/// side.
pub fn sweep_slab(plane: [f32; 4], radius: f32, origin: [f32; 3], delta: [f32; 3]) -> Option<(f32, f32, f32, f32)> {
    let [nx, ny, nz, d] = plane.map(f64::from);
    let [ox, oy, oz] = origin.map(f64::from);
    let [dx, dy, dz] = delta.map(f64::from);
    let r = f64::from(radius);
    let h = (((ny * oy + nz * oz) + ox * nx) - d) as f32;
    let nd64 = (nz * dz + ny * dy) + dx * nx;
    let nd = nd64 as f32;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    if nd64 == ZERO {
        let hf = f64::from(h);
        if hf < ZERO || hf >= r {
            return None;
        }
    } else {
        let inv = ONE / f64::from(nd);
        let e0 = (-(f64::from(h) * inv)) as f32;
        let e1 = -((f64::from(h) - r) * inv);
        if f64::from(nd) > ZERO {
            if ZERO < f64::from(e0) {
                t0 = e0;
            }
            if ONE > e1 {
                t1 = e1 as f32;
            }
        } else {
            if ZERO < e1 {
                t0 = e1 as f32;
            }
            if ONE > f64::from(e0) {
                t1 = e0;
            }
        }
        if f64::from(t0) > f64::from(t1) {
            return None;
        }
    }
    Some((t0, t1, h, nd))
}

/// `0x85720`: the sphere's centre against the prism feature: the slab
/// ([`sweep_slab`]), then each edge of the face, in the projection, cuts
/// the times the point's shadow on the plane is inside it; the plane moved
/// out by the radius.
pub fn sweep_prism(p: &Prism, origin: [f32; 3], delta: [f32; 3]) -> Option<(f32, [f32; 4])> {
    let (mut t0, mut t1, h, nd) = sweep_slab(p.plane, p.radius, origin, delta)?;
    let n = [p.plane[0], p.plane[1], p.plane[2]].map(f64::from);
    let (h, nd) = (-f64::from(h), -f64::from(nd));
    let q: [f32; 3] = std::array::from_fn(|i| (h * n[i] + f64::from(origin[i])) as f32);
    let pd: [f32; 3] = std::array::from_fn(|i| (nd * n[i] + f64::from(delta[i])) as f32);
    let [u, v] = H1_PROJECTION[2 * usize::from(p.axis) + usize::from(p.sign)];
    let (qu, qv) = (f64::from(q[u]), f64::from(q[v]));
    let (du, dv) = (f64::from(pd[u]), f64::from(pd[v]));
    let count = p.points.len();
    for i in 0..count {
        let j = if i + 1 >= count { 0 } else { i + 1 };
        let [pix, piy] = p.points[i].map(f64::from);
        let [pjx, pjy] = p.points[j].map(f64::from);
        let (ex, ey) = (pjx - pix, pjy - piy);
        let (qx, qy) = (qu - pix, qv - piy);
        let den = f64::from((ey * du - dv * ex) as f32);
        let num = ex * qy - ey * qx;
        if den == ZERO {
            if num < ZERO {
                return None;
            }
            continue;
        }
        let s = num / den;
        if den < ZERO {
            if f64::from(t0) < s {
                t0 = s as f32;
            }
        } else if f64::from(t1) > s {
            t1 = s as f32;
        }
        if f64::from(t0) > f64::from(t1) {
            return None;
        }
    }
    let d = (f64::from(p.plane[3]) + f64::from(p.radius)) as f32;
    Some((t0, [p.plane[0], p.plane[1], p.plane[2], d]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: Header = Header { owner: u32::MAX, surface: 0, flags: 0, breakable: 0, material: 0 };

    fn floor(radius: f32) -> Prism {
        let mut f = Features::default();
        let pts = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
        prism(&mut f, H, &pts, [0.0, 0.0, 1.0, 0.0], radius, 0.0).unwrap();
        f.prisms.pop().unwrap()
    }

    #[test]
    fn a_sphere_pushes_out_from_its_centre() {
        let s = Sphere { header: H, center: [0.0, 0.0, 0.0], radius: 1.0 };
        let (depth, plane) = test_sphere(&s, [0.0, 0.0, 0.25]).unwrap();
        assert_eq!(depth, 0.75);
        assert_eq!(plane, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(test_sphere(&s, [0.0, 0.0, 1.0]), None, "on the surface is outside");
        assert_eq!(test_sphere(&s, [0.0; 3]).unwrap().1, [0.0, 0.0, 1.0, 1.0], "the centre pushes up");
    }

    #[test]
    fn a_cylinder_pushes_out_from_its_axis_within_its_ends() {
        let c = Cylinder { header: H, origin: [0.0; 3], direction: [2.0, 0.0, 0.0], radius: 0.5 };
        let (depth, plane) = test_cylinder(&c, [1.0, 0.0, 0.25]).unwrap();
        assert_eq!(depth, 0.25);
        assert_eq!(plane, [0.0, 0.0, 1.0, 0.5]);
        assert_eq!(test_cylinder(&c, [-0.1, 0.0, 0.1]), None, "before the start");
        assert_eq!(test_cylinder(&c, [2.1, 0.0, 0.1]), None, "past the end");
    }

    #[test]
    fn a_prism_is_a_slab_over_its_face() {
        let f = floor(0.5);
        assert_eq!((f.axis, f.sign), (2, 1));
        let (depth, plane) = test_prism(&f, [0.5, 0.5, 0.125]).unwrap();
        assert_eq!(depth, 0.375);
        assert_eq!(plane, [0.0, 0.0, 1.0, 0.5]);
        assert_eq!(test_prism(&f, [1.5, 0.0, 0.1]), None, "outside the face");
        assert_eq!(test_prism(&f, [0.0, 0.0, -0.1]), None, "below the plane");
        assert_eq!(test_prism(&f, [0.0, 0.0, 0.5]), None, "at the radius");
    }

    #[test]
    fn the_deepest_feature_answers() {
        let mut f = Features::default();
        f.prisms.push(floor(0.5));
        f.spheres.push(Sphere { header: Header { surface: 9, ..H }, center: [1.0, 1.0, 0.0], radius: 0.5 });
        let c = test(&f, [0.9, 0.9, 0.05]).unwrap();
        assert_eq!(c.header.surface, 0, "the face is deeper than the corner");
        assert_eq!(test(&f, [5.0, 5.0, 5.0]), None);
    }

    #[test]
    fn a_height_drops_a_downward_face_and_doubles_a_sphere() {
        let mut f = Features::default();
        let pts = [[-1.0, -1.0, 2.0], [-1.0, 1.0, 2.0], [1.0, 1.0, 2.0], [1.0, -1.0, 2.0]];
        prism(&mut f, H, &pts, [0.0, 0.0, -1.0, -2.0], 0.5, 1.0).unwrap();
        assert_eq!(f.prisms[0].plane[3], -1.0);
        sphere(&mut f, H, [0.0, 0.0, 3.0], 0.5, 1.0);
        assert_eq!(f.spheres.len(), 2);
        assert_eq!(f.spheres[1].center, [0.0, 0.0, 2.0]);
        assert_eq!(f.cylinders[0].direction, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_height_lowers_an_edge_and_walls_it_both_ways() {
        let mut f = Features::default();
        cylinder(&mut f, H, [0.0, 0.0, 2.0], [2.0, 0.0, 0.0], 0.5, 1.0);
        assert_eq!(f.cylinders.len(), 2);
        assert_eq!(f.cylinders[1].origin, [0.0, 0.0, 1.0]);
        assert_eq!(f.prisms.len(), 2);
        // The normal across the edge is (-dy, dx, 0), unit: +y, then -y.
        assert_eq!(f.prisms[0].plane, [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(f.prisms[1].plane, [-0.0, -1.0, 0.0, -0.0]);
        // +y projects to (z, x) (row 3 of 0x1eaf30): the quad from the edge
        // down, and back the other way round.
        assert_eq!((f.prisms[0].axis, f.prisms[0].sign), (1, 1));
        assert_eq!(f.prisms[0].points, vec![[2.0, 0.0], [2.0, 2.0], [1.0, 2.0], [1.0, 0.0]]);
        assert_eq!(f.prisms[1].points, vec![[0.0, 2.0], [0.0, 1.0], [2.0, 1.0], [2.0, 2.0]]);
        // A point beside the wall, between the two edges, is inside it.
        assert!(test(&f, [1.0, 0.25, 1.5]).is_some_and(|c| c.plane[1] == 1.0 && c.depth == 0.25));
        // An upright edge has no horizontal normal: no walls.
        let mut g = Features::default();
        cylinder(&mut g, H, [0.0; 3], [0.0, 0.0, 1.0], 0.5, 1.0);
        assert_eq!((g.cylinders.len(), g.prisms.len()), (2, 0));
    }

    #[test]
    fn a_falling_sphere_stops_on_a_floor_at_its_radius() {
        let mut f = Features::default();
        f.prisms.push(floor(0.5));
        let s = sweep(&f, [0.0, 0.0, 1.5], [0.0, 0.0, -2.0]);
        assert_eq!(s.t, 0.5);
        assert_eq!(s.point, [0.0, 0.0, 0.5]);
        assert_eq!(s.hit.unwrap().0, [0.0, 0.0, 1.0, 0.5]);
        // Moving up, away from the face, meets nothing.
        let up = sweep(&f, [0.0, 0.0, 0.25], [0.0, 0.0, 2.0]);
        assert_eq!((up.t, up.point, up.hit), (1.0, [0.0, 0.0, 2.25], None));
        // Past the face's edge the slab is not met.
        assert_eq!(sweep(&f, [3.0, 0.0, 1.5], [0.0, 0.0, -2.0]).hit, None);
    }

    #[test]
    fn a_sweep_meets_spheres_and_cylinders_on_their_surface() {
        let sp = Sphere { header: H, center: [0.0, 0.0, 0.0], radius: 1.0 };
        let (t, plane) = sweep_sphere(&sp, [-3.0, 0.0, 0.0], [4.0, 0.0, 0.0]).unwrap();
        assert_eq!(t, 0.5);
        assert_eq!(plane, [-1.0, 0.0, 0.0, 1.0]);
        assert_eq!(sweep_sphere(&sp, [-3.0, 0.0, 0.0], [-4.0, 0.0, 0.0]), None, "moving away");
        assert_eq!(sweep_sphere(&sp, [0.5, 0.0, 0.0], [1.0, 0.0, 0.0]).unwrap().0, 0.0, "starting inside");
        let c = Cylinder { header: H, origin: [0.0, -1.0, 0.0], direction: [0.0, 2.0, 0.0], radius: 1.0 };
        let (t, plane) = sweep_cylinder(&c, [-3.0, 0.0, 0.0], [4.0, 0.0, 0.0]).unwrap();
        assert_eq!(t, 0.5);
        assert_eq!(plane, [-1.0, 0.0, 0.0, 1.0]);
        assert_eq!(sweep_cylinder(&c, [-3.0, 2.0, 0.0], [4.0, 0.0, 0.0]), None, "past the end");
        // The earliest facing feature wins.
        let f = Features { spheres: vec![sp], cylinders: vec![c], prisms: Vec::new() };
        let s = sweep(&f, [-3.0, 0.0, 0.0], [4.0, 0.0, 0.0]);
        assert_eq!((s.t, s.point), (0.5, [-1.0, 0.0, 0.0]));
    }

    #[test]
    fn the_analytic_plane_sweeps_as_a_slab() {
        use crate::world::{Plane, World};
        let mut w = Plane::ground(0.0);
        w.gather([0.0, 0.0, 0.0], 0.25);
        let hit = w.sweep([0.0, 0.0, 1.25], [0.0, 0.0, -2.0]).unwrap();
        assert_eq!((hit.t, hit.point, hit.surface.d), (0.5, [0.0, 0.0, 0.25], 0.25));
        assert_eq!(w.sweep([0.0, 0.0, 1.25], [1.0, 0.0, 0.0]), None);
    }
}
