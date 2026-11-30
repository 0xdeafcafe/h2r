//! Quadric edge-collapse simplification: `MeshOp::Simplify`, which
//! `geometry.lower_lods auto=` runs for each lower level of detail
//! (docs/tools/mesh-edit/modeling.md, "Retopology, unwrap and LODs").
//!
//! After Garland and Heckbert's "Surface Simplification Using Quadric
//! Error Metrics" (1997). The selected faces are lifted as triangles
//! (`ops/trimesh.rs`). Each vertex carries the sum of its triangles'
//! plane quadrics, weighted by area; each feature edge (the boundary, a
//! seam in texture coordinates, normals, material or group, an edge
//! flagged sharp or seam) adds a heavy plane through it, upright to its
//! triangle, so features keep their line. Edges collapse cheapest first,
//! each to the point of least error (or an end, or the middle, when that
//! is not well defined), until the triangle count reaches the target.
//! A collapse that would break the surface's manifoldness (the link
//! condition), turn a triangle over, double a triangle or move a locked
//! vertex is skipped. The result's corners and skins are resampled from
//! the source triangles, so texture coordinates, normals and skin weights
//! carry over.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::trimesh::{Region, TriMesh};
use crate::error::MeshError;
use crate::math::{self, Vec3};
use crate::mesh::Mesh;

/// How much heavier a feature edge's plane is than a triangle's.
const FEATURE_WEIGHT: f64 = 1000.0;

/// Edges by cost: `(error bits, a, b, a's version, b's version)`.
type Heap = BinaryHeap<Reverse<(u64, u32, u32, u32, u32)>>;

/// A symmetric 4 by 4 quadric: `aa ab ac ad bb bc bd cc cd dd`.
type Quadric = [f64; 10];

fn plane(n: [f64; 3], d: f64, w: f64) -> Quadric {
    let [a, b, c] = n;
    [a * a, a * b, a * c, a * d, b * b, b * c, b * d, c * c, c * d, d * d].map(|x| x * w)
}

fn sum(a: &Quadric, b: &Quadric) -> Quadric {
    let mut out = *a;
    for i in 0..10 {
        out[i] += b[i];
    }
    out
}

fn error(q: &Quadric, p: [f64; 3]) -> f64 {
    let [x, y, z] = p;
    q[0] * x * x
        + 2.0 * q[1] * x * y
        + 2.0 * q[2] * x * z
        + 2.0 * q[3] * x
        + q[4] * y * y
        + 2.0 * q[5] * y * z
        + 2.0 * q[6] * y
        + q[7] * z * z
        + 2.0 * q[8] * z
        + q[9]
}

/// The point of least error, when the quadric fixes one.
fn optimum(q: &Quadric) -> Option<[f64; 3]> {
    let m = [[q[0], q[1], q[2]], [q[1], q[4], q[5]], [q[2], q[5], q[7]]];
    let rhs = [-q[3], -q[6], -q[8]];
    let det3 = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let det = det3(m);
    let trace = q[0] + q[4] + q[7];
    if !(det.abs() > 1e-9 * trace.abs().powi(3)) {
        return None;
    }
    let mut out = [0.0; 3];
    for k in 0..3 {
        let mut mk = m;
        for row in 0..3 {
            mk[row][k] = rhs[row];
        }
        out[k] = det3(mk) / det;
    }
    out.iter().all(|v| v.is_finite()).then_some(out)
}

fn wide(p: Vec3) -> [f64; 3] {
    p.map(f64::from)
}

fn narrow(p: [f64; 3]) -> Vec3 {
    p.map(|v| v as f32)
}

impl Mesh {
    pub(crate) fn simplify(&mut self, ratio: Option<f32>, faces: Option<u32>) -> Result<(), MeshError> {
        let mut region = Region::lift(self, 180.0)?;
        let n = region.tm.live;
        let target = match (ratio, faces) {
            (Some(r), None) if r > 0.0 && r <= 1.0 => (n as f32 * r).round() as usize,
            (None, Some(f)) if f >= 1 => f as usize,
            (Some(_), None) => return Err(MeshError::BadInput("ratio must be above 0 and at most 1".into())),
            (None, Some(_)) => return Err(MeshError::BadInput("faces must be 1 or more".into())),
            _ => return Err(MeshError::BadInput("give ratio or faces, one of them".into())),
        };
        if target >= n {
            return Ok(());
        }
        collapse_to(&mut region.tm, target.max(1));
        region.write_back(self)
    }
}

/// Collapses edges of `tm`, cheapest first, until it has `target`
/// triangles or no collapse is allowed.
pub(crate) fn collapse_to(tm: &mut TriMesh, target: usize) {
    let nv = tm.pos.len();
    let mut q = vec![[0.0f64; 10]; nv];
    for t in tm.tris.iter().flatten() {
        let n = wide(tm.normal_of(*t));
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len <= 0.0 {
            continue;
        }
        let unit = n.map(|x| x / len);
        let p0 = wide(tm.pos[t[0] as usize]);
        let d = -(unit[0] * p0[0] + unit[1] * p0[1] + unit[2] * p0[2]);
        let k = plane(unit, d, len * 0.5);
        for &v in t {
            let merged = sum(&q[v as usize], &k);
            q[v as usize] = merged;
        }
    }
    let features: Vec<(u32, u32)> = tm.feature.keys().copied().collect();
    for (a, b) in features {
        let e = math::sub(tm.pos[b as usize], tm.pos[a as usize]);
        let e2 = f64::from(math::dot(e, e));
        for t in tm.edge_tris(a, b) {
            let n = math::normalize(math::cross(e, tm.normal_of(tm.tri(t))));
            if n == [0.0; 3] {
                continue;
            }
            let unit = wide(n);
            let pa = wide(tm.pos[a as usize]);
            let d = -(unit[0] * pa[0] + unit[1] * pa[1] + unit[2] * pa[2]);
            let k = plane(unit, d, FEATURE_WEIGHT * e2);
            for v in [a, b] {
                let merged = sum(&q[v as usize], &k);
                q[v as usize] = merged;
            }
        }
    }
    let mut version = vec![0u32; nv];
    let mut heap: Heap = BinaryHeap::new();
    for (a, b) in tm.edges() {
        push(&mut heap, tm, &q, &version, a, b);
    }
    while tm.live > target {
        let Some(Reverse((_, a, b, va, vb))) = heap.pop() else { break };
        if version[a as usize] != va || version[b as usize] != vb || tm.edge_tris(a, b).is_empty() {
            continue;
        }
        let Some((keep, gone, p, _)) =
            candidates(tm, &q, a, b).into_iter().find(|&(keep, gone, p, _)| tm.can_collapse(keep, gone, p))
        else {
            continue;
        };
        tm.collapse(keep, gone, p);
        let merged = sum(&q[a as usize], &q[b as usize]);
        q[keep as usize] = merged;
        version[keep as usize] += 1;
        version[gone as usize] += 1;
        for n in tm.neighbours(keep) {
            push(&mut heap, tm, &q, &version, keep, n);
        }
    }
}

/// Queues edge `a`-`b` at its cheapest collapse.
fn push(heap: &mut Heap, tm: &TriMesh, q: &[Quadric], version: &[u32], a: u32, b: u32) {
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    if let Some(cost) = candidates(tm, q, a, b).first().map(|c| c.3) {
        heap.push(Reverse((cost.max(0.0).to_bits(), a, b, version[a as usize], version[b as usize])));
    }
}

/// The ways to collapse edge `a`-`b`, cheapest first: `(kept, gone,
/// point, error)`. A locked end stays where it is; none if both are
/// locked.
fn candidates(tm: &TriMesh, q: &[Quadric], a: u32, b: u32) -> Vec<(u32, u32, Vec3, f64)> {
    let (la, lb) = (tm.locked[a as usize], tm.locked[b as usize]);
    let qs = sum(&q[a as usize], &q[b as usize]);
    let (pa, pb) = (tm.pos[a as usize], tm.pos[b as usize]);
    let mut out = Vec::new();
    let mut add = |keep: u32, gone: u32, p: Vec3| out.push((keep, gone, p, error(&qs, wide(p))));
    match (la, lb) {
        (true, true) => {}
        (true, false) => add(a, b, pa),
        (false, true) => add(b, a, pb),
        (false, false) => {
            let mid = math::lerp(pa, pb, 0.5);
            let reach = math::dist2(pa, pb) * 4.0;
            if let Some(o) = optimum(&qs).map(narrow)
                && math::dist2(o, mid) <= reach
            {
                add(a, b, o);
            }
            add(a, b, mid);
            add(a, b, pa);
            add(b, a, pb);
        }
    }
    out.sort_by(|x, y| x.3.total_cmp(&y.3));
    out
}

impl Mesh {
    /// This mesh with its faces, edges and vertices replaced by `other`'s,
    /// as `geometry.lower_lods auto=` fills a lower level of detail. The
    /// result keeps what this mesh exports against (its import), so it
    /// exports as new faces over this mesh's source; every corner is new
    /// (no source vertex, all dirty) and every face's lightmap stale. A
    /// skin's node bytes go through `node` (one section's node map into
    /// another's); a node `node` has no place for is refused, naming it.
    /// The selection is cleared.
    pub fn with_geometry_of(&self, other: &Mesh, node: impl Fn(u8) -> Option<u8>) -> Result<Mesh, MeshError> {
        let mut out = Mesh { imported: self.imported.clone(), ..Mesh::new() };
        let mut ids = std::collections::HashMap::new();
        for v in other.vert_ids() {
            let skin = match other.skin(v) {
                None => None,
                Some(s) => {
                    let mut t = s;
                    for k in 0..crate::attrs::MAX_INFLUENCES {
                        t.nodes[k] = if s.weights[k] == 0 {
                            0
                        } else {
                            node(s.nodes[k]).ok_or_else(|| {
                                MeshError::BadInput(format!("node {} has no place in the node map", s.nodes[k]))
                            })?
                        };
                    }
                    Some(t)
                }
            };
            ids.insert(v, out.add_vert(other.position(v), skin));
        }
        for f in other.face_ids() {
            let mut poly = other.face_poly(f);
            poly.verts = poly.verts.iter().map(|v| ids[v]).collect();
            poly.corners = poly.corners.iter().map(|c| c.fresh()).collect();
            poly.src = None;
            poly.flags |= crate::mesh::face_flags::LIGHTMAP_STALE;
            out.add_face(&poly)?;
        }
        for e in other.edge_ids() {
            let [a, b] = other.edge_verts(e);
            let made = out.add_edge(ids[&a], ids[&b])?;
            out.e_mut(made).flags = other.edge_flags(e);
        }
        if let Err(errors) = out.validate() {
            return Err(MeshError::Invalid(errors.join("; ")));
        }
        Ok(out)
    }
}
