//! One structure BSP of a Halo 2 map read into a scene
//! (docs/apps/studio/structure-import.md, "Export").
//!
//! The scene is in the game's space as it is: Z up, with a world unit of
//! 3.048 metres, which [`crate::glb::write`] turns and scales. Each cluster
//! section is a mesh named `cluster_<i>` and each placed instance a mesh
//! named `instance_<i>`, holding its drawn parts' vertices end to end.
//! Each distinct shader is one material, named by the shader's tag path
//! and pictured by its base map: the first of its bitmaps whose name
//! reads as a diffuse map. Transparent parts are kept. A shader without a
//! decodable base map has no picture and adds a note.

use std::collections::HashMap;
use std::io::{Read, Seek};

use assets::ResourceFiles;
use map::{Map, TagId};
use scenario_edit::geometry::{WorldPart, bsp_shaders, scenario_bsps, section_parts};
use scenario_edit::scene::{BitmapRole, bitmap_role, decode_bitmap, shader_bitmaps};
use tags::geometry::RawSource;
use tags::structure::StructureRender;

use crate::scene::{Material, Mesh, Picture, Scene, Triangle, Up};
use crate::{Error, Result};

/// Metres to a world unit.
const METRES_PER_UNIT: f32 = 3.048;

/// One structure BSP as a scene.
pub struct Export {
    pub scene: Scene,
    /// The structure's tag path.
    pub bsp: String,
    /// What was left out or could not be read, a line each.
    pub notes: Vec<String>,
}

/// Reads structure BSP number `bsp` (an index into the scenario's BSPs) as
/// a scene. A section that does not load is a note; a BSP with no geometry
/// is an error.
pub fn export<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    files: &mut ResourceFiles,
    bsp: usize,
) -> Result<Export> {
    let ids = scenario_bsps(map).map_err(|e| Error::Read(e.to_string()))?;
    let id = *ids.get(bsp).ok_or_else(|| {
        Error::Read(format!("structure {bsp} of the scenario's {}", ids.len()))
    })?;
    let path = tag_path(map, id);
    let shaders = bsp_shaders(map, id).map_err(|e| Error::Read(format!("{path}: {e}")))?;
    let render =
        StructureRender::read(map, id).map_err(|e| Error::Read(format!("{path}: {e}")))?;
    let mut notes = Vec::new();
    let materials = Some(render.material_count as usize);
    let place_none = |p| p;
    let mut groups: Vec<(String, Vec<WorldPart>)> = Vec::new();

    for (i, c) in render.clusters.iter().enumerate() {
        match c.geometry.load(raw, materials) {
            Ok(Some(s)) => match section_parts(&s, &shaders, None, None, &place_none, &place_none) {
                Some(parts) => groups.push((format!("cluster_{i}"), parts)),
                None => notes.push(format!("cluster {i}: vertices do not decode")),
            },
            Ok(None) => {}
            Err(e) => notes.push(format!("cluster {i}: {e}")),
        }
    }
    let mut defs = Vec::new();
    for (i, d) in render.instance_definitions.iter().enumerate() {
        defs.push(match d.geometry.load(raw, materials) {
            Ok(s) => s,
            Err(e) => {
                notes.push(format!("instance definition {i}: {e}"));
                None
            }
        });
    }
    for (i, inst) in render.instances.iter().enumerate() {
        let Some(Some(s)) = usize::try_from(inst.definition)
            .ok()
            .and_then(|d| defs.get(d))
        else {
            continue;
        };
        if !inst.is_rigid() || inst.scale <= 0.0 {
            notes.push(format!("instance {i}: placement is not rigid"));
            continue;
        }
        let parts = section_parts(
            s,
            &shaders,
            None,
            None,
            &|p| inst.transform(p),
            &|n| inst.rotate(n),
        );
        match parts {
            Some(parts) => groups.push((format!("instance_{i}"), parts)),
            None => notes.push(format!("instance {i}: vertices do not decode")),
        }
    }

    let mut pictures: HashMap<TagId, Option<Picture>> = HashMap::new();
    let mut look = |shader: TagId| -> Material {
        let name = tag_path(map, shader);
        let picture = shader_picture(map, files, shader, &name, &mut pictures, &mut notes);
        Material {
            name,
            colour: [1.0; 4],
            picture,
            two_sided: false,
        }
    };
    let (materials, meshes) = assemble(&groups, &mut look);
    if meshes.is_empty() {
        return Err(Error::Read(format!("{path}: no geometry")));
    }
    let scene = Scene {
        up: Up::Z,
        metres: Some(METRES_PER_UNIT),
        materials,
        meshes,
        notes: Vec::new(),
    };
    Ok(Export {
        scene,
        bsp: path,
        notes,
    })
}

/// A tag's path as the map names it, or its ID when it has none.
fn tag_path<R: Read + Seek>(map: &Map<R>, id: TagId) -> String {
    map.tag(id)
        .ok()
        .and_then(|t| t.name.clone())
        .unwrap_or_else(|| format!("{id}"))
}

/// A shader's base map as a picture, decoding each bitmap once. A shader
/// without one adds a note.
fn shader_picture<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    shader: TagId,
    shader_name: &str,
    cache: &mut HashMap<TagId, Option<Picture>>,
    notes: &mut Vec<String>,
) -> Option<Picture> {
    let bitmaps = match shader_bitmaps(map, shader) {
        Ok((_, b)) => b,
        Err(e) => {
            notes.push(format!("{shader_name}: no bitmaps: {e}"));
            return None;
        }
    };
    let base = bitmaps.into_iter().find(|id| {
        map.tag(*id)
            .ok()
            .and_then(|t| t.name.clone())
            .is_some_and(|n| bitmap_role(&n) == BitmapRole::Diffuse)
    });
    let Some(base) = base else {
        notes.push(format!("{shader_name}: no base map"));
        return None;
    };
    if !cache.contains_key(&base) {
        let leaf = tag_path(map, base);
        let leaf = leaf.rsplit('\\').next().unwrap_or(&leaf).to_string();
        let picture = decode_bitmap(map, files, base).map(|i| Picture {
            name: leaf,
            width: i.width,
            height: i.height,
            rgba: i.rgba,
        });
        cache.insert(base, picture);
    }
    let picture = cache[&base].clone();
    if picture.is_none() {
        notes.push(format!("{shader_name}: base map does not decode"));
    }
    picture
}

/// Joins each group's parts into one mesh named for the group and lists
/// the distinct non-null shaders as materials, in first-use order, asking
/// `look` for each once. A group without triangles has no mesh. A mesh
/// keeps normals or coordinates only when every part has them.
pub fn assemble(
    groups: &[(String, Vec<WorldPart>)],
    look: &mut dyn FnMut(TagId) -> Material,
) -> (Vec<Material>, Vec<Mesh>) {
    let mut materials: Vec<Material> = Vec::new();
    let mut index: HashMap<TagId, u32> = HashMap::new();
    let mut meshes = Vec::new();
    for (name, parts) in groups {
        let mut mesh = Mesh {
            name: name.clone(),
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            triangles: Vec::new(),
        };
        let (mut normals, mut uvs) = (true, true);
        for part in parts.iter().filter(|p| !p.tris.is_empty()) {
            let n = part.positions.len();
            let base = mesh.positions.len() as u32;
            let material = (part.shader != TagId::NULL).then(|| {
                *index.entry(part.shader).or_insert_with(|| {
                    materials.push(look(part.shader));
                    materials.len() as u32 - 1
                })
            });
            normals &= part.normals.len() == n;
            uvs &= part.uvs.len() == n;
            mesh.positions.extend_from_slice(&part.positions);
            mesh.normals.extend_from_slice(&part.normals);
            mesh.uvs.extend_from_slice(&part.uvs);
            mesh.triangles.extend(part.tris.iter().map(|t| Triangle {
                vertices: t.map(|v| base + v),
                material,
            }));
        }
        if mesh.triangles.is_empty() {
            continue;
        }
        if !normals {
            mesh.normals.clear();
        }
        if !uvs {
            mesh.uvs.clear();
        }
        meshes.push(mesh);
    }
    (materials, meshes)
}

#[cfg(test)]
#[path = "level_tests.rs"]
mod tests;
