//! The scene flattened into the tracer's storage buffers
//! (gpu-lightmaps.md, "The bake", step 1): the BVH's nodes root first,
//! the triangles in leaf order with their edges, their UVs, the
//! materials' coverage rows and the mask bits.
//!
//! [`Scene::closest`] walks these buffers on the CPU exactly as
//! `trace.wgsl` does, so the packing is proved against `Bvh::closest`
//! without a GPU.
use crate::bvh::{Bvh, Hit};
use crate::mask::{self, Masks};
use crate::wide::{self, WideNode};
use crate::{Tri, V3, cross, dot, sub};
use bytemuck::{Pod, Zeroable};

/// `Node::b`'s flag on a leaf: `a` is the first triangle, the low bits of
/// `b` the count. An inner node's `a` and `b` are its children.
pub const LEAF: u32 = 1 << 31;
/// `Record::tri` of a ray that hit nothing.
pub const MISS: u32 = u32::MAX;
/// `Record::tri`'s flag when the ray met the triangle's front face.
pub const FRONT: u32 = 1 << 31;
/// The longest ray: limits are clamped to it, so no infinity reaches the
/// GPU.
pub const FAR: f32 = 1e30;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Node {
    pub lo: [f32; 3],
    pub a: u32,
    pub hi: [f32; 3],
    pub b: u32,
}

/// A triangle as Möller–Trumbore reads it: a corner and the two edges
/// from it (the same `f32` subtractions `bvh::intersect` makes), the
/// triangle's index in the input and its material.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Triangle {
    pub a: [f32; 3],
    pub index: u32,
    pub e: [f32; 3],
    pub material: u32,
    pub f: [f32; 3],
    pub pad: u32,
}

/// A triangle's material UVs at its three corners.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Uvs {
    pub uv: [[f32; 2]; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Ray {
    pub origin: [f32; 3],
    /// Hits are in `(after, limit]`.
    pub limit: f32,
    pub dir: [f32; 3],
    /// The bits of `after` (`f32`), 0 for a ray from its origin: the
    /// field other writers (`gpu_paths.wgsl`) leave as a zero pad.
    pub pad: u32,
}

/// [`Ray::after`]'s margin past a hit, relative to its distance: well over
/// the device's rounding (`gpu::tests` hold hits to 1e-4 of the distance,
/// most agree within a few ulps).
pub const AFTER_MARGIN: f32 = 2e-4;
/// [`Ray::after`]'s least margin, world units: a tenth of the transport's
/// lift off a surface.
pub const AFTER_FLOOR: f32 = 1e-4;

impl Ray {
    /// `self` going on past a hit at `t`: hits in `(t + margin, limit]`
    /// from the same origin, so a hit further on has the distance and
    /// barycentrics a ray from the origin gives it. The transport sends a
    /// ray on past a hit the CPU's cutout lets through (`transport::Tracer`).
    ///
    /// The margin ([`AFTER_MARGIN`] of `t`, at least [`AFTER_FLOOR`]) is
    /// past the rounding between walks: Metal's fast math puts the same
    /// triangle a few ulps off the CPU's distance, so a start of exactly
    /// the device's `t` let the CPU meet that triangle again just past it
    /// (4% of sent-on rays). Surfaces closer than the margin behind the
    /// hit are one surface to both walks.
    pub fn after(self, t: f32) -> Self {
        let t = t.max(0.0);
        Self {
            pad: (t + (t * AFTER_MARGIN).max(AFTER_FLOOR)).to_bits(),
            ..self
        }
    }

    /// Where hits start: 0 for a ray from its origin.
    pub fn start(&self) -> f32 {
        f32::from_bits(self.pad).max(0.0)
    }

    /// Direction components under 1e-20 become zero: the ray is parallel
    /// to that axis, as `bvh::slab` takes a component whose reciprocal is
    /// infinite, and no reciprocal on the GPU overflows.
    pub fn new(origin: V3, dir: V3, limit: f32) -> Self {
        Self {
            origin,
            limit: limit.min(FAR),
            dir: dir.map(|x| if x.abs() < 1e-20 { 0.0 } else { x }),
            pad: 0,
        }
    }
}

/// The tracer's answer for one ray: the input triangle (with [`FRONT`])
/// or [`MISS`], the distance and the barycentrics of `p[1]` and `p[2]`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Record {
    pub tri: u32,
    pub t: f32,
    pub uv: [f32; 2],
}

impl Record {
    pub const MISS: Self = Self {
        tri: MISS,
        t: 0.0,
        uv: [0.0; 2],
    };

    /// The record of `hit`: [`Record::hit`]'s inverse.
    pub fn of(hit: Option<Hit>) -> Self {
        match hit {
            None => Self::MISS,
            Some(h) => Self {
                tri: h.tri | if h.front { FRONT } else { 0 },
                t: h.t,
                uv: h.uv,
            },
        }
    }

    pub fn hit(&self) -> Option<Hit> {
        (self.tri != MISS).then_some(Hit {
            tri: self.tri & !FRONT,
            t: self.t,
            uv: self.uv,
            front: self.tri & FRONT != 0,
        })
    }
}

/// The flattened scene.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// The binary tree, the reference walk's ([`Scene::closest`]).
    pub nodes: Vec<Node>,
    /// The same tree collapsed 4-wide: what the device walks
    /// ([`Scene::closest_wide`]).
    pub wide: Vec<WideNode>,
    /// The entries the wide walk's stack holds at most.
    pub stack: u32,
    pub tris: Vec<Triangle>,
    pub uvs: Vec<Uvs>,
    /// [`Masks::materials`].
    pub materials: Vec<[u32; 4]>,
    /// [`Masks::words`].
    pub words: Vec<u32>,
}

impl Scene {
    /// `bvh` is `Bvh::new(tris)`.
    pub fn new(tris: &[Tri], bvh: &Bvh, masks: &Masks) -> Self {
        assert!(tris.len() < LEAF as usize, "under 2 G triangles");
        let (nodes, order) = bvh.parts();
        let (wide, stack) = wide::build(tris, nodes, order);
        let nodes = nodes
            .iter()
            .map(|n| {
                let (a, b) = if n.count > 0 {
                    (n.first, n.count | LEAF)
                } else {
                    (n.first, n.second)
                };
                Node {
                    lo: n.lo,
                    a,
                    hi: n.hi,
                    b,
                }
            })
            .collect();
        let (flat, uvs) = order
            .iter()
            .map(|&i| {
                let t = &tris[i as usize];
                let [a, b, c] = t.p;
                (
                    Triangle {
                        a,
                        index: i,
                        e: sub(b, a),
                        material: t.material,
                        f: sub(c, a),
                        pad: 0,
                    },
                    Uvs { uv: t.uv },
                )
            })
            .unzip();
        Self {
            nodes,
            wide,
            stack,
            tris: flat,
            uvs,
            materials: masks.materials().to_vec(),
            words: masks.words().to_vec(),
        }
    }

    /// Bytes the buffers hold.
    pub fn bytes(&self) -> usize {
        use std::mem::size_of_val;
        size_of_val(self.nodes.as_slice())
            + size_of_val(self.wide.as_slice())
            + size_of_val(self.tris.as_slice())
            + size_of_val(self.uvs.as_slice())
            + size_of_val(self.materials.as_slice())
            + size_of_val(self.words.as_slice())
    }

    fn covers(&self, material: u32, uv: [f32; 2]) -> bool {
        let Some(&[kind, first, width, height]) = self.materials.get(material as usize) else {
            return false;
        };
        match kind {
            mask::SOLID => true,
            mask::MASK => {
                let bit = first + mask::texel(uv[1], height) * width + mask::texel(uv[0], width);
                self.words[(bit / 32) as usize] & (1 << (bit % 32)) != 0
            }
            _ => false,
        }
    }

    /// The triangles `first..first + count`: each covered hit in
    /// `(after, far]` nearer than `best` (or as near, on a lower input
    /// index) becomes `best`, and `far` its distance.
    #[allow(clippy::too_many_arguments)]
    fn leaf(&self, first: u32, count: u32, o: V3, d: V3, after: f32, far: &mut f32, best: &mut Record) {
        for k in first..first + count {
            let tri = &self.tris[k as usize];
            let p = cross(d, tri.f);
            let det = dot(tri.e, p);
            if det.abs() < 1e-12 {
                continue;
            }
            let r = 1.0 / det;
            let s = sub(o, tri.a);
            let u = dot(s, p) * r;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = cross(s, tri.e);
            let v = dot(d, q) * r;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = dot(tri.f, q) * r;
            if t <= after || t > *far {
                continue;
            }
            // `best.tri` is MISS (above every index) until a hit.
            if !(t < *far || tri.index < best.tri & !FRONT || best.tri == MISS) {
                continue;
            }
            let [ua, ub, uc] = self.uvs[k as usize].uv;
            let w = 1.0 - u - v;
            let uv = std::array::from_fn(|j| ua[j] * w + ub[j] * u + uc[j] * v);
            if !self.covers(tri.material, uv) {
                continue;
            }
            *far = t;
            *best = Record {
                tri: tri.index | if det > 0.0 { FRONT } else { 0 },
                t,
                uv: [u, v],
            };
        }
    }

    /// `trace.wgsl`'s walk on the CPU: the nearest covered hit in
    /// `(after, limit]` ([`Ray::start`]), ties to the lower input index.
    pub fn closest(&self, ray: &Ray) -> Record {
        if self.nodes.is_empty() {
            return Record::MISS;
        }
        let (o, d) = (ray.origin, ray.dir);
        let inv = d.map(|x| 1.0 / x);
        let mut best = Record::MISS;
        let mut far = ray.limit;
        let after = ray.start();
        let mut stack = vec![0u32];
        while let Some(id) = stack.pop() {
            // The GPU walk's array holds `STACK`; the build keeps under it.
            debug_assert!(stack.len() < crate::bvh::STACK);
            let n = &self.nodes[id as usize];
            if slab(n, o, d, inv, far) < 0.0 {
                continue;
            }
            if n.b & LEAF != 0 {
                self.leaf(n.a, n.b & !LEAF, o, d, after, &mut far, &mut best);
            } else {
                let ta = slab(&self.nodes[n.a as usize], o, d, inv, far);
                let tb = slab(&self.nodes[n.b as usize], o, d, inv, far);
                // The farther goes on first, so the nearer is walked first.
                match (ta >= 0.0, tb >= 0.0) {
                    (true, true) if ta <= tb => stack.extend([n.b, n.a]),
                    (true, true) => stack.extend([n.a, n.b]),
                    (true, false) => stack.push(n.a),
                    (false, true) => stack.push(n.b),
                    (false, false) => {}
                }
            }
        }
        best
    }

    /// `trace.wgsl`'s walk on the CPU, over the wide nodes: the nearest
    /// covered hit in `(after, limit]`, ties to the lower input index.
    /// Each node's children are tested at its pop and the hit ones walked
    /// nearest first, so it hits what [`Scene::closest`] hits.
    pub fn closest_wide(&self, ray: &Ray) -> Record {
        if self.wide.is_empty() {
            return Record::MISS;
        }
        let (o, d) = (ray.origin, ray.dir);
        let inv = d.map(|x| 1.0 / x);
        let mut best = Record::MISS;
        let mut far = ray.limit;
        let after = ray.start();
        // Each entry's distance in: passed over at its pop when the
        // nearest hit has come nearer than it.
        let mut stack: Vec<(u32, f32)> = vec![(0, 0.0)];
        while let Some((r, near)) = stack.pop() {
            if near > far {
                continue;
            }
            if r & wide::LEAF != 0 {
                let (first, count) = wide::leaf(r);
                self.leaf(first, count, o, d, after, &mut far, &mut best);
                continue;
            }
            let n = &self.wide[r as usize];
            let mut hit = [(0.0f32, wide::EMPTY); wide::WIDTH];
            let mut m = 0;
            for k in 0..wide::WIDTH {
                if n.child[k] == wide::EMPTY {
                    continue;
                }
                let (lo, hi) = n.child_box(k);
                let t = slab(&Node { lo, a: 0, hi, b: 0 }, o, d, inv, far);
                if t >= 0.0 {
                    hit[m] = (t, n.child[k]);
                    m += 1;
                }
            }
            // The farthest goes on first, so the nearest is walked first.
            hit[..m].sort_by(|a, b| b.0.total_cmp(&a.0));
            for &(t, c) in &hit[..m] {
                stack.push((c, t));
            }
            debug_assert!(stack.len() <= self.stack as usize, "{} of {}", stack.len(), self.stack);
        }
        best
    }
}

/// The box's entry distance along the ray, or -1 when it is missed or
/// beyond `far`. An axis the ray is parallel to keeps the box only when
/// the origin is within it (`bvh::slab`).
fn slab(n: &Node, o: V3, d: V3, inv: V3, far: f32) -> f32 {
    let (mut near, mut top) = (0.0f32, far);
    for k in 0..3 {
        if d[k] == 0.0 {
            if o[k] < n.lo[k] || o[k] > n.hi[k] {
                return -1.0;
            }
            continue;
        }
        let t0 = (n.lo[k] - o[k]) * inv[k];
        let t1 = (n.hi[k] - o[k]) * inv[k];
        near = near.max(t0.min(t1));
        top = top.min(t0.max(t1));
        if near > top {
            return -1.0;
        }
    }
    near
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rays;
    use crate::rooms;

    #[test]
    fn the_flat_walk_hits_what_the_bvh_hits() {
        let level = rooms::level([4, 3], 3, 11);
        let masks = Masks::new(&level.coverage);
        let bvh = Bvh::new(&level.tris);
        let scene = Scene::new(&level.tris, &bvh, &masks);
        let rays = rays::proof(&level.tris, 100_000, 5);
        let mut hits = 0;
        for r in &rays {
            let cpu = bvh.closest(&level.tris, &masks, r.origin, r.dir, r.limit);
            let flat = scene.closest(r).hit();
            assert_eq!(flat, cpu, "{r:?}");
            hits += cpu.is_some() as usize;
        }
        // Only the short rays (one in 16) may stop short of the shell.
        assert!(hits > rays.len() * 9 / 10, "{hits} of {} hit", rays.len());
    }

    #[test]
    fn a_leaf_carries_its_count_and_the_triangles_their_input_index() {
        let level = rooms::level([1, 1], 1, 3);
        let bvh = Bvh::new(&level.tris);
        let scene = Scene::new(&level.tris, &bvh, &Masks::new(&level.coverage));
        assert_eq!(scene.tris.len(), level.tris.len());
        let leaves: u32 = scene
            .nodes
            .iter()
            .filter(|n| n.b & LEAF != 0)
            .map(|n| n.b & !LEAF)
            .sum();
        assert_eq!(leaves as usize, level.tris.len());
        let mut seen: Vec<u32> = scene.tris.iter().map(|t| t.index).collect();
        seen.sort_unstable();
        assert!(seen.iter().copied().eq(0..level.tris.len() as u32));
        assert_eq!(
            scene.closest(&Ray::new([0.0; 3], [0.0; 3], 0.0)),
            Record::MISS
        );
    }

    /// A ray sent on past a hit (`Ray::after`) meets the next sheet at the
    /// distance from its own origin, and nothing past the last.
    #[test]
    fn a_ray_after_a_hit_meets_the_next_sheet() {
        let sheet = |z: f32| Tri {
            p: [[-5.0, -5.0, z], [5.0, -5.0, z], [0.0, 5.0, z]],
            uv: [[0.0; 2]; 3],
            material: 0,
            cluster: 0,
        };
        let tris = [sheet(1.0), sheet(2.5), sheet(4.0)];
        let bvh = Bvh::new(&tris);
        let scene = Scene::new(&tris, &bvh, &Masks::solid(1));
        let ray = Ray::new([0.1, 0.2, 0.0], [0.0, 0.0, 1.0], 100.0);
        assert_eq!(ray.start(), 0.0);
        let mut seen = Vec::new();
        let mut at = ray;
        while let Some(h) = scene.closest(&at).hit() {
            seen.push((h.tri, h.t));
            at = ray.after(h.t);
        }
        assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 2]);
        for (&(_, t), want) in seen.iter().zip([1.0, 2.5, 4.0]) {
            assert!((t - want).abs() < 1e-5, "{seen:?}");
        }
    }
}
