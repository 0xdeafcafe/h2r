//! A piece's triangles.

use std::collections::HashMap;

/// A corner of a triangle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub at: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// Triangles in the order they are drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub points: Vec<Point>,
    pub triangles: Vec<[u32; 3]>,
}

fn less(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn long(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

impl Shape {
    pub fn corners(&self, triangle: [u32; 3]) -> [&Point; 3] {
        triangle.map(|i| &self.points[i as usize])
    }

    /// Its least and its most along each way; nothing for an empty one.
    pub fn bounds(&self) -> Option<[[f32; 3]; 2]> {
        let first = self.points.first()?.at;
        Some(self.points.iter().fold([first; 2], |[lo, hi], p| {
            [0, 1].map(|end| std::array::from_fn(|i| if end == 0 { lo[i].min(p.at[i]) } else { hi[i].max(p.at[i]) }))
        }))
    }

    /// Half way between its ends along each way.
    pub fn middle(&self) -> [f32; 3] {
        self.bounds().map_or([0.0; 3], |[lo, hi]| std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0))
    }

    pub fn moved(mut self, by: [f32; 3]) -> Shape {
        for p in &mut self.points {
            p.at = std::array::from_fn(|i| p.at[i] + by[i]);
        }
        self
    }

    /// The square units it covers.
    pub fn area(&self) -> f32 {
        self.triangles
            .iter()
            .map(|&t| {
                let [a, b, c] = self.corners(t).map(|p| p.at);
                long(cross(less(b, a), less(c, a))) / 2.0
            })
            .sum()
    }

    /// Some of its triangles, in the order given, with only their points.
    pub fn only(&self, triangles: impl IntoIterator<Item = [u32; 3]>) -> Shape {
        let mut out = Shape::default();
        let mut kept: HashMap<u32, u32> = HashMap::new();
        for t in triangles {
            out.triangles.push(t.map(|i| {
                *kept.entry(i).or_insert_with(|| {
                    out.points.push(self.points[i as usize]);
                    out.points.len() as u32 - 1
                })
            }));
        }
        out
    }

    /// The bits of it that touch nowhere, the largest first. Points at one
    /// place are one point, whatever is on them.
    pub fn bits(&self) -> Vec<Shape> {
        let mut same: HashMap<[u32; 3], usize> = HashMap::new();
        // `+ 0.0` makes one zero of two.
        let place: Vec<usize> = self
            .points
            .iter()
            .map(|p| {
                let next = same.len();
                *same.entry(p.at.map(|v| (v + 0.0).to_bits())).or_insert(next)
            })
            .collect();
        let mut up: Vec<usize> = (0..same.len()).collect();
        fn root(up: &mut [usize], mut i: usize) -> usize {
            while up[i] != i {
                up[i] = up[up[i]];
                i = up[i];
            }
            i
        }
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| root(&mut up, place[i as usize]));
            // The least leads, so the answer does not hang on the order.
            let least = a.min(b).min(c);
            for i in [a, b, c] {
                up[i] = least;
            }
        }
        let mut groups: Vec<Vec<[u32; 3]>> = Vec::new();
        let mut group_of: HashMap<usize, usize> = HashMap::new();
        for t in &self.triangles {
            let r = root(&mut up, place[t[0] as usize]);
            let g = *group_of.entry(r).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[g].push(*t);
        }
        let mut bits: Vec<Shape> = groups.into_iter().map(|g| self.only(g)).collect();
        // Stable: bits of one size stay in the order they are drawn.
        bits.sort_by(|a, b| b.area().total_cmp(&a.area()));
        bits
    }

    /// The triangles ordered from the furthest to the nearest to the eye at
    /// the origin, as something with no depth has to be drawn.
    pub fn sort_far_first(&mut self) {
        let far = |t: &[u32; 3]| {
            let [a, b, c] = self.corners(*t).map(|p| p.at);
            let mid: [f32; 3] = std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.0);
            dot(mid, mid)
        };
        let mut keyed: Vec<(f32, [u32; 3])> = self.triangles.iter().map(|t| (far(t), *t)).collect();
        keyed.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.triangles = keyed.into_iter().map(|k| k.1).collect();
    }

    /// How near its nearest surface is to the origin.
    pub fn nearest(&self) -> Option<f32> {
        self.triangles
            .iter()
            .map(|&t| {
                let [a, b, c] = self.corners(t).map(|p| p.at);
                nearest_on(a, b, c)
            })
            .reduce(f32::min)
    }
}

/// How far the nearest point of a triangle is from the origin.
fn nearest_on(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    let edge = |p: [f32; 3], q: [f32; 3]| {
        let along = less(q, p);
        let t = (-dot(p, along) / dot(along, along).max(1e-20)).clamp(0.0, 1.0);
        long(std::array::from_fn(|i| p[i] + along[i] * t))
    };
    let edges = edge(a, b).min(edge(b, c)).min(edge(c, a));
    let n = cross(less(b, a), less(c, a));
    let nn = dot(n, n);
    if nn <= 1e-20 {
        return edges;
    }
    // The foot of the origin on its plane, when that is inside.
    let foot = n.map(|v| v * dot(a, n) / nn);
    let inside = [(a, b), (b, c), (c, a)].into_iter().all(|(p, q)| dot(cross(less(q, p), less(foot, p)), n) >= 0.0);
    if inside { long(foot) } else { edges }
}

/// How far along `way` from the origin a triangle is, and its picture's
/// place there; from either side.
pub(crate) fn hit(corners: [&Point; 3], way: [f32; 3]) -> Option<(f32, [f32; 2])> {
    let [a, b, c] = corners.map(|p| p.at);
    let (ab, ac) = (less(b, a), less(c, a));
    let p = cross(way, ac);
    let det = dot(ab, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let from = a.map(|v| -v);
    let u = dot(from, p) / det;
    let q = cross(from, ab);
    let v = dot(way, q) / det;
    let t = dot(ac, q) / det;
    if u < 0.0 || v < 0.0 || u + v > 1.0 || t <= 0.0 {
        return None;
    }
    let w = 1.0 - u - v;
    let uv = [0, 1].map(|i| corners[0].uv[i] * w + corners[1].uv[i] * u + corners[2].uv[i] * v);
    Some((t, uv))
}
