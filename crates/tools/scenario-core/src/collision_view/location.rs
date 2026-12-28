//! Point location on the trees decoded with the level. Only nodes and
//! planes are needed after the surface rings have been taken.
use super::{Bsp, LevelCollision, Ray, Vec3};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Locations {
    pub(super) trees: Vec<(usize, Bsp, Vec<i16>)>,
    bounds: Vec<crate::geometry::Bounds>,
    solid: Vec<usize>,
    floors: HashMap<[i32; 2], Vec<usize>>,
    large: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    pub bsp: usize,
    pub cluster: Option<i16>,
    /// A single containing leaf with a real cluster. Only this is evidence
    /// for changing a placement that already has an explicit assignment.
    pub unique: bool,
}

fn cell(p: Vec3) -> [i32; 2] {
    [p[0], p[1]].map(|v| (v / 4.0).floor() as i32)
}

impl LevelCollision {
    pub(super) fn index_floors(&mut self) {
        self.index_floor_range(0..self.surfaces.len());
    }

    /// Bounds of every ring, including walls and placed instances. Fold
    /// these into the collision read so the UI only visits the BSP list.
    pub fn structure_bounds(&self, bsp: usize) -> Option<(Vec3, Vec3)> {
        let bounds = self.locations.bounds.get(bsp)?;
        (!bounds.is_empty()).then_some((bounds.min, bounds.max))
    }

    /// Most solid faces in any one structure, excluding instanced pieces.
    pub fn most_solid_faces(&self) -> usize {
        self.locations.solid.iter().copied().max().unwrap_or(0)
    }

    pub(super) fn index_floor_range(&mut self, range: std::ops::Range<usize>) {
        self.locations.bounds.resize(self.bsps.len(), crate::geometry::Bounds::EMPTY);
        self.locations.solid.resize(self.bsps.len(), 0);
        for i in range {
            let face = &self.surfaces[i];
            if let Some(bounds) = self.locations.bounds.get_mut(face.bsp) {
                for &p in &face.ring { bounds.add(p); }
                if face.instance.is_none() { self.locations.solid[face.bsp] += 1; }
            }
            if face.plane[2] <= 0.0 || face.ring.len() < 3 {
                continue;
            }
            let mut lo = cell(face.ring[0]);
            let mut hi = lo;
            for &p in &face.ring {
                let c = cell(p);
                for k in 0..2 {
                    lo[k] = lo[k].min(c[k]);
                    hi[k] = hi[k].max(c[k]);
                }
            }
            if (0..2).any(|k| hi[k].abs_diff(lo[k]) > 32) {
                self.locations.large.push(i);
                continue;
            }
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    self.locations.floors.entry([x, y]).or_default().push(i);
                }
            }
        }
    }

    pub fn cluster_in(&self, bsp: usize, p: Vec3) -> Option<i16> {
        let (_, tree, clusters) = self.locations.trees.iter().find(|t| t.0 == bsp)?;
        let cluster = *clusters.get(tree.leaf_at(p)? as usize)?;
        (cluster >= 0).then_some(cluster)
    }

    /// The leaf wins alone. Where structures overlap, compare only floors
    /// of the contenders. In solid or outside, look under the point in all
    /// structures. Equal floors keep the current structure, then map order.
    pub fn locate(&self, p: Vec3, current: Option<usize>) -> Option<Location> {
        if !p.into_iter().all(f32::is_finite) {
            return None;
        }
        let mut inside = self.locations.trees.iter().filter_map(|(i, tree, clusters)| {
            let cluster = *clusters.get(tree.leaf_at(p)? as usize)?;
            (cluster >= 0).then_some(*i)
        });
        let first = inside.next();
        let unique = first.is_some() && inside.next().is_none();
        let bsp = if unique {
            first?
        } else {
            let eligible = |i| first.is_none() || self.cluster_in(i, p).is_some();
            let ray = Ray { origin: [p[0], p[1], p[2] + 0.0001], dir: [0., 0., -1.] };
            self.locations.floors.get(&cell(p)).into_iter().flatten().chain(&self.locations.large)
                .filter_map(|&i| {
                    let s = self.surfaces.get(i)?;
                    if !eligible(s.bsp) { return None; }
                    let d = (1..s.ring.len()-1)
                        .filter_map(|j| ray.triangle(&[s.ring[0], s.ring[j], s.ring[j+1]]))
                        .min_by(f32::total_cmp)?;
                    Some((d, Some(s.bsp) != current, s.bsp))
                })
                .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
                .map(|hit| hit.2)
                .or_else(|| current.filter(|&i| i < self.bsps.len() && eligible(i)))
                .or(first)?
        };
        Some(Location { bsp, cluster: self.cluster_in(bsp, p), unique })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::collision::{Child, Node3d, Plane};
    use map::TagId;

    #[test]
    fn leaves_overlaps_floors_and_the_border() {
        let mut level = LevelCollision { bsps: vec![TagId(1), TagId(2)], ..Default::default() };
        for i in 0..2 {
            let plane = Plane([if i == 0 { -1. } else { 1. }, 0., 0., if i == 0 { -6. } else { 4. }]);
            let tree = Bsp {
                nodes: vec![Node3d { plane: 0, back: Child::Leaf(0), front: Child::Leaf(1) }],
                planes: vec![plane], ..Default::default()
            };
            level.locations.trees.push((i, tree, vec![-1, 7]));
            let room = crate::fixture::collision_room([0., 0., i as f32]);
            level.surfaces.extend(super::super::surfaces_of(i, &room));
        }
        level.index_floors();
        let at = |x, y, z, current| level.locate([x, y, z], Some(current)).unwrap();
        assert_eq!(at(3.99, 5., 3., 1), Location { bsp: 0, cluster: Some(7), unique: true });
        assert_eq!(at(4., 5., 3., 0).bsp, 1);
        assert_eq!(at(5., 5., 0.5, 1).bsp, 0);
        assert_eq!(at(5., 20., 3., 1).bsp, 1);
        assert_eq!(at(5., 20., 3., 0).bsp, 0);
        assert_eq!(at(6.01, 20., 3., 0).bsp, 1);
        level.locations.trees.clear();
        assert_eq!(level.locate([5., 5., 2.], None).unwrap().bsp, 1);
        assert_eq!(level.locate([5., 20., 2.], None), None);
    }
}
