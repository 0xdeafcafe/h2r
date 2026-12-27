//! A scene written as a GLB (docs/apps/studio/structure-import.md, "Export").
//!
//! The file is glTF 2.0 binary: the 12-byte header, a JSON chunk padded with
//! spaces to 4 bytes, and a BIN chunk padded with zeros. glTF is Y up and in
//! metres, so a Z up scene has every position and normal turned
//! `(x, y, z) -> (x, z, -y)`, a rotation that keeps the winding, and its
//! positions are multiplied by [`Scene::metres`].
//!
//! A mesh with triangles is one node and one glTF mesh, with one primitive
//! per material its triangles use, in first-use order. Each primitive has
//! its own compacted vertices. Every scene material is written in order, so
//! material indices are kept. A picture is embedded as PNG; identical
//! pictures are written once and shared.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::scene::{Mesh, Scene, Up};
use crate::{Error, Result, picture};

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;

/// The binary chunk and the buffer views and accessors that index it.
#[derive(Default)]
struct Out {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Out {
    /// Appends `data` at a 4-byte boundary as a buffer view; returns its index.
    fn view(&mut self, data: &[u8], target: Option<u32>) -> usize {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
        let mut v = json!({
            "buffer": 0,
            "byteOffset": self.bin.len(),
            "byteLength": data.len(),
        });
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.bin.extend_from_slice(data);
        self.views.push(v);
        self.views.len() - 1
    }

    fn accessor(&mut self, view: usize, component: u32, count: usize, kind: &str) -> usize {
        self.accessors.push(json!({
            "bufferView": view,
            "componentType": component,
            "count": count,
            "type": kind,
        }));
        self.accessors.len() - 1
    }
}

fn floats(values: impl Iterator<Item = f32>) -> Vec<u8> {
    values.flat_map(f32::to_le_bytes).collect()
}

/// Writes `scene` as a GLB.
pub fn write(scene: &Scene) -> Result<Vec<u8>> {
    scene.check().map_err(Error::Write)?;
    if scene.triangles() == 0 {
        return Err(Error::Write("the scene has no triangles".into()));
    }
    let scale = scene.metres.unwrap_or(1.0);
    let mut out = Out::default();

    // Materials and their pictures.
    let mut images: Vec<Value> = Vec::new();
    let mut textures: Vec<Value> = Vec::new();
    let mut seen: HashMap<(u32, u32, &[u8]), usize> = HashMap::new();
    let mut materials: Vec<Value> = Vec::new();
    for m in &scene.materials {
        let mut pbr = json!({
            "baseColorFactor": m.colour,
            "metallicFactor": 0.0,
            "roughnessFactor": 1.0,
        });
        if let Some(p) = &m.picture {
            let key = (p.width, p.height, p.rgba.as_slice());
            let texture = match seen.get(&key) {
                Some(&t) => t,
                None => {
                    let png = picture::encode_png(p)?;
                    let view = out.view(&png, None);
                    images.push(json!({
                        "bufferView": view,
                        "mimeType": "image/png",
                        "name": p.name,
                    }));
                    textures.push(json!({ "sampler": 0, "source": images.len() - 1 }));
                    seen.insert(key, textures.len() - 1);
                    textures.len() - 1
                }
            };
            pbr["baseColorTexture"] = json!({ "index": texture });
        }
        materials.push(json!({
            "name": m.name,
            "pbrMetallicRoughness": pbr,
            "doubleSided": m.two_sided,
            "alphaMode": if m.cut_out { "MASK" } else { "OPAQUE" },
        }));
    }

    // Meshes.
    let mut nodes: Vec<Value> = Vec::new();
    let mut meshes: Vec<Value> = Vec::new();
    for mesh in scene.meshes.iter().filter(|m| !m.triangles.is_empty()) {
        let primitives = primitives(&mut out, mesh, scene.up, scale);
        meshes.push(json!({ "name": mesh.name, "primitives": primitives }));
        nodes.push(json!({ "name": mesh.name, "mesh": meshes.len() - 1 }));
    }

    let mut root = json!({
        "asset": { "version": "2.0", "generator": "h2 structure export" },
        "scene": 0,
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": meshes,
        "buffers": [{ "byteLength": out.bin.len() }],
        "bufferViews": out.views,
        "accessors": out.accessors,
        "samplers": [{ "wrapS": 10497, "wrapT": 10497, "magFilter": 9729, "minFilter": 9987 }],
    });
    if !materials.is_empty() {
        root["materials"] = json!(materials);
    }
    if !images.is_empty() {
        root["images"] = json!(images);
        root["textures"] = json!(textures);
    }

    let mut json_chunk = serde_json::to_vec(&root).map_err(|e| Error::Write(e.to_string()))?;
    while json_chunk.len() % 4 != 0 {
        json_chunk.push(b' ');
    }
    let mut bin = out.bin;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_chunk.len() + 8 + bin.len();
    let total32 = u32::try_from(total).map_err(|_| Error::Write(format!("{total} bytes exceed a GLB's 4 GiB")))?;
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&total32.to_le_bytes());
    glb.extend_from_slice(&(json_chunk.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_chunk);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    Ok(glb)
}

/// A vector turned from the scene's axes to glTF's.
fn turn(v: [f32; 3], up: Up) -> [f32; 3] {
    match up {
        Up::Y => v,
        Up::Z => [v[0], v[2], -v[1]],
    }
}

/// The primitives of `mesh`: one per material its triangles use, in
/// first-use order, each with its own compacted vertices.
fn primitives(out: &mut Out, mesh: &Mesh, up: Up, scale: f32) -> Vec<Value> {
    let mut groups: Vec<(Option<u32>, Vec<[u32; 3]>)> = Vec::new();
    for t in &mesh.triangles {
        match groups.iter_mut().find(|g| g.0 == t.material) {
            Some(g) => g.1.push(t.vertices),
            None => groups.push((t.material, vec![t.vertices])),
        }
    }
    let mut result = Vec::new();
    for (material, tris) in groups {
        let mut remap = vec![u32::MAX; mesh.positions.len()];
        let mut used: Vec<usize> = Vec::new();
        let mut indices: Vec<u32> = Vec::with_capacity(tris.len() * 3);
        for tri in &tris {
            for &v in tri {
                let slot = &mut remap[v as usize];
                if *slot == u32::MAX {
                    *slot = used.len() as u32;
                    used.push(v as usize);
                }
                indices.push(*slot);
            }
        }
        let positions: Vec<[f32; 3]> = used
            .iter()
            .map(|&i| turn(mesh.positions[i], up).map(|c| c * scale))
            .collect();
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        let mut attributes = serde_json::Map::new();
        let view = out.view(&floats(positions.iter().flatten().copied()), Some(ARRAY_BUFFER));
        let a = out.accessor(view, FLOAT, positions.len(), "VEC3");
        out.accessors[a]["min"] = json!(min);
        out.accessors[a]["max"] = json!(max);
        attributes.insert("POSITION".into(), json!(a));
        if !mesh.normals.is_empty() {
            let data = floats(used.iter().flat_map(|&i| turn(mesh.normals[i], up)));
            let view = out.view(&data, Some(ARRAY_BUFFER));
            let a = out.accessor(view, FLOAT, used.len(), "VEC3");
            attributes.insert("NORMAL".into(), json!(a));
        }
        if !mesh.uvs.is_empty() {
            let data = floats(used.iter().flat_map(|&i| mesh.uvs[i]));
            let view = out.view(&data, Some(ARRAY_BUFFER));
            let a = out.accessor(view, FLOAT, used.len(), "VEC2");
            attributes.insert("TEXCOORD_0".into(), json!(a));
        }
        let bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let view = out.view(&bytes, Some(ELEMENT_ARRAY_BUFFER));
        let ia = out.accessor(view, UNSIGNED_INT, indices.len(), "SCALAR");
        let mut prim = json!({ "attributes": attributes, "indices": ia, "mode": 4 });
        if let Some(m) = material {
            prim["material"] = json!(m);
        }
        result.push(prim);
    }
    result
}

#[cfg(test)]
#[path = "glb_tests.rs"]
mod tests;
