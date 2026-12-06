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

/// The most triangles a leaf holds: the SAH makes a smaller one where
/// splitting is cheaper.
const LEAF: usize = 8;
/// Bins a node's centroids are cut into on each axis.
const BINS: usize = 16;
/// The cost of walking one node, against 1 for one triangle test.
const TRAVERSE: f32 = 1.0;
/// Depth past which the build splits at the median instead of by the SAH.
/// A median split halves the triangles, so what is left is at most
/// `log2(2^31 / LEAF)` = 28 levels deeper: no tree is over `MAX_DEPTH`.
const SAH_DEPTH: usize = 24;
/// The walk's stack: one node a level and one more. The CPU walks
/// ([`Bvh::closest`], `flat::Scene::closest`) and `trace.wgsl`'s `STACK`
/// agree on it.
pub(crate) const STACK: usize = 64;
/// The deepest a leaf gets (levels below the root).
pub(crate) const MAX_DEPTH: usize = SAH_DEPTH + 28;
const _: () = assert!(MAX_DEPTH + 2 <= STACK);
/// Subtrees at a depth under this are built on their own threads.
const SPAWN_DEPTH: usize = 3;

/// What a walk touched: the nodes it entered (their box was hit) and the
/// triangles it tested.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visits {
    pub nodes: u64,
    pub tris: u64,
}

/// Each triangle's box and centroid, by input index.
struct Prims {
    lo: Vec<V3>,
    hi: Vec<V3>,
    centroid: Vec<V3>,
}

impl Prims {
    fn new(tris: &[Tri]) -> Self {
        let mut p = Self {
            lo: Vec::with_capacity(tris.len()),
            hi: Vec::with_capacity(tris.len()),
            centroid: Vec::with_capacity(tris.len()),
        };
        for t in tris {
            p.lo.push(std::array::from_fn(|k| {
                t.p[0][k].min(t.p[1][k]).min(t.p[2][k])
            }));
            p.hi.push(std::array::from_fn(|k| {
                t.p[0][k].max(t.p[1][k]).max(t.p[2][k])
            }));
            p.centroid.push(std::array::from_fn(|k| {
                (t.p[0][k] + t.p[1][k] + t.p[2][k]) / 3.0
            }));
        }
        p
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Split {
    Sah,
    /// Test-only: the median of the longest axis, leaves of 4.
    #[cfg(test)]
    Median,
}

impl Bvh {
    /// A binned-SAH tree; the same input gives the same tree.
    pub fn new(tris: &[Tri]) -> Self {
        Self::with(tris, Split::Sah)
    }

    /// The median-split tree (leaves of 4) `new` replaced: the reference
    /// the tests count the SAH build against.
    #[cfg(test)]
    pub(crate) fn median(tris: &[Tri]) -> Self {
        Self::with(tris, Split::Median)
    }

    fn with(tris: &[Tri], mode: Split) -> Self {
        let mut order: Vec<u32> = (0..tris.len() as u32).collect();
        let nodes = if tris.is_empty() {
            Vec::new()
        } else {
            build(&Prims::new(tris), &mut order, 0, 0, mode)
        };
        Self { nodes, order }
    }

    /// Levels between the root and the deepest leaf.
    pub fn depth(&self) -> usize {
        // Preorder with children after parents: a pass from the root.
        let mut depth = vec![0usize; self.nodes.len()];
        let mut deepest = 0;
        for (i, n) in self.nodes.iter().enumerate() {
            deepest = deepest.max(depth[i]);
            if n.count == 0 {
                depth[n.first as usize] = depth[i] + 1;
                depth[n.second as usize] = depth[i] + 1;
            }
        }
        deepest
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
        self.walk::<false>(tris, cutout, origin, dir, limit, &mut Visits::default())
    }

    /// [`Self::closest`], adding what the walk touched to `visits`.
    pub fn closest_counted(
        &self,
        tris: &[Tri],
        cutout: &dyn Cutout,
        origin: V3,
        dir: V3,
        limit: f32,
        visits: &mut Visits,
    ) -> Option<Hit> {
        self.walk::<true>(tris, cutout, origin, dir, limit, visits)
    }

    fn walk<const COUNT: bool>(
        &self,
        tris: &[Tri],
        cutout: &dyn Cutout,
        origin: V3,
        dir: V3,
        limit: f32,
        visits: &mut Visits,
    ) -> Option<Hit> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv = dir.map(|d| if d == 0.0 { f32::INFINITY } else { 1.0 / d });
        let mut best: Option<Hit> = None;
        let mut far = limit;
        // The build caps the depth at `MAX_DEPTH`, and the walk holds one
        // node a level and one more: no allocation a ray.
        let mut stack = [0u32; STACK];
        let mut sp = 1usize;
        while sp > 0 {
            sp -= 1;
            let id = stack[sp];
            let n = &self.nodes[id as usize];
            if slab(n, origin, inv, far).is_none() {
                continue;
            }
            if COUNT {
                visits.nodes += 1;
            }
            if n.count > 0 {
                for &ti in &self.order[n.first as usize..(n.first + n.count) as usize] {
                    if COUNT {
                        visits.tris += 1;
                    }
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

fn area(lo: V3, hi: V3) -> f32 {
    let d: V3 = std::array::from_fn(|k| (hi[k] - lo[k]).max(0.0));
    2.0 * (d[0] * d[1] + d[1] * d[2] + d[2] * d[0])
}

fn grow(lo: &mut V3, hi: &mut V3, a: V3, b: V3) {
    for k in 0..3 {
        lo[k] = lo[k].min(a[k]);
        hi[k] = hi[k].max(b[k]);
    }
}

fn longest(lo: V3, hi: V3) -> usize {
    (0..3)
        .max_by(|&i, &j| (hi[i] - lo[i]).total_cmp(&(hi[j] - lo[j])))
        .unwrap()
}

/// The bin of centroid coordinate `c` on an axis that starts at `base`.
fn bin_of(c: f32, base: f32, scale: f32) -> usize {
    (((c - base) * scale) as usize).min(BINS - 1)
}

/// Puts the lower half of `order` by centroid on `axis` first (ties by
/// triangle index).
fn median_split(prims: &Prims, order: &mut [u32], axis: usize) {
    let middle = order.len() / 2;
    order.select_nth_unstable_by(middle, |&a, &b| {
        prims.centroid[a as usize][axis]
            .total_cmp(&prims.centroid[b as usize][axis])
            .then(a.cmp(&b))
    });
}

#[derive(Clone, Copy)]
struct Bin {
    count: u32,
    lo: V3,
    hi: V3,
}

const EMPTY: Bin = Bin {
    count: 0,
    lo: [f32::INFINITY; 3],
    hi: [f32::NEG_INFINITY; 3],
};

/// The cheapest of `BINS - 1` cuts on each axis by the surface area
/// heuristic, applied to `order` (what is before the returned index is the
/// left child). `None` when no cut pays (a leaf of up to `LEAF` is as
/// cheap) or the centroids coincide.
fn sah_split(
    prims: &Prims,
    order: &mut [u32],
    lo: V3,
    hi: V3,
    clo: V3,
    chi: V3,
) -> Option<usize> {
    let mut bins = [[EMPTY; BINS]; 3];
    let scale: V3 = std::array::from_fn(|k| {
        let e = chi[k] - clo[k];
        if e > 0.0 { BINS as f32 / e } else { 0.0 }
    });
    for &i in order.iter() {
        let c = prims.centroid[i as usize];
        for k in 0..3 {
            if scale[k] == 0.0 {
                continue;
            }
            let b = &mut bins[k][bin_of(c[k], clo[k], scale[k])];
            b.count += 1;
            grow(&mut b.lo, &mut b.hi, prims.lo[i as usize], prims.hi[i as usize]);
        }
    }
    let n = order.len();
    let whole = area(lo, hi).max(f32::MIN_POSITIVE);
    let mut best: Option<(f32, usize, usize)> = None;
    for k in 0..3 {
        if scale[k] == 0.0 {
            continue;
        }
        // Areas of everything right of each cut.
        let mut right = [0.0f32; BINS];
        let (mut l, mut h) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for j in (1..BINS).rev() {
            grow(&mut l, &mut h, bins[k][j].lo, bins[k][j].hi);
            right[j] = area(l, h);
        }
        let (mut l, mut h) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let mut left_n = 0u32;
        for j in 0..BINS - 1 {
            grow(&mut l, &mut h, bins[k][j].lo, bins[k][j].hi);
            left_n += bins[k][j].count;
            let right_n = n as u32 - left_n;
            if left_n == 0 || right_n == 0 {
                continue;
            }
            let cost = TRAVERSE
                + (area(l, h) * left_n as f32 + right[j + 1] * right_n as f32) / whole;
            if best.is_none_or(|(c, _, _)| cost < c) {
                best = Some((cost, k, j));
            }
        }
    }
    let (cost, axis, cut) = best?;
    if n <= LEAF && cost >= n as f32 {
        return None;
    }
    // Partition in place by the same bins the counts used.
    let (base, s) = (clo[axis], scale[axis]);
    let (mut i, mut j) = (0, n);
    while i < j {
        if bin_of(prims.centroid[order[i] as usize][axis], base, s) <= cut {
            i += 1;
        } else {
            j -= 1;
            order.swap(i, j);
        }
    }
    debug_assert!(i > 0 && i < n);
    Some(i)
}

/// The subtree over `order` (triangles `start..` of the whole order) as
/// its own nodes, root first; its inner nodes' children index from 0.
fn build(prims: &Prims, order: &mut [u32], start: u32, depth: usize, mode: Split) -> Vec<Node> {
    let n = order.len();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    let (mut clo, mut chi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for &i in order.iter() {
        grow(&mut lo, &mut hi, prims.lo[i as usize], prims.hi[i as usize]);
        let c = prims.centroid[i as usize];
        grow(&mut clo, &mut chi, c, c);
    }
    let leaf = || {
        vec![Node {
            lo,
            hi,
            first: start,
            second: 0,
            count: n as u32,
        }]
    };
    let middle = match mode {
        #[cfg(test)]
        Split::Median => {
            if n <= 4 {
                return leaf();
            }
            median_split(prims, order, longest(lo, hi));
            n / 2
        }
        Split::Sah if n <= 1 => return leaf(),
        Split::Sah if depth >= SAH_DEPTH => {
            if n <= LEAF {
                return leaf();
            }
            median_split(prims, order, longest(clo, chi));
            n / 2
        }
        Split::Sah => match sah_split(prims, order, lo, hi, clo, chi) {
            Some(m) => m,
            None if n <= LEAF => return leaf(),
            // Every centroid is one point: halve by index.
            None => {
                order.sort_unstable();
                n / 2
            }
        },
    };
    let (l, r) = order.split_at_mut(middle);
    let right_start = start + middle as u32;
    let (a, b) = if depth < SPAWN_DEPTH && n > 8192 {
        std::thread::scope(|s| {
            let h = s.spawn(|| build(prims, l, start, depth + 1, mode));
            let b = build(prims, r, right_start, depth + 1, mode);
            (h.join().expect("a build thread panicked"), b)
        })
    } else {
        (
            build(prims, l, start, depth + 1, mode),
            build(prims, r, right_start, depth + 1, mode),
        )
    };
    let (ao, bo) = (1u32, 1 + a.len() as u32);
    let mut nodes = Vec::with_capacity(1 + a.len() + b.len());
    nodes.push(Node {
        lo,
        hi,
        first: ao,
        second: bo,
        count: 0,
    });
    for (child, off) in [(a, ao), (b, bo)] {
        nodes.extend(child.into_iter().map(|mut c| {
            if c.count == 0 {
                c.first += off;
                c.second += off;
            }
            c
        }));
    }
    nodes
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
