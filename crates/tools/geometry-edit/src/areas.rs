//! The BSP areas the Modeling tool and the viewport pick between
//! (docs/tools/mesh-edit/modeling.md, "Picking an area"): a structure BSP's
//! clusters and instanced geometry definitions with friendly names and
//! face counts, the triangles of each cluster to pick under a ray, and the
//! outline of an area on the screen. No UI.

use std::io::{Read, Seek};
use std::ops::Range;

use level_geo::WideSection;
use level_geo::store::StructureSections;
use map::{FourCC, Map, Tag, TagId};
use tags::geometry::RawSource;
use tags::structure::StructureRender;

use crate::target::{Target, TargetInfo, TargetKind};

pub type Vec3 = [f32; 3];

/// A tag's last path segment: `levels\multi\foundation\foundation_a` is
/// `foundation_a`.
pub fn short_name(tag_name: &str) -> &str {
    tag_name.rsplit(['\\', '/']).next().unwrap_or(tag_name)
}

/// What an area is called on its own: `Cluster 12`, `Instanced geometry 3`.
pub fn area_name(target: &Target) -> String {
    format!("{} {}", target.kind.label(), target.index)
}

/// The one-line chip of the area under the cursor: `Cluster 12 · BSP
/// foundation_a`.
pub fn chip(target: &Target, bsp_name: &str) -> String {
    format!("{} · BSP {}", area_name(target), short_name(bsp_name))
}

/// `340 faces`, `1 face`.
pub fn faces_label(faces: usize) -> String {
    format!("{faces} face{}", if faces == 1 { "" } else { "s" })
}

/// One pickable area in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaRow {
    pub target: Target,
    /// `Cluster 12`.
    pub name: String,
    /// `Cluster 12 · 340 faces`.
    pub label: String,
    pub faces: usize,
    pub local: bool,
}

/// One structure BSP with its areas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BspGroup {
    pub tag: TagId,
    /// The tag's name as the map has it.
    pub name: String,
    /// `BSP foundation_a`.
    pub label: String,
    pub clusters: Vec<AreaRow>,
    pub instances: Vec<AreaRow>,
}

impl BspGroup {
    pub fn faces(&self) -> usize {
        self.clusters.iter().chain(&self.instances).map(|r| r.faces).sum()
    }
}

/// The list's clusters and instanced definitions grouped by BSP, in the
/// order the list has them. Model sections and collision BSPs are not
/// areas of the level.
pub fn groups(list: &[TargetInfo]) -> Vec<BspGroup> {
    let mut out: Vec<BspGroup> = Vec::new();
    for info in list {
        let t = info.target;
        if !matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef) {
            continue;
        }
        let at = match out.iter().position(|g| g.tag == t.tag) {
            Some(at) => at,
            None => {
                out.push(BspGroup {
                    tag: t.tag,
                    name: info.tag_name.clone(),
                    label: format!("BSP {}", short_name(&info.tag_name)),
                    clusters: Vec::new(),
                    instances: Vec::new(),
                });
                out.len() - 1
            }
        };
        let name = area_name(&t);
        let row = AreaRow {
            target: t,
            label: format!("{name} · {}", faces_label(info.triangles)),
            name,
            faces: info.triangles,
            local: info.local,
        };
        match t.kind {
            TargetKind::Cluster => out[at].clusters.push(row),
            _ => out[at].instances.push(row),
        }
    }
    out
}

/// A cluster's triangles in the world, with its bounds: what a ray picks.
#[derive(Clone, Debug, PartialEq)]
pub struct AreaGeom {
    pub target: Target,
    pub min: Vec3,
    pub max: Vec3,
    pub tris: Vec<[Vec3; 3]>,
}

impl AreaGeom {
    pub fn new(target: Target, tris: Vec<[Vec3; 3]>) -> Self {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in tris.iter().flatten() {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        Self { target, min, max, tris }
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    pub fn center(&self) -> Vec3 {
        std::array::from_fn(|k| 0.5 * (self.min[k] + self.max[k]))
    }

    pub fn radius(&self) -> f32 {
        let d: [f32; 3] = std::array::from_fn(|k| self.max[k] - self.min[k]);
        0.5 * (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    /// Distance along the ray to the nearest triangle, either side.
    pub fn hit(&self, origin: Vec3, dir: Vec3) -> Option<f32> {
        if self.is_empty() || !ray_meets_box(origin, dir, self.min, self.max) {
            return None;
        }
        self.tris
            .iter()
            .filter_map(|t| ray_triangle(origin, dir, t))
            .min_by(f32::total_cmp)
    }
}

fn ray_meets_box(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> bool {
    let (mut near, mut far) = (0.0_f32, f32::INFINITY);
    for k in 0..3 {
        if dir[k].abs() < 1e-9 {
            if origin[k] < min[k] || origin[k] > max[k] {
                return false;
            }
            continue;
        }
        let (a, b) = ((min[k] - origin[k]) / dir[k], (max[k] - origin[k]) / dir[k]);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
        if near > far {
            return false;
        }
    }
    true
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Möller-Trumbore, both sides.
fn ray_triangle(origin: Vec3, dir: Vec3, t: &[Vec3; 3]) -> Option<f32> {
    let e1 = sub(t[1], t[0]);
    let e2 = sub(t[2], t[0]);
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(origin, t[0]);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(dir, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let d = dot(e2, q) * inv;
    (d > 0.0).then_some(d)
}

/// The area under the ray: the one whose triangle it meets first, and how
/// far along the ray that is.
pub fn pick_area(areas: &[AreaGeom], origin: Vec3, dir: Vec3) -> Option<(Target, f32)> {
    areas
        .iter()
        .filter_map(|a| a.hit(origin, dir).map(|d| (a.target, d)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The convex outline of screen points, counter-clockwise (monotone
/// chain). Fewer than three distinct points give those points.
pub fn convex_hull(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut p: Vec<[f32; 2]> = points
        .iter()
        .copied()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .collect();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let turn = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut hull: Vec<[f32; 2]> = Vec::new();
    let reversed: Vec<[f32; 2]> = p.iter().rev().copied().collect();
    for walk in [&p, &reversed] {
        let start = hull.len();
        for &q in walk {
            while hull.len() >= start + 2
                && turn(hull[hull.len() - 2], hull[hull.len() - 1], q) <= 0.0
            {
                hull.pop();
            }
            hull.push(q);
        }
        hull.pop();
    }
    hull
}

/// Every cluster of every structure BSP in the map with its triangles, to
/// pick under the cursor. A BSP or a cluster that does not read is
/// skipped.
pub fn read_areas<R: Read + Seek>(map: &mut Map<R>, raw: &mut dyn RawSource) -> Vec<AreaGeom> {
    let mut out = Vec::new();
    for bsp in structures(map) {
        if let Some(areas) = StructureAreas::open(map, raw, bsp) {
            out.extend(areas.read(raw, 0..areas.len()));
        }
    }
    out
}

/// The structure BSPs whose clusters [`read_areas`] reads, in order.
pub fn structures<R: Read + Seek>(map: &Map<R>) -> Vec<TagId> {
    let is_structure = |t: &&Tag| t.group == FourCC(*b"sbsp") && t.location.is_some();
    map.tags().iter().filter(is_structure).map(|t| t.id).collect()
}

/// One structure BSP, to read its clusters a few at a time.
pub struct StructureAreas {
    bsp: TagId,
    render: StructureRender,
    sections: StructureSections,
}

impl StructureAreas {
    /// `None` for one that does not read.
    pub fn open<R: Read + Seek>(map: &mut Map<R>, raw: &mut dyn RawSource, bsp: TagId) -> Option<Self> {
        let render = StructureRender::read(map, bsp).ok()?;
        // A wide twin's sections are in its `wgeo` tag
        // (docs/engine/wide-geometry.md, "What the guest keeps").
        let sections = StructureSections::read(map, raw, bsp).ok()?;
        Some(Self { bsp, render, sections })
    }

    /// How many clusters it has.
    pub fn len(&self) -> usize {
        self.render.clusters.len()
    }

    pub fn is_empty(&self) -> bool {
        self.render.clusters.is_empty()
    }

    /// Those of `clusters` that read and have triangles.
    pub fn read(&self, raw: &mut dyn RawSource, clusters: Range<usize>) -> Vec<AreaGeom> {
        let mut out = Vec::new();
        for (i, c) in self.render.clusters.iter().enumerate().take(clusters.end).skip(clusters.start) {
            let materials = Some(self.render.material_count as usize);
            let Ok(Some(section)) = self.sections.wide_cluster(i, &c.geometry, raw, materials) else {
                continue;
            };
            let geom = AreaGeom::new(Target::new(TargetKind::Cluster, self.bsp, i as u32), drawn_triangles(&section, None));
            if !geom.is_empty() {
                out.push(geom);
            }
        }
        out
    }
    /// The exact render triangles of a cluster or instanced-geometry placement.
    /// With no placement, a definition addresses all its occurrences in this BSP.
    /// `part` restricts the result to one material part, such as a water surface.
    pub fn surface(&self, raw: &mut dyn RawSource, target: Target, placement: Option<u16>, part: Option<u32>) -> Vec<[Vec3; 3]> {
        if target.tag != self.bsp {
            return Vec::new();
        }
        let index = target.index as usize;
        let materials = Some(self.render.material_count as usize);
        if target.kind == TargetKind::Cluster {
            return self.render.clusters.get(index)
                .and_then(|c| self.sections.wide_cluster(index, &c.geometry, raw, materials).ok().flatten())
                .map_or_else(Vec::new, |section| drawn_triangles(&section, part));
        }
        if target.kind != TargetKind::InstanceDef {
            return Vec::new();
        }
        let Some(section) = self.render.instance_definitions.get(index)
            .and_then(|d| self.sections.wide_definition(index, &d.geometry, raw, materials).ok().flatten())
        else {
            return Vec::new();
        };
        let tris = drawn_triangles(&section, part);
        self.render.instances.iter().enumerate()
            .filter(|(i, instance)| instance.definition as usize == index && placement.is_none_or(|p| usize::from(p) == *i))
            .flat_map(|(_, instance)| tris.iter().map(|tri| tri.map(|p| instance.transform(p))))
            .collect()
    }

}

fn drawn_triangles(section: &WideSection, part: Option<u32>) -> Vec<[Vec3; 3]> {
    let Ok(vertices) = section.vertices(None) else { return Vec::new() };
    section.parts.iter().enumerate()
        .filter(|(i, p)| p.is_drawn() && part.is_none_or(|part| part as usize == *i))
        .flat_map(|(_, p)| section.part_triangles(p).unwrap_or_default())
        .filter_map(|t| {
            let [a, b, c] = t.map(|i| vertices.positions.get(i as usize).copied());
            Some([a?, b?, c?])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(kind: TargetKind, bsp: u32, name: &str, index: u32, triangles: usize) -> TargetInfo {
        TargetInfo {
            target: Target::new(kind, TagId(bsp), index),
            tag_name: name.into(),
            vertices: triangles * 3,
            triangles,
            parts: 1,
            local: true,
        }
    }

    /// A 2 by 2 square at height `z`, from `x` to `x + 2`.
    fn floor(index: u32, x: f32, z: f32) -> AreaGeom {
        let (a, b, c, d) = ([x, 0.0, z], [x + 2.0, 0.0, z], [x + 2.0, 2.0, z], [x, 2.0, z]);
        AreaGeom::new(Target::new(TargetKind::Cluster, TagId(7), index), vec![[a, b, c], [a, c, d]])
    }

    #[test]
    fn names_say_what_and_where() {
        let t = Target::new(TargetKind::Cluster, TagId(1), 12);
        assert_eq!(area_name(&t), "Cluster 12");
        assert_eq!(chip(&t, "levels\\multi\\foundation\\foundation_a"), "Cluster 12 · BSP foundation_a");
        assert_eq!(chip(&t, "levels/test/b"), "Cluster 12 · BSP b");
        assert_eq!(chip(&t, "e1000004"), "Cluster 12 · BSP e1000004");
        assert_eq!(faces_label(1), "1 face");
        assert_eq!(faces_label(340), "340 faces");
    }

    #[test]
    fn the_list_groups_clusters_under_their_bsp_with_face_counts() {
        let list = vec![
            info(TargetKind::Cluster, 1, "levels\\a\\a", 0, 340),
            info(TargetKind::Cluster, 1, "levels\\a\\a", 1, 1),
            info(TargetKind::InstanceDef, 1, "levels\\a\\a", 0, 12),
            info(TargetKind::Cluster, 2, "levels\\b\\b", 0, 5),
            info(TargetKind::ModeSection, 9, "objects\\x", 0, 99),
            info(TargetKind::Coll, 10, "objects\\y", 0, 99),
        ];
        let g = groups(&list);
        assert_eq!(g.len(), 2, "model sections and collision are not areas");
        assert_eq!(g[0].label, "BSP a");
        assert_eq!(g[0].clusters[0].label, "Cluster 0 · 340 faces");
        assert_eq!(g[0].clusters[1].label, "Cluster 1 · 1 face");
        assert_eq!(g[0].instances[0].label, "Instanced geometry 0 · 12 faces");
        assert_eq!(g[0].faces(), 353);
        assert_eq!(g[1].clusters.len(), 1);
    }

    #[test]
    fn hover_picks_the_one_area_under_the_ray_and_the_nearer_of_two() {
        let areas = vec![floor(0, 0.0, 0.0), floor(1, 2.0, 0.0), floor(2, 0.0, 3.0)];
        let down = [0.0, 0.0, -1.0];
        // Over cluster 1 only.
        assert_eq!(pick_area(&areas, [3.5, 0.5, 9.0], down).map(|p| p.0.index), Some(1));
        // Over cluster 0 and the ceiling 3 above it: the ceiling is first.
        let (t, d) = pick_area(&areas, [1.5, 0.5, 9.0], down).unwrap();
        assert_eq!(t.index, 2);
        assert!((d - 6.0).abs() < 1e-4, "{d}");
        // From below the ceiling the floor is hit.
        assert_eq!(pick_area(&areas, [1.5, 0.5, 1.0], down).map(|p| p.0.index), Some(0));
        // Beside everything, or pointing away: nothing.
        assert_eq!(pick_area(&areas, [9.0, 9.0, 9.0], down), None);
        assert_eq!(pick_area(&areas, [1.5, 0.5, 9.0], [0.0, 0.0, 1.0]), None);
        assert_eq!(pick_area(&[], [0.0; 3], down), None);
    }

    #[test]
    fn the_outline_is_the_hull_of_the_projected_points() {
        let pts = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [2.0, 2.0], [2.0, 0.0]];
        let h = convex_hull(&pts);
        assert_eq!(h.len(), 4);
        for corner in [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]] {
            assert!(h.contains(&corner), "{corner:?}");
        }
        assert_eq!(convex_hull(&[[1.0, 1.0], [1.0, 1.0]]), vec![[1.0, 1.0]]);
    }

    #[test]
    fn an_area_knows_its_bounds() {
        let a = floor(0, 2.0, 1.0);
        assert_eq!((a.min, a.max), ([2.0, 0.0, 1.0], [4.0, 2.0, 1.0]));
        assert_eq!(a.center(), [3.0, 1.0, 1.0]);
    }
}
