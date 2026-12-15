//! A ray against the drawn world (`render.pick`,
//! docs/extensions/agent/agent-api-render-checks.md, "render.pick"): the
//! triangles of [`World`]'s opaque and transparent parts, in world space,
//! as the native passes draw them. The answer is the nearest hit of each
//! part, so it names a cluster or placement, a part and its material: what
//! `render.toggle structure.*` switches. Both faces count; the pick answers
//! what is on screen, not what blocks a bullet.

use crate::world::{Aabb, Owner, World};

/// The nearest hit of one part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldHit {
    pub owner: Owner,
    /// The part's index in its section.
    pub part: u32,
    /// Index into the BSP's materials, `u16::MAX` none.
    pub material: u16,
    /// The part is a transparent (kind 4) one.
    pub transparent: bool,
    /// The triangle's index in the part.
    pub triangle: u32,
    /// Along the ray, in units of the (unit) direction.
    pub distance: f32,
    pub point: [f32; 3],
    /// The point's barycentrics in the triangle, weights of its vertices
    /// in `vertices` order (they sum to 1).
    pub bary: [f32; 3],
    /// The triangle's three vertex indices in its section's vertex
    /// stream (the `sbsp` section's, as the owner's section holds them).
    pub vertices: [u32; 3],
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The distance along `dir` at which the ray meets the triangle, both
/// faces (Moller and Trumbore); `None` for a miss or a hit behind
/// `origin`.
pub fn ray_triangle(origin: [f32; 3], dir: [f32; 3], tri: [[f32; 3]; 3]) -> Option<f32> {
    ray_triangle_uv(origin, dir, tri).map(|(d, ..)| d)
}

/// [`ray_triangle`] with the hit's `(u, v)`: the weights of the second and
/// third vertex (the first's is `1 - u - v`).
pub fn ray_triangle_uv(
    origin: [f32; 3],
    dir: [f32; 3],
    tri: [[f32; 3]; 3],
) -> Option<(f32, f32, f32)> {
    let (e1, e2) = (sub(tri[1], tri[0]), sub(tri[2], tri[0]));
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let t = sub(origin, tri[0]);
    let u = dot(t, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(t, e1);
    let v = dot(dir, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let d = dot(e2, q) * inv;
    (d >= 0.0).then_some((d, u, v))
}

/// Whether the ray meets the box within `max` (the slab test).
pub fn ray_box(origin: [f32; 3], dir: [f32; 3], b: &Aabb, max: f32) -> bool {
    if b.is_empty() {
        return false;
    }
    let (mut near, mut far) = (0.0f32, max);
    for k in 0..3 {
        if dir[k].abs() < 1e-12 {
            if origin[k] < b.min[k] || origin[k] > b.max[k] {
                return false;
            }
            continue;
        }
        let (a, c) = (
            (b.min[k] - origin[k]) / dir[k],
            (b.max[k] - origin[k]) / dir[k],
        );
        near = near.max(a.min(c));
        far = far.min(a.max(c));
        if near > far {
            return false;
        }
    }
    true
}

/// The distance along `dir` at which the ray first meets the sphere, or
/// the far side when `origin` is inside it; `None` for a miss.
pub fn ray_sphere(origin: [f32; 3], dir: [f32; 3], centre: [f32; 3], radius: f32) -> Option<f32> {
    let oc = sub(origin, centre);
    let b = dot(oc, dir);
    let c = dot(oc, oc) - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 || !disc.is_finite() {
        return None;
    }
    let s = disc.sqrt();
    let near = -b - s;
    let far = -b + s;
    if near >= 0.0 {
        Some(near)
    } else if far >= 0.0 {
        Some(far)
    } else {
        None
    }
}

/// The nearest hit in each part the ray meets within `max`, nearest first.
/// `dir` is a unit vector.
pub fn pick(world: &World, origin: [f32; 3], dir: [f32; 3], max: f32) -> Vec<WorldHit> {
    pick_where(world, origin, dir, max, |_, _, _| true)
}

/// [`pick`] over the parts `keep(owner, part, transparent)` accepts, with
/// the same triangle test (`render.pick`'s `transparents`).
pub fn pick_where(
    world: &World,
    origin: [f32; 3],
    dir: [f32; 3],
    max: f32,
    keep: impl Fn(Owner, u32, bool) -> bool,
) -> Vec<WorldHit> {
    let mut hits = Vec::new();
    let parts = world
        .draws
        .iter()
        .map(|d| {
            (
                d.owner,
                d.part,
                d.material,
                false,
                d.first_index,
                d.index_count,
                &d.bounds,
            )
        })
        .chain(world.transparents.iter().map(|t| {
            (
                t.owner,
                t.part,
                t.material,
                true,
                t.first_index,
                t.index_count,
                &t.bounds,
            )
        }));
    for (owner, part, material, transparent, first, count, bounds) in parts {
        if !keep(owner, part, transparent) || !ray_box(origin, dir, bounds, max) {
            continue;
        }
        let Some(indices) = world.indices.get(first as usize..(first + count) as usize) else {
            continue;
        };
        let mut best: Option<(u32, f32, [f32; 2], [u32; 3])> = None;
        for (n, tri) in indices.chunks_exact(3).enumerate() {
            let at = |i: u32| world.vertices.get(i as usize).map(|v| v.position);
            let (Some(a), Some(b), Some(c)) = (at(tri[0]), at(tri[1]), at(tri[2])) else {
                continue;
            };
            if let Some((d, u, v)) =
                ray_triangle_uv(origin, dir, [a, b, c]).filter(|(d, ..)| *d <= max)
                && best.is_none_or(|(_, e, ..)| d < e)
            {
                best = Some((n as u32, d, [u, v], [tri[0], tri[1], tri[2]]));
            }
        }
        if let Some((triangle, distance, [u, v], global)) = best {
            let first = world.section(owner).map_or(0, |s| s.first_vertex);
            let vertices = global.map(|i| i.saturating_sub(first));
            let point = [0, 1, 2].map(|k| origin[k] + dir[k] * distance);
            hits.push(WorldHit {
                owner,
                part,
                material,
                transparent,
                triangle,
                distance,
                point,
                bary: [1.0 - u - v, u, v],
                vertices,
            });
        }
    }
    hits.sort_by(|a, b| {
        a.distance
            .total_cmp(&b.distance)
            .then(a.owner.cmp(&b.owner))
            .then(a.part.cmp(&b.part))
    });
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};

    /// A square of side 2 at `x`, in the y-z plane, centred on the x axis.
    fn wall(x: f32, parts: Vec<PartInput>) -> SectionInput {
        SectionInput {
            positions: vec![
                [x, -1.0, -1.0],
                [x, 1.0, -1.0],
                [x, 1.0, 1.0],
                [x, -1.0, 1.0],
            ],
            parts,
            ..Default::default()
        }
    }

    fn square(material: u16, transparent: bool) -> PartInput {
        PartInput {
            material,
            transparent,
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }
    }

    fn world() -> World {
        let mut b = WorldBuilder::new();
        // Cluster 1: an opaque wall at x=10 (part 0, material 3). Cluster
        // 3: a transparent pane in front of it at x=6 (part 1, material 5).
        // Cluster 2: a wall behind at x=20 (part 0, material 4).
        b.add_section(
            Owner::Cluster(1),
            &wall(10.0, vec![square(3, false)]),
            &Placement::IDENTITY,
            None,
        );
        let pane = wall(6.0, vec![square(0, false), square(5, true)]);
        b.add_section(Owner::Cluster(3), &pane, &Placement::IDENTITY, None);
        b.add_section(
            Owner::Cluster(2),
            &wall(20.0, vec![square(4, false)]),
            &Placement::IDENTITY,
            None,
        );
        b.finish()
    }

    #[test]
    fn a_triangle_is_hit_from_both_faces_and_not_behind_the_origin() {
        let tri = [[5.0, -1.0, -1.0], [5.0, 1.0, -1.0], [5.0, 0.0, 1.0]];
        assert!((ray_triangle([0.0; 3], [1.0, 0.0, 0.0], tri).unwrap() - 5.0).abs() < 1e-6);
        assert!(
            (ray_triangle([10.0, 0.0, 0.0], [-1.0, 0.0, 0.0], tri).unwrap() - 5.0).abs() < 1e-6
        );
        assert_eq!(
            ray_triangle([10.0, 0.0, 0.0], [1.0, 0.0, 0.0], tri),
            None,
            "behind"
        );
        assert_eq!(
            ray_triangle([0.0, 3.0, 0.0], [1.0, 0.0, 0.0], tri),
            None,
            "beside"
        );
    }

    #[test]
    fn a_ray_meets_a_box_and_a_sphere_by_their_extents() {
        let b = Aabb {
            min: [4.0, -1.0, -1.0],
            max: [6.0, 1.0, 1.0],
        };
        assert!(ray_box([0.0; 3], [1.0, 0.0, 0.0], &b, 100.0));
        assert!(!ray_box([0.0; 3], [1.0, 0.0, 0.0], &b, 3.0), "too short");
        assert!(
            !ray_box([0.0, 5.0, 0.0], [1.0, 0.0, 0.0], &b, 100.0),
            "above"
        );
        assert!(!ray_box([0.0; 3], [-1.0, 0.0, 0.0], &b, 100.0), "away");
        assert!(
            (ray_sphere([0.0; 3], [1.0, 0.0, 0.0], [10.0, 0.0, 0.0], 2.0).unwrap() - 8.0).abs()
                < 1e-5
        );
        assert!(
            (ray_sphere([10.0, 0.0, 0.0], [1.0, 0.0, 0.0], [10.0, 0.0, 0.0], 2.0).unwrap() - 2.0)
                .abs()
                < 1e-5
        );
        assert_eq!(
            ray_sphere([0.0; 3], [1.0, 0.0, 0.0], [10.0, 3.0, 0.0], 2.0),
            None
        );
        assert_eq!(
            ray_sphere([0.0; 3], [-1.0, 0.0, 0.0], [10.0, 0.0, 0.0], 2.0),
            None
        );
    }

    #[test]
    fn the_pick_lists_each_part_the_ray_meets_nearest_first() {
        let hits = pick(&world(), [0.0; 3], [1.0, 0.0, 0.0], 100.0);
        let seen: Vec<_> = hits
            .iter()
            .map(|h| (h.owner, h.part, h.material, h.transparent))
            .collect();
        assert_eq!(
            seen,
            [
                (Owner::Cluster(3), 0, 0, false),
                (Owner::Cluster(3), 1, 5, true),
                (Owner::Cluster(1), 0, 3, false),
                (Owner::Cluster(2), 0, 4, false),
            ]
        );
        assert!((hits[0].distance - 6.0).abs() < 1e-5 && (hits[3].distance - 20.0).abs() < 1e-5);
        assert_eq!(hits[2].point, [10.0, 0.0, 0.0]);
    }

    #[test]
    fn bary_and_vertices_rebuild_the_hit_point() {
        let w = world();
        // A corner ray meets the second triangle [0, 2, 3] of cluster 2's
        // wall, whose section's vertices start after the other two.
        let (o, d) = ([0.0, -0.5, 0.9], [1.0, 0.0, 0.0]);
        let hit = *pick(&w, o, d, 100.0)
            .iter()
            .find(|h| h.owner == Owner::Cluster(2))
            .unwrap();
        assert_eq!(hit.vertices, [0, 2, 3]);
        assert!((hit.bary.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        let first = w.section(Owner::Cluster(2)).unwrap().first_vertex;
        let mut at = [0.0f32; 3];
        for (k, &i) in hit.vertices.iter().enumerate() {
            let p = w.vertices[(first + i) as usize].position;
            for a in 0..3 {
                at[a] += p[a] * hit.bary[k];
            }
        }
        for a in 0..3 {
            assert!((at[a] - hit.point[a]).abs() < 1e-4, "{at:?} {:?}", hit.point);
        }
    }

    #[test]
    fn a_short_or_off_axis_ray_meets_less() {
        let w = world();
        assert_eq!(
            pick(&w, [0.0; 3], [1.0, 0.0, 0.0], 12.0).len(),
            3,
            "the far wall is past max"
        );
        assert!(pick(&w, [0.0; 3], [0.0, 1.0, 0.0], 100.0).is_empty());
        assert!(
            pick(&w, [0.0, 5.0, 0.0], [1.0, 0.0, 0.0], 100.0).is_empty(),
            "above the walls"
        );
        // The second triangle of a square is the one a corner ray meets.
        let hits = pick(&w, [0.0, -0.5, 0.9], [1.0, 0.0, 0.0], 12.0);
        assert!(hits.iter().all(|h| h.triangle == 1), "{hits:?}");
    }
}
