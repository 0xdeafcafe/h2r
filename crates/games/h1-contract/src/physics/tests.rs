//! The readers and the entry over invented tags (no game data).

use map::build::FixupKind;

use super::entry::{self, Entry, Kind, Sources};
use super::*;

fn put(d: &mut [u8], at: usize, v: u32) {
    d[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn putf(d: &mut [u8], at: usize, v: f32) {
    put(d, at, v.to_bits());
}

/// Every byte its offset's low byte, so a moved or lost byte shows.
fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed)).collect()
}

/// Invented blocks: an address names the elements in `blocks`.
struct Map {
    blocks: Vec<(u32, Vec<u8>)>,
}

impl Map {
    fn resolve<'a>(&'a self) -> impl Fn(BlockField, usize) -> Option<&'a [u8]> + 'a {
        move |b, stride| {
            self.blocks
                .iter()
                .find(|(a, _)| *a == b.address)
                .map(|(_, d)| d.as_slice())
                .filter(|d| d.len() == b.count as usize * stride)
        }
    }
}

/// A block field at `at` naming `count` elements at `address`.
fn block(d: &mut [u8], at: usize, count: u32, address: u32) {
    put(d, at, count);
    put(d, at + 4, address);
    put(d, at + 8, 0xdead_beef);
}

/// A `phys` root with a negative radius, two matrices, one powered point
/// and three mass points; and the map that holds the elements.
fn phys_tag() -> (Vec<u8>, Map) {
    let mut root = pattern(phys::ROOT_LEN, 1);
    putf(&mut root, phys::RADIUS, -1.0);
    block(&mut root, phys::INERTIAL_MATRICES, 2, 0x1000);
    block(&mut root, phys::POWERED_MASS_POINTS, 1, 0x2000);
    block(&mut root, phys::MASS_POINTS, 3, 0x3000);
    let mut points = pattern(3 * phys::MASS_POINT_LEN, 9);
    for i in 0..3 {
        let p = &mut points[i * phys::MASS_POINT_LEN..];
        p[..32].fill(0);
        p[..6].copy_from_slice(b"wheel0");
        p[5] = b'0' + i as u8;
        putf(p, phys::point::RADIUS, 0.25 * (i + 1) as f32);
        p[phys::point::POWERED..phys::point::POWERED + 2].copy_from_slice(&(i as i16 - 1).to_le_bytes());
    }
    let map = Map {
        blocks: vec![
            (0x1000, pattern(2 * phys::MATRIX_LEN, 3)),
            (0x2000, pattern(phys::POWERED_LEN, 5)),
            (0x3000, points),
        ],
    };
    (root, map)
}

/// A `vehi` of type `kind`, its seats block at `+0x2e4`.
fn vehi_tag(kind: u16) -> Vec<u8> {
    let mut d = pattern(0x3f0, 11);
    d[vehicle::START + vehicle::TYPE..][..2].copy_from_slice(&kind.to_le_bytes());
    block(&mut d, unit::START + unit::SEATS, 4, 0x5000);
    // A reference in the unit block: group, name address, length, id.
    put(&mut d, unit::START + unit::MELEE_DAMAGE, u32::from_be_bytes(*b"jpt!"));
    put(&mut d, unit::START + unit::MELEE_DAMAGE + 12, 0xe1e2_0003);
    d
}

/// Where the invented `matg` keeps its falling damage element.
const FALLING: u32 = 0x6800;

/// A `matg` with 33 rows, each row's friction scale its index, and one
/// falling damage element at [`FALLING`] ([`falling`]).
fn matg_tag() -> (Vec<u8>, Vec<u8>) {
    let mut d = vec![0u8; 0x1ac];
    block(&mut d, tail::matg::FALLING_DAMAGE, 1, FALLING);
    block(&mut d, materials::MATG_MATERIALS, materials::TYPES as u32, 0x6000);
    let mut rows = pattern(materials::TYPES * materials::ROW_LEN, 13);
    for i in 0..materials::TYPES {
        putf(&mut rows[i * materials::ROW_LEN..], materials::TERRAIN, i as f32);
    }
    (d, rows)
}

#[test]
fn the_phys_part_keeps_every_byte_but_the_block_addresses() {
    let (root, map) = phys_tag();
    let part = phys::part(&root, &map.resolve()).unwrap();
    assert_eq!(part.len(), phys::ROOT_LEN + 2 * phys::MATRIX_LEN + phys::POWERED_LEN + 3 * phys::MASS_POINT_LEN);
    for at in 0..phys::ROOT_LEN {
        let field = phys::KEPT.iter().find(|k| (k.0 + 4..k.0 + BLOCK_LEN).contains(&at));
        let want = if field.is_some() { 0 } else { root[at] };
        assert_eq!(part[at], want, "root byte +{at:#x}");
    }
    let mut tail = Vec::new();
    for (_, d) in &map.blocks {
        tail.extend_from_slice(d);
    }
    assert_eq!(&part[phys::ROOT_LEN..], &tail[..]);

    let p = phys::Phys::read(&part).unwrap();
    assert_eq!(p.radius, -1.0);
    assert_eq!(p.inertial_matrices.len(), 2);
    assert_eq!(p.powered.len(), 1);
    assert_eq!(p.points.len(), 3);
    assert_eq!(p.points[2].name, "wheel2");
    assert_eq!(p.points[1].radius, 0.5);
    assert_eq!(p.points[0].powered, -1);
}

#[test]
fn a_positive_radius_reads_like_any_other() {
    // The census's radii: 4 (pelican, c_dropship, fighterbomber), 1
    // (lifepod, banshee_oldplayback); 0x84d40 hands them to 0x824b0.
    let (mut root, map) = phys_tag();
    for radius in [4.0, 1.0, 0.0] {
        putf(&mut root, phys::RADIUS, radius);
        let part = phys::part(&root, &map.resolve()).unwrap();
        let p = phys::Phys::read(&part).unwrap();
        assert_eq!(p.radius, radius);
        assert_eq!(p.points.len(), 3);
    }
}

#[test]
fn a_part_with_bytes_its_counts_do_not_account_for_is_refused() {
    let (root, map) = phys_tag();
    let mut part = phys::part(&root, &map.resolve()).unwrap();
    part.push(0);
    assert!(matches!(phys::Phys::read(&part), Err(Error::TooLong { .. })));
    part.truncate(part.len() - 2);
    assert!(matches!(phys::Phys::read(&part), Err(Error::TooShort { .. })));
}

#[test]
fn the_seven_types_read_and_an_eighth_is_a_named_error() {
    for w in 0..7u16 {
        let v = vehicle::Vehicle::read(&vehicle::part(&vehi_tag(w)).unwrap()).unwrap();
        assert_eq!(v.kind.word(), w);
    }
    let e = vehicle::Vehicle::read(&vehicle::part(&vehi_tag(7)).unwrap()).unwrap_err();
    assert_eq!(e, Error::UnknownType { word: 7 });
    assert!(e.to_string().contains("0x39cf8"));
}

#[test]
fn the_unit_part_clears_references_and_block_addresses_and_keeps_counts() {
    let tag = vehi_tag(1);
    let part = unit::part(&tag).unwrap();
    assert_eq!(part.len(), unit::LEN);
    let u = unit::Unit::read(&part).unwrap();
    assert_eq!(u.seats, 4);
    let r = unit::MELEE_DAMAGE;
    assert_eq!(&part[r..r + 4], &u32::from_be_bytes(*b"jpt!").to_le_bytes());
    assert_eq!(&part[r + 4..r + 12], &[0; 8]);
    assert_eq!(&part[r + 12..r + 16], &NULL_ID.to_le_bytes());
    assert_eq!(&part[unit::SEATS + 4..unit::SEATS + 12], &[0; 8]);
    // Every other byte is the tag's.
    let cleared: Vec<usize> = unit::REFS
        .iter()
        .flat_map(|&r| r + 4..r + 16)
        .chain(unit::BLOCKS.iter().flat_map(|&b| b + 4..b + BLOCK_LEN))
        .collect();
    for at in (0..unit::LEN).filter(|a| !cleared.contains(a)) {
        assert_eq!(part[at], tag[unit::START + at], "unit byte +{at:#x}");
    }
}

#[test]
fn the_biped_part_keeps_its_contact_points() {
    let mut tag = pattern(biped::END, 17);
    block(&mut tag, biped::START + biped::CONTACT_POINTS, 2, 0x7000);
    let mut points = vec![0u8; 2 * biped::CONTACT_POINT_LEN];
    points[0x20..0x24].copy_from_slice(b"foot");
    points[biped::CONTACT_POINT_LEN + 0x20..][..4].copy_from_slice(b"knee");
    let map = Map { blocks: vec![(0x7000, points)] };
    let part = biped::part(&tag, &map.resolve()).unwrap();
    let b = biped::Biped::read(&part).unwrap();
    assert_eq!(b.contact_points, ["foot", "knee"]);
    assert_eq!(&part[biped::FOOTSTEPS + 12..biped::FOOTSTEPS + 16], &NULL_ID.to_le_bytes());
}

#[test]
fn materials_keep_one_terrain_row_per_type_and_refuse_another_count() {
    let (mut matg, rows) = matg_tag();
    let map = Map { blocks: vec![(0x6000, rows)] };
    let part = materials::part(&matg, &map.resolve()).unwrap();
    let t = materials::read(&part).unwrap();
    assert_eq!(t.len(), materials::TYPES);
    assert_eq!(t[31].ground_friction_scale, 31.0);
    put(&mut matg, materials::MATG_MATERIALS, 33);
    assert!(matches!(materials::part(&matg, &map.resolve()), Err(Error::Block { .. })));
}

#[test]
fn the_player_part_keeps_the_information_head_and_is_empty_without_one() {
    let (mut matg, _) = matg_tag();
    // The fixture's falling damage row is the vehicle tail's; this test has none.
    block(&mut matg, player::MATG_FALLING_DAMAGE, 0, 0);
    let map = Map { blocks: vec![(0x7000, pattern(player::LEN, 3))] };
    assert_eq!(player::part(&matg, &map.resolve()).unwrap(), Vec::<u8>::new());
    assert_eq!(player::read(&[]).unwrap(), None);
    block(&mut matg, player::MATG_PLAYER_INFORMATION, 1, 0x7000);
    let mut head = pattern(player::LEN, 3);
    putf(&mut head, player::RUN, 0.25);
    putf(&mut head, player::STUN_JUMPING_PENALTY, 0.5);
    let map = Map { blocks: vec![(0x7000, head.clone())] };
    let part = player::part(&matg, &map.resolve()).unwrap();
    assert_eq!(part.len(), player::FULL);
    assert_eq!(&part[..player::LEN], &head[..]);
    assert!(part[player::LEN..].iter().all(|&b| b == 0), "no rows, no bits");
    let p = player::read(&part).unwrap().unwrap();
    assert_eq!((p.run[0], p.stun_jumping_penalty), (0.25, 0.5));
    assert!(matches!(player::read(&part[1..]), Err(Error::TooShort { .. })));
    assert_eq!((p.speed_variance, p.falling), (None, None));
}

#[test]
fn the_player_part_goes_on_with_the_difficulty_and_falling_damage_rows() {
    let (mut matg, _) = matg_tag();
    block(&mut matg, player::MATG_PLAYER_INFORMATION, 1, 0x7000);
    block(&mut matg, player::MATG_DIFFICULTY, 1, 0x7800);
    block(&mut matg, player::MATG_FALLING_DAMAGE, 1, 0x7c00);
    let mut falling = pattern(player::FALLING_TERMINAL + player::FALLING_LEN, 7);
    for (i, v) in [9.0f32, 2.5, 4.5].into_iter().enumerate() {
        putf(&mut falling, player::FALLING_TERMINAL + i * 4, v);
    }
    let mut head = pattern(player::LEN, 3);
    putf(&mut head, player::GRENADE_ORIGIN + 4, 0.125);
    let mut difficulty = pattern(player::DIFFICULTY_SPEED_VARIANCE + player::VARIANCE_LEN, 5);
    for (i, v) in [0.5f32, 1.0, 1.5, 2.0].into_iter().enumerate() {
        putf(&mut difficulty, player::DIFFICULTY_SPEED_VARIANCE + i * 4, v);
    }
    let map = Map { blocks: vec![(0x7000, head.clone()), (0x7800, difficulty.clone()), (0x7c00, falling)] };
    let part = player::part(&matg, &map.resolve()).unwrap();
    assert_eq!(part.len(), player::FULL);
    assert_eq!(&part[..player::LEN], &head[..]);
    let p = player::read(&part).unwrap().unwrap();
    assert_eq!(p.speed_variance, Some([0.5, 1.0, 1.5, 2.0]));
    assert_eq!(p.falling, Some(player::Falling { terminal: 9.0, harmful: [2.5, 4.5] }));
    assert_eq!(p.grenade_origin[1], 0.125);
    assert!(matches!(player::read(&part[..player::FULL - 1]), Err(Error::TooShort { .. })));
    let mut long = part.clone();
    long.push(0);
    assert!(matches!(player::read(&long), Err(Error::TooLong { .. })));
    // A difficulty or falling damage block whose element does not resolve
    // is an error.
    let map = Map { blocks: vec![(0x7000, head.clone()), (0x7800, difficulty)] };
    assert!(matches!(player::part(&matg, &map.resolve()), Err(Error::Block { .. })));
    let map = Map { blocks: vec![(0x7000, head)] };
    assert!(matches!(player::part(&matg, &map.resolve()), Err(Error::Block { .. })));
}

/// The falling damage element's bytes the tail part reads: the rider
/// damage named, the crash damage not, a terminal velocity of 0.5.
fn falling() -> Vec<u8> {
    let mut e = pattern(tail::matg::ELEMENT_HEAD, 19);
    put(&mut e, tail::matg::RIDERS, 0xe1e2_0004);
    put(&mut e, tail::matg::CRASH, NULL_ID);
    putf(&mut e, tail::matg::TERMINAL_VELOCITY, 0.5);
    e
}

fn vehicle_entry(kind: u16) -> Result<Entry> {
    let (phys, mut map) = phys_tag();
    let (matg, rows) = matg_tag();
    map.blocks.push((0x6000, rows));
    map.blocks.push((FALLING, falling()));
    let object = vehi_tag(kind);
    let s = Sources { object: &object, phys: Some(&phys), model: None, matg: &matg, graph: None };
    entry::from_halo1(Kind::Vehicle, &s, &map.resolve())
}

/// The bytes a data fixup holds, as a build would hand them back.
fn lay_out(b: &map::build::Block) -> (Vec<u8>, Vec<(u32, Vec<u8>)>) {
    let mut root = b.bytes.clone();
    let mut data = Vec::new();
    for (i, f) in b.fixups.iter().enumerate() {
        if let FixupKind::Data(child) = &f.kind {
            let address = 0x8000_0000 + 0x1000 * i as u32;
            put(&mut root, f.offset as usize, child.bytes.len() as u32);
            put(&mut root, f.offset as usize + 4, address);
            data.push((address, child.bytes.clone()));
        }
    }
    (root, data)
}

#[test]
fn an_entry_round_trips_through_its_tag_byte_for_byte() {
    let e = vehicle_entry(6).unwrap();
    let (root, data) = lay_out(&e.to_block());
    assert_eq!(root.len(), entry::ROOT_LEN);
    let back = Entry::from_root(&root, &|len, address| {
        data.iter().find(|(a, d)| *a == address && d.len() == len as usize).map(|(_, d)| d.clone())
    })
    .unwrap();
    assert_eq!(back, e);
    let r = back.read().unwrap();
    assert_eq!(r.vehicle.unwrap().kind, vehicle::Type::Turret);
    assert_eq!(r.phys.unwrap().points.len(), 3);
}

#[test]
fn the_converter_check_names_a_bad_type_and_takes_a_positive_radius_and_a_vehicle_with_no_phys() {
    assert_eq!(vehicle_entry(9).unwrap_err(), Error::UnknownType { word: 9 });
    let (matg, rows) = matg_tag();
    let (mut phys, mut map) = phys_tag();
    map.blocks.push((0x6000, rows));
    map.blocks.push((FALLING, falling()));
    let object = vehi_tag(3);
    putf(&mut phys, phys::RADIUS, 4.0);
    let s = Sources { object: &object, phys: Some(&phys), model: None, matg: &matg, graph: None };
    let e = entry::from_halo1(Kind::Vehicle, &s, &map.resolve()).unwrap();
    assert_eq!(e.read().unwrap().phys.unwrap().radius, 4.0);
    let s = Sources { object: &object, phys: None, model: None, matg: &matg, graph: None };
    let e = entry::from_halo1(Kind::Vehicle, &s, &map.resolve()).unwrap();
    assert!(e.phys.is_empty() && e.read().unwrap().phys.is_none());
}

#[test]
fn the_mark_names_the_entry_only_when_it_is_there() {
    let mut obje = vec![0u8; 0xbc];
    assert_eq!(entry::marked(&obje), None);
    entry::write_mark(&mut obje);
    put(&mut obje, entry::ID_AT, 0xe001_0042);
    assert_eq!(entry::marked(&obje), Some(0xe001_0042));
    assert_eq!(&obje[entry::MARK_AT..entry::MARK_AT + 4], b"H1MV");
}

/// A `vehi` naming the suspension sound and the effect but not the crash
/// sound or the material effects, and an animation graph.
fn tail_vehi() -> Vec<u8> {
    let mut d = vehi_tag(4);
    put(&mut d, tail::vehi::SUSPENSION_SOUND, 0xe1e2_0010);
    put(&mut d, tail::vehi::CRASH_SOUND, NULL_ID);
    put(&mut d, tail::vehi::MATERIAL_EFFECTS, NULL_ID);
    put(&mut d, tail::vehi::EFFECT, 0xe1e2_0011);
    put(&mut d, tail::GRAPH, 0xe1e2_0012);
    d
}

/// An `antr` whose vehicles block names one element at 0x9000, whose
/// suspension block names two animations at 0x9800.
fn graph_tag(map: &mut Map) -> Vec<u8> {
    let mut g = vec![0u8; 0x80];
    block(&mut g, tail::antr::VEHICLES, 3, 0x9000);
    let mut element = pattern(tail::antr::VEHICLE_HEAD, 23);
    block(&mut element, tail::antr::SUSPENSION, 2, 0x9800);
    let mut s = pattern(2 * tail::SUSPENSION_LEN, 29);
    s[0..2].copy_from_slice(&3i16.to_le_bytes());
    s[2..4].copy_from_slice(&7i16.to_le_bytes());
    putf(&mut s, 4, 0.25);
    putf(&mut s, 8, -0.125);
    s[0x14..0x16].copy_from_slice(&1i16.to_le_bytes());
    s[0x16..0x18].copy_from_slice(&(-1i16).to_le_bytes());
    map.blocks.push((0x9000, element));
    map.blocks.push((0x9800, s));
    g
}

#[test]
fn the_tail_part_names_what_the_tags_name_and_keeps_the_suspension_bytes() {
    let (matg, _) = matg_tag();
    let mut map = Map { blocks: vec![(FALLING, falling())] };
    let graph = graph_tag(&mut map);
    let object = tail_vehi();
    let part = tail::part(&object, Some(&graph), &matg, &map.resolve()).unwrap();
    assert_eq!(part.len(), tail::HEAD_LEN + 2 * tail::SUSPENSION_LEN);
    assert_eq!(&part[tail::HEAD_LEN..], &map.blocks[2].1[..], "the suspension animations are Halo 1's bytes");
    let t = tail::TailWords::read(&part).unwrap();
    assert!(t.suspension_sound && t.effect && t.graph && t.rider_damage);
    assert!(!t.crash_sound && !t.material_effects && !t.crash_damage);
    assert_eq!(t.terminal_velocity, 0.5);
    assert_eq!(t.suspension.len(), 2);
    assert_eq!(
        t.suspension[0],
        tail::Suspension { point: 3, animation: 7, extension: 0.25, compression: -0.125 }
    );
    assert_eq!(t.suspension[1].animation, -1);

    // A graph with no vehicle element: the graph is named, no suspension.
    let mut bare = graph.clone();
    put(&mut bare, tail::antr::VEHICLES, 0);
    let t = tail::TailWords::read(&tail::part(&object, Some(&bare), &matg, &map.resolve()).unwrap()).unwrap();
    assert!(t.graph && t.suspension.is_empty());
    // No graph named: no graph bit, whatever data is handed in.
    let mut none = object.clone();
    put(&mut none, tail::GRAPH, NULL_ID);
    let t = tail::TailWords::read(&tail::part(&none, Some(&graph), &matg, &map.resolve()).unwrap()).unwrap();
    assert!(!t.graph && t.suspension.is_empty());
}

#[test]
fn the_tail_part_refuses_globals_with_no_falling_damage_and_bytes_it_does_not_hold() {
    let (mut matg, _) = matg_tag();
    let map = Map { blocks: vec![(FALLING, falling())] };
    let object = tail_vehi();
    put(&mut matg, tail::matg::FALLING_DAMAGE, 0);
    assert!(matches!(tail::part(&object, None, &matg, &map.resolve()), Err(Error::Block { .. })));
    assert!(matches!(tail::part(&object[..0x3e0], None, &matg, &map.resolve()), Err(Error::TooShort { .. })));

    let (matg, _) = matg_tag();
    let mut part = tail::part(&object, None, &matg, &map.resolve()).unwrap();
    part.push(0);
    assert!(matches!(tail::TailWords::read(&part), Err(Error::TooLong { .. })));
    part.pop();
    part[tail::FLAGS] = 0x80;
    assert!(matches!(tail::TailWords::read(&part), Err(Error::Block { .. })));
}

#[test]
fn a_vehicle_entry_carries_its_tail_and_a_biped_none() {
    let e = vehicle_entry(1).unwrap();
    let r = e.read().unwrap();
    // The invented `vehi`'s reference ids are its pattern bytes: none is -1.
    assert!(r.tail.suspension_sound && r.tail.crash_sound && r.tail.material_effects && r.tail.effect);
    assert!(r.tail.rider_damage && !r.tail.crash_damage);
    assert_eq!(r.tail.terminal_velocity, 0.5);
    // A vehicle entry with no tail part does not read.
    let mut short = e.clone();
    short.tail.clear();
    assert!(matches!(short.read(), Err(Error::TooShort { .. })));
}

/// A donor entry of type `kind` with a mass of 3000 and its three mass
/// points placed back, middle and front.
fn donor_entry(kind: u16) -> Entry {
    let mut e = vehicle_entry(kind).unwrap();
    putf(&mut e.phys, phys::MASS, 3000.0);
    let at = |i: usize| phys::ROOT_LEN + 2 * phys::MATRIX_LEN + phys::POWERED_LEN + i * phys::MASS_POINT_LEN;
    for (i, x) in [-1.0f32, 0.0, 1.0].into_iter().enumerate() {
        for (a, v) in [x, 0.5, 0.25].into_iter().enumerate() {
            putf(&mut e.phys, at(i) + phys::point::POSITION + 4 * a, v);
        }
        putf(&mut e.phys, at(i) + phys::point::MASS, 100.0);
    }
    e
}

fn ground() -> entry::GroundPoints {
    let p = |x: f32, y: f32, powered: bool| entry::GroundPoint { position: [x, y, 0.3], radius: 0.4, powered, lifts: false };
    entry::GroundPoints {
        mass: 1200.0,
        root_node: "frame".into(),
        points: vec![p(1.2, 0.8, true), p(1.2, -0.8, true), p(-1.0, 0.8, false), p(-1.0, -0.8, false)],
        suspension: Vec::new(),
        wheel_circumference: 0.0,
        bodies: false,
    }
}

/// A Halo 2 vehicle's own points and mass, the donor's tuning: the entry
/// reads back, its points are the vehicle's in its order, and the donor's
/// vehicle, unit, materials and player words are its own.
#[test]
fn an_entry_from_halo_2_points_reads_back_with_the_donors_tuning() {
    let donor = donor_entry(1);
    let e = entry::from_halo2_points(&ground(), &donor).unwrap();
    let r = e.read().unwrap();
    let p = r.phys.unwrap();
    assert_eq!(p.mass, 1200.0);
    assert_eq!(p.points.len(), 4);
    let places: Vec<[f32; 3]> = p.points.iter().map(|m| m.position).collect();
    assert_eq!(places, [[1.2, 0.8, 0.3], [1.2, -0.8, 0.3], [-1.0, 0.8, 0.3], [-1.0, -0.8, 0.3]]);
    assert!(p.points.iter().all(|m| m.radius == 0.4 && m.node == 0));
    // Powered points ride a powered mass point; the others none.
    assert!(p.points[0].powered >= 0 && p.points[1].powered >= 0);
    assert_eq!((p.points[2].powered, p.points[3].powered), (-1, -1));
    // Each point's mass scaled by 1200 / 3000.
    assert!(p.points.iter().all(|m| m.mass == 100.0 * (1200.0 / 3000.0)));
    assert_eq!(p.powered.len(), 1, "the donor's powered points");
    assert_eq!((e.words.clone(), e.unit.clone()), (donor.words.clone(), donor.unit.clone()));
    assert_eq!((e.materials.clone(), e.player.clone()), (donor.materials.clone(), donor.player.clone()));
    assert_eq!(r.nodes, ["frame"]);
    assert_eq!(r.vehicle.unwrap().kind, vehicle::Type::Wheeled);
    assert!(r.tail.suspension.is_empty());
    // Through its tag and back.
    let (root, data) = lay_out(&e.to_block());
    let back = Entry::from_root(&root, &|len, address| {
        data.iter().find(|(a, d)| *a == address && d.len() == len as usize).map(|(_, d)| d.clone())
    })
    .unwrap();
    assert_eq!(back, e);
}

#[test]
fn an_entry_from_halo_2_points_needs_points_and_a_donor_with_physics() {
    let mut none = ground();
    none.points.clear();
    assert!(entry::from_halo2_points(&none, &donor_entry(1)).is_err());
    let mut bare = donor_entry(1);
    bare.phys.clear();
    assert_eq!(entry::from_halo2_points(&ground(), &bare).unwrap_err(), Error::Entry("the donor has no phys"));
}

/// A hover vehicle's lift points take the donor's lift points (those on
/// an antigravity powered point) and ride that powered point; its other
/// points ride none.
#[test]
fn lifting_points_ride_the_donors_antigravity_point() {
    let mut donor = donor_entry(4);
    let flags = phys::ROOT_LEN + 2 * phys::MATRIX_LEN + phys::powered::FLAGS;
    donor.phys[flags..flags + 4].copy_from_slice(&0x40u32.to_le_bytes());
    let p = |x: f32, lifts: bool| entry::GroundPoint { position: [x, 0.0, 0.2], radius: 0.5, powered: false, lifts };
    let body = entry::GroundPoints {
        mass: 600.0,
        root_node: "hull".into(),
        points: vec![p(1.0, true), p(-1.0, true), p(0.0, false)],
        suspension: Vec::new(),
        wheel_circumference: 0.0,
        bodies: false,
    };
    let e = entry::from_halo2_points(&body, &donor).unwrap();
    let r = e.read().unwrap();
    let points = r.phys.unwrap().points;
    let rides: Vec<i16> = points.iter().map(|m| m.powered).collect();
    assert_eq!(rides, [0, 0, -1]);
    assert_eq!(r.vehicle.unwrap().kind, vehicle::Type::Hover);
}

/// A hover vehicle with fewer lifting points than its donor lifts as much
/// in all (the antigravity strength scaled by the donor's riders over its
/// own), and with every point lifting its centre of mass sits across the
/// ground at their middle, its height the points'.
#[test]
fn a_made_hover_vehicle_lifts_its_weight_level() {
    let mut donor = donor_entry(4);
    let powered = phys::ROOT_LEN + 2 * phys::MATRIX_LEN;
    donor.phys[powered + phys::powered::FLAGS..powered + phys::powered::FLAGS + 4].copy_from_slice(&0x40u32.to_le_bytes());
    putf(&mut donor.phys, powered + phys::powered::ANTIGRAVITY, 1.0);
    for i in 0..3 {
        let at = powered + phys::POWERED_LEN + i * phys::MASS_POINT_LEN + phys::point::POWERED;
        donor.phys[at..at + 2].copy_from_slice(&0i16.to_le_bytes());
    }
    let p = |x: f32, z: f32| entry::GroundPoint { position: [x, 0.25, z], radius: 0.5, powered: false, lifts: true };
    let body = entry::GroundPoints {
        mass: 600.0,
        root_node: "hull".into(),
        points: vec![p(2.0, 0.2), p(-1.0, 0.4), p(-1.0, 0.6)],
        suspension: Vec::new(),
        wheel_circumference: 0.0,
        bodies: false,
    };
    let r = entry::from_halo2_points(&body, &donor).unwrap().read().unwrap();
    let phys = r.phys.unwrap();
    assert_eq!(phys.powered[0].antigravity[0], 1.0, "three riders on each side");
    let two = entry::GroundPoints { points: vec![p(2.0, 0.2), p(-1.0, 0.4)], ..body.clone() };
    let phys2 = entry::from_halo2_points(&two, &donor).unwrap().read().unwrap().phys.unwrap();
    assert_eq!(phys2.powered[0].antigravity[0], 1.5, "the donor's three riders' lift on two");
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
    assert!(near(phys2.center_of_mass, [0.5, 0.25, 0.3]), "{:?}", phys2.center_of_mass);
    // Unequal halves: the middle of the lifting points, not of their ends.
    assert!((phys.center_of_mass[0] - 0.0).abs() < 1e-6, "{:?}", phys.center_of_mass);
    assert!((phys.center_of_mass[2] - 0.4).abs() < 1e-6);
}

/// A wheeled donor laid out as Halo 1's warthog: two powered mass points
/// (front, back) and, in each half, a hull point that rides none ahead of
/// a tyre that rides one: front hull, front tyre (powered 0), back hull,
/// back tyre (powered 1), of masses 10, 20, 30 and 40.
fn steered_donor() -> Entry {
    let mut e = vehicle_entry(1).unwrap();
    putf(&mut e.phys, phys::MASS, 3000.0);
    let powered = phys::ROOT_LEN + 2 * phys::MATRIX_LEN;
    let copy = e.phys[powered..powered + phys::POWERED_LEN].to_vec();
    let rest = e.phys.split_off(powered + phys::POWERED_LEN);
    e.phys.extend(copy);
    e.phys.extend(rest);
    put(&mut e.phys, phys::POWERED_MASS_POINTS, 2);
    // Both drive by ground friction alone (no antigravity).
    for i in 0..2 {
        put(&mut e.phys, powered + i * phys::POWERED_LEN + phys::powered::FLAGS, 1);
    }
    let first = powered + 2 * phys::POWERED_LEN;
    let point = e.phys[first..first + phys::MASS_POINT_LEN].to_vec();
    e.phys.extend_from_slice(&point);
    put(&mut e.phys, phys::MASS_POINTS, 4);
    for (i, (x, rides, mass)) in [(1.0f32, -1i16, 10.0f32), (1.0, 0, 20.0), (-1.0, -1, 30.0), (-1.0, 1, 40.0)].into_iter().enumerate() {
        let at = first + i * phys::MASS_POINT_LEN;
        putf(&mut e.phys, at + phys::point::POSITION, x);
        e.phys[at + phys::point::POWERED..at + phys::point::POWERED + 2].copy_from_slice(&rides.to_le_bytes());
        putf(&mut e.phys, at + phys::point::MASS, mass);
    }
    e
}

/// Every one of a Halo 2 warthog's four friction points is powered. Each
/// takes a tyre of its half, not the hull point listed first, so the front
/// pair rides the front powered point and the back pair the back one:
/// Halo 1's wheeled control turns the two the opposite ways and the
/// vehicle yaws. Riding one powered point, all four would turn alike and
/// the vehicle would crab sideways, away from where the driver looks.
#[test]
fn powered_points_take_the_tyres_of_their_half_so_the_back_steers_against_the_front() {
    let mut body = ground();
    for p in &mut body.points {
        p.powered = true;
    }
    let e = entry::from_halo2_points(&body, &steered_donor()).unwrap();
    let points = e.read().unwrap().phys.unwrap().points;
    let rides: Vec<i16> = points.iter().map(|m| m.powered).collect();
    assert_eq!(rides, [0, 0, 1, 1]);
    let by = 1200.0 / 3000.0;
    let masses: Vec<f32> = points.iter().map(|m| m.mass).collect();
    assert_eq!(masses, [20.0 * by, 20.0 * by, 40.0 * by, 40.0 * by]);
}

/// The made entry carries the vehicle's own wheel circumference (its
/// wheels' travel wraps on it, and its graph and functions divide by it)
/// and one suspension animation per own one, in the graph's order, its
/// depths negated into Halo 1's form; the tail then names a graph.
#[test]
fn a_made_entry_carries_its_own_wheel_circumference_and_suspension() {
    let mut body = ground();
    body.wheel_circumference = 2.75;
    body.suspension = vec![
        entry::GroundSuspension { point: 2, extension: 0.308, compression: 0.132 },
        entry::GroundSuspension { point: 0, extension: 0.3, compression: 0.1 },
    ];
    let e = entry::from_halo2_points(&body, &donor_entry(1)).unwrap();
    let r = e.read().unwrap();
    assert_eq!(r.vehicle.unwrap().wheel_circumference, 2.75);
    assert!(r.tail.graph);
    let s: Vec<(i16, i16, f32, f32)> =
        r.tail.suspension.iter().map(|s| (s.point, s.animation, s.extension, s.compression)).collect();
    assert_eq!(s, [(2, 0, -0.308, -0.132), (0, 1, -0.3, -0.1)]);
    let mut stray = body.clone();
    stray.suspension[1].point = 9;
    assert!(entry::from_halo2_points(&stray, &donor_entry(1)).is_err());
}

/// Halo 1's suspension ray (`0x369f0`) over the made depths weighs each
/// animation as Halo 2's `f6670` does: `1 - (d - compression) /
/// (extension - compression)`, clamped, for a ground `d` below the point.
/// The ray starts at `P + U (c - com_z - (e - c))` where the pose's `P`
/// is the point lifted by the centre of mass's height.
#[test]
fn halo_1s_suspension_ray_weighs_the_made_depths_as_halo_2_does() {
    let (extension, compression, com_z) = (0.308f32, 0.132f32, 0.19f32);
    let (e, c) = entry::halo1_depths(extension, compression);
    for d in [0.05f32, 0.132, 0.2, 0.25, 0.308, 0.4] {
        let start = com_z + (c - com_z - (e - c));
        let t = (-d - start) / (2.0 * (e - c));
        let halo1 = (2.0 * (1.0 - t)).clamp(0.0, 1.0);
        let halo2 = (1.0 - (d - compression) / (extension - compression)).clamp(0.0, 1.0);
        assert!((halo1 - halo2).abs() < 1e-5, "ground {d} below: Halo 1 {halo1}, Halo 2 {halo2}");
    }
}

/// A vehicle whose points are its physics bodies (Halo 2's Banshee) takes
/// the donor's mass points, laid out about its bodies' middle as they lie
/// about the donor's centre of mass, so it rests on the donor's layout
/// rather than balancing on one sphere.
#[test]
fn a_vehicle_of_bodies_takes_the_donors_layout() {
    let donor = donor_entry(5);
    let read = phys::Phys::read(&donor.phys).unwrap();
    let body = entry::GroundPoints {
        mass: 1500.0,
        root_node: "frame".into(),
        points: vec![entry::GroundPoint { position: [2.0, 0.0, 1.0], radius: 3.0, powered: false, lifts: true }],
        suspension: Vec::new(),
        wheel_circumference: 0.0,
        bodies: true,
    };
    let e = entry::from_halo2_points(&body, &donor).unwrap();
    let made = e.read().unwrap().phys.unwrap();
    assert_eq!(made.points.len(), read.points.len(), "the donor's mass points, not the one body");
    assert_eq!(made.center_of_mass, [2.0, 0.0, 1.0]);
    for (m, d) in made.points.iter().zip(&read.points) {
        for a in 0..3 {
            let want = body.points[0].position[a] + (d.position[a] - read.center_of_mass[a]);
            assert!((m.position[a] - want).abs() < 1e-5, "{:?} from {:?}", m.position, d.position);
        }
        assert_eq!((m.radius, m.powered), (d.radius, d.powered));
        assert!((m.mass - d.mass * 0.5).abs() < 1e-3, "the mass ratio 1500 / 3000");
    }
}
