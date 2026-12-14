use serde_json::{Value, json};

use super::*;

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn pad4(mut bytes: Vec<u8>) -> Vec<u8> {
    while bytes.len() % 4 != 0 {
        bytes.push(0);
    }
    bytes
}

/// A 2 by 2 PNG.
fn png() -> Vec<u8> {
    let p = Picture {
        name: "pic".to_owned(),
        width: 2,
        height: 2,
        rgba: (0..16).map(|i| i * 10).collect(),
    };
    picture::encode_png(&p).unwrap()
}

/// A quad of two triangles with normals and texture coordinates, then the
/// picture; the document with a buffer of `buffer_uri` (none: the GLB's).
fn quad(buffer_uri: Option<&str>) -> (Value, Vec<u8>) {
    let mut bin = floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0]);
    bin.extend(floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]));
    bin.extend(floats(&[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]));
    bin.extend([0u16, 1, 2, 0, 2, 3].iter().flat_map(|i| i.to_le_bytes()));
    let image_at = bin.len();
    let image = png();
    let image_len = image.len();
    bin.extend(image);
    let bin = pad4(bin);
    let mut buffer = json!({ "byteLength": bin.len() });
    if let Some(uri) = buffer_uri {
        buffer["uri"] = json!(uri);
    }
    let doc = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 1] }],
        "nodes": [
            { "name": "moved", "mesh": 0, "translation": [1.0, 2.0, 3.0] },
            { "mesh": 0, "scale": [-1.0, 1.0, 1.0] }
        ],
        "meshes": [{
            "name": "quad",
            "primitives": [{
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                "indices": 3,
                "material": 0
            }]
        }],
        "materials": [{
            "name": "wall",
            "doubleSided": true,
            "pbrMetallicRoughness": {
                "baseColorFactor": [1.0, 0.5, 0.25, 1.0],
                "baseColorTexture": { "index": 0 }
            }
        }, {}],
        "textures": [{ "source": 0 }],
        "images": [{ "name": "pic", "bufferView": 4 }],
        "buffers": [buffer],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 48 },
            { "buffer": 0, "byteOffset": 48, "byteLength": 48 },
            { "buffer": 0, "byteOffset": 96, "byteLength": 32 },
            { "buffer": 0, "byteOffset": 128, "byteLength": 12 },
            { "buffer": 0, "byteOffset": image_at, "byteLength": image_len }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR" }
        ]
    });
    (doc, bin)
}

fn glb(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = serde_json::to_vec(json).unwrap();
    while text.len() % 4 != 0 {
        text.push(b' ');
    }
    let bin = pad4(bin.to_vec());
    let total = 12 + 8 + text.len() + 8 + bin.len();
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(0x4E4F_534Au32.to_le_bytes());
    out.extend(text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(0x004E_4942u32.to_le_bytes());
    out.extend(bin);
    out
}

fn base64_encode(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[test]
fn reads_a_glb_with_nodes_materials_and_a_picture() {
    let (doc, bin) = quad(None);
    let scene = read(&glb(&doc, &bin), None).unwrap();
    assert_eq!(scene.up, Up::Y);
    assert_eq!(scene.metres, Some(1.0));
    assert_eq!(scene.meshes.len(), 2);

    let moved = &scene.meshes[0];
    assert_eq!(moved.name, "moved");
    assert_eq!(moved.positions[0], [1.0, 2.0, 3.0]);
    assert_eq!(moved.positions[2], [2.0, 3.0, 3.0]);
    assert_eq!(moved.normals[0], [0.0, 0.0, 1.0]);
    assert_eq!(moved.uvs[1], [1.0, 1.0]);
    assert_eq!(moved.triangles.len(), 2);
    assert_eq!(moved.triangles[0].vertices, [0, 1, 2]);
    assert_eq!(moved.triangles[1].vertices, [0, 2, 3]);
    assert_eq!(moved.triangles[0].material, Some(0));

    let mirrored = &scene.meshes[1];
    assert_eq!(mirrored.name, "quad");
    assert_eq!(mirrored.positions[1], [-1.0, 0.0, 0.0]);
    assert_eq!(mirrored.triangles[0].vertices, [0, 2, 1]);
    assert_eq!(mirrored.triangles[1].vertices, [0, 3, 2]);
    assert_eq!(mirrored.normals[0], [0.0, 0.0, 1.0]);

    assert_eq!(scene.materials.len(), 2);
    let wall = &scene.materials[0];
    assert_eq!(wall.name, "wall");
    assert_eq!(wall.colour, [1.0, 0.5, 0.25, 1.0]);
    assert!(wall.two_sided);
    let p = wall.picture.as_ref().unwrap();
    assert_eq!((p.name.as_str(), p.width, p.height), ("pic", 2, 2));
    assert_eq!(p.rgba[..4], [0, 10, 20, 30]);
    assert_eq!(scene.materials[1].name, "material_1");
    assert_eq!(scene.materials[1].colour, [1.0; 4]);
    assert!(scene.materials[1].picture.is_none());
}

#[test]
fn reads_a_gltf_with_a_data_uri_buffer() {
    let (doc, bin) = quad(Some("placeholder"));
    let uri = format!("data:application/octet-stream;base64,{}", base64_encode(&bin));
    let mut doc = doc;
    doc["buffers"][0]["uri"] = json!(uri);
    let scene = read(doc.to_string().as_bytes(), None).unwrap();
    assert_eq!(scene.meshes.len(), 2);
    assert_eq!(scene.triangles(), 4);
    assert!(scene.materials[0].picture.is_some());
}

#[test]
fn refuses_a_required_compression_extension() {
    let doc = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["KHR_draco_mesh_compression"],
        "extensionsRequired": ["KHR_draco_mesh_compression"]
    });
    match read(doc.to_string().as_bytes(), None) {
        Err(Error::Unsupported(what)) => {
            assert!(what.contains("KHR_draco_mesh_compression"));
            assert!(what.contains("without compression"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn notes_a_used_extension_and_a_skipped_mode() {
    let (mut doc, bin) = quad(None);
    doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    doc["meshes"][0]["primitives"][0]["mode"] = json!(1);
    let scene = read(&glb(&doc, &bin), None).unwrap();
    assert!(scene.meshes.is_empty());
    assert!(scene.notes.iter().any(|n| n.contains("KHR_texture_transform")));
    assert!(scene.notes.iter().any(|n| n.contains("mode 1")));
}

#[test]
fn refuses_a_sparse_position_accessor() {
    let (mut doc, bin) = quad(None);
    doc["accessors"][0]["sparse"] = json!({ "count": 1 });
    assert!(matches!(read(&glb(&doc, &bin), None), Err(Error::Unsupported(_))));
}

#[test]
fn a_picture_that_does_not_decode_is_a_note() {
    let (mut doc, bin) = quad(None);
    doc["bufferViews"][4]["byteLength"] = json!(4);
    let scene = read(&glb(&doc, &bin), None).unwrap();
    assert!(scene.materials[0].picture.is_none());
    assert!(scene.notes.iter().any(|n| n.contains("image 0")));
}

#[test]
fn a_file_with_everything_inside_stands_alone() {
    let (doc, bin) = quad(None);
    let (scene, alone) = read_whole(&glb(&doc, &bin), None).unwrap();
    assert!(alone);
    assert_eq!(scene, read(&glb(&doc, &bin), None).unwrap());

    let uri = format!("data:application/octet-stream;base64,{}", base64_encode(&bin));
    let mut doc = doc;
    doc["buffers"][0]["uri"] = json!(uri);
    assert!(read_whole(doc.to_string().as_bytes(), None).unwrap().1);
}

#[test]
fn a_file_that_names_a_file_beside_it_does_not_stand_alone() {
    let dir = std::env::temp_dir().join(format!("structure-import-beside-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (doc, bin) = quad(Some("quad.bin"));
    std::fs::write(dir.join("quad.bin"), &bin).unwrap();
    std::fs::write(dir.join("quad.gltf"), doc.to_string()).unwrap();
    let (scene, kept) = crate::read_kept(&dir.join("quad.gltf")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(scene.triangles(), 4);
    assert_eq!(kept, None);
}

#[test]
fn a_glb_read_from_a_file_keeps_the_file_bytes() {
    let dir = std::env::temp_dir().join(format!("structure-import-kept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (doc, bin) = quad(None);
    let file = glb(&doc, &bin);
    std::fs::write(dir.join("quad.glb"), &file).unwrap();
    let (scene, kept) = crate::read_kept(&dir.join("quad.glb")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let kept = kept.expect("a GLB that stands alone is kept");
    assert_eq!(kept, file);
    assert_eq!(read(&kept, None).unwrap(), scene);
}
