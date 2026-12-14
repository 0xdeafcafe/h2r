//! Which clusters an instance's render triangles are drawn in
//! (docs/games/h3/geometry.md, "Render geometry").
//!
//! The game draws only the clusters its portal flood reaches, so an
//! instance baked whole into one cluster vanishes whenever that cluster
//! is not reached. Each triangle instead goes to the clusters its samples
//! lie in, found in the structure collision BSP (point, leaf, cluster):
//!
//! | Step | Rule |
//! |---|---|
//! | samples | the centroid and the three corners pulled [`PULL`] toward it, after the placement |
//! | locate | each sample nudged [`NUDGE`] off the face along its normal; in solid (no leaf), the other side |
//! | clusters | every distinct cluster a sample lands in: a triangle across a portal is written to each |
//! | fallback | a triangle no sample locates goes to the cluster most of the instance's triangles took, else the caller's ([`crate::structure::cluster_of`]) |
//! | pieces | one mesh per cluster, its vertices compacted with every per-vertex stream and its parts kept in order |

use std::collections::BTreeMap;

use h1_convert::collision::locate;
use tags::collision::Bsp;

use crate::geometry::{Mesh, Part};

/// How far each corner sample is pulled toward the centroid.
pub const PULL: f32 = 0.1;
/// How far a sample is moved off the face, world units.
pub const NUDGE: f32 = 1e-3;

/// Counts over the instances placed ([`crate::structure::Converted::instance_clusters`]).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    /// Instances whose triangles went to more than one cluster.
    pub split: usize,
    /// Triangles written to more than one cluster.
    pub shared: usize,
    /// Extra copies written: over each triangle, its clusters less one.
    pub copies: usize,
    /// Triangles no sample located, given the fallback cluster.
    pub fallback: usize,
}

impl Report {
    /// Adds `o`'s counts.
    pub fn add(&mut self, o: Report) {
        self.split += o.split;
        self.shared += o.shared;
        self.copies += o.copies;
        self.fallback += o.fallback;
    }
}

/// One instance's mesh split by cluster.
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    /// Each cluster's mesh, clusters ascending.
    pub pieces: Vec<(u16, Mesh)>,
    /// The cluster most of its triangles took, else the fallback.
    pub home: u16,
    /// This instance's counts.
    pub report: Report,
}

/// The cluster of the leaf holding `p`, `None` in solid.
pub fn cluster_at(bsp: &Bsp, leaf_clusters: &[u16], p: [f32; 3]) -> Option<u16> {
    locate(bsp, p).and_then(|l| leaf_clusters.get(l).copied())
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The distinct clusters, ascending, the samples of the world triangle
/// `t` lie in; empty when none lands in a leaf.
pub fn triangle_clusters(bsp: &Bsp, leaf_clusters: &[u16], t: [[f32; 3]; 3]) -> Vec<u16> {
    let c: [f32; 3] = std::array::from_fn(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.0);
    let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let n = if len > 0.0 && len.is_finite() { n.map(|x| x / len) } else { [0.0; 3] };
    let mut samples = vec![c];
    samples.extend(t.iter().map(|v| -> [f32; 3] { std::array::from_fn(|k| v[k] + PULL * (c[k] - v[k])) }));
    let mut out: Vec<u16> = Vec::new();
    for s in samples {
        let at = |sign: f32| -> [f32; 3] { std::array::from_fn(|k| s[k] + sign * NUDGE * n[k]) };
        let found = cluster_at(bsp, leaf_clusters, at(1.0)).or_else(|| cluster_at(bsp, leaf_clusters, at(-1.0)));
        if let Some(cl) = found
            && !out.contains(&cl)
        {
            out.push(cl);
        }
    }
    out.sort_unstable();
    out
}

/// Splits `m` (an instance's mesh in definition space; `world` moves a
/// position to the world) over the clusters its triangles lie in. A mesh
/// whose triangles all take one cluster is that cluster's piece as it is.
pub fn split(m: Mesh, world: impl Fn([f32; 3]) -> [f32; 3], bsp: &Bsp, leaf_clusters: &[u16], fallback: u16) -> Split {
    let world_of = |v: u32| world(m.vertices[v as usize].position);
    let mut each: Vec<Vec<u16>> = Vec::with_capacity(m.triangle_count());
    let mut tally: BTreeMap<u16, usize> = BTreeMap::new();
    let mut report = Report::default();
    for t in m.parts.iter().flat_map(|p| &p.triangles) {
        let found = triangle_clusters(bsp, leaf_clusters, t.map(|v| world_of(v)));
        for &c in &found {
            *tally.entry(c).or_default() += 1;
        }
        if found.len() > 1 {
            report.shared += 1;
            report.copies += found.len() - 1;
        }
        each.push(found);
    }
    // The most triangles, the lowest cluster on a tie.
    let home = tally.iter().fold(None, |best: Option<(u16, usize)>, (&c, &n)| match best {
        Some((_, b)) if b >= n => best,
        _ => Some((c, n)),
    });
    let home = home.map_or(fallback, |(c, _)| c);
    for found in &mut each {
        if found.is_empty() {
            report.fallback += 1;
            found.push(home);
        }
    }
    let mut clusters: Vec<u16> = each.iter().flatten().copied().collect();
    clusters.sort_unstable();
    clusters.dedup();
    if clusters.len() <= 1 {
        let c = clusters.first().copied().unwrap_or(home);
        return Split { pieces: vec![(c, m)], home, report };
    }
    report.split = 1;
    let pieces = clusters.iter().map(|&c| (c, compact(&m, |k| each[k].contains(&c)))).collect();
    Split { pieces, home, report }
}

/// The triangles of `m` that `keep` takes (by their index over every part
/// in order), over only the vertices they name, renumbered in first use;
/// each vertex keeps its colour and water values, each part its material
/// and kind. A part left with no triangle is dropped.
pub fn compact(m: &Mesh, keep: impl Fn(usize) -> bool) -> Mesh {
    let mut remap = vec![u32::MAX; m.vertices.len()];
    let mut out = Mesh { left_out: m.left_out.clone(), ..Mesh::default() };
    let mut k = 0;
    for part in &m.parts {
        let mut triangles = Vec::new();
        for t in &part.triangles {
            if keep(k) {
                let mut tri = [0u32; 3];
                for (o, &v) in tri.iter_mut().zip(t) {
                    let v = v as usize;
                    if remap[v] == u32::MAX {
                        remap[v] = out.vertices.len() as u32;
                        out.vertices.push(m.vertices[v]);
                        if let Some(&c) = m.colours.get(v) {
                            out.colours.push(c);
                        }
                        if let Some(&w) = m.water.get(v) {
                            out.water.push(w);
                        }
                    }
                    *o = remap[v];
                }
                triangles.push(tri);
            }
            k += 1;
        }
        if !triangles.is_empty() {
            out.parts.push(Part { material: part.material, kind: part.kind, triangles });
        }
    }
    out
}

#[cfg(test)]
mod tests;
