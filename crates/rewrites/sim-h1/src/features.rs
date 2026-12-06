//! Halo 1's collision features (docs/rewrites/h1-physics.md, "Collision
//! queries"): the structure surfaces near a point, Minkowski-grown by the
//! query radius into spheres (vertices), cylinders (edges) and prisms
//! (faces), and the point test against them.
//!
//! Construction is `0x868f0` over the lists `0x88110` gathers
//! (`sim_collision::queries::features::in_sphere`): vertices through
//! `0x86440` and `0x855f0`, edges through `0x862a0` and `0x851e0`, faces
//! through `0x86170`, `0x86a40`, `0x11690` and `0x85020`. The tests are
//! `0x86720` over `0x84f50` (sphere), `0x85fe0` (cylinder, with the
//! normalise `0x11120`) and `0x85ea0` (prism).
//!
//! Float rule: Halo 1's x87 runs at 53-bit precision, so each chain is an
//! `f64` local in the executable's operation order, rounded to `f32` only
//! where the routine stores a dword.
use sim_collision::queries::features::{
    FLIP, Gathered, Geometry, H1_PROJECTION, MAX_LIST, dominant_axis,
};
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
    for &v in &gathered.vertices {
        vertex(geo, &mut out, v, radius, height)?;
    }
    for &e in &gathered.edges {
        edge(geo, &mut out, e, radius, height)?;
    }
    for &s in &gathered.surfaces {
        face(geo, &mut out, s, radius, height)?;
    }
    Ok(out)
}

/// `0x86440`: the vertex's first edge's left surface gives the header;
/// then `0x855f0`.
fn vertex(
    geo: &Geometry<'_, impl GuestRead>,
    out: &mut Features,
    index: u32,
    radius: f32,
    height: f32,
) -> Result<(), Error> {
    let v = geo.vertex(index)?;
    let left = geo.edge(u32::from(v.edge))?.surface[0];
    if left == NO_SURFACE {
        return Err(Error::Gap("a vertex whose first edge has no left surface (0x86440 reads one)"));
    }
    let h = header(geo, u32::from(left))?;
    sphere(out, h, v.point, radius, height);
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
    let h = header(geo, u32::from(left))?;
    cylinder(out, h, start, d, radius, height)
}

/// `0x116f0`: `(a x b) . v` summed z, y, x.
fn s_116f0(a: [f64; 4], b: [f64; 4], v: [f64; 3]) -> f64 {
    let t1 = b[2] * a[1] - a[2] * b[1];
    let t2 = a[2] * b[0] - a[0] * b[2];
    let t3 = a[0] * b[1] - b[0] * a[1];
    (t3 * v[2] + t2 * v[1]) + t1 * v[0]
}

/// `0x851e0` without height: the cylinder along the edge. Its height half
/// (a lowered cylinder and the prisms joining them) is not ported.
pub fn cylinder(
    out: &mut Features,
    header: Header,
    origin: [f32; 3],
    direction: [f32; 3],
    radius: f32,
    height: f32,
) -> Result<(), Error> {
    if out.cylinders.len() < MAX_LIST {
        out.cylinders.push(Cylinder { header, origin, direction, radius });
    }
    if f64::from(height) > ZERO {
        return Err(Error::Gap("a cylinder feature with a height (0x851e0 from 0x8527d) is not ported"));
    }
    Ok(())
}

/// `0x86170`: the surface's points (`0x86a40`) and its signed plane
/// (`0x11690`) into `0x85020`.
fn face(
    geo: &Geometry<'_, impl GuestRead>,
    out: &mut Features,
    index: u32,
    radius: f32,
    height: f32,
) -> Result<(), Error> {
    let points = geo.surface_points(index)?;
    let plane = geo.signed_plane(geo.surface(index)?.plane)?;
    let h = header(geo, index)?;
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
        assert!(matches!(cylinder(&mut f, H, [0.0; 3], [1.0, 0.0, 0.0], 0.5, 1.0), Err(Error::Gap(_))));
    }
}
