use std::io::Cursor;

use asset_flow::{Kind, Mark, Part, Start};
use content_kit::brought::{self, Face, Paint, Vertex};
use content_kit::fixture::fixture;
use content_kit::kit::Shading;
use content_kit::texture::Rgba;
use map::build::{TagPayload, TagSet};
use map::{FourCC, Map};

use super::*;

fn donor() -> Block {
    let mut nodes = Block::zeroed(NODE_SIZE * 2);
    // Exercise both ways a rig names a bone: a string ID and a fixup.
    nodes.put_u32(0, 0x0400_0001);
    nodes.put_u16(4, u16::MAX);
    nodes.string_id(NODE_SIZE as u32, "donor_wheel");
    nodes.put_u16(NODE_SIZE + 4, 0);
    for (i, q) in [facing(90.0), IDENTITY].into_iter().enumerate() {
        for (c, v) in q.into_iter().enumerate() {
            nodes.put_f32(i * NODE_SIZE + 0x18 + 4 * c, v);
        }
        nodes.put_f32(i * NODE_SIZE + 0x28, 1.0);
    }
    let mut mode = Block::zeroed(0x74);
    mode.block(MODE_NODES, 2, nodes);
    mode
}

fn mesh_part(name: &str, at: [f32; 3]) -> brought::Part {
    let vertices = [
        [0.0, 0.0, 0.0],
        [0.2, 0.0, 0.0],
        [0.0, 0.2, 0.0],
        [0.0, 0.0, 0.2],
    ]
    .map(|p| Vertex {
        position: std::array::from_fn(|i| p[i] + at[i]),
        normal: [0.0, 0.0, 1.0],
        uv: [p[0], p[1]],
        bones: rigid(0),
    })
    .to_vec();
    let faces = [[0, 2, 1], [0, 3, 2], [0, 1, 3], [3, 1, 2]]
        .map(|vertices| Face { vertices, paint: 0 })
        .to_vec();
    brought::Part {
        name: name.into(),
        vertices,
        faces,
    }
}

fn asset_and_model() -> (Asset, Brought) {
    let mut asset = Asset::new("fixture", Kind::Vehicle, Start::Scratch).unwrap();
    asset.model.parts = [
        ("body", Role::Body, [0.0, 0.0, 0.3]),
        ("wheel", Role::Wheel, [2.0, -1.0, 0.4]),
        ("turret", Role::TurretYaw, [0.0, 0.1, 0.7]),
        ("barrel", Role::TurretPitch, [0.5, 0.1, 0.7]),
        ("door", Role::Door, [0.0, 0.2, 0.5]),
    ]
    .map(|(name, role, pivot)| Part {
        name: name.into(),
        role,
        pivot,
    })
    .to_vec();
    asset.physics.marks.push(Mark {
        name: "lift".into(),
        on: Some("door".into()),
        what: What::Lift { radius: 0.1 },
        at: [0.0, 0.3, 0.2],
        facing: 20.0,
    });
    let model = Brought {
        name: "fixture".into(),
        bones: vec![Bone {
            name: "imported_body".into(),
            parent: None,
            rotation: IDENTITY,
            translation: [0.0; 3],
        }],
        paints: vec![Paint {
            name: "paint".into(),
            picture: Rgba {
                width: 4,
                height: 4,
                pixels: vec![255; 64],
            },
        }],
        parts: asset
            .model
            .parts
            .iter()
            .map(|p| mesh_part(&p.name, p.pivot))
            .collect(),
        mass: Some(20.0),
    };
    (asset, model)
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(
        a.into_iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5),
        "{a:?} vs {b:?}"
    );
}

#[test]
fn written_markers_follow_the_fitted_parts_in_their_model_space_poses() {
    tags::defs::install(tag_defs_data::FILES);
    let strings = ["".to_owned(), "body".to_owned()];
    let (asset, model) = asset_and_model();
    let expected = [
        Marker {
            name: "wheel_alias".into(),
            at: [2.0, -1.0, 0.4],
            facing: 15.0,
            on: Some("wheel".into()),
        },
        Marker {
            name: "exhaust".into(),
            at: [0.3, 0.1, 0.9],
            facing: 70.0,
            on: Some("barrel".into()),
        },
        Marker {
            name: "lift".into(),
            at: [0.0, 0.3, 0.2],
            facing: 20.0,
            on: Some("door".into()),
        },
        Marker {
            name: "lift_alias".into(),
            at: [0.0, 0.3, 0.2],
            facing: 20.0,
            on: Some("lift".into()),
        },
    ];
    let (rigged, marks) = prepare(
        &asset,
        &model,
        &donor(),
        &strings,
        &BTreeMap::from([("wheel".into(), "donor_wheel".into())]),
        &expected,
    )
    .unwrap();
    let bones = &rigged.bones;
    assert_eq!(
        bones.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
        ["body", "donor_wheel", "turret", "barrel", "door", "lift"]
    );
    assert_eq!(bones[3].parent, Some(2));
    assert_eq!(bones[5].parent, Some(4));
    let places = rigged.places();
    for (part, at) in asset.model.parts.iter().skip(1).zip(&places[1..]) {
        close(part.pivot, at.t);
    }
    assert!(rigged.parts[1].vertices.iter().all(|v| v.bones == rigid(1)));

    let mut map = Map::from_reader(Cursor::new(fixture(0))).unwrap();
    let shading = Shading::read(&mut map).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    let path = "test\\fixture";
    brought::install_rigged(&mut set, &shading, path, &rigged, None, &marks, &["wheel"]).unwrap();
    let mode = set.find(FourCC(*b"mode"), path).unwrap();
    let TagPayload::Built(mode) = &set.tag(mode).unwrap().payload else {
        panic!("no mode tree");
    };
    let written = markers(mode, &set.strings).unwrap();
    assert_eq!(written.len(), expected.len());
    for (want, node) in expected
        .iter()
        .zip(["donor_wheel", "barrel", "lift", "lift"])
    {
        let marker = written.iter().find(|m| m.name == want.name).unwrap();
        assert_eq!(marker.node, node);
        close(marker.at, want.at);
        assert!((marker.facing - want.facing).abs() < 1e-4);
    }

    let tag = |group| {
        let id = set.find(FourCC(group), path).unwrap();
        let TagPayload::Built(block) = &set.tag(id).unwrap().payload else {
            panic!("no model tag tree");
        };
        block
    };
    let (count, polys) = array(tag(*b"phmo"), 0x70, 0x100, "polyhedra")
        .unwrap()
        .unwrap();
    assert!(count > 0);
    for row in polys.bytes.chunks_exact(0x100).take(count) {
        let half: [f32; 3] = floats(row, 0x30);
        let centre: [f32; 3] = floats(row, 0x40);
        assert!(centre[0] + half[0] < 1.0, "the wheel reaches beyond X = 2");
    }
    let (_, regions) = array(tag(*b"coll"), 0x1c, 12, "regions").unwrap().unwrap();
    assert_eq!(name(regions, 12, &set.strings, "region").unwrap(), "wheel");
    let (_, version) = array(regions, 16, 0x14, "permutations").unwrap().unwrap();
    assert!(matches!(
        array(version, 4, tags::collision::BSP_SIZE, "wheel").unwrap(),
        Some((1, _))
    ));
}

#[test]
fn a_missing_mesh_part_names_the_part_and_how_to_mend_it() {
    let (asset, mut model) = asset_and_model();
    model.parts.retain(|p| p.name != "wheel");
    let err = prepare(
        &asset,
        &model,
        &donor(),
        &["".into(), "body".into()],
        &BTreeMap::new(),
        &[],
    )
    .unwrap_err();
    assert_eq!(err.field, "wheel");
    assert!(err.fix.contains("Split this part out"));
}
