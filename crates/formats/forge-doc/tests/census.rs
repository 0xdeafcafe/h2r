//! The start gate's census: one fixture map, built from its file and from
//! the rows a game would read, gives one census
//! (docs/formats/rules/rules-start-gate.md, "The check").
use std::collections::BTreeMap;
use std::io::Cursor;

use forge_doc::{
    BlockKind, BuilderVersions, CensusOf, Edit, Endpoint, FieldWrite, FlagRow, Forge, ForgeDoc,
    Label, MapRef, MapRows, NameRow, Op, OpId, Placement, Sha256, Value, VolumeFault, VolumeRow,
};
use rules::labels::{Census, Class, Member, ObjectType};
use scenario_edit::fixture::{FLAGS_AT, fixture, sfile};

fn doc(ops: Vec<Edit>) -> ForgeDoc {
    let mut doc = ForgeDoc {
        format: forge_doc::FORMAT,
        builder: BuilderVersions {
            forge_build: 1,
            pathfind: 1,
            bots: 1,
        },
        base: MapRef {
            map: "fixture".into(),
            sha256: Sha256([0x11; 32]),
        },
        sources: vec![],
        title: "Census".into(),
        author: "Editor".into(),
        description: String::new(),
        recipes: vec![],
        imports: vec![],
        ops: ops
            .into_iter()
            .enumerate()
            .map(|(i, edit)| Op {
                id: OpId(i as u32 + 1),
                edit,
            })
            .collect(),
        expect: None,
        waves: None,
    };
    doc.format = doc.required_format();
    doc
}

fn label(target: Endpoint, text: &str, number: Option<i32>) -> Edit {
    Edit::Forge(Forge::Label {
        target,
        label: Some(Label::new(text, number).unwrap()),
    })
}

fn base(block: BlockKind, index: u32) -> Endpoint {
    Endpoint::base(block, index)
}

/// The fixture's document: the first starting location is `"attack"` 0,
/// the second weapon `"core"`, a flag added like the map's one with team 0
/// is `"goal"`, and the second starting location is removed.
fn fixture_doc() -> ForgeDoc {
    doc(vec![
        label(base(BlockKind::StartingLocations, 0), "attack", Some(0)),
        label(base(BlockKind::Weapons, 1), "core", None),
        Edit::Placement(Placement::Add {
            block: BlockKind::NetgameFlags,
            like: Some(0),
            fields: vec![FieldWrite {
                field: "team".into(),
                value: Value::Int(0),
            }],
        }),
        label(Endpoint::Added(OpId(3)), "goal", None),
        Edit::Placement(Placement::Remove {
            block: BlockKind::StartingLocations,
            index: 1,
        }),
    ])
}

fn file_census(doc: Option<&ForgeDoc>) -> Census {
    let mut map = map::Map::from_reader(Cursor::new(fixture())).unwrap();
    Census::of_file(&mut map, doc).unwrap()
}

#[test]
fn a_map_file_and_the_game_rows_of_it_give_one_census() {
    let doc = fixture_doc();
    let from_file = file_census(Some(&doc));
    // The rows a game reads of the fixture's scenario, by hand: one flag
    // (type 2, the bomb spawn, team 1), two starting locations of team 1,
    // and the counts of every block. The game has no tag paths.
    let mut map = map::Map::from_reader(Cursor::new(fixture())).unwrap();
    let counts = forge_doc::rows_of_file(&mut map).unwrap().counts;
    assert_eq!(counts[&BlockKind::Weapons], 2);
    assert_eq!(counts[&BlockKind::StartingLocations], 2);
    assert_eq!(counts[&BlockKind::NetgameFlags], 1);
    let rows = MapRows {
        counts,
        flags: vec![FlagRow { kind: 2, team: 1, identifier: 0 }],
        starts: vec![1, 1],
        // The fixture's object names: weapon 1, scenery 0 and weapon 0.
        names: [(BlockKind::Weapons, 1), (BlockKind::Scenery, 0), (BlockKind::Weapons, 0)]
            .map(|(block, index)| NameRow { text: "nm".into(), block, index })
            .to_vec(),
        volumes: Vec::new(),
        tags: BTreeMap::from([("objects/test/blaster".to_string(), ObjectType::Weapon)]),
        sounds: None,
    };
    let from_game = Census::of_game(&rows, Some(&doc)).unwrap();
    // The file names its sounds (none here); the game has no tag paths.
    assert_eq!(from_file.sounds, Some(Default::default()));
    assert_eq!(from_game.sounds, None);
    assert_eq!(Census { sounds: None, ..from_file }, from_game);
    let member = |class, number, team| Member { class, number, team };
    assert_eq!(
        from_game.labels,
        BTreeMap::from([
            (
                "assault_bomb_spawn".to_string(),
                vec![member(Class::Flag, None, Some(1))]
            ),
            (
                "attack".to_string(),
                vec![member(Class::Spawn, Some(0), Some(1))]
            ),
            ("core".to_string(), vec![member(Class::Object, None, None)]),
            ("goal".to_string(), vec![member(Class::Flag, None, Some(0))]),
            // The weapon labelled "core" is not found by its name as well.
            ("nm".to_string(), vec![member(Class::Object, None, None); 2]),
        ])
    );
}

/// The bytes of a trigger volume: no object, its box two units a side.
fn volume() -> Vec<u8> {
    let mut e = vec![0u8; map::scenario_layout::cluster_switch::SIZE];
    e[4..6].copy_from_slice(&(-1i16).to_le_bytes());
    for (at, v) in [(0xc, 1.0f32), (0x20, 1.0), (0x30, 2.0), (0x34, 2.0), (0x38, 2.0)] {
        e[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    e
}

#[test]
fn a_maps_named_trigger_volume_is_an_area_a_script_finds() {
    let bytes = scenario_edit::fixture::fixture_with_named_volumes();
    let mut map = map::Map::from_reader(Cursor::new(bytes)).unwrap();
    let rows = forge_doc::rows_of_file(&mut map).unwrap();
    // The other volume has no name.
    assert_eq!(rows.volumes, [VolumeRow { text: "yard".into(), index: 0 }]);
    let census = Census::of_file(&mut map, None).unwrap();
    assert_eq!(census.labels["yard"], [Member { class: Class::Volume, number: None, team: None }]);
}

#[test]
fn a_thing_keeps_its_name_from_a_volume_of_the_same_one() {
    let rows = MapRows {
        flags: vec![FlagRow { kind: 0, team: 1, identifier: 0 }],
        volumes: vec![
            VolumeRow { text: "ctf_flag_spawn".into(), index: 0 },
            VolumeRow { text: "yard".into(), index: 1 },
            VolumeRow { text: "yard".into(), index: 2 },
        ],
        ..MapRows::default()
    };
    let census = Census::of_game(&rows, None).unwrap();
    let classes = |label: &str| census.labels[label].iter().map(|m| m.class).collect::<Vec<_>>();
    assert_eq!(classes("ctf_flag_spawn"), [Class::Flag]);
    assert_eq!(classes("yard"), [Class::Volume, Class::Volume]);
}

#[test]
fn a_volume_a_script_cannot_find_says_why() {
    let row = |entry: &[u8], name| VolumeRow::of_entry(entry, name, 3);
    assert_eq!(row(&volume(), Some("Main_Yard")), Ok(VolumeRow { text: "main_yard".into(), index: 3 }));
    assert_eq!(row(&volume(), None), Err(VolumeFault::NoName));
    assert_eq!(row(&volume(), Some("")), Err(VolumeFault::NoName));
    assert_eq!(row(&volume(), Some("main yard")), Err(VolumeFault::Spelling));
    let with = |at: usize, bytes: &[u8]| {
        let mut e = volume();
        e[at..at + bytes.len()].copy_from_slice(bytes);
        row(&e, Some("yard")).unwrap_err()
    };
    assert_eq!(with(4, &2i16.to_le_bytes()), VolumeFault::Moves);
    assert_eq!(with(6, &0xc601u16.to_le_bytes()), VolumeFault::Switch);
    assert_eq!(with(0x34, &0f32.to_le_bytes()), VolumeFault::Size);
    assert_eq!(with(0x24, &f32::NAN.to_le_bytes()), VolumeFault::Size);
    assert_eq!(with(0xc, &0f32.to_le_bytes()), VolumeFault::Size, "it faces no way");
    assert_eq!(row(&volume()[..0x40], Some("yard")), Err(VolumeFault::Size));
}

#[test]
fn a_map_with_no_document_has_its_flags_labels_and_its_objects_names() {
    let census = file_census(None);
    assert_eq!(census.labels.len(), 2);
    assert_eq!(census.labels["nm"].len(), 3);
    assert_eq!(
        census.labels["assault_bomb_spawn"],
        [Member {
            class: Class::Flag,
            number: None,
            team: Some(1)
        }]
    );
    assert_eq!(census.tags["objects/test/blaster"], ObjectType::Weapon);
}

#[test]
fn a_flag_no_setting_uses_has_no_built_in_label_in_either_reader() {
    use map::scenario_layout::flag_rules;
    let mut bytes = fixture();
    let at = sfile(FLAGS_AT) + flag_rules::FLAGS as usize;
    bytes[at..at + 2].fill(0);
    let mut map = map::Map::from_reader(Cursor::new(bytes)).unwrap();
    let rows = forge_doc::rows_of_file(&mut map).unwrap();
    // It keeps its place, as the game's reader leaves it.
    assert_eq!(rows.flags, [FlagRow::of(2, 1, 0, 0)]);
    assert_eq!(rows.flags[0].kind, FlagRow::LEFT_OUT);
    // Only the objects' own names are left.
    let census = Census::of_file(&mut map, None).unwrap();
    assert_eq!(census.labels.keys().collect::<Vec<_>>(), ["nm"]);
    // Its own label still names it.
    let doc = doc(vec![label(base(BlockKind::NetgameFlags, 0), "hill", Some(2))]);
    assert_eq!(Census::of_file(&mut map, Some(&doc)).unwrap().labels["hill"].len(), 1);
    // A type the game reads no flags of is never left out.
    assert_eq!(FlagRow::of(10, 0, 4, 0), FlagRow { kind: 10, team: 0, identifier: 4 });
}

#[test]
fn a_flags_own_label_replaces_its_built_in_one() {
    let doc = doc(vec![label(base(BlockKind::NetgameFlags, 0), "hill", Some(2))]);
    let census = file_census(Some(&doc));
    assert!(!census.labels.contains_key("assault_bomb_spawn"));
    assert_eq!(census.labels["hill"][0].number, Some(2));
}

#[test]
fn team_fields_outside_the_designators_are_no_team() {
    assert_eq!(forge_doc::designator(0), Some(0));
    assert_eq!(forge_doc::designator(7), Some(7));
    assert_eq!(forge_doc::designator(8), None);
    assert_eq!(forge_doc::designator(-1), None);
    assert_eq!(forge_doc::designator(0xffff), None);
}
