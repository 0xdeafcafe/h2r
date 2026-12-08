//! The receivers (gpu-lightmaps.md, "The bake", step 2): a mesh's
//! triangles drawn at their lightmap UVs into one page-sized target a
//! page, so each covered texel knows its world position, smooth and flat normals,
//! tangent frame, triangle and chart.
//!
//! A texel is covered when its centre is inside a triangle in UV space
//! (the GPU's top-left rule decides a centre exactly on an edge; the
//! [`reference`] takes it for every triangle that has it, the last one
//! winning, as draws overwrite). Two passes over the same triangles write
//! the targets, to stay within 32 bytes of colour attachment a pixel:
//! pass A the position (`Rgba32Float`) and the triangle and chart
//! (`Rg32Uint`), pass B the normal and the tangent (`Rgba32Float`).
//!
//! A texel's normal is the smooth one, its triangle's vertex normals
//! interpolated at the texel ([`smooth_normal`]), so a curved surface cut
//! into flat triangles (a rock) bakes and draws without facets;
//! [`Texel::flat`] keeps the triangle's own normal, which rays lift along
//! and which the surface's plane is square to.
//!
//! [`resolve`] then makes the bake's receivers leak-free
//! (lighting-tiers.md, "No leaks, no seams"):
//!
//! - An uncovered texel that a triangle overlaps takes a receiver at the
//!   triangle's nearest point to its centre ([`edge_receivers`]), so a
//!   chart's edge texels are sampled, not filled from their neighbours.
//! - The 16 footprint positions of each covered texel are stored
//!   ([`Footprints`]). A cell centre inside the texel's triangle is that
//!   point; one outside moves to the triangle of the same chart that
//!   covers its UV, or else to the nearest point of the texel's own
//!   triangle. A segment from the texel's centre to the point that meets
//!   geometry ends at the hit, so no point sits behind a wall or inside
//!   the solid a chart runs under.
//!
//! A page that has not been resolved finds its footprint from the stored
//! triangle: its plane at the 4 by 4 sub-texel centres, extrapolated past
//! a chart's edge by no more than [`FOOTPRINT_REACH`] of the triangle.
//!
//! The mesh is plain (positions, normals, tangents, lightmap UVs, page,
//! chart) so a disc BSP adapter can fill it later.
use crate::flat::{Ray, Record};
use crate::{V3, add, cross, dot, length, scale, sub, unit};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("receivers.wgsl");
/// Footprint positions a texel has: a 4 by 4 grid.
pub const FOOTPRINT: usize = 16;
/// [`Texel::tri`] of an uncovered texel.
pub const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: V3,
    /// The smooth normal: a texel's normal is these interpolated
    /// ([`smooth_normal`]). One that is zero or faces away from the flat
    /// normal's side takes the flat normal.
    pub normal: V3,
    /// Tangent and the sign of the bitangent.
    pub tangent: [f32; 4],
    /// Lightmap UV in `[0, 1]`, `v` down the page.
    pub uv: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeshTri {
    pub v: [Vertex; 3],
    pub page: u32,
    pub chart: u32,
}

impl MeshTri {
    /// The geometric normal, turned to the side the vertex normals face;
    /// `None` for a degenerate triangle.
    pub fn flat_normal(&self) -> Option<V3> {
        let p = self.v.map(|v| v.position);
        let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])))?;
        let s = self.v.iter().fold([0.0; 3], |a, v| add(a, v.normal));
        Some(if dot(n, s) < 0.0 { scale(n, -1.0) } else { n })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub tris: Vec<MeshTri>,
}

impl Mesh {
    /// Pages the mesh draws on.
    pub fn pages(&self) -> u32 {
        self.tris.iter().map(|t| t.page + 1).max().unwrap_or(0)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Texel {
    /// Index into [`Mesh::tris`], or [`NONE`].
    pub tri: u32,
    pub chart: u32,
    pub position: V3,
    /// The smooth normal ([`smooth_normal`]): the tangent frame's `z`,
    /// which the layers are stored about and the arm draws about.
    pub normal: V3,
    /// The triangle's own normal ([`MeshTri::flat_normal`]): rays lift
    /// along it, and the surface's plane is square to it.
    pub flat: V3,
    /// Unit tangent and the bitangent's sign: `bitangent = cross(normal,
    /// tangent) * w`.
    pub tangent: [f32; 4],
}

impl Texel {
    pub const EMPTY: Self = Self {
        tri: NONE,
        chart: 0,
        position: [0.0; 3],
        normal: [0.0; 3],
        flat: [0.0; 3],
        tangent: [0.0; 4],
    };
    pub fn covered(&self) -> bool {
        self.tri != NONE
    }
}

/// One page's texels, row-major from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub index: u32,
    pub size: [u32; 2],
    pub texels: Vec<Texel>,
    /// The covered texels' footprints once [`resolve`] has run; `None`
    /// finds them from the triangle ([`footprint_at`]).
    pub footprints: Option<Footprints>,
}

/// The stored footprint positions of a page's covered texels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Footprints {
    /// Per texel, row-major, its row of `points`, or [`NONE`].
    pub(crate) index: Vec<u32>,
    pub(crate) points: Vec<[V3; FOOTPRINT]>,
    /// Per row, bit `k` set where point `k` sits on the smooth surface
    /// above its triangle ([`smooth_point`]).
    pub(crate) lifted: Vec<u16>,
}

impl Footprints {
    /// Texel `i`'s 16 positions, in row order.
    pub fn of(&self, i: usize) -> Option<&[V3; FOOTPRINT]> {
        let r = *self.index.get(i)?;
        (r != NONE).then(|| &self.points[r as usize])
    }

    /// Whether texel `i`'s point `k` sits on the smooth surface above its
    /// triangle rather than on the triangle.
    pub fn lifted(&self, i: usize, k: usize) -> bool {
        match self.index.get(i) {
            Some(&r) if r != NONE => self.lifted.get(r as usize).is_some_and(|m| m & (1 << k) != 0),
            _ => false,
        }
    }

    /// The bytes they hold for a page of `texels` texels, `covered` of
    /// them covered.
    pub fn bytes(texels: usize, covered: usize) -> usize {
        texels * 4 + covered * (std::mem::size_of::<[V3; FOOTPRINT]>() + 2)
    }
}

impl Page {
    pub fn at(&self, x: u32, y: u32) -> &Texel {
        &self.texels[(y * self.size[0] + x) as usize]
    }
    pub fn covered(&self) -> usize {
        self.texels.iter().filter(|t| t.covered()).count()
    }
}

/// Barycentrics of `q` in the triangle's UVs, `None` for a triangle of no
/// UV area.
pub(crate) fn bary(t: &MeshTri, q: [f32; 2]) -> Option<[f32; 3]> {
    let [a, b, c] = t.v.map(|v| v.uv);
    let det = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    if !(det.abs() > 0.0) {
        return None;
    }
    let w1 = ((q[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (q[1] - a[1])) / det;
    let w2 = ((b[0] - a[0]) * (q[1] - a[1]) - (q[0] - a[0]) * (b[1] - a[1])) / det;
    Some([1.0 - w1 - w2, w1, w2])
}

fn blend<const N: usize>(w: [f32; 3], a: [f32; N], b: [f32; N], c: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| w[0] * a[i] + w[1] * b[i] + w[2] * c[i])
}

fn unit_tangent(t: [f32; 4]) -> [f32; 4] {
    let u = unit([t[0], t[1], t[2]]).unwrap_or([0.0; 3]);
    [u[0], u[1], u[2], t[3]]
}

/// Below this cosine to the flat normal a smooth normal is not trusted:
/// the texel takes the flat one.
pub const SMOOTH_FLOOR: f32 = 0.1;
/// The most a smooth normal leans off its triangle's: cosine 0.5, 60
/// degrees (the transport's welding bound, `transport::smooth_normals`).
/// One that leans further is turned towards the flat normal until it
/// leans this much ([`settle_normal`]).
///
/// A vertex normal smoothed across a fold (a cliff's face and the ledge
/// over it) can lean 70 to 80 degrees off a triangle beside the fold.
/// Lit and gathered about it, the triangle's light came from where its
/// face cannot see: its cosine lobe ran into the rock beside it, so its
/// sky and bounce were near zero, and the live sun lit it by the ledge's
/// facing, dark at noon and lit at a low sun. Whole triangles went dark as
/// a unit on Coagulation's cliffs (lab audit 09, 12).
pub const SMOOTH_LEAN: f32 = 0.5;

/// Vertex `v`'s normal as the receivers interpolate it ([`settle_normal`]).
fn vertex_normal(v: &Vertex, flat: V3) -> V3 {
    settle_normal(v.normal, flat)
}

/// `n` made unit; `flat` where that fails or leans past [`SMOOTH_FLOOR`]
/// of it; turned towards `flat` in their plane to lean [`SMOOTH_LEAN`]
/// where it leans further. `flat` is unit. The disc's receivers settle
/// their shading normals the same (`cmd-live`'s `gi::disc`).
pub fn settle_normal(n: V3, flat: V3) -> V3 {
    let Some(n) = unit(n) else { return flat };
    let c = dot(n, flat);
    if !(c > SMOOTH_FLOOR) {
        return flat;
    }
    if c >= SMOOTH_LEAN {
        return n;
    }
    match unit(sub(n, scale(flat, c))) {
        Some(side) => {
            let s = (1.0 - SMOOTH_LEAN * SMOOTH_LEAN).sqrt();
            add(scale(flat, SMOOTH_LEAN), scale(side, s))
        }
        None => flat,
    }
}

/// The point at barycentrics `w` of `t` on its Phong-tessellated surface
/// (Boubekeur and Alexa 2008, the shape its vertex normals describe),
/// where that surface lies above the triangle; `None` where it lies on or
/// below it (a concave corner) or the triangle has no normal. The
/// terminator fix of Hanika, "Hacking the shadow terminator" (Ray Tracing
/// Gems II, ch. 4): a ray from a facet of a smooth convex surface leaves
/// from the surface the shading shows, so a facet does not shade its
/// neighbour. Two triangles that share an edge's vertex normals give the
/// same point along it.
pub fn smooth_point(t: &MeshTri, w: [f32; 3]) -> Option<V3> {
    let flat = t.flat_normal()?;
    let p = blend(w, t.v[0].position, t.v[1].position, t.v[2].position);
    let mut q = [0.0f32; 3];
    for (i, v) in t.v.iter().enumerate() {
        let n = vertex_normal(v, flat);
        let along = dot(sub(p, v.position), n);
        q = add(q, scale(sub(p, scale(n, along)), w[i]));
    }
    (dot(sub(q, p), flat) > 0.0).then_some(q)
}

/// The smooth normal at barycentrics `w` of `t`, whose flat normal is
/// `flat`: the vertex normals ([`vertex_normal`]) interpolated and made
/// unit, as the GPU's raster interpolates them.
pub fn smooth_normal(t: &MeshTri, flat: V3, w: [f32; 3]) -> V3 {
    let n = t.v.map(|v| vertex_normal(&v, flat));
    settle_normal(blend(w, n[0], n[1], n[2]), flat)
}

/// Triangle `i`'s texel at barycentrics `w`; `None` for a triangle with
/// no normal.
fn texel_on(mesh: &Mesh, i: usize, w: [f32; 3]) -> Option<Texel> {
    let t = &mesh.tris[i];
    let flat = t.flat_normal()?;
    let [a, b, c] = t.v;
    Some(Texel {
        tri: i as u32,
        chart: t.chart,
        position: blend(w, a.position, b.position, c.position),
        normal: smooth_normal(t, flat, w),
        flat,
        tangent: unit_tangent(blend(w, a.tangent, b.tangent, c.tangent)),
    })
}

/// The CPU rasteriser the GPU's is tested against: barycentrics at each
/// texel centre.
pub fn reference(mesh: &Mesh, page: u32, size: [u32; 2]) -> Page {
    let mut texels = vec![Texel::EMPTY; (size[0] * size[1]) as usize];
    for (i, t) in mesh.tris.iter().enumerate() {
        if t.flat_normal().is_none() {
            continue;
        }
        if t.page != page || bary(t, [0.0; 2]).is_none() {
            continue;
        }
        for y in 0..size[1] {
            for x in 0..size[0] {
                let q = [
                    (x as f32 + 0.5) / size[0] as f32,
                    (y as f32 + 0.5) / size[1] as f32,
                ];
                let w = bary(t, q).expect("a triangle with UV area");
                if w.iter().any(|&w| w < 0.0) {
                    continue;
                }
                texels[(y * size[0] + x) as usize] = texel_on(mesh, i, w).expect("a normal");
            }
        }
    }
    Page {
        index: page,
        size,
        texels,
        footprints: None,
    }
}

/// [`reference`] with each triangle tried only at the texels its UV box
/// holds: the same page in time a page's triangles' area, for a caller
/// that rasterises whole disc pages on the CPU (`crate::level`).
pub fn raster(mesh: &Mesh, page: u32, size: [u32; 2]) -> Page {
    let mut texels = vec![Texel::EMPTY; (size[0] as usize) * (size[1] as usize)];
    for (i, t) in mesh.tris.iter().enumerate() {
        if t.page != page || t.flat_normal().is_none() || bary(t, [0.0; 2]).is_none() {
            continue;
        }
        let span = |k: usize, n: u32| {
            let v = t.v.map(|v| v.uv[k] * n as f32);
            let lo = v.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if !(lo.is_finite() && hi.is_finite()) {
                return 0..0;
            }
            let lo = (lo - 0.5).floor().max(0.0) as u32;
            let hi = ((hi - 0.5).ceil().max(-1.0) + 1.0).min(n as f32) as u32;
            lo.min(n)..hi
        };
        for y in span(1, size[1]) {
            for x in span(0, size[0]) {
                let q = [(x as f32 + 0.5) / size[0] as f32, (y as f32 + 0.5) / size[1] as f32];
                let Some(w) = bary(t, q) else { continue };
                if w.iter().any(|&w| w < 0.0) {
                    continue;
                }
                if let Some(texel) = texel_on(mesh, i, w) {
                    texels[(y * size[0] + x) as usize] = texel;
                }
            }
        }
    }
    Page { index: page, size, texels, footprints: None }
}

/// How far past its triangle a footprint may reach, in barycentric units
/// of that triangle: every footprint point keeps each barycentric
/// coordinate at or above `-FOOTPRINT_REACH`, so it stays within about a
/// quarter of the triangle's own size of it.
///
/// Without the bound a triangle that is thin in UV and not in the world
/// (a sliver, or a thin one whose lightmap coordinates the disc's
/// quantisation made nearly collinear) maps one texel's cell onto metres
/// of its plane: the footprint lands inside or behind the rock around
/// it, its rays start in solid (buried) or shadowed, and the whole
/// triangle bakes near black.
pub const FOOTPRINT_REACH: f32 = 0.25;

/// The share of texel `(x, y)`'s full footprint its points keep, about
/// the texel's centre, so none leaves triangle `t` by more than
/// [`FOOTPRINT_REACH`]: 1 for a texel whose footprint stays near its
/// triangle (a chart's edge extrapolates by under a texel), less for a
/// texel of a triangle with almost no UV area, 0 where even the centre's
/// barycentrics are not finite.
pub fn footprint_scale(t: &MeshTri, size: [u32; 2], x: u32, y: u32) -> f32 {
    let at = |fx: f32, fy: f32| {
        [
            (x as f32 + fx) / size[0] as f32,
            (y as f32 + fy) / size[1] as f32,
        ]
    };
    let Some(c) = bary(t, at(0.5, 0.5)).filter(|c| c.iter().all(|v| v.is_finite())) else {
        return 0.0;
    };
    // Barycentrics are affine in UV: over the 4 by 4 cell centres the
    // least of each is at a corner cell.
    let mut s = 1.0f32;
    for (fx, fy) in [(0.125, 0.125), (0.875, 0.125), (0.125, 0.875), (0.875, 0.875)] {
        let Some(w) = bary(t, at(fx, fy)) else {
            return 0.0;
        };
        for j in 0..3 {
            if !w[j].is_finite() {
                return 0.0;
            }
            if w[j] < -FOOTPRINT_REACH {
                // c + s (w - c) >= -REACH, with w - c < 0.
                let room = (c[j] + FOOTPRINT_REACH).max(0.0);
                let fall = c[j] - w[j];
                s = s.min(if fall > 0.0 { room / fall } else { 0.0 });
            }
        }
    }
    s.clamp(0.0, 1.0)
}

/// Footprint position `k` (`0..16`, row order) of texel `(x, y)`: the
/// triangle's plane at the centre of the texel's `k`-th cell of a 4 by 4
/// grid, the grid drawn in towards the texel's centre by
/// [`footprint_scale`] where it would leave the triangle by over
/// [`FOOTPRINT_REACH`]. The points stay affine in the cell (the GPU's
/// paths step from the first along x and y). A triangle with no UV area,
/// or a footprint drawn in to nothing, gives the texel's position.
///
/// A resolved page ([`resolve`]) gives its stored points instead.
pub fn footprint_at(mesh: &Mesh, page: &Page, x: u32, y: u32, k: usize) -> V3 {
    let texel = page.at(x, y);
    if !texel.covered() {
        return texel.position;
    }
    if let Some(points) = page
        .footprints
        .as_ref()
        .and_then(|f| f.of((y * page.size[0] + x) as usize))
    {
        return points[k];
    }
    let t = &mesh.tris[texel.tri as usize];
    let s = footprint_scale(t, page.size, x, y);
    if s <= 0.0 {
        return texel.position;
    }
    let (kx, ky) = ((k % 4) as f32, (k / 4) as f32);
    // A full footprint takes the cell centres as they are, so a texel the
    // bound leaves alone keeps its points bit for bit.
    let cell = |kk: f32| if s >= 1.0 { (kk + 0.5) / 4.0 } else { 0.5 + s * ((kk + 0.5) / 4.0 - 0.5) };
    let q = [
        (x as f32 + cell(kx)) / page.size[0] as f32,
        (y as f32 + cell(ky)) / page.size[1] as f32,
    ];
    match bary(t, q) {
        Some(w) => blend(w, t.v[0].position, t.v[1].position, t.v[2].position),
        None => texel.position,
    }
}

/// Footprint position `k` of texel `(x, y)` on the texel's facet: the
/// stored point ([`footprint_at`]), or for one lifted to the smooth
/// surface ([`Footprints::lifted`]) its foot on the texel's facet: the
/// cell centre on the texel's triangle, or the triangle's point nearest
/// it in UV where the cell lies on a neighbour (as [`footprint_point`]
/// found it before the lift).
///
/// The foot is found again from the cell, not by dropping the lifted
/// point onto the plane: the smooth surface rises along the vertex
/// normals, not the flat one, so a drop lands a fair share of a texel
/// off the cell, past a stone's foot and out of its shade.
///
/// The smooth surface is the terminator fix's: a ray that faces a light by
/// the smooth normal but leaves below the facet starts there
/// (`sun::texel_rays`). A ray that leaves above the facet starts here: the
/// facet does not block it, and over a large triangle with bent normals
/// the smooth surface lies tens of centimetres off the ground, where a
/// ray sees over the stone or crest that shades the texel and out of the
/// crease beside it (lab audit 04, 05, 07: lit bands in shade and lit
/// lines along terrain creases).
pub fn facet_point(mesh: &Mesh, page: &Page, x: u32, y: u32, k: usize) -> V3 {
    let p = footprint_at(mesh, page, x, y, k);
    let i = (y * page.size[0] + x) as usize;
    if !page.footprints.as_ref().is_some_and(|f| f.lifted(i, k)) {
        return p;
    }
    let texel = page.at(x, y);
    let t = &mesh.tris[texel.tri as usize];
    let q = [
        (x as f32 + ((k % 4) as f32 + 0.5) / 4.0) / page.size[0] as f32,
        (y as f32 + ((k / 4) as f32 + 0.5) / 4.0) / page.size[1] as f32,
    ];
    if let Some((w, _)) = nearest(t, q, page.size) {
        return blend(w, t.v[0].position, t.v[1].position, t.v[2].position);
    }
    match unit(texel.flat) {
        Some(n) => sub(p, scale(n, dot(sub(p, texel.position), n))),
        None => p,
    }
}

/// Covered texels of `page` whose footprint [`footprint_scale`] draws in:
/// texels of triangles with almost no UV area for their size in the world.
pub fn held_footprints(mesh: &Mesh, page: &Page) -> usize {
    let w = page.size[0] as usize;
    page.texels
        .iter()
        .enumerate()
        .filter(|(i, t)| {
            t.covered()
                && footprint_scale(&mesh.tris[t.tri as usize], page.size, (i % w) as u32, (i / w) as u32) < 1.0
        })
        .count()
}

/// The 16 footprint positions of texel `(x, y)`, in row order.
pub fn footprint(mesh: &Mesh, page: &Page, x: u32, y: u32) -> [V3; FOOTPRINT] {
    std::array::from_fn(|k| footprint_at(mesh, page, x, y, k))
}

/// The bitangent of a texel's frame.
pub fn bitangent(t: &Texel) -> V3 {
    scale(
        cross(t.normal, [t.tangent[0], t.tangent[1], t.tangent[2]]),
        t.tangent[3],
    )
}

/// The world size of a texel of a page of `size` on triangle `t`: the
/// square root of the world area one texel's UV area covers. `None` for a
/// triangle of no UV area.
pub fn texel_world_size(t: &MeshTri, size: [u32; 2]) -> Option<f32> {
    let [a, b, c] = t.v.map(|v| v.uv);
    let uv = 0.5
        * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs()
        * size[0] as f32
        * size[1] as f32;
    let p = t.v.map(|v| v.position);
    let world = 0.5 * length(cross(sub(p[1], p[0]), sub(p[2], p[0])));
    (uv > 0.0).then(|| (world / uv).sqrt())
}

/// How far above the surface the segment from a texel's centre to a
/// footprint point runs, and how far short of a hit the point stops.
pub const SEGMENT_LIFT: f32 = 2e-3;

/// Covered texels whose segments [`resolve`] traces in one call.
const SEGMENT_BLOCK: usize = 1 << 17;

/// A page's triangles listed under every texel their UV boxes touch.
struct UvIndex {
    size: [u32; 2],
    start: Vec<u32>,
    tris: Vec<u32>,
}

impl UvIndex {
    fn new(mesh: &Mesh, page: u32, size: [u32; 2]) -> Self {
        let n = (size[0] * size[1]) as usize;
        let boxes: Vec<(u32, [u32; 4])> = mesh
            .tris
            .iter()
            .enumerate()
            .filter(|(_, t)| t.page == page && t.flat_normal().is_some() && bary(t, [0.0; 2]).is_some())
            .map(|(i, t)| (i as u32, texel_box(t, size)))
            .collect();
        let cells = |b: [u32; 4]| (b[1]..=b[3]).flat_map(move |y| (b[0]..=b[2]).map(move |x| (y * size[0] + x) as usize));
        let mut start = vec![0u32; n + 1];
        for &(_, b) in &boxes {
            for j in cells(b) {
                start[j + 1] += 1;
            }
        }
        for j in 0..n {
            start[j + 1] += start[j];
        }
        let mut next = start.clone();
        let mut tris = vec![0u32; start[n] as usize];
        for &(i, b) in &boxes {
            for j in cells(b) {
                tris[next[j] as usize] = i;
                next[j] += 1;
            }
        }
        Self { size, start, tris }
    }

    /// The triangles whose UV boxes touch texel `(x, y)`.
    fn at(&self, x: u32, y: u32) -> &[u32] {
        let j = (y * self.size[0] + x) as usize;
        &self.tris[self.start[j] as usize..self.start[j + 1] as usize]
    }

    /// The triangles whose UV boxes touch the texel `q` is in.
    fn near(&self, q: [f32; 2]) -> &[u32] {
        let cell = |v: f32, n: u32| ((v * n as f32).floor().max(0.0) as u32).min(n - 1);
        self.at(cell(q[0], self.size[0]), cell(q[1], self.size[1]))
    }
}

/// The texels `t`'s UV box touches, `[x0, y0, x1, y1]` inclusive, clamped
/// to the page.
fn texel_box(t: &MeshTri, size: [u32; 2]) -> [u32; 4] {
    let uv = t.v.map(|v| v.uv);
    let span = |k: usize| {
        let lo = uv.iter().map(|q| q[k]).fold(f32::INFINITY, f32::min) * size[k] as f32;
        let hi = uv.iter().map(|q| q[k]).fold(f32::NEG_INFINITY, f32::max) * size[k] as f32;
        let clamp = |v: f32| (v.floor().max(0.0) as u32).min(size[k] - 1);
        (clamp(lo), clamp(hi))
    };
    let ((x0, x1), (y0, y1)) = (span(0), span(1));
    [x0, y0, x1, y1]
}

/// Whether triangle `t`'s UVs overlap texel `(x, y)`'s square by some
/// area (a separating-axis test in texel units).
fn overlaps(t: &MeshTri, size: [u32; 2], x: u32, y: u32) -> bool {
    let p = t
        .v
        .map(|v| [v.uv[0] * size[0] as f32 - x as f32, v.uv[1] * size[1] as f32 - y as f32]);
    let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let span = |pts: &[[f32; 2]], a: [f32; 2]| {
        pts.iter()
            .map(|q| q[0] * a[0] + q[1] * a[1])
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let mut axes = vec![[1.0, 0.0], [0.0, 1.0]];
    for i in 0..3 {
        let (a, b) = (p[i], p[(i + 1) % 3]);
        axes.push([a[1] - b[1], b[0] - a[0]]);
    }
    axes.into_iter().all(|a| {
        let len = (a[0] * a[0] + a[1] * a[1]).sqrt();
        if !(len > 0.0) {
            return true;
        }
        let eps = 1e-6 * len;
        let (t0, t1) = span(&p, a);
        let (s0, s1) = span(&square, a);
        t0 < s1 - eps && s0 < t1 - eps
    })
}

/// The barycentrics of `t`'s point nearest UV `q`, and its distance from
/// `q` in texels of a page of `size`. `None` for a triangle of no UV
/// area.
fn nearest(t: &MeshTri, q: [f32; 2], size: [u32; 2]) -> Option<([f32; 3], f32)> {
    let w = bary(t, q)?;
    if w.iter().all(|&v| v >= 0.0) {
        return Some((w, 0.0));
    }
    let s = [size[0] as f32, size[1] as f32];
    let p = t.v.map(|v| [v.uv[0] * s[0], v.uv[1] * s[1]]);
    let q = [q[0] * s[0], q[1] * s[1]];
    let mut best: Option<([f32; 3], f32)> = None;
    for i in 0..3 {
        let j = (i + 1) % 3;
        let d = [p[j][0] - p[i][0], p[j][1] - p[i][1]];
        let dd = d[0] * d[0] + d[1] * d[1];
        let f = if dd > 0.0 {
            (((q[0] - p[i][0]) * d[0] + (q[1] - p[i][1]) * d[1]) / dd).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let at = [p[i][0] + f * d[0], p[i][1] + f * d[1]];
        let dist = ((at[0] - q[0]).powi(2) + (at[1] - q[1]).powi(2)).sqrt();
        if best.is_none_or(|(_, b)| dist < b) {
            let mut w = [0.0; 3];
            w[i] = 1.0 - f;
            w[j] = f;
            best = Some((w, dist));
        }
    }
    best
}

/// Gives each uncovered texel of `page` that a triangle overlaps a
/// receiver at that triangle's point nearest the texel's centre (of
/// several, the nearest triangle), so a chart's edge texels are sampled
/// rather than filled. Returns how many texels it gave one.
pub fn edge_receivers(mesh: &Mesh, page: &mut Page) -> usize {
    let index = UvIndex::new(mesh, page.index, page.size);
    edge_receivers_in(mesh, page, &index)
}

fn edge_receivers_in(mesh: &Mesh, page: &mut Page, index: &UvIndex) -> usize {
    let [w, h] = page.size;
    let found: Vec<Option<Texel>> = crate::transport::par_map((w * h) as usize, |i| {
        if page.texels[i].covered() {
            return None;
        }
        let (x, y) = ((i % w as usize) as u32, (i / w as usize) as u32);
        let q = [(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32];
        let mut best: Option<(usize, [f32; 3], f32)> = None;
        for &j in index.at(x, y) {
            let t = &mesh.tris[j as usize];
            if !overlaps(t, page.size, x, y) {
                continue;
            }
            let Some((b, d)) = nearest(t, q, page.size) else {
                continue;
            };
            if best.is_none_or(|(_, _, bd)| d < bd) {
                best = Some((j as usize, b, d));
            }
        }
        best.and_then(|(j, b, _)| texel_on(mesh, j, b))
    });
    let mut count = 0;
    for (i, t) in found.into_iter().enumerate() {
        if let Some(t) = t {
            page.texels[i] = t;
            count += 1;
        }
    }
    count
}

/// Footprint point `k` of covered texel `(x, y)` before its segment is
/// traced: the cell centre on the texel's triangle, on the triangle of the
/// same chart that covers its UV, or at the nearest point of the texel's
/// own triangle; with the triangle and barycentrics it is at.
fn footprint_point(
    mesh: &Mesh,
    page: &Page,
    index: &UvIndex,
    x: u32,
    y: u32,
    k: usize,
) -> (V3, Option<(usize, [f32; 3])>) {
    let texel = page.at(x, y);
    let own = texel.tri as usize;
    let t = &mesh.tris[own];
    let q = [
        (x as f32 + ((k % 4) as f32 + 0.5) / 4.0) / page.size[0] as f32,
        (y as f32 + ((k / 4) as f32 + 0.5) / 4.0) / page.size[1] as f32,
    ];
    let on = |j: usize, w: [f32; 3]| {
        let t = &mesh.tris[j];
        (blend(w, t.v[0].position, t.v[1].position, t.v[2].position), Some((j, w)))
    };
    if let Some(w) = bary(t, q).filter(|w| w.iter().all(|&v| v >= 0.0)) {
        return on(own, w);
    }
    for &j in index.near(q) {
        let o = &mesh.tris[j as usize];
        if j as usize == own || o.chart != t.chart {
            continue;
        }
        if let Some(w) = bary(o, q).filter(|w| w.iter().all(|&v| v >= 0.0)) {
            return on(j as usize, w);
        }
    }
    match nearest(t, q, page.size) {
        Some((w, _)) => on(own, w),
        None => (texel.position, None),
    }
}

/// Tangential rays a texel's centre casts to find a solid it sits in
/// ([`push_out`]).
pub const PUSH_RAYS: usize = 8;
/// The longest a push ray runs, in world units, whatever a texel's size:
/// a triangle with almost no UV area has texels metres across.
pub const PUSH_REACH: f32 = 0.5;
/// How far past the back face it met a pushed centre lands.
pub const PUSH_BIAS: f32 = 2.0 * SEGMENT_LIFT;

/// Moves each covered texel whose centre sits inside a solid out of it
/// (Bakery's sample push, "Baking artifact-free lightmaps",
/// ndotl.wordpress.com, 2018): [`PUSH_RAYS`] rays from the centre, lifted
/// by [`SEGMENT_LIFT`], along the triangle's plane, each half the texel's
/// world diagonal long (at most [`PUSH_REACH`]). Where one meets a back
/// face, the centre was inside whatever that face bounds: it moves along
/// the nearest such ray to [`PUSH_BIAS`] past the face, staying in its
/// plane. A front face first is a wall the texel stands beside, and
/// leaves it. `covered` lists the covered texels of `pages` as (page,
/// texel). Returns how many texels moved.
fn push_out(
    mesh: &Mesh,
    pages: &mut [&mut Page],
    covered: &[(usize, usize)],
    trace: &dyn Fn(&[Ray]) -> Vec<Record>,
) -> usize {
    let mut moved = 0;
    for block in covered.chunks((SEGMENT_BLOCK / PUSH_RAYS).max(1)) {
        // Each texel's rays made on every core, listed in texel order.
        let built: Vec<Vec<(V3, Ray)>> = crate::transport::par_map(block.len(), |b| {
            let (p, i) = block[b];
            let page = &*pages[p];
            let t = &page.texels[i];
            let Some(size) = texel_world_size(&mesh.tris[t.tri as usize], page.size) else {
                return Vec::new();
            };
            let reach = (size * std::f32::consts::FRAC_1_SQRT_2).min(PUSH_REACH);
            if !(reach > SEGMENT_LIFT) {
                return Vec::new();
            }
            let (e1, e2) = crate::sun::frame(t.flat);
            let from = add(t.position, scale(t.flat, SEGMENT_LIFT));
            (0..PUSH_RAYS)
                .map(|r| {
                    let a = std::f32::consts::TAU * r as f32 / PUSH_RAYS as f32;
                    let d = add(scale(e1, a.cos()), scale(e2, a.sin()));
                    (d, Ray::new(from, d, reach))
                })
                .collect()
        });
        let mut rays = Vec::with_capacity(block.len() * PUSH_RAYS);
        let mut whom = Vec::with_capacity(block.len() * PUSH_RAYS);
        for (b, made) in built.into_iter().enumerate() {
            for (d, ray) in made {
                rays.push(ray);
                whom.push((b, d));
            }
        }
        let mut nearest_back: Vec<Option<(f32, V3)>> = vec![None; block.len()];
        for (rec, &(b, d)) in trace(&rays).iter().zip(&whom) {
            if let Some(hit) = rec.hit().filter(|h| !h.front) {
                let e = &mut nearest_back[b];
                if e.is_none_or(|(t, _)| hit.t < t) {
                    *e = Some((hit.t, d));
                }
            }
        }
        for (&(p, i), back) in block.iter().zip(nearest_back) {
            if let Some((t, d)) = back {
                let texel = &mut pages[p].texels[i];
                texel.position = add(texel.position, scale(d, t + PUSH_BIAS));
                moved += 1;
            }
        }
    }
    moved
}

/// Makes `page`'s receivers leak-free (lighting-tiers.md, "No leaks, no
/// seams"), in order:
///
/// 1. [`edge_receivers`];
/// 2. [`push_out`]: a centre inside a solid moves out of it;
/// 3. every covered texel's 16 footprint positions ([`footprint_point`]),
///    each pulled back to where the segment from the texel's centre to it,
///    lifted by [`SEGMENT_LIFT`], first meets geometry;
/// 4. each point the segment left where it was, on a triangle whose smooth
///    surface lies above it by over [`SEGMENT_LIFT`], moves up to that
///    surface ([`smooth_point`]) when nothing lies between the two.
///
/// `trace` traces rays as [`crate::gpu::Tracer::trace`] does. Returns how
/// many edge texels it gave a receiver.
pub fn resolve(mesh: &Mesh, page: &mut Page, trace: &dyn Fn(&[Ray]) -> Vec<Record>) -> usize {
    let edges = edge_receivers(mesh, page);
    resolve_traced(mesh, &mut [page], trace);
    edges
}

/// Steps 2 to 4 of [`resolve`] over several pages whose edge receivers
/// are in ([`edge_receivers`]), their rays traced together: a group's
/// pages take three round trips to the tracer a block of
/// [`SEGMENT_BLOCK`] texels, not three a page. Each page ends as
/// [`resolve`] leaves it alone.
pub fn resolve_traced(mesh: &Mesh, pages: &mut [&mut Page], trace: &dyn Fn(&[Ray]) -> Vec<Record>) {
    let covered: Vec<(usize, usize)> = pages
        .iter()
        .enumerate()
        .flat_map(|(p, page)| {
            (0..page.texels.len())
                .filter(|&i| page.texels[i].covered())
                .map(move |i| (p, i))
        })
        .collect();
    push_out(mesh, pages, &covered, trace);
    let made = {
        let pages: &[&mut Page] = pages;
        let indices: Vec<UvIndex> =
            crate::transport::par_each(pages.len(), |p| UvIndex::new(mesh, pages[p].index, pages[p].size));
        let found: Vec<[(V3, Option<(usize, [f32; 3])>); FOOTPRINT]> =
            crate::transport::par_map(covered.len(), |c| {
                let (p, i) = covered[c];
                let page = &*pages[p];
                let w = page.size[0] as usize;
                let (x, y) = ((i % w) as u32, (i / w) as u32);
                std::array::from_fn(|k| footprint_point(mesh, page, &indices[p], x, y, k))
            });
        let mut points: Vec<[V3; FOOTPRINT]> = found.iter().map(|f| f.map(|(p, _)| p)).collect();
        // Points whose segment met nothing: they lie on their triangle.
        let mut whole: Vec<u16> = vec![0; covered.len()];
        for first in (0..covered.len()).step_by(SEGMENT_BLOCK) {
            // Each texel's rays made on every core, then listed in texel
            // order: the order a serial loop makes them in.
            let end = (first + SEGMENT_BLOCK).min(covered.len());
            let built: Vec<(u16, Vec<(usize, usize, f32, Ray)>)> =
                crate::transport::par_map(end - first, |n| {
                    let c = first + n;
                    let (p, i) = covered[c];
                    let t = &pages[p].texels[i];
                    let from = add(t.position, scale(t.flat, SEGMENT_LIFT));
                    let (mut whole, mut made) = (0u16, Vec::new());
                    for (k, q) in points[c].iter().enumerate() {
                        let d = sub(add(*q, scale(t.flat, SEGMENT_LIFT)), from);
                        let len = length(d);
                        if !(len > SEGMENT_LIFT) {
                            whole |= 1 << k;
                            continue;
                        }
                        made.push((c, k, len, Ray::new(from, scale(d, 1.0 / len), len)));
                    }
                    (whole, made)
                });
            let mut rays = Vec::new();
            let mut whom = Vec::new();
            for (n, (w, made)) in built.into_iter().enumerate() {
                whole[first + n] |= w;
                for (c, k, len, ray) in made {
                    rays.push(ray);
                    whom.push((c, k, len));
                }
            }
            for (rec, &(c, k, len)) in trace(&rays).iter().zip(&whom) {
                match rec.hit() {
                    Some(hit) => {
                        let (p, i) = covered[c];
                        let centre = pages[p].texels[i].position;
                        let s = ((hit.t - SEGMENT_LIFT).max(0.0) / len).min(1.0);
                        points[c][k] = add(centre, scale(sub(points[c][k], centre), s));
                    }
                    None => whole[c] |= 1 << k,
                }
            }
        }
        let mut lifted: Vec<u16> = vec![0; covered.len()];
        for first in (0..covered.len()).step_by(SEGMENT_BLOCK) {
            let end = (first + SEGMENT_BLOCK).min(covered.len());
            let built: Vec<Vec<(usize, usize, V3, Ray)>> = crate::transport::par_map(end - first, |n| {
                let c = first + n;
                let mut made = Vec::new();
                for k in 0..FOOTPRINT {
                    let (p, Some((j, b))) = found[c][k] else {
                        continue;
                    };
                    if whole[c] & (1 << k) == 0 {
                        continue;
                    }
                    let t = &mesh.tris[j];
                    let (Some(q), Some(flat)) = (smooth_point(t, b), t.flat_normal()) else {
                        continue;
                    };
                    if !(dot(sub(q, p), flat) > SEGMENT_LIFT) {
                        continue;
                    }
                    let from = add(p, scale(flat, SEGMENT_LIFT));
                    let d = sub(q, from);
                    let len = length(d);
                    if !(len > 0.0) {
                        continue;
                    }
                    made.push((c, k, q, Ray::new(from, scale(d, 1.0 / len), len)));
                }
                made
            });
            let mut rays = Vec::new();
            let mut whom = Vec::new();
            for (c, k, q, ray) in built.into_iter().flatten() {
                rays.push(ray);
                whom.push((c, k, q));
            }
            for (rec, &(c, k, q)) in trace(&rays).iter().zip(&whom) {
                if rec.hit().is_none() {
                    points[c][k] = q;
                    lifted[c] |= 1 << k;
                }
            }
        }
        // Each page's rows, in its covered texels' order.
        let mut made: Vec<Footprints> = pages
            .iter()
            .map(|page| Footprints {
                index: vec![NONE; page.texels.len()],
                points: Vec::new(),
                lifted: Vec::new(),
            })
            .collect();
        for (c, &(p, i)) in covered.iter().enumerate() {
            let f = &mut made[p];
            f.index[i] = f.points.len() as u32;
            f.points.push(points[c]);
            f.lifted.push(lifted[c]);
        }
        made
    };
    for (page, f) in pages.iter_mut().zip(made) {
        page.footprints = Some(f);
    }
}

/// One stitch point of a seam: a point of a world edge that two triangles
/// of a page draw at different UVs, at each side's UV in texels of the
/// page (`x` right, `y` down, a texel's centre at `+0.5`), where a
/// bilinear read takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stitch {
    pub a: [f32; 2],
    pub b: [f32; 2],
}

/// World positions closer than this are one vertex to [`seams`].
pub const SEAM_WELD: f32 = 1e-4;
/// Vertex normals whose cosine is under this make an edge a hard crease,
/// which [`seams`] leaves unstitched.
pub const SEAM_NORMAL: f32 = 0.95;

/// One world edge two triangles share, with the same vertex normals at its
/// ends: the two triangles and, for each, the edge's two vertices, `ends[1]`
/// ordered to the same world ends as `ends[0]`. The two may draw it at
/// different UVs (a seam), or at the same.
#[derive(Clone, Copy, Debug)]
pub struct SeamLink {
    pub tris: [u32; 2],
    pub ends: [[Vertex; 2]; 2],
}

/// The [`SeamLink`]s of the triangles `keep` takes, in a fixed order:
/// edges of two triangles with the same end points ([`SEAM_WELD`]) and,
/// at each end, the same vertex normal ([`SEAM_NORMAL`]).
pub fn seam_links(mesh: &Mesh, keep: &dyn Fn(&MeshTri) -> bool) -> Vec<SeamLink> {
    use std::collections::HashMap;
    let weld = |p: V3| p.map(|c| (c / SEAM_WELD).round() as i64);
    let mut edges: HashMap<([i64; 3], [i64; 3]), Vec<(usize, usize)>> = HashMap::new();
    for (i, t) in mesh.tris.iter().enumerate() {
        if !keep(t) || t.flat_normal().is_none() || bary(t, [0.0; 2]).is_none() {
            continue;
        }
        for e in 0..3 {
            let (a, b) = (weld(t.v[e].position), weld(t.v[(e + 1) % 3].position));
            if a == b {
                continue;
            }
            edges.entry(if a < b { (a, b) } else { (b, a) }).or_default().push((i, e));
        }
    }
    let mut keys: Vec<_> = edges.keys().copied().collect();
    keys.sort_unstable();
    let mut out = Vec::new();
    for key in keys {
        let sides = &edges[&key];
        for (n, &(i, e)) in sides.iter().enumerate() {
            for &(j, f) in &sides[n + 1..] {
                if i == j {
                    continue;
                }
                let (ta, tb) = (&mesh.tris[i], &mesh.tris[j]);
                let (fa, fb) = (ta.flat_normal().unwrap_or_default(), tb.flat_normal().unwrap_or_default());
                let a = [ta.v[e], ta.v[(e + 1) % 3]];
                let mut b = [tb.v[f], tb.v[(f + 1) % 3]];
                if weld(b[0].position) != weld(a[0].position) {
                    b.swap(0, 1);
                }
                let same_normal =
                    (0..2).all(|k| dot(vertex_normal(&a[k], fa), vertex_normal(&b[k], fb)) >= SEAM_NORMAL);
                if same_normal {
                    out.push(SeamLink {
                        tris: [i as u32, j as u32],
                        ends: [a, b],
                    });
                }
            }
        }
    }
    out
}

/// `l`'s ends at the UVs of a side's page of `size`, in texels.
fn link_texels(l: &SeamLink, side: usize, size: [u32; 2]) -> [[f32; 2]; 2] {
    l.ends[side].map(|v| [v.uv[0] * size[0] as f32, v.uv[1] * size[1] as f32])
}

/// Whether the two sides of `l` draw the edge at different UVs, the sides
/// on pages of `sizes`: some end parts by a hundredth of a texel.
pub fn link_is_seam(l: &SeamLink, sizes: [[u32; 2]; 2]) -> bool {
    let (a, b) = (link_texels(l, 0, sizes[0]), link_texels(l, 1, sizes[1]));
    let gap = |p: [f32; 2], q: [f32; 2]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
    !(gap(a[0], b[0]) < 0.01 && gap(a[1], b[1]) < 0.01)
}

/// The stitch points of `l`, two a texel along its longer side in UV
/// between its ends (a corner is left to the edges' points either side of
/// it), the sides on pages of `sizes`; none where it is no seam.
fn link_stitches(l: &SeamLink, sizes: [[u32; 2]; 2], out: &mut Vec<Stitch>) {
    if !link_is_seam(l, sizes) {
        return;
    }
    let (a, b) = (link_texels(l, 0, sizes[0]), link_texels(l, 1, sizes[1]));
    let gap = |p: [f32; 2], q: [f32; 2]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
    let long = gap(a[0], a[1]).max(gap(b[0], b[1]));
    let count = ((2.0 * long).ceil() as usize).clamp(1, 1 << 14);
    let lerp = |p: [f32; 2], q: [f32; 2], s: f32| [p[0] + s * (q[0] - p[0]), p[1] + s * (q[1] - p[1])];
    for k in 0..count {
        let s = (k as f32 + 0.5) / count as f32;
        out.push(Stitch {
            a: lerp(a[0], a[1], s),
            b: lerp(b[0], b[1], s),
        });
    }
}

/// The stitch points of every seam on page `page` of `size` (Iwanicki,
/// "Lighting technology of The Last of Us", SIGGRAPH 2013): its
/// [`seam_links`] whose UVs differ, each with points at two a texel along
/// its longer side in UV, between its ends.
pub fn seams(mesh: &Mesh, page: u32, size: [u32; 2]) -> Vec<Stitch> {
    let mut out = Vec::new();
    for l in seam_links(mesh, &|t| t.page == page) {
        link_stitches(&l, [size, size], &mut out);
    }
    out
}

/// A stitch point of a seam between two pages: `stitch.a` is on `pages[0]`,
/// `stitch.b` on `pages[1]`, each in texels of its page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageStitch {
    pub pages: [u32; 2],
    pub stitch: Stitch,
}

/// The stitch points of every seam whose two sides are on different pages
/// (a chart's edge against a chart on another page), in the way
/// [`seams`] makes a page's. `size_of` gives a page's size in texels; an
/// edge with a side on a page it has none for is left out.
pub fn cross_seams(mesh: &Mesh, size_of: &dyn Fn(u32) -> Option<[u32; 2]>) -> Vec<PageStitch> {
    let mut out = Vec::new();
    for l in seam_links(mesh, &|_| true) {
        let pages = l.tris.map(|k| mesh.tris[k as usize].page);
        if pages[0] == pages[1] {
            continue;
        }
        let (Some(a), Some(b)) = (size_of(pages[0]), size_of(pages[1])) else {
            continue;
        };
        let mut points = Vec::new();
        link_stitches(&l, [a, b], &mut points);
        out.extend(points.into_iter().map(|stitch| PageStitch { pages, stitch }));
    }
    out
}

/// The barycentrics of `p` projected onto the plane of `t`, by position
/// (not UV); `None` for a degenerate triangle. Outside the triangle some
/// are negative.
pub fn world_bary(t: &MeshTri, p: V3) -> Option<[f32; 3]> {
    let [a, b, c] = t.v.map(|v| v.position);
    let (v0, v1, v2) = (sub(b, a), sub(c, a), sub(p, a));
    let (d00, d01, d11) = (dot(v0, v0), dot(v0, v1), dot(v1, v1));
    let (d20, d21) = (dot(v2, v0), dot(v2, v1));
    let den = d00 * d11 - d01 * d01;
    if !(den.abs() > 1e-20) {
        return None;
    }
    let w1 = (d11 * d20 - d01 * d21) / den;
    let w2 = (d00 * d21 - d01 * d20) / den;
    Some([1.0 - w1 - w2, w1, w2])
}

/// The UV at barycentrics `w` of `t`, past the triangle where some are
/// negative.
pub fn uv_at(t: &MeshTri, w: [f32; 3]) -> [f32; 2] {
    blend(w, t.v[0].uv, t.v[1].uv, t.v[2].uv)
}

/// The vertex the shader reads: 64 bytes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    position: [f32; 3],
    tri: u32,
    normal: [f32; 3],
    chart: u32,
    tangent: [f32; 4],
    uv: [f32; 2],
    pad: [u32; 2],
}

const ATTRIBUTES: [wgpu::VertexAttribute; 6] = [
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 0,
        shader_location: 0,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Uint32,
        offset: 12,
        shader_location: 1,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 16,
        shader_location: 2,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Uint32,
        offset: 28,
        shader_location: 3,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x4,
        offset: 32,
        shader_location: 4,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x2,
        offset: 48,
        shader_location: 5,
    },
];

const POSITION_IDS: [wgpu::TextureFormat; 2] = [
    wgpu::TextureFormat::Rgba32Float,
    wgpu::TextureFormat::Rg32Uint,
];
const FRAME: [wgpu::TextureFormat; 2] = [
    wgpu::TextureFormat::Rgba32Float,
    wgpu::TextureFormat::Rgba32Float,
];

/// The two raster pipelines on one device.
pub struct Rasteriser {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pass_a: wgpu::RenderPipeline,
    pass_b: wgpu::RenderPipeline,
}

impl Rasteriser {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("light bake receivers"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |entry: &str, formats: [wgpu::TextureFormat; 2]| {
            let targets = formats.map(|f| Some(wgpu::ColorTargetState::from(f)));
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("light bake receivers"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<GpuVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &ATTRIBUTES,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            pass_a: pipeline("fs_a", POSITION_IDS),
            pass_b: pipeline("fs_b", FRAME),
            device: device.clone(),
            queue: queue.clone(),
        }
    }

    /// Every page of the mesh at `size`, pages `0..mesh.pages()`.
    pub fn rasterise(&self, mesh: &Mesh, size: [u32; 2]) -> Vec<Page> {
        (0..mesh.pages())
            .map(|p| self.page(mesh, p, size))
            .collect()
    }

    /// One page of the mesh at `size`.
    pub fn page(&self, mesh: &Mesh, page: u32, size: [u32; 2]) -> Page {
        let mut verts = Vec::new();
        for (i, t) in mesh.tris.iter().enumerate() {
            if t.page != page || bary(t, [0.0; 2]).is_none() {
                continue;
            }
            let Some(n) = t.flat_normal() else {
                continue;
            };
            for v in t.v {
                verts.push(GpuVertex {
                    position: v.position,
                    tri: i as u32,
                    normal: vertex_normal(&v, n),
                    chart: t.chart,
                    tangent: v.tangent,
                    uv: v.uv,
                    pad: [0; 2],
                });
            }
        }
        let mut texels = vec![Texel::EMPTY; (size[0] * size[1]) as usize];
        if !verts.is_empty() {
            let buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("light bake receivers vertices"),
                    contents: bytemuck::cast_slice(&verts),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            let count = verts.len() as u32;
            let [pos, ids] = self.draw(&self.pass_a, &buffer, count, size, POSITION_IDS);
            let [normal, tangent] = self.draw(&self.pass_b, &buffer, count, size, FRAME);
            let pos = bytemuck::pod_collect_to_vec::<u8, [f32; 4]>(&pos);
            let ids = bytemuck::pod_collect_to_vec::<u8, [u32; 2]>(&ids);
            let normal = bytemuck::pod_collect_to_vec::<u8, [f32; 4]>(&normal);
            let tangent = bytemuck::pod_collect_to_vec::<u8, [f32; 4]>(&tangent);
            for (i, t) in texels.iter_mut().enumerate() {
                if ids[i][0] == 0 {
                    continue;
                }
                let tri = ids[i][0] - 1;
                let flat = mesh.tris[tri as usize]
                    .flat_normal()
                    .expect("a drawn triangle has a normal");
                *t = Texel {
                    tri,
                    chart: ids[i][1],
                    position: [pos[i][0], pos[i][1], pos[i][2]],
                    normal: settle_normal([normal[i][0], normal[i][1], normal[i][2]], flat),
                    flat,
                    tangent: unit_tangent(tangent[i]),
                };
            }
        }
        Page {
            index: page,
            size,
            texels,
            footprints: None,
        }
    }

    /// One pass over the page's vertices into two targets, read back as
    /// tightly packed bytes.
    fn draw(
        &self,
        pipeline: &wgpu::RenderPipeline,
        vertices: &wgpu::Buffer,
        count: u32,
        size: [u32; 2],
        formats: [wgpu::TextureFormat; 2],
    ) -> [Vec<u8>; 2] {
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let targets = formats.map(|format| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("light bake receivers target"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        });
        let views = targets
            .each_ref()
            .map(|t| t.create_view(&Default::default()));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let attachment = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("light bake receivers"),
                color_attachments: &[attachment(&views[0]), attachment(&views[1])],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.draw(0..count, 0..1);
        }
        // Both formats are 16 or 8 bytes a texel.
        let reads = formats.map(|f| {
            let row = size[0] * f.block_copy_size(None).expect("a colour format");
            let pitch = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("light bake receivers read back"),
                size: pitch as u64 * size[1] as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            (buffer, row, pitch)
        });
        for (target, (buffer, _, pitch)) in targets.iter().zip(&reads) {
            encoder.copy_texture_to_buffer(
                target.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(*pitch),
                        rows_per_image: Some(size[1]),
                    },
                },
                extent,
            );
        }
        // Paced, the page's draw waits its turn and rests after (`pace`).
        crate::pace::submit(&self.device, crate::pace::Kind::Whole, 1, || self.queue.submit([encoder.finish()]));
        for (buffer, _, _) in &reads {
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.expect("map the receivers"));
        }
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("wait for the receivers");
        reads.map(|(buffer, row, pitch)| {
            let mut out = Vec::with_capacity((row * size[1]) as usize);
            {
                let data = buffer.slice(..).get_mapped_range().expect("mapped");
                for r in data.chunks_exact(pitch as usize) {
                    out.extend_from_slice(&r[..row as usize]);
                }
            }
            buffer.unmap();
            out
        })
    }
}

/// Invented meshes the receivers' tests and the bake's share.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::{Mesh, MeshTri, Vertex};
    use crate::V3;

    /// A rock's facets: a ridge along y whose vertex normals turn from
    /// each face's own at the foot to straight up at the top, one chart.
    pub fn ridge() -> Mesh {
        let (s, c) = (30f32.to_radians().sin(), 30f32.to_radians().cos());
        let (left_n, right_n, up) = ([-s, 0.0, c], [s, 0.0, c], [0.0, 0.0, 1.0]);
        let h = 4.0 * s / c;
        let v = |position: V3, normal: V3, uv: [f32; 2]| Vertex {
            position,
            normal,
            tangent: [0.0, 1.0, 0.0, 1.0],
            uv,
        };
        let (r0, r1) = ([0.0, 0.0, h], [0.0, 8.0, h]);
        let (l0, l1) = ([-4.0, 0.0, 0.0], [-4.0, 8.0, 0.0]);
        let (q0, q1) = ([4.0, 0.0, 0.0], [4.0, 8.0, 0.0]);
        let uv = |p: V3| [(p[0] + 4.0) / 8.0 * 0.98 + 0.0101, p[1] / 8.0 * 0.98 + 0.0101];
        let tri = |a: (V3, V3), b: (V3, V3), c: (V3, V3)| MeshTri {
            v: [v(a.0, a.1, uv(a.0)), v(b.0, b.1, uv(b.0)), v(c.0, c.1, uv(c.0))],
            page: 0,
            chart: 0,
        };
        Mesh {
            tris: vec![
                tri((l0, left_n), (r0, up), (r1, up)),
                tri((l0, left_n), (r1, up), (l1, left_n)),
                tri((r0, up), (q0, right_n), (q1, right_n)),
                tri((r0, up), (q1, right_n), (r1, up)),
            ],
        }
    }

    /// A floor 0..8 by 0..4 at `z = 0` cut at `x = 4` into two charts:
    /// the left half (chart 0) drawn at u 0.1..0.4, the right (chart 1)
    /// at u 0.6..0.9, both at v 0.1..0.9. The cut is a seam.
    pub fn two_charts() -> Mesh {
        let v = |x: f32, y: f32, uv: [f32; 2]| Vertex {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv,
        };
        let half = |x0: f32, u0: f32, chart: u32| {
            let uv = |x: f32, y: f32| [u0 + (x - x0) / 4.0 * 0.3, 0.1 + y / 4.0 * 0.8];
            let (a, b) = (v(x0, 0.0, uv(x0, 0.0)), v(x0 + 4.0, 0.0, uv(x0 + 4.0, 0.0)));
            let (c, d) = (v(x0 + 4.0, 4.0, uv(x0 + 4.0, 4.0)), v(x0, 4.0, uv(x0, 4.0)));
            [
                MeshTri {
                    v: [a, b, c],
                    page: 0,
                    chart,
                },
                MeshTri {
                    v: [a, c, d],
                    page: 0,
                    chart,
                },
            ]
        };
        let mut tris = half(0.0, 0.1, 0).to_vec();
        tris.extend(half(4.0, 0.6, 1));
        Mesh { tris }
    }

    /// A faceted shallow curve: a cylinder of `radius` about the y axis
    /// (its top at the origin), cut into `facets` flat strips from normal
    /// angle `from` to `to` degrees (the normal `(sin a, 0, cos a)`, so a
    /// positive angle leans to +x), each strip two triangles from y = 0 to
    /// 8. Its vertex normals are the cylinder's, shared along each edge;
    /// one chart, u along the arc and v along y.
    pub fn arc(radius: f32, from: f32, to: f32, facets: usize) -> Mesh {
        let at = |i: usize| from + (to - from) * i as f32 / facets as f32;
        let normal = |a: f32| [a.to_radians().sin(), 0.0, a.to_radians().cos()];
        let point = |a: f32, y: f32| {
            let n = normal(a);
            [radius * n[0], y, radius * (n[2] - 1.0)]
        };
        let uv = |i: usize, y: f32| [i as f32 / facets as f32 * 0.98 + 0.0101, y / 8.0 * 0.98 + 0.0101];
        let v = |i: usize, y: f32| Vertex {
            position: point(at(i), y),
            normal: normal(at(i)),
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: uv(i, y),
        };
        let mut tris = Vec::new();
        for i in 0..facets {
            let (a0, a1, b0, b1) = (v(i, 0.0), v(i + 1, 0.0), v(i, 8.0), v(i + 1, 8.0));
            tris.push(MeshTri {
                v: [a0, a1, b1],
                page: 0,
                chart: 0,
            });
            tris.push(MeshTri {
                v: [a0, b1, b0],
                page: 0,
                chart: 0,
            });
        }
        Mesh { tris }
    }
}


#[cfg(test)]
mod tests {
    use super::fixtures::{ridge, two_charts};
    use super::*;
    use crate::length;

    /// Barycentrics of `p` in triangle `t`'s world positions, in the
    /// plane `z = 0` the tests' triangles lie in.
    fn world_bary(t: &MeshTri, p: V3) -> [f32; 3] {
        let [a, b, c] = t.v.map(|v| v.position);
        let det = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        let w1 = ((p[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (p[1] - a[1])) / det;
        let w2 = ((b[0] - a[0]) * (p[1] - a[1]) - (p[0] - a[0]) * (b[1] - a[1])) / det;
        [1.0 - w1 - w2, w1, w2]
    }

    /// The defect class read as Uprising's black wedges: a triangle 20 units
    /// across in the world but under a texel across in UV (its lightmap
    /// coordinates nearly collinear) mapped a texel's cell onto tens of
    /// units of its plane, so the footprint left the triangle by many
    /// times its size, into the rock around it. The footprint is drawn in
    /// to stay within [`FOOTPRINT_REACH`] of the triangle, and stays affine
    /// in the cell (the GPU's paths step from the first point).
    #[test]
    fn a_sliver_in_uv_keeps_its_footprint_near_its_triangle() {
        let v = |position: V3, uv: [f32; 2]| Vertex {
            position,
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv,
        };
        // Row 8's centres are at v = 0.53125; the sliver spans v = 0.525
        // to 0.5375 (a fifth of a texel), over 20 units in the world.
        let tri = MeshTri {
            v: [
                v([0.0, 0.0, 0.0], [0.1, 0.525]),
                v([10.0, 0.0, 0.0], [0.9, 0.525]),
                v([5.0, 20.0, 0.0], [0.5, 0.5375]),
            ],
            page: 0,
            chart: 0,
        };
        let mesh = Mesh { tris: vec![tri] };
        let page = reference(&mesh, 0, [16, 16]);
        let (x, y) = (8, 8);
        assert!(page.at(x, y).covered());
        // The full footprint's first corner is 1.4 triangles below the
        // sliver's long edge: 27 units off the surface the texel shows.
        let full = bary(&mesh.tris[0], [(8.0 + 0.125) / 16.0, (8.0 + 0.125) / 16.0]).unwrap();
        assert!(full.iter().any(|&w| w < -1.0), "the unbounded corner {full:?}");
        let s = footprint_scale(&mesh.tris[0], page.size, x, y);
        assert!(s > 0.0 && s < 1.0, "scale {s}");
        assert!(held_footprints(&mesh, &page) > 0);
        let f = footprint(&mesh, &page, x, y);
        for (k, p) in f.iter().enumerate() {
            let w = world_bary(&mesh.tris[0], *p);
            assert!(
                w.iter().all(|&w| w >= -FOOTPRINT_REACH - 1e-3),
                "point {k} at {p:?}: barycentrics {w:?}"
            );
        }
        // Affine in the cell: corner plus steps along x and y.
        let (du, dv) = (sub(f[1], f[0]), sub(f[4], f[0]));
        for (k, p) in f.iter().enumerate() {
            let want = add(f[0], add(scale(du, (k % 4) as f32), scale(dv, (k / 4) as f32)));
            assert!(length(sub(*p, want)) < 1e-3, "point {k}: {p:?} against {want:?}");
        }
    }

    /// Triangles many texels across keep every footprint whole, a chart's
    /// edge texels included: the bound changes nothing there.
    #[test]
    fn a_wide_triangle_keeps_its_full_footprint() {
        let mesh = Mesh {
            tris: quad_pair(0, 5, 0.0),
        };
        let page = reference(&mesh, 0, [16, 16]);
        assert!(page.covered() > 50);
        assert_eq!(held_footprints(&mesh, &page), 0);
        // Texels on the diagonal still reach past their triangle into the
        // other, as a full footprint does.
        let reaching = (0..16u32)
            .flat_map(|y| (0..16u32).map(move |x| (x, y)))
            .filter(|&(x, y)| page.at(x, y).covered())
            .filter(|&(x, y)| {
                let t = &mesh.tris[page.at(x, y).tri as usize];
                footprint(&mesh, &page, x, y)
                    .iter()
                    .any(|p| world_bary(t, *p).iter().any(|&w| w < 0.0))
            })
            .count();
        assert!(reaching > 0);
    }

    /// A floor quad pair (two triangles) at `z = height`, its UVs a
    /// rectangle off the texel grid so no texel centre sits on an edge or
    /// the diagonal.
    fn quad_pair(page: u32, chart: u32, height: f32) -> Vec<MeshTri> {
        let uv = [
            [0.1234, 0.1567],
            [0.8123, 0.1567],
            [0.8123, 0.7891],
            [0.1234, 0.7891],
        ];
        let p = uv.map(|q| [q[0] * 10.0, q[1] * 10.0, height]);
        let v = |i: usize| Vertex {
            position: p[i],
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: uv[i],
        };
        vec![
            MeshTri {
                v: [v(0), v(1), v(2)],
                page,
                chart,
            },
            MeshTri {
                v: [v(0), v(2), v(3)],
                page,
                chart,
            },
        ]
    }

    #[test]
    fn the_reference_covers_the_quad_and_finds_its_texels() {
        let mesh = Mesh {
            tris: quad_pair(0, 5, 1.0),
        };
        let page = reference(&mesh, 0, [16, 16]);
        let t = page.at(8, 8);
        assert!(t.covered() && t.chart == 5);
        assert!((t.position[2] - 1.0).abs() < 1e-6);
        assert!((t.position[0] - 8.5 / 16.0 * 10.0).abs() < 1e-4);
        assert_eq!(t.normal, [0.0, 0.0, 1.0]);
        assert!(!page.at(0, 0).covered() && !page.at(15, 15).covered());
        let f = footprint(&mesh, &page, 8, 8);
        assert!(f.iter().all(|p| (p[2] - 1.0).abs() < 1e-6));
        let mean = f.iter().map(|p| p[0]).sum::<f32>() / 16.0;
        assert!((mean - t.position[0]).abs() < 1e-4);
    }

    /// "No leaks, no seams", row 2: a texel on a chart's edge whose centre
    /// no triangle covers, but whose square the chart overlaps, is a
    /// receiver at the triangle's nearest point, so it is sampled rather
    /// than filled; a texel the chart does not reach stays uncovered.
    #[test]
    fn an_edge_texel_is_sampled_not_filled() {
        let mesh = Mesh {
            tris: quad_pair(0, 5, 1.0),
        };
        let mut page = reference(&mesh, 0, [16, 16]);
        // The chart spans u 0.1234..0.8123 (texels 1.97 to 13.0) and v
        // 0.1567..0.7891 (texels 2.51 to 12.6).
        assert!(!page.at(1, 5).covered() && !page.at(8, 2).covered());
        let before = page.covered();
        let edges = edge_receivers(&mesh, &mut page);
        assert_eq!(page.covered(), before + edges);
        for (x, y) in [(1, 5), (8, 2), (1, 2)] {
            let t = page.at(x, y);
            assert!(t.covered(), "({x}, {y}) is sampled");
            assert_eq!(t.chart, 5);
            assert_eq!(t.normal, [0.0, 0.0, 1.0]);
            assert_eq!(t.flat, [0.0, 0.0, 1.0]);
        }
        // The nearest point of the chart: on its left edge, at the
        // texel's own v.
        let left = page.at(1, 5).position;
        assert!((left[0] - 1.234).abs() < 1e-4, "{left:?}");
        assert!((left[1] - 5.5 / 16.0 * 10.0).abs() < 1e-4, "{left:?}");
        let corner = page.at(1, 2).position;
        assert!((corner[0] - 1.234).abs() < 1e-4 && (corner[1] - 1.567).abs() < 1e-4, "{corner:?}");
        for (x, y) in [(0, 5), (8, 1), (13, 7), (8, 13)] {
            assert!(!page.at(x, y).covered(), "({x}, {y}) is outside the chart");
        }
    }

    /// A ridge cut into two flat triangles (a rock's facets) with vertex
    /// normals shared along it: a texel's normal is the vertex normals
    /// interpolated, so it turns smoothly across the ridge, while the
    /// flat normal jumps by the facets' angle.
    #[test]
    fn a_texel_normal_is_smooth_across_a_facet_edge() {
        // Two faces leaning 30 degrees either side of +z, meeting along
        // the ridge x = 0.
        let (s, c) = (30f32.to_radians().sin(), 30f32.to_radians().cos());
        let left_n = [-s, 0.0, c];
        let right_n = [s, 0.0, c];
        let up = [0.0, 0.0, 1.0];
        let h = 4.0 * s / c;
        let v = |position: V3, normal: V3, uv: [f32; 2]| Vertex {
            position,
            normal,
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv,
        };
        let (r0, r1) = ([0.0, 0.0, h], [0.0, 8.0, h]);
        let (l0, l1) = ([-4.0, 0.0, 0.0], [-4.0, 8.0, 0.0]);
        let (q0, q1) = ([4.0, 0.0, 0.0], [4.0, 8.0, 0.0]);
        let uv = |p: V3| [(p[0] + 4.0) / 8.0 * 0.98 + 0.0101, p[1] / 8.0 * 0.98 + 0.0101];
        let tri = |a: (V3, V3), b: (V3, V3), c: (V3, V3)| MeshTri {
            v: [v(a.0, a.1, uv(a.0)), v(b.0, b.1, uv(b.0)), v(c.0, c.1, uv(c.0))],
            page: 0,
            chart: 0,
        };
        let mesh = Mesh {
            tris: vec![
                tri((l0, left_n), (r0, up), (r1, up)),
                tri((l0, left_n), (r1, up), (l1, left_n)),
                tri((r0, up), (q0, right_n), (q1, right_n)),
                tri((r0, up), (q1, right_n), (r1, up)),
            ],
        };
        let page = reference(&mesh, 0, [32, 32]);
        let y = 16;
        let row: Vec<&Texel> = (0..32).map(|x| page.at(x, y)).filter(|t| t.covered()).collect();
        assert!(row.len() > 28);
        let mut max_turn = 0.0f32;
        for pair in row.windows(2) {
            assert!((length(pair[0].normal) - 1.0).abs() < 1e-4);
            max_turn = max_turn.max(1.0 - dot(pair[0].normal, pair[1].normal));
        }
        // Neighbours turn by a 16th of the facets' 60 degrees at most
        // (one texel of 32 across a 30 degree ramp each side), never by
        // the whole crease.
        assert!(max_turn < 1.0 - (6f32).to_radians().cos(), "turn {max_turn}");
        let crease = row
            .windows(2)
            .map(|p| 1.0 - dot(p[0].flat, p[1].flat))
            .fold(0.0f32, f32::max);
        assert!(crease > 1.0 - (55f32).to_radians().cos(), "flat normals jump {crease}");
        // At the ridge the normal is near +z; at the outer edges, the
        // faces' own.
        let mid = row[row.len() / 2].normal;
        assert!(mid[2] > 0.99, "{mid:?}");
        assert!(dot(row[0].normal, left_n) > 0.99 && dot(row[row.len() - 1].normal, right_n) > 0.99);
        // Flat stays the face's own.
        assert!(dot(row[0].flat, left_n) > 0.9999);
    }

    /// "No leaks, no seams", row 1: a floor chart runs under a wall. A
    /// texel beside the wall keeps every footprint point on its own side
    /// of it: the segment from its centre ends at the wall's face.
    #[test]
    fn a_footprint_stops_at_the_wall_it_runs_under() {
        use crate::rooms::walls;
        let (mut tris, mesh) = walls::floor();
        // The wall: x 3.9 to 5.1, its faces inside texels 15 and 20.
        let (back, front) = (3.9, 5.1);
        tris.extend(walls::open_box([back, -10.0, 0.0], [front, 10.0, 4.0]));
        let scene = walls::scene(&tris);
        let mut page = reference(&mesh, 0, walls::SIZE);
        resolve(&mesh, &mut page, &|r: &[Ray]| walls::cpu_trace(&scene, r));
        let mut checked = 0;
        for y in 0..walls::SIZE[1] {
            for x in 0..walls::SIZE[0] {
                let t = page.at(x, y);
                if !t.covered() {
                    continue;
                }
                let centre = t.position[0];
                for p in footprint(&mesh, &page, x, y) {
                    assert!(p[2].abs() < 1e-5, "on the floor: {p:?}");
                    if centre > front {
                        assert!(p[0] >= front, "texel ({x}, {y}) in front reaches {p:?}");
                        checked += 1;
                    } else if centre < back {
                        assert!(p[0] <= back, "texel ({x}, {y}) behind reaches {p:?}");
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 16 * 30 * 16, "{checked} points checked");
        // The texels that straddle a face keep a full footprint on their
        // own side, the points under the wall drawn to the face.
        let f = footprint(&mesh, &page, 20, 8);
        assert!(f.iter().any(|p| (p[0] - front).abs() < 0.01), "{f:?}");
        // Unresolved, the same texel's footprint runs under the wall.
        let bare = reference(&mesh, 0, walls::SIZE);
        assert!(footprint(&mesh, &bare, 20, 8).iter().any(|p| p[0] < front));
    }

    /// "No leaks, no seams", row 1: a footprint point past its triangle
    /// moves to the triangle of its chart that covers its UV, and only
    /// where none does to its own triangle's nearest point; it never
    /// leaves the chart's surface.
    #[test]
    fn a_footprint_point_past_its_triangle_lands_on_the_chart() {
        let mesh = Mesh {
            tris: quad_pair(0, 5, 0.0),
        };
        let mut page = reference(&mesh, 0, [16, 16]);
        resolve(&mesh, &mut page, &|r: &[Ray]| vec![Record::MISS; r.len()]);
        let (lo, hi) = ([1.234, 1.567], [8.123, 7.891]);
        for y in 0..16 {
            for x in 0..16 {
                if !page.at(x, y).covered() {
                    continue;
                }
                for p in footprint(&mesh, &page, x, y) {
                    assert!(
                        p[0] >= lo[0] - 1e-4 && p[0] <= hi[0] + 1e-4 && p[1] >= lo[1] - 1e-4 && p[1] <= hi[1] + 1e-4,
                        "({x}, {y}): {p:?} leaves the chart"
                    );
                }
            }
        }
        // Inside the chart a texel's points are its cell centres, as on
        // the plane, whichever triangle each lies on.
        let f = footprint(&mesh, &page, 7, 7);
        let bare = reference(&mesh, 0, [16, 16]);
        for (a, b) in f.iter().zip(footprint(&mesh, &bare, 7, 7)) {
            assert!(length(sub(*a, b)) < 1e-4);
        }
    }

    /// Texel validity, Bakery's push: a floor texel whose centre is
    /// inside a wall, an eighth of a unit from its face, moves out past
    /// the face, and its footprint stays on the open side; a texel deep
    /// in the wall (its faces over half a texel diagonal away) stays where
    /// it is, buried, for the finish to fill; a texel beside the wall is
    /// not moved by the wall's front face.
    #[test]
    fn a_centre_inside_a_wall_is_pushed_out_of_it() {
        use crate::rooms::walls;
        let (mut tris, mesh) = walls::floor();
        // Texel 19's centre (x = 4.875) is inside, 0.125 from the face.
        let (back, front) = (3.9, 5.0);
        tris.extend(walls::open_box([back, -10.0, 0.0], [front, 10.0, 4.0]));
        let scene = walls::scene(&tris);
        let bare = reference(&mesh, 0, walls::SIZE);
        let mut page = bare.clone();
        resolve(&mesh, &mut page, &|r: &[Ray]| walls::cpu_trace(&scene, r));
        for y in 0..walls::SIZE[1] {
            let moved = page.at(19, y).position;
            assert!(moved[0] > front && moved[0] < front + 0.01, "({y}): {moved:?}");
            assert!(moved[2].abs() < 1e-6 && (moved[1] - bare.at(19, y).position[1]).abs() < 1e-5);
            for p in footprint(&mesh, &page, 19, y) {
                assert!(p[0] >= front, "({y}): a point inside the wall {p:?}");
            }
            // Deep inside, and beside: where they were.
            assert_eq!(page.at(16, y).position, bare.at(16, y).position);
            assert_eq!(page.at(20, y).position, bare.at(20, y).position);
            assert_eq!(page.at(15, y).position, bare.at(15, y).position);
        }
    }

    /// Conservative raster: a sliver chart 0.3 texels wide in UV that no
    /// texel centre falls in still gets the texels it crosses, each a
    /// receiver on the sliver.
    #[test]
    fn a_sliver_a_third_of_a_texel_wide_gets_texels() {
        let v = |position: V3, uv: [f32; 2]| Vertex {
            position,
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv,
        };
        // Row 8's centres are at v = 8.5 / 16; the sliver spans 8.1 to
        // 8.4 texels.
        let (v0, v1) = (8.1 / 16.0, 8.4 / 16.0);
        let tri = |a, b, c| MeshTri {
            v: [a, b, c],
            page: 0,
            chart: 7,
        };
        let (a, b) = (v([0.0, 0.0, 0.0], [0.125, v0]), v([10.0, 0.0, 0.0], [0.75, v0]));
        let (c, d) = (v([10.0, 0.3, 0.0], [0.75, v1]), v([0.0, 0.3, 0.0], [0.125, v1]));
        let mesh = Mesh {
            tris: vec![tri(a, b, c), tri(a, c, d)],
        };
        let mut page = reference(&mesh, 0, [16, 16]);
        assert_eq!(page.covered(), 0, "no centre is inside the sliver");
        let given = edge_receivers(&mesh, &mut page);
        assert!(given >= 10, "{given} texels");
        for x in 2..12 {
            let t = page.at(x, 8);
            assert!(t.covered() && t.chart == 7, "texel ({x}, 8)");
            let p = t.position;
            assert!(p[1] >= -1e-4 && p[1] <= 0.3 + 1e-4 && p[2].abs() < 1e-6, "{p:?}");
        }
    }

    /// The terminator fix: on a convex ridge the smooth surface lies
    /// above each facet inside it, and two triangles that share an edge's
    /// vertex normals give the same point along it, so the surface has no
    /// step; on a flat quad it is the triangle itself.
    #[test]
    fn the_smooth_surface_rises_off_a_convex_facet_without_a_step() {
        let mesh = ridge();
        let t = &mesh.tris[0];
        let flat_n = t.flat_normal().unwrap();
        let mid = [1.0 / 3.0; 3];
        let q = smooth_point(t, mid).expect("a convex facet");
        let p = blend(mid, t.v[0].position, t.v[1].position, t.v[2].position);
        let up = dot(sub(q, p), flat_n);
        assert!(up > 0.1 && up < 1.0, "{up}");
        // Triangles 0 and 1 share the edge from l0 (their vertex 0) to r1
        // (1's vertex 1, 0's vertex 2).
        let (a, b) = (&mesh.tris[0], &mesh.tris[1]);
        for k in 1..10 {
            let f = k as f32 / 10.0;
            let pa = smooth_point(a, [1.0 - f, 0.0, f]).unwrap();
            let pb = smooth_point(b, [1.0 - f, f, 0.0]).unwrap();
            assert!(length(sub(pa, pb)) < 1e-5, "at {f}: {pa:?} against {pb:?}");
        }
        let flat = Mesh {
            tris: quad_pair(0, 0, 1.0),
        };
        assert_eq!(smooth_point(&flat.tris[0], mid), None);
    }

    /// A footprint point lifted to the smooth surface has its foot on the
    /// texel's own plane ([`facet_point`]), where every ray that leaves
    /// above the facet starts; a point that is not lifted is its own foot.
    #[test]
    fn a_lifted_footprint_point_keeps_its_foot_on_the_facet() {
        use crate::rooms::walls;
        let mesh = ridge();
        let tris: Vec<crate::Tri> = mesh
            .tris
            .iter()
            .map(|t| crate::Tri { p: t.v.map(|v| v.position), uv: [[0.0; 2]; 3], material: 0, cluster: 0 })
            .collect();
        let scene = walls::scene(&tris);
        let mut page = reference(&mesh, 0, [32, 32]);
        resolve(&mesh, &mut page, &|r: &[Ray]| walls::cpu_trace(&scene, r));
        let (mut lifted, mut flat, mut high) = (0, 0, 0.0f32);
        for y in 0..32 {
            for x in 0..32 {
                let t = *page.at(x, y);
                if !t.covered() {
                    continue;
                }
                let n = unit(t.flat).unwrap();
                for k in 0..FOOTPRINT {
                    let (on, up) = (facet_point(&mesh, &page, x, y, k), footprint_at(&mesh, &page, x, y, k));
                    let i = (y * 32 + x) as usize;
                    if page.footprints.as_ref().unwrap().lifted(i, k) {
                        assert!(dot(sub(on, t.position), n).abs() < 1e-4, "({x}, {y}) {k}: off the facet {on:?}");
                        high = high.max(dot(sub(up, on), n));
                        lifted += 1;
                    } else {
                        assert_eq!(on, up);
                        flat += 1;
                    }
                }
            }
        }
        assert!(lifted > 100, "{lifted} lifted, {flat} not");
        assert!(high > 0.1, "the smooth surface rises {high} off the facet");
    }

    /// A shading normal that leans past [`SMOOTH_LEAN`] of its triangle's
    /// (a vertex normal smoothed across a fold) is turned towards the
    /// triangle's to lean that much, in the same plane; one within it is
    /// kept, one past [`SMOOTH_FLOOR`] is the flat normal.
    #[test]
    fn a_normal_leaning_off_its_facet_is_turned_to_the_bound() {
        let flat = [0.0, 0.0, 1.0];
        let at = |deg: f32| [deg.to_radians().sin(), 0.0, deg.to_radians().cos()];
        let kept = settle_normal(at(45.0), flat);
        assert!(length(sub(kept, at(45.0))) < 1e-6, "{kept:?}");
        for deg in [61.0f32, 70.0, 80.0] {
            let n = settle_normal(at(deg), flat);
            assert!((dot(n, flat) - SMOOTH_LEAN).abs() < 1e-5, "{deg}: {n:?}");
            assert!((length(n) - 1.0).abs() < 1e-5 && n[0] > 0.0 && n[1].abs() < 1e-6, "{deg}: {n:?}");
        }
        assert_eq!(settle_normal(at(85.0), flat), flat);
        assert_eq!(settle_normal([0.0; 3], flat), flat);
        // A texel of a triangle whose vertex normals lean 75 degrees.
        let v = |position: V3, uv: [f32; 2]| Vertex { position, normal: at(75.0), tangent: [0.0, 1.0, 0.0, 1.0], uv };
        let mesh = Mesh {
            tris: vec![MeshTri {
                v: [v([0.0, 0.0, 0.0], [0.1, 0.1]), v([1.0, 0.0, 0.0], [0.9, 0.1]), v([0.0, 1.0, 0.0], [0.1, 0.9])],
                page: 0,
                chart: 0,
            }],
        };
        let page = reference(&mesh, 0, [8, 8]);
        let t = page.at(2, 2);
        assert!(t.covered());
        assert!((dot(t.normal, flat) - SMOOTH_LEAN).abs() < 1e-4, "{:?}", t.normal);
    }

    /// Seams: two charts that meet on one world edge give stitch points
    /// along it, each pair one world point at its two UVs; a chart's
    /// inner diagonal, the same UVs on both sides, gives none.
    #[test]
    fn a_seam_between_two_charts_has_stitch_points_along_it() {
        let size = [32, 16];
        let st = seams(&two_charts(), 0, size);
        // The edge is 12.8 texels long: two points a texel.
        assert_eq!(st.len(), 26);
        for s in &st {
            let left = (s.a[0] - 0.4 * 32.0).abs() < 1e-3 && (s.b[0] - 0.6 * 32.0).abs() < 1e-3;
            let right = (s.a[0] - 0.6 * 32.0).abs() < 1e-3 && (s.b[0] - 0.4 * 32.0).abs() < 1e-3;
            assert!((left || right) && (s.a[1] - s.b[1]).abs() < 1e-3, "{s:?}");
        }
    }

    /// Seams across pages: the same two charts with the right one on page
    /// 1 give no stitch points within either page, and the cut's points
    /// across them, page 0's side first, as on one page.
    #[test]
    fn a_seam_between_two_pages_has_cross_page_stitch_points() {
        let mut mesh = two_charts();
        for t in mesh.tris.iter_mut().filter(|t| t.chart == 1) {
            t.page = 1;
        }
        let size = [32, 16];
        assert!(seams(&mesh, 0, size).is_empty());
        assert!(seams(&mesh, 1, size).is_empty());
        let st = cross_seams(&mesh, &|_| Some(size));
        assert_eq!(st.len(), 26);
        for s in &st {
            assert_eq!(s.pages, [0, 1]);
            assert!((s.stitch.a[0] - 0.4 * 32.0).abs() < 1e-3, "{s:?}");
            assert!((s.stitch.b[0] - 0.6 * 32.0).abs() < 1e-3, "{s:?}");
            assert!((s.stitch.a[1] - s.stitch.b[1]).abs() < 1e-3, "{s:?}");
        }
        // A page with no size leaves its seams out.
        assert!(cross_seams(&mesh, &|p| (p == 0).then_some(size)).is_empty());
    }

    /// The slice's raster proof: the GPU's coverage and everything it
    /// stores equal the reference's on an invented quad pair, over two
    /// pages. Skips with no GPU device.
    #[test]
    fn the_gpu_raster_equals_the_reference() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("skipped: no GPU device");
            return;
        };
        let mut tris = quad_pair(0, 5, 1.0);
        tris.extend(quad_pair(1, 9, 2.0));
        // A third page whose vertex normals differ corner to corner: a
        // texel's normal is theirs interpolated, not one corner's.
        tris.extend(ridge().tris.into_iter().map(|t| MeshTri { page: 2, ..t }));
        let mesh = Mesh { tris };
        let size = [48, 40];
        let gpu = Rasteriser::new(&ctx.device, &ctx.queue).rasterise(&mesh, size);
        assert_eq!(gpu.len(), 3);
        for (p, got) in gpu.iter().enumerate() {
            let want = reference(&mesh, p as u32, size);
            assert!(want.covered() > 500, "{} covered", want.covered());
            assert_eq!(got.covered(), want.covered(), "page {p} coverage");
            for (i, (g, w)) in got.texels.iter().zip(&want.texels).enumerate() {
                assert_eq!(g.covered(), w.covered(), "page {p} texel {i}");
                if !w.covered() {
                    continue;
                }
                assert_eq!((g.tri, g.chart), (w.tri, w.chart), "page {p} texel {i}");
                for k in 0..3 {
                    // The GPU snaps vertices to its sub-pixel grid: a
                    // position may part by about 1/80 of a texel (here
                    // 3e-4), so the bar is a tenth of a texel.
                    assert!(
                        (g.position[k] - w.position[k]).abs() < 2e-3,
                        "page {p} texel {i} position {:?} vs {:?}",
                        g.position,
                        w.position
                    );
                    // The same snap moves an interpolated normal by its
                    // gradient: the ridge turns 30 degrees in 4 units.
                    assert!(
                        (g.normal[k] - w.normal[k]).abs() < 1e-3,
                        "page {p} texel {i} normal {:?} vs {:?}",
                        g.normal,
                        w.normal
                    );
                    assert!((g.tangent[k] - w.tangent[k]).abs() < 1e-4);
                }
                assert!((g.tangent[3] - w.tangent[3]).abs() < 1e-4);
            }
        }
    }
}
