//! How much sky each cluster sees, measured from the level's own geometry
//! (docs/engine/native-render/lighting/dynamic-cluster-light.md, "Openness"):
//! points on a cluster's surfaces cast a fixed set of rays over the upper
//! hemisphere against every opaque triangle the world draws, and the share
//! that escape is the cluster's openness. No lightmap and no tag flag: a
//! retail BSP gives almost every cluster a sky selector, interiors too, so
//! the selector cannot tell a room from a courtyard.
//!
//! | Step | Cost |
//! |---|---|
//! | A binary BVH over the drawn triangles (median split, 4 a leaf) | ~n log n, once a load |
//! | [`POINTS`] area-spread points a cluster, [`DIRECTIONS`] rays each, any hit ends a ray | ~100k rays on the biggest BSP, split over the cores |

use crate::world::{Owner, World};

/// Points a cluster casts from, spread by area over its triangles.
pub const POINTS: usize = 48;
/// Rays a point casts, cosine-spread over the upper hemisphere.
pub const DIRECTIONS: usize = 16;
/// How far a point is lifted off its triangle before casting (world units).
const LIFT: f32 = 0.05;
const LEAF: usize = 4;

#[derive(Clone, Copy)]
struct Node {
    min: [f32; 3],
    max: [f32; 3],
    /// A leaf's first triangle, or an inner node's right child.
    at: u32,
    /// A leaf's triangle count; 0 for an inner node (left child is next).
    count: u32,
}

/// A ray's nearest hit ([`Occluders::nearest`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The distance along the ray (its direction unit).
    pub distance: f32,
    /// The triangle's tag.
    pub tag: u32,
    /// The triangle's unit normal by its winding.
    pub normal: [f32; 3],
}

/// A bounding volume hierarchy over triangles, for occlusion rays. Each
/// triangle carries a tag (its owner's index, say) a query can skip or ask
/// for.
pub struct Occluders {
    tris: Vec<([[f32; 3]; 3], u32)>,
    nodes: Vec<Node>,
}

impl Occluders {
    /// The triangles held, in no set order.
    pub fn triangles(&self) -> impl Iterator<Item = &[[f32; 3]; 3]> {
        self.tris.iter().map(|(t, _)| t)
    }
}

fn bounds(tris: &[([[f32; 3]; 3], u32)]) -> ([f32; 3], [f32; 3]) {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for (t, _) in tris {
        for v in t {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
    }
    (lo, hi)
}

impl Occluders {
    /// The hierarchy over `tris` (non-finite ones dropped), all tagged 0.
    pub fn new(tris: Vec<[[f32; 3]; 3]>) -> Self {
        Self::tagged(tris.into_iter().map(|t| (t, 0)).collect())
    }

    /// The hierarchy over tagged triangles (non-finite ones dropped).
    pub fn tagged(mut tris: Vec<([[f32; 3]; 3], u32)>) -> Self {
        tris.retain(|(t, _)| t.iter().flatten().all(|v| v.is_finite()));
        let mut nodes = Vec::with_capacity(tris.len() / 2 + 1);
        if !tris.is_empty() {
            let n = tris.len();
            Self::build(&mut tris, &mut nodes, 0, n);
        }
        Self { tris, nodes }
    }

    fn build(tris: &mut [([[f32; 3]; 3], u32)], nodes: &mut Vec<Node>, first: usize, end: usize) -> usize {
        let (min, max) = bounds(&tris[first..end]);
        let me = nodes.len();
        nodes.push(Node { min, max, at: first as u32, count: (end - first) as u32 });
        if end - first <= LEAF {
            return me;
        }
        let axis = (0..3).max_by(|&a, &b| (max[a] - min[a]).total_cmp(&(max[b] - min[b]))).unwrap_or(0);
        let mid = first + (end - first) / 2;
        let c = |(t, _): &([[f32; 3]; 3], u32)| t[0][axis] + t[1][axis] + t[2][axis];
        tris[first..end].select_nth_unstable_by(mid - first, |a, b| c(a).total_cmp(&c(b)));
        Self::build(tris, nodes, first, mid);
        let right = Self::build(tris, nodes, mid, end);
        nodes[me].at = right as u32;
        nodes[me].count = 0;
        me
    }

    /// Whether a ray from `origin` along `dir` meets any triangle.
    pub fn blocked(&self, origin: [f32; 3], dir: [f32; 3]) -> bool {
        self.walk(origin, dir, &|_| true, true).is_some()
    }

    /// Whether the ray meets any triangle whose tag `keep` accepts.
    pub fn blocked_by(&self, origin: [f32; 3], dir: [f32; 3], keep: &dyn Fn(u32) -> bool) -> bool {
        self.walk(origin, dir, keep, true).is_some()
    }

    /// The tag of the nearest triangle the ray meets among those `keep`
    /// accepts.
    pub fn first(&self, origin: [f32; 3], dir: [f32; 3], keep: &dyn Fn(u32) -> bool) -> Option<u32> {
        self.walk(origin, dir, keep, false).map(|(_, tag, _)| tag)
    }

    /// The nearest triangle the ray meets, with its tag, distance and unit
    /// geometric normal (the winding's side: `cross(v1 - v0, v2 - v0)`);
    /// `None` for a miss. The probe volume tells a back face by
    /// `dot(normal, dir) > 0`.
    pub fn nearest(&self, origin: [f32; 3], dir: [f32; 3]) -> Option<Hit> {
        let (distance, tag, at) = self.walk(origin, dir, &|_| true, false)?;
        let t = self.tris[at].0;
        let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let normal = if len > 0.0 && len.is_finite() { n.map(|v| v / len) } else { [0.0, 0.0, 1.0] };
        Some(Hit { distance, tag, normal })
    }

    /// The nearest hit (`any`: the first found) as (distance, tag, triangle).
    fn walk(&self, origin: [f32; 3], dir: [f32; 3], keep: &dyn Fn(u32) -> bool, any: bool) -> Option<(f32, u32, usize)> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv = dir.map(|d| if d.abs() > 1e-12 { 1.0 / d } else { f32::INFINITY.copysign(d) });
        let mut best: Option<(f32, u32, usize)> = None;
        let mut stack = [0u32; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let at = stack[top] as usize;
            let node = self.nodes[at];
            if !slab(origin, inv, node.min, node.max, best.map_or(f32::INFINITY, |b| b.0)) {
                continue;
            }
            if node.count > 0 {
                for (i, (t, tag)) in self.tris[node.at as usize..(node.at + node.count) as usize].iter().enumerate() {
                    if !keep(*tag) {
                        continue;
                    }
                    if let Some(d) = crate::world_pick::ray_triangle(origin, dir, *t).filter(|d| *d > 1e-4)
                        && best.is_none_or(|b| d < b.0)
                    {
                        best = Some((d, *tag, node.at as usize + i));
                        if any {
                            return best;
                        }
                    }
                }
            } else if top + 2 <= stack.len() {
                // The left subtree is laid out right after its node.
                stack[top] = node.at;
                stack[top + 1] = at as u32 + 1;
                top += 2;
            }
        }
        best
    }
}

fn slab(o: [f32; 3], inv: [f32; 3], min: [f32; 3], max: [f32; 3], far: f32) -> bool {
    let mut t0 = 0.0f32;
    let mut t1 = far;
    for k in 0..3 {
        // A parallel ray on either face stays inside the closed slab.
        // Sorting the products first would compare 0 * infinity (NaN).
        if inv[k].is_infinite() {
            if o[k] < min[k] || o[k] > max[k] {
                return false;
            }
            continue;
        }
        let a = (min[k] - o[k]) * inv[k];
        let b = (max[k] - o[k]) * inv[k];
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// [`DIRECTIONS`] unit vectors, cosine-spread over the hemisphere about +z
/// (a Fibonacci spiral on the disc, lifted): fixed, so a load is repeatable.
pub fn directions() -> [[f32; 3]; DIRECTIONS] {
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    std::array::from_fn(|i| {
        let r = ((i as f32 + 0.5) / DIRECTIONS as f32).sqrt();
        let a = golden * i as f32;
        let z = (1.0 - r * r).max(0.0).sqrt();
        [r * a.cos(), r * a.sin(), z]
    })
}

pub(crate) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The world's opaque drawn triangles (clusters' and placements'), and each
/// cluster's own, with the vertex normal's side for lifting.
fn triangles(world: &World) -> (Vec<[[f32; 3]; 3]>, Vec<Vec<([[f32; 3]; 3], [f32; 3])>>) {
    let mut all = Vec::new();
    let mut per: Vec<Vec<([[f32; 3]; 3], [f32; 3])>> = Vec::new();
    for d in &world.draws {
        let first = d.first_index as usize;
        let Some(idx) = world.indices.get(first..first + d.index_count as usize) else { continue };
        for t in idx.chunks_exact(3) {
            let Some(v) = t.iter().map(|&i| world.vertices.get(i as usize)).collect::<Option<Vec<_>>>() else { continue };
            let tri = [v[0].position, v[1].position, v[2].position];
            all.push(tri);
            if let Owner::Cluster(c) = d.owner
                && c < crate::cluster_light::OUTDOOR
            {
                let c = c as usize;
                if per.len() <= c {
                    per.resize_with(c + 1, Vec::new);
                }
                let n: [f32; 3] = std::array::from_fn(|k| v[0].normal[k] + v[1].normal[k] + v[2].normal[k]);
                per[c].push((tri, n));
            }
        }
    }
    (all, per)
}

/// The points a cluster casts from: [`POINTS`] spread over its triangles by
/// area (stratified on the cumulative area), each lifted off its face on
/// the vertex normals' side.
fn points(tris: &[([[f32; 3]; 3], [f32; 3])]) -> Vec<[f32; 3]> {
    let area = |t: &[[f32; 3]; 3]| {
        let c = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        0.5 * (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt()
    };
    let areas: Vec<f32> = tris.iter().map(|(t, _)| area(t)).map(|a| if a.is_finite() { a } else { 0.0 }).collect();
    let total: f32 = areas.iter().sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(POINTS);
    let (mut i, mut acc) = (0usize, 0.0f32);
    for s in 0..POINTS {
        let goal = (s as f32 + 0.5) / POINTS as f32 * total;
        while i + 1 < areas.len() && acc + areas[i] < goal {
            acc += areas[i];
            i += 1;
        }
        let (t, vn) = tris[i];
        // A spread of barycentric spots, so two points on one big face differ.
        let (u, v) = (((s * 7 + 3) % 11) as f32 / 11.0, ((s * 5 + 1) % 13) as f32 / 13.0);
        let (u, v) = if u + v > 1.0 { (1.0 - u, 1.0 - v) } else { (u, v) };
        let p: [f32; 3] = std::array::from_fn(|k| t[0][k] + (t[1][k] - t[0][k]) * u + (t[2][k] - t[0][k]) * v);
        let mut n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        if n[0] * vn[0] + n[1] * vn[1] + n[2] * vn[2] < 0.0 {
            n = n.map(|x| -x);
        }
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 0.0 && len.is_finite() {
            out.push(std::array::from_fn(|k| p[k] + n[k] / len * LIFT));
        }
    }
    out
}

/// The level's opaque drawn triangles as occluders, for rays cast after
/// the load: the light of ground built on the level (`game::built_light`).
/// `None` for a level that draws no opaque triangle.
pub fn occluders(world: &World) -> Option<Occluders> {
    let all = triangles(world).0;
    (!all.is_empty()).then(|| Occluders::new(all))
}

/// Each cluster's share of rays that reach the sky, 0 (shut) to 1 (open),
/// for clusters `0..count`; `None` for one with no drawn triangle.
pub fn measure(world: &World, count: usize) -> Vec<Option<f32>> {
    let (all, per) = triangles(world);
    let occ = Occluders::new(all);
    let dirs = directions();
    let jobs: Vec<Vec<[f32; 3]>> = (0..count).map(|c| per.get(c).map(|t| points(t)).unwrap_or_default()).collect();
    let one = |pts: &Vec<[f32; 3]>| -> Option<f32> {
        if pts.is_empty() {
            return None;
        }
        let open = pts.iter().map(|p| dirs.iter().filter(|d| !occ.blocked(*p, **d)).count()).sum::<usize>();
        Some(open as f32 / (pts.len() * DIRECTIONS) as f32)
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
    let chunk = count.div_ceil(threads).max(1);
    // One thread is the caller's: the browser has no other, and std's
    // spawn panics there (docs/apps/web-runtime/wasm32-port.md).
    if threads == 1 || cfg!(target_arch = "wasm32") {
        return jobs.iter().map(one).collect();
    }
    std::thread::scope(|s| {
        let handles: Vec<_> = jobs.chunks(chunk).map(|part| s.spawn(|| part.iter().map(one).collect::<Vec<_>>())).collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(z: f32, half: f32) -> [[[f32; 3]; 3]; 2] {
        [
            [[-half, -half, z], [half, -half, z], [half, half, z]],
            [[-half, -half, z], [half, half, z], [-half, half, z]],
        ]
    }

    #[test]
    fn parallel_rays_hit_both_bounds_and_miss_one_ulp_outside() {
        let roof = Occluders::new(quad(2., 1.).to_vec());
        let (min, max) = ([-1., -1., 2.], [1., 1., 2.]);
        for side in [-1., 1.] {
            for dx in [0.0f32, -0.0] {
                let inv = [dx.recip(), f32::INFINITY, 1.];
                let edge = [side, 0., 0.];
                let outside = [side * (1. + f32::EPSILON), 0., 0.];
                assert!(slab(edge, inv, min, max, 2.));
                assert!(!slab(outside, inv, min, max, f32::INFINITY));
                assert!(roof.blocked(edge, [dx, 0., 1.]));
                assert!(!roof.blocked(outside, [dx, 0., 1.]));
            }
        }
    }

    #[test]
    fn oblique_slab_rays_respect_direction_and_nearest_distance() {
        let (min, max) = ([-1., -1., 2.], [1., 1., 2.]);
        for side in [-1., 1.] {
            let origin = [2. * side, 0., 0.];
            let inward = [-side, 4., 1.];
            assert!(slab(origin, inward, min, max, 2.));
            assert!(!slab(origin, inward, min, max, 1.99));
            assert!(!slab(origin, [side, 4., 1.], min, max, f32::INFINITY));
        }
    }

    #[test]
    fn a_roof_blocks_the_sky_and_an_open_floor_sees_it() {
        let roof = Occluders::new(quad(3.0, 100.0).to_vec());
        let dirs = directions();
        let blocked = dirs.iter().filter(|d| roof.blocked([0.0, 0.0, 0.0], **d)).count();
        assert_eq!(blocked, DIRECTIONS, "a wide roof overhead blocks every upward ray");
        assert_eq!(dirs.iter().filter(|d| roof.blocked([0.0, 0.0, 4.0], **d)).count(), 0, "above the roof all escape");
        let small = Occluders::new(quad(3.0, 1.5).to_vec());
        let some = dirs.iter().filter(|d| small.blocked([0.0, 0.0, 0.0], **d)).count();
        assert!(some > 0 && some < DIRECTIONS, "a small canopy blocks some ({some})");
    }

    #[test]
    fn the_nearest_hit_names_the_tag_distance_and_the_windings_normal() {
        let mut tris = quad(3.0, 10.0).iter().map(|t| (*t, 7)).collect::<Vec<_>>();
        tris.extend(quad(5.0, 10.0).iter().map(|t| (*t, 9)));
        let occ = Occluders::tagged(tris);
        let hit = occ.nearest([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(hit.tag, 7);
        assert!((hit.distance - 3.0).abs() < 1e-4);
        assert!((hit.normal[2] - 1.0).abs() < 1e-5, "{:?}", hit.normal);
        assert!(occ.nearest([0.0, 0.0, 6.0], [0.0, 0.0, 1.0]).is_none());
        let down = occ.nearest([0.0, 0.0, 4.0], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!((down.tag, down.normal[2] > 0.0), (7, true), "a back face still reports the winding's normal");
    }

    #[test]
    fn the_directions_are_unit_and_upward() {
        for d in directions() {
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            assert!((l - 1.0).abs() < 1e-4 && d[2] > 0.0, "{d:?}");
        }
    }

    #[test]
    fn many_triangles_build_and_answer_like_a_scan() {
        let mut tris = Vec::new();
        for i in 0..200 {
            let x = (i % 20) as f32 * 2.0 - 20.0;
            let y = (i / 20) as f32 * 2.0 - 10.0;
            let z = 1.0 + (i % 7) as f32;
            tris.push([[x, y, z], [x + 1.0, y, z], [x, y + 1.0, z]]);
        }
        let occ = Occluders::new(tris.clone());
        for (o, d) in [([0.2, 0.2, 0.0], [0.0, 0.0, 1.0]), ([-19.8, -9.8, 0.0], [0.0, 0.0, 1.0]), ([0.5, 0.5, 0.0], [0.3, 0.2, 0.93])] {
            let scan = tris.iter().any(|t| crate::world_pick::ray_triangle(o, d, *t).is_some_and(|h| h > 1e-4));
            assert_eq!(occ.blocked(o, d), scan, "{o:?} {d:?}");
        }
    }
}
