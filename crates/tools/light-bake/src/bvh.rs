//! Closest-hit BVH over the level's render triangles. Two-sided: a hit
//! says which face it met, and the transport treats a back face as dark.
//! A material's cutout lets the ray through where it does not cover.
use super::{Cutout, Tri, V3, cross, dot, sub};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub tri: u32,
    pub t: f32,
    /// Barycentrics of `p[1]` and `p[2]`.
    pub uv: [f32; 2],
    /// The ray met the triangle's front (counter-clockwise) face.
    pub front: bool,
}

pub(crate) struct Node {
    pub(crate) lo: V3,
    pub(crate) hi: V3,
    /// Leaf: `count > 0`, triangles `first..first + count` of `order`.
    /// Inner: `count == 0`, children `first` and `second`.
    pub(crate) first: u32,
    pub(crate) second: u32,
    pub(crate) count: u32,
}

pub struct Bvh {
    nodes: Vec<Node>,
    order: Vec<u32>,
}

const LEAF: usize = 4;
/// The walk's stack: a median-split tree of 2^31 triangles is 30 levels.
const STACK: usize = 64;

impl Bvh {
    pub fn new(tris: &[Tri]) -> Self {
        let mut order: Vec<u32> = (0..tris.len() as u32).collect();
        let centroids: Vec<V3> = tris
            .iter()
            .map(|t| std::array::from_fn(|k| (t.p[0][k] + t.p[1][k] + t.p[2][k]) / 3.0))
            .collect();
        let mut nodes = Vec::new();
        if !tris.is_empty() {
            build(tris, &centroids, &mut order, 0, &mut nodes);
        }
        Self { nodes, order }
    }

    /// The nodes, root first, and the triangle order the leaves index:
    /// what [`crate::flat`] packs for the GPU.
    pub(crate) fn parts(&self) -> (&[Node], &[u32]) {
        (self.nodes.as_slice(), self.order.as_slice())
    }

    /// The nearest hit in `(0, limit)`, nearest first; ties keep the lower
    /// triangle index, so the answer does not depend on traversal order.
    pub fn closest(
        &self,
        tris: &[Tri],
        cutout: &dyn Cutout,
        origin: V3,
        dir: V3,
        limit: f32,
    ) -> Option<Hit> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv = dir.map(|d| if d == 0.0 { f32::INFINITY } else { 1.0 / d });
        let mut best: Option<Hit> = None;
        let mut far = limit;
        // The median split keeps the tree about log2(n / LEAF) deep, and the
        // walk holds one node a level and one more: no allocation a ray.
        let mut stack = [0u32; STACK];
        let mut sp = 1usize;
        while sp > 0 {
            sp -= 1;
            let id = stack[sp];
            let n = &self.nodes[id as usize];
            if slab(n, origin, inv, far).is_none() {
                continue;
            }
            if n.count > 0 {
                for &ti in &self.order[n.first as usize..(n.first + n.count) as usize] {
                    let tri = &tris[ti as usize];
                    let Some(h) = intersect(tri, ti, origin, dir, far) else {
                        continue;
                    };
                    let uv = std::array::from_fn(|k| {
                        tri.uv[0][k] * (1.0 - h.uv[0] - h.uv[1])
                            + tri.uv[1][k] * h.uv[0]
                            + tri.uv[2][k] * h.uv[1]
                    });
                    if !cutout.covers(tri.material, uv) {
                        continue;
                    }
                    let better = match best {
                        None => true,
                        Some(b) => h.t < b.t || (h.t == b.t && h.tri < b.tri),
                    };
                    if better {
                        far = h.t;
                        best = Some(h);
                    }
                }
            } else {
                let (a, b) = (n.first, n.second);
                let ta = slab(&self.nodes[a as usize], origin, inv, far);
                let tb = slab(&self.nodes[b as usize], origin, inv, far);
                // Push the farther first so the nearer is visited first.
                let mut push = |id: u32| {
                    stack[sp] = id;
                    sp += 1;
                };
                match (ta, tb) {
                    (Some(x), Some(y)) if x <= y => {
                        push(b);
                        push(a);
                    }
                    (Some(_), Some(_)) => {
                        push(a);
                        push(b);
                    }
                    (Some(_), None) => push(a),
                    (None, Some(_)) => push(b),
                    (None, None) => {}
                }
            }
        }
        best
    }
}

fn slab(n: &Node, o: V3, inv: V3, far: f32) -> Option<f32> {
    let (mut near, mut far) = (0.0f32, far);
    for k in 0..3 {
        if inv[k].is_infinite() {
            if o[k] < n.lo[k] || o[k] > n.hi[k] {
                return None;
            }
            continue;
        }
        let t0 = (n.lo[k] - o[k]) * inv[k];
        let t1 = (n.hi[k] - o[k]) * inv[k];
        near = near.max(t0.min(t1));
        far = far.min(t0.max(t1));
        if near > far {
            return None;
        }
    }
    Some(near)
}

/// Möller–Trumbore, both faces, `t` in `(0, far]`.
fn intersect(tri: &Tri, index: u32, o: V3, d: V3, far: f32) -> Option<Hit> {
    let [a, b, c] = tri.p;
    let e = sub(b, a);
    let f = sub(c, a);
    let p = cross(d, f);
    let det = dot(e, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(o, a);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e);
    let v = dot(d, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(f, q) * inv;
    if t <= 0.0 || t > far {
        return None;
    }
    // det = -d.(e x f): positive when the ray runs against the face's
    // normal, so it meets the front.
    Some(Hit {
        tri: index,
        t,
        uv: [u, v],
        front: det > 0.0,
    })
}

fn build(
    tris: &[Tri],
    centroids: &[V3],
    order: &mut [u32],
    start: u32,
    nodes: &mut Vec<Node>,
) -> u32 {
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for &i in order.iter() {
        for p in tris[i as usize].p {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    let id = nodes.len() as u32;
    nodes.push(Node {
        lo,
        hi,
        first: start,
        second: 0,
        count: order.len() as u32,
    });
    if order.len() > LEAF {
        let axis = (0..3)
            .max_by(|&i, &j| (hi[i] - lo[i]).total_cmp(&(hi[j] - lo[j])))
            .unwrap();
        let middle = order.len() / 2;
        order.select_nth_unstable_by(middle, |&a, &b| {
            centroids[a as usize][axis]
                .total_cmp(&centroids[b as usize][axis])
                .then(a.cmp(&b))
        });
        let (l, r) = order.split_at_mut(middle);
        let a = build(tris, centroids, l, start, nodes);
        let b = build(tris, centroids, r, start + middle as u32, nodes);
        let n = &mut nodes[id as usize];
        (n.first, n.second, n.count) = (a, b, 0);
    }
    id
}

#[cfg(test)]
mod tests {
    use super::super::{Solid, Tri};
    use super::*;

    fn quad(z: f32, flip: bool) -> [Tri; 2] {
        let (a, b, c, d) = ([0., 0., z], [1., 0., z], [1., 1., z], [0., 1., z]);
        let t = |p: [V3; 3]| Tri {
            p,
            uv: [[0.; 2]; 3],
            material: 0,
            cluster: 0,
        };
        if flip {
            [t([a, c, b]), t([a, d, c])]
        } else {
            [t([a, b, c]), t([a, c, d])]
        }
    }

    #[test]
    fn the_nearest_face_is_hit_and_its_side_is_known() {
        let mut tris = Vec::new();
        for z in [3.0, 1.0, 2.0] {
            tris.extend(quad(z, false));
        }
        for i in 0..40 {
            tris.extend(quad(10.0 + i as f32, false));
        }
        let bvh = Bvh::new(&tris);
        let up = bvh
            .closest(&tris, &Solid, [0.5, 0.25, 0.0], [0., 0., 1.], f32::INFINITY)
            .unwrap();
        assert!((up.t - 1.0).abs() < 1e-6);
        assert!(!up.front, "a ray going +z meets a +z-facing quad's back");
        let down = bvh
            .closest(
                &tris,
                &Solid,
                [0.5, 0.25, 1.5],
                [0., 0., -1.],
                f32::INFINITY,
            )
            .unwrap();
        assert!(down.front && (down.t - 0.5).abs() < 1e-6);
        assert!(
            bvh.closest(&tris, &Solid, [0.5, 0.25, 0.0], [0., 0., 1.], 0.5)
                .is_none()
        );
        assert!(
            bvh.closest(&tris, &Solid, [5.0, 5.0, 0.0], [0., 0., 1.], f32::INFINITY)
                .is_none()
        );
    }

    #[test]
    fn a_cutout_lets_rays_through() {
        struct Holes;
        impl Cutout for Holes {
            fn covers(&self, material: u32, _: [f32; 2]) -> bool {
                material != 1
            }
        }
        let mut tris = quad(1.0, false).to_vec();
        tris.iter_mut().for_each(|t| t.material = 1);
        tris.extend(quad(2.0, false));
        let bvh = Bvh::new(&tris);
        let h = bvh
            .closest(&tris, &Holes, [0.5, 0.25, 0.0], [0., 0., 1.], f32::INFINITY)
            .unwrap();
        assert!((h.t - 2.0).abs() < 1e-6);
    }
}
