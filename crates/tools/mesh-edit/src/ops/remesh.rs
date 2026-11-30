//! Isotropic remeshing: `MeshOp::Remesh`, the agent API's `mesh.retopo`
//! (docs/tools/mesh-edit/modeling.md, "Retopology, unwrap and LODs").
//!
//! The selected faces are lifted as triangles (`ops/trimesh.rs`) and
//! remeshed toward one edge length `L` (given, or found from a face
//! budget and the region's area), after Botsch and Kobbelt's "A Remeshing
//! Approach to Multiresolution Modeling" (2004). Each iteration:
//!
//! 1. **Split** every edge longer than 4/3 L at its midpoint (put back on
//!    the source surface unless the edge is a feature).
//! 2. **Collapse** every edge shorter than 4/5 L whose collapse makes no
//!    edge longer than 4/3 L, keeps the surface manifold and turns no
//!    triangle over. A vertex on a feature line goes only along the line,
//!    and only where the line runs straight; a locked vertex never goes.
//! 3. **Flip** non-feature edges where that brings the four vertices'
//!    valences nearer 6 (4 on the boundary).
//! 4. **Relax** each free vertex toward its neighbours' centre in its
//!    tangent plane, then put it back on the source surface.
//!
//! Features (the boundary, sharp and seam edges, material and texture
//! seams, edges sharper than `sharp` degrees) are never flipped and their
//! vertices never relaxed, so boundaries and sharp edges keep their
//! shape. With a face budget the length is corrected from the count and
//! the passes run again, up to four times, until the count is within 3%.

use super::trimesh::{Region, TriMesh};
use crate::error::MeshError;
use crate::math::{self, Vec3};
use crate::mesh::Mesh;

/// The most triangles a remesh may make.
pub const MAX_REMESH_FACES: usize = 400_000;

/// How far (degrees) a feature line may turn at a vertex a collapse takes
/// out of it.
const STRAIGHT: f32 = 8.0;

impl Mesh {
    pub(crate) fn remesh(
        &mut self,
        edge_length: Option<f32>,
        faces: Option<u32>,
        sharp: f32,
        iterations: u32,
    ) -> Result<(), MeshError> {
        if !(sharp.is_finite() && sharp > 0.0 && sharp <= 180.0) {
            return Err(MeshError::BadInput("sharp must be an angle above 0 and at most 180 degrees".into()));
        }
        let mut region = Region::lift(self, sharp)?;
        let area = region.area();
        if !(area > 0.0) {
            return Err(MeshError::BadInput("the selection has no area".into()));
        }
        let for_faces = |n: f32| (4.0 * area / (3f32.sqrt() * n)).sqrt();
        let mut length = match (edge_length, faces) {
            (Some(l), None) if l.is_finite() && l > 0.0 => l,
            (None, Some(n)) if n >= 4 => for_faces(n as f32),
            (Some(_), None) => return Err(MeshError::BadInput("edge_length must be a positive length".into())),
            (None, Some(_)) => return Err(MeshError::BadInput("faces must be 4 or more".into())),
            _ => return Err(MeshError::BadInput("give edge_length or faces, one of them".into())),
        };
        let predicted = area / (3f32.sqrt() / 4.0 * length * length);
        if predicted > MAX_REMESH_FACES as f32 {
            return Err(MeshError::BadInput(format!(
                "about {predicted:.0} triangles at that length: more than {MAX_REMESH_FACES}"
            )));
        }
        let iterations = iterations.clamp(1, 50);
        passes(&mut region, length, iterations);
        if let Some(n) = faces {
            let want = n as f32;
            for _ in 0..4 {
                let got = region.tm.live as f32;
                if ((got - want) / want).abs() <= 0.03 {
                    break;
                }
                length *= (got / want).sqrt();
                passes(&mut region, length, 3);
            }
        }
        region.write_back(self)
    }
}

fn passes(r: &mut Region, length: f32, iterations: u32) {
    let hi = length * 4.0 / 3.0;
    let lo = length * 0.8;
    for _ in 0..iterations {
        split_long(r, hi);
        collapse_short(r, lo, hi);
        equalize(r);
        relax(r);
    }
}

fn split_long(r: &mut Region, hi: f32) {
    let hi2 = hi * hi;
    for _ in 0..32 {
        let mut long: Vec<(f32, (u32, u32))> = r
            .tm
            .edges()
            .into_iter()
            .filter(|e| !r.tm.frozen.contains(e))
            .map(|(a, b)| (r.tm.len2(a, b), (a, b)))
            .filter(|&(l, _)| l > hi2)
            .collect();
        if long.is_empty() {
            return;
        }
        long.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
        for (_, (a, b)) in long {
            if r.tm.live >= MAX_REMESH_FACES {
                return;
            }
            if r.tm.frozen.contains(&(a, b)) || r.tm.edge_tris(a, b).is_empty() || r.tm.len2(a, b) <= hi2 {
                continue;
            }
            let mid = math::lerp(r.tm.pos[a as usize], r.tm.pos[b as usize], 0.5);
            let p = if r.tm.is_feature(a, b) { mid } else { r.project(mid) };
            r.tm.split(a, b, p);
        }
    }
}

/// Whether `x` may be collapsed into its neighbour `other`.
fn removable(tm: &TriMesh, x: u32, other: u32) -> bool {
    if tm.locked[x as usize] {
        return false;
    }
    let f = tm.feature_neighbours(x);
    match f.as_slice() {
        [] => true,
        &[p, q] if f.contains(&other) => {
            let at = |v: u32| tm.pos[v as usize];
            let d1 = math::normalize(math::sub(at(x), at(p)));
            let d2 = math::normalize(math::sub(at(q), at(x)));
            math::dot(d1, d2) >= STRAIGHT.to_radians().cos()
        }
        _ => false,
    }
}

/// The collapse of edge `a`-`b` to make, if one is allowed: the vertex
/// kept, the one that goes and where the kept one goes.
fn plan_collapse(r: &Region, a: u32, b: u32, hi2: f32) -> Option<(u32, u32, Vec3)> {
    let tm = &r.tm;
    let mut options = Vec::new();
    for (keep, gone) in [(a, b), (b, a)] {
        if !removable(tm, gone, keep) {
            continue;
        }
        let free = |v: u32| !tm.on_feature(v);
        let p = if free(keep) && free(gone) {
            r.project(math::lerp(tm.pos[keep as usize], tm.pos[gone as usize], 0.5))
        } else {
            tm.pos[keep as usize]
        };
        options.push((keep, gone, p));
    }
    options.into_iter().find(|&(keep, gone, p)| {
        let short = |v: u32| v == keep || v == gone || math::dist2(p, tm.pos[v as usize]) <= hi2;
        let stays = p == tm.pos[keep as usize];
        tm.neighbours(gone).into_iter().all(short)
            && (stays || tm.neighbours(keep).into_iter().all(short))
            && tm.can_collapse(keep, gone, p)
    })
}

fn collapse_short(r: &mut Region, lo: f32, hi: f32) {
    let (lo2, hi2) = (lo * lo, hi * hi);
    for _ in 0..32 {
        let mut short: Vec<(f32, (u32, u32))> = r
            .tm
            .edges()
            .into_iter()
            .map(|(a, b)| (r.tm.len2(a, b), (a, b)))
            .filter(|&(l, _)| l < lo2)
            .collect();
        short.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        let mut done = 0;
        for (_, (a, b)) in short {
            if r.tm.live <= 4 {
                return;
            }
            if r.tm.edge_tris(a, b).is_empty() || r.tm.len2(a, b) >= lo2 {
                continue;
            }
            if let Some((keep, gone, p)) = plan_collapse(r, a, b, hi2) {
                r.tm.collapse(keep, gone, p);
                done += 1;
            }
        }
        if done == 0 {
            return;
        }
    }
}

/// Whether `v` is on the region's boundary.
fn on_boundary(tm: &TriMesh, v: u32) -> bool {
    tm.neighbours(v).into_iter().any(|n| tm.edge_tris(v, n).len() == 1)
}

fn equalize(r: &mut Region) {
    for (a, b) in r.tm.edges() {
        let tm = &r.tm;
        if tm.is_feature(a, b) {
            continue;
        }
        let Some((t1, t2, c, d)) = tm.quad(a, b) else { continue };
        if tm.neighbours(c).contains(&d) {
            continue;
        }
        let dev = |v: u32, delta: i32| {
            let target = if on_boundary(tm, v) { 4 } else { 6 };
            (tm.neighbours(v).len() as i32 + delta - target).abs()
        };
        let before = dev(a, 0) + dev(b, 0) + dev(c, 0) + dev(d, 0);
        let after = dev(a, -1) + dev(b, -1) + dev(c, 1) + dev(d, 1);
        if after >= before {
            continue;
        }
        let old = math::normalize(math::add(tm.normal_of(tm.tri(t1)), tm.normal_of(tm.tri(t2))));
        let n1 = math::normalize(tm.normal_of([a, d, c]));
        let n2 = math::normalize(tm.normal_of([d, b, c]));
        if math::dot(n1, old) < 0.5 || math::dot(n2, old) < 0.5 || math::dot(n1, n2) < 0.5 {
            continue;
        }
        r.tm.flip(a, b);
    }
}

fn relax(r: &mut Region) {
    let tm = &r.tm;
    let mut moves = Vec::new();
    for v in 0..tm.pos.len() as u32 {
        if tm.vt[v as usize].is_empty() || tm.on_feature(v) {
            continue;
        }
        let around: Vec<Vec3> = tm.neighbours(v).into_iter().map(|n| tm.pos[n as usize]).collect();
        if around.is_empty() {
            continue;
        }
        let p = tm.pos[v as usize];
        let n = tm.vert_normal(v);
        let d = math::sub(math::centroid(&around), p);
        let tangent = math::sub(d, math::scale(n, math::dot(d, n)));
        moves.push((v, r.project(math::add(p, math::scale(tangent, 0.5)))));
    }
    for (v, q) in moves {
        let tm = &r.tm;
        let turned = tm.vt[v as usize].iter().any(|&t| {
            let tri = tm.tri(t);
            let before = tm.normal_of(tri);
            let pts = tri.map(|x| if x == v { q } else { tm.pos[x as usize] });
            let after = math::cross(math::sub(pts[1], pts[0]), math::sub(pts[2], pts[0]));
            math::dot(before, after) <= 0.2 * math::length(before) * math::length(after)
        });
        if !turned {
            r.tm.pos[v as usize] = q;
        }
    }
}
