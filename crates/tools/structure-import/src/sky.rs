//! A mesh file as a piece of a sky (docs/apps/studio/design/skybox.md): one
//! shape and one picture.

use skybox::{Picture, Point, Shape};

use crate::level::METRES_PER_UNIT;
use crate::{Error, Result, Scene, Up, gltf};

/// The piece in the `.glb` file `bytes`, in the game's units and axes. A
/// piece is drawn with one picture: a file with more is refused.
pub fn piece(bytes: &[u8]) -> Result<skybox::Mesh> {
    of(&gltf::read(bytes, None)?)
}

/// [`piece`] of a scene that is read already.
pub fn of(scene: &Scene) -> Result<skybox::Mesh> {
    let scale = scene.metres.unwrap_or(1.0) / METRES_PER_UNIT;
    // As a structure's is (`crate::build`), so one file stands one way.
    let turned = |[x, y, z]: [f32; 3]| match scene.up {
        Up::Y => [x, -z, y],
        Up::Z => [x, y, z],
    };
    let mut shape = Shape::default();
    let mut used: Vec<u32> = Vec::new();
    for mesh in &scene.meshes {
        let first = shape.points.len() as u32;
        let flat = normals(mesh);
        for (i, at) in mesh.positions.iter().enumerate() {
            shape.points.push(Point {
                at: turned(at.map(|v| v * scale)),
                normal: turned(mesh.normals.get(i).copied().unwrap_or(flat[i])),
                uv: mesh.uvs.get(i).copied().unwrap_or_default(),
            });
        }
        for t in &mesh.triangles {
            shape.triangles.push(t.vertices.map(|v| v + first));
            if let Some(m) = t.material
                && !used.contains(&m)
            {
                used.push(m);
            }
        }
    }
    if used.len() > 1 {
        let names: Vec<&str> = used.iter().map(|&m| &*scene.materials[m as usize].name).collect();
        return Err(Error::Unsupported(format!(
            "a piece of a sky has one material, and this has {} ({}): make each a piece",
            used.len(),
            names.join(", ")
        )));
    }
    let material = used.first().map(|&m| &scene.materials[m as usize]);
    let picture = material.map(|m| {
        let mut picture = m.picture.as_ref().map_or_else(
            || Picture::plain([255; 4]),
            |p| Picture { width: p.width, height: p.height, rgba: p.rgba.clone() },
        );
        if m.colour != [1.0; 4] {
            // The colour is linear and the picture's bytes are not.
            let by: [f32; 4] =
                std::array::from_fn(|i| if i < 3 { m.colour[i].max(0.0).powf(1.0 / 2.2) } else { m.colour[i] });
            for (i, v) in picture.rgba.iter_mut().enumerate() {
                *v = (f32::from(*v) * by[i % 4]).round().clamp(0.0, 255.0) as u8;
            }
        }
        picture
    });
    Ok(skybox::Mesh { shape, picture })
}

/// A normal for each position from the triangles round it, for a mesh that
/// gives none.
fn normals(mesh: &crate::Mesh) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0f32; 3]; mesh.positions.len()];
    if !mesh.normals.is_empty() {
        return out;
    }
    for t in &mesh.triangles {
        let [a, b, c] = t.vertices.map(|v| mesh.positions[v as usize]);
        let (u, v): ([f32; 3], [f32; 3]) = (std::array::from_fn(|i| b[i] - a[i]), std::array::from_fn(|i| c[i] - a[i]));
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for i in t.vertices {
            let sum = &mut out[i as usize];
            *sum = std::array::from_fn(|k| sum[k] + n[k]);
        }
    }
    for n in &mut out {
        let l = n.iter().map(|v| v * v).sum::<f32>().sqrt();
        *n = if l > 0.0 { n.map(|v| v / l) } else { [0.0, 1.0, 0.0] };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Material, Mesh, Triangle};

    fn scene(materials: usize) -> Scene {
        let material = |i: usize| Material {
            name: format!("m{i}"),
            colour: [1.0, 1.0, 1.0, 0.5],
            picture: None,
            two_sided: false,
            cut_out: false,
        };
        Scene {
            up: Up::Y,
            metres: Some(1.0),
            materials: (0..materials).map(material).collect(),
            meshes: vec![Mesh {
                name: "rock".into(),
                object: None,
                positions: vec![[0.0, 0.0, 0.0], [3.048, 0.0, 0.0], [0.0, 6.096, 0.0], [0.0, 0.0, 9.144]],
                normals: Vec::new(),
                uvs: Vec::new(),
                triangles: vec![
                    Triangle { vertices: [0, 1, 2], material: Some(0) },
                    Triangle { vertices: [0, 2, 3], material: Some(materials as u32 - 1) },
                ],
            }],
            notes: Vec::new(),
        }
    }

    #[test]
    fn a_file_stands_in_the_games_units_with_up_up() {
        let mesh = of(&scene(1)).unwrap();
        let at: Vec<[f32; 3]> = mesh.shape.points.iter().map(|p| p.at).collect();
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4);
        assert!(
            near(at[1], [1.0, 0.0, 0.0]) && near(at[2], [0.0, 0.0, 2.0]) && near(at[3], [0.0, -3.0, 0.0]),
            "{at:?}"
        );
        assert!(near(mesh.shape.points[1].normal, [0.0, -1.0, 0.0]), "it faces as it did: {:?}", mesh.shape.points[1]);
        assert_eq!(mesh.picture.unwrap().rgba[..4], [255, 255, 255, 128]);
    }

    #[test]
    fn two_materials_are_two_pieces() {
        assert!(of(&scene(2)).unwrap_err().to_string().contains("m0, m1"));
    }
}
