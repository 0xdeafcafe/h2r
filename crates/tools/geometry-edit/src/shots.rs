//! What shots hit, made from what is drawn
//! (docs/apps/studio/design/model.md, "Bumps"): triangles brought down to a
//! number of faces and joined into collision polygons.

use collision_build::coll;
use collision_build::from_render::{FromRender, from_render};
use mesh_edit::{Corner, Mesh, MeshOp, PolygonFace, SelectMode, Source};

/// Collision polygons over `triangles`, which are simplified to `most` of
/// them first when there are more. Every one is of `material`. A shape that
/// cannot be made that simple without breaking keeps the triangles it needs.
pub fn faces_over(positions: &[[f32; 3]], triangles: &[[u32; 3]], most: u32, material: u16) -> Result<Vec<PolygonFace>, String> {
    let (mut mesh, _) = Mesh::from_triangles(Source {
        positions: positions.to_vec(),
        corners: vec![Corner::default(); positions.len()],
        skins: Vec::new(),
        triangles: triangles.to_vec(),
        groups: Vec::new(),
        materials: Vec::new(),
    })
    .map_err(|e| e.to_string())?;
    if mesh.face_count() > most as usize {
        let ops = [MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, MeshOp::Simplify { ratio: None, faces: Some(most) }];
        for op in &ops {
            mesh.apply(op).map_err(|e| e.to_string())?;
        }
    }
    let export = mesh.export();
    let polygons = from_render(&export.positions, &export.triangles, &[], &FromRender::default());
    if polygons.is_empty() {
        return Err("nothing is drawn there".into());
    }
    Ok(polygons
        .into_iter()
        .map(|p| PolygonFace { points: p.points, material, group: coll::group_of(p.flags, p.breakable_surface) })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ball of `rows` rings of `rows * 2` corners, one unit round.
    fn ball(rows: usize) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
        let round = rows * 2;
        let mut positions = vec![[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
        for r in 1..rows {
            let (across, z) = (std::f32::consts::PI * r as f32 / rows as f32).sin_cos();
            for k in 0..round {
                let (y, x) = (std::f32::consts::TAU * k as f32 / round as f32).sin_cos();
                positions.push([x * across, y * across, z]);
            }
        }
        let at = |r: usize, k: usize| (2 + (r - 1) * round + k % round) as u32;
        let mut triangles = Vec::new();
        for k in 0..round {
            triangles.push([0, at(1, k), at(1, k + 1)]);
            triangles.push([1, at(rows - 1, k + 1), at(rows - 1, k)]);
            for r in 1..rows - 1 {
                triangles.push([at(r, k), at(r + 1, k), at(r + 1, k + 1)]);
                triangles.push([at(r, k), at(r + 1, k + 1), at(r, k + 1)]);
            }
        }
        (positions, triangles)
    }

    #[test]
    fn a_round_shape_comes_down_to_the_faces_asked_for_and_compiles() {
        let (positions, triangles) = ball(12);
        assert!(triangles.len() > 400);
        let faces = faces_over(&positions, &triangles, 100, 3).unwrap();
        assert!((20..=100).contains(&faces.len()), "{}", faces.len());
        assert!(faces.iter().all(|f| f.material == 3));
        let polygons: Vec<_> = faces
            .iter()
            .map(|f| {
                let (flags, breakable_surface) = coll::surface_of(f.group);
                collision_build::Polygon { points: f.points.clone(), material: f.material, flags, breakable_surface }
            })
            .collect();
        collision_build::build(&polygons).unwrap();
    }

    #[test]
    fn a_plain_shape_keeps_its_faces_and_flat_ones_join() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        let faces = faces_over(&positions, &[[0, 1, 2], [0, 2, 3]], 100, 0).unwrap();
        assert_eq!((faces.len(), faces[0].points.len()), (1, 4));
        assert!(faces_over(&positions, &[], 100, 0).is_err());
    }
}
