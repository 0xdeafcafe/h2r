//! Studio's compiled vehicle tags through the Halo 1 sandbox's real maker.
//! All model geometry, movement donors and levels are invented.

use std::io::Cursor;

use asset_flow::{Drive, What};
use h1_contract::physics::entry::{self, Entry};
use h1_contract::physics::{materials, phys, tail, unit, vehicle};
use h1_sim::drive_facets::{Halo1Drive, Halo1Maker};
use map::Map;
use map::build::TagPayload;
use tag_repo_build::{MapSource, SharedFiles};
use tags::repo::Value;
use tags::schema::Schema;

use super::*;

fn h1_donor(key: &TagKey, kind: DriveKind) -> [LooseTag; 2] {
    fn put(d: &mut [u8], at: usize, word: [u8; 4]) {
        d[at..at + 4].copy_from_slice(&word);
    }

    let mut phys = vec![0; phys::ROOT_LEN + phys::POWERED_LEN + phys::MASS_POINT_LEN];
    put(&mut phys, phys::MASS, 400.0f32.to_le_bytes());
    put(&mut phys, phys::POWERED_MASS_POINTS, 1u32.to_le_bytes());
    put(&mut phys, phys::MASS_POINTS, 1u32.to_le_bytes());
    let flags = if kind == DriveKind::Hover {
        1u32 << 6
    } else {
        1
    };
    put(
        &mut phys,
        phys::ROOT_LEN + phys::powered::FLAGS,
        flags.to_le_bytes(),
    );
    if kind == DriveKind::Hover {
        let lift = phys::ROOT_LEN + phys::powered::ANTIGRAVITY;
        put(&mut phys, lift, 1.5f32.to_le_bytes());
        put(&mut phys, lift + 8, 0.5f32.to_le_bytes());
    }
    let point = phys::ROOT_LEN + phys::POWERED_LEN;
    put(&mut phys, point + phys::point::MASS, 400.0f32.to_le_bytes());
    put(
        &mut phys,
        point + phys::point::FORWARD,
        1.0f32.to_le_bytes(),
    );
    put(&mut phys, point + phys::point::UP + 8, 1.0f32.to_le_bytes());
    put(&mut phys, point + phys::point::RADIUS, 0.3f32.to_le_bytes());

    let mut words = vec![0; vehicle::LEN];
    words[vehicle::TYPE..vehicle::TYPE + 2].copy_from_slice(&kind.word().to_le_bytes());
    put(
        &mut words,
        vehicle::MAXIMUM_FORWARD_SPEED,
        7.5f32.to_le_bytes(),
    );
    let donor = Entry {
        kind: entry::Kind::Vehicle,
        phys,
        words,
        unit: vec![0; unit::LEN],
        materials: vec![0; materials::TYPES * materials::WORDS_LEN],
        nodes: Vec::new(),
        player: Vec::new(),
        tail: vec![0; tail::HEAD_LEN],
    };
    donor.read().unwrap();

    let movement = k(&entry::GROUP, &key.path);
    let mut vehi = tag(b"vehi", key, TagFormat::Halo1, |_| {});
    let Body::Tree(tree) = &mut vehi.body else {
        unreachable!()
    };
    let root = &mut tree.nodes[0];
    entry::write_mark(&mut root.bytes);
    root.fields.retain(|(at, _)| *at as usize != entry::ID_AT);
    root.fields
        .push((entry::ID_AT as u32, Value::Ref(movement.clone())));
    root.fields.sort_by_key(|(at, _)| *at);

    let mut nodes = vec![Node::default()];
    let mut fields = Vec::new();
    let root = donor.root();
    for (index, bytes) in [
        donor.phys,
        donor.words,
        donor.unit,
        donor.materials,
        donor.nodes,
        donor.player,
        donor.tail,
    ]
    .into_iter()
    .enumerate()
    .filter(|(_, b)| !b.is_empty())
    {
        fields.push((entry::PARTS[index] as u32, Value::Data(nodes.len() as u32)));
        nodes.push(Node {
            count: bytes.len() as u32,
            size: 1,
            bytes,
            align: 4,
            fields: Vec::new(),
        });
    }
    nodes[0] = Node {
        size: root.len() as u32,
        bytes: root,
        count: 1,
        align: 4,
        fields,
    };
    let movement = LooseTag {
        key: movement,
        body: Body::Tree(Tree {
            nodes,
            format: TagFormat::Halo1,
            ..Tree::default()
        }),
    };
    [vehi, movement]
}

type Contact = ([f32; 3], f32, bool, bool);

fn compile(drive: Drive) -> (TagKey, Mem, Vec<Contact>, map::build::TagSet) {
    let (mut set, shading, mut asset, model) = asset_compile::fixture::vehicle(drive);
    asset.physics.weight = Some(650.0);
    for mark in &mut asset.physics.marks {
        if let What::Wheel(w) = &mut mark.what {
            w.driven = mark.at[0] > 0.0;
        }
    }
    let contacts = asset
        .physics
        .marks
        .iter()
        .filter_map(|m| match m.what {
            What::Wheel(w) => Some((m.at, w.radius, w.driven, false)),
            What::Lift { radius } => Some((m.at, radius, false, true)),
            _ => None,
        })
        .collect();
    let donor =
        asset_compile::Donor::read(&asset, &set, |id| match set.tag(id).map(|t| &t.payload) {
            Some(TagPayload::Built(block)) => Ok(block.clone()),
            _ => Err("fixture donor block is missing".into()),
        })
        .unwrap();
    let path = asset.tag_path();
    asset_compile::install(&mut set, &shading, &path, &model, &asset, &donor).unwrap();
    let (bytes, _) = set.build().unwrap();
    let map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let mut shared = SharedFiles::default();
    let mut source = MapSource::new(Schema::builtin(), map, &mut shared).unwrap();
    let mut tags = [b"vehi", b"hlmt", b"mode", b"phmo"]
        .iter()
        .map(|g| source.read(&k(g, &path)).unwrap().unwrap())
        .collect::<Vec<_>>();
    let graph = crate::sandbox_globals::ref_at(&tags[1].tree().unwrap().nodes[0], 0x10).unwrap();
    tags.push(source.read(&graph).unwrap().unwrap());
    tags.extend(["unit", r"b\unit"].into_iter().map(|path| LooseTag {
        key: k(b"bipd", path),
        body: Body::Tree(Tree::default()),
    }));
    (k(b"vehi", &path), Mem(tags), contacts, set)
}

fn source(tags: &Mem, studio_roles: &str, donor_roles: &str) -> SandboxSource<Mem> {
    let games = vec![
        sandbox("aa", "", "halo2", studio_roles),
        sandbox("bb", r"b\", "halo1", donor_roles),
    ];
    let held = tags.keys().into_iter().collect::<BTreeSet<_>>();
    let mut resolved = resolve(games, &held).unwrap();
    let mix = gameplay_bb();
    resolved.add_mix(&mix).unwrap();
    SandboxSource::new_with_drives(
        Mem(tags.0.clone()),
        resolved,
        &mix.id(),
        k(b"scnr", "level"),
        k(b"matg", "globals"),
        Drives {
            readers: vec![&Halo1Drive],
            makers: vec![&Halo1Maker],
        },
    )
    .unwrap()
}

#[test]
fn studio_wheel_and_hover_compiles_get_halo_1_drive_records_when_listed_in_a_sandbox() {
    for (drive, kind) in [
        (Drive::Wheels, DriveKind::Wheeled),
        (Drive::Hover, DriveKind::Hover),
    ] {
        let (compiled, mut tags, contacts, _) = compile(drive);
        let donor = k(b"vehi", r"b\donor");
        tags.0.extend(h1_donor(&donor, kind));
        let gameplay = format!(
            "donors:\n  vehicle.type{}: vehicle.fixture_donor\nroles:\n  vehicle.fixture_donor: {{ group: vehi, path: '{}' }}\n",
            kind.word(),
            donor.path,
        );
        let studio = format!(
            "roles:\n  vehicle.studio_fixture: {{ group: vehi, path: '{}' }}\n",
            compiled.path,
        );

        if drive == Drive::Wheels {
            let original = rec(&tags.read(&compiled).unwrap().unwrap());
            let flags: Vec<_> = block(&original, "friction_points")
                .iter()
                .map(|row| match row.get("flags") {
                    Some(Val::Flags(bits)) => bits & 0x0e,
                    value => panic!("missing wheel flags: {value:?}"),
                })
                .collect();
            assert_eq!(flags, [6, 6, 0, 0], "powered and front-turning marks");
        }

        let mut source = source(&tags, &studio, &gameplay);
        let made_vehicle = source.read(&compiled).unwrap().unwrap();
        assert_eq!(
            source.drive_outcome(&compiled),
            Some(format!("made from {donor} via donors.vehicle.type{}", kind.word()))
        );
        let own = h1_sim::drive_facets::vehicle_points(&made_vehicle, &mut |key| source.read(key))
            .unwrap()
            .expect("the made vehicle names its Halo 1 physics record");
        let movement = k(&entry::GROUP, &compiled.path);
        assert_eq!(
            source
                .read(&movement)
                .unwrap()
                .unwrap()
                .tree()
                .unwrap()
                .format,
            TagFormat::Halo1
        );
        assert_eq!(
            (own.kind, own.mass, own.points.len()),
            (kind, 650.0, contacts.len())
        );
        if drive == Drive::Wheels {
            assert!((own.wheel_circumference - std::f32::consts::TAU * 0.25).abs() < 1e-5);
        }
        for (p, (position, radius, powered, lifts)) in own.points.iter().zip(contacts) {
            assert!(
                p.position
                    .into_iter()
                    .zip(position)
                    .all(|(a, b)| (a - b).abs() < 1e-5),
                "{drive:?}: {p:?}"
            );
            assert_eq!((p.radius, p.powered, p.lifts), (radius, powered, lifts));
        }
    }
}

#[test]
fn brought_vehicle_without_a_role_is_bound_after_the_compiler_installs_its_tags() {
    for (drive, kind) in [(Drive::Wheels, DriveKind::Wheeled), (Drive::Hover, DriveKind::Hover)] {
        let (compiled, tags, contacts, mut set) = compile(drive);
        let donor = k(b"vehi", r"b\donor");
        // Only the donor and the two player definitions are in the store.
        // The compiled chassis is solely in the settled package image.
        let mut store = Mem(tags.0.into_iter().filter(|t| t.key.group == FourCC(*b"bipd")).collect());
        store.0.extend(h1_donor(&donor, kind));
        let gameplay = format!(
            "donors:\n  vehicle.type{}: vehicle.fixture_donor\nroles:\n  vehicle.fixture_donor: {{ group: vehi, path: '{}' }}\n",
            kind.word(), donor.path,
        );
        let resolved = resolve(
            vec![sandbox("aa", "", "halo2", ""), sandbox("bb", r"b\", "halo1", &gameplay)],
            &store.keys().into_iter().collect::<BTreeSet<_>>(),
        ).unwrap();
        assert!(resolved.role_of(&compiled).is_none());
        let id = set.find(compiled.group, &compiled.path).unwrap();
        let (bytes, _) = set.build().unwrap();
        let map = Map::from_reader(Cursor::new(bytes)).unwrap();
        let mut shared = SharedFiles::default();
        let image = MapSource::new(Schema::builtin(), map, &mut shared).unwrap();
        let drives = Drives { readers: vec![&Halo1Drive], makers: vec![&Halo1Maker] };
        let units = crate::sandbox_source::unbound_units(&set, &drives);
        assert!(units.contains(&compiled));
        let (added, notes) = crate::sandbox_source::finish_units(
            &mut set, image, store, &resolved, drives.clone(),
            std::slice::from_ref(&compiled),
        ).unwrap();
        let key = k(&entry::GROUP, &compiled.path);
        assert!(!crate::sandbox_source::unbound_units(&set, &drives).contains(&compiled));
        assert_eq!(added, [key.clone()]);
        assert_eq!(notes, [format!("{compiled}: made from {donor} via donors.vehicle.type{}", kind.word())]);
        let record = set.find(key.group, &key.path).unwrap();
        let TagPayload::Built(block) = &set.tag(id).unwrap().payload else { panic!("no compiled body") };
        assert_eq!(entry::marked(&block.bytes), Some(record.0));
        let TagPayload::Built(movement) = &set.tag(record).unwrap().payload else { panic!("no drive") };
        let points = movement.fixups.iter().find(|f| f.offset == entry::PARTS[0] as u32).unwrap();
        let map::build::FixupKind::Data(data) = &points.kind else { panic!("no phys") };
        let body = phys::Phys::read(&data.bytes).unwrap();
        assert_eq!((body.mass, body.points.len()), (650.0, contacts.len()));
        // Exercise the final fixups and verify the datum survives layout.
        let (bytes, _) = set.build().unwrap();
        let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
        assert_eq!(entry::marked(&map.read_tag_bytes(id).unwrap()), Some(record.0));
        assert_eq!(map.tag(record).unwrap().group, key.group);
    }
}
