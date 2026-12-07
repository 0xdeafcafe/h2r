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

/// A `matg` with 33 rows, each row's friction scale its index.
fn matg_tag() -> (Vec<u8>, Vec<u8>) {
    let mut d = vec![0u8; 0x1ac];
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

fn vehicle_entry(kind: u16) -> Result<Entry> {
    let (phys, mut map) = phys_tag();
    let (matg, rows) = matg_tag();
    map.blocks.push((0x6000, rows));
    let object = vehi_tag(kind);
    let s = Sources { object: &object, phys: Some(&phys), model: None, matg: &matg };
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
    let object = vehi_tag(3);
    putf(&mut phys, phys::RADIUS, 4.0);
    let s = Sources { object: &object, phys: Some(&phys), model: None, matg: &matg };
    let e = entry::from_halo1(Kind::Vehicle, &s, &map.resolve()).unwrap();
    assert_eq!(e.read().unwrap().phys.unwrap().radius, 4.0);
    let s = Sources { object: &object, phys: None, model: None, matg: &matg };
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
