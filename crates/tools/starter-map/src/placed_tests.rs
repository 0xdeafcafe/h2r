//! Structures of a pack that is made up here, in invented maps. No disc.

use std::sync::Arc;

use building_kit::{Face, MaterialKind, Part};
use scenario_edit::fixture;
use structure_pack::along::TELEPORTER;
use structure_pack::pack::{Look, Row, Summary};
use structure_pack::{Collision, Kind, Recipe, Solid, State, Style, Volume};

use super::*;

/// What the spare tag of the invented map is called.
const KIT: &str = "objects\\test\\kit";

fn recipe(key: &str) -> Recipe {
    Recipe {
        key: key.into(),
        name: "Tower".into(),
        part_of: None,
        level: "invented".into(),
        bsp: 0,
        style: Style::Human,
        kind: Kind::Tower,
        state: State::Proposed,
        ground: 0.0,
        front: 0.0,
        keep_ground: false,
        placements: None,
        cut: vec![Volume::Rooms { rooms: vec![0] }],
        leave: Default::default(),
        tags: Vec::new(),
        capped: false,
        close: Vec::new(),
        note: String::new(),
    }
}

/// One upright wall two wide and three high, solid with nothing drawn a unit
/// before it.
fn tower(key: &str, things: Vec<Thing>) -> Packed {
    let corner = |y: f32, z: f32| building_kit::Corner {
        position: [0.0, y, z],
        normal: [1.0, 0.0, 0.0],
        uv: [y, z],
    };
    let [a, b, c, d] = [
        corner(0.0, 0.0),
        corner(2.0, 0.0),
        corner(2.0, 3.0),
        corner(0.0, 3.0),
    ];
    let face = |corners| Face {
        corners,
        material: 0,
        part: Part::Room(0),
    };
    Packed {
        summary: Summary {
            recipe: recipe(key),
            from: "Invented".into(),
            size: [0.0, 2.0, 3.0],
            triangles: 2,
            objects: 0,
            holes_closed: 0,
            holes_left: 0,
            joints: 0,
            rims: 0,
            solid_faces: 1,
            ladders: 0,
            open: 0.0,
            open_objects: 0,
            things: Vec::new(),
            parted: 0,
            missing: Vec::new(),
        },
        materials: vec![Look {
            shader: "shaders\\stone".into(),
            kind: MaterialKind::Built,
            picture: None,
            cut_out: true,
        }],
        faces: vec![face([a, b, c]), face([a, c, d])],
        openings: Vec::new(),
        collision: Collision {
            materials: vec!["shaders\\stone".into()],
            solids: vec![Solid {
                ring: vec![
                    [1.0, 0.0, 0.0],
                    [1.0, 2.0, 0.0],
                    [1.0, 2.0, 3.0],
                    [1.0, 0.0, 3.0],
                ],
                material: Some(0),
                flags: 0x02,
                placement: None,
            }],
        },
        things,
        rims: Vec::new(),
        joints: Vec::new(),
    }
}

fn thing(kind: ThingKind, index: u32, tag: &str, at: [f32; 3]) -> Thing {
    Thing {
        kind,
        index,
        tag: tag.into(),
        at,
        turn: [0.0; 3],
        scale: 1.0,
        fields: Vec::new(),
    }
}

fn end(index: u32, is: i64) -> Thing {
    Thing {
        fields: vec![
            (FLAG_TYPE.into(), Field::Whole(is)),
            (CHANNEL.into(), Field::Whole(3)),
        ],
        ..thing(ThingKind::Teleporter, index, "", [0.0, index as f32, 0.0])
    }
}

/// The pack's folder with `structures` in it, as the command writes it.
fn write_pack(data: &Path, structures: &[Packed]) {
    let dir = data.join(FOLDER);
    let rows: Vec<Row> = structures.iter().map(Packed::row).collect();
    let mut index = Index::default();
    index.renew(rows);
    std::fs::create_dir_all(dir.join("structures")).unwrap();
    std::fs::write(dir.join(INDEX), disc_mark::seal(&index.encode())).unwrap();
    for s in structures {
        let at = dir.join(file_of(&s.summary.recipe.key));
        std::fs::write(at, disc_mark::seal(&s.encode())).unwrap();
    }
}

fn open(bytes: Vec<u8>) -> Session {
    let source = scenario_edit::MapSource {
        path: "invented.map".into(),
        region: None,
        store: None,
        bytes: Some(Arc::from(bytes)),
        shared: None,
    };
    let mut s = Session::new();
    s.build_scenes = false;
    s.open_derived(source, "invented", None, "").unwrap();
    s
}

fn placed(at: [f32; 3], turn: f32) -> Placements {
    let mut out = Placements::default();
    out.add(&recipe("tower"), Stand { at, turn });
    out
}

#[test]
fn only_the_pack_that_cut_it_the_same_way_is_read() {
    let data = tempfile::tempdir().unwrap();
    let mut want = placed([0.0; 3], 0.0);
    let why = read_all(data.path(), &want).unwrap_err().to_string();
    assert!(why.contains("h2 structures pack"), "{why}");
    assert!(
        read_all(data.path(), &Placements::default())
            .unwrap()
            .is_empty()
    );

    write_pack(data.path(), &[tower("tower", Vec::new())]);
    want.recipes[0].name = "The watchtower".into();
    assert_eq!(
        read_all(data.path(), &want).unwrap(),
        [tower("tower", Vec::new())]
    );
    want.recipes[0].ground = 2.0;
    let why = read_all(data.path(), &want).unwrap_err().to_string();
    assert!(why.contains("cut another way"), "{why}");
    want.recipes[0].key = "bridge".into();
    want.placed[0].key = "bridge".into();
    assert!(
        read_all(data.path(), &want)
            .unwrap_err()
            .to_string()
            .contains("no structure bridge")
    );
}

#[test]
fn a_building_is_read_from_the_players_own_folder_and_needs_no_pack() {
    let data = tempfile::tempdir().unwrap();
    let building = structure_pack::placed::Building {
        key: "temple-1".into(),
        name: "Temple".into(),
        file: "temple.building.yaml".into(),
    };
    let stand = Stand {
        at: [0.0; 3],
        turn: 0.0,
    };
    let mut want = Placements::default();
    want.add_building(&building, stand, None).unwrap();
    let why = read_all(data.path(), &want).unwrap_err().to_string();
    assert!(why.contains("open temple.building.yaml"), "{why}");
    let made = tower("temple-1", Vec::new());
    keep_building(data.path(), &made).unwrap();
    assert!(has_building(data.path(), "temple-1"));
    assert_eq!(
        read_all(data.path(), &want).unwrap(),
        std::slice::from_ref(&made)
    );
    // One an older build kept is made again, not drawn without its holes.
    let file = data.path().join(BUILDINGS).join(file_of("temple-1"));
    let mut old = made.encode();
    old[4] = 1;
    std::fs::write(&file, disc_mark::seal(&old)).unwrap();
    assert!(!has_building(data.path(), "temple-1"));
    let why = read_all(data.path(), &want).unwrap_err().to_string();
    assert!(why.contains("open temple.building.yaml"), "{why}");
    assert!(why.contains("an older build"), "{why}");
    keep_building(data.path(), &made).unwrap();
    // The structures beside it still come from the pack.
    want.add(&recipe("tower"), stand);
    let why = read_all(data.path(), &want).unwrap_err().to_string();
    assert!(why.contains("h2 structures pack"), "{why}");
}

#[test]
fn a_pack_cut_before_says_it_is_old() {
    let data = tempfile::tempdir().unwrap();
    write_pack(data.path(), &[tower("tower", Vec::new())]);
    let mut index = Pack::open(data.path()).unwrap().index;
    index.format = 1;
    let list = data.path().join(FOLDER).join(INDEX);
    std::fs::write(&list, disc_mark::seal(&index.encode())).unwrap();
    let want = placed([0.0; 3], 0.0);
    let why = in_the_pack(data.path(), &want).unwrap_err().to_string();
    assert!(why.contains("an older build cut it"), "{why}");
    assert!(why.contains("h2 structures pack"), "{why}");
}

#[test]
fn a_structure_is_a_scene_where_it_stands_with_its_own_collision() {
    let stand = Stand {
        at: [10.0, 20.0, 1.0],
        turn: 90.0,
    };
    let scene = scene_of(&tower("tower", Vec::new()), &stand, &|_| None);
    assert_eq!(scene.check(), Ok(()));
    let names: Vec<&str> = scene.materials.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["shaders\\stone", "shaders\\stone@"]);
    let cut_out: Vec<bool> = scene.materials.iter().map(|m| m.cut_out).collect();
    assert_eq!(cut_out, [true, false], "what is drawn, not what is solid");
    let [drawn, solid] = scene.meshes.as_slice() else {
        panic!("{}", scene.meshes.len())
    };
    assert_eq!(
        (drawn.name.as_str(), solid.name.as_str()),
        ("structure tower", "collision")
    );
    // Four corners for two triangles, facing +y a quarter turn on.
    assert_eq!(
        drawn.positions,
        [
            [10.0, 20.0, 1.0],
            [8.0, 20.0, 1.0],
            [8.0, 20.0, 4.0],
            [10.0, 20.0, 4.0]
        ]
    );
    assert_eq!(drawn.normals[0], [0.0, 1.0, 0.0]);
    assert_eq!(solid.positions[0], [10.0, 21.0, 1.0]);
}

#[test]
fn a_map_with_a_structure_in_it_is_marked_and_still_reads() {
    let map = fixture::fixture_at_end();
    assert!(!disc_mark::holds(&map));
    let out = marked(&map).unwrap();
    assert!(disc_mark::holds(&out));
    let s = open(out);
    let rows = |s: &Session| s.scenario().unwrap().block(BlockKind::Weapons).len();
    assert_eq!(rows(&s), rows(&open(map)));

    // The package's first layer is the map as it is, so it has the mark.
    let maps = tempfile::tempdir().unwrap();
    let form = scenario_edit::PackageForm {
        name: "Invented".into(),
        dir: "invented".into(),
        ..Default::default()
    };
    let (source, scenario) = (s.source().unwrap(), s.scenario().unwrap());
    let saved = scenario_edit::package::save_package(
        maps.path(),
        "invented",
        source,
        scenario,
        &form,
        None,
        true,
    )
    .unwrap();
    assert!(disc_mark::holds(
        &std::fs::read(saved.dir.join("invented.map")).unwrap()
    ));

    // One with no room for it is not written without.
    let mut full = fixture::fixture_at_end();
    full.extend([0; 16]);
    assert!(marked(&full).is_err());
}

#[test]
fn things_come_move_and_go_with_their_structure() {
    let things = vec![
        thing(ThingKind::Scenery, 0, KIT, [1.0, 0.0, 0.0]),
        thing(ThingKind::Scenery, 1, KIT, [2.0, 0.0, 0.0]),
        thing(
            ThingKind::Scenery,
            2,
            "objects\\test\\none",
            [3.0, 0.0, 0.0],
        ),
    ];
    let structures = [tower("tower", things)];
    let mut s = open(fixture::fixture_with_spare(*b"scen"));
    let count = |s: &Session| s.scenario().unwrap().block(BlockKind::Scenery).len();
    let at = |s: &Session, i: usize| {
        let place = s
            .scenario()
            .unwrap()
            .get(BlockKind::Scenery, i, "position")
            .unwrap();
        place.as_vec3().unwrap()
    };
    let first = count(&s);

    let mut one = placed([10.0, 0.0, 0.0], 0.0);
    let mut report = Report::default();
    bring(
        &mut s,
        &Placements::default(),
        &mut one,
        &structures,
        &mut report,
    )
    .unwrap();
    assert_eq!((count(&s), report.things), (first + 2, 2));
    assert_eq!(
        report.left_out,
        ["Tower: the map does not have the scenery none"]
    );
    assert_eq!(
        (at(&s, first), at(&s, first + 1)),
        ([11.0, 0.0, 0.0], [12.0, 0.0, 0.0])
    );

    // The map maker moves the second: it is theirs from here on.
    let ops = vec![set(
        BlockKind::Scenery,
        first + 1,
        "position",
        Value::Vec3([50.0; 3]),
    )];
    apply(&mut s, "Move", ops).unwrap();
    let mut two = one.clone();
    two.get_mut(1).unwrap().turn = 90.0;
    bring(&mut s, &one, &mut two, &structures, &mut report).unwrap();
    assert_eq!((count(&s), two.placed[0].things.len()), (first + 2, 1));
    assert_eq!(
        (at(&s, first), at(&s, first + 1)),
        ([10.0, 1.0, 0.0], [50.0; 3])
    );

    bring(&mut s, &two, &mut Placements::default(), &[], &mut report).unwrap();
    assert_eq!(count(&s), first + 1);
    assert_eq!(at(&s, first), [50.0; 3]);
}

/// The places of a saved map's scenery, as the next build of the map reads
/// them. A list it could not take is refused, as that build refuses it.
fn scenery_read(bytes: &[u8]) -> Vec<[f32; 3]> {
    const SCENERY: u32 = 0x50;
    let map = Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let mut shared = tag_repo_build::SharedFiles::default();
    let mut src = crate::build::read_saved(map, &mut shared).unwrap();
    let id = src.map().scenario().unwrap().id;
    let tags::repo::Body::Tree(tree) = src.extract(id).unwrap().unwrap().body else {
        panic!("a tree");
    };
    let lost = |line: &String| content_kit::stage::map::lost_block(line).is_some();
    assert!(!tree.losses.iter().any(lost), "{:?}", tree.losses);
    let list = content_kit::stage::map::child(&tree, 0, SCENERY).unwrap();
    let node = &tree.nodes[list as usize];
    let rows = node.bytes.chunks(node.size as usize);
    let real = |row: &[u8], at: usize| f32::from_le_bytes(row[at..at + 4].try_into().unwrap());
    rows.map(|row| [8, 12, 16].map(|at| real(row, at))).collect()
}

#[test]
fn a_saved_map_is_read_again_after_each_change_of_its_structures() {
    let things = vec![
        thing(ThingKind::Scenery, 0, KIT, [1.0, 0.0, 0.0]),
        thing(ThingKind::Scenery, 1, KIT, [2.0, 0.0, 0.0]),
    ];
    let structures = [tower("tower", things)];
    // `had` stands in the map `bytes`; the map saved with `now` instead.
    let build = |bytes: Vec<u8>, had: &Placements, mut now: Placements| {
        let mut s = open(bytes);
        let standing = &structures[..now.placed.len()];
        bring(&mut s, had, &mut now, standing, &mut Report::default()).unwrap();
        let mut map = s.source().unwrap().open().unwrap();
        let mut out = std::io::Cursor::new(Vec::new());
        scenario_edit::save::write_patched(&mut map, s.scenario().unwrap(), &mut out).unwrap();
        (out.into_inner(), now)
    };
    let mut bytes = fixture::fixture_retail_with_spare(*b"scen");
    // The name of the fixture's own scenery is unknown bytes: here it has none.
    let in_file = fixture::RETAIL_INDEX_SIZE - (fixture::META_FILE - fixture::INDEX);
    let name = in_file + fixture::sfile(fixture::SCENERY_AT + 0x34);
    bytes[name..name + 4].fill(0);
    let own = [5.0f32; 3];
    assert_eq!(scenery_read(&bytes), [own]);

    let none = Placements::default();
    let (bytes, one) = build(bytes, &none, placed([10.0, 0.0, 0.0], 0.0));
    assert_eq!(scenery_read(&bytes), [own, [11.0, 0.0, 0.0], [12.0, 0.0, 0.0]]);

    let mut moved = one.clone();
    moved.get_mut(1).unwrap().at = [30.0, 0.0, 0.0];
    let (bytes, two) = build(bytes, &one, moved);
    assert_eq!(scenery_read(&bytes), [own, [31.0, 0.0, 0.0], [32.0, 0.0, 0.0]]);

    let (bytes, _) = build(bytes, &two, none.clone());
    assert_eq!(scenery_read(&bytes), [own]);

    let (bytes, _) = build(bytes, &none, placed([20.0, 0.0, 0.0], 0.0));
    assert_eq!(scenery_read(&bytes), [own, [21.0, 0.0, 0.0], [22.0, 0.0, 0.0]]);
}

#[test]
fn a_number_given_again_is_another_structure() {
    let scenery = |tag: &str| vec![thing(ThingKind::Scenery, 0, tag, [1.0, 0.0, 0.0])];
    let mut s = open(fixture::fixture_with_spare(*b"scen"));
    let first = s.scenario().unwrap().block(BlockKind::Scenery).len();
    let mut report = Report::default();
    let mut one = placed([10.0, 0.0, 0.0], 0.0);
    let tower_of = [tower("tower", scenery(KIT))];
    bring(
        &mut s,
        &Placements::default(),
        &mut one,
        &tower_of,
        &mut report,
    )
    .unwrap();

    let mut other = one.clone();
    other.remove(1).unwrap();
    let stand = Stand {
        at: [30.0, 0.0, 0.0],
        turn: 0.0,
    };
    assert_eq!(other.add(&recipe("bridge"), stand), 1);
    let bridge_of = [tower("bridge", scenery(KIT))];
    bring(&mut s, &one, &mut other, &bridge_of, &mut report).unwrap();
    let sc = s.scenario().unwrap();
    assert_eq!(sc.block(BlockKind::Scenery).len(), first + 1);
    let at = sc.get(BlockKind::Scenery, first, "position").unwrap();
    assert_eq!(at.as_vec3().unwrap(), [31.0, 0.0, 0.0]);
    assert_eq!(other.placed[0].things.len(), 1);
}

#[test]
fn a_teleporters_two_ends_get_a_channel_of_their_own() {
    let structures = [tower(
        "tower",
        vec![end(0, TELEPORTER[0]), end(1, TELEPORTER[1])],
    )];
    let mut s = open(fixture::fixture_at_end());
    let first = s.scenario().unwrap().block(BlockKind::NetgameFlags).len();
    let mut both = Placements::default();
    for x in [0.0, 20.0] {
        both.add(
            &recipe("tower"),
            Stand {
                at: [x, 5.0, 0.0],
                turn: 0.0,
            },
        );
    }
    let all = [structures[0].clone(), structures[0].clone()];
    let mut report = Report::default();
    bring(&mut s, &Placements::default(), &mut both, &all, &mut report).unwrap();
    assert_eq!(report.left_out, [""; 0]);
    let channel = |i: usize| {
        let sc = s.scenario().unwrap();
        sc.get(BlockKind::NetgameFlags, first + i, CHANNEL)
            .unwrap()
            .as_int()
            .unwrap()
    };
    assert_eq!([0, 1, 2, 3].map(channel), [0, 0, 1, 1]);
}

#[test]
fn a_door_is_in_a_powered_group_of_the_maps() {
    let door = Thing {
        fields: vec![
            (GROUPS[0].into(), Field::Whole(12)),
            (GROUPS[1].into(), Field::Whole(-1)),
        ],
        ..thing(ThingKind::Machine, 0, KIT, [0.0; 3])
    };
    let switch = Thing {
        index: 1,
        at: [1.0, 0.0, 0.0],
        ..door.clone()
    };
    let mut s = open(fixture::fixture_with_spare(*b"mach"));
    let mut one = placed([0.0; 3], 0.0);
    let mut report = Report::default();
    let structures = [tower("tower", vec![door, switch])];
    let (doors, groups) = {
        let sc = s.scenario().unwrap();
        (
            sc.block(BlockKind::Machines).len(),
            sc.block(BlockKind::DeviceGroups).len(),
        )
    };
    bring(
        &mut s,
        &Placements::default(),
        &mut one,
        &structures,
        &mut report,
    )
    .unwrap();
    assert_eq!((report.things, report.left_out.len()), (2, 0));
    let sc = s.scenario().unwrap();
    assert_eq!(sc.block(BlockKind::DeviceGroups).len(), groups + 1);
    let get = |i: usize, field: &str| {
        sc.get(BlockKind::Machines, doors + i, field)
            .unwrap()
            .as_int()
            .unwrap()
    };
    for i in 0..2 {
        assert_eq!((get(i, GROUPS[0]), get(i, GROUPS[1])), (groups as i64, -1));
    }
    let on = sc
        .get(BlockKind::DeviceGroups, groups, "initial value")
        .unwrap()
        .as_f32();
    assert_eq!(on, Some(1.0));
}

#[test]
fn what_is_not_built_yet_waits_beside_what_is() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load_waiting(dir.path(), "yard").unwrap(), None);
    let want = placed([1.0, 2.0, 3.0], 45.0);
    keep_waiting(dir.path(), "yard", Some(&want)).unwrap();
    assert_eq!(load_waiting(dir.path(), "yard").unwrap(), Some(want));
    assert_eq!(
        load_placed(dir.path(), "yard").unwrap(),
        Placements::default()
    );
    // All taken away is something to build too.
    let none = Placements::default();
    keep_waiting(dir.path(), "yard", Some(&none)).unwrap();
    assert_eq!(load_waiting(dir.path(), "yard").unwrap(), Some(none));
    keep_waiting(dir.path(), "yard", None).unwrap();
    keep_waiting(dir.path(), "yard", None).unwrap();
    assert_eq!(load_waiting(dir.path(), "yard").unwrap(), None);
}

#[test]
fn a_map_keeps_the_recipe_and_nothing_of_the_disc() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        load_placed(dir.path(), "yard").unwrap(),
        Placements::default()
    );
    let want = placed([1.0, 2.0, 3.0], 45.0);
    keep_placed(dir.path(), "yard", &want).unwrap();
    assert_eq!(load_placed(dir.path(), "yard").unwrap(), want);
    let file = std::fs::read(file_in(dir.path(), "yard")).unwrap();
    assert!(!disc_mark::holds(&file));
    keep_placed(dir.path(), "yard", &Placements::default()).unwrap();
    assert!(!file_in(dir.path(), "yard").exists());
}

#[test]
fn the_ground_meets_a_building_where_it_stands() {
    let ring: Vec<[f32; 3]> = vec![
        [-1.0, -1.0, 0.0],
        [1.0, -1.0, 0.0],
        [1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
    ];
    let aside = ring.iter().map(|[x, y, z]| [x + 10.0, *y, *z]).collect();
    let stand = Stand {
        at: [10.0, 4.0, 2.0],
        turn: 90.0,
    };
    let ops = meet(3, &stand, &[ring.clone()], &[aside]);
    let [
        GroundOp::Join(rim),
        GroundOp::Join(pad),
        GroundOp::Unjoin { id },
    ] = &ops[..]
    else {
        panic!("{ops:?}");
    };
    assert_eq!(rim.outline[0], [11.0, 3.0, 2.0]);
    assert!(rim.id.starts_with(&joins_of(3)) && rim.id != pad.id);
    assert_eq!(id, &pad.id);
    // A ground takes them, and has a hole for the rim alone.
    let mut ground = ground_edit::Ground::flat([-1, -1], [2, 2], 2.4).unwrap();
    for op in &ops {
        ground.apply(op).unwrap();
    }
    assert_eq!(ground.joins(), std::slice::from_ref(rim));
}

#[test]
fn what_a_game_is_played_with_comes_where_it_is_asked_for() {
    let mut s = open(fixture::fixture_at_end());
    let blocks = [
        (ThingKind::Start, BlockKind::StartingLocations),
        (ThingKind::Flag, BlockKind::NetgameFlags),
    ];
    let before = blocks.map(|(_, block)| s.scenario().unwrap().block(block).len());
    let things = blocks.iter().enumerate();
    let things = things.map(|(i, (kind, _))| thing(*kind, i as u32, "", [i as f32, 0.0, 0.0]));
    let mut things: Vec<Thing> = things.collect();
    // The map does not have it: it stays out and is said.
    things.push(thing(ThingKind::Pickup, 7, r"multiplayer\nowhere", [5.0; 3]));
    let whole = tower("tower", things);
    let mut without = placed([4.0, 0.0, 0.0], 0.0);
    let mut report = Report::default();
    let none = [without.placed[0].of(&whole)];
    assert!(none[0].things.is_empty());
    bring(&mut s, &Placements::default(), &mut without, &none, &mut report).unwrap();
    assert_eq!(report.things, 0);

    // It is asked for later, and then it is not wanted after all.
    let mut want = without.clone();
    want.get_mut(1).unwrap().played = true.into();
    let all = [want.placed[0].of(&whole)];
    bring(&mut s, &without, &mut want, &all, &mut report).unwrap();
    let after = blocks.map(|(_, block)| s.scenario().unwrap().block(block).len());
    assert_eq!(after, before.map(|n| n + 1));
    assert_eq!((report.things, report.left_out.len()), (2, 1));
    assert!(report.left_out[0].contains("pickup nowhere"), "{:?}", report.left_out);
    bring(&mut s, &want, &mut without, &none, &mut Report::default()).unwrap();
    let last = blocks.map(|(_, block)| s.scenario().unwrap().block(block).len());
    assert_eq!(last, before);
}

#[test]
fn a_slice_takes_nothing_from_the_map_and_puts_nothing_there_twice() {
    // One on each side of the middle of a wall that is two wide.
    let things = vec![
        thing(ThingKind::Scenery, 0, KIT, [1.0, 0.25, 0.0]),
        thing(ThingKind::Scenery, 1, KIT, [1.0, 1.75, 0.0]),
    ];
    let whole = tower("tower", things);
    let mut s = open(fixture::fixture_with_spare(*b"scen"));
    let first = s.scenario().unwrap().block(BlockKind::Scenery).len();
    let places = |s: &Session| {
        let scenario = s.scenario().unwrap();
        let count = scenario.block(BlockKind::Scenery).len();
        let at = |i| scenario.get(BlockKind::Scenery, i, "position").unwrap().as_vec3().unwrap();
        let mut out: Vec<[f32; 3]> = (first..count).map(at).collect();
        out.sort_by(|a, b| a[1].total_cmp(&b[1]));
        out
    };
    let cut = |p: &Placements| -> Vec<Packed> { p.placed.iter().map(|p| p.of(&whole)).collect() };

    let mut one = placed([10.0, 0.0, 0.0], 0.0);
    let all = cut(&one);
    bring(&mut s, &Placements::default(), &mut one, &all, &mut Report::default()).unwrap();
    let there = [[11.0, 0.25, 0.0], [11.0, 1.75, 0.0]];
    assert_eq!(places(&s), there);

    let plane = Plane { at: [0.0, 1.0, 0.0], normal: [0.0, 1.0, 0.0] };
    let faces = Sketch::of(&whole).faces;
    let mut two = one.clone();
    assert_eq!(two.slice(1, &plane, &faces), Ok(Some(2)));
    let parts = cut(&two);
    assert!(parts.iter().all(|p| p.things.len() == 1 && p.collision.solids.len() == 1));
    bring(&mut s, &one, &mut two, &parts, &mut Report::default()).unwrap();
    assert_eq!(places(&s), there);
    assert!(two.placed.iter().all(|p| p.things.len() == 1));

    // Undone, and built again.
    let mut back = one.clone();
    bring(&mut s, &two, &mut back, &all, &mut Report::default()).unwrap();
    assert_eq!(places(&s), there);
    assert_eq!(back.placed[0].things.len(), 2);

    // One part is deleted: what it brought goes with it.
    let mut left = two.clone();
    left.remove(1).unwrap();
    let halved = cut(&left);
    bring(&mut s, &back, &mut left, &halved, &mut Report::default()).unwrap();
    assert_eq!(places(&s), there[..1]);
}

#[test]
fn a_whole_level_that_is_not_cut_yet_is_no_reason_to_refuse_it() {
    let data = tempfile::tempdir().unwrap();
    let mut level = tower("whole-invented-0", Vec::new());
    level.summary.recipe.cut = vec![Volume::Whole { whole: true }];
    let recipe = level.summary.recipe.clone();
    let mut want = Placements::default();
    want.add(&recipe, Stand { at: [0.0; 3], turn: 0.0 });
    in_the_pack(data.path(), &want).unwrap();
    assert_eq!(uncut(data.path(), &want), std::slice::from_ref(&recipe));
    assert!(read_all(data.path(), &want).is_err());
    let known = BTreeMap::from([(recipe.key.clone(), Arc::new(level.clone()))]);
    assert_eq!(read_with(data.path(), &want, &known).unwrap(), std::slice::from_ref(&level));

    write_pack(data.path(), &[level]);
    assert!(uncut(data.path(), &want).is_empty());
    assert_eq!(read_all(data.path(), &want).unwrap().len(), 1);
    want.add(&super::tests::recipe("tower"), Stand { at: [0.0; 3], turn: 0.0 });
    assert!(in_the_pack(data.path(), &want).is_err());
}

/// A tower with `n` three-cornered solid steps in place of its wall, no two at one height.
fn stairs(key: &str, n: usize) -> Packed {
    let mut out = tower(key, Vec::new());
    let step = |i: usize| {
        let [x, y] = [i % 200, i / 200].map(|v| v as f32);
        let z = i as f32 * 0.01;
        Solid {
            ring: vec![[x, y, z], [x + 1.0, y, z], [x + 1.0, y + 1.0, z]],
            material: Some(0),
            flags: 0,
            placement: None,
        }
    };
    out.collision.solids = (0..n).map(step).collect();
    out
}

#[test]
fn two_parts_too_large_for_a_map_are_said_to_be_so_before_it_is_built() {
    let half = stairs("half", 20_000);
    let stand = |x: f32| Stand { at: [x, 0.0, 0.0], turn: 0.0 };
    let solid = |takes: &crate::takes::Takes| *takes.limits.iter().find(|l| l.key == "solid_faces").unwrap();

    let one = crate::takes::of(&[(stand(0.0), &half)]).unwrap();
    assert!(one.fits(), "{:?}", one.limits);
    assert_eq!(solid(&one).value, 20_000);
    let two = crate::takes::of(&[(stand(0.0), &half), (stand(500.0), &half)]).unwrap();
    let faces = solid(&two);
    assert!(faces.is_passed());
    assert_eq!((faces.value, faces.over()), (40_000, 40_000 - 32_767));
    assert!(faces.said().contains("7,233 more than the 32,767"), "{}", faces.said());

    // The build says so too, before the long part of it.
    let both = [(stand(0.0), &half), (stand(500.0), &half)];
    let scene = stand_bare(crate::takes::empty(), &Options::default(), &both);
    let why = crate::takes::refuse_too_much(&scene.unwrap(), &Options::default()).unwrap_err();
    assert!(why.to_string().contains("Solid faces: 40,000, 7,233 more"), "{why}");
}

#[test]
fn a_map_s_own_floor_is_counted_with_what_stands_in_it() {
    let data = tempfile::tempdir().unwrap();
    let dir = content::store::maps_dir(data.path()).join("invented");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("report.json"),
        r#"{"kind": "multiplayer", "template": "courtyard"}"#,
    )
    .unwrap();
    write_pack(data.path(), &[tower("tower", Vec::new())]);
    let solid = |placed: &Placements| {
        let takes = crate::takes::of_map(data.path(), "invented", placed, &BTreeMap::new()).unwrap();
        takes.limits.iter().find(|l| l.key == "solid_faces").unwrap().value
    };
    let bare = solid(&Placements::default());
    assert!(bare > 0);
    assert_eq!(solid(&placed([90.0, 0.0, 40.0], 45.0)), bare + 1);
}

/// [`stairs`] whose steps are, in turn, placed object 3's, no object's and
/// object 8's.
fn furnished(key: &str, n: usize) -> Packed {
    let mut out = stairs(key, n);
    for (solid, whose) in out.collision.solids.iter_mut().zip([Some(3), None, Some(8)].into_iter().cycle()) {
        solid.placement = whose;
    }
    out
}

#[test]
fn a_placed_object_s_solid_faces_are_a_mesh_of_their_own() {
    let stand = Stand { at: [0.0; 3], turn: 0.0 };
    let scene = scene_of(&furnished("level", 7), &stand, &|_| None);
    let solid: Vec<(Option<u32>, usize)> = scene.meshes[1..].iter().map(|m| (m.object, m.triangles.len())).collect();
    assert_eq!(solid, [(None, 2), (Some(3), 3), (Some(8), 2)]);
    assert!(scene.meshes[1..].iter().all(|m| m.name == "collision"));
    assert_eq!(scene.meshes[0].object, None);
    // With no placed object all of it is the one mesh, in the pack's order.
    let plain = scene_of(&stairs("level", 7), &stand, &|_| None);
    let [_, all] = plain.meshes.as_slice() else { panic!("{}", plain.meshes.len()) };
    assert_eq!((all.object, all.triangles.len()), (None, 7));
    assert_eq!(all.positions[0], [0.0; 3]);
    assert_eq!(plain.materials, scene.materials);
}

#[test]
fn two_copies_of_a_level_share_no_object_and_count_only_their_own_faces() {
    let level = furnished("level", 30_000);
    let stand = |x: f32| Stand { at: [x, 0.0, 0.0], turn: 0.0 };
    let both = [(stand(0.0), &level), (stand(500.0), &level)];
    let scene = stand_bare(crate::takes::empty(), &Options::default(), &both).unwrap();
    let mut objects: Vec<u32> = scene.meshes.iter().filter_map(|m| m.object).collect();
    objects.sort_unstable();
    objects.dedup();
    assert_eq!(objects.len(), 4);

    let takes = crate::takes::of(&both).unwrap();
    let value = |key: &str| takes.limits.iter().find(|l| l.key == key).unwrap().value;
    assert!(takes.fits(), "{:?}", takes.limits);
    // Ten thousand of no object in each; four objects of as many, in halves.
    assert_eq!((value("solid_faces"), value("object_faces"), value("objects")), (20_000, 5_000, 8));
}
