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
