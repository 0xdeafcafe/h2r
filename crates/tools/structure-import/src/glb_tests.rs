use super::*;
use crate::scene::{Material, Picture, Triangle};

fn picture() -> Picture {
    let rgba = (0..4 * 4 * 4).map(|i| (i * 7 % 251) as u8).collect::<Vec<_>>();
    let mut rgba = rgba;
    for px in rgba.chunks_mut(4) {
        px[3] = 255;
    }
    Picture { name: "bricks".into(), width: 4, height: 4, rgba }
}

fn scene() -> Scene {
    Scene {
        up: Up::Z,
        metres: Some(3.048),
        materials: vec![
            Material {
                name: "wall".into(),
                colour: [1.0, 1.0, 1.0, 1.0],
                picture: Some(picture()),
                two_sided: false,
                cut_out: true,
            },
            Material {
                name: "glass".into(),
                colour: [0.25, 0.5, 0.75, 1.0],
                picture: None,
                two_sided: true,
                cut_out: false,
            },
        ],
        meshes: vec![
            Mesh {
                name: "a".into(),
                object: None,
                positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 3.0]],
                normals: vec![[0.0, 0.0, 1.0]; 4],
                uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
                triangles: vec![
                    Triangle { vertices: [0, 1, 2], material: Some(0) },
                    Triangle { vertices: [0, 2, 3], material: Some(1) },
                ],
            },
            Mesh {
                name: "b".into(),
                object: None,
                positions: vec![[5.0, 1.0, 1.0], [6.0, 1.0, 2.0], [5.0, 4.0, 1.5]],
                normals: vec![],
                uvs: vec![],
                triangles: vec![Triangle { vertices: [0, 1, 2], material: None }],
            },
        ],
        notes: vec![],
    }
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

#[test]
fn header_and_chunks() {
    let bytes = write(&scene()).unwrap();
    assert_eq!(&bytes[0..4], b"glTF");
    assert_eq!(word(&bytes, 4), 2);
    assert_eq!(word(&bytes, 8) as usize, bytes.len());
    let jl = word(&bytes, 12) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    assert_eq!(jl % 4, 0);
    let bin_at = 20 + jl;
    let bl = word(&bytes, bin_at) as usize;
    assert_eq!(&bytes[bin_at + 4..bin_at + 8], b"BIN\0");
    assert_eq!(bl % 4, 0);
    assert_eq!(bin_at + 8 + bl, bytes.len());
    let json: Value = serde_json::from_slice(&bytes[20..20 + jl]).unwrap();
    assert_eq!(json["asset"]["version"], "2.0");
    assert_eq!(json["meshes"].as_array().unwrap().len(), 2);
    assert_eq!(json["meshes"][0]["primitives"].as_array().unwrap().len(), 2);
}

#[test]
fn round_trips_through_the_reader() {
    let original = scene();
    let bytes = write(&original).unwrap();
    let back = crate::gltf::read(&bytes, None).unwrap();
    assert_eq!(back.triangles(), original.triangles());
    assert_eq!(back.materials.len(), original.materials.len());
    for (a, b) in original.materials.iter().zip(&back.materials) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.two_sided, b.two_sided);
        assert_eq!(a.cut_out, b.cut_out);
        for k in 0..4 {
            assert!((a.colour[k] - b.colour[k]).abs() < 1e-6);
        }
    }
    let pic = back.materials[0].picture.as_ref().expect("picture");
    assert_eq!(pic.rgba, picture().rgba);
    assert_eq!((pic.width, pic.height), (4, 4));
    assert!(back.materials[1].picture.is_none());

    // Positions turned to Y up and scaled to metres, in the reader's own unit.
    assert_eq!(back.up, Up::Y);
    let k = back.metres.unwrap_or(1.0);
    let read: Vec<[[f32; 3]; 3]> = back
        .meshes
        .iter()
        .flat_map(|m| {
            m.triangles
                .iter()
                .map(|t| t.vertices.map(|v| m.positions[v as usize].map(|c| c * k)))
        })
        .collect();
    for m in &original.meshes {
        for t in &m.triangles {
            let want = t
                .vertices
                .map(|v| turn(m.positions[v as usize], Up::Z).map(|c| c * 3.048));
            let found = read.iter().any(|r| {
                (0..3).all(|i| (0..3).all(|c| (r[i][c] - want[i][c]).abs() < 1e-5))
            });
            assert!(found, "triangle {want:?} not read back");
        }
    }
}

#[test]
fn identical_pictures_are_written_once() {
    let mut s = scene();
    let mut second = s.materials[0].clone();
    second.name = "wall2".into();
    s.materials.push(second);
    let bytes = write(&s).unwrap();
    let jl = word(&bytes, 12) as usize;
    let json: Value = serde_json::from_slice(&bytes[20..20 + jl]).unwrap();
    assert_eq!(json["images"].as_array().unwrap().len(), 1);
    assert_eq!(json["materials"].as_array().unwrap().len(), 3);
}

#[test]
fn no_triangles_is_refused() {
    let mut s = scene();
    for m in &mut s.meshes {
        m.triangles.clear();
    }
    assert!(matches!(write(&s), Err(Error::Write(_))));
}
