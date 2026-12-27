//! Names scripts use, on the invented map: its three object names read
//! `nm` until a test renames one ([`crate::fixture::fixture`]).
use std::io::Cursor;

use map::Map;

use super::names::{NameKind, OBJECT_NAME_LIMIT};
use super::*;
use crate::edit::{Command, History, Op};
use crate::encounters::{Limits, Target, Val};
use crate::fixture::{
    META, SCNR, SCNR_SIZE, fixture, fixture_at_end, fixture_with_encounters, fixture_with_named_volumes, sfile,
};

const WEAPONS: BlockKind = BlockKind::Weapons;

fn read(bytes: &[u8]) -> Scenario {
    Scenario::read(&mut Map::from_reader(Cursor::new(bytes.to_vec())).unwrap()).unwrap()
}

fn saved(source: &[u8], s: &Scenario) -> Scenario {
    let mut out = Cursor::new(Vec::new());
    crate::save::write_patched(
        &mut Map::from_reader(Cursor::new(source.to_vec())).unwrap(),
        s,
        &mut out,
    )
    .unwrap();
    let out = out.into_inner();
    Map::from_reader(Cursor::new(out.clone()))
        .unwrap()
        .validate_checksum()
        .unwrap();
    read(&out)
}

fn run(h: &mut History, s: &mut Scenario, op: Op) -> Result<()> {
    h.apply(
        s,
        Command {
            label: "name".into(),
            ops: vec![op],
            merge: None,
        },
    )
}

fn object(index: usize, name: Option<&str>) -> Op {
    Op::ObjectName {
        block: WEAPONS,
        index,
        name: name.map(str::to_owned),
    }
}

fn volume(index: usize, name: Option<&str>) -> Op {
    Op::VolumeName {
        index,
        name: name.map(str::to_owned),
    }
}

/// The weapon's own name index, as the game reads it.
fn own(s: &Scenario, index: usize) -> Option<i64> {
    s.get(WEAPONS, index, "name index").unwrap().as_int()
}

/// A third weapon, which has no name.
fn unnamed(s: &mut Scenario) -> usize {
    let mut entry = s.block(WEAPONS).entry(0).unwrap().to_vec();
    entry[2..4].copy_from_slice(&(-1i16).to_le_bytes());
    s.add(WEAPONS, entry).unwrap()
}

#[test]
fn a_rename_keeps_the_names_place_and_undoes_exactly() {
    let src = fixture();
    let mut s = read(&src);
    let mut h = History::default();
    run(&mut h, &mut s, object(0, Some("front_door"))).unwrap();
    // Weapon 0 is named by entry 2, which a compiled script holds.
    assert_eq!(s.object_name(WEAPONS, 0), Some(2));
    assert_eq!(s.names.name(2), Some("front_door"));
    assert_eq!((s.names.len(), own(&s, 0)), (3, Some(2)));
    assert_eq!(
        s.script_value("object_name", "Front_Door"),
        Some(0xffff_0002)
    );
    assert!(
        s.changes().tag_grown.is_empty(),
        "a rename is written in place"
    );
    let back = saved(&src, &s);
    assert_eq!(back.names.name(2), Some("front_door"));
    assert_eq!(back.object_name(WEAPONS, 0), Some(2));

    h.undo(&mut s).unwrap();
    assert!(!s.is_modified() && s.changes().is_empty());
    h.redo(&mut s).unwrap();
    assert_eq!(s.names.name(2), Some("front_door"));
}

#[test]
fn a_first_name_adds_an_entry_and_reads_back() {
    let src = fixture_at_end();
    let mut s = read(&src);
    let mut h = History::default();
    let new = unnamed(&mut s);
    assert!(s.naming_grows(WEAPONS, new, "turret_a"));
    run(&mut h, &mut s, object(new, Some("turret_a"))).unwrap();
    assert_eq!((s.names.len(), own(&s, new)), (4, Some(3)));
    let back = saved(&src, &s);
    assert_eq!(back.names.name(3), Some("turret_a"));
    assert_eq!(back.object_named(3), Some((WEAPONS, new)));
    assert_eq!(
        back.script_value("weapon_name", "turret_a"),
        Some(0xffff_0003)
    );
    assert!(!back.is_modified());

    h.undo(&mut s).unwrap();
    assert_eq!((s.names.len(), own(&s, new)), (3, Some(-1)));
    h.redo(&mut s).unwrap();
    assert_eq!((s.names.len(), own(&s, new)), (4, Some(3)));
}

#[test]
fn a_name_taken_off_keeps_its_slot_for_the_next_object_that_takes_it() {
    let mut s = read(&fixture());
    let mut h = History::default();
    let new = unnamed(&mut s);
    run(&mut h, &mut s, object(0, Some("door"))).unwrap();
    run(&mut h, &mut s, object(0, None)).unwrap();
    assert_eq!((s.object_name(WEAPONS, 0), own(&s, 0)), (None, Some(-1)));
    assert_eq!(s.names.len(), 3, "scripts hold the later names' indices");
    assert_eq!(
        s.script_value("object_name", "door"),
        None,
        "it names nothing"
    );
    // Weapon 1 has a name, so it cannot take over the slot scripts hold.
    assert!(run(&mut h, &mut s, object(1, Some("door"))).is_err());
    assert!(!s.naming_grows(WEAPONS, new, "door"));
    run(&mut h, &mut s, object(new, Some("door"))).unwrap();
    assert_eq!((s.names.len(), own(&s, new)), (3, Some(2)));
    assert_eq!(s.script_value("object_name", "door"), Some(0xffff_0002));
    for _ in 0..3 {
        h.undo(&mut s).unwrap();
    }
    assert_eq!(s.object_name(WEAPONS, 0), Some(2));
    assert_eq!(s.names.name(2), Some("nm"));
}

#[test]
fn a_name_is_unique_and_one_scripts_can_spell() {
    let mut s = read(&fixture());
    let mut h = History::default();
    run(&mut h, &mut s, object(0, Some("door"))).unwrap();
    let e = run(&mut h, &mut s, object(1, Some("DOOR"))).unwrap_err();
    assert!(e.to_string().contains("already names"), "{e}");
    let long = "x".repeat(32);
    for bad in [
        "",
        "two words",
        "a(b",
        "a\"b",
        "a;b",
        "none",
        "TRUE",
        "d\u{f6}r",
        &long,
    ] {
        assert!(
            run(&mut h, &mut s, object(1, Some(bad))).is_err(),
            "{bad:?}"
        );
    }
    // A refusal leaves nothing behind.
    h.undo(&mut s).unwrap();
    assert!(!s.is_modified());
    // Flags have no script names.
    let flag = Op::ObjectName {
        block: BlockKind::NetgameFlags,
        index: 0,
        name: Some("flag".into()),
    };
    assert!(run(&mut h, &mut s, flag).is_err());
    // The block stops where the engine does.
    let new = unnamed(&mut s);
    let row = s.names.entries[0].clone();
    s.names.entries.resize(OBJECT_NAME_LIMIT, row);
    assert!(run(&mut h, &mut s, object(new, Some("one_more"))).is_err());
}

#[test]
fn a_literal_finds_only_an_object_of_its_type() {
    let mut s = read(&fixture());
    let mut h = History::default();
    // All three source names read the same: no script value is a guess.
    assert_eq!(s.script_value("object_name", "nm"), None);
    run(&mut h, &mut s, object(1, Some("gun"))).unwrap();
    assert_eq!(s.script_value("object_name", "gun"), Some(0xffff_0000));
    assert_eq!(s.script_value("weapon_name", "gun"), Some(0xffff_0000));
    for other in ["unit_name", "scenery_name", "object", "string"] {
        assert_eq!(s.script_value(other, "gun"), None, "{other}");
    }
}

#[test]
fn volume_names_use_the_maps_strings_and_add_their_own() {
    let src = fixture_with_named_volumes();
    let mut s = read(&src);
    let mut h = History::default();
    assert_eq!(s.volumes.label(0), "yard");
    assert_eq!(s.script_value("trigger_volume", "yard"), Some(0));
    assert!(run(&mut h, &mut s, volume(1, Some("Yard"))).is_err());

    // The table has this one: only the ID changes.
    run(&mut h, &mut s, volume(1, Some("cellar"))).unwrap();
    assert!(s.changes().strings.is_empty());
    assert_eq!(saved(&src, &s).volumes.label(1), "cellar");

    // These it lacks. The one replaced since is not written.
    run(&mut h, &mut s, volume(1, Some("attic"))).unwrap();
    run(&mut h, &mut s, volume(1, Some("zone_lift"))).unwrap();
    assert_eq!(s.changes().strings, ["zone_lift"]);
    // The tag editor's strings come first, and one both add is added once.
    s.set_tag_strings(vec!["tag_a".into()]);
    assert_eq!(s.changes().strings, ["tag_a", "zone_lift"]);
    let back = saved(&src, &s);
    assert_eq!(
        (back.volumes.label(0), back.volumes.label(1)),
        ("yard".to_owned(), "zone_lift".to_owned())
    );
    assert_eq!(back.script_value("trigger_volume", "zone_lift"), Some(1));
    s.set_tag_strings(vec!["zone_lift".into(), "tag_a".into()]);
    assert_eq!(s.changes().strings, ["zone_lift", "tag_a"]);
    assert_eq!(saved(&src, &s).volumes.label(1), "zone_lift");
    s.set_tag_strings(Vec::new());

    for _ in 0..3 {
        h.undo(&mut s).unwrap();
    }
    assert!(!s.is_modified() && s.changes().is_empty());
    run(&mut h, &mut s, volume(0, None)).unwrap();
    assert_eq!(s.volumes.triggers[0].name, None);
    assert_eq!(saved(&src, &s).volumes.triggers[0].name, None);
}

/// A script finds a recording by the place the level has it at, under the
/// name it has there.
#[test]
fn a_recording_is_found_as_the_levels_document_has_it() {
    use content::level_doc::recordings::{BLOCK, RecordingDoc, RecordingsDoc};
    let (at, stride) = (0xd00, BLOCK.1 as usize);
    let mut b = fixture();
    let payload = &mut b[sfile(0)..sfile(SCNR_SIZE)];
    payload[at..at + 3 * stride].fill(0);
    for (i, name) in ["arrive", "broken", "empty"].into_iter().enumerate() {
        payload[at + i * stride..][..name.len()].copy_from_slice(name.as_bytes());
    }
    let block = BLOCK.0 as usize;
    payload[block..block + 4].copy_from_slice(&3u32.to_le_bytes());
    payload[block + 4..block + 8].copy_from_slice(&(META + (SCNR + at) as u32).to_le_bytes());
    let mut s = read(&b);
    let value = |s: &Scenario, name: &str| s.script_value("cutscene_recording", name);
    assert_eq!((value(&s, "Arrive"), value(&s, "empty"), value(&s, "fresh")), (Some(0), Some(2), None));
    // `broken` goes, and a take is recorded over `empty`.
    let take = RecordingDoc {
        at: 2,
        name: "empty".into(),
        renamed: Some("fresh".into()),
        ..RecordingDoc::default()
    };
    s.keep_recordings(Some(RecordingsDoc {
        rows: 3,
        order: Some("0 2".into()),
        changed: vec![take],
        ..RecordingsDoc::default()
    }));
    assert_eq!((value(&s, "arrive"), value(&s, "fresh")), (Some(0), Some(1)));
    assert_eq!((value(&s, "broken"), value(&s, "empty")), (None, None));
    s.keep_recordings(None);
    assert_eq!(value(&s, "empty"), Some(2));
}

#[test]
fn squads_and_groups_share_one_set_of_names() {
    let s = read(&fixture_with_encounters());
    assert_eq!(s.script_value("ai", "elites"), Some(1));
    assert_eq!(s.script_value("ai", "reserve"), Some(0x4000_0001));
    assert_eq!(s.script_value("ai", "nobody"), None);
    let mut e = s.encounters().now.clone();
    let set = |e: &mut crate::encounters::Encounters, target, name: &str| {
        e.set(target, "name", Val::Text(name.into()), &Limits::default())
    };
    assert!(set(&mut e, Target::Squad(0), "Elites").is_err());
    assert!(
        set(&mut e, Target::Squad(0), "assault").is_err(),
        "a group has it"
    );
    assert!(set(&mut e, Target::Group(0), "grunts").is_err());
    assert!(set(&mut e, Target::Squad(0), "two words").is_err());
    set(&mut e, Target::Squad(0), "grunts").unwrap();
    set(&mut e, Target::Squad(0), "vanguard").unwrap();
    assert!(e.add_squad("reserve").is_err());
    assert!(e.add_squad("rearguard").is_ok());
}

#[test]
fn what_a_script_names_is_neither_removed_nor_moved() {
    let mut s = read(&fixture_with_named_volumes());
    let entry = s
        .volume_block(VolumeKind::Trigger)
        .entry(0)
        .unwrap()
        .to_vec();
    for _ in 0..2 {
        s.add_volume(VolumeKind::Trigger, entry.clone()).unwrap();
    }
    s.set_script_uses(&[(NameKind::Volume, 3)]);
    let why = s
        .volume_remove_refusal(VolumeKind::Trigger, 3)
        .expect("the script's own");
    assert!(why.contains("compiled script"), "{why}");
    let why = s
        .volume_remove_refusal(VolumeKind::Trigger, 2)
        .expect("volume 3 would take its slot");
    assert!(
        why.contains("trigger volume 3") || why.contains("yard"),
        "{why}"
    );
    s.set_script_uses(&[]);
    assert_eq!(s.volume_remove_refusal(VolumeKind::Trigger, 3), None);

    let mut s = read(&fixture_with_encounters());
    let mut with = s.encounters().now.clone();
    with.add_squad("first").unwrap();
    with.add_squad("second").unwrap();
    s.set_encounters(with.clone()).unwrap();
    s.set_script_uses(&[(NameKind::Squad, 3)]);
    let mut less = with.clone();
    less.remove_squad(2).unwrap();
    assert!(
        s.encounters().check(&less).is_err(),
        "the script's squad would move"
    );
    s.set_script_uses(&[(NameKind::Squad, 1)]);
    s.encounters().check(&less).unwrap();
}

#[test]
fn an_undo_waits_for_the_script_that_names_what_it_takes() {
    let mut s = read(&fixture_with_named_volumes());
    let mut h = History::default();
    let entry = s
        .volume_block(VolumeKind::Trigger)
        .entry(0)
        .unwrap()
        .to_vec();
    let add = Op::VolumeAdd {
        kind: VolumeKind::Trigger,
        entry,
    };
    run(&mut h, &mut s, add).unwrap();
    let last = s.volumes.triggers.len() - 1;
    s.set_script_uses(&[(NameKind::Volume, last)]);
    assert!(h.step_refusal(&s, true).is_some());
    let e = h.undo(&mut s).unwrap_err();
    assert!(e.to_string().contains("compiled script"), "{e}");
    assert_eq!(
        s.volumes.triggers.len(),
        last + 1,
        "a refused undo changes nothing"
    );
    s.set_script_uses(&[]);
    h.undo(&mut s).unwrap();
    assert_eq!(s.volumes.triggers.len(), last);

    // An object's name, given in this session.
    let mut s = read(&fixture());
    let new = unnamed(&mut s);
    let mut h = History::default();
    run(&mut h, &mut s, object(new, Some("turret"))).unwrap();
    s.set_script_uses(&[(NameKind::Object, 3)]);
    assert!(h.undo(&mut s).is_err());
    // A rename keeps the index a script holds: it can be undone.
    run(&mut h, &mut s, object(new, Some("turret_b"))).unwrap();
    h.undo(&mut s).unwrap();
    assert_eq!(s.names.name(3), Some("turret"));

    // A squad.
    let mut s = read(&fixture_with_encounters());
    let mut h = History::default();
    let mut with = s.encounters().now.clone();
    with.add_squad("first").unwrap();
    run(&mut h, &mut s, Op::Encounters(Box::new(with))).unwrap();
    s.set_script_uses(&[(NameKind::Squad, 2)]);
    assert!(h.undo(&mut s).is_err());
    s.set_script_uses(&[(NameKind::Squad, 0)]);
    h.undo(&mut s).unwrap();
    assert_eq!(s.encounters().now.squads.len(), 2);
}
