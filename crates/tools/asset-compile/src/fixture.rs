//! Invented source meshes and local donors for the compiler and consumers.
//!
//! Tests using this module install the game's tag definitions before calling
//! the fixture, as they do for a real package build.

use std::io::Cursor;

use asset_flow::marks::{Side, Sits};
use asset_flow::{Drive, Mark, Part, Role, Seat, Start, Wheel};
use content_kit::brought::{Bone, Face, Paint, Part as MeshPart, Vertex};
use content_kit::texture::Rgba;
use map::Map;
use tags::defs::{Defs, default_record, to_built};

use crate::*;

fn add(set: &mut TagSet, group: [u8; 4], path: &str, data: Block) -> TagId {
    let group = FourCC(group);
    set.add_group(group, None, None);
    set.add_tag(group, path, TagPayload::Built(data)).unwrap()
}

fn blank(group: [u8; 4]) -> Block {
    let def = Defs::builtin()
        .group(FourCC(group))
        .expect("the fixture tag definition");
    to_built(def, &default_record(def), &mut |_| None).expect("the fixture's defaults")
}

pub fn vehicle(drive: Drive) -> (TagSet, Shading, Asset, Brought) {
    let bytes = content_kit::fixture::fixture(0);
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let shading = Shading::read(&mut map).unwrap();
    let mut tags = TagSet::from_map(&mut map).unwrap();
    content_kit::kit::make_index_room(&mut tags);
    let mut asset = Asset::new(
        "fixture",
        Kind::Vehicle,
        Start::From("vehi:fixtures\\donor".into()),
    )
    .unwrap();
    asset.physics.drive = drive;

    let mut model = Brought {
        name: "fixture".into(),
        bones: vec![Bone {
            name: "body".into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
        }],
        paints: vec![Paint {
            name: "fixture".into(),
            picture: Rgba {
                width: 4,
                height: 4,
                pixels: vec![255; 64],
            },
        }],
        parts: vec![tetra("body", [0.0, 0.0, 0.5], 0.4)],
        mass: Some(23.0),
    };
    asset.model.parts.push(Part {
        name: "body".into(),
        role: Role::Body,
        pivot: [0.0; 3],
    });
    let mut sources = Vec::new();
    if matches!(drive, Drive::Wheels | Drive::Tracks) {
        for (i, [x, y]) in [[1.0, 0.7], [1.0, -0.7], [-1.0, 0.7], [-1.0, -0.7]]
            .into_iter()
            .enumerate()
        {
            let name = format!("wheel_{i}");
            let at = [x, y, 0.25];
            asset.model.parts.push(Part {
                name: name.clone(),
                role: Role::Wheel,
                pivot: at,
            });
            asset.physics.marks.push(Mark {
                name: name.clone(),
                at,
                facing: 0.0,
                on: Some(name.clone()),
                what: What::Wheel(Wheel {
                    radius: 0.25,
                    width: 0.16,
                    driven: true,
                    steers: if x > 0.0 { 28.0 } else { 0.0 },
                    spring: 0.1,
                }),
            });
            model.parts.push(tetra(&name, at, 0.25));
            let mut row = Block::zeroed(0x4c);
            set_sid(&mut row, 0, &name);
            row.put_f32(0xc, 0.25).put_u32(4, 2);
            sources.push(row);
        }
    }
    let mut lifts = Vec::new();
    if drive == Drive::Hover {
        for (i, at) in [[0.8, 0.0, 0.35], [-0.6, 0.6, 0.35], [-0.6, -0.6, 0.35]]
            .into_iter()
            .enumerate()
        {
            let name = format!("lift_{i}");
            asset.physics.marks.push(Mark {
                name: name.clone(),
                at,
                facing: 0.0,
                on: None,
                what: What::Lift { radius: 0.2 },
            });
            let mut row = Block::zeroed(0x4c);
            row.put_f32(8, 1.3).put_f32(0x10, 0.5);
            set_sid(&mut row, 0, &name);
            lifts.push(row);
        }
    }
    let mut seat_templates = Vec::new();
    for (i, (role, label, flags)) in [
        (Sits::Driver, "fixture_d", 4),
        (Sits::Passenger, "fixture_p", 32),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("rider_{i}");
        asset.physics.marks.push(Mark {
            name: name.clone(),
            at: [0.0, i as f32 * 0.15, 0.65],
            facing: 0.0,
            on: None,
            what: What::Seat(Seat {
                role,
                enter: Some([0.0, 0.6, 0.0]),
                from: Some(Side::Left),
                reach: 0.5,
                moves_like: Some(label.into()),
            }),
        });
        let mut row = Block::zeroed(0xb0);
        row.put_u32(0, flags);
        set_sid(&mut row, 4, label);
        set_sid(&mut row, 8, &name);
        seat_templates.push(row);
    }
    let mut graph = blank(*b"jmad");
    let mut modes = Vec::new();
    for name in ["fixture_d", "fixture_p"] {
        let mut mode = Block::zeroed(0x14);
        set_sid(&mut mode, 0, name);
        let mut class = Block::zeroed(0x14);
        let mut kind = Block::zeroed(0x34);
        let mut action = Block::zeroed(8);
        action.put_u16(4, u16::MAX);
        set_rows(&mut kind, 4, 8, 4, vec![action]);
        set_rows(&mut class, 4, 0x34, 4, vec![kind]);
        set_rows(&mut mode, 4, 0x14, 4, vec![class]);
        modes.push(mode);
    }
    set_rows(&mut graph, 0x34, 0x14, 4, modes);
    set_rows(&mut graph, 0x2c, 0x6c, 4, vec![Block::zeroed(0x6c)]);
    set_rows(&mut graph, 0xc, 0x20, 4, vec![Block::zeroed(0x20); model.bones.len()]);
    let jmad = add(&mut tags, *b"jmad", "fixtures\\animation", graph);
    let donor_marks: Vec<_> = asset
        .physics
        .marks
        .iter()
        .map(|m| brought::RigMarker {
            name: m.name.clone(),
            node: 0,
            translation: m.at,
            rotation: [0.0, 0.0, 0.0, 1.0],
        })
        .collect();
    let (donor_model, _) = brought::install_rigged(
        &mut tags,
        &shading,
        "fixtures\\donor",
        &model,
        Some(brought::Motion { id: jmad, graph: None }),
        &donor_marks,
        &[],
    )
    .unwrap();
    let mut damage = Block::zeroed(0xf8);
    damage.put_f32(0x28, 100.0);
    set_rows(&mut damage, 0xbc, 0x38, 4, vec![Block::zeroed(0x38)]);
    set_rows(
        built_mut(&mut tags, donor_model.model).unwrap(),
        0x60,
        0xf8,
        4,
        vec![damage],
    );
    let mut source = blank(*b"vehi");
    source
        .put_f32(4, 1.3)
        .put_f32(0x2b4, 0.12)
        .put_u16(0x1f0, donor::drive_type(drive));
    set_ref(&mut source, 0x34, Some(donor_model.model));
    set_rows(&mut source, 0x1b8, 8, 4, vec![Block::zeroed(8)]);
    set_rows(&mut source, 0x1c8, 0xb0, 4, seat_templates);
    set_rows(&mut source, 0x2e8, 0x4c, 4, lifts);
    set_rows(&mut source, 0x2f0, 0x4c, 4, sources);
    add(&mut tags, *b"vehi", "fixtures\\donor", source);
    let mut unit = blank(*b"bipd");
    set_ref(&mut unit, 0x34, Some(donor_model.model));
    let unit = add(&mut tags, *b"bipd", "fixtures\\unit", unit);
    let mut rep = Block::zeroed(0xbc);
    set_ref(&mut rep, 0xb0, Some(unit));
    let mut globals = blank(*b"matg");
    set_rows(&mut globals, 0x138, 0xbc, 4, vec![rep]);
    tags.globals = add(&mut tags, *b"matg", "fixtures\\globals", globals);
    (tags, shading, asset, model)
}

fn tetra(name: &str, at: [f32; 3], radius: f32) -> MeshPart {
    let vertices = [
        [-0.8, -0.6, -1.0],
        [0.8, -0.6, -1.0],
        [0.0, 0.8, -1.0],
        [0.0, 0.0, 1.0],
    ]
    .into_iter()
    .map(|p| Vertex {
        position: std::array::from_fn(|i| at[i] + radius * p[i]),
        normal: [0.0, 0.0, 1.0],
        uv: [p[0], p[1]],
        bones: [(0, 1.0), (-1, 0.0), (-1, 0.0), (-1, 0.0)],
    })
    .collect();
    let faces = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]]
        .into_iter()
        .map(|vertices| Face { vertices, paint: 0 })
        .collect();
    MeshPart {
        name: name.into(),
        vertices,
        faces,
    }
}
