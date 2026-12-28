//! A recipe mesh as a self-contained glTF 2.0 binary, ready to bring into Studio.

use std::collections::BTreeMap;

use image::{ExtendedColorType, ImageEncoder, RgbaImage, codecs::png::PngEncoder};
use serde_json::{Value, json};

use crate::{Mesh, Vertex};

const METRES_PER_WORLD_UNIT: f32 = 3.048;
const FLOAT: u32 = 5126;
const UNSIGNED_SHORT: u32 = 5123;
const ARRAY_BUFFER: u32 = 34962;

// A position, normal, tangent and UV, then four joint indices and weights.
const VERTEX_BYTES: usize = 72;

// Column-major. The joints' local axes stay in game order (+X ahead, +Z up).
const GAME_TO_GLTF: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, // +X
    0.0, 0.0, -1.0, 0.0, // +Y
    0.0, 1.0, 0.0, 0.0, // +Z
    0.0, 0.0, 0.0, 1.0,
];

fn turn([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, z, -y]
}

fn metres(p: [f32; 3]) -> [f32; 3] {
    p.map(|c| c * METRES_PER_WORLD_UNIT)
}

// Invert the root's rotation and the joint's translation. At rest the two
// cancel the joint transform, leaving the vertices in glTF model space.
fn inverse_bind([x, y, z]: [f32; 3]) -> [f32; 16] {
    [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, -1.0, 0.0, 0.0, //
        -x, -y, -z, 1.0,
    ]
}

#[derive(Default)]
struct Buffer {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Buffer {
    fn align(&mut self) -> usize {
        let start = self.bytes.len().next_multiple_of(4);
        self.bytes.resize(start, 0);
        start
    }

    fn view(&mut self, start: usize) -> usize {
        let i = self.views.len();
        self.views.push(json!({
            "buffer": 0,
            "byteOffset": start,
            "byteLength": self.bytes.len() - start,
        }));
        i
    }

    fn accessor(
        &mut self,
        view: usize,
        offset: usize,
        count: usize,
        component: u32,
        kind: &str,
    ) -> usize {
        let i = self.accessors.len();
        self.accessors.push(json!({
            "bufferView": view,
            "byteOffset": offset,
            "componentType": component,
            "count": count,
            "type": kind,
        }));
        i
    }

    fn primitive(
        &mut self,
        vertices: &[&Vertex],
        joint: u16,
        material: usize,
    ) -> Result<Value, String> {
        let start = self.align();
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for v in vertices {
            let position = turn(metres(v.position));
            let normal = turn(v.normal);
            let [x, y, z, w] = v.tangent;
            let [x, y, z] = turn([x, y, z]);
            let tangent = [x, y, z, w];
            let attributes = position
                .into_iter()
                .chain(normal)
                .chain(tangent)
                .chain(v.uv);
            if !attributes.clone().all(f32::is_finite) {
                return Err("a vertex contains a non-finite value".into());
            }
            for k in 0..3 {
                min[k] = min[k].min(position[k]);
                max[k] = max[k].max(position[k]);
            }
            self.bytes.extend(attributes.flat_map(f32::to_le_bytes));
            self.bytes
                .extend([joint, 0, 0, 0].into_iter().flat_map(u16::to_le_bytes));
            self.bytes
                .extend([1.0, 0.0, 0.0, 0.0].into_iter().flat_map(f32::to_le_bytes));
        }

        let view = self.view(start);
        self.views[view]["target"] = json!(ARRAY_BUFFER);
        self.views[view]["byteStride"] = json!(VERTEX_BYTES);
        let count = vertices.len();
        let position = self.accessor(view, 0, count, FLOAT, "VEC3");
        self.accessors[position]["min"] = json!(min);
        self.accessors[position]["max"] = json!(max);
        Ok(json!({
            "attributes": {
                "POSITION": position,
                "NORMAL": self.accessor(view, 12, count, FLOAT, "VEC3"),
                "TANGENT": self.accessor(view, 24, count, FLOAT, "VEC4"),
                "TEXCOORD_0": self.accessor(view, 40, count, FLOAT, "VEC2"),
                "JOINTS_0": self.accessor(view, 48, count, UNSIGNED_SHORT, "VEC4"),
                "WEIGHTS_0": self.accessor(view, 56, count, FLOAT, "VEC4"),
            },
            "material": material,
            "mode": 4,
        }))
    }
}

/// Write one named mesh node and one rigid joint per part. Studio takes the
/// joints as bones, so each part keeps its pivot when the tags are built.
/// All named materials sample the same embedded colour atlas.
pub fn glb(mesh: &Mesh, colour: &RgbaImage) -> Result<Vec<u8>, String> {
    if mesh.parts.is_empty() {
        return Err("the model has no parts".into());
    }
    if colour.width() == 0 || colour.height() == 0 {
        return Err("the colour atlas has no pixels".into());
    }

    let mut buffer = Buffer::default();
    let mut meshes = Vec::new();
    let mut materials = Vec::new();
    let mut material_indices = BTreeMap::new();

    let part_count = mesh.parts.len();
    let joints: Vec<_> = (0..=part_count).collect();
    let mut roots = vec![0];
    roots.extend(part_count + 1..=part_count * 2);
    let mut root_name = "frame".to_owned();
    for suffix in 2.. {
        if mesh
            .parts
            .iter()
            .all(|p| !p.info.name.eq_ignore_ascii_case(&root_name))
        {
            break;
        }
        root_name = format!("frame_{suffix}");
    }
    let mut nodes = vec![json!({
        "name": root_name,
        "matrix": GAME_TO_GLTF,
        "children": &joints[1..],
    })];

    let binds_start = buffer.align();
    buffer.bytes.extend(
        inverse_bind([0.0; 3])
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    for part in &mesh.parts {
        let pivot = metres(part.info.pivot);
        if !pivot.into_iter().all(f32::is_finite) {
            return Err(format!("{} has a non-finite pivot", part.info.name));
        }
        nodes.push(json!({ "name": part.info.name, "translation": pivot }));
        buffer
            .bytes
            .extend(inverse_bind(pivot).into_iter().flat_map(f32::to_le_bytes));
    }
    let binds_view = buffer.view(binds_start);
    let binds = buffer.accessor(binds_view, 0, joints.len(), FLOAT, "MAT4");

    for (i, part) in mesh.parts.iter().enumerate() {
        let name = &part.info.name;
        if part.triangles.is_empty() {
            return Err(format!("{name} has no triangles"));
        }
        let joint = u16::try_from(i + 1).map_err(|_| "the model has too many joints")?;
        let mut groups = BTreeMap::<&str, Vec<&Vertex>>::new();
        for tri in &part.triangles {
            groups
                .entry(&tri.material)
                .or_default()
                .extend(&tri.vertices);
        }
        let mut primitives = Vec::new();
        for (material, vertices) in groups {
            let material = *material_indices.entry(material).or_insert_with(|| {
                let index = materials.len();
                materials.push(json!({
                    "name": material,
                    "pbrMetallicRoughness": {
                        "baseColorTexture": { "index": 0 },
                        "metallicFactor": 0.0,
                    },
                }));
                index
            });
            primitives.push(
                buffer
                    .primitive(&vertices, joint, material)
                    .map_err(|e| format!("{name}: {e}"))?,
            );
        }
        meshes.push(json!({ "name": name, "primitives": primitives }));
        nodes.push(json!({ "name": name, "mesh": i, "skin": 0 }));
    }

    let image_start = buffer.align();
    PngEncoder::new(&mut buffer.bytes)
        .write_image(
            colour.as_raw(),
            colour.width(),
            colour.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("encoding the colour atlas: {e}"))?;
    let image_view = buffer.view(image_start);
    let root = json!({
        "asset": { "version": "2.0", "generator": "mesh-recipe" },
        "scene": 0,
        "scenes": [{ "nodes": roots }],
        "nodes": nodes,
        "meshes": meshes,
        "skins": [{ "skeleton": 0, "joints": joints, "inverseBindMatrices": binds }],
        "materials": materials,
        "textures": [{ "source": 0 }],
        "images": [{ "name": "colour", "bufferView": image_view, "mimeType": "image/png" }],
        "buffers": [{ "byteLength": buffer.bytes.len() }],
        "bufferViews": buffer.views,
        "accessors": buffer.accessors,
    });
    let mut json = serde_json::to_vec(&root).map_err(|e| format!("writing the GLB: {e}"))?;
    json.resize(json.len().next_multiple_of(4), b' ');
    buffer.align();

    let total = 12 + 8 + json.len() + 8 + buffer.bytes.len();
    let size = u32::try_from(total).map_err(|_| "the file is too large for a GLB")?;
    let mut out = Vec::with_capacity(total);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend((buffer.bytes.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(buffer.bytes);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    const BOX: &str = "parts:\n  - name: block\n    role: body\n    shapes:\n      - {type: box, size: [1,1,1], material: paint}\n";

    fn word(bytes: &[u8], at: usize) -> usize {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
    }

    fn chunks(bytes: &[u8]) -> (Value, &[u8]) {
        assert_eq!(&bytes[..4], b"glTF");
        assert_eq!(word(bytes, 4), 2);
        assert_eq!(word(bytes, 8), bytes.len());
        let json_size = word(bytes, 12);
        assert_eq!(json_size % 4, 0);
        assert_eq!(&bytes[16..20], b"JSON");
        let bin_at = 20 + json_size;
        let bin_size = word(bytes, bin_at);
        assert_eq!(bin_size % 4, 0);
        assert_eq!(&bytes[bin_at + 4..bin_at + 8], b"BIN\0");
        assert_eq!(bin_at + 8 + bin_size, bytes.len());
        (
            serde_json::from_slice(&bytes[20..bin_at]).unwrap(),
            &bytes[bin_at + 8..],
        )
    }

    fn index(value: &Value) -> usize {
        usize::try_from(value.as_u64().unwrap()).unwrap()
    }

    // Compare at the FLOAT accessor's precision after the JSON round trip.
    fn xyz(value: &Value) -> [f32; 3] {
        serde_json::from_value(value.clone()).unwrap()
    }

    fn element<'a>(
        root: &Value,
        bin: &'a [u8],
        accessor: &Value,
        row: usize,
        size: usize,
    ) -> &'a [u8] {
        let a = &root["accessors"][index(accessor)];
        let view = &root["bufferViews"][index(&a["bufferView"])];
        assert!(row < index(&a["count"]));
        let stride = view["byteStride"].as_u64().map_or(size, |s| s as usize);
        let at = index(&view["byteOffset"]) + index(&a["byteOffset"]) + row * stride;
        &bin[at..at + size]
    }

    fn floats<const N: usize>(root: &Value, bin: &[u8], accessor: &Value, row: usize) -> [f32; N] {
        let bytes = element(root, bin, accessor, row, N * 4);
        std::array::from_fn(|i| f32::from_le_bytes(bytes[i * 4..(i + 1) * 4].try_into().unwrap()))
    }

    #[test]
    fn box_keeps_its_winding_axes_scale_and_atlas() {
        let mesh = crate::build(BOX).unwrap();
        let atlas = RgbaImage::from_fn(2, 2, |x, y| Rgba([x as u8 * 80, y as u8 * 100, 30, 255]));
        let bytes = glb(&mesh, &atlas).unwrap();
        let (root, bin) = chunks(&bytes);
        let bounds = METRES_PER_WORLD_UNIT * 0.5;
        let p = &root["meshes"][0]["primitives"][0];
        let a = &p["attributes"];
        let pos = &root["accessors"][index(&a["POSITION"])];
        assert_eq!(xyz(&pos["min"]), [-bounds; 3]);
        assert_eq!(xyz(&pos["max"]), [bounds; 3]);
        assert_eq!(pos["count"], 36);
        assert_eq!(root["materials"][0]["name"], "paint");

        for (i, v) in mesh.parts[0]
            .triangles
            .iter()
            .flat_map(|t| t.vertices)
            .enumerate()
        {
            let [x, y, z] = v.position;
            assert_eq!(
                floats::<3>(&root, bin, &a["POSITION"], i),
                [x, z, -y].map(|c| c * 3.048)
            );
            let [x, y, z] = v.normal;
            assert_eq!(floats::<3>(&root, bin, &a["NORMAL"], i), [x, z, -y]);
            let [x, y, z, w] = v.tangent;
            assert_eq!(floats::<4>(&root, bin, &a["TANGENT"], i), [x, z, -y, w]);
            assert_eq!(floats::<2>(&root, bin, &a["TEXCOORD_0"], i), v.uv);
        }

        let image_view = &root["bufferViews"][index(&root["images"][0]["bufferView"])];
        let at = index(&image_view["byteOffset"]);
        let png = &bin[at..at + index(&image_view["byteLength"])];
        assert_eq!(image::load_from_memory(png).unwrap().to_rgba8(), atlas);
    }

    #[test]
    fn every_part_keeps_its_own_pivot_and_each_material_gets_a_primitive() {
        let mut mesh = crate::build(BOX).unwrap();
        let mut cap = mesh.parts[0].clone();
        cap.info.name = "cap".into();
        cap.info.pivot = [0.25, -0.5, 0.75];
        for v in cap.triangles.iter_mut().flat_map(|t| &mut t.vertices) {
            v.position[2] += 1.5;
        }
        cap.triangles[0].material = "trim".into();
        mesh.parts.push(cap);
        let atlas = RgbaImage::from_pixel(1, 1, Rgba([255; 4]));
        let bytes = glb(&mesh, &atlas).unwrap();
        let (root, bin) = chunks(&bytes);

        assert_eq!(root["scenes"][0]["nodes"], json!([0, 3, 4]));
        let nodes = &root["nodes"];
        assert_eq!(nodes[0]["children"], json!([1, 2]));
        assert_eq!(nodes[3]["name"], "block");
        assert_eq!(nodes[4]["name"], "cap");
        assert_eq!(nodes[4]["mesh"], 1);
        assert_eq!(nodes[4]["skin"], 0);
        assert_eq!(nodes[2]["name"], "cap");
        let pivot = [0.25_f32, -0.5, 0.75].map(|c| c * 3.048);
        assert_eq!(xyz(&nodes[2]["translation"]), pivot);
        let skin = &root["skins"][0];
        assert_eq!(skin["joints"], json!([0, 1, 2]));
        let bind = floats::<16>(&root, bin, &skin["inverseBindMatrices"], 2);
        assert_eq!(bind[12..], [-pivot[0], -pivot[1], -pivot[2], 1.0]);

        let primitives = root["meshes"][1]["primitives"].as_array().unwrap();
        assert_eq!(primitives.len(), 2);
        for (p, name) in primitives.iter().zip(["paint", "trim"]) {
            let material = &root["materials"][index(&p["material"])];
            assert_eq!(material["name"], name);
            assert_eq!(
                material["pbrMetallicRoughness"]["baseColorTexture"]["index"],
                0
            );
            let joints = &p["attributes"]["JOINTS_0"];
            let weights = &p["attributes"]["WEIGHTS_0"];
            assert_eq!(element(&root, bin, joints, 0, 8), &[2, 0, 0, 0, 0, 0, 0, 0]);
            assert_eq!(floats::<4>(&root, bin, weights, 0), [1.0, 0.0, 0.0, 0.0]);
        }
    }
}
