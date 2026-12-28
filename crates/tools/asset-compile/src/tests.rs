use std::io::Cursor;

use asset_flow::marks::{Side, Sits};
use asset_flow::{Drive, Mark, Part, Role, Seat, Start, Wheel};
use content_kit::brought::{Bone, Face, Paint, Part as MeshPart, Vertex};
use content_kit::texture::Rgba;
use map::Map;

use super::*;

tag_defs_data::install_for_tests!();

fn add(set: &mut TagSet, group: [u8; 4], path: &str, data: Block) -> TagId {
    let group = FourCC(group);
    set.add_group(group, None, None);
    set.add_tag(group, path, TagPayload::Built(data)).unwrap()
}

fn fixture(drive: Drive) -> (TagSet, Shading, Asset, Brought) {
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
                width: 2,
                height: 2,
                pixels: vec![255; 16],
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
    let mut graph = Block::zeroed(0xbc);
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
        Some(jmad),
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
    let mut source = Block::zeroed(0x300);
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
    let mut unit = Block::zeroed(0x314);
    set_ref(&mut unit, 0x34, Some(donor_model.model));
    let unit = add(&mut tags, *b"bipd", "fixtures\\unit", unit);
    let mut rep = Block::zeroed(0xbc);
    set_ref(&mut rep, 0xb0, Some(unit));
    let mut globals = Block::zeroed(0x1f0);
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

fn read(tags: &TagSet, asset: &Asset) -> Donor {
    Donor::read(asset, tags, |id| {
        built(tags, id).cloned().map_err(|e| e.to_string())
    })
    .unwrap()
}

#[test]
fn wheeled_tags_reopen_with_the_authored_seats_and_ground_contact() {
    let (mut tags, shading, mut asset, model) = fixture(Drive::Wheels);
    asset.physics.weight = Some(60.0);
    asset.physics.speed = Some(12.0);
    asset.physics.marks.push(Mark {
        name: "balance".into(),
        at: [0.2, 0.0, 0.3],
        facing: 0.0,
        on: None,
        what: What::Balance,
    });
    // Another passenger borrows the same rider mode but gets a separate entry.
    let mut passenger = asset.physics.marks.last_chunk::<2>().unwrap()[0].clone();
    passenger.name = "rider_extra".into();
    asset.physics.marks.push(passenger);
    let donor = read(&tags, &asset);
    let path = asset.tag_path();
    let (added, report) = install(&mut tags, &shading, &path, &model, &asset, &donor).unwrap();
    assert_eq!(report.checks.seats_with_entry_and_animation, 3);
    assert_eq!(report.checks.wheel_clearance_metres.len(), 4);
    assert_eq!(report.checks.centre_of_mass, [0.2, 0.0, 0.3]);
    assert!(
        report
            .borrowed
            .iter()
            .any(|b| b.slot == "vehicle animation graph")
    );
    let (bytes, _) = tags.build().unwrap();
    let map = Map::from_reader(Cursor::new(bytes)).unwrap();
    for (group, path, id) in added.tags {
        assert!(
            map.tags()
                .iter()
                .any(|t| t.id == id && t.group == group && t.name.as_deref() == Some(&path))
        );
    }
}

#[test]
fn rejects_a_floating_wheel_and_rolls_back_tags_and_raw() {
    let (mut tags, shading, mut asset, model) = fixture(Drive::Wheels);
    asset.model.parts[1].pivot[2] += 0.05;
    asset.physics.marks[0].at[2] += 0.05;
    let donor = read(&tags, &asset);
    let before = (tags.slots.len(), tags.raw.len());
    let refused = install(
        &mut tags,
        &shading,
        &asset.tag_path(),
        &model,
        &asset,
        &donor,
    )
    .unwrap_err();
    assert_eq!(refused.field, "wheel_0");
    assert_eq!((tags.slots.len(), tags.raw.len()), before);
}

#[test]
fn rejects_balance_outside_ground_contacts_and_missing_seat_entry() {
    let (mut tags, shading, mut asset, model) = fixture(Drive::Tracks);
    asset.physics.marks.push(Mark {
        name: "balance".into(),
        at: [3.0, 0.0, 0.6],
        facing: 0.0,
        on: None,
        what: What::Balance,
    });
    let donor = read(&tags, &asset);
    assert_eq!(
        install(
            &mut tags,
            &shading,
            &asset.tag_path(),
            &model,
            &asset,
            &donor
        )
        .unwrap_err()
        .field,
        "balance"
    );
    for mark in &mut asset.physics.marks {
        if let What::Seat(seat) = &mut mark.what {
            seat.enter = None;
        }
    }
    assert_eq!(
        install(
            &mut tags,
            &shading,
            &asset.tag_path(),
            &model,
            &asset,
            &donor
        )
        .unwrap_err()
        .field,
        "rider_0"
    );
}

#[test]
fn hover_writes_lift_rays_and_flight_inherits_whole_body_thrust() {
    for drive in [Drive::Hover, Drive::Fly] {
        let (mut tags, shading, asset, model) = fixture(drive);
        let donor = read(&tags, &asset);
        let path = asset.tag_path();
        install(&mut tags, &shading, &path, &model, &asset, &donor).unwrap();
        let data = built(&tags, tags.find(FourCC(*b"vehi"), &path).unwrap()).unwrap();
        assert_eq!(
            rows(data, 0x2e8, 0x4c).unwrap().len(),
            if drive == Drive::Hover { 3 } else { 0 }
        );
        assert_eq!(
            rows(data, 0x2f8, 0x2a0).unwrap().len(),
            usize::from(drive == Drive::Hover)
        );
    }
}

#[test]
fn a_lost_part_gets_a_damage_state_and_empty_render_and_shot_permutations() {
    let (mut tags, shading, mut asset, model) = fixture(Drive::Wheels);
    asset.damage.health = Some(150.0);
    asset
        .damage
        .loses
        .insert(asset_flow::Hurt::Major, BTreeSet::from(["wheel_1".into()]));
    let donor = read(&tags, &asset);
    let path = asset.tag_path();
    let (added, _) = install(&mut tags, &shading, &path, &model, &asset, &donor).unwrap();
    let hlmt = built(&tags, added.model).unwrap();
    let damage = rows(hlmt, 0x60, 0xf8).unwrap().remove(0);
    assert_eq!(float(&damage, 0x28), 150.0);
    let section = rows(&damage, 0xbc, 0x38).unwrap().remove(0);
    let response = rows(&section, 0xc, 0x50).unwrap().remove(0);
    assert_eq!(sid(&response, 0x1c, &[]), "wheel_1");
    assert_eq!(u16_at(&response, 0x20), 3);
    let region = rows(hlmt, 0x70, 0x10)
        .unwrap()
        .into_iter()
        .find(|r| sid(r, 0, &[]) == "wheel_1")
        .unwrap();
    let permutation = rows(&region, 8, 8).unwrap().pop().unwrap();
    assert_eq!(sid(&permutation, 0, &[]), "lost");
    let shots = built(&tags, tags.find(FourCC(*b"coll"), &path).unwrap()).unwrap();
    let hit_regions = rows(shots, 0x1c, 0xc).unwrap();
    let hidden = &rows(&hit_regions[region.bytes[4] as usize], 4, 0x14).unwrap()
        [permutation.bytes[5] as usize];
    assert!(rows(hidden, 4, 0x44).unwrap().is_empty());
    let vehi = built(&tags, tags.find(FourCC(*b"vehi"), &path).unwrap()).unwrap();
    let friction = rows(vehi, 0x2f0, 0x4c).unwrap();
    let contact = &friction[1];
    assert_eq!(sid(contact, 0x44, &[]), "wheel_1");
    assert_eq!(u16_at(contact, 0x42), 3);
    assert_ne!(u32_at(contact, 4) & (1 << 5), 0);
}

#[test]
fn reads_retail_drive_sources_when_the_disc_is_present() -> Result<(), Box<dyn std::error::Error>> {
    use std::fs::File;
    use std::io::BufReader;
    use tags::schema::{Relocator, Schema};
    let disc = std::env::var_os("H2_DISC")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("../../../../disc/halo2.iso"));
    if !disc.is_file() {
        eprintln!("Skipping vehicle donor test because H2_DISC is absent");
        return Ok(());
    }
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&disc)?))?;
    let level = iso
        .entries()?
        .into_iter()
        .find(|e| !e.is_dir && e.path.rsplit(['/', '\\']).next() == Some("coagulation.map"))
        .ok_or("the disc has no coagulation.map")?;
    let start = iso.partition_offset() + u64::from(level.sector) * xiso::SECTOR;
    let mut map = Map::from_region(
        BufReader::new(File::open(disc)?),
        start,
        u64::from(level.size),
    )?;
    let reader = Relocator::new(Schema::builtin(), &mut map)?;
    let tags = TagSet::from_map_streamed(&mut map)?;
    for (name, drive) in [
        ("warthog", Drive::Wheels),
        ("scorpion", Drive::Tracks),
        ("ghost", Drive::Hover),
        ("banshee", Drive::Fly),
    ] {
        let path = format!(r"objects\vehicles\{name}\{name}");
        let mut asset = Asset::new(
            "fixture",
            Kind::Vehicle,
            Start::From(format!("vehi:{path}")),
        )?;
        asset.physics.drive = drive;
        asset.physics.marks.push(Mark {
            name: "fixture_driver".into(),
            at: [0.0; 3],
            facing: 0.0,
            on: None,
            what: What::Seat(Seat {
                role: Sits::Driver,
                enter: None,
                from: None,
                reach: 1.0,
                moves_like: None,
            }),
        });
        let donor = Donor::read(&asset, &tags, |id| {
            reader.to_built(id).map_err(|e| e.to_string())
        })?;
        assert_eq!(u16_at(&donor.vehicle, 0x1f0), donor::drive_type(drive));
        assert!(donor.mass > 0.0);
        let row = rows(&donor.vehicle, 0x1c8, 0xb0)?
            .into_iter()
            .find(|row| u32_at(row, 0) & 4 != 0)
            .ok_or("the donor has no driver")?;
        let label = sid(&row, 4, &donor.strings);
        assert!(
            donor.rider_modes.contains_key(&label),
            "{name}: no rider mode {label}"
        );
    }
    Ok(())
}
