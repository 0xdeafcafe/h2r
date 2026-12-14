//! The structure surfaces, edges and vertices near a sphere, for Halo 1's
//! collision features (docs/games/h1/physics.md, "Collision queries").
//!
//! [`in_sphere`] is Halo 1's structure walk `0x88110` over the collision
//! BSP the structure already holds: the 3D walk `0x87ea0`, the 2D walk
//! `0x87e10` and the leaf surface pick `0x86f50`, with the segment test
//! `0xb0cb0`. Halo 1 and Halo 2 collision BSPs have the same records
//! (nodes, planes, leaves, 2D references, 2D nodes, surfaces, edges,
//! vertices); only the field widths differ, and [`Geometry`] reads the
//! Halo 2 ones. Object features are Havok's and are not gathered.
//!
//! Float rule: Halo 1 runs its x87 at 53-bit precision, so each chain is
//! an `f64` local in the executable's operation order, rounded to `f32`
//! only where the routine stores a dword. The SSE sum in `0x86f50` is
//! `f32` throughout, as the executable's `addss` is.
use crate::bsp::boundary::{self, SURFACE};
use crate::bsp::{Bsp, LEAF, MAX_RING, NONE, block};
use crate::{Bail, GuestRead};

/// Entries in each of Halo 1's lists (`0x87ea0`, `0x86f50`: `cmp ..,100h`).
/// A full list takes no more, as in the executable.
pub const MAX_LIST: usize = 0x100;
/// Planes the 3D walk stacks (`0x88110`'s frame: `+0x1c..+0x21c`).
pub const MAX_STACK: usize = 0x80;
/// Breakable surfaces Halo 1's mask covers (`0x171f10` passes `0x100`).
pub const MAX_BREAKABLE: u8 = 0xff;
/// Surface flag bit 3: breakable (`0x86f50`: `test byte ptr [ebp+8],8`).
pub const BREAKABLE: u8 = 8;
/// A plane word's flip bit, Halo 2's (bit 15 of a reference or surface
/// plane).
pub const FLIP: u16 = 0x8000;

/// Halo 1's projection rows (`0x1eaf30`, read from Halo 1's
/// `default.xbe`): for row `2 * axis + sign`, the `u` and `v` axes.
pub const H1_PROJECTION: [[usize; 2]; 6] = [[2, 1], [1, 2], [0, 2], [2, 0], [1, 0], [0, 1]];

/// What the walk found, each list in Halo 1's order and without repeats.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gathered {
    /// Surfaces the sphere touches inside their polygon or near an edge or
    /// vertex (`+0` list).
    pub surfaces: Vec<u32>,
    /// Edges within the radius (`+0x404` list).
    pub edges: Vec<u32>,
    /// Vertices within the radius (`+0x808` list).
    pub vertices: Vec<u32>,
    /// Leaves the walk reached (`+0xc0c` list).
    pub leaves: Vec<u32>,
}

/// A surface record: the guest's plane word (bit 15 flips,
/// [`boundary::plane_half`]), the ring's first edge, the flags byte, the
/// breakable index and the material index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceRow {
    pub plane: u16,
    pub first_edge: u32,
    pub flags: u8,
    pub breakable: u8,
    pub material: u16,
}

/// An edge record: start and end vertex, forward and reverse edge, left
/// and right surface (`0xffff` none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub vertex: [u16; 2],
    pub next: [u16; 2],
    pub surface: [u16; 2],
}

/// A vertex record: its point and first edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub point: [f32; 3],
    pub edge: u16,
}

/// The BSP's records as the Halo 1 routines read them. Edges and vertices
/// are read from guest memory: the decoded [`Bsp`] keeps only rings.
pub struct Geometry<'a, G> {
    pub bsp: &'a Bsp,
    pub g: &'a G,
}

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

impl<G: GuestRead> Geometry<'_, G> {
    /// Plane `index` (no flip): `nx, ny, nz, d`.
    pub fn plane(&self, index: impl Into<u32>) -> Result<[f32; 4], Bail> {
        let p = self.bsp.planes.get(index.into() as usize).ok_or(Bail::Data)?;
        Ok(p.map(f))
    }

    /// A plane word with its flip (`0x11690`): a flipped plane negates all
    /// four words (`fchs` each).
    pub fn signed_plane(&self, word: u16) -> Result<[f32; 4], Bail> {
        let p = self.plane(word & !FLIP)?;
        Ok(if word & FLIP != 0 { p.map(|x| -x) } else { p })
    }

    pub fn surface(&self, index: u32) -> Result<SurfaceRow, Bail> {
        let s = self.bsp.surfaces.get(index as usize).ok_or(Bail::Data)?;
        Ok(SurfaceRow {
            plane: boundary::plane_half(s.plane, s.flipped())?,
            first_edge: s.first_edge,
            flags: s.flags,
            breakable: s.breakable,
            material: s.material,
        })
    }

    pub fn edge(&self, index: u32) -> Result<Edge, Bail> {
        if index >= self.bsp.header()[2 * block::EDGES] {
            return Err(Bail::Data);
        }
        let mut row = [0; 12];
        self.g.read(self.bsp.block_addr(block::EDGES).wrapping_add(12 * index), &mut row)?;
        let h = |i: usize| u16::from_le_bytes([row[2 * i], row[2 * i + 1]]);
        Ok(Edge { vertex: [h(0), h(1)], next: [h(2), h(3)], surface: [h(4), h(5)] })
    }

    pub fn vertex(&self, index: u32) -> Result<Vertex, Bail> {
        if index >= self.bsp.header()[2 * block::VERTICES] {
            return Err(Bail::Data);
        }
        let at = self.bsp.block_addr(block::VERTICES).wrapping_add(16 * index);
        let p = self.g.vec3(at)?;
        Ok(Vertex { point: p.map(f), edge: self.g.u16(at.wrapping_add(12))? })
    }

    /// A surface's ring as Halo 1 walks it (`0x86a40`, `0x86f50`): from
    /// the first edge, side 1 when the edge's right surface is this one;
    /// the side's vertex, then the forward (side 0) or reverse (side 1)
    /// edge, until the first edge comes round. `(edge, side)` pairs.
    pub fn ring(&self, surface: u32) -> Result<Vec<(u32, usize)>, Bail> {
        let first = self.surface(surface)?.first_edge;
        let mut out = Vec::new();
        let mut e = first;
        loop {
            let edge = self.edge(e)?;
            let side = usize::from(u32::from(edge.surface[1]) == surface);
            out.push((e, side));
            e = u32::from(edge.next[side]);
            if e == first {
                return Ok(out);
            }
            if out.len() >= MAX_RING {
                return Err(Bail::Data);
            }
        }
    }

    /// The surface's polygon (`0x86a40`): each ring edge's side vertex.
    pub fn surface_points(&self, surface: u32) -> Result<Vec<[f32; 3]>, Bail> {
        self.ring(surface)?
            .into_iter()
            .map(|(e, side)| Ok(self.vertex(u32::from(self.edge(e)?.vertex[side]))?.point))
            .collect()
    }
}

/// The dominant axis of a normal as `0x88010`..`0x8806e` (and `0x85097`)
/// pick it: z when `|z| >= |y|` and `|z| >= |x|`, else y when `|y| >= |x|`,
/// else x. An unordered compare is "below", as `test ah,1` reads C0.
pub fn dominant_axis(n: [f32; 3]) -> usize {
    let [x, y, z] = n.map(f32::abs);
    let below = |a: f32, b: f32| !(a >= b);
    if !below(z, y) && !below(z, x) {
        2
    } else if !below(y, x) {
        1
    } else {
        0
    }
}

/// The walk's state: `0x88110`'s frame.
struct Walk<'a, 'g, G> {
    geo: &'a Geometry<'g, G>,
    point: [f32; 3],
    radius: f32,
    /// The breakable mask: bit `i` set while breakable surface `i` stands.
    intact: Option<&'a [u32]>,
    stack: Vec<(u32, bool)>,
    /// The projection of the current reference: row and `u`, `v`.
    row: usize,
    uv: [f32; 2],
    out: Gathered,
    steps: u32,
}

fn push_unique(list: &mut Vec<u32>, x: u32) {
    if !list.contains(&x) && list.len() < MAX_LIST {
        list.push(x);
    }
}

/// Every surface, edge and vertex of the structure BSP Halo 1's walk finds
/// within `radius` of `point` (`0x88110`; `0x171f10` passes the query
/// radius plus `0.0625`). `intact` is the breakable mask (bit set: the
/// breakable surface stands); `None` is a structure with no broken
/// surfaces.
pub fn in_sphere<G: GuestRead>(
    geo: &Geometry<'_, G>,
    point: [f32; 3],
    radius: f32,
    intact: Option<&[u32]>,
) -> Result<Gathered, Bail> {
    let mut w = Walk {
        geo,
        point,
        radius,
        intact,
        stack: Vec::new(),
        row: 0,
        uv: [0.0; 2],
        out: Gathered::default(),
        steps: 0,
    };
    if !geo.bsp.nodes.is_empty() {
        w.node(0)?;
    }
    Ok(w.out)
}

/// Visits a walk may take: every node, 2D node and leaf a few times over.
fn budget(bsp: &Bsp) -> u32 {
    let n = bsp.nodes.len() + bsp.nodes_2d.len() + bsp.leaves.len();
    (4 * n + 64) as u32
}

impl<G: GuestRead> Walk<'_, '_, G> {
    fn step(&mut self) -> Result<(), Bail> {
        self.steps += 1;
        if self.steps > budget(self.geo.bsp) {
            return Err(Bail::Depth);
        }
        Ok(())
    }

    /// `0x87ea0`: at a node, `dist = ((nz*pz + ny*py) + nx*px) - d`; the
    /// back child when `dist <= -r`, both (back with the plane flipped on
    /// the stack, then front) when `dist < r`, else the front.
    fn node(&mut self, mut child: u32) -> Result<(), Bail> {
        loop {
            self.step()?;
            if child & LEAF != 0 {
                return if child == NONE { Ok(()) } else { self.leaf(child & 0x7f_ffff) };
            }
            let n = *self.geo.bsp.nodes.get(child as usize).ok_or(Bail::Data)?;
            if n.bad != 0 {
                return Err(Bail::Data);
            }
            let [nx, ny, nz, d] = n.plane.map(|b| f64::from(f(b)));
            let p = self.point.map(f64::from);
            let dist = ((nz * p[2] + ny * p[1]) + nx * p[0]) - d;
            let r = f64::from(self.radius);
            // `fcom r; test ah,5; jp`: only an ordered "below" straddles.
            let inside = dist < r;
            // `fcomp -r; test ah,41h; jne`: below, equal or unordered goes
            // back.
            if !(dist > -r) {
                child = n.child[0];
                continue;
            }
            if !inside {
                child = n.child[1];
                continue;
            }
            if self.stack.len() >= MAX_STACK {
                return Err(Bail::Depth);
            }
            self.stack.push((n.plane_index, true));
            self.node(n.child[0])?;
            self.stack.pop();
            self.stack.push((n.plane_index, false));
            let r = self.node(n.child[1]);
            self.stack.pop();
            return r;
        }
    }

    /// The leaf half of `0x87ea0`: list the leaf, then each 2D reference on
    /// a stacked plane (same index and side) projects the point onto its
    /// plane and walks its 2D tree.
    fn leaf(&mut self, leaf: u32) -> Result<(), Bail> {
        push_unique(&mut self.out.leaves, leaf);
        let l = *self.geo.bsp.leaves.get(leaf as usize).ok_or(Bail::Data)?;
        for i in 0..u32::from(l.ref_count) {
            let r = *self.geo.bsp.refs.get((l.first() + i) as usize).ok_or(Bail::Data)?;
            let index = r.plane;
            let flip = r.flipped();
            if !self.stack.iter().any(|&(p, back)| p == index && back == flip) {
                continue;
            }
            // `0x87fe7`: -dist = -(((pz*nz + py*ny) + nx*px) - d), then
            // `proj = -dist * n + p`, each stored.
            let [nx, ny, nz, d] = self.geo.plane(index)?;
            let p = self.point;
            let dist = ((f64::from(p[2]) * f64::from(nz) + f64::from(p[1]) * f64::from(ny))
                + f64::from(nx) * f64::from(p[0]))
                - f64::from(d);
            let k = -dist;
            let n = [nx, ny, nz];
            let proj: [f32; 3] = std::array::from_fn(|a| (k * f64::from(n[a]) + f64::from(p[a])) as f32);
            let axis = dominant_axis(n);
            let positive = n[axis] > 0.0;
            let sign = usize::from(positive != flip);
            self.row = 2 * axis + sign;
            let [u, v] = H1_PROJECTION[self.row];
            self.uv = [proj[u], proj[v]];
            self.node_2d(r.node)?;
        }
        Ok(())
    }

    /// `0x87e10`: `dist = (b*v + u*a) - d`; the back child when
    /// `dist <= r`, then the front when `dist >= -r`.
    fn node_2d(&mut self, mut child: u32) -> Result<(), Bail> {
        loop {
            self.step()?;
            if child == NONE {
                // Halo 2's "no surface" child: nothing to pick here.
                return Ok(());
            }
            if child & SURFACE != 0 {
                return self.pick(child & !SURFACE);
            }
            let n = *self.geo.bsp.nodes_2d.get(child as usize).ok_or(Bail::Data)?;
            let [a, b, d] = [n.a, n.b, n.d].map(|x| f64::from(f(x)));
            let [u, v] = self.uv.map(f64::from);
            let dist = (b * v + u * a) - d;
            let r = f64::from(self.radius);
            // `test ah,41h; jp`: below or equal; `test ah,1; jne`: an
            // unordered compare is below.
            let back = dist <= r;
            let front = dist >= -r;
            if back {
                self.node_2d(n.child[0])?;
            }
            if !front {
                return Ok(());
            }
            child = n.child[1];
        }
    }

    /// `0x86f50`: a surface the 2D walk reached. A breakable surface that
    /// no longer stands is skipped. The surface is listed when a ring
    /// vertex is within the radius (listing the vertex), when a ring edge
    /// is (listing the edge, `0xb0cb0`), or else when the projected point
    /// is inside the ring (every edge's cross product `>= 0`).
    fn pick(&mut self, surface: u32) -> Result<(), Bail> {
        let geo = self.geo;
        let s = geo.surface(surface)?;
        if s.flags & BREAKABLE != 0
            && s.breakable < MAX_BREAKABLE
            && let Some(mask) = self.intact
        {
            let i = usize::from(s.breakable);
            let word = mask.get(i >> 5).copied().ok_or(Bail::Data)?;
            if word & (1 << (i & 31)) == 0 {
                return Ok(());
            }
        }
        let r = f64::from(self.radius);
        let r2 = (r * r) as f32;
        let ring = geo.ring(surface)?;
        let p = self.point;
        let mut found = false;
        for &(e, side) in &ring {
            let edge = geo.edge(e)?;
            let v = geo.vertex(u32::from(edge.vertex[side]))?.point;
            // `subps; mulps; addss; addss`: (dx² + dy²) + dz², all f32.
            let d: [f32; 3] = std::array::from_fn(|i| v[i] - p[i]);
            let sq = d.map(|x| x * x);
            let dist2 = (sq[0] + sq[1]) + sq[2];
            if dist2 <= r2 {
                push_unique(&mut self.out.vertices, u32::from(edge.vertex[side]));
                found = true;
            }
        }
        for &(e, side) in &ring {
            let edge = geo.edge(e)?;
            let a = geo.vertex(u32::from(edge.vertex[side]))?.point;
            let b = geo.vertex(u32::from(edge.vertex[1 - side]))?.point;
            let delta: [f32; 3] = std::array::from_fn(|i| (f64::from(b[i]) - f64::from(a[i])) as f32);
            if segment_near(a, delta, p, self.radius) {
                push_unique(&mut self.out.edges, e);
                found = true;
            }
        }
        if !found {
            let [u, v] = H1_PROJECTION[self.row];
            let [pu, pv] = self.uv.map(f64::from);
            for &(e, side) in &ring {
                let edge = geo.edge(e)?;
                let a = geo.vertex(u32::from(edge.vertex[side]))?.point;
                let b = geo.vertex(u32::from(edge.vertex[1 - side]))?.point;
                // `0x87218`: `au` is stored, the rest stay in registers.
                let au = f64::from((f64::from(a[u]) - pu) as f32);
                let av = f64::from(a[v]) - pv;
                let bu = f64::from(b[u]) - pu;
                let bv = f64::from(b[v]) - pv;
                let cross = au * bv - av * bu;
                // `test ah,5; jnp`: only an ordered "below" leaves.
                if cross < 0.0 {
                    return Ok(());
                }
            }
        }
        push_unique(&mut self.out.surfaces, surface);
        Ok(())
    }
}

/// `0xb0cb0`: whether the segment `origin + s * delta`, `s` in `[0, 1]`,
/// comes within `radius` of `point`. `c = |origin - point|² - r²` (stored)
/// below zero: inside at the start. Else `t = delta . (origin - point)`
/// (stored) must be below zero, the discriminant `t² - |delta|² c`
/// (stored) above zero, and `x = -|delta|² - t` either below zero or with
/// `x² <` the discriminant.
pub fn segment_near(origin: [f32; 3], delta: [f32; 3], point: [f32; 3], radius: f32) -> bool {
    let a: [f64; 3] = std::array::from_fn(|i| f64::from(origin[i]) - f64::from(point[i]));
    let l = (a[2] * a[2] + a[1] * a[1]) + a[0] * a[0];
    let r = f64::from(radius);
    let c64 = l - r * r;
    let c = c64 as f32;
    if c64 < 0.0 {
        return true;
    }
    let [dx, dy, dz] = delta.map(f64::from);
    let t = ((dz * a[2] + dy * a[1]) + dx * a[0]) as f32;
    // `test ah,1; je`: C0 (below or unordered) goes on.
    if t >= 0.0 {
        return false;
    }
    let dd = (dz * dz + dy * dy) + dx * dx;
    let t = f64::from(t);
    let disc64 = t * t - dd * f64::from(c);
    let disc = disc64 as f32;
    // `test ah,41h; jp`: above or unordered goes on.
    if disc64 <= 0.0 {
        return false;
    }
    let x = -dd - t;
    if x < 0.0 {
        return true;
    }
    x * x < f64::from(disc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::{Builder, CONSTS, Image, leaf, surface};

    /// One floor: the square `[-4, 4]²` at z = 0, facing up, over solid.
    fn floor() -> (Image, Bsp) {
        let mut b = Builder::default();
        b.planes.push([0.0, 0.0, 1.0, 0.0]);
        b.nodes.push((0, crate::synth::SOLID, leaf(0)));
        b.leaves.push((0, 1, 0));
        b.refs.push((0, 0));
        // One 2D node that always reaches the surface.
        b.nodes_2d.push(([0.0, 0.0, -1.0], [surface(0), surface(0)]));
        let pts = [[-4.0, -4.0, 0.0], [4.0, -4.0, 0.0], [4.0, 4.0, 0.0], [-4.0, 4.0, 0.0]];
        let e0 = b.ring(0, &pts, false);
        b.surfaces.push((0, e0, 0, 0, 7));
        let at = 0x1000;
        let mut img = Image::new(at, b.size() as usize + 64);
        b.write(at, |a, d| img.put(a, d));
        let header = Bsp::read_header(&img, at).unwrap();
        let bsp = Bsp::decode(&img, at, header, &CONSTS).unwrap();
        (img, bsp)
    }

    #[test]
    fn a_point_above_the_middle_lists_the_surface_only() {
        let (img, bsp) = floor();
        let geo = Geometry { bsp: &bsp, g: &img };
        let got = in_sphere(&geo, [0.0, 0.0, 0.5], 1.0, None).unwrap();
        assert_eq!(got.surfaces, [0]);
        assert!(got.edges.is_empty() && got.vertices.is_empty());
        assert_eq!(geo.surface_points(0).unwrap().len(), 4);
    }

    #[test]
    fn a_point_beyond_the_radius_lists_nothing() {
        let (img, bsp) = floor();
        let geo = Geometry { bsp: &bsp, g: &img };
        let got = in_sphere(&geo, [0.0, 0.0, 2.0], 1.0, None).unwrap();
        assert!(got.surfaces.is_empty());
    }

    #[test]
    fn a_point_near_a_corner_lists_its_vertex_and_edges() {
        let (img, bsp) = floor();
        let geo = Geometry { bsp: &bsp, g: &img };
        let got = in_sphere(&geo, [4.2, 4.2, 0.1], 0.5, None).unwrap();
        assert_eq!(got.surfaces, [0]);
        assert_eq!(got.vertices.len(), 1);
        assert_eq!(got.edges.len(), 2);
    }

    #[test]
    fn segment_near_follows_the_closest_approach() {
        assert!(segment_near([-1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.5, 0.0], 1.0));
        assert!(!segment_near([-1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 1.5, 0.0], 1.0));
        // Moving away from the point: only the start counts.
        assert!(!segment_near([2.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 0.0], 1.0));
        assert!(segment_near([0.5, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 0.0], 1.0));
    }
}
