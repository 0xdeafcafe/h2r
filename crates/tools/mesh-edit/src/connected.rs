//! Selecting a piece of a level for surgery (docs/apps/studio/bsp-surgery.md,
//! "Selection"): the faces connected to a pick, stopped at creases and
//! material changes, and the faces inside a lasso.
//!
//! Queries, not `MeshOp`s: a caller turns the faces into
//! `MeshOp::Select { ids, how }`, so the op log replays the same ids.

use std::collections::{BTreeSet, VecDeque};

use crate::ids::FaceId;
use crate::math::{self, Vec3};
use crate::mesh::Mesh;

/// Where [`connected_faces`] stops.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Connected {
    /// Stop at a crease whose faces turn more than this many degrees from
    /// each other; `None` never stops at a crease.
    pub angle: Option<f32>,
    /// Only a concave crease (a valley, where a prop meets the ground)
    /// stops the walk; a prop's own convex edges never do.
    pub concave_only: bool,
    /// Stop where the material changes.
    pub material: bool,
}

impl Default for Connected {
    fn default() -> Self {
        Connected { angle: Some(60.0), concave_only: true, material: true }
    }
}

impl Connected {
    /// Whether the walk goes from the face `from` to its neighbour `to`
    /// over an edge they share, each given with the mesh it is in: two
    /// clusters meet along a seam.
    pub fn joins(&self, from: (&Mesh, FaceId), to: (&Mesh, FaceId)) -> bool {
        let ((m, f), (k, g)) = (from, to);
        if self.material && m.face_material(f) != k.face_material(g) {
            return false;
        }
        let Some(angle) = self.angle else { return true };
        let (a, b) = (m.face_normal(f), k.face_normal(g));
        if a == [0.0; 3] || b == [0.0; 3] || math::dot(a, b) >= angle.clamp(0.0, 180.0).to_radians().cos() {
            return true;
        }
        // Concave: `g` rises in front of `f`, a fold into a valley.
        let concave = math::dot(a, math::sub(k.face_center(g), m.face_center(f))) > 1e-5;
        self.concave_only && !concave
    }
}

/// The seeds and every face reached from them over shared edges, not
/// crossing a crease or a material change `within` stops at. Sorted by
/// id; dead seeds are dropped.
pub fn connected_faces(mesh: &Mesh, seeds: &[FaceId], within: Connected) -> Vec<FaceId> {

    let mut out: BTreeSet<FaceId> = seeds.iter().copied().filter(|&f| mesh.is_face(f)).collect();
    let mut queue: VecDeque<FaceId> = out.iter().copied().collect();
    while let Some(f) = queue.pop_front() {
        for g in mesh.face_neighbors(f) {
            if !out.contains(&g) && within.joins((mesh, f), (mesh, g)) {
                out.insert(g);
                queue.push_back(g);
            }
        }
    }
    out.into_iter().collect()
}

/// The faces whose every corner, seen from `eye`, falls inside the lasso
/// `points` (a polygon in a plane in front of the eye, in order). Sorted.
pub fn lasso_faces(mesh: &Mesh, eye: Vec3, points: &[Vec3]) -> Vec<FaceId> {
    if points.len() < 3 {
        return Vec::new();
    }
    let n = math::newell(points);
    if n == [0.0; 3] {
        return Vec::new();
    }
    let axis = (0..3).max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs())).unwrap_or(2);
    let (u, v) = match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let flat: Vec<[f32; 2]> = points.iter().map(|p| [p[u], p[v]]).collect();
    let d = math::dot(n, points[0]);
    let inside = |p: Vec3| -> bool {
        // The point where the line from the eye to `p` meets the lasso's
        // plane, in front of the eye.
        let dir = math::sub(p, eye);
        let along = math::dot(n, dir);
        if along.abs() < 1e-12 {
            return false;
        }
        let s = (d - math::dot(n, eye)) / along;
        if s <= 0.0 {
            return false;
        }
        let q = math::add(eye, math::scale(dir, s));
        point_in(&flat, [q[u], q[v]])
    };
    mesh.face_ids().filter(|&f| mesh.face_positions(f).into_iter().all(inside)).collect()
}

/// Even-odd point in polygon.
fn point_in(poly: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn a_tree_is_its_trunk_and_crown_and_the_floor_is_the_floor() {
        let (mesh, tree, top) = fixtures::tree_on_grid();
        let floor: Vec<FaceId> = mesh.face_ids().filter(|f| !tree.contains(f)).collect();
        // From the top the walk takes the whole tree and stops at the
        // valley where the trunk meets the ground.
        assert_eq!(connected_faces(&mesh, &[top], Connected::default()), tree);
        // From the floor it stays on the floor.
        assert_eq!(connected_faces(&mesh, &[floor[0]], Connected::default()), floor);
        // With no crease stop it takes everything; stopping at every
        // crease keeps the top alone.
        let all = Connected { angle: None, ..Connected::default() };
        assert_eq!(connected_faces(&mesh, &[top], all).len(), mesh.face_count());
        let every = Connected { concave_only: false, ..Connected::default() };
        assert_eq!(connected_faces(&mesh, &[top], every), vec![top]);
    }

    #[test]
    fn a_material_change_stops_the_walk() {
        use crate::{MeshOp, SelectHow, SelectMode};
        let mut grid = fixtures::grid(3, 1, 1.0);
        grid.apply_all(&[
            MeshOp::Mode { mode: SelectMode::Face },
            MeshOp::Select { ids: vec![2], how: SelectHow::Set },
            MeshOp::SetMaterial { material: 7 },
        ])
        .unwrap();
        let got = connected_faces(&grid, &[FaceId(0)], Connected::default());
        assert_eq!(got, vec![FaceId(0), FaceId(1)]);
        let any = Connected { material: false, ..Connected::default() };
        assert_eq!(connected_faces(&grid, &[FaceId(0)], any).len(), 3);
    }

    #[test]
    fn the_lasso_takes_faces_inside_it_seen_from_the_eye() {
        let grid = fixtures::grid(3, 3, 1.0);
        // From above, a square round the middle cell at z = 5.
        let eye = [1.5, 1.5, 10.0];
        let lasso = [[0.9, 0.9, 5.0], [2.1, 0.9, 5.0], [2.1, 2.1, 5.0], [0.9, 2.1, 5.0]];
        assert_eq!(lasso_faces(&grid, eye, &lasso), vec![FaceId(4)]);
        // Behind the eye nothing is seen.
        assert!(lasso_faces(&grid, [1.5, 1.5, -10.0], &lasso.map(|p| [p[0], p[1], -15.0])).is_empty());
    }
}
