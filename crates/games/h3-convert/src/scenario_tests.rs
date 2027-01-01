//! The scenario conversion on invented sources; the disc tier converts
//! retail Guardian's scenario (`$H3_ISO`).

use h1_assets::sky::h1::Fog;
use map::FourCC;
use map::build::{Block, FixupKind};
use map::scenario_layout::{BlockKind, block as layout_of, game_types};
use tags::repo::{Body, TagKey, Value};

use super::*;

fn obj(group: &str, path: &str) -> Option<Object> {
    Some(Object {
        group: group.into(),
        path: path.into(),
    })
}

fn mp(team: u16) -> Mp {
    Mp {
        team,
        ..Mp::default()
    }
}

fn place(block: &'static str, o: Option<Object>, at: [f32; 3], m: Option<Mp>) -> Placement {
    Placement {
        block,
        index: 0,
        object: o,
        position: at,
        rotation: [0.5, 0.0, 0.0],
        bsp: 0,
        mp: m,
        groups: [-1, -1],
        ..Placement::default()
    }
}

fn bsp() -> BspRef {
    BspRef {
        sbsp: TagKey::new(FourCC(*b"sbsp"), "halo3\\levels\\multi\\test\\test"),
        ltmp: TagKey::new(FourCC(*b"ltmp"), "halo3\\levels\\multi\\test\\test"),
        checksum: 0x1234,
        centroids: vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]],
        acoustics: Default::default(),
        camera_slots: 0,
    }
}

const AR: &str = "objects\\weapons\\rifle\\assault_rifle\\assault_rifle";
const HAMMER: &str = "objects\\weapons\\melee\\gravity_hammer\\gravity_hammer";

/// The retail collection holding the SMG alone: what an item names.
fn smg() -> TagKey {
    TagKey::new(FourCC(*b"itmc"), "multiplayer\\single_weapons\\smg")
}

fn items(o: &Object) -> std::result::Result<TagKey, String> {
    if o.path == AR {
        Ok(smg())
    } else {
        Err(format!("{}: no row", o.name()))
    }
}

const THING: &str = "objects\\halograms\\thing\\thing";

/// The Halo 2 object a converted Halo 3 object is: the halogram, a man
/// cannon, a lift and the battery crate convert,
/// every other object does not.
fn objects(o: &Object) -> std::result::Result<TagKey, String> {
    if o.path == THING
        || o.path.contains("man_cannon")
        || o.path.contains("lift")
        || o.path == BATTERY
        || (o.group == "crea" && o.path.contains("bird"))
    {
        Ok(o.key("halo3\\"))
    } else {
        Err(format!("{}: not converted in this test", o.name()))
    }
}

fn skies(o: &Object) -> std::result::Result<TagKey, String> {
    Ok(TagKey::new(FourCC(*b"sky "), format!("halo3\\{}", o.path)))
}

fn source() -> Source {
    let ctf = |team| {
        place(
            "crates",
            obj("bloc", "objects\\multi\\ctf\\ctf_flag_spawn_point"),
            [1.0, 0.0, 0.0],
            Some(mp(team)),
        )
    };
    let mut hill = mp(NEUTRAL);
    hill.shape = 3;
    hill.order = 2;
    hill.bounds = [4.0, 2.0, 1.0, 0.5];
    let mut weapon = mp(NEUTRAL);
    weapon.spawn_time = 45;
    weapon.abandon_time = 7;
    weapon.spawn_flags = 1;
    let mut territory = mp(NEUTRAL);
    territory.order = 3;
    Source {
        path: "levels\\multi\\test\\test".into(),
        starts: vec![Start {
            position: [0.0, 0.0, 1.0],
            facing: 1.0,
            bsp: 0,
        }],
        placements: vec![
            place("scenery", obj("scen", "objects\\multi\\spawning\\respawn_point"), [2.0, 0.0, 0.0], Some(mp(NEUTRAL))),
            place("scenery", obj("scen", "objects\\multi\\slayer\\slayer_initial_spawn_point"), [3.0, 0.0, 0.0], Some(mp(1))),
            place("scenery", obj("scen", "objects\\multi\\ctf\\ctf_respawn_zone"), [3.0, 0.0, 0.0], Some(mp(0))),
            place("scenery", obj("scen", THING), [3.0, 0.0, 0.0], Some(mp(0))),
            ctf(0),
            ctf(1),
            ctf(3),
            place("crates", obj("bloc", "objects\\multi\\koth\\koth_hill_static"), [10.0, 10.0, 5.0], Some(hill)),
            place("crates", obj("bloc", "objects\\multi\\territories\\territory_static"), [0.0, 9.0, 0.0], Some(territory)),
            place("crates", obj("bloc", "objects\\multi\\vip\\vip_destination_static"), [0.0, 9.0, 0.0], Some(mp(NEUTRAL))),
            place("weapons", obj("weap", AR), [5.0, 6.0, 7.0], Some(weapon)),
            place("weapons", obj("weap", HAMMER), [5.0, 6.0, 7.0], Some(mp(NEUTRAL))),
            place("weapons", obj("weap", HAMMER), [5.0, 6.0, 8.0], Some(mp(NEUTRAL))),
        ],
        profiles: Vec::new(),
        ..Source::default()
    }
}

const CREEK: &str = "sound\\levels\\riverworld\\water_creek\\water_creek";

/// The Halo 2 sound scenery a converted Halo 3 one is: the creek converts,
/// with distance bounds 2 to 9 and a full cone; every other does not.
fn sound_scenery(o: &Object) -> std::result::Result<(TagKey, [[f32; 2]; 2]), String> {
    if o.path == CREEK {
        Ok((o.key("halo3\\"), [[2.0, 9.0], [std::f32::consts::PI; 2]]))
    } else {
        Err(format!("{}: not converted in this test", o.name()))
    }
}

fn fog() -> Fog {
    Fog {
        color: [0.5, 0.6, 0.7],
        max_density: 0.3,
        start_distance: 20.0,
        opaque_distance: 100.0,
    }
}

fn convert_test() -> Converted {
    convert_fixture(&source())
}

fn convert_fixture(src: &Source) -> Converted {
    let bsps = [bsp()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\multi\\test\\test"),
        bsps: &bsps,
        fog: Some(fog()),
        items: &items,
        objects: &objects,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    convert(src, &level).unwrap()
}

/// A level whose content authors no Halo 2 fog writes no atmosphere
/// block: no cluster names an element, and its surfaces draw under Halo
/// 3's own atmosphere (docs/games/h3/scenario.md, "Fog and the structure").
#[test]
fn a_level_with_no_authored_fog_writes_no_atmosphere_block() {
    let bsps = [bsp()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\multi\\test\\test"),
        bsps: &bsps,
        fog: None,
        items: &items,
        objects: &objects,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    let c = convert(&source(), &level).unwrap();
    assert!(!c.root.fixups.iter().any(|f| f.offset == ATMOSPHERE && matches!(f.kind, FixupKind::Block { .. })));
    // With the fog, its one element.
    assert_eq!(child(&convert_test().root, ATMOSPHERE).0, 1);
}

/// A level without authored fog whose camera atmosphere has settings
/// writes one marked element per slot: no Halo 2 fog, a fade distance the
/// game reads as Halo 3's atmosphere; authored fog wins.
#[test]
fn a_camera_atmosphere_writes_one_marked_element_a_slot() {
    let bsps = [BspRef { camera_slots: 3, ..bsp() }];
    let make = |fog: Option<Fog>| {
        let level = Level {
            key: TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\multi\\test\\test"),
            bsps: &bsps,
            fog,
            items: &items,
            objects: &objects,
            skies: &skies,
            sound_scenery: &sound_scenery,
        };
        convert(&source(), &level).unwrap()
    };
    let c = make(None);
    let (n, block) = child(&c.root, ATMOSPHERE);
    assert_eq!(n, 3);
    let fade = h1_assets::sky::atmosphere::layout::FADE_DISTANCE;
    let len = h1_assets::sky::atmosphere::LEN;
    for k in 0..3 {
        let e = &block.bytes[k * len..(k + 1) * len];
        assert_eq!(f32::from_le_bytes(e[fade..fade + 4].try_into().unwrap()), h3_tags::shader::CAMERA_ELEMENT_FADE, "slot {k}");
        let fog = h1_assets::sky::atmosphere::fog(e).unwrap();
        assert_eq!(fog.max_density, 0.0, "slot {k} draws no Halo 2 fog");
    }
    // An authored fog is the one element, whatever the camera's slots.
    let fogged = make(Some(Fog { color: [0.5; 3], max_density: 0.6, start_distance: 5.0, opaque_distance: 200.0 }));
    assert_eq!(child(&fogged.root, ATMOSPHERE).0, 1);
}

/// The child block of `root`'s block field `at`, with its count.
fn child(root: &Block, at: u32) -> (u32, &Block) {
    root.fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count, child } if f.offset == at => Some((*count, child)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no block at {at:#x}"))
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

#[test]
fn starts_come_from_respawn_points_and_initial_spawns_and_the_old_list_only_without_them() {
    let c = convert_test();
    assert_eq!(c.report.starts, 2);
    let l = layout_of(BlockKind::StartingLocations);
    let (n, starts) = child(&c.root, l.offset);
    assert_eq!(n, 2);
    let s = |k: usize| &starts.bytes[k * 0x34..(k + 1) * 0x34];
    assert_eq!(f32_at(s(0), 0), 2.0);
    assert_eq!(f32_at(s(0), 0x0c), 0.5, "the facing is the yaw");
    assert_eq!(u16_at(s(0), 0x10), NEUTRAL);
    assert_eq!(u16_at(s(0), 0x14), 12, "a respawn point is in every game");
    // Slayer's initial spawn: blue, Slayer (2), first spawn only (1).
    assert_eq!((u16_at(s(1), 0x10), u16_at(s(1), 0x14), u16_at(s(1), 0x1c)), (1, 2, 1));
    assert_eq!(&s(1)[0x24..0x34], &[0; 0x10], "unused fields start empty");

    // A level that places no respawn point keeps the scenario's own.
    let mut src = source();
    src.placements.remove(0);
    let c = convert_fixture(&src);
    assert_eq!(c.report.starts, 2);
    let (_, starts) = child(&c.root, l.offset);
    assert_eq!((f32_at(&starts.bytes, 8), u16_at(&starts.bytes, 0x14)), (1.0, 12));
}

/// High Ground's 0x3fd respawn excludes Slayer. A second row carries
/// the rest of the supported modes, without adding a second chance
/// for any game type or changing an initial spawn into a respawn.
#[test]
fn respawn_mode_masks_keep_high_ground_out_of_slayer() {
    let mut src = source();
    src.placements[0].mp.as_mut().unwrap().modes = 0x3fd;
    let c = convert_fixture(&src);
    let (n, starts) = child(&c.root, layout_of(BlockKind::StartingLocations).offset);
    assert_eq!(n, 3);
    let s = |k: usize| &starts.bytes[k * 0x34..(k + 1) * 0x34];
    let slots = |k| [0x14, 0x16, 0x18, 0x1a].map(|off| u16_at(s(k), off));
    assert_eq!(slots(0), [1, 3, 4, 7]);
    assert_eq!(slots(1), [8, 9, 16, 17]);
    assert_eq!(&s(0)[..0x14], &s(1)[..0x14]);
    assert_eq!(&s(1)[0x1c..0x24], &[0; 8]);
    assert_eq!(slots(2), [2; 4]);
    assert_eq!(u16_at(s(2), 0x1c), 1);
    assert_eq!(respawn_modes(1 << 3), [[4, 0, 0, 0]]);
    assert_eq!(respawn_modes(0x3ff), [[12; 4]]);
    assert!(respawn_modes(1 << 9).is_empty());
}

/// Halo 3's eight teams keep their colour in Halo 2's order and neutral
/// stays neutral; a number past neutral is named.
#[test]
fn teams_two_to_seven_are_kept_by_colour() {
    // Halo 3: red, blue, green, orange, purple, yellow, brown, pink.
    let got: Vec<u16> = (0..=7).map(|t| h2_team(t).unwrap()).collect();
    // Halo 2: red 0, blue 1, yellow 2, green 3, purple 4, orange 5, brown 6, pink 7.
    assert_eq!(got, [0, 1, 3, 5, 4, 2, 6, 7]);
    let mut seen = got.clone();
    seen.sort();
    assert_eq!(seen, (0..8).collect::<Vec<u16>>(), "each Halo 2 team once");
    assert_eq!(h2_team(NEUTRAL), Ok(NEUTRAL));
    assert!(h2_team(9).unwrap_err().contains("team 9"));
}

/// A free-for-all level's initial spawns for teams 0 to 7 become starting
/// locations of those teams, none dropped.
#[test]
fn free_for_all_initial_spawns_keep_their_teams() {
    let spawns: Vec<Placement> = (0..8u16)
        .map(|t| place("scenery", obj("scen", "objects\\multi\\slayer\\slayer_initial_spawn_point"), [f32::from(t), 0.0, 0.0], Some(mp(t))))
        .collect();
    let src = Source { path: "levels\\multi\\test\\test".into(), starts: Vec::new(), placements: spawns, profiles: Vec::new(), ..Source::default() };
    let bsps = [bsp()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), "halo3\\x"),
        bsps: &bsps,
        fog: Some(fog()),
        items: &items,
        objects: &objects,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    let c = convert(&src, &level).unwrap();
    assert_eq!(c.report.starts, 8);
    assert_eq!(c.report.dropped(), 0, "{:?}", c.report.lines());
    let l = layout_of(BlockKind::StartingLocations);
    let (n, starts) = child(&c.root, l.offset);
    assert_eq!(n, 8);
    let teams: Vec<u16> = (0..8).map(|k| u16_at(&starts.bytes[k * 0x34..(k + 1) * 0x34], 0x10)).collect();
    assert_eq!(teams, [0, 1, 3, 5, 4, 2, 6, 7]);
}

#[test]
fn objectives_become_netgame_flags() {
    let c = convert_test();
    let l = layout_of(BlockKind::NetgameFlags);
    let (n, flags) = child(&c.root, l.offset);
    // Three CTF flag spawns (red, blue and an orange one), four hill
    // corners, a territory.
    assert_eq!(n, 8);
    assert_eq!(c.report.flag_count(), 8);
    assert_eq!(c.report.flags[&flag_type::CTF_FLAG_SPAWN], 3);
    assert_eq!(c.report.flags[&(flag_type::HILL + 2)], 4);
    let f = |k: usize| &flags.bytes[k * 0x20..(k + 1) * 0x20];
    assert_eq!((u16_at(f(0), 0x10), u16_at(f(0), 0x12)), (0, 0));
    assert_eq!((u16_at(f(1), 0x10), u16_at(f(1), 0x12)), (0, 1));
    // Halo 3's orange (3) is Halo 2's orange (5).
    assert_eq!((u16_at(f(2), 0x10), u16_at(f(2), 0x12)), (0, 5));
    // The box hill's corners lie on its rotated rectangle, at its height.
    for k in 3..7 {
        let (x, y, z) = (f32_at(f(k), 0) - 10.0, f32_at(f(k), 4) - 10.0, f32_at(f(k), 8));
        assert_eq!(u16_at(f(k), 0x10), 13);
        assert!(((x * x + y * y).sqrt() - (4.0f32 + 1.0).sqrt()).abs() < 1e-4, "{x} {y}");
        assert_eq!(z, 5.0);
    }
    assert_eq!((u16_at(f(7), 0x10), u16_at(f(7), 0x14)), (flag_type::TERRITORY, 3));
    // A team's stand is in play with a flag each and with one; no other
    // type here has flags.
    let flags: Vec<u16> = (0..8).map(|k| u16_at(f(k), 0x16)).collect();
    assert_eq!(flags, [3, 3, 3, 0, 0, 0, 0, 0]);
}

#[test]
fn an_asymmetric_only_objective_is_left_out_and_named() {
    // Guardian has two territory sets, orders 0 to 4 each: symmetric (1)
    // and asymmetric (2). Halo 2 reads one.
    let terr = |sym: u32, order: i8| {
        let mut m = mp(NEUTRAL);
        m.symmetric = sym;
        m.order = order;
        place("crates", obj("bloc", "objects\\multi\\territories\\territory_static"), [0.0, 0.0, 0.0], Some(m))
    };
    let src = Source {
        path: "levels\\multi\\test\\test".into(),
        starts: Vec::new(),
        placements: vec![terr(1, 0), terr(1, 1), terr(2, 0), terr(2, 1), terr(0, 2)],
        profiles: Vec::new(),
        ..Source::default()
    };
    let bsps = [bsp()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), "halo3\\x"),
        bsps: &bsps,
        fog: Some(fog()),
        items: &items,
        objects: &objects,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    let c = convert(&src, &level).unwrap();
    assert_eq!(c.report.flags[&flag_type::TERRITORY], 3);
    assert_eq!(c.report.dropped(), 2);
    assert!(c.report.lines().iter().any(|l| l.contains("asymmetric games only")), "{:?}", c.report.lines());
}

#[test]
fn items_name_their_sandbox_tag_with_their_timing() {
    let c = convert_test();
    assert_eq!(c.report.items, 1);
    let l = layout_of(BlockKind::NetgameEquipment);
    let (n, items) = child(&c.root, l.offset);
    assert_eq!(n, 1);
    let b = &items.bytes;
    for k in 0..4 {
        assert_eq!(u16_at(b, 4 + 2 * k) as i16, game_types::ALL);
    }
    assert_eq!((u16_at(b, 0x0e), u16_at(b, 0x10)), (45, 7));
    assert_eq!(b[0x14], 0, "a weapon uses the weapon options");
    assert_eq!((f32_at(b, 0x40), f32_at(b, 0x4c)), (5.0, 0.5));
    let item = items
        .fixups
        .iter()
        .find_map(|f| match f.kind {
            FixupKind::TagRef(id) if f.offset == 0x58 => Some(id),
            _ => None,
        })
        .unwrap();
    assert_eq!(c.refs.key(item), Some(&smg()));
}

/// The SMG's collection at the starting equipment's slot `n`, or the
/// slot null.
fn starting_slot(e: &Block, n: usize) -> Option<TagKey> {
    let at = starting::COLLECTIONS[n];
    e.fixups.iter().find(|f| f.offset == at).map(|f| match f.kind {
        FixupKind::TagRef(_) => smg(),
        ref k => panic!("{k:?}"),
    })
}

#[test]
fn the_first_starting_profile_is_the_starting_equipment() {
    // Before, the scenario had no starting equipment: a player spawned with
    // no weapon.
    assert_eq!(convert_test().report.starting, 0);
    let mut src = source();
    let profile = |primary, secondary| Profile { primary, secondary, grenades: [2, 0, 0, 0] };
    src.profiles = vec![profile(obj("weap", AR), obj("weap", HAMMER)), profile(obj("weap", AR), None)];
    let bsps = [bsp()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\multi\\test\\test"),
        bsps: &bsps,
        fog: Some(fog()),
        items: &items,
        objects: &objects,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    let c = convert(&src, &level).unwrap();
    assert_eq!(c.report.starting, 1);
    let (n, e) = child(&c.root, layout_of(BlockKind::StartingEquipment).offset);
    assert_eq!((n, e.bytes.len()), (1, starting::LEN));
    for k in 0..4 {
        assert_eq!(u16_at(&e.bytes, starting::SLOTS + 2 * k) as i16, game_types::ALL);
    }
    // The primary's collection; the hammer has none (named), so its slot
    // and the other three are null itmc references.
    assert_eq!(starting_slot(e, 0), Some(smg()));
    let id = e.fixups.iter().find_map(|f| match f.kind {
        FixupKind::TagRef(id) if f.offset == starting::COLLECTIONS[0] => Some(id),
        _ => None,
    });
    assert_eq!(c.refs.key(id.unwrap()), Some(&smg()));
    for k in 1..5 {
        let at = starting::COLLECTIONS[k] as usize;
        assert_eq!(starting_slot(e, k), None);
        assert_eq!(&e.bytes[at..at + 8], &[b'c', b'm', b't', b'i', 0xff, 0xff, 0xff, 0xff]);
    }
    let lines = c.report.lines().join("\n");
    for want in ["a starting weapon not given: gravity_hammer: no row", "2 starting profiles", "starting grenades [2, 0, 0, 0]"] {
        assert!(lines.contains(want), "{want} in {lines}");
    }
    // A profile with no weapon a collection holds writes no entry.
    src.profiles = vec![profile(obj("weap", HAMMER), None)];
    assert_eq!(convert(&src, &level).unwrap().report.starting, 0);
}

#[test]
fn what_is_not_written_is_named_by_its_halo3_tag() {
    let c = convert_test();
    let lines = c.report.lines().join("\n");
    let hammer = TagKey::new(FourCC(*b"weap"), format!("halo3\\{HAMMER}"));
    let u = c.report.unmapped.iter().find(|u| u.key == hammer).unwrap();
    assert!(u.dropped && u.count == 2 && u.why.contains("no row"), "{u:?}");
    for want in [
        "ctf_respawn_zone.scen",
        "respawn zone",
        "vip_destination_static",
        "unique_spawn",
    ] {
        assert!(lines.contains(want) || format!("{:?}", c.report.unmapped).contains(want), "{want}:\n{lines}");
    }
    assert_eq!(c.report.dropped(), 4, "{lines}");
    // A field lost is named, and its placement still written.
    assert!(c.report.unmapped.iter().any(|u| !u.dropped && u.why.contains("unique_spawn")));
}

#[test]
fn the_scenario_is_multiplayer_with_its_bsps_and_authored_fog() {
    let c = convert_test();
    assert_eq!(u16_at(&c.root.bytes, SCENARIO_TYPE), 1);
    let (n, d) = child(&c.root, BSPS);
    assert_eq!(n, 1);
    let bsp_fields = d.fixups.iter().filter(|f| matches!(f.kind, FixupKind::Bsp { .. })).count();
    assert_eq!(bsp_fields, 3);
    let (n, clusters) = child(&c.root, CLUSTER_DATA);
    assert_eq!(n, 1);
    assert_eq!(u32::from_le_bytes(clusters.bytes[0x18..0x1c].try_into().unwrap()), 0x1234);
    let (n, atmosphere) = child(&c.root, ATMOSPHERE);
    assert_eq!(n, 1);
    let got = h1_assets::sky::atmosphere::fog(&atmosphere.bytes).unwrap();
    assert_eq!(got.color, fog().color);
    assert_eq!(got.opaque_distance, 100.0);
    let built = c.to_store().unwrap();
    let Body::Tree(tree) = &built.tag.body else { panic!("a tree") };
    let refs: Vec<&TagKey> = tree
        .nodes
        .iter()
        .flat_map(|n| &n.fields)
        .filter_map(|(_, v)| if let Value::Ref(k) = v { Some(k) } else { None })
        .collect();
    assert!(refs.contains(&&bsp().sbsp) && refs.contains(&&bsp().ltmp) && refs.contains(&&smg()));
    assert_eq!(built.templates, vec![smg()], "the Halo 2 item is the one template");
    assert!(tree.nodes.iter().flat_map(|n| &n.fields).any(|(_, v)| matches!(v, Value::Bsp)));
    assert!(tree.nodes.iter().flat_map(|n| &n.fields).any(
        |(_, v)| matches!(v, Value::String(s) if s == "test_authored_fog")
    ));
}

#[test]
fn item_slots_follow_the_engine_codes() {
    assert_eq!(item_slots(0).unwrap(), [12; 4]);
    assert_eq!(item_slots(0x3ff).unwrap(), [12; 4], "all of Halo 3's modes");
    assert_eq!(item_slots(0b1).unwrap(), [1; 4], "CTF");
    assert_eq!(item_slots(0b1010).unwrap(), [2, 0, 0, 0], "Slayer, King of the Hill");
    assert!(item_slots(1 << 7).unwrap_err().contains("lacks"), "VIP only");
    assert!(item_slots(0b11111).unwrap_err().contains("four"));
    for (modes, code) in [(1 << 4, 7), (1 << 5, 8), (1 << 6, 9), (1 << 2, 3)] {
        let s = item_slots(modes).unwrap();
        assert!(game_types::slot_matches(s[0], Some(code)), "{modes:#x}");
    }
}

#[test]
fn a_round_hill_has_eight_corners_and_a_sizeless_one_is_refused() {
    let mut m = mp(NEUTRAL);
    m.bounds = [3.0, 0.0, 1.0, 1.0];
    let p = place("crates", None, [1.0, 1.0, 1.0], None);
    let c = hill_corners(&p, &m).unwrap();
    assert_eq!(c.len(), 8);
    assert!(c.iter().all(|q| (((q[0] - 1.0).powi(2) + (q[1] - 1.0).powi(2)).sqrt() - 3.0).abs() < 1e-4));
    m.bounds = [0.0; 4];
    assert!(hill_corners(&p, &m).is_none());
}

#[test]
fn each_placement_gets_its_own_variant_class() {
    let class = |group, name, to| {
        equipment_class(&obj(group, name).unwrap(), &TagKey::new(FourCC(*b"vehc"), to))
    };
    assert_eq!(class("vehi", "mongoose", r"multiplayer\single_vehicles\ghost"), 2);
    assert_eq!(class("vehi", "wraith", "wraith"), 3);
    assert_eq!(class("vehi", "shade", "c_turret_ap"), 6);
    assert_eq!(class("eqip", "frag_grenade", "frag"), 8);
    assert_eq!(class("eqip", "active_camo", "camo"), 9);
    assert_eq!(class("weap", "smg", "smg"), 0);
}

#[test]
fn a_turret_stands_clear_of_the_ground_and_a_ghost_stays_put() {
    assert_eq!(stands(6, [1.0, 2.0, 3.0]), [1.0, 2.0, 3.05]);
    assert_eq!(stands(2, [1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
}

/// The Halo 2 key of `block`'s element `k`'s tag reference at `at`.
fn ref_at(c: &Converted, block: &Block, k: usize, stride: usize, at: usize) -> Option<TagKey> {
    block.fixups.iter().find_map(|f| match f.kind {
        FixupKind::TagRef(id) if f.offset as usize == k * stride + at => c.refs.key(id).cloned(),
        _ => None,
    })
}

const CANNON: &str = "objects\\levels\\multi\\guardian\\man_cannon\\man_cannon";
const BATTERY: &str = "objects\\levels\\multi\\guardian\\battery\\battery";
const LIFT: &str = "objects\\levels\\multi\\guardian\\lift\\lift_control";
const SKY_PATH: &str = "levels\\multi\\guardian\\sky\\sky";

fn object_source() -> Source {
    let mut cannon = place("machines", obj("mach", CANNON), [7.0, 8.0, 9.0], None);
    cannon.groups = [-1, 1];
    cannon.device_flags = 0b101;
    cannon.own_flags = 0b100_0011;
    let mut thing = place("scenery", obj("scen", THING), [1.0, 2.0, 3.0], Some(mp(NEUTRAL)));
    thing.scale = 2.0;
    thing.flags = 1;
    let mut lift_control = place("controls", obj("ctrl", LIFT), [0.0, 0.0, 0.0], None);
    lift_control.groups = [0, 1];
    lift_control.device_flags = 0x11;
    lift_control.own_flags = 3;
    Source {
        path: "levels\\multi\\test\\test".into(),
        device_groups: vec![
            DeviceGroup { name: "lift power".into(), initial_value: 1.0, flags: 0 },
            DeviceGroup { name: "lift position".into(), initial_value: 0.5, flags: 1 },
        ],
        placements: vec![
            thing,
            place("scenery", obj("scen", THING), [4.0, 5.0, 6.0], Some(mp(NEUTRAL))),
            cannon,
            lift_control,
            place("scenery", obj("scen", "objects\\levels\\rock\\rock"), [0.0, 0.0, 0.0], None),
            place("crates", obj("bloc", "objects\\levels\\crate\\crate"), [0.0, 0.0, 0.0], None),
            place("crates", obj("bloc", BATTERY), [3.0, 2.0, 1.0], Some(mp(NEUTRAL))),
            place("sound_scenery", obj("ssce", "sound\\wind\\wind"), [0.0, 0.0, 0.0], None),
        ],
        skies: vec![obj("scen", SKY_PATH), None],
        decals: vec![(obj("decs", "fx\\decals\\scorch\\scorch"), 2), (obj("decs", "fx\\decals\\unused\\unused"), 0)],
        ..Source::default()
    }
}

fn convert_objects() -> Converted {
    let bsps = [bsp()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\multi\\test\\test"),
        bsps: &bsps,
        fog: Some(fog()),
        items: &items,
        objects: &objects,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    convert(&object_source(), &level).unwrap()
}

#[test]
fn scenery_is_placed_on_its_converted_object() {
    // Before, every scenery placement outside objects\multi was left out
    // and the scenery block was empty.
    let c = convert_objects();
    assert_eq!((c.report.scenery, c.report.scenery_palette), (2, 1), "two placements, one object");
    let l = layout_of(BlockKind::Scenery);
    assert_eq!(l.stride as usize, SCENERY_PLACEMENT);
    let pal = l.palette.as_ref().unwrap();
    let (n, palette) = child(&c.root, pal.offset);
    assert_eq!(n, 1);
    let thing = Object { group: "scen".into(), path: THING.into() }.key("halo3\\");
    assert_eq!(ref_at(&c, palette, 0, pal.stride as usize, 0), Some(thing));
    let (n, placed) = child(&c.root, l.offset);
    assert_eq!(n, 2);
    let e = |k: usize| &placed.bytes[k * SCENERY_PLACEMENT..(k + 1) * SCENERY_PLACEMENT];
    for k in 0..2 {
        assert_eq!(u16_at(e(k), placement::PALETTE), 0);
        assert_eq!(u16_at(e(k), placement::NAME), u16::MAX);
        assert_eq!(e(k)[placement::TYPE], object_type::SCENERY);
        assert_eq!(e(k)[placement::SOURCE], 1);
        assert_eq!(u16_at(e(k), placement::ORIGIN_BSP), u16::MAX);
        assert_eq!(u16_at(e(k), placement::WORD_32), u16::MAX);
    }
    assert_eq!((f32_at(e(0), 8), f32_at(e(0), 0x0c), f32_at(e(0), 0x10)), (1.0, 2.0, 3.0));
    assert_eq!(f32_at(e(0), placement::ROTATION), 0.5);
    assert_eq!(f32_at(e(0), placement::SCALE), 2.0);
    assert_eq!(f32_at(e(1), placement::SCALE), 1.0, "a scale of 0 is 1");
    assert_eq!(u32::from_le_bytes(e(0)[4..8].try_into().unwrap()), 1, "not placed automatically");
    let ids: Vec<u32> =
        (0..2).map(|k| u32::from_le_bytes(e(k)[placement::UNIQUE_ID..placement::UNIQUE_ID + 4].try_into().unwrap())).collect();
    assert_eq!(ids, [0x4833_0000, 0x4833_0001]);
}

#[test]
fn machines_are_placed_with_their_groups_and_flags() {
    let c = convert_objects();
    assert_eq!((c.report.machines, c.report.machine_palette), (1, 1));
    let l = layout_of(BlockKind::Machines);
    assert_eq!(l.stride as usize, MACHINE_PLACEMENT);
    let pal = l.palette.as_ref().unwrap();
    let (_, palette) = child(&c.root, pal.offset);
    let cannon = Object { group: "mach".into(), path: CANNON.into() }.key("halo3\\");
    assert_eq!(ref_at(&c, palette, 0, pal.stride as usize, 0), Some(cannon.clone()));
    let (n, placed) = child(&c.root, l.offset);
    assert_eq!(n, 1);
    let e = &placed.bytes[..MACHINE_PLACEMENT];
    assert_eq!(e[placement::TYPE], object_type::MACHINE);
    assert_eq!(u16_at(e, placement::POWER_GROUP), u16::MAX, "no power group");
    assert_eq!(u16_at(e, placement::POSITION_GROUP), 1);
    assert_eq!(u32_at(e, placement::DEVICE_FLAGS), 0b101);
    assert_eq!(u32_at(e, placement::OWN_FLAGS), 0b11, "ignores player (bit 6) is Halo 3's alone");
    // Unique IDs run on from the scenery's.
    assert_eq!(u32::from_le_bytes(e[placement::UNIQUE_ID..placement::UNIQUE_ID + 4].try_into().unwrap()), 0x4833_0002);
    let u: Vec<_> = c.report.unmapped.iter().filter(|u| u.key == cannon).collect();
    assert!(u.iter().all(|u| !u.dropped), "{u:?}");
    assert!(u.iter().any(|u| u.why.contains("ignores player")), "{u:?}");
}

#[test]
fn controls_are_placed_on_their_ctrl_tag_with_the_device_groups() {
    let c = convert_objects();
    assert_eq!((c.report.controls, c.report.control_palette, c.report.device_groups), (1, 1, 2));
    let (n, palette) = child(&c.root, CONTROL_PALETTE);
    assert_eq!(n, 1);
    let lift = Object { group: "ctrl".into(), path: LIFT.into() }.key("halo3\\");
    assert_eq!(ref_at(&c, palette, 0, CONTROL_PALETTE_STRIDE, 0), Some(lift));
    let (n, placed) = child(&c.root, CONTROLS);
    assert_eq!((n, placed.bytes.len()), (1, CONTROL_PLACEMENT));
    let e = &placed.bytes[..];
    assert_eq!(e[placement::TYPE], object_type::CONTROL);
    assert_eq!(u16_at(e, placement::POWER_GROUP), 0);
    assert_eq!(u16_at(e, placement::POSITION_GROUP), 1);
    assert_eq!(u32_at(e, placement::DEVICE_FLAGS), 0x11);
    assert_eq!(u32_at(e, placement::OWN_FLAGS), 1, "usable from both sides; bit 1 is not a control flag");
    // The device groups: name, value, change only once.
    let (n, groups) = child(&c.root, DEVICE_GROUPS);
    assert_eq!((n, groups.bytes.len()), (2, 2 * DEVICE_GROUP));
    assert_eq!(&groups.bytes[..10], b"lift power");
    assert_eq!(f32_at(&groups.bytes, 0x20), 1.0);
    assert_eq!(f32_at(&groups.bytes[DEVICE_GROUP..], 0x20), 0.5);
    assert_eq!(u32_at(&groups.bytes[DEVICE_GROUP..], 0x24), 1);
}

#[test]
fn a_group_the_scenario_does_not_hold_is_none_and_named() {
    let mut p = place("machines", obj("mach", CANNON), [0.0; 3], None);
    p.groups = [2, 0];
    let mut b = Block::zeroed(MACHINE_PLACEMENT);
    let lost = device_fields(&mut b, &p, 2, false);
    assert_eq!(u16_at(&b.bytes, placement::POWER_GROUP), u16::MAX);
    assert_eq!(u16_at(&b.bytes, placement::POSITION_GROUP), 0);
    assert!(lost.iter().any(|l| l.contains("power 2")), "{lost:?}");
}

#[test]
fn crates_are_placed_on_their_converted_crate() {
    // Before, every crate outside objects\multi was left out ("a crate: its
    // physics model is not converted") and the crates block was empty.
    let c = convert_objects();
    assert_eq!((c.report.crates, c.report.crate_palette), (1, 1));
    let l = layout_of(BlockKind::Crates);
    assert_eq!((l.offset, l.stride as usize), (0x328, CRATE_PLACEMENT));
    let pal = l.palette.as_ref().unwrap();
    assert_eq!((pal.offset, pal.stride), (0x330, 0x28));
    let (n, palette) = child(&c.root, pal.offset);
    assert_eq!(n, 1);
    let battery = Object { group: "bloc".into(), path: BATTERY.into() }.key("halo3\\");
    assert_eq!(ref_at(&c, palette, 0, pal.stride as usize, 0), Some(battery));
    let (n, placed) = child(&c.root, l.offset);
    assert_eq!((n, placed.bytes.len()), (1, CRATE_PLACEMENT));
    let e = &placed.bytes[..];
    assert_eq!(u16_at(e, placement::PALETTE), 0);
    assert_eq!(e[placement::TYPE], object_type::CRATE, "object type 11");
    assert_eq!(e[placement::SOURCE], 1);
    assert_eq!((f32_at(e, 8), f32_at(e, 0x0c), f32_at(e, 0x10)), (3.0, 2.0, 1.0));
    assert_eq!(f32_at(e, placement::SCALE), 1.0);
    // Unique IDs run on from the scenery's and the machines'.
    assert_eq!(u32::from_le_bytes(e[placement::UNIQUE_ID..placement::UNIQUE_ID + 4].try_into().unwrap()), 0x4833_0004);
    // No device fields: a crate's tail stays zero.
    assert!(e[placement::POWER_GROUP..].iter().all(|&b| b == 0));
}

#[test]
fn a_crate_converted_as_scenery_is_placed_in_the_scenery_block() {
    // A crate with no collision model converts to a scen
    // (objects::halo2_group); before, the crates block was chosen by the
    // Halo 3 block and the placement named a scen from the crates palette.
    let holo = "objects\\levels\\multi\\guardian\\jittery_holo\\jittery_holo_01";
    let as_scenery = |o: &Object| -> std::result::Result<TagKey, String> {
        if o.path == holo {
            Ok(TagKey::new(FourCC(*b"scen"), format!("halo3\\{}", o.path)))
        } else {
            objects(o)
        }
    };
    let src = Source {
        path: "levels\\multi\\test\\test".into(),
        placements: vec![
            place("crates", obj("bloc", holo), [1.0, 2.0, 3.0], Some(mp(NEUTRAL))),
            place("crates", obj("bloc", BATTERY), [3.0, 2.0, 1.0], Some(mp(NEUTRAL))),
        ],
        ..Source::default()
    };
    let bsps = [bsp()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\multi\\test\\test"),
        bsps: &bsps,
        fog: Some(fog()),
        items: &items,
        objects: &as_scenery,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    let c = convert(&src, &level).unwrap();
    assert_eq!((c.report.scenery, c.report.scenery_palette), (1, 1));
    assert_eq!((c.report.crates, c.report.crate_palette), (1, 1));
    let l = layout_of(BlockKind::Scenery);
    let (_, placed) = child(&c.root, l.offset);
    assert_eq!(placed.bytes.len(), SCENERY_PLACEMENT);
    assert_eq!(placed.bytes[placement::TYPE], object_type::SCENERY);
    let pal = l.palette.as_ref().unwrap();
    let (_, palette) = child(&c.root, pal.offset);
    let want = TagKey::new(FourCC(*b"scen"), format!("halo3\\{holo}"));
    assert_eq!(ref_at(&c, palette, 0, pal.stride as usize, 0), Some(want));
}

#[test]
fn only_confirmed_sky_children_leave_the_original_scenery_block() {
    let mut src = source();
    let child = obj("scen", THING).unwrap();
    let mut row = place("scenery", Some(child.clone()), [0.0; 3], None);
    row.index = 42;
    src.placements.push(row.clone());
    src.skies.push(obj("scen", SKY_PATH));
    src.sky_attachments.push(SkyAttachment {
        sky_index: 0,
        scenery_index: 42,
        child,
        bsp_mask: 1,
        parent_marker: "socket".into(),
        connection_marker: String::new(),
        variant: String::new(),
        scale: 1.0,
        unsupported: None,
    });
    assert_eq!(convert_fixture(&src).report.scenery, 2);
    src.bound_sky_scenery.insert(42);
    assert_eq!(convert_fixture(&src).report.scenery, 1);
    row.block = "crates";
    assert!(!sky_children::bound(&src, &row));
    src.bound_sky_scenery.insert(41);
    assert!(sky_children::validate_bound(&src).is_err());
    src.bound_sky_scenery.remove(&41);
    src.placements.last_mut().unwrap().flags = 1;
    assert!(sky_children::validate_bound(&src).is_err());
    src.placements.last_mut().unwrap().flags = 0;
    src.skies[0] = None;
    assert!(sky_children::validate_bound(&src).is_err());
}

#[test]
fn the_skies_block_names_each_converted_sky() {
    // Before, the scenario's skies block was empty: the level drew no sky.
    let c = convert_objects();
    assert_eq!(c.report.skies, 1);
    let (n, skies_block) = child(&c.root, SKIES);
    assert_eq!((n, skies_block.bytes.len()), (1, SKY));
    let want = TagKey::new(FourCC(*b"sky "), format!("halo3\\{SKY_PATH}"));
    assert_eq!(ref_at(&c, skies_block, 0, SKY, 0), Some(want));
    assert!(c.report.lines().iter().any(|l| l.contains("skies element 1 names no sky object")), "{:?}", c.report.lines());
}

#[test]
fn what_does_not_become_an_object_is_named() {
    let c = convert_objects();
    let lines = c.report.lines().join("\n");
    for want in [
        "rock.scen: not placed: rock: not converted in this test",
        "crate.bloc: not placed: crate: not converted in this test",
        "wind.ssce: not placed: wind: not converted in this test",
    ] {
        assert!(lines.contains(want), "{want} in\n{lines}");
    }
    // The decals are the structure step's (`crate::decals`), not losses
    // of the scenario.
    assert!(!lines.contains(".decs"), "{lines}");
    // The rock, the crate, the sound and the missing sky.
    assert_eq!(c.report.dropped(), 4, "{lines}");
}

#[test]
fn a_placement_s_losses_are_its_extra_flags() {
    let mut p = place("machines", obj("mach", CANNON), [0.0; 3], Some(mp(NEUTRAL)));
    assert!(object_losses(&p).is_empty());
    p.flags = 0x21;
    p.mp.as_mut().unwrap().modes = 0b10;
    p.mp.as_mut().unwrap().symmetric = 1;
    let l = object_losses(&p).join("\n");
    for want in ["placement_flags 0x21", "game_engine_flags 0x2", "symmetric_placement 1"] {
        assert!(l.contains(want), "{want} in {l}");
    }
}

// ---------------------------------------------------------------------------
// The owner's disc.

/// Guardian's scenario through [`read`] and [`convert`], with the sandbox
/// lookup a fixed table of the Halo 2 tags this test knows.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_scenario_converts_with_its_starts_flags_and_items() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        "guardian",
    )
    .unwrap();
    let m = &mut set.main;
    let id = m.singleton(h3_map::FourCc::new("scnr").unwrap()).unwrap();
    let name = m.tag_name(id).unwrap().to_owned();
    let scnr = m.read_typed(id).unwrap();
    let src = read(m, &scnr.root, &name).unwrap();
    assert_eq!(src.starts.len(), 1);
    // The objects the object step converts, the skies and the decals.
    let as_objects: Vec<&Placement> = src.placements.iter().filter(|p| is_object(p)).collect();
    let unique: std::collections::BTreeSet<&Object> = as_objects.iter().filter_map(|p| p.object.as_ref()).collect();
    for b in ["scenery", "machines", "controls", "crates"] {
        eprintln!("{b}: {} placed as objects", as_objects.iter().filter(|p| p.block == b).count());
    }
    // Guardian's props are crates: the man cannons, the lift, the holy
    // light, the battery, the power core and the hologram, each placed as
    // a static crate.
    let crates: std::collections::BTreeSet<String> =
        as_objects.iter().filter(|p| p.block == "crates").filter_map(|p| p.object.as_ref()).map(|o| o.name()).collect();
    for want in [
        "man_cannon_guardian_ii",
        "man_cannon_guardian_iii",
        "minilift",
        "holy_light_guardian",
        "battery",
        "power_core_for_stable",
        "jittery_holo_01",
        "jittery_holo_02",
        "jittery_holo_04",
        "jittery_holo_05",
    ] {
        assert!(crates.contains(want), "{want} among the crates placed as objects: {crates:?}");
    }
    eprintln!("{} objects: {:?}", unique.len(), unique.iter().map(|o| o.key("halo3\\").to_string()).collect::<Vec<_>>());
    eprintln!("skies {:?}", src.skies);
    eprintln!("decals {:?}", src.decals);
    assert!(!src.skies.is_empty() && src.skies.iter().all(|s| s.as_ref().is_some_and(|o| o.group == "scen")));
    assert!(!as_objects.is_empty(), "Guardian places scenery and devices");
    assert!(src.decals.iter().map(|d| d.1).sum::<usize>() > 0);
    let named = |n: &str| src.placements.iter().filter(|p| p.object.as_ref().is_some_and(|o| o.name() == n)).count();
    assert_eq!(named("respawn_point"), 47);
    assert_eq!(named("respawn_point_invisible"), 6);
    assert_eq!(named("ctf_flag_spawn_point"), 2);
    assert_eq!(named("ctf_flag_return_area"), 2);
    assert_eq!(src.placements.iter().filter(|p| p.block == "weapons").count(), 20);
    assert_eq!(src.placements.iter().filter(|p| p.block == "equipment").count(), 12);
    // One retail objective from placement through palette to its flag: red's
    // CTF flag spawn, crate palette `objects\multi\ctf\ctf_flag_spawn_point`.
    let red = src
        .placements
        .iter()
        .find(|p| p.object.as_ref().is_some_and(|o| o.name() == "ctf_flag_spawn_point") && p.mp.as_ref().unwrap().team == 0)
        .unwrap();
    assert_eq!(red.block, "crates");
    let h2 = |path: &str| TagKey::new(FourCC(*b"weap"), path);
    let table = |o: &Object| -> std::result::Result<TagKey, String> {
        match o.name().as_str() {
            "assault_rifle" | "smg" => Ok(h2("objects\\weapons\\rifle\\smg\\smg")),
            "magnum" => Ok(h2("objects\\weapons\\pistol\\magnum\\magnum")),
            "frag_grenade" => Ok(TagKey::new(FourCC(*b"eqip"), "objects\\weapons\\grenade\\frag_grenade\\frag_grenade")),
            n => Err(format!("{n}: not in this test's table")),
        }
    };
    let bsps = [bsp()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), format!("halo3\\{name}")),
        bsps: &bsps,
        fog: Some(fog()),
        items: &table,
        objects: &objects,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    let c = convert(&src, &level).unwrap();
    for l in c.report.lines() {
        eprintln!("{l}");
    }
    eprintln!("starts {} flags {:?} items {}", c.report.starts, c.report.flags, c.report.items);
    // 47 + 6 respawn points + 16 initial spawn points (8 modes, 2 teams).
    assert_eq!(c.report.starts, 69);
    assert_eq!(c.report.flags[&flag_type::CTF_FLAG_SPAWN], 2);
    assert_eq!(c.report.flags[&flag_type::CTF_FLAG_RETURN], 2);
    assert_eq!(c.report.flags[&flag_type::ODDBALL_SPAWN], 5);
    assert_eq!(c.report.flags[&flag_type::TERRITORY], 5);
    assert_eq!(c.report.flags[&flag_type::ASSAULT_BOMB_SPAWN], 3);
    assert_eq!(c.report.flags[&flag_type::ASSAULT_BOMB_RETURN], 2);
    assert_eq!((0..4).filter(|h| c.report.flags.contains_key(&(flag_type::HILL + h))).count(), 4);
    // AR, SMG, two magnums, four frag grenades.
    assert_eq!(c.report.items, 8);
    let keys = |w: &str| c.report.unmapped.iter().filter(|u| u.key.path.contains(w)).count();
    assert!(keys("respawn_zone") >= 1 && keys("juggernaut_destination_static") >= 1);
    assert!(keys("gravity_hammer") >= 1 && keys("excavator") >= 1);
    c.to_store().unwrap();
}

/// A BSP whose two clusters are outside and inside.
fn bsp_with_sound() -> BspRef {
    let entry = |name: &str| crate::acoustics::Entry {
        name: name.into(),
        environment: Some(format!("sound\\reverbs\\{name}")),
        environment_fields: [1.0, 0.2],
        background: Some(format!("sound\\levels\\test\\{name}")),
        cutoff: 3.0,
        interpolation_time: 0.5,
        ..Default::default()
    };
    let acoustics = crate::acoustics::convert(&[entry("outside"), entry("inside")], &[0, 1], "halo3\\").unwrap();
    BspRef { acoustics, ..bsp() }
}

#[test]
fn the_scenario_holds_the_ambient_sound_palettes_and_each_cluster_s_entries() {
    let bsps = [bsp_with_sound()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\multi\\test\\test"),
        bsps: &bsps,
        fog: Some(fog()),
        items: &items,
        objects: &objects,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    let c = convert(&source(), &level).unwrap();
    let (n, bg) = child(&c.root, BACKGROUND_SOUNDS);
    assert_eq!((n, bg.bytes.len()), (2, 2 * 0x64));
    assert_eq!(f32_at(&bg.bytes, 0x64 + 0x44), 3.0);
    let (n, env) = child(&c.root, SOUND_ENVIRONMENTS);
    assert_eq!((n, env.bytes.len()), (2, 2 * 0x48));
    let (_, data) = child(&c.root, CLUSTER_DATA);
    let (n, backgrounds) = child(data, 0x08);
    assert_eq!(n, 2);
    assert_eq!((u16_at(&backgrounds.bytes, 0), u16_at(&backgrounds.bytes, 4)), (0, 1));
    let (_, environments) = child(data, 0x10);
    assert_eq!((u16_at(&environments.bytes, 0), u16_at(&environments.bytes, 4)), (0, 1));
    let built = c.to_store().unwrap();
    for k in bsps[0].acoustics.keys() {
        assert!(built.tag.references().contains(k), "{k}");
    }

    // A second BSP with another palette: Halo 2 has one per scenario.
    let bsps = [bsp_with_sound(), bsp()];
    let level = Level { bsps: &bsps, ..level };
    let e = convert(&source(), &level).unwrap_err().to_string();
    assert!(e.contains("acoustics palette is not the first's"), "{e}");
}

fn sound(volume_type: u32, distance: [f32; 2], cone: [f32; 2], outer_gain: f32) -> Option<SoundFields> {
    Some(SoundFields { volume_type, height: 3.0, distance, cone, outer_gain })
}

#[test]
fn sound_scenery_is_placed_at_halo_3_s_distances() {
    // Before, every sound scenery placement was left out: Valhalla's
    // creeks, rapids and waterfalls were silent.
    let mut a = place("sound_scenery", obj("ssce", CREEK), [1.0, 2.0, 3.0], None);
    a.sound = sound(0, [6.0, 12.0], [0.0, 0.0], 0.0);
    let mut b = place("sound_scenery", obj("ssce", CREEK), [4.0, 5.0, 6.0], None);
    b.sound = sound(1, [0.0, 20.0], [0.5, 1.0], -6.0);
    let mut c = place("sound_scenery", obj("ssce", CREEK), [0.0; 3], None);
    c.sound = sound(2, [0.0, 0.0], [0.0, 0.0], 0.0);
    let src = Source { path: "levels\\multi\\test\\test".into(), placements: vec![a, b, c], ..Source::default() };
    let bsps = [bsp()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\multi\\test\\test"),
        bsps: &bsps,
        fog: Some(fog()),
        items: &items,
        objects: &objects,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    let out = convert(&src, &level).unwrap();
    assert_eq!((out.report.sound_scenery, out.report.sound_scenery_palette), (3, 1));
    let l = layout_of(BlockKind::SoundScenery);
    assert_eq!((l.offset, l.stride as usize), (0xd8, SOUND_PLACEMENT));
    let pal = l.palette.as_ref().unwrap();
    let (_, palette) = child(&out.root, pal.offset);
    let creek = Object { group: "ssce".into(), path: CREEK.into() }.key("halo3\\");
    assert_eq!(ref_at(&out, palette, 0, pal.stride as usize, 0), Some(creek));
    let (n, placed) = child(&out.root, l.offset);
    assert_eq!(n, 3);
    let at = |k: usize, o: usize| f32::from_le_bytes(placed.bytes[k * SOUND_PLACEMENT + o..][..4].try_into().unwrap());
    let word = |k: usize, o: usize| u16::from_le_bytes(placed.bytes[k * SOUND_PLACEMENT + o..][..2].try_into().unwrap());
    let pi = std::f32::consts::PI;
    // Each bound: the placement's override when above 0, else the ssce's.
    assert_eq!([at(0, sound::DISTANCE), at(0, sound::DISTANCE + 4)], [6.0, 12.0]);
    assert_eq!([at(1, sound::DISTANCE), at(1, sound::DISTANCE + 4)], [2.0, 20.0]);
    assert_eq!([at(2, sound::DISTANCE), at(2, sound::DISTANCE + 4)], [2.0, 9.0]);
    assert_eq!([at(0, sound::CONE), at(0, sound::CONE + 4)], [pi, pi]);
    assert_eq!([at(1, sound::CONE), at(1, sound::CONE + 4)], [0.5, 1.0]);
    assert_eq!((at(0, sound::OUTER_GAIN), at(1, sound::OUTER_GAIN)), (0.0, -6.0));
    assert_eq!([word(0, sound::VOLUME_TYPE), word(1, sound::VOLUME_TYPE), word(2, sound::VOLUME_TYPE)], [0, 1, 0]);
    assert_eq!(at(1, sound::HEIGHT), 3.0);
    assert_eq!(placed.bytes[SOUND_PLACEMENT + placement::TYPE], object_type::SOUND_SCENERY);
    assert_eq!(at(1, placement::POSITION), 4.0);
    let lines = out.report.lines().join("\n");
    assert!(lines.contains("placed without: volume type pill"), "{lines}");
    assert_eq!(out.report.dropped(), 0, "{lines}");
}

// ---------------------------------------------------------------------------
// Structure BSP objects and AI characters.

/// The matrix of quaternion `q` (`i, j, k, w`).
fn matrix_of(q: [f32; 4]) -> [[f64; 3]; 3] {
    let [x, y, z, w] = q.map(f64::from);
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

/// `Rz(yaw) * Ry(-pitch) * Rx(roll)`, [`Placement::rotation`]'s meaning.
fn euler_matrix([yaw, pitch, roll]: [f32; 3]) -> [[f64; 3]; 3] {
    let (sy, cy) = f64::from(yaw).sin_cos();
    let (sp, cp) = f64::from(-pitch).sin_cos();
    let (sr, cr) = f64::from(roll).sin_cos();
    [
        [cy * cp, cy * sp * sr - sy * cr, cy * sp * cr + sy * sr],
        [sy * cp, sy * sp * sr + cy * cr, sy * sp * cr - cy * sr],
        [-sp, cp * sr, cp * cr],
    ]
}

#[test]
fn a_quaternion_is_yaw_pitch_and_roll_of_a_placement() {
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-5);
    // Yaw alone turns about up; pitch tips forward up (a rotation about
    // `y` by minus the pitch); roll turns about forward.
    assert!(near(euler_of([0.0, 0.0, (0.5f32).sin(), (0.5f32).cos()]), [1.0, 0.0, 0.0]));
    assert!(near(euler_of([0.0, (-0.25f32).sin(), 0.0, (0.25f32).cos()]), [0.0, 0.5, 0.0]));
    assert!(near(euler_of([(0.3f32).sin(), 0.0, 0.0, (0.3f32).cos()]), [0.0, 0.0, 0.6]));
    assert_eq!(euler_of([0.0; 4]), [0.0; 3], "a zero quaternion is no rotation");
    assert!(near(euler_of([0.0, 0.0, 0.0, 2.0]), [0.0; 3]), "a quaternion need not be unit");
    // Any turn is the rotation of the angles it gives.
    for q in [[0.1f32, 0.2, 0.3, 0.9], [-0.5, 0.1, 0.7, 0.3], [0.4, -0.4, 0.4, 0.7]] {
        let n = q.iter().map(|c| c * c).sum::<f32>().sqrt();
        let q = q.map(|c| c / n);
        let (a, b) = (matrix_of(q), euler_matrix(euler_of(q)));
        for r in 0..3 {
            for c in 0..3 {
                assert!((a[r][c] - b[r][c]).abs() < 1e-5, "{q:?}: [{r}][{c}] {} vs {}", a[r][c], b[r][c]);
            }
        }
    }
}

fn bsp_source() -> Source {
    let mut thing = place(BSP_SCENERY, obj("scen", THING), [1.0, 2.0, 3.0], None);
    thing.rotation = euler_of([0.0, 0.0, (0.5f32).sin(), (0.5f32).cos()]);
    thing.scale = 2.0;
    Source {
        path: "levels\\multi\\test\\test".into(),
        placements: vec![
            thing,
            place(BSP_CRATES, obj("bloc", BATTERY), [4.0, 5.0, 6.0], None),
            place(BSP_MACHINES, obj("mach", CANNON), [7.0, 8.0, 9.0], None),
            place(BSP_CONTROLS, obj("ctrl", LIFT), [0.0; 3], None),
            place(BSP_SCENERY, obj("scen", "objects\\levels\\rock\\rock"), [0.0; 3], None),
            place(BSP_OTHER, obj("vehi", "objects\\vehicles\\ghost\\ghost"), [0.0; 3], None),
        ],
        ..Source::default()
    }
}

fn convert_bsp(src: &Source) -> Converted {
    let bsps = [bsp()];
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\multi\\test\\test"),
        bsps: &bsps,
        fog: Some(fog()),
        items: &items,
        objects: &objects,
        skies: &skies,
        sound_scenery: &sound_scenery,
    };
    convert(src, &level).unwrap()
}

#[test]
fn a_structure_bsp_s_objects_are_placed_like_the_scenario_s_own() {
    let src = bsp_source();
    assert_eq!(src.placements.iter().filter(|p| is_object(p)).count(), 5, "all but the vehicle are objects");
    let c = convert_bsp(&src);
    assert_eq!((c.report.scenery, c.report.machines, c.report.crates, c.report.controls), (1, 1, 1, 1));
    let l = layout_of(BlockKind::Scenery);
    let (n, placed) = child(&c.root, l.offset);
    assert_eq!(n, 1);
    let e = &placed.bytes[..SCENERY_PLACEMENT];
    assert_eq!((f32_at(e, 8), f32_at(e, 0x0c), f32_at(e, 0x10)), (1.0, 2.0, 3.0));
    assert!((f32_at(e, placement::ROTATION) - 1.0).abs() < 1e-6, "the quaternion's yaw");
    assert_eq!(f32_at(e, placement::SCALE), 2.0);
    assert_eq!(e[placement::TYPE], object_type::SCENERY);
    // A control is placed on its `ctrl`, as the scenario's own are.
    let (n, _) = child(&c.root, CONTROLS);
    assert_eq!(n, 1);
    // What is not placed is named: the rock that does not convert and the
    // vehicle no object block places.
    let lines = c.report.lines().join("\n");
    for want in [
        "rock.scen: not placed: rock: not converted in this test",
        "ghost.vehi: not placed: a structure BSP object of group vehi: only scenery, crates, machines and controls are placed",
    ] {
        assert!(lines.contains(want), "{want} in\n{lines}");
    }
    assert_eq!(c.report.dropped(), 2, "{lines}");
}

#[test]
fn a_structure_bsp_scenery_under_objects_multi_is_not_a_spawn_point() {
    let src = Source {
        placements: vec![place(BSP_SCENERY, obj("scen", "objects\\multi\\spawning\\respawn_point"), [1.0; 3], None)],
        ..bsp_source()
    };
    let c = convert_bsp(&src);
    assert_eq!(c.report.starts, 0, "the scenario's spawn points are its own block's");
}

#[test]
fn an_ai_character_is_a_named_loss_with_what_names_it() {
    let src = Source {
        path: "levels\\multi\\test\\test".into(),
        characters: vec![
            CharacterUse { object: obj("char", "characters\\sentinel\\sentinel"), fire_teams: 2, locations: 5 },
            CharacterUse { object: None, fire_teams: 0, locations: 0 },
        ],
        squads: 3,
        ..Source::default()
    };
    let c = convert_bsp(&src);
    let lines = c.report.lines().join("\n");
    let why = character_loss(&src.characters[0], 3);
    assert!(why.contains("2 fire team(s) and 5 starting location(s)") && why.contains("3 squad(s)"), "{why}");
    assert!(lines.contains(&format!("sentinel.char: not placed: {why}")), "{lines}");
    assert!(lines.contains("character_palette"), "an empty palette entry is named: {lines}");
    assert_eq!(c.report.dropped(), 2, "{lines}");
}

/// Isolation's and Snowbound's structure BSP objects and Isolation's AI
/// squads (none), from the disc: what the survey counted and no step read
/// (docs/games/h3/notes/2026-12-06-seven-maps-survey.md).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_isolation_and_snowbound_structure_objects_and_characters() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let open = |map: &str| {
        h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap()
    };
    // Both maps' environment object palette entries name no definition in
    // retail (a null reference), so the objects are not placed from here.
    for (map, want, named) in [("isolation", 1, 0), ("snowbound", 9, 0)] {
        let mut set = open(map);
        // Read as if the scenario placed none of them.
        let placed = std::collections::BTreeSet::new();
        let sbsp = h3_map::FourCc::new("sbsp").unwrap();
        let mut found = Vec::new();
        for (n, name) in crate::structure::bsp_names(&mut set).unwrap().iter().enumerate() {
            let id = set.main.find_tag(name, sbsp).unwrap();
            let tag = set.main.read_typed(id).unwrap();
            found.extend(read_environment_objects(&set.main, &tag.root, n as i16, &placed).unwrap());
        }
        for p in &found {
            eprintln!(
                "{map}: {} {:?} at {:?} yaw/pitch/roll {:?}",
                p.block,
                p.object.as_ref().map(|o| o.key("halo3\\").to_string()),
                p.position,
                p.rotation
            );
        }
        assert_eq!(found.len(), want, "{map}: the survey's environment object count");
        assert_eq!(found.iter().filter(|p| p.object.is_some()).count(), named, "{map}: the ones that name their definition");
        assert!(found.iter().all(|p| p.position.iter().all(|c| c.is_finite() && c.abs() < 5000.0)), "{map}: world positions");
    }
    let mut set = open("isolation");
    let id = set.main.singleton(h3_map::FourCc::new("scnr").unwrap()).unwrap();
    let name = set.main.tag_name(id).unwrap().to_owned();
    let scnr = set.main.read_typed(id).unwrap();
    let src = read(&set.main, &scnr.root, &name).unwrap();
    eprintln!("{} squads, characters {:?}", src.squads, src.characters);
    // Isolation's two `char` tags are in the map, not in its scenario: the
    // retail scenario has no squads and an empty character palette.
    assert_eq!((src.squads, src.characters.len()), (0, 0), "Isolation's scenario places no AI");
}

// ---------------------------------------------------------------------------
// Creatures and flocks.

/// Tag memory for a decoded `scnr`: regions at addresses, zero elsewhere.
#[derive(Default)]
struct Mem(std::collections::BTreeMap<u32, Vec<u8>>);

impl h3_map::tag::TagMemory for Mem {
    fn read_addr(&mut self, addr: u32, len: usize) -> h3_map::Result<Vec<u8>> {
        let mut out = vec![0u8; len];
        for (&at, bytes) in &self.0 {
            for (i, b) in bytes.iter().enumerate() {
                let a = at as usize + i;
                if a >= addr as usize && a < addr as usize + len {
                    out[a - addr as usize] = *b;
                }
            }
        }
        Ok(out)
    }
}

/// Writes `bytes` at the field `name` of a struct of `def` held in `b`.
fn set(b: &mut [u8], def: &h3_map::def::StructDef, name: &str, bytes: &[u8]) {
    let i = def.index(name).unwrap_or_else(|| panic!("{} has no {name}", def.name));
    let o = def.fields[i].offset as usize;
    b[o..o + bytes.len()].copy_from_slice(bytes);
}

/// Writes a block field's count and the address of its elements.
fn block_header(b: &mut [u8], def: &h3_map::def::StructDef, name: &str, count: u32, addr: u32) {
    set(b, def, name, &count.to_be_bytes());
    let o = def.fields[def.index(name).unwrap()].offset as usize + 4;
    b[o..o + 4].copy_from_slice(&addr.to_be_bytes());
}

fn child_def<'a>(d: &'a h3_map::def::StructDef, name: &str) -> &'a h3_map::def::StructDef {
    match &d.fields[d.index(name).unwrap()].kind {
        h3_map::def::Kind::Block(e) => e,
        _ => panic!("{name} is not a block"),
    }
}

/// A tag reference's 16 bytes: the group and the datum with tag `index`.
fn tag_ref_bytes(group: &str, index: u16) -> [u8; 16] {
    let mut r = [0u8; 16];
    r[..4].copy_from_slice(group.as_bytes());
    r[12..].copy_from_slice(&h3_map::TagId::new(index, 0).0.to_be_bytes());
    r
}

/// The object an artist places with the structure has the scenario
/// placement the editor made of it, under the same `unique_id`: only one
/// without a placement is the structure's to place.
#[test]
fn a_structure_object_the_scenario_places_is_not_read_again() {
    let group = |code: &str| h3_map::def::group(h3_map::FourCc::new(code).unwrap()).unwrap();
    let (scnr, sbsp) = (group("scnr"), group("sbsp"));
    let mut mem = Mem::default();
    let mut r = vec![0u8; scnr.root.size as usize];
    for (block, ids, at) in [("scenery", &[0x11u32, 0][..], 0x4100_0000u32), ("machines", &[0x22][..], 0x4200_0000)] {
        let def = child_def(&scnr.root, block);
        block_header(&mut r, &scnr.root, block, ids.len() as u32, at);
        for (i, id) in ids.iter().enumerate() {
            let mut e = vec![0u8; def.size as usize];
            set(&mut e, def, "unique_id", &id.to_be_bytes());
            mem.0.insert(at + i as u32 * def.size, e);
        }
    }
    mem.0.insert(0x4000_0000, r);
    let scenario = h3_map::tag::read_root(&mut mem, h3_map::TagId::new(0, 0), 0x4000_0000, scnr).unwrap();
    let placed = placed_ids(&scenario.root);
    assert_eq!(placed, BTreeSet::from([0x11, 0x22]), "an empty id is no object's");

    let mut mem = Mem::default();
    let mut r = vec![0u8; sbsp.root.size as usize];
    let (palette, objects) =
        (child_def(&sbsp.root, "environment_object_palette"), child_def(&sbsp.root, "environment_objects"));
    block_header(&mut r, &sbsp.root, "environment_object_palette", 2, 0x4100_0000);
    block_header(&mut r, &sbsp.root, "environment_objects", 4, 0x4200_0000);
    mem.0.insert(0x4000_0000, r);
    let mut null = tag_ref_bytes("scen", 0);
    null[12..].copy_from_slice(&u32::MAX.to_be_bytes());
    for (i, reference) in [null, tag_ref_bytes("mach", 5)].iter().enumerate() {
        let mut e = vec![0u8; palette.size as usize];
        set(&mut e, palette, "definition", reference);
        mem.0.insert(0x4100_0000 + i as u32 * palette.size, e);
    }
    for (i, (entry, id)) in [(0u16, 0x11u32), (0, 0x22), (0, 0x33), (1, 0)].into_iter().enumerate() {
        let mut e = vec![0u8; objects.size as usize];
        set(&mut e, objects, "palette_index", &entry.to_be_bytes());
        set(&mut e, objects, "unique_id", &id.to_be_bytes());
        mem.0.insert(0x4200_0000 + i as u32 * objects.size, e);
    }
    let structure = h3_map::tag::read_root(&mut mem, h3_map::TagId::new(1, 0), 0x4000_0000, sbsp).unwrap();
    let door = || obj("mach", "objects\\levels\\door\\door");
    let found = environment_placements(&structure.root, 3, &placed, &|_| door()).unwrap();
    let found: Vec<_> = found.into_iter().map(|p| (p.block, p.index, p.bsp, p.object)).collect();
    assert_eq!(found, [(BSP_OTHER, 2, 3, None), (BSP_MACHINES, 3, 3, door())]);
}

const CREATURE_TAGS: [&str; 2] = ["objects\\characters\\sentinel\\sentinel", "objects\\characters\\bird\\bird"];
const FLOCK_TAGS: [&str; 2] = ["objects\\characters\\sentinel\\flock\\sentinel", "objects\\characters\\bird\\flock\\bird"];

/// An invented `scnr` with two creature tags, two flock tags and three
/// flocks, decoded and read; `placements` is the `creatures` block's count
/// word.
fn creature_source(placements: u32) -> Source {
    let scnr = h3_map::def::group(h3_map::FourCc::new("scnr").unwrap()).unwrap();
    let root = &scnr.root;
    let (cpal, fpal, flocks) =
        (child_def(root, "creatures_palette"), child_def(root, "flock_palette"), child_def(root, "flocks"));
    let mut mem = Mem::default();
    let mut r = vec![0u8; root.size as usize];
    block_header(&mut r, root, "creatures_palette", 2, 0x4100_0000);
    block_header(&mut r, root, "flock_palette", 2, 0x4200_0000);
    block_header(&mut r, root, "flocks", 3, 0x4300_0000);
    set(&mut r, root, "creatures_block", &placements.to_be_bytes());
    mem.0.insert(0x4000_0000, r);
    for i in 0..2u16 {
        let mut e = vec![0u8; cpal.size as usize];
        set(&mut e, cpal, "creature", &tag_ref_bytes("crea", i));
        mem.0.insert(0x4100_0000 + u32::from(i) * cpal.size, e);
        let mut e = vec![0u8; fpal.size as usize];
        set(&mut e, fpal, "flock", &tag_ref_bytes("flck", 10 + i));
        mem.0.insert(0x4200_0000 + u32::from(i) * fpal.size, e);
    }
    // (flock palette, creature palette, boid count, sources, sinks)
    let spec = [(0u16, 1u16, (3i16, 10i16), 2u32, 1u32), (0, 1, (0, 4), 0, 0), (1, 0, (1, 2), 3, 0)];
    for (i, &(tag, creature, boids, sources, sinks)) in spec.iter().enumerate() {
        let mut e = vec![0u8; flocks.size as usize];
        set(&mut e, flocks, "flock_palette_index", &tag.to_be_bytes());
        set(&mut e, flocks, "creature_palette_index", &creature.to_be_bytes());
        let mut range = boids.0.to_be_bytes().to_vec();
        range.extend(boids.1.to_be_bytes());
        set(&mut e, flocks, "boid_count", &range);
        block_header(&mut e, flocks, "sources", sources, 0x4400_0000 + i as u32 * 0x1000);
        block_header(&mut e, flocks, "sinks", sinks, 0x4500_0000 + i as u32 * 0x1000);
        mem.0.insert(0x4300_0000 + i as u32 * flocks.size, e);
    }
    let tag = h3_map::tag::read_root(&mut mem, h3_map::TagId::new(0, 0), 0x4000_0000, scnr).unwrap();
    // A reference names its path by its datum: creatures 0 and 1, flocks 10 and 11.
    let object = |e: &Struct, field: &str| {
        let i = e.tag_ref(field)?.datum.index();
        match field {
            "creature" => obj("crea", CREATURE_TAGS[i]),
            _ => obj("flck", FLOCK_TAGS[i - 10]),
        }
    };
    let mut out = Source::default();
    read_creatures(&tag.root, &object, &|_, _| String::new(), &mut out);
    out
}

#[test]
fn the_creature_and_flock_blocks_are_read_with_their_palettes() {
    let src = creature_source(0);
    assert_eq!(src.creatures.len(), 2);
    assert_eq!((src.creatures[0].flocks, src.creatures[1].flocks), (1, 2), "flocks naming each creature");
    assert_eq!(src.creatures[1].object, obj("crea", CREATURE_TAGS[1]));
    assert_eq!(src.flock_tags.len(), 2);
    let (a, b) = (&src.flock_tags[0], &src.flock_tags[1]);
    assert_eq!((a.flocks, a.sources, a.sinks, a.boids), (2, 2, 1, 14), "boids are the largest counts, summed");
    assert_eq!(a.creatures, vec![CREATURE_TAGS[1].to_owned()], "a creature is listed once");
    assert_eq!((b.flocks, b.sources, b.sinks, b.boids), (1, 3, 0, 2));
    assert_eq!(b.creatures, vec![CREATURE_TAGS[0].to_owned()]);
    assert_eq!(a.object, obj("flck", FLOCK_TAGS[0]));
    assert_eq!(src.creature_placements, 0);
    assert_eq!(creature_source(4).creature_placements, 4, "the creatures block's count word");
}

/// A flock's steering numbers, each a different value so a misplaced one
/// shows.
fn params() -> Params {
    Params {
        forward_scale: 0.5,
        leveling_force_scale: 0.3,
        sink_scale: 0.7,
        average_throttle: 0.6,
        maximum_throttle: 1.0,
        movement_weight_threshold: 0.1,
        danger_radius: 2.0,
        danger_scale: 1.5,
        target_scale: 0.0,
        target_distance: 0.0,
        target_delay_time: 0.0,
        target_kill_chance: 0.0,
        random_offset_scale: 0.2,
        random_offset_period: [1.0, 3.0],
        neighborhood_radius: 4.0,
        perception_angle: 2.094,
        avoidance_scale: 0.9,
        avoidance_radius: 1.5,
        alignment_scale: 0.25,
        position_scale: 0.4,
        position_minimum_radius: 1.0,
        position_maximum_radius: 6.0,
    }
}

/// [`creature_source`] with its three flocks given sources, sinks, a volume
/// and the steering numbers of [`params`]: the first two release the bird
/// (the one creature that converts in these tests), the third the sentinel.
fn flock_source() -> Source {
    let mut src = Source { path: "levels\\multi\\test\\test".into(), ..creature_source(0) };
    for t in &mut src.flock_tags {
        t.params = Some(Ok(params()));
    }
    src.volumes = vec![
        flocks::Volume {
            name: "bird_box".into(),
            position: [1.0, 2.0, 3.0],
            extents: [4.0, 5.0, 6.0],
            object_name: -1,
            node: -1,
            ..Default::default()
        },
        flocks::Volume { name: "unused".into(), ..Default::default() },
    ];
    let f = &mut src.flocks[0];
    f.bsp = 1;
    f.volume = 0;
    f.ecology_margin = 2.5;
    f.production = [1.0, 3.0];
    f.scale = [0.4, 0.65];
    f.sources = vec![flocks::FlockSource {
        position: [1.0, 2.0, 3.0],
        starting: [0.5, 0.25],
        radius: 2.0,
        weight: 3.0,
        ..Default::default()
    }];
    f.sinks = vec![[4.0, 5.0, 6.0, 7.0]];
    f.name = "gulls".into();
    src.flocks[1].volume = 7;
    src
}

#[test]
fn flocks_are_read_with_their_palette_indices_and_counts() {
    let src = creature_source(0);
    assert_eq!(src.flocks.len(), 3);
    let counts: Vec<_> =
        src.flocks.iter().map(|f| (f.palette, f.creature, f.boids, f.sources.len(), f.sinks.len())).collect();
    assert_eq!(
        counts,
        vec![(Some(0), Some(1), [3, 10], 2, 1), (Some(0), Some(1), [0, 4], 0, 0), (Some(1), Some(0), [1, 2], 3, 0)]
    );
    assert!(src.volumes.is_empty());
}

#[test]
fn a_flock_becomes_a_halo_2_flock_naming_its_creature() {
    let c = convert_bsp(&flock_source());
    assert_eq!((c.report.flocks, c.report.flock_volumes), (2, 1), "the sentinel's flock is left out, one volume is named");
    let (n, e) = child(&c.root, flocks::FLOCKS);
    assert_eq!(n, 2);
    assert_eq!(e.bytes.len(), 2 * flocks::FLOCK);
    let f = &e.bytes[..flocks::FLOCK];
    assert_eq!(u16_at(f, flocks::at::BSP), 0, "bsp 1 names no bsp of a one-bsp level: written 0");
    assert_eq!(u16_at(f, flocks::at::VOLUME), 0, "the first volume named is element 0");
    assert_eq!(f32_at(f, flocks::at::ECOLOGY_MARGIN), 2.5);
    assert_eq!(f32_at(f, flocks::at::PRODUCTION), 2.0, "the mean of 1 and 3");
    assert_eq!((f32_at(f, flocks::at::SCALE), f32_at(f, flocks::at::SCALE + 4)), (0.4, 0.65));
    assert_eq!((u16_at(f, flocks::at::BOIDS), u16_at(f, flocks::at::BOIDS + 2)), (3, 10), "the largest is the most objects");
    // The steering numbers in Halo 2's order.
    let p: Vec<f32> = (0..19).map(|k| f32_at(f, flocks::at::PARAMS + 4 * k)).collect();
    assert_eq!(p, params().halo2().to_vec());
    assert_eq!(p[0], 4.0, "the neighbourhood radius is first");
    assert_eq!(p[7], 2.094, "the perception angle is the eighth, at +0x50");
    // The creature is the bird's `crea`, the name a string ID, the blocks sized.
    let at = |off: u32| e.fixups.iter().find(|x| x.offset == off).map(|x| &x.kind);
    assert!(matches!(at(flocks::at::CREATURE), Some(FixupKind::TagRef(_))));
    assert!(matches!(at(flocks::at::NAME), Some(FixupKind::StringId(n)) if n == "gulls"));
    let Some(FixupKind::Block { count, child: sources }) = at(flocks::at::SOURCES) else {
        panic!("no sources")
    };
    assert_eq!((*count, sources.bytes.len()), (1, flocks::SOURCE));
    let s = &sources.bytes;
    assert_eq!([f32_at(s, 0), f32_at(s, 4), f32_at(s, 8)], [1.0, 2.0, 3.0]);
    assert_eq!([f32_at(s, 0xc), f32_at(s, 0x10), f32_at(s, 0x14), f32_at(s, 0x18)], [0.5, 0.25, 2.0, 3.0]);
    let Some(FixupKind::Block { count, child: sinks }) = at(flocks::at::SINKS) else {
        panic!("no sinks")
    };
    assert_eq!((*count, sinks.bytes.len()), (1, flocks::SINK));
    assert_eq!([f32_at(&sinks.bytes, 0), f32_at(&sinks.bytes, 8), f32_at(&sinks.bytes, 0xc)], [4.0, 6.0, 7.0]);
    // The second flock's volume index names no volume: none is written, named.
    let g = &e.bytes[flocks::FLOCK..];
    assert_eq!(u16_at(g, flocks::at::VOLUME), 0xffff);
    let lines = c.report.lines().join("\n");
    assert!(lines.contains("bounding_trigger_volume_index 7: names no trigger volume"), "{lines}");
    assert!(lines.contains("bsp_index 1: names no structure bsp of the converted level, 0 is written"), "{lines}");
    assert!(lines.contains("production_frequency_bounds 1..3: Halo 2 has one rate, the mean is written"), "{lines}");
    // The volume: the stored frame in world space, named by its string ID.
    let (n, v) = child(&c.root, flocks::TRIGGER_VOLUMES);
    assert_eq!((n, v.bytes.len()), (1, flocks::TRIGGER_VOLUME));
    assert_eq!([f32_at(&v.bytes, 0x24), f32_at(&v.bytes, 0x28), f32_at(&v.bytes, 0x2c)], [1.0, 2.0, 3.0]);
    assert_eq!([f32_at(&v.bytes, 0x30), f32_at(&v.bytes, 0x34), f32_at(&v.bytes, 0x38)], [4.0, 5.0, 6.0]);
    assert!(
        matches!(v.fixups.iter().find(|x| x.offset == 0).map(|x| &x.kind), Some(FixupKind::StringId(n)) if n == "bird_box")
    );
    assert_eq!((u16_at(&v.bytes, 4), u16_at(&v.bytes, 0x40)), (0xffff, 0xffff), "world space, no kill volume");
}

#[test]
fn a_flock_whose_creature_or_flck_does_not_convert_is_named_and_left_out() {
    let c = convert_bsp(&flock_source());
    let lines = c.report.lines().join("\n");
    assert!(
        lines.contains(
            "sentinel.crea: not placed: a creature (a `crea`): sentinel: not converted in this test; its 1 flock(s) are not placed"
        ),
        "{lines}"
    );
    assert!(lines.contains("flock 2: its creature did not convert (named on the creature)"), "{lines}");
    // The sentinel creature and its one flock; nothing else is dropped.
    assert_eq!(c.report.dropped(), 2, "{lines}");
    // A flock whose flck did not read is left out too, with the reason.
    let mut src = flock_source();
    src.flock_tags[0].params = Some(Err("not in the map".into()));
    let c = convert_bsp(&src);
    let lines = c.report.lines().join("\n");
    assert_eq!(c.report.flocks, 0);
    assert!(lines.contains("flock 0 (gulls): its flck did not read: not in the map"), "{lines}");
    // A placement count is named when there is one.
    assert!(!lines.contains("creature placement"), "{lines}");
    let c = convert_bsp(&Source { creature_placements: 4, ..flock_source() });
    assert!(c.report.lines().join("\n").contains("4 creature placement(s) in the scenario's `creatures` block"));
}

#[test]
fn a_flcks_target_numbers_are_a_named_loss() {
    assert!(params().losses().is_empty());
    let p = Params { target_scale: 2.0, target_kill_chance: 0.5, ..params() };
    let lost = p.losses();
    assert_eq!(lost.len(), 2, "{lost:?}");
    assert!(lost[0].starts_with("target_scale 2:"), "{lost:?}");
    let mut src = flock_source();
    src.flock_tags[0].params = Some(Ok(p));
    let lines = convert_bsp(&src).report.lines().join("\n");
    assert!(lines.contains("sentinel.flck (x2): placed without: target_scale 2:"), "{lines}");
}

#[test]
fn a_flcks_numbers_and_a_creatures_are_read_from_their_decoded_tags() {
    // A `flck` of 22 numbers, each its own value.
    let flck = h3_map::def::group(h3_map::FourCc::new("flck").unwrap()).unwrap();
    let mut mem = Mem::default();
    let mut r = vec![0u8; flck.root.size as usize];
    let names = [
        "forward_scale",
        "leveling_force_scale",
        "sink_scale",
        "average_throttle",
        "maximum_throttle",
        "movement_weight_threshold",
        "danger_radius",
        "danger_scale",
        "target_scale",
        "target_distance",
        "target_delay_time",
        "target_kill_chance",
        "random_offset_scale",
        "neighborhood_radius",
        "perception_angle",
        "avoidance_scale",
        "avoidance_radius",
        "alignment_scale",
        "position_scale",
        "position_minimum_radius",
        "position_maximum_radius",
    ];
    for (k, n) in names.iter().enumerate() {
        set(&mut r, &flck.root, n, &(k as f32 + 1.0).to_be_bytes());
    }
    let mut period = 0.5f32.to_be_bytes().to_vec();
    period.extend(2.5f32.to_be_bytes());
    set(&mut r, &flck.root, "random_offset_period", &period);
    mem.0.insert(0x4000_0000, r);
    let tag = h3_map::tag::read_root(&mut mem, h3_map::TagId::new(0, 0), 0x4000_0000, flck).unwrap();
    let p = Params::read(&tag.root).unwrap();
    assert_eq!((p.forward_scale, p.danger_scale, p.target_kill_chance, p.position_maximum_radius), (1.0, 8.0, 12.0, 21.0));
    assert_eq!(p.random_offset_period, [0.5, 2.5]);
    assert_eq!(p.neighborhood_radius, 14.0);
    // Halo 2's order puts the neighbourhood radius first and the period last.
    let h = p.halo2();
    assert_eq!((h[0], h[1], h[2], h[7], h[17], h[18]), (14.0, 17.0, 1.0, 15.0, 0.5, 2.5));

    // A `crea`: the numbers Halo 2's keeps, and what it has no place for.
    let crea = h3_map::def::group(h3_map::FourCc::new("crea").unwrap()).unwrap();
    let mut r = vec![0u8; crea.root.size as usize];
    for (n, v) in [("height_standing", 0.55f32), ("radius", 0.275), ("mass", 30.0), ("maximum_velocity", 6.0), ("bank_angle", 0.6)]
    {
        set(&mut r, &crea.root, n, &v.to_be_bytes());
    }
    set(&mut r, &crea.root, "creature_flags", &0x4cu32.to_be_bytes());
    set(&mut r, &crea.root, "physics_flags", &0xb3u32.to_be_bytes());
    set(&mut r, &crea.root, "default_team", &6u16.to_be_bytes());
    set(&mut r, &crea.root, "gravity_scale", &0.5f32.to_be_bytes());
    let mut mem = Mem::default();
    mem.0.insert(0x4000_0000, r);
    let tag = h3_map::tag::read_root(&mut mem, h3_map::TagId::new(0, 0), 0x4000_0000, crea).unwrap();
    let c = flocks::Creature::read(&tag.root, &|_, _| String::new()).unwrap();
    assert_eq!((c.flags, c.physics_flags, c.team), (0x4c, 0xb3, 6));
    assert_eq!((c.radius, c.mass, c.flying[4], c.flying[0]), (0.275, 30.0, 6.0, 0.6));
    let lost = c.lost.join("\n");
    assert!(lost.contains("default_team 6: Halo 2 has no such team"), "{lost}");
    assert!(lost.contains("suppress_ground_planes_on_bipeds"), "{lost}");
    assert!(lost.contains("gravity_scale 0.5"), "{lost}");
}

#[test]
fn a_creature_is_written_over_halo_2_s_crea_layout() {
    let c = flocks::Creature {
        flags: 0x4c,
        team: 1,
        blip: 1,
        turning_velocity: 12.5,
        turning_acceleration: 25.0,
        casual_turning: 0.5,
        autoaim_width: 0.03,
        physics_flags: 0x33,
        height_standing: 0.55,
        height_crouching: 0.55,
        radius: 0.275,
        mass: 30.0,
        living_material: "flesh".into(),
        dead_material: "unknown".into(),
        ground: [1.0; 12],
        flying: [2.0; 11],
        destroy_after_death: [3.0, 4.0],
        lost: Vec::new(),
    };
    let mut root = Block::zeroed(0x180);
    let lost = flocks::apply_creature(&mut root, &c, Some(("flesh", 67)), None);
    let b = &root.bytes;
    assert_eq!(u32_at(b, 0xbc), 0x4c);
    assert_eq!((u16_at(b, 0xc0), u16_at(b, 0xc2)), (1, 1));
    assert_eq!((f32_at(b, 0xc4), f32_at(b, 0xc8), f32_at(b, 0xcc), f32_at(b, 0xd0)), (12.5, 25.0, 0.5, 0.03));
    assert_eq!(u32_at(b, 0xd4), 0x33, "centred, spherical, flying, not physical");
    assert_eq!((f32_at(b, 0xd8), f32_at(b, 0xdc), f32_at(b, 0xe0), f32_at(b, 0xe4)), (0.55, 0.55, 0.275, 30.0));
    assert_eq!((u16_at(b, 0xf0), u16_at(b, 0xf2)), (67, 0xffff), "the dead material names no global material");
    assert_eq!((f32_at(b, 0x10c), f32_at(b, 0x138)), (1.0, 1.0), "the ground numbers, 12 of them");
    assert_eq!((f32_at(b, 0x13c), f32_at(b, 0x164)), (2.0, 2.0), "the flying numbers, 11 of them");
    assert_eq!((f32_at(b, 0x178), f32_at(b, 0x17c)), (3.0, 4.0));
    assert!(
        matches!(root.fixups.iter().find(|x| x.offset == 0xe8).map(|x| &x.kind), Some(FixupKind::StringId(n)) if n == "flesh")
    );
    // Two living spheres of the radius, three dead of 1, 1.35 and 1.7 times it.
    let (n, living) = child(&root, flocks::crea::SPHERES);
    assert_eq!((n, living.bytes.len()), (2, 2 * 0x80));
    assert_eq!(f32_at(&living.bytes, 0x2c), 0.275);
    let (n, dead) = child(&root, flocks::crea::DEAD_SPHERES);
    assert_eq!(n, 3);
    let r: Vec<f32> = (0..3).map(|k| f32_at(&dead.bytes, k * 0x80 + 0x2c) / 0.275).collect();
    assert!((r[1] - 1.35).abs() < 1e-5 && (r[2] - 1.7).abs() < 1e-5, "{r:?}");
    assert_eq!(f32_at(&dead.bytes, 0x40), 1.0, "the shape's identity basis");
    assert_eq!(u16_at(&dead.bytes, 4), 0xffff, "material -1");
    // The dead material was named and found nowhere: that is the loss.
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert!(lost[0].starts_with("dead_global_material_name \"unknown\""), "{lost:?}");
    // A creature that is not spherical keeps no shapes and says so.
    let mut root = Block::zeroed(0x180);
    let lost = flocks::apply_creature(&mut root, &flocks::Creature { physics_flags: 0xc, ..c }, None, None);
    assert!(root.fixups.iter().all(|x| x.offset != flocks::crea::SPHERES));
    assert!(lost.iter().any(|w| w.starts_with("physics shapes")), "{lost:?}");
    assert_eq!(u32_at(&root.bytes, 0xd4), 0xc);
}

/// The flocks and creature tags of the disc's maps that hold them, and that
/// no disc map has an element in the `creatures` block; every `crea` and
/// `flck` of them reads and writes back to its bytes, and the flocks
/// convert with their steering numbers in Halo 2's order.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_creatures_and_flocks_are_read_and_named() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    // (map, flocks, creature palette entries), counted from the scenarios.
    for (map, flock_count, creature_tags) in [
        ("construct", 8, 2),
        ("cyberdyne", 4, 5),
        ("deadlock", 1, 1),
        ("guardian", 6, 3),
        ("isolation", 5, 2),
        ("riverworld", 6, 4),
        ("salvation", 3, 1),
        ("zanzibar", 5, 1),
    ] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap();
        let id = set.main.singleton(h3_map::FourCc::new("scnr").unwrap()).unwrap();
        let name = set.main.tag_name(id).unwrap().to_owned();
        let scnr = set.main.read_typed(id).unwrap();
        let mut src = read(&set.main, &scnr.root, &name).unwrap();
        read_flock_params(&mut set.main, &mut src);
        eprintln!("{map}: creatures {:?}\n  flocks {:?}", src.creatures, src.flock_tags);
        assert_eq!(src.creatures.len(), creature_tags, "{map}: creature tags");
        assert_eq!(src.flock_tags.iter().map(|f| f.flocks).sum::<usize>(), flock_count, "{map}: flocks");
        assert_eq!(src.flocks.len(), flock_count, "{map}: the flocks block");
        assert!(src.creatures.iter().all(|c| c.object.as_ref().is_some_and(|o| o.group == "crea")), "{map}");
        assert!(src.flock_tags.iter().all(|f| f.object.as_ref().is_some_and(|o| o.group == "flck")), "{map}");
        assert_eq!(src.creature_placements, 0, "{map}: no disc map places a creature");
        // Every crea and flck of the palettes reads and writes back to its bytes.
        for (group, objects) in [
            ("crea", src.creatures.iter().filter_map(|c| c.object.clone()).collect::<Vec<_>>()),
            ("flck", src.flock_tags.iter().filter_map(|f| f.object.clone()).collect::<Vec<_>>()),
        ] {
            for o in objects {
                let id = set.main.find_tag(&o.path, h3_map::FourCc::new(group).unwrap()).unwrap();
                let tag = set.main.read_typed(id).unwrap();
                let at = format!("{map}: {group} {}", o.path);
                let len = tag.def.root.size as usize;
                assert_eq!(tag.root_bytes().unwrap(), set.main.read_tag_addr(tag.addr, len).unwrap(), "{at}: root");
                for seg in tag.segments().unwrap() {
                    let want = set.main.read_tag_addr(seg.addr, seg.bytes.len()).unwrap();
                    assert!(want == seg.bytes, "{at}: segment at {:#x}", seg.addr);
                }
                if group == "crea" {
                    let c = flocks::Creature::read(&tag.root, &|_, _| String::new()).unwrap();
                    eprintln!("  {at}: radius {} flags {:#x} physics {:#x} lost {:?}", c.radius, c.flags, c.physics_flags, c.lost);
                    assert!(c.radius > 0.0 && c.mass > 0.0, "{at}");
                }
            }
        }
        for t in &src.flock_tags {
            let p = t.params.as_ref().unwrap_or_else(|| panic!("{map}: flck not read")).as_ref().unwrap();
            assert!(p.maximum_throttle > 0.0 && p.perception_angle > 0.0, "{map}: {p:?}");
        }
        for f in &src.flocks {
            assert!(f.creature.is_some_and(|i| i < src.creatures.len()) && f.palette.is_some_and(|i| i < src.flock_tags.len()));
            assert!(f.volume < 0 || (f.volume as usize) < src.volumes.len(), "{map}: a flock's volume exists");
            assert!(f.boids[1] > 0 && !f.sources.is_empty(), "{map}: a flock has boids and sources: {f:?}");
        }
        // The flocks convert, every creature standing in as converted.
        let bsps = [bsp()];
        let all = |o: &Object| -> std::result::Result<TagKey, String> { Ok(o.key("halo3\\")) };
        let level = Level {
            key: TagKey::new(FourCC(*b"scnr"), "halo3\\levels\\multi\\test\\test"),
            bsps: &bsps,
            fog: Some(fog()),
            items: &items,
            objects: &all,
            skies: &skies,
            sound_scenery: &sound_scenery,
        };
        let c = convert(&src, &level).unwrap();
        assert_eq!(c.report.flocks, flock_count, "{map}: every flock is written");
        let lines = c.report.lines().join("\n");
        assert!(!lines.lines().any(|l| l.contains(".crea") && l.contains(": not placed:")), "{map}: {lines}");
        let (n, e) = child(&c.root, flocks::FLOCKS);
        assert_eq!((n as usize, e.bytes.len()), (flock_count, flock_count * flocks::FLOCK), "{map}");
        if map == "construct" {
            // Read off the scenario's blocks: eight flocks of `fly_to_sink`,
            // 14 sources, 8 sinks, boid counts 3+3+4+4+3+3+1+2, six of the
            // constructor sentinel and two of the aggressor.
            let f = &src.flock_tags[0];
            assert_eq!((f.flocks, f.sources, f.sinks, f.boids), (8, 14, 8, 23));
            assert!(f.object.as_ref().unwrap().path.ends_with("fly_to_sink"));
            assert_eq!((src.creatures[0].flocks, src.creatures[1].flocks), (6, 2));
        }
    }
}

#[test]
fn a_flock_bsp_index_is_kept_in_range_and_zeroed_out_of_it() {
    let mut f = Flock::default();
    for (h3, bsps, want) in [(0, 1, 0), (1, 1, 0), (-1, 1, 0), (1, 2, 1), (2, 2, 0)] {
        f.bsp = h3;
        assert_eq!(flocks::bsp_index(&f, bsps), want, "bsp {h3} of {bsps}");
    }
}

#[test]
fn the_boundary_boxes_and_walls_are_named_area_markers_not_missing_flags() {
    let why = |name: &str| match becomes(&place("crates", obj("crate", &format!("objects\\multi\\{name}\\{name}")), [0.0; 3], Some(mp(8)))) {
        Becomes::Dropped(w) => w,
        other => panic!("{name}: {other:?}"),
    };
    for name in ["box_m", "box_l", "box_xl", "box_xxl", "box_xxxl", "wall_m", "wall_l", "wall_xl", "wall_xxl", "wall_xxxl"] {
        let w = why(name);
        assert!(w.starts_with("an invisible multiplayer area marker ("), "{name}: {w}");
        assert!(w.contains(name), "{name}: {w}");
    }
    assert!(why("wall_l").contains("flat box"));
    // Anything else under objects\multi\ with no flag keeps the plain reason.
    assert_eq!(why("box_huge"), "a multiplayer object with no Halo 2 netgame flag");
    assert_eq!(why("mystery"), "a multiplayer object with no Halo 2 netgame flag");
}

#[test]
fn a_campaign_level_s_unseen_walls_are_told_from_the_markers_beside_them() {
    let at = |block: &'static str, name: &str| place(block, obj("crate", &format!("objects\\multi\\{name}\\{name}")), [0.0; 3], None);
    assert!(is_unseen_wall(&at("crates", "wall_l")) && is_unseen_wall(&at("crates", "box_xxxl")));
    assert!(!is_unseen_wall(&at("crates", "territory_static")) && !is_unseen_wall(&at("scenery", "wall_l")));
}

#[test]
fn flock_flags_map_to_halo_2_s_two_and_name_the_rest() {
    let mut src = flock_source();
    // hard boundaries (bit 1), initially stopped (bit 2), perched (bit 3), scared by AI (bit 5).
    src.flocks[0].flags = 0x2 | 0x4 | 0x8 | 0x20;
    let c = convert_bsp(&src);
    let (_, e) = child(&c.root, flocks::FLOCKS);
    assert_eq!(u16_at(&e.bytes, flocks::at::FLAGS), 0x3, "Halo 2's bit 0 (hard boundaries) and bit 1 (initially stopped)");
    let lines = c.report.lines().join("\n");
    assert!(lines.contains("flags flock_initially_perched, scared_by_ai: Halo 2's flock has no such flag"), "{lines}");
    assert!(!lines.contains("hard_boundaries"), "{lines}");

    // Only the two Halo 2 has: nothing is lost.
    let mut src = flock_source();
    src.flocks[0].flags = 0x2;
    let c = convert_bsp(&src);
    let (_, e) = child(&c.root, flocks::FLOCKS);
    assert_eq!(u16_at(&e.bytes, flocks::at::FLAGS), 0x1);
    assert!(!c.report.lines().join("\n").contains("Halo 2's flock has no such flag"), "no flock flag is named");
}

fn attached(object: i16, node: i16) -> flocks::Volume {
    flocks::Volume {
        name: "ring".into(),
        object_name: object,
        node,
        node_name: if node >= 0 { "hinge".into() } else { String::new() },
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        position: [1.0, 0.0, 0.5],
        extents: [2.0, 3.0, 4.0],
    }
}

#[test]
fn a_volume_attached_to_an_object_is_written_in_the_world_at_the_objects_placement() {
    let flock = flocks::Flock { volume: 0, ..Default::default() };
    // A scenery at (10, 20, 1) turned a quarter turn left: its forward is the world's +y.
    let frame = |n: i16| {
        (n == 0).then_some(flocks::ObjectFrame {
            position: [10.0, 20.0, 1.0],
            rotation: [std::f32::consts::FRAC_PI_2, 0.0, 0.0],
            moves: false,
        })
    };
    let (out, map, lost) = flocks::volume_elements(std::slice::from_ref(&flock), &[attached(0, -1)], &frame);
    assert_eq!(map, vec![(0, 0)]);
    assert!(lost.is_empty(), "{lost:?}");
    let v = &out[0].bytes;
    let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
    assert!(near(f32_at(v, 0xc), 0.0) && near(f32_at(v, 0x10), 1.0) && near(f32_at(v, 0x14), 0.0), "forward is +y");
    assert!(near(f32_at(v, 0x18), 0.0) && near(f32_at(v, 0x1c), 0.0) && near(f32_at(v, 0x20), 1.0), "up is up");
    assert!(
        near(f32_at(v, 0x24), 10.0) && near(f32_at(v, 0x28), 21.0) && near(f32_at(v, 0x2c), 1.5),
        "(1, 0, 0.5) in the object's frame is (10, 21, 1.5)"
    );
    assert_eq!([f32_at(v, 0x30), f32_at(v, 0x34), f32_at(v, 0x38)], [2.0, 3.0, 4.0], "extents stay");
    assert_eq!((u16_at(v, 4), u16_at(v, 6)), (0xffff, 0xffff), "world space");

    // On a node of a machine, and a name no placement stands for: both named.
    let moving = |_: i16| Some(flocks::ObjectFrame { moves: true, ..Default::default() });
    let (_, _, lost) = flocks::volume_elements(std::slice::from_ref(&flock), &[attached(0, 2)], &moving);
    let lost = lost.join("\n");
    assert!(lost.contains("object that can move"), "{lost}");
    assert!(lost.contains("node \"hinge\" of its object"), "{lost}");
    let (out, _, lost) = flocks::volume_elements(&[flock], &[attached(5, -1)], &frame);
    assert!(lost.join("\n").contains("object name (5) that names no placed object"), "{lost:?}");
    assert_eq!(f32_at(&out[0].bytes, 0x24), 1.0, "the stored frame");
}

#[test]
fn a_volume_with_no_object_name_is_not_attached_and_loses_nothing() {
    let flock = flocks::Flock { volume: 0, ..Default::default() };
    let none = |_: i16| None;
    for node in [-1, 3] {
        let (out, _, lost) = flocks::volume_elements(std::slice::from_ref(&flock), &[attached(-1, node)], &none);
        assert!(lost.is_empty(), "{lost:?}");
        assert_eq!(f32_at(&out[0].bytes, 0x24), 1.0, "the stored frame");
    }
}

#[test]
fn an_object_name_finds_its_placement() {
    let mut src = Source::default();
    src.placements = vec![
        Placement { block: "scenery", index: 0, position: [1.0, 2.0, 3.0], ..Default::default() },
        Placement { block: "machines", index: 0, position: [4.0, 5.0, 6.0], rotation: [0.5, 0.1, 0.0], ..Default::default() },
    ];
    src.object_names = vec![
        ObjectName { kind: 7, placement: 0 },
        ObjectName { kind: 6, placement: 0 },
        ObjectName { kind: 11, placement: 0 },
        ObjectName { kind: 6, placement: 9 },
    ];
    let m = src.object_frame(0).unwrap();
    assert_eq!((m.position, m.moves, m.tilted()), ([4.0, 5.0, 6.0], true, true), "a machine moves");
    let s = src.object_frame(1).unwrap();
    assert_eq!((s.position, s.moves), ([1.0, 2.0, 3.0], false));
    assert!(src.object_frame(2).is_none(), "a creature has no placement block");
    assert!(src.object_frame(3).is_none(), "no such placement");
    assert!(src.object_frame(-1).is_none() && src.object_frame(9).is_none());
}

/// A start on a machine stands where the machine is placed, turned with it.
/// One on a giant stands nowhere, and an empty vehicle is one to place.
#[test]
fn a_squad_stands_on_what_it_is_placed_on() {
    use crate::scenario::squad_starts::{rides, stands};
    let scnr = h3_map::def::group(h3_map::FourCc::new("scnr").unwrap()).unwrap();
    let floats = |v: &[f32]| v.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>();
    let mut mem = Mem::default();
    let mut root = vec![0u8; scnr.root.size as usize];
    let turn = std::f32::consts::FRAC_PI_2;
    for (block, id, at) in [("machines", 7u32, 0x4100_0000u32), ("giants", 8, 0x4200_0000)] {
        let def = child_def(&scnr.root, block);
        block_header(&mut root, &scnr.root, block, 1, at);
        let mut e = vec![0u8; def.size as usize];
        set(&mut e, def, "unique_id", &id.to_be_bytes());
        set(&mut e, def, "position", &floats(&[10.0, 0.0, 5.0]));
        set(&mut e, def, "rotation", &floats(&[turn, 0.0, 0.0]));
        mem.0.insert(at, e);
    }
    let frames = child_def(&scnr.root, "reference_frames");
    block_header(&mut root, &scnr.root, "reference_frames", 2, 0x4300_0000);
    for (i, id) in [7u32, 8].into_iter().enumerate() {
        let mut e = vec![0u8; frames.size as usize];
        set(&mut e, frames, "unique_id", &id.to_be_bytes());
        mem.0.insert(0x4300_0000 + i as u32 * frames.size, e);
    }
    let squads = child_def(&scnr.root, "squads");
    let teams = child_def(squads, "fire_teams");
    let starts = child_def(teams, "starting_locations");
    block_header(&mut root, &scnr.root, "squads", 1, 0x4400_0000);
    let mut squad = vec![0u8; squads.size as usize];
    block_header(&mut squad, squads, "fire_teams", 1, 0x4500_0000);
    let mut team = vec![0u8; teams.size as usize];
    block_header(&mut team, teams, "starting_locations", 3, 0x4600_0000);
    set(&mut team, teams, "character_type_index", &(-1i16).to_be_bytes());
    set(&mut team, teams, "vehicle_type_index", &(-1i16).to_be_bytes());
    // Who, in what, and on what: a body on the machine, one on the giant,
    // and nobody in a vehicle on the ground.
    for (i, (who, what, on)) in [(0i16, -1i16, 0i16), (0, -1, 1), (-1, 2, -1)].into_iter().enumerate() {
        let mut e = vec![0u8; starts.size as usize];
        set(&mut e, starts, "position", &floats(&[1.0, 0.0, 2.0]));
        for (field, v) in [("character_type_index", who), ("vehicle_type_index", what), ("reference_frame_index", on)] {
            set(&mut e, starts, field, &v.to_be_bytes());
        }
        mem.0.insert(0x4600_0000 + i as u32 * starts.size, e);
    }
    mem.0.extend([(0x4000_0000, root), (0x4400_0000, squad), (0x4500_0000, team)]);
    let scenario = h3_map::tag::read_root(&mut mem, h3_map::TagId::new(0, 0), 0x4000_0000, scnr).unwrap().root;
    let placed = &scenario.block("squads").unwrap()[0].block("fire_teams").unwrap()[0];
    let placed = placed.block("starting_locations").unwrap();

    let (at, [yaw, _]) = stands(&scenario, &placed[0]).unwrap();
    assert!(at.iter().zip([10.0, 1.0, 7.0]).all(|(a, b)| (a - b).abs() < 1e-5), "{at:?}");
    assert!((yaw - turn).abs() < 1e-5);
    assert_eq!(stands(&scenario, &placed[1]), None, "a giant walks");
    let rides = rides(&scenario);
    assert_eq!(rides.iter().map(|r| (r.at, r.vehicle, r.position)).collect::<Vec<_>>(), [([0, 0, 2], 2, [1.0, 0.0, 2.0])]);
}
