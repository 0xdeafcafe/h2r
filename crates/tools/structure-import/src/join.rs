//! One scene stood in another, so that both build to one structure BSP
//! (docs/apps/studio/structure-import.md, "Structures of the pack"), and a
//! block-out's brushes as a scene to stand one in.

use std::collections::HashMap;

use content_kit::stage::brushed::{self, Brushed};
use scenario_edit::collision_view::surfaces_of;

use crate::build::{Options, Space, is_collision_mesh};
use crate::level::{self, ByName, COLLISION_MESH, METRES_PER_UNIT};
use crate::scene::{Material, Mesh, Picture, Scene, Triangle, Up};
use crate::{Error, Result, names};

/// The material of a brush with none: no shader has this name, so it builds
/// to the stage's own.
const DEV: &str = "blockout_dev";

/// A corner of a face: where it is, its normal and its texture coordinates.
pub type Corner = ([f32; 3], [f32; 3], [f32; 2]);

/// A mesh of convex faces, each with its material. Corners that are the same
/// in all they say are one, so that two triangles of a wall join again.
pub fn mesh_of<F: AsRef<[Corner]>>(name: &str, faces: impl IntoIterator<Item = (F, u32)>) -> Mesh {
    let mut mesh = level::empty_mesh(name);
    let mut numbers: HashMap<[u32; 8], u32> = HashMap::new();
    for (corners, material) in faces {
        let ring: Vec<u32> = corners
            .as_ref()
            .iter()
            .map(|&(p, n, uv)| {
                let bits = [p[0], p[1], p[2], n[0], n[1], n[2], uv[0], uv[1]].map(f32::to_bits);
                *numbers.entry(bits).or_insert_with(|| {
                    mesh.positions.push(p);
                    mesh.normals.push(n);
                    mesh.uvs.push(uv);
                    mesh.positions.len() as u32 - 1
                })
            })
            .collect();
        for k in 1..ring.len().saturating_sub(1) {
            mesh.triangles.push(Triangle {
                vertices: [ring[0], ring[k], ring[k + 1]],
                material: Some(material),
            });
        }
    }
    mesh
}

/// A mesh of solid faces: nothing of it is drawn once it is in a scene.
pub fn collision_of<'a>(rings: impl IntoIterator<Item = (&'a [[f32; 3]], u32)>) -> Mesh {
    let mut mesh = level::empty_mesh(COLLISION_MESH);
    for (ring, material) in rings {
        level::fan(&mut mesh, ring, material);
    }
    mesh
}

/// [`collision_of`] for the placed object `number`, which keeps collision of
/// its own (`Mesh::object`).
pub fn object_of<'a>(number: u32, rings: impl IntoIterator<Item = (&'a [[f32; 3]], u32)>) -> Mesh {
    Mesh { object: Some(number), ..collision_of(rings) }
}

/// The faces and the collision of a block-out's brushes, in the game's axes
/// and units.
pub fn of_brushed(from: &Brushed) -> Scene {
    let mut notes = Vec::new();
    let mut materials: Vec<Material> = from.materials.iter().map(material).collect();
    let faces = from.mesh.faces.iter().enumerate().map(|(i, f)| {
        let normals = from.normals.get(i).filter(|n| n.len() == f.points.len());
        let corners: Vec<Corner> = (f.points.iter().zip(&f.uvs).enumerate())
            .map(|(k, (p, uv))| (*p, normals.map_or(f.normal, |n| n[k]), *uv))
            .collect();
        (corners, u32::from(from.material[i]))
    });
    let drawn = mesh_of("blockout", faces);
    let named: Vec<Option<String>> = materials.iter().map(|m| Some(m.name.clone())).collect();
    let mut by_name = ByName::new(&materials);
    let surfaces = surfaces_of(0, &from.collision);
    let solid = level::collision_mesh(surfaces, &named, &mut by_name, &mut materials, &mut notes);
    let mut meshes = vec![drawn, solid.mesh];
    for (number, placed) in (0..).zip(&from.placed) {
        let surfaces = surfaces_of(0, &placed.collision);
        let mut own = level::collision_mesh(surfaces, &named, &mut by_name, &mut materials, &mut notes).mesh;
        for p in &mut own.positions {
            *p = std::array::from_fn(|a| p[a] + placed.at[a]);
        }
        meshes.push(Mesh { object: Some(number), ..own });
    }
    Scene {
        up: Up::Z,
        metres: Some(METRES_PER_UNIT),
        materials,
        meshes,
        notes,
    }
}

fn material(m: &brushed::Material) -> Material {
    let cut_out = matches!(m, brushed::Material::Picture(p) if p.cut_out);
    let (name, picture) = match m {
        brushed::Material::Stage(_) => (DEV.to_owned(), None),
        brushed::Material::Base(key) => (key.path.clone(), None),
        brushed::Material::Picture(p) => {
            let picture = Picture {
                name: p.name.clone(),
                width: p.image.width,
                height: p.image.height,
                rgba: p.image.pixels.clone(),
            };
            (p.name.clone(), Some(picture))
        }
        // A scene has no such material. What lies once over it stands for it.
        brushed::Material::Blend(b) => {
            let (width, height, mut rgba) = (b.over.width, b.over.height, b.over.pixels.clone());
            rgba.iter_mut().skip(3).step_by(4).for_each(|alpha| *alpha = 255);
            (b.name.clone(), Some(Picture { name: b.name.clone(), width, height, rgba }))
        }
    };
    Material {
        name,
        colour: [1.0; 4],
        picture,
        two_sided: false,
        cut_out,
    }
}

/// `base`, built with `opts`, with `added` in it. What is added is in its own
/// axes and units; the result is in `base`'s, to build with the same `opts`.
///
/// `added`'s collision is its collision mesh's. When `base` has none it is
/// solid where it is drawn, and it stays so: its drawn faces that collide
/// become a collision mesh beside the other.
///
/// The placed objects of the two stay as many as they were: `added`'s are
/// numbered after `base`'s, so a scene joined twice is two sets of objects.
pub fn join(base: &Scene, opts: &Options, added: &Scene) -> Result<Scene> {
    let to = Space::new(base, opts)?;
    let from = Space::new(added, &Options::default())?;
    let solid = |scene: &Scene| scene.meshes.iter().any(|m| is_collision_mesh(&m.name));
    let mut out = base.clone();
    if solid(added) && !solid(base) {
        out.meshes.extend(solid_where_drawn(base));
    }
    let first = u32::try_from(out.materials.len())
        .map_err(|_| Error::Build("too many materials".into()))?;
    out.materials.extend(added.materials.iter().cloned());
    let objects = base.meshes.iter().filter_map(|m| m.object).max().map_or(0, |last| last + 1);
    for mesh in &added.meshes {
        let mut mesh = mesh.clone();
        mesh.object = mesh.object.map(|n| n + objects);
        for p in &mut mesh.positions {
            *p = to.back(from.point(*p));
        }
        for n in &mut mesh.normals {
            *n = to.turn_back(from.turn(*n));
        }
        for t in &mut mesh.triangles {
            t.material = t.material.map(|m| m + first);
        }
        out.meshes.push(mesh);
    }
    out.notes.extend(added.notes.iter().cloned());
    out.check().map_err(Error::Build)?;
    Ok(out)
}

/// The faces of `scene` that are drawn and collide, as its collision mesh.
/// Those that only collide do so wherever they are.
fn solid_where_drawn(scene: &Scene) -> Option<Mesh> {
    let solid: Vec<bool> = (scene.materials.iter())
        .map(|m| names::parse(&m.name))
        .map(|name| name.drawn() && name.collides())
        .collect();
    let mut out = level::empty_mesh(COLLISION_MESH);
    for mesh in &scene.meshes {
        let first = out.positions.len() as u32;
        out.positions.extend_from_slice(&mesh.positions);
        let kept = mesh
            .triangles
            .iter()
            .filter(|t| t.material.is_none_or(|m| solid[m as usize]));
        out.triangles.extend(kept.map(|t| Triangle {
            vertices: t.vertices.map(|v| v + first),
            ..*t
        }));
    }
    (!out.triangles.is_empty()).then_some(out)
}

/// The material a solid face of `shader` and `flags` has in a scene, by
/// name. `None` for the shader is one that closes the level and has none.
pub fn solid_name(shader: Option<&str>, flags: u8) -> String {
    level::collision_name(shader, flags).0
}

#[cfg(test)]
#[path = "join_tests.rs"]
mod tests;
