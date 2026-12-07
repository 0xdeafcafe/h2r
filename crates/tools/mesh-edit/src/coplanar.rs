//! Select coplanar: the faces joined over edges to the seeds that lie in a
//! seed's plane (docs/tools/mesh-edit/modeling.md, "Operations"). A wall
//! of a level is many triangles in one plane; a click picks one of them
//! and this grows the pick to the wall.
//!
//! It is a query, not a `MeshOp`: a caller turns the faces into
//! `MeshOp::Select { ids, how }`, so the op log replays the same ids. It
//! sits in its own file so the model editor can take it as it is.

use std::collections::{BTreeSet, VecDeque};

use crate::ids::FaceId;
use crate::math::{self, Vec3};
use crate::mesh::Mesh;

/// How close to a seed's plane a face must be.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Coplanar {
    /// The most a face's normal may turn from the seed's, degrees.
    pub angle: f32,
    /// The farthest a face's corners may lie off the seed's plane, world
    /// units.
    pub distance: f32,
}

impl Default for Coplanar {
    fn default() -> Self {
        Coplanar { angle: 1.0, distance: 0.01 }
    }
}

/// The seeds and every face reached from one of them over shared edges
/// through faces in that seed's plane, by `within`. A face with no area
/// (a zero normal) never joins and stops the walk. Sorted by id; dead
/// seeds are dropped.
pub fn coplanar_faces(mesh: &Mesh, seeds: &[FaceId], within: Coplanar) -> Vec<FaceId> {
    let cos = within.angle.clamp(0.0, 180.0).to_radians().cos();
    let mut out: BTreeSet<FaceId> = BTreeSet::new();
    for &seed in seeds {
        if !mesh.is_face(seed) || out.contains(&seed) {
            continue;
        }
        let n = mesh.face_normal(seed);
        if n == [0.0; 3] {
            out.insert(seed);
            continue;
        }
        let d = math::dot(n, mesh.face_center(seed));
        let fits = |f: FaceId| -> bool {
            let m: Vec3 = mesh.face_normal(f);
            m != [0.0; 3]
                && math::dot(n, m) >= cos
                && mesh
                    .face_positions(f)
                    .iter()
                    .all(|&p| (math::dot(n, p) - d).abs() <= within.distance)
        };
        let mut queue = VecDeque::from([seed]);
        out.insert(seed);
        while let Some(f) = queue.pop_front() {
            for g in mesh.face_neighbors(f) {
                if !out.contains(&g) && fits(g) {
                    out.insert(g);
                    queue.push_back(g);
                }
            }
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn a_flat_grid_is_one_plane_and_a_cube_face_is_its_own() {
        let grid = fixtures::grid(3, 2, 1.0);
        let all: Vec<FaceId> = grid.face_ids().collect();
        assert_eq!(coplanar_faces(&grid, &[FaceId(4)], Coplanar::default()), all);

        let cube = fixtures::cube(2.0);
        // Each face of a cube meets its neighbours at a right angle.
        assert_eq!(coplanar_faces(&cube, &[FaceId(1)], Coplanar::default()), vec![FaceId(1)]);
        // At more than 90 degrees the four sides join; the opposite face
        // turns 180 degrees from the seed's normal, so it stays out until
        // the angle reaches 180.
        let wide = Coplanar { angle: 91.0, distance: 10.0 };
        assert_eq!(coplanar_faces(&cube, &[FaceId(1)], wide).len(), 5);
        let all_ways = Coplanar { angle: 180.0, distance: 10.0 };
        assert_eq!(coplanar_faces(&cube, &[FaceId(1)], all_ways).len(), 6);
    }

    #[test]
    fn a_lifted_corner_and_a_step_stop_the_walk() {
        let mut grid = fixtures::grid(3, 1, 1.0);
        // Lift the far edge of the last cell: it leaves the plane.
        for v in [crate::VertId(3), crate::VertId(7)] {
            let p = grid.position(v);
            grid.set_position(v, [p[0], p[1], 0.5]);
        }
        let got = coplanar_faces(&grid, &[FaceId(0)], Coplanar::default());
        assert_eq!(got, vec![FaceId(0), FaceId(1)]);
        // A dead seed is dropped; two seeds give both walks.
        assert_eq!(coplanar_faces(&grid, &[FaceId(99)], Coplanar::default()), Vec::<FaceId>::new());
        assert_eq!(coplanar_faces(&grid, &[FaceId(2), FaceId(0)], Coplanar::default()).len(), 3);
    }
}
