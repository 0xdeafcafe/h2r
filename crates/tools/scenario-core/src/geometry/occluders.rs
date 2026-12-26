use std::ops::Range;

use super::{Bounds, Ray, Tri, Vec3, add, dot, scale, sub};

/// Opaque BSP triangles indexed by their bounds for two-sided sight tests.
pub struct Occluders<'a> {
    tris: &'a [Tri],
    entries: Vec<Entry>,
    root: Node,
}

struct Entry {
    index: usize,
    bounds: Bounds,
}

struct Node {
    bounds: Bounds,
    entries: Range<usize>,
    children: Option<Box<[Node; 2]>>,
}

impl Node {
    fn build(entries: &mut [Entry], start: usize) -> Self {
        let mut bounds = Bounds::EMPTY;
        let mut centers = Bounds::EMPTY;
        for entry in entries.iter() {
            bounds.add(entry.bounds.min);
            bounds.add(entry.bounds.max);
            centers.add(entry.bounds.center());
        }
        let range = start..start + entries.len();
        let children = (entries.len() > 8).then(|| {
            let span = sub(centers.max, centers.min);
            let axis = (0..3).max_by(|&a, &b| span[a].total_cmp(&span[b])).unwrap();
            let mid = entries.len() / 2;
            entries.select_nth_unstable_by(mid, |a, b| {
                (a.bounds.min[axis] + a.bounds.max[axis])
                    .total_cmp(&(b.bounds.min[axis] + b.bounds.max[axis]))
            });
            let (left, right) = entries.split_at_mut(mid);
            Box::new([Self::build(left, start), Self::build(right, start + mid)])
        });
        Self {
            bounds,
            entries: range,
            children,
        }
    }

    fn trace(
        &self,
        occluders: &Occluders<'_>,
        ray: &Ray,
        limit: &mut f32,
        visit: &mut impl FnMut(f32, &mut f32),
    ) {
        if !intersects(&self.bounds, ray, *limit) {
            return;
        }
        if let Some(children) = &self.children {
            for child in children.iter() {
                child.trace(occluders, ray, limit, visit);
            }
            return;
        }
        for entry in &occluders.entries[self.entries.clone()] {
            if intersects(&entry.bounds, ray, *limit)
                && let Some(hit) = ray.triangle(&occluders.tris[entry.index].p)
                && hit < *limit
            {
                visit(hit, limit);
            }
        }
    }
}

/// Clip the ray's segment to the three slabs of the box.
fn intersects(bounds: &Bounds, ray: &Ray, mut far: f32) -> bool {
    let mut near = 0.0f32;
    for axis in 0..3 {
        let origin = ray.origin[axis];
        let dir = ray.dir[axis];
        if dir == 0.0 {
            if !(bounds.min[axis]..=bounds.max[axis]).contains(&origin) {
                return false;
            }
            continue;
        }
        let a = (bounds.min[axis] - origin) / dir;
        let b = (bounds.max[axis] - origin) / dir;
        near = near.max(a.min(b));
        far = far.min(a.max(b));
        if near > far {
            return false;
        }
    }
    true
}

impl<'a> Occluders<'a> {
    pub fn new(tris: &'a [Tri]) -> Self {
        let mut entries: Vec<_> = tris
            .iter()
            .enumerate()
            .map(|(index, tri)| {
                let mut bounds = Bounds::EMPTY;
                tri.p.iter().for_each(|&p| bounds.add(p));
                // Keep the slab test conservative for rays along a face or edge.
                bounds.min = sub(bounds.min, [0.0001; 3]);
                bounds.max = add(bounds.max, [0.0001; 3]);
                Entry { index, bounds }
            })
            .collect();
        let root = Node::build(&mut entries, 0);
        Self {
            tris,
            entries,
            root,
        }
    }

    fn trace(&self, from: Vec3, to: Vec3, mut visit: impl FnMut(f32, &mut f32)) {
        let delta = sub(to, from);
        let mut len = dot(delta, delta).sqrt();
        if len <= 1e-6 || self.tris.is_empty() {
            return;
        }
        let ray = Ray {
            origin: from,
            dir: scale(delta, 1.0 / len),
        };
        self.root.trace(self, &ray, &mut len, &mut visit);
    }

    /// Unsorted distances to every face the segment crosses, from either side.
    pub fn hits(&self, from: Vec3, to: Vec3) -> Vec<f32> {
        let mut hits = Vec::new();
        self.trace(from, to, |hit, _| hits.push(hit));
        hits
    }

    /// Distance to the nearest face the segment crosses, from either side.
    pub fn first_hit(&self, from: Vec3, to: Vec3) -> Option<f32> {
        let mut nearest = None;
        self.trace(from, to, |hit, limit| {
            *limit = hit;
            nearest = Some(hit);
        });
        nearest
    }

    pub(super) fn has_room(&self, eye: Vec3, margin: f32) -> bool {
        (0..3).all(|axis| {
            let mut step = [0.0; 3];
            step[axis] = margin;
            self.first_hit(eye, add(eye, step)).is_none()
                && self.first_hit(eye, sub(eye, step)).is_none()
        })
    }
}
