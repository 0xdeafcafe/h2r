//! The level document on the invented map: what was edited, saved and read
//! back over the map as shipped, is the same level.
use std::io::Cursor;

use content::level_doc::LevelDoc;
use map::{FourCC, Map};

use super::*;
use crate::edit::{Command, History, Op, SetField};
use crate::fixture::*;

const WEAPONS: BlockKind = BlockKind::Weapons;
const GROUPS: BlockKind = BlockKind::DeviceGroups;

fn read(bytes: &[u8]) -> Scenario {
    Scenario::read(&mut Map::from_reader(Cursor::new(bytes.to_vec())).unwrap()).unwrap()
}

fn run(h: &mut History, s: &mut Scenario, ops: Vec<Op>) {
    h.apply(
        s,
        Command {
            label: "level".into(),
            ops,
            merge: None,
        },
    )
    .unwrap();
}

fn position(index: usize, at: [f32; 3]) -> Op {
    Op::Set(SetField {
        block: WEAPONS,
        index,
        field: "position",
        value: Value::Vec3(at),
    })
}

/// `s` saved as text and opened over the map again.
fn reopened(bytes: &[u8], s: &mut Scenario) -> (LevelDoc, Scenario) {
    let text = s.level_doc("example").unwrap().unwrap().to_toml().unwrap();
    let doc = LevelDoc::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let mut back = read(bytes);
    back.load_level(&doc)
        .unwrap_or_else(|e| panic!("{e}\n{text}"));
    (doc, back)
}

/// Every row, name and palette entry is the same.
#[track_caller]
fn assert_same(a: &Scenario, b: &Scenario) {
    for (a, b) in a.blocks.iter().zip(&b.blocks) {
        assert_eq!(a.entries, b.entries, "{:?}", a.def.kind);
        assert_eq!(a.palette, b.palette, "{:?}", a.def.kind);
    }
    assert_eq!(a.names.entries, b.names.entries);
    for kind in VolumeKind::ALL {
        assert_eq!(
            a.volume_block(kind).entries(),
            b.volume_block(kind).entries()
        );
    }
    assert_eq!(a.volumes, b.volumes);
    assert_eq!(a.changes(), b.changes());
}

#[test]
fn a_map_nobody_edited_has_no_level() {
    let mut s = read(&fixture_with_volumes());
    assert_eq!(s.level_doc("example").unwrap(), None);
}

#[test]
fn a_level_opens_again_as_it_was_saved() {
    let bytes = fixture_with_spare_weapon();
    let mut s = read(&bytes);
    let mut h = History::default();
    // A weapon no palette listed, one like the first, the first one gone
    // and the second moved.
    let spare = s.palette_slot(id(3)).unwrap();
    assert_eq!(spare.add.unwrap().group, FourCC(*b"weap"));
    let mut new = s.new_entry(WEAPONS, None, Some([1.0, 2.0, 3.0])).unwrap();
    new[..2].copy_from_slice(&spare.index.to_le_bytes());
    run(
        &mut h,
        &mut s,
        vec![
            spare.op().unwrap(),
            Op::Add {
                block: WEAPONS,
                entry: new,
            },
        ],
    );
    let like = s
        .new_entry(WEAPONS, Some(0), Some([4.0, 5.0, 6.0]))
        .unwrap();
    run(
        &mut h,
        &mut s,
        vec![Op::Add {
            block: WEAPONS,
            entry: like,
        }],
    );
    s.remove(WEAPONS, 0).unwrap();
    run(&mut h, &mut s, vec![position(1, [7.0, 8.0, 9.5])]);
    run(
        &mut h,
        &mut s,
        vec![Op::ObjectName {
            block: WEAPONS,
            index: 1,
            name: Some("gun".into()),
        }],
    );
    let (_, back) = reopened(&bytes, &mut s);
    assert_same(&s, &back);
    assert!(back.is_modified());
    assert_eq!(back.edits_beyond_lines(), ["placements"]);
}

#[test]
fn an_added_row_keeps_its_number_from_save_to_save() {
    let bytes = fixture();
    let mut s = read(&bytes);
    let add = |s: &mut Scenario, x: f32| {
        let entry = s.new_entry(WEAPONS, Some(0), Some([x, 0.0, 0.0])).unwrap();
        s.add(WEAPONS, entry).unwrap()
    };
    add(&mut s, 1.0);
    add(&mut s, 2.0);
    let added = |d: &LevelDoc| d.added().map(|(_, n)| n).collect::<Vec<_>>();
    let (doc, mut s) = reopened(&bytes, &mut s);
    assert_eq!(added(&doc), [1, 2]);
    // The first of them goes, and a new one does not take its number.
    s.remove(WEAPONS, 2).unwrap();
    add(&mut s, 3.0);
    let (doc, mut s) = reopened(&bytes, &mut s);
    assert_eq!(added(&doc), [2, 3]);
    let again = s.level_doc("example").unwrap().unwrap();
    assert_eq!(again, doc, "saving what was opened changes nothing");
}

#[test]
fn volumes_and_their_new_names_come_back() {
    let bytes = fixture_with_named_volumes();
    let mut s = read(&bytes);
    let mut h = History::default();
    run(
        &mut h,
        &mut s,
        vec![Op::VolumeName {
            index: 1,
            name: Some("zone_lift".into()),
        }],
    );
    let frame = s.volumes.triggers[0].frame;
    let copy = crate::volumes::trigger_entry(None, &frame);
    s.add_volume(VolumeKind::Trigger, copy).unwrap();
    let (_, back) = reopened(&bytes, &mut s);
    assert_same(&s, &back);
    assert_eq!(back.volumes.label(1), "zone_lift");
    assert_eq!(back.changes().strings, ["zone_lift"]);
}

#[test]
fn device_groups_are_named_by_id() {
    let bytes = fixture_with_spare(*b"mach");
    let mut s = read(&bytes);
    for _ in 0..2 {
        let group = s.new_entry(GROUPS, None, None).unwrap();
        s.add(GROUPS, group).unwrap();
    }
    let machine = s.new_entry(BlockKind::Machines, None, None).unwrap();
    let at = s.add(BlockKind::Machines, machine).unwrap();
    s.set(
        BlockKind::Machines,
        at,
        layout::POWER_GROUP_FIELD,
        Value::Int(1),
    )
    .unwrap();
    // The first group goes: the machine follows the second to its place.
    s.remove(GROUPS, 0).unwrap();
    let power = |s: &Scenario| s.get(BlockKind::Machines, at, layout::POWER_GROUP_FIELD).unwrap();
    assert_eq!(power(&s), Value::Int(0));
    let (doc, back) = reopened(&bytes, &mut s);
    assert_same(&s, &back);
    assert_eq!(power(&back), Value::Int(0));
    assert!(
        doc.to_toml().unwrap().contains("power_group = \"+2\""),
        "{doc:?}"
    );
}

#[test]
fn a_level_that_does_not_fit_changes_nothing() {
    let bytes = fixture();
    let mut s = read(&bytes);
    s.set(WEAPONS, 0, "position", Value::Vec3([9.0; 3]))
        .unwrap();
    let doc = s.level_doc("example").unwrap().unwrap();
    assert!(s.load_level(&doc).is_err(), "it has edits");

    let mut other = read(&bytes);
    let tag = other.tag;
    other.tags.get_mut(&tag).unwrap().name = Some("scenarios\\other".into());
    assert!(other.load_level(&doc).is_err(), "another scenario");

    // The map's own weapons are others.
    let mut moved = read(&bytes);
    let row = moved.block(WEAPONS).def.field("position").unwrap().offset as usize;
    moved.block_mut(WEAPONS).original[0][row] ^= 1;
    moved.block_mut(WEAPONS).entries[0][row] ^= 1;
    let before = moved.changes();
    assert!(moved.load_level(&doc).is_err());
    assert!(!moved.is_modified());
    assert_eq!(moved.changes(), before);
}

/// The spare character listed, a squad of it with one start, and a zone's
/// position taken off: each block changed in its own way.
fn fight(s: &Scenario) -> crate::encounters::Encounters {
    use crate::encounters::{AreaSet, Limits, Target, Val};
    let mut e = s.encounters().now.clone();
    e.characters.push(TagRef { group: FourCC(*b"char"), id: id(3) });
    let limits = Limits { characters: 3, weapons: s.block(WEAPONS).palette.len() };
    let squad = e.add_squad("brutes").unwrap();
    e.set(Target::Squad(squad), "character", Val::Int(2), &limits).unwrap();
    e.set(Target::Squad(squad), "initial_zone", Val::Int(0), &limits).unwrap();
    e.add_start(squad, [1.0, 2.0, 3.5], 0.5).unwrap();
    e.remove_start(0, 0).unwrap();
    e.remove_position(0, 0).unwrap();
    let area = e.add_area(0, "roof").unwrap();
    e.add_position(0, area, [9.0, 9.0, 1.0]).unwrap();
    e.add_order_area(0, AreaSet::Secondary, 0, area, 1).unwrap();
    e
}

#[test]
fn squads_and_where_they_fight_come_back() {
    let bytes = fixture_with_spare_character();
    let mut s = read(&bytes);
    let mut h = History::default();
    let next = fight(&s);
    run(&mut h, &mut s, vec![Op::Encounters(Box::new(next.clone()))]);
    let (doc, mut back) = reopened(&bytes, &mut s);
    assert!(doc.blocks.is_empty(), "the placements are the map's own");
    let said = doc.encounters.as_ref().unwrap();
    assert_eq!(said.characters.len(), 1);
    assert_eq!(said.lists["squads"].changed.len(), 2, "one new, and one that lost a start");
    assert_eq!(back.encounters().now, next);
    assert_eq!(back.changes(), s.changes());
    assert_eq!(back.edits_beyond_lines(), ["encounters"]);
    assert_eq!(back.level_doc("example").unwrap().unwrap(), doc, "saved again it is the same");
    assert!(back.load_level(&doc).is_err(), "it has edits");

    // Undone, there is nothing to keep.
    assert!(h.undo(&mut s).unwrap().is_some());
    assert_eq!(s.level_doc("example").unwrap(), None);
}

#[test]
fn a_scripts_new_name_comes_back_and_the_triggers_are_held_to_the_maps() {
    let bytes = fixture_with_spare_character();
    let mut s = read(&bytes);
    let mut next = s.encounters().now.clone();
    let uses = next.rename_script("hold_line", "fall_back").unwrap();
    assert_eq!((uses.orders, uses.triggers), (1, 1));
    s.set_encounters(next.clone()).unwrap();
    let (doc, back) = reopened(&bytes, &mut s);
    let said = doc.encounters.as_ref().unwrap();
    assert_eq!(said.lists.keys().collect::<Vec<_>>(), ["orders", "triggers"]);
    assert_eq!(back.encounters().now, next);

    // Over a map whose trigger asks another way, that document does not go.
    let mut other = bytes.clone();
    other[sfile(encounters_at::TRIGGERS) + 0x24] ^= 1;
    assert!(read(&other).load_level(&doc).is_err());
    // One that says nothing of the triggers does.
    let mut s = read(&bytes);
    s.set_encounters(fight(&s)).unwrap();
    let doc = s.level_doc("example").unwrap().unwrap();
    read(&other).load_level(&doc).unwrap();
}

#[test]
fn encounters_that_do_not_fit_change_nothing() {
    let bytes = fixture_with_spare_character();
    let mut s = read(&bytes);
    let next = fight(&s);
    s.set_encounters(next).unwrap();
    let doc = s.level_doc("example").unwrap().unwrap();
    // The same map with one squad's team changed.
    let mut other = bytes.clone();
    other[sfile(encounters_at::SQUADS) + 0x24] ^= 1;
    let mut other = read(&other);
    let was = other.encounters().now.clone();
    let why = other.load_level(&doc).unwrap_err().to_string();
    assert!(why.contains("encounters"), "{why}");
    assert_eq!(other.encounters().now, was);
}

#[test]
fn the_areas_of_the_flags_come_back() {
    use game_markers::Area;
    let flags = BlockKind::NetgameFlags;
    let bytes = fixture_at_end();
    let mut s = read(&bytes);
    let mut h = History::default();
    let like = s.new_entry(flags, Some(0), Some([5.0, 6.0, 0.0])).unwrap();
    run(&mut h, &mut s, vec![Op::Add { block: flags, entry: like }]);
    let new = s.block(flags).len() - 1;
    run(&mut h, &mut s, vec![Op::Area { index: new, area: Some(Area::boxed([2.0, 1.5])) }]);
    let (doc, mut back) = reopened(&bytes, &mut s);
    let areas = &doc.areas;
    assert_eq!(areas.len(), 1);
    assert!(areas[0].flag.starts_with('+'), "{areas:?}");
    assert_eq!(back.area(new), Some(&Area::boxed([2.0, 1.5])));
    assert_eq!(back.changes(), s.changes());
    assert_eq!(back.edits_beyond_lines(), ["placements", "areas"]);
    assert_eq!(back.level_doc("example").unwrap().unwrap(), doc);

    // An area alone is a level too, and the last one gone is the map's own.
    let mut s = read(&bytes);
    run(&mut h, &mut s, vec![Op::Area { index: 0, area: Some(Area::sphere(2.0)) }]);
    let (doc, _) = reopened(&bytes, &mut s);
    assert!(doc.blocks.is_empty());
    run(&mut h, &mut s, vec![Op::Area { index: 0, area: None }]);
    assert_eq!(s.level_doc("example").unwrap(), None);

    // A map that carries areas of its own: taking one off is said.
    let mut own = read(&bytes);
    run(&mut h, &mut own, vec![Op::Area { index: 0, area: Some(Area::sphere(2.0)) }]);
    let rows = own.area_rows();
    let mut s = read(&bytes);
    assert_eq!(s.load_areas(&rows), 0);
    assert_eq!(s.level_doc("example").unwrap(), None);
    run(&mut h, &mut s, vec![Op::Area { index: 0, area: None }]);
    let doc = s.level_doc("example").unwrap().unwrap();
    assert_eq!(doc.areas.len(), 1);
    assert_eq!(doc.areas[0].area, "none");
    let mut back = read(&bytes);
    back.load_areas(&rows);
    back.load_level(&doc).unwrap();
    assert_eq!(back.area(0), None);

    // A flag that only moved takes its area along, which is not said.
    let mut s = read(&bytes);
    s.load_areas(&rows);
    run(&mut h, &mut s, vec![Op::Set(SetField { block: flags, index: 0, field: "position", value: Value::Vec3([1.0, 2.0, 3.0]) })]);
    let doc = s.level_doc("example").unwrap().unwrap();
    assert!(doc.areas.is_empty(), "{:?}", doc.areas);
    let mut back = read(&bytes);
    back.load_areas(&rows);
    back.load_level(&doc).unwrap();
    assert_eq!(back.area_record(), s.area_record());
}

#[test]
fn what_a_flag_marks_comes_back_with_it() {
    use super::ground::{FlagLabel, LabelKind};
    let flags = BlockKind::NetgameFlags;
    let bytes = fixture_at_end();
    let mut s = read(&bytes);
    let mut h = History::default();
    let entry = s.new_entry(flags, None, Some([5.0, 6.0, 0.0])).unwrap();
    let new = s.block(flags).len();
    let line = FlagLabel { kind: LabelKind::Line, phase: 2 };
    let base = FlagLabel { kind: LabelKind::Base, phase: 0 };
    run(
        &mut h,
        &mut s,
        vec![
            Op::Add { block: flags, entry },
            Op::Label { index: new, label: Some(line) },
            Op::Label { index: 0, label: Some(base) },
        ],
    );
    let (doc, mut back) = reopened(&bytes, &mut s);
    let said: Vec<_> = doc.labels.iter().map(|l| (l.label.as_str(), l.phase)).collect();
    assert_eq!(said, [("ff_base", None), ("siege_line", Some(2))]);
    assert_eq!(back.flag_labels(), [(0, base), (new, line)]);
    assert_eq!(back.edits_beyond_lines(), ["placements", "AI marks"]);
    assert_eq!(back.level_doc("example").unwrap().unwrap(), doc);

    let mut other = doc.clone();
    other.labels[0].label = "ff_hat".into();
    let why = read(&bytes).load_level(&other).unwrap_err().to_string();
    assert!(why.contains("ff_hat"), "{why}");
}

#[test]
fn the_scripts_go_with_the_level_as_they_are_said() {
    use content::level_doc::scripts::{DefineDoc, SCRIPT, ScriptsDoc};
    let bytes = fixture();
    let mut s = read(&bytes);
    assert!(s.scripts_said(), "the map's own need no saying");
    s.set_script_changes(vec![(s.address, vec![1])], Vec::new()).unwrap();
    assert!(!s.scripts_said());
    assert_eq!(s.level_doc("example").unwrap(), None, "bytes nobody said are in no document");
    let define = DefineDoc { kind: SCRIPT.into(), name: "opening".into(), was: None, from: None, kept: 0, source: "(script startup opening (sleep 1))".into() };
    let said = ScriptsDoc { defines: vec![define], calls: Vec::new() };
    s.keep_scripts(Some(said.clone()));
    assert!(s.scripts_said());
    assert_eq!(s.edits_beyond_lines(), ["scripts"]);

    let (doc, mut back) = reopened(&bytes, &mut s);
    assert_eq!(back.scripts_doc(), Some(&said));
    assert!(!back.scripts_said(), "its reader has still to compile them");
    assert!(back.load_level(&doc).is_err(), "it has scripts");
    assert_eq!(back.level_doc("example").unwrap().unwrap(), doc, "saved again it is the same");

    // A change no document can say leaves the last one there.
    s.scripts_unsaid();
    assert!(!s.scripts_said());
    assert_eq!(s.level_doc("example").unwrap().unwrap(), doc);
    s.set_script_changes(Vec::new(), Vec::new()).unwrap();
    s.keep_scripts(None);
    assert!(s.scripts_said());
    assert_eq!(s.level_doc("example").unwrap(), None);
}

#[test]
fn a_moved_camera_point_is_in_the_level_and_comes_back_with_it() {
    use content::level_doc::cameras::{PLACE, POINTS};
    const POINTS_AT: usize = 0x900;
    let mut bytes = fixture_at_end();
    block(&mut bytes, POINTS.0 as usize, 2, POINTS_AT);
    let point = |i: usize| POINTS_AT + i * POINTS.1 as usize;
    for (i, name) in [b"cam_a", b"cam_b"].into_iter().enumerate() {
        let at = sfile(point(i));
        bytes[at + 4..at + 9].copy_from_slice(name);
        putf(&mut bytes, at + PLACE, 1.0);
    }
    let mut s = read(&bytes);
    assert_eq!(s.level_doc("example").unwrap(), None);
    // The second point, where its position and orientation are.
    let at = META + (SCNR + point(1) + PLACE) as u32;
    let place: Vec<u8> = [4.0f32, 5.0, 6.0, 0.1, 0.0, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    s.set_cinematic_changes(vec![(at, place)]).unwrap();
    assert_eq!((s.moved_camera(0), s.moved_camera(2)), (None, None));
    assert_eq!(s.moved_camera(1), Some(([4.0, 5.0, 6.0], [0.1, 0.0, 0.0])));
    assert_eq!(s.edits_beyond_lines(), ["cinematics"]);
    let (doc, mut back) = reopened(&bytes, &mut s);
    let said = doc.cameras.as_ref().unwrap();
    assert_eq!((said.points.len(), said.points[0].name.as_str()), (1, "cam_b"));
    assert_eq!(back.changes(), s.changes());
    assert_eq!(back.level_doc("example").unwrap().unwrap(), doc);
    assert!(back.load_level(&doc).is_err(), "it has edits");

    // Over a map whose points are others it is refused.
    let mut other = bytes.clone();
    putf(&mut other, sfile(point(0)) + PLACE, 9.0);
    let why = read(&other).load_level(&doc).unwrap_err().to_string();
    assert!(why.contains("camera points"), "{why}");

    // A change of a point's name is in no document.
    let name = META + (SCNR + point(1) + 4) as u32;
    s.set_cinematic_changes(vec![(name, vec![b'x'])]).unwrap();
    assert!(s.cameras_doc().is_err());
    assert_eq!(s.level_doc("example").unwrap(), None);
}
