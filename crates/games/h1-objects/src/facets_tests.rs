//! `vehicle_points` on an invented jeep: its `h1mv` entry read back as the
//! shared drive facet. No game data.

use h1_contract::physics::entry::{self, MARK, MARK_AT};
use h1_contract::physics::{phys, vehicle};
use map::FourCC;
use tags::facets::{DriveKind, DriveReader};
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
        put3(&mut m, phys::point::POSITION, pos);
        put3(&mut m, phys::point::FORWARD, [1.0, 0.0, 0.0]);
        put3(&mut m, phys::point::UP, [0.0, 0.0, 1.0]);
        put(&mut m, phys::point::RADIUS, 0.35);
        out.extend(m);
    }
    out
}

fn jeep() -> (LooseTag, LooseTag) {
    let key = TagKey::new(FourCC(*b"vehi"), r"halo1\vehicles\jeep\jeep");
    let h1mv_key = TagKey::new(FourCC(entry::GROUP), key.path.clone());
    let mut words = vec![0u8; vehicle::LEN];
    words[vehicle::TYPE..vehicle::TYPE + 2].copy_from_slice(&1u16.to_le_bytes());
    let mut root = vec![0u8; entry::ROOT_LEN];
    root[entry::VERSION_AT..entry::VERSION_AT + 2].copy_from_slice(&entry::VERSION.to_le_bytes());
    let h1mv = LooseTag {
        key: h1mv_key.clone(),
        body: Body::Tree(tree(
            vec![
                node(root, vec![(entry::PARTS[0] as u32, Value::Data(1)), (entry::PARTS[1] as u32, Value::Data(2))]),
                data(phys_part()),
                data(words),
            ],
            TagFormat::Halo1,
        )),
    };
    let mut vroot = vec![0u8; 0x3d8];
    vroot[MARK_AT..MARK_AT + 4].copy_from_slice(&MARK.to_le_bytes());
    let vehi = LooseTag {
        key,
        body: Body::Tree(tree(vec![node(vroot, vec![(entry::ID_AT as u32, Value::Ref(h1mv_key))])], TagFormat::Halo1)),
    };
    (vehi, h1mv)
}

#[test]
fn a_jeeps_own_points_are_its_mass_points_in_halo_1s_order() {
    let (vehi, h1mv) = jeep();
    let mut read = |k: &TagKey| -> tags::repo::Result<Option<LooseTag>> { Ok((*k == h1mv.key).then(|| h1mv.clone())) };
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
fn a_vehicle_with_no_mark_has_no_own_drive_and_the_reader_claims_halo_1s_format() {
    let (mut vehi, _) = jeep();
    if let Body::Tree(t) = &mut vehi.body {
        t.nodes[0].bytes[MARK_AT..MARK_AT + 4].fill(0);
    }
    let mut read = |_: &TagKey| -> tags::repo::Result<Option<LooseTag>> { Ok(None) };
    assert_eq!(vehicle_points(&vehi, &mut read).unwrap(), None);
    assert!(Halo1Drive.claims(TagFormat::Halo1));
    assert!(!Halo1Drive.claims(TagFormat::Halo2) && !Halo1Drive.claims(TagFormat::Halo3));
    // A mark whose entry the store lacks is an error naming it.
    let (vehi, _) = jeep();
    let err = vehicle_points(&vehi, &mut read).unwrap_err();
    assert!(err.contains("movement entry"), "{err}");
}
