//! The triangle region `MeshOp::Remesh` and `MeshOp::Simplify` work on
//! (`ops/remesh.rs`, `ops/simplify.rs`), lifted out of a `Mesh` and
//! written back.
//!
//! - **Lift**: the selected faces, triangulated, as an indexed triangle
//!   mesh with vertex-to-triangle lists. Each triangle of the lift is also
//!   kept as a `SrcTri` (positions, corners, skins, material, group), the
//!   surface the result is resampled from.
//! - **Features**: edges the result keeps: the region's boundary, edges
//!   flagged sharp or seam, edges whose faces differ in material or group
//!   or whose corners differ in texture coordinate or normal, and (for a
//!   remesh) edges whose faces meet at more than the sharp angle.
//! - **Frozen** edges, shared with a face outside the region, are never
//!   split, so the region still meets its neighbours edge to edge.
//! - **Locked** vertices never move or go: those on a face outside the
//!   region, those where the features do not run through as one line
//!   (one feature edge, or three or more), and those whose triangles are
//!   not one fan.
//! - **Write back**: the region's faces are killed, the triangles added as
//!   faces, each corner resampled from the nearest source triangle on its
//!   side (barycentric corners and skins), and the new faces selected.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::attrs::{Corner, Skin, blend_skins, dirty};
use crate::error::MeshError;
use crate::ids::{FaceId, VertId};
use crate::math::{self, Vec3};
use crate::mesh::{Mesh, Poly, edge_flags, face_flags};
use crate::select::SelectMode;
use crate::triangulate::triangulate;

/// An edge's key: its ends, the lower first.
pub(crate) fn key(a: u32, b: u32) -> (u32, u32) {
    if a < b { (a, b) } else { (b, a) }
}

/// Corner values closer than this are the same (a seam is wider).
const SAME: f32 = 1e-5;

/// A triangle of the region as lifted: the surface results resample.
#[derive(Clone, Debug)]
pub(crate) struct SrcTri {
    pub p: [Vec3; 3],
    pub corners: [Corner; 3],
    pub skins: [Option<Skin>; 3],
    pub material: u16,
    pub group: u16,
    pub flags: u8,
    /// Unit normal (zero for a degenerate triangle).
    pub normal: Vec3,
}

/// An indexed triangle mesh with vertex-to-triangle lists. Triangles are
/// slots (`None` once removed), wound as the faces they came from.
#[derive(Clone, Debug, Default)]
pub(crate) struct TriMesh {
    pub pos: Vec<Vec3>,
    pub tris: Vec<Option<[u32; 3]>>,
    /// The live triangles at each vertex.
    pub vt: Vec<Vec<u32>>,
    pub locked: Vec<bool>,
    /// Feature edges and the edge flags they carry (`edge_flags::*`).
    pub feature: HashMap<(u32, u32), u8>,
    /// Edges a face outside the region shares: never split.
    pub frozen: HashSet<(u32, u32)>,
    pub live: usize,
}

impl TriMesh {
    pub fn add_vert(&mut self, p: Vec3, locked: bool) -> u32 {
        self.pos.push(p);
        self.vt.push(Vec::new());
        self.locked.push(locked);
        (self.pos.len() - 1) as u32
    }

    pub fn add_tri(&mut self, t: [u32; 3]) -> u32 {
        let id = self.tris.len() as u32;
        self.tris.push(Some(t));
        for v in t {
            self.vt[v as usize].push(id);
        }
        self.live += 1;
        id
    }

    pub fn remove_tri(&mut self, id: u32) {
        if let Some(t) = self.tris[id as usize].take() {
            for v in t {
                self.vt[v as usize].retain(|&x| x != id);
            }
            self.live -= 1;
        }
    }

    pub fn tri(&self, id: u32) -> [u32; 3] {
        self.tris[id as usize].expect("live triangle")
    }

    /// The live triangles using edge `a`-`b`.
    pub fn edge_tris(&self, a: u32, b: u32) -> Vec<u32> {
        self.vt[a as usize].iter().copied().filter(|&t| self.tri(t).contains(&b)).collect()
    }

    /// The vertices joined to `v`, ascending.
    pub fn neighbours(&self, v: u32) -> Vec<u32> {
        let mut out: Vec<u32> = self.vt[v as usize]
            .iter()
            .flat_map(|&t| self.tri(t))
            .filter(|&x| x != v)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Every edge once, ascending.
    pub fn edges(&self) -> Vec<(u32, u32)> {
        let mut set = BTreeSet::new();
        for t in self.tris.iter().flatten() {
            for k in 0..3 {
                set.insert(key(t[k], t[(k + 1) % 3]));
            }
        }
        set.into_iter().collect()
    }

    pub fn is_feature(&self, a: u32, b: u32) -> bool {
        self.feature.contains_key(&key(a, b))
    }

    /// The feature edges at `v`'s other ends.
    pub fn feature_neighbours(&self, v: u32) -> Vec<u32> {
        self.neighbours(v).into_iter().filter(|&n| self.is_feature(v, n)).collect()
    }

    /// Whether `v` lies on a feature (or is locked).
    pub fn on_feature(&self, v: u32) -> bool {
        self.locked[v as usize] || !self.feature_neighbours(v).is_empty()
    }

    pub fn len2(&self, a: u32, b: u32) -> f32 {
        math::dist2(self.pos[a as usize], self.pos[b as usize])
    }

    /// The triangle's normal, not normalized (twice its area long).
    pub fn normal_of(&self, t: [u32; 3]) -> Vec3 {
        let [a, b, c] = t.map(|v| self.pos[v as usize]);
        math::cross(math::sub(b, a), math::sub(c, a))
    }

    /// Area-weighted normal at `v`, unit.
    pub fn vert_normal(&self, v: u32) -> Vec3 {
        let mut n = [0.0; 3];
        for &t in &self.vt[v as usize] {
            n = math::add(n, self.normal_of(self.tri(t)));
        }
        math::normalize(n)
    }

    /// The third corner of a triangle on edge `a`-`b`.
    fn third(t: [u32; 3], a: u32, b: u32) -> u32 {
        t.into_iter().find(|&x| x != a && x != b).expect("triangle has a third corner")
    }

    /// Splits edge `a`-`b` at `p`; the new vertex's id. A feature edge's
    /// halves are features with its flags.
    pub fn split(&mut self, a: u32, b: u32, p: Vec3) -> u32 {
        let m = self.add_vert(p, false);
        for t in self.edge_tris(a, b) {
            let tri = self.tri(t);
            // Rotate so the edge runs tri[0] -> tri[1].
            let k = (0..3)
                .find(|&k| {
                    let (x, y) = (tri[k], tri[(k + 1) % 3]);
                    (x == a && y == b) || (x == b && y == a)
                })
                .expect("edge on its triangle");
            let (x, y, z) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
            self.remove_tri(t);
            self.add_tri([x, m, z]);
            self.add_tri([m, y, z]);
        }
        if let Some(f) = self.feature.remove(&key(a, b)) {
            self.feature.insert(key(a, m), f);
            self.feature.insert(key(m, b), f);
        }
        m
    }

    /// Whether `b` can be collapsed into `a` at `p`: the link condition
    /// (the ends share only the edge's opposite corners), no triangle
    /// turned over or flattened, and no triangle doubled.
    pub fn can_collapse(&self, a: u32, b: u32, p: Vec3) -> bool {
        let on = self.edge_tris(a, b);
        if on.is_empty() {
            return false;
        }
        let opposite: BTreeSet<u32> = on.iter().map(|&t| Self::third(self.tri(t), a, b)).collect();
        let na: BTreeSet<u32> = self.neighbours(a).into_iter().collect();
        let nb: BTreeSet<u32> = self.neighbours(b).into_iter().collect();
        if na.intersection(&nb).copied().collect::<BTreeSet<_>>() != opposite {
            return false;
        }
        // An edge across the region between two boundary vertices would
        // pinch it.
        if !self.is_feature(a, b) && self.on_feature(a) && self.on_feature(b) {
            return false;
        }
        let tris_a: BTreeSet<[u32; 3]> = self.vt[a as usize]
            .iter()
            .filter(|t| !on.contains(t))
            .map(|&t| {
                let mut s = self.tri(t);
                s.sort_unstable();
                s
            })
            .collect();
        for v in [a, b] {
            for &t in &self.vt[v as usize] {
                if on.contains(&t) {
                    continue;
                }
                let tri = self.tri(t);
                let before = self.normal_of(tri);
                let moved = tri.map(|x| if x == a || x == b { u32::MAX } else { x });
                let pts = moved.map(|x| if x == u32::MAX { p } else { self.pos[x as usize] });
                let after = math::cross(math::sub(pts[1], pts[0]), math::sub(pts[2], pts[0]));
                let (lb, la) = (math::length(before), math::length(after));
                if la <= 1e-4 * lb || math::dot(before, after) <= 0.2 * lb * la {
                    return false;
                }
                if v == b {
                    let mut s = tri.map(|x| if x == b { a } else { x });
                    s.sort_unstable();
                    if tris_a.contains(&s) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Collapses `b` into `a`, moving `a` to `p`. Check `can_collapse`
    /// first. `b`'s feature edges become `a`'s.
    pub fn collapse(&mut self, a: u32, b: u32, p: Vec3) {
        let around = self.neighbours(b);
        for t in self.edge_tris(a, b) {
            self.remove_tri(t);
        }
        self.feature.remove(&key(a, b));
        for n in around {
            if n == a {
                continue;
            }
            if let Some(f) = self.feature.remove(&key(b, n)) {
                *self.feature.entry(key(a, n)).or_insert(0) |= f;
            }
        }
        for t in std::mem::take(&mut self.vt[b as usize]) {
            let tri = self.tri(t).map(|x| if x == b { a } else { x });
            self.tris[t as usize] = Some(tri);
            self.vt[a as usize].push(t);
        }
        self.locked[a as usize] |= self.locked[b as usize];
        self.pos[a as usize] = p;
    }

    /// The two triangles on edge `a`-`b` and their opposite corners, when
    /// the edge has exactly two consistently wound triangles: `(t1, t2, c,
    /// d)` with `t1 = (a, b, c)` and `t2 = (b, a, d)` in winding order.
    pub fn quad(&self, a: u32, b: u32) -> Option<(u32, u32, u32, u32)> {
        let on = self.edge_tris(a, b);
        if on.len() != 2 {
            return None;
        }
        let runs = |t: [u32; 3], x: u32, y: u32| (0..3).any(|k| t[k] == x && t[(k + 1) % 3] == y);
        let (t1, t2) = if runs(self.tri(on[0]), a, b) { (on[0], on[1]) } else { (on[1], on[0]) };
        if !runs(self.tri(t1), a, b) || !runs(self.tri(t2), b, a) {
            return None;
        }
        let c = Self::third(self.tri(t1), a, b);
        let d = Self::third(self.tri(t2), a, b);
        (c != d).then_some((t1, t2, c, d))
    }

    /// Flips edge `a`-`b` to `c`-`d` (see `quad`).
    pub fn flip(&mut self, a: u32, b: u32) -> bool {
        let Some((t1, t2, c, d)) = self.quad(a, b) else { return false };
        if self.neighbours(c).contains(&d) {
            return false;
        }
        self.remove_tri(t1);
        self.remove_tri(t2);
        self.add_tri([a, d, c]);
        self.add_tri([d, b, c]);
        true
    }
}

/// A uniform grid over the source triangles, for nearest-point queries.
#[derive(Clone, Debug)]
pub(crate) struct Grid {
    lo: Vec3,
    cell: f32,
    dims: [usize; 3],
    cells: Vec<Vec<u32>>,
}

impl Grid {
    pub fn new(src: &[SrcTri]) -> Grid {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for t in src {
            for p in t.p {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        if src.is_empty() {
            lo = [0.0; 3];
            hi = [0.0; 3];
        }
        let extent = (0..3).map(|k| hi[k] - lo[k]).fold(0.0f32, f32::max).max(1e-6);
        let n = (src.len() as f32).cbrt().clamp(1.0, 96.0);
        let cell = extent / n;
        let dims = [0, 1, 2].map(|k| (((hi[k] - lo[k]) / cell).floor() as usize + 1).min(128));
        let mut grid = Grid { lo, cell, dims, cells: vec![Vec::new(); dims[0] * dims[1] * dims[2]] };
        for (i, t) in src.iter().enumerate() {
            let mut a = [usize::MAX; 3];
            let mut b = [0usize; 3];
            for p in t.p {
                let c = grid.cell_of(p);
                for k in 0..3 {
                    a[k] = a[k].min(c[k]);
                    b[k] = b[k].max(c[k]);
                }
            }
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    for z in a[2]..=b[2] {
                        let at = grid.index([x, y, z]);
                        grid.cells[at].push(i as u32);
                    }
                }
            }
        }
        grid
    }

    fn cell_of(&self, p: Vec3) -> [usize; 3] {
        [0, 1, 2].map(|k| {
            let c = ((p[k] - self.lo[k]) / self.cell).floor();
            if c.is_nan() || c < 0.0 { 0 } else { (c as usize).min(self.dims[k] - 1) }
        })
    }

    fn index(&self, c: [usize; 3]) -> usize {
        (c[2] * self.dims[1] + c[1]) * self.dims[0] + c[0]
    }

    /// The nearest source triangle to `q` that `keep` accepts: its index,
    /// the closest point and that point's barycentric weights.
    pub fn nearest(&self, src: &[SrcTri], q: Vec3, keep: impl Fn(&SrcTri) -> bool) -> Option<(usize, Vec3, [f32; 3])> {
        self.nearest_by(src, q, q, keep)
    }

    /// As `nearest` to `q`, triangles as near (a corner on a seam is on
    /// both sides) taken by their distance from `tie`.
    pub fn nearest_by(
        &self,
        src: &[SrcTri],
        q: Vec3,
        tie: Vec3,
        keep: impl Fn(&SrcTri) -> bool,
    ) -> Option<(usize, Vec3, [f32; 3])> {
        let slack = (1e-5 * self.cell).powi(2);
        let c = self.cell_of(q);
        let max_r = self.dims.into_iter().max().unwrap_or(1);
        // (distance squared, tie distance squared, triangle, point, weights)
        let mut best: Option<(f32, f32, usize, Vec3, [f32; 3])> = None;
        let mut seen = HashSet::new();
        for r in 0..=max_r {
            let lo = c.map(|x| x.saturating_sub(r));
            let hi = [0, 1, 2].map(|k| (c[k] + r).min(self.dims[k] - 1));
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    // Off the shell in x and y, only the ends in z are on it.
                    let side = x.abs_diff(c[0]) == r || y.abs_diff(c[1]) == r;
                    let zs: Vec<usize> = if side {
                        (lo[2]..=hi[2]).collect()
                    } else if lo[2] == hi[2] {
                        vec![lo[2]]
                    } else {
                        vec![lo[2], hi[2]]
                    };
                    for z in zs {
                        if !side && z.abs_diff(c[2]) != r {
                            continue;
                        }
                        for &t in &self.cells[self.index([x, y, z])] {
                            if !seen.insert(t) || !keep(&src[t as usize]) {
                                continue;
                            }
                            let (p, w) = closest_on_triangle(q, src[t as usize].p);
                            let d = math::dist2(p, q);
                            let better = best.as_ref().is_none_or(|b| {
                                d < b.0 - slack
                                    || (d <= b.0 + slack && {
                                        let (at, _) = closest_on_triangle(tie, src[t as usize].p);
                                        math::dist2(at, tie) < b.1
                                    })
                            });
                            if better {
                                let (at, _) = closest_on_triangle(tie, src[t as usize].p);
                                best = Some((d, math::dist2(at, tie), t as usize, p, w));
                            }
                        }
                    }
                }
            }
            if let Some(b) = &best
                && b.0.sqrt() <= r as f32 * self.cell
            {
                break;
            }
        }
        best.map(|(_, _, t, p, w)| (t, p, w))
    }
}

/// The point of triangle `t` closest to `p`, and its barycentric weights
/// (Ericson, Real-Time Collision Detection, 5.1.5).
pub(crate) fn closest_on_triangle(p: Vec3, t: [Vec3; 3]) -> (Vec3, [f32; 3]) {
    let [a, b, c] = t;
    let ab = math::sub(b, a);
    let ac = math::sub(c, a);
    let ap = math::sub(p, a);
    let d1 = math::dot(ab, ap);
    let d2 = math::dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = math::sub(p, b);
    let d3 = math::dot(ab, bp);
    let d4 = math::dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (math::add(a, math::scale(ab, v)), [1.0 - v, v, 0.0]);
    }
    let cp = math::sub(p, c);
    let d5 = math::dot(ab, cp);
    let d6 = math::dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (math::add(a, math::scale(ac, w)), [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (math::add(b, math::scale(math::sub(c, b), w)), [0.0, 1.0 - w, w]);
    }
    let denom = va + vb + vc;
    if denom.abs() < 1e-30 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let v = vb / denom;
    let w = vc / denom;
    (math::add(a, math::add(math::scale(ab, v), math::scale(ac, w))), [1.0 - v - w, v, w])
}

/// The weighted mix of three corners: coordinates blended, directions
/// blended and made unit again. A new corner (no source, all dirty).
pub(crate) fn blend_corners(c: &[Corner; 3], w: [f32; 3]) -> Corner {
    let mix2 = |f: fn(&Corner) -> [f32; 2]| {
        let mut o = [0.0; 2];
        for k in 0..3 {
            let v = f(&c[k]);
            o[0] += v[0] * w[k];
            o[1] += v[1] * w[k];
        }
        o
    };
    let mix3 = |f: fn(&Corner) -> Vec3| {
        let mut o = [0.0; 3];
        for k in 0..3 {
            o = math::add(o, math::scale(f(&c[k]), w[k]));
        }
        let n = math::normalize(o);
        if n == [0.0; 3] { o } else { n }
    };
    let mut normal = mix3(|c| c.normal);
    if math::length(normal) < 0.5 {
        // Opposed normals cancelled: keep the heaviest corner's.
        let k = (0..3).max_by(|&i, &j| w[i].total_cmp(&w[j])).unwrap_or(0);
        normal = c[k].normal;
    }
    Corner {
        uv: mix2(|c| c.uv),
        lightmap: mix2(|c| c.lightmap),
        normal,
        binormal: mix3(|c| c.binormal),
        tangent: mix3(|c| c.tangent),
        light_dir: mix3(|c| c.light_dir),
        src: None,
        dirty: dirty::ALL,
    }
}

fn same_corner(a: &Corner, b: &Corner) -> bool {
    let near = |x: &[f32], y: &[f32]| x.iter().zip(y).all(|(p, q)| (p - q).abs() <= SAME);
    near(&a.uv[..], &b.uv[..]) && near(&a.normal[..], &b.normal[..])
}

/// The selected faces as a triangle region (see the module docs).
pub(crate) struct Region {
    pub faces: Vec<FaceId>,
    pub tm: TriMesh,
    pub src: Vec<SrcTri>,
    pub grid: Grid,
    /// Each lifted vertex's mesh vertex (new vertices have none).
    pub orig: Vec<Option<VertId>>,
}

impl Region {
    /// Lifts the selected faces. `sharp` is the angle in degrees past
    /// which an edge's faces make it a feature (180 for none). Refuses a
    /// region with an edge on three faces or faces that disagree on their
    /// direction.
    pub fn lift(mesh: &Mesh, sharp: f32) -> Result<Region, MeshError> {
        let faces = mesh.selected_faces();
        if faces.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        let in_region: HashSet<FaceId> = faces.iter().copied().collect();
        let mut tm = TriMesh::default();
        let mut local: HashMap<VertId, u32> = HashMap::new();
        let mut orig = Vec::new();
        let mut src = Vec::new();
        for &f in &faces {
            let loops = mesh.face_loops(f);
            let verts: Vec<VertId> = loops.iter().map(|&l| mesh.loop_vert(l)).collect();
            let points: Vec<Vec3> = verts.iter().map(|&v| mesh.position(v)).collect();
            let ids: Vec<u32> = verts
                .iter()
                .map(|&v| {
                    *local.entry(v).or_insert_with(|| {
                        orig.push(Some(v));
                        tm.add_vert(mesh.position(v), false)
                    })
                })
                .collect();
            for [i, j, k] in triangulate(&points) {
                let p = [points[i], points[j], points[k]];
                let normal = math::normalize(math::cross(math::sub(p[1], p[0]), math::sub(p[2], p[0])));
                src.push(SrcTri {
                    p,
                    corners: [i, j, k].map(|x| mesh.corner(loops[x])),
                    skins: [i, j, k].map(|x| mesh.skin(verts[x])),
                    material: mesh.face_material(f),
                    group: mesh.face_group(f),
                    flags: mesh.face_flags(f),
                    normal,
                });
                tm.add_tri([ids[i], ids[j], ids[k]]);
            }
        }
        // Edges: refuse what the region cannot hold; mark features.
        let cos_sharp = sharp.clamp(0.0, 180.0).to_radians().cos();
        for (a, b) in tm.edges() {
            let on = tm.edge_tris(a, b);
            let (va, vb) = (orig[a as usize].expect("lifted"), orig[b as usize].expect("lifted"));
            let mesh_edge = mesh.find_edge(va, vb);
            let flags = mesh_edge.map_or(0, |e| mesh.edge_flags(e) & (edge_flags::SHARP | edge_flags::SEAM));
            if on.len() > 2 {
                return Err(MeshError::BadInput(format!(
                    "an edge of the selection is on {} faces: the selection must be manifold",
                    on.len()
                )));
            }
            let mut feature = on.len() != 2 || flags != 0;
            if let Some(e) = mesh_edge
                && mesh.edge_faces(e).iter().any(|f| !in_region.contains(f))
            {
                feature = true;
                tm.frozen.insert(key(a, b));
            }
            if on.len() == 2 {
                if tm.quad(a, b).is_none() {
                    return Err(MeshError::BadInput(
                        "faces of the selection disagree on their direction: recalculate normals first".into(),
                    ));
                }
                let (s, t) = (&src[on[0] as usize], &src[on[1] as usize]);
                if s.material != t.material || s.group != t.group {
                    feature = true;
                }
                if s.normal != [0.0; 3] && t.normal != [0.0; 3] && math::dot(s.normal, t.normal) < cos_sharp {
                    feature = true;
                }
                // Corners at either end that differ across the edge: a
                // texture seam or a hard edge.
                for v in [a, b] {
                    let at = |tri: &SrcTri, id: u32| {
                        let k = tm.tri(id).iter().position(|&x| x == v).expect("corner");
                        tri.corners[k]
                    };
                    if !same_corner(&at(s, on[0]), &at(t, on[1])) {
                        feature = true;
                    }
                }
            }
            if feature {
                tm.feature.insert(key(a, b), flags);
            }
        }
        // Locks.
        for v in 0..tm.pos.len() as u32 {
            let mv = orig[v as usize].expect("lifted");
            let outside = mesh.vert_faces(mv).iter().any(|f| !in_region.contains(f));
            let features = tm.feature_neighbours(v).len();
            let fan = Self::one_fan(&tm, v);
            tm.locked[v as usize] = outside || !(features == 0 || features == 2) || !fan;
        }
        let grid = Grid::new(&src);
        Ok(Region { faces, tm, src, grid, orig })
    }

    /// Whether `v`'s triangles make one fan (a disc or a half disc).
    fn one_fan(tm: &TriMesh, v: u32) -> bool {
        let tris = &tm.vt[v as usize];
        if tris.is_empty() {
            return true;
        }
        // Walk across shared edges from the first triangle.
        let mut seen = HashSet::from([tris[0]]);
        let mut stack = vec![tris[0]];
        while let Some(t) = stack.pop() {
            for x in tm.tri(t) {
                if x == v {
                    continue;
                }
                for u in tm.edge_tris(v, x) {
                    if seen.insert(u) {
                        stack.push(u);
                    }
                }
            }
        }
        seen.len() == tris.len()
    }

    /// The source surface's total area.
    pub fn area(&self) -> f32 {
        self.src
            .iter()
            .map(|t| 0.5 * math::length(math::cross(math::sub(t.p[1], t.p[0]), math::sub(t.p[2], t.p[0]))))
            .sum()
    }

    /// The closest point of the source surface to `q`.
    pub fn project(&self, q: Vec3) -> Vec3 {
        self.grid.nearest(&self.src, q, |_| true).map_or(q, |(_, p, _)| p)
    }

    /// The source triangle and weights a corner at `p` of a face with
    /// centre `centre` and normal `normal` takes its values from: the
    /// nearest to `p` facing the same way, and of those as near, the one
    /// nearest a point a little inside the face, so a corner on a seam
    /// takes its own side.
    fn sample(&self, p: Vec3, centre: Vec3, normal: Vec3) -> (usize, [f32; 3]) {
        let q = math::lerp(p, centre, 0.05);
        let facing = |t: &SrcTri| math::dot(t.normal, normal) > 0.0;
        let (t, _, w) = self
            .grid
            .nearest_by(&self.src, p, q, facing)
            .or_else(|| self.grid.nearest_by(&self.src, p, q, |_| true))
            .expect("the region has triangles");
        (t, w)
    }

    /// Replaces the region's faces in `mesh` with the lifted triangles
    /// (see the module docs); the new faces are selected.
    pub fn write_back(&self, mesh: &mut Mesh) -> Result<(), MeshError> {
        let tm = &self.tm;
        let mut old_edges = BTreeSet::new();
        let mut old_verts = BTreeSet::new();
        for &f in &self.faces {
            old_edges.extend(mesh.face_edges(f));
            old_verts.extend(mesh.face_verts(f));
            mesh.kill_face(f);
        }
        let mut ids: Vec<Option<VertId>> = vec![None; tm.pos.len()];
        for t in tm.tris.iter().flatten() {
            for v in *t {
                let i = v as usize;
                if ids[i].is_some() {
                    continue;
                }
                let p = tm.pos[i];
                ids[i] = Some(match self.orig.get(i).copied().flatten() {
                    Some(mv) if mesh.is_vert(mv) => {
                        if mesh.position(mv) != p {
                            mesh.set_position(mv, p);
                        }
                        mv
                    }
                    _ => {
                        let (s, _, w) = self.grid.nearest(&self.src, p, |_| true).expect("the region has triangles");
                        let skins = &self.src[s].skins;
                        let skin = blend_skins(&[(skins[0], w[0]), (skins[1], w[1]), (skins[2], w[2])]);
                        mesh.add_vert(p, skin)
                    }
                });
            }
        }
        let mut made = Vec::new();
        for t in tm.tris.iter().flatten() {
            let pts = t.map(|v| tm.pos[v as usize]);
            let normal = math::normalize(math::cross(math::sub(pts[1], pts[0]), math::sub(pts[2], pts[0])));
            let centre = math::centroid(&pts);
            let (face_src, _) = self.sample(centre, centre, normal);
            let corners: Vec<Corner> = pts
                .iter()
                .map(|&p| {
                    let (s, w) = self.sample(p, centre, normal);
                    blend_corners(&self.src[s].corners, w)
                })
                .collect();
            let st = &self.src[face_src];
            let poly = Poly {
                verts: t.map(|v| ids[v as usize].expect("placed")).to_vec(),
                corners,
                material: st.material,
                group: st.group,
                flags: st.flags | face_flags::LIGHTMAP_STALE,
                src: None,
            };
            made.push(mesh.add_face(&poly)?);
        }
        for e in old_edges {
            mesh.kill_edge_if_wire(e);
        }
        for v in old_verts {
            mesh.kill_vert_if_loose(v);
        }
        for (&(a, b), &f) in &tm.feature {
            if f == 0 {
                continue;
            }
            if let (Some(va), Some(vb)) = (ids[a as usize], ids[b as usize])
                && let Some(e) = mesh.find_edge(va, vb)
            {
                mesh.e_mut(e).flags |= f;
            }
        }
        mesh.select_only(SelectMode::Face, &[], &[], &made);
        Ok(())
    }
}
