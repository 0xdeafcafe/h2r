//! The `vehicle.drive` reader and maker on an invented jeep and an
//! invented Halo 2-form buggy. No game data.

use h1_contract::physics::entry::{self, MARK, MARK_AT};
use h1_contract::physics::{materials, phys, tail, unit, vehicle};
use map::FourCC;
use tags::facets::{DriveKind, DrivePoint, DriveReader, OwnDrive};
use tags::repo::{Body, LooseTag, Node, Region, TagFormat, TagKey, Tree, Value};

use super::*;

fn node(bytes: Vec<u8>, fields: Vec<(u32, Value)>) -> Node {
    let size = bytes.len() as u32;
    Node { bytes, count: 1, size, align: 4, fields }
}

fn data(bytes: Vec<u8>) -> Node {
    let count = bytes.len() as u32;
    Node { bytes, count, size: 1, align: 4, fields: Vec::new() }
}

fn tree(nodes: Vec<Node>, format: TagFormat) -> Tree {
    Tree { region: Region::default(), nodes, raws: Vec::new(), losses: Vec::new(), format }
}

fn put(d: &mut [u8], at: usize, v: f32) {
    d[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put3(d: &mut [u8], at: usize, v: [f32; 3]) {
    for (i, x) in v.into_iter().enumerate() {
        put(d, at + 4 * i, x);
    }
}

/// A `phys` part: mass 1200, two powered points (the first with ground
/// friction), and four mass points: back pair on powered point 1, front
/// pair on powered point 0, as Halo 1 lists a jeep's (back first).
fn phys_part() -> Vec<u8> {
    let mut root = vec![0u8; phys::ROOT_LEN];
    put(&mut root, phys::MASS, 1200.0);
    root[phys::POWERED_MASS_POINTS..phys::POWERED_MASS_POINTS + 4].copy_from_slice(&2u32.to_le_bytes());
    root[phys::MASS_POINTS..phys::MASS_POINTS + 4].copy_from_slice(&4u32.to_le_bytes());
    let mut out = root;
    for flags in [1u32, 0] {
        let mut p = vec![0u8; phys::POWERED_LEN];
        p[phys::powered::FLAGS..phys::powered::FLAGS + 4].copy_from_slice(&flags.to_le_bytes());
        out.extend(p);
    }
    for (name, powered, pos) in [
        ("back left", 1i16, [-1.0, 0.8, 0.3]),
        ("back right", 1, [-1.0, -0.8, 0.3]),
        ("front left", 0, [1.2, 0.8, 0.3]),
        ("front right", 0, [1.2, -0.8, 0.3]),
    ] {
        let mut m = vec![0u8; phys::MASS_POINT_LEN];
        m[..name.len()].copy_from_slice(name.as_bytes());
        m[phys::point::POWERED..phys::point::POWERED + 2].copy_from_slice(&powered.to_le_bytes());
        put(&mut m, phys::point::MASS, 300.0);
        put3(&mut m, phys::point::POSITION, pos);
        put3(&mut m, phys::point::FORWARD, [1.0, 0.0, 0.0]);
        put3(&mut m, phys::point::UP, [0.0, 0.0, 1.0]);
        put(&mut m, phys::point::RADIUS, 0.35);
        out.extend(m);
    }
    out
}

/// The donor's `vehicle` words: type word `kind`, a top speed to tell
/// them by.
fn words(kind: u16) -> Vec<u8> {
    let mut w = vec![0u8; vehicle::LEN];
    w[vehicle::TYPE..vehicle::TYPE + 2].copy_from_slice(&kind.to_le_bytes());
    w[vehicle::MAXIMUM_FORWARD_SPEED..vehicle::MAXIMUM_FORWARD_SPEED + 4].copy_from_slice(&7.5f32.to_le_bytes());
    w
}

/// A converted Halo 1 vehicle of type word `kind` and its `h1mv` entry:
/// `phys`, `vehicle`, `unit`, `materials` and `tail` parts.
fn converted(path: &str, kind: u16) -> (LooseTag, LooseTag) {
    let key = TagKey::new(FourCC(*b"vehi"), path);
    let h1mv_key = TagKey::new(FourCC(entry::GROUP), key.path.clone());
    let mut root = vec![0u8; entry::ROOT_LEN];
    root[entry::VERSION_AT..entry::VERSION_AT + 2].copy_from_slice(&entry::VERSION.to_le_bytes());
    let mut unit_words = vec![0u8; unit::LEN];
    unit_words[..4].copy_from_slice(&3u32.to_le_bytes());
    let parts = [
        (0, phys_part()),
        (1, words(kind)),
        (2, unit_words),
        (3, vec![0u8; materials::TYPES * materials::WORDS_LEN]),
        (6, vec![0u8; tail::HEAD_LEN]),
    ];
    let fields = parts.iter().enumerate().map(|(n, (i, _))| (entry::PARTS[*i] as u32, Value::Data(n as u32 + 1))).collect();
    let mut nodes = vec![node(root, fields)];
    nodes.extend(parts.into_iter().map(|(_, b)| data(b)));
    let h1mv = LooseTag { key: h1mv_key.clone(), body: Body::Tree(tree(nodes, TagFormat::Halo1)) };
    let mut vroot = vec![0u8; 0x3d8];
    vroot[MARK_AT..MARK_AT + 4].copy_from_slice(&MARK.to_le_bytes());
    let vehi = LooseTag {
        key,
        body: Body::Tree(tree(vec![node(vroot, vec![(entry::ID_AT as u32, Value::Ref(h1mv_key))])], TagFormat::Halo1)),
    };
    (vehi, h1mv)
}

fn jeep() -> (LooseTag, LooseTag) {
    converted(r"halo1\vehicles\jeep\jeep", 1)
}

fn reading(tags: Vec<LooseTag>) -> impl FnMut(&TagKey) -> tags::repo::Result<Option<LooseTag>> {
    move |k: &TagKey| Ok(tags.iter().find(|t| t.key == *k).cloned())
}

#[test]
fn a_jeeps_own_points_are_its_mass_points_in_halo_1s_order() {
    let (vehi, h1mv) = jeep();
    let mut read = reading(vec![h1mv]);
    let own = vehicle_points(&vehi, &mut read).unwrap().unwrap();
    assert_eq!((own.kind, own.mass), (DriveKind::Wheeled, 1200.0));
    let names: Vec<&str> = own.points.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["back left", "back right", "front left", "front right"]);
    assert_eq!(own.points[2].position, [1.2, 0.8, 0.3]);
    assert_eq!(own.points[2].radius, 0.35);
    // Every point rides a powered point, so each steers; only the front
    // pair's powered point has ground friction.
    let flags: Vec<(bool, bool)> = own.points.iter().map(|p| (p.powered, p.steers)).collect();
    assert_eq!(flags, [(false, true), (false, true), (true, true), (true, true)]);
}

#[test]
fn a_vehicle_with_no_mark_has_no_own_drive_and_both_answer_for_halo_1() {
    let (mut vehi, _) = jeep();
    if let Body::Tree(t) = &mut vehi.body {
        t.nodes[0].bytes[MARK_AT..MARK_AT + 4].fill(0);
    }
    let mut read = reading(Vec::new());
    assert_eq!(vehicle_points(&vehi, &mut read).unwrap(), None);
    assert_eq!((Halo1Drive.model(), DriveMaker::model(&Halo1Maker)), ("halo1", "halo1"));
    // A mark whose entry the store lacks is an error naming it.
    let (vehi, _) = jeep();
    let err = vehicle_points(&vehi, &mut read).unwrap_err();
    assert!(err.contains("movement entry"), "{err}");
}

#[test]
fn register_puts_the_reader_and_the_maker_in_the_registry() {
    register();
    let d = tags::facets::drives();
    assert!(d.reader("halo1").is_some() && d.maker("halo1").is_some());
}

/// A Halo 2-form buggy: no mark, its own four ground points (the front
/// pair with ground friction) and mass 900.
fn buggy() -> (LooseTag, OwnDrive) {
    let vehi = LooseTag {
        key: TagKey::new(FourCC(*b"vehi"), r"objects\vehicles\buggy\buggy"),
        body: Body::Tree(tree(vec![node(vec![0u8; 0x3d8], Vec::new())], TagFormat::Halo2)),
    };
    let p = |name: &str, x: f32, y: f32, powered: bool| DrivePoint {
        name: name.into(),
        position: [x, y, 0.2],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        radius: 0.3,
        powered,
        steers: powered,
        lifts: false,
    };
    let own = OwnDrive {
        kind: DriveKind::Wheeled,
        mass: 900.0,
        points: vec![
            p("fl", 0.9, 0.6, true),
            p("fr", 0.9, -0.6, true),
            p("bl", -0.7, 0.6, false),
            p("br", -0.7, -0.6, false),
        ],
        root_node: "frame".into(),
        suspension: Vec::new(),
        wheel_circumference: 0.0,
        bodies: false,
    };
    (vehi, own)
}

/// The made entry: the buggy's points and mass, the jeep's tuning, and the
/// buggy marked as naming it; it reads back as an entry.
#[test]
fn a_halo_2_buggy_gets_an_entry_of_its_own_points_and_the_donors_tuning() {
    let (jeep_vehi, jeep_h1mv) = jeep();
    let (mut vehi, own) = buggy();
    let mut read = reading(vec![jeep_h1mv.clone()]);
    let made = Halo1Maker.make(&mut vehi, &own, &jeep_vehi, &mut read).unwrap();
    assert_eq!(made.len(), 1);
    let h1mv = &made[0];
    assert_eq!(h1mv.key, TagKey::new(FourCC(entry::GROUP), r"objects\vehicles\buggy\buggy"));

    // The vehicle names it, and the reader finds the buggy's own points.
    let root = &vehi.tree().unwrap().nodes[0];
    assert_eq!(entry::marked(&root.bytes), Some(0));
    assert!(root.fields.contains(&(entry::ID_AT as u32, Value::Ref(h1mv.key.clone()))));
    let mut read = reading(vec![h1mv.clone()]);
    let back = vehicle_points(&vehi, &mut read).unwrap().unwrap();
    assert_eq!((back.kind, back.mass, back.points.len()), (DriveKind::Wheeled, 900.0, 4));
    let places: Vec<[f32; 3]> = back.points.iter().map(|p| p.position).collect();
    assert_eq!(places, own.points.iter().map(|p| p.position).collect::<Vec<_>>());
    assert!(back.points.iter().all(|p| p.radius == 0.3));
    let powered: Vec<bool> = back.points.iter().map(|p| p.powered).collect();
    assert_eq!(powered, [true, true, false, false]);

    // The donor's words whole, and the whole entry reads.
    let e = entry_of(&h1mv.key, h1mv).unwrap();
    let donor = entry_of(&jeep_h1mv.key, &jeep_h1mv).unwrap();
    assert_eq!((&e.words, &e.unit, &e.materials, &e.player), (&donor.words, &donor.unit, &donor.materials, &donor.player));
    let r = e.read().unwrap();
    assert_eq!(r.nodes, ["frame"]);
}

#[test]
fn a_donor_of_another_type_or_with_no_entry_is_an_error() {
    let (ghost_vehi, ghost_h1mv) = converted(r"halo1\vehicles\ghost\ghost", 4);
    let (mut vehi, own) = buggy();
    let mut read = reading(vec![ghost_h1mv]);
    let err = make_entry(&mut vehi, &own, &ghost_vehi, &mut read).unwrap_err();
    assert!(err.contains("type word 4"), "{err}");
    // Untouched on error.
    assert_eq!(entry::marked(&vehi.tree().unwrap().nodes[0].bytes), None);

    let (plain, _) = buggy();
    let err = make_entry(&mut vehi, &own, &plain, &mut read).unwrap_err();
    assert!(err.contains("no movement entry"), "{err}");
}

#[test]
fn plane_and_boat_tuning_and_a_missing_chassis_stay_on_the_registered_step() {
    assert!(Halo1Maker.prepare_for_override());
    for (kind, source) in [
        (DriveKind::Plane, DriveKind::Plane),
        (DriveKind::Plane, DriveKind::Flying),
        (DriveKind::Boat, DriveKind::Hover),
        (DriveKind::Tread, DriveKind::Tread),
    ] {
        let (donor, record) = converted("donor", source.word());
        let (mut target, mut own) = buggy();
        own.kind = kind;
        own.bodies = true;
        let mut read = reading(vec![record.clone()]);
        assert!(!Halo1Maker.ready(&target, &mut read).unwrap());
        let made = make_entry(&mut target, &own, &donor, &mut read).unwrap();
        let mut made_read = reading(vec![made]);
        assert!(Halo1Maker.ready(&target, &mut made_read).unwrap());
        assert_eq!(vehicle_points(&target, &mut made_read).unwrap().unwrap().kind, source);
        let (mut prop, _) = buggy();
        Halo1Maker.share(&mut prop, &donor, &mut read).unwrap();
        assert_eq!(entry_key(prop.tree().unwrap()).unwrap(), record.key);
        assert!(Halo1Maker.ready(&prop, &mut read).unwrap());
    }
}
