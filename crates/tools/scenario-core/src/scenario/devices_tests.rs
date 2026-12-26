//! Device groups, and the kinds of row a level can take, on the invented
//! map with one spare tag ([`crate::fixture::fixture_with_spare`]).
use std::io::Cursor;

use map::Map;

use super::names::NameKind;
use super::*;
use crate::edit::{Command, History, Op, SetField};
use crate::fixture::*;

const GROUPS: BlockKind = BlockKind::DeviceGroups;
const MACHINES: BlockKind = BlockKind::Machines;
const POWER: &str = layout::POWER_GROUP_FIELD;
const POSITION: &str = layout::POSITION_GROUP_FIELD;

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

fn run(h: &mut History, s: &mut Scenario, ops: Vec<Op>) -> Result<()> {
    h.apply(
        s,
        Command {
            label: "device".into(),
            ops,
            merge: None,
        },
    )
}

fn add(s: &Scenario, block: BlockKind) -> Op {
    Op::Add {
        block,
        entry: s.new_entry(block, None, None).unwrap(),
    }
}

fn name(index: usize, name: Option<&str>) -> Op {
    Op::ObjectName {
        block: GROUPS,
        index,
        name: name.map(str::to_owned),
    }
}

fn group(s: &Scenario, machine: usize, field: &str) -> i64 {
    s.get(MACHINES, machine, field).unwrap().as_int().unwrap()
}

/// Three groups, `gate`, `lift` and `bridge`, and two machines.
fn wired() -> Scenario {
    let mut s = read(&fixture_with_spare(*b"mach"));
    let mut h = History::default();
    for (i, text) in ["gate", "lift", "bridge"].into_iter().enumerate() {
        let op = add(&s, GROUPS);
        run(&mut h, &mut s, vec![op, name(i, Some(text))]).unwrap();
    }
    for _ in 0..2 {
        let op = add(&s, MACHINES);
        run(&mut h, &mut s, vec![op]).unwrap();
    }
    s
}

/// Every kind, the first of its palette's tag where it has one: placed as
/// one step, undone to the source, placed again, saved and read back.
#[test]
fn every_kind_is_placed_undone_saved_and_read_back() {
    for def in layout::BLOCKS {
        let kind = def.kind;
        let class = def.palette.as_ref().map(|p| p.groups[0]);
        let src = fixture_with_spare(class.unwrap_or(*b"itmc"));
        let mut s = read(&src);
        let mut h = History::default();
        let at = def.role(Role::Position).map(|_| [1.0, 2.0, 3.0]);
        let mut entry = s.new_entry(kind, None, at).unwrap();
        let mut ops = Vec::new();
        if class.is_some() {
            let slot = s.palette_slot(id(3)).expect(def.label);
            assert_eq!(slot.kind, kind, "the palette that takes it");
            entry[..2].copy_from_slice(&slot.index.to_le_bytes());
            ops.extend(slot.op());
        }
        ops.push(Op::Add {
            block: kind,
            entry: entry.clone(),
        });
        let index = s.block(kind).len();
        run(&mut h, &mut s, ops).unwrap();
        assert_eq!(s.block(kind).len(), index + 1, "{}", def.label);

        h.undo(&mut s).unwrap();
        assert_eq!(s.block(kind).len(), index, "{}", def.label);
        assert!(!s.is_modified() && s.changes().is_empty(), "{}", def.label);

        h.redo(&mut s).unwrap();
        let back = saved(&src, &s);
        assert_eq!(back.block(kind).len(), index + 1, "{}", def.label);
        assert_eq!(
            back.block(kind).entry(index),
            Some(&entry[..]),
            "{}",
            def.label
        );
        if class.is_some() {
            let tag = back.object_tag(kind, index).expect(def.label);
            assert_eq!(tag.id, id(3), "{}", def.label);
        }
        if let Some(at) = at {
            let field = def.role(Role::Position).unwrap().name;
            assert_eq!(
                back.get(kind, index, field).unwrap(),
                Value::Vec3(at),
                "{}",
                def.label
            );
        }
        assert!(!back.is_modified(), "{}", def.label);
    }
}

/// The header of a fresh row, as every retail one has it.
#[test]
fn a_light_and_a_decal_are_no_objects_and_a_device_is_in_no_group() {
    let s = read(&fixture_with_spare(*b"ligh"));
    let light = s.new_entry(BlockKind::LightFixtures, None, None).unwrap();
    assert_eq!(light[0x28..0x2c], [0; 4], "no object ID");
    assert_eq!(light[0x2c..0x34], [0xff, 0xff, 0, 0, 0, 0, 0xff, 0xff]);
    assert_eq!(light[0x34..0x38], [0xff; 4], "no groups");
    let float = |at: usize| f32::from_le_bytes(light[at..at + 4].try_into().unwrap());
    assert_eq!([0x58, 0x5c, 0x60].map(float), [1.0, 1.0, 1f32.to_radians()], "a shape with a size");
    let decal = s.new_entry(BlockKind::Decals, None, None).unwrap();
    assert_eq!(decal[..4], [0xff, 0xff, 0, 0]);
    for (kind, ty) in [(MACHINES, 7), (BlockKind::Controls, 8)] {
        let device = s.new_entry(kind, None, None).unwrap();
        assert_ne!(device[0x28..0x2c], [0; 4]);
        assert_eq!(device[0x2e..0x30], [ty, 1]);
        assert_eq!(device[0x34..0x38], [0xff; 4], "no groups");
    }
}

#[test]
fn a_device_takes_a_group_the_level_has() {
    let mut s = wired();
    assert_eq!((group(&s, 0, POWER), group(&s, 0, POSITION)), (-1, -1));
    s.set(MACHINES, 0, POWER, Value::Int(2)).unwrap();
    s.set(MACHINES, 0, POSITION, Value::Int(0)).unwrap();
    for wrong in [3, -2] {
        let e = s.set(MACHINES, 0, POWER, Value::Int(wrong)).unwrap_err();
        assert!(e.to_string().contains("device group"), "{e}");
    }
    s.set(MACHINES, 0, POWER, Value::Int(-1)).unwrap();
    assert!(s.device_group_uses(2).is_empty());
    assert_eq!(s.device_group_uses(0).len(), 1);
}

#[test]
fn a_removed_group_takes_nothing_with_it_and_the_one_moved_keeps_its_devices() {
    let mut s = wired();
    let mut h = History::default();
    let set = |index, field: &'static str, to| {
        Op::Set(SetField {
            block: MACHINES,
            index,
            field,
            value: Value::Int(to),
        })
    };
    run(&mut h, &mut s, vec![set(0, POWER, 0), set(1, POSITION, 2)]).unwrap();
    let before = s.changes();

    let remove = |index| Op::Remove {
        block: GROUPS,
        index,
    };
    let e = run(&mut h, &mut s, vec![remove(0)])
        .unwrap_err()
        .to_string();
    assert!(e.contains("gate") && e.contains(POWER), "{e}");
    assert_eq!(s.changes(), before, "a refused removal changes nothing");

    // `bridge` takes the slot of `lift`, and machine 1 still moves with it.
    run(&mut h, &mut s, vec![remove(1)]).unwrap();
    assert_eq!(s.device_group_name(1), Some("bridge"));
    assert_eq!((group(&s, 0, POWER), group(&s, 1, POSITION)), (0, 1));
    h.undo(&mut s).unwrap();
    assert_eq!(s.changes(), before);
    assert_eq!(group(&s, 1, POSITION), 2);
}

#[test]
fn a_groups_name_is_its_own_undoes_exactly_and_saves() {
    let src = fixture_at_end();
    let mut s = read(&src);
    let mut h = History::default();
    let op = add(&s, GROUPS);
    run(&mut h, &mut s, vec![op.clone(), op]).unwrap();
    assert_eq!(s.device_group_name(0), None);
    assert_eq!(s.label(GROUPS, 0), "0");
    run(&mut h, &mut s, vec![name(0, Some("gate"))]).unwrap();
    assert_eq!(s.label(GROUPS, 0), "0: gate");
    let e = run(&mut h, &mut s, vec![name(1, Some("Gate"))]).unwrap_err();
    assert!(
        e.to_string().contains("already names device group 0"),
        "{e}"
    );
    assert!(run(&mut h, &mut s, vec![name(1, Some("two words"))]).is_err());

    let copy = s.new_entry(GROUPS, Some(0), None).unwrap();
    assert!(copy.iter().all(|&b| b == 0), "a copy has no name");

    let back = saved(&src, &s);
    assert_eq!(back.device_group_name(0), Some("gate"));
    assert_eq!(back.block(GROUPS).len(), 2);

    run(&mut h, &mut s, vec![name(0, None)]).unwrap();
    assert_eq!(s.device_group_name(0), None);
    h.undo(&mut s).unwrap();
    assert_eq!(s.device_group_name(0), Some("gate"));
    h.undo(&mut s).unwrap();
    assert_eq!(s.device_group_name(0), None);
}

#[test]
fn a_script_finds_a_group_by_name_and_holds_its_place() {
    let mut s = wired();
    // A script holds the engine's datum: its salt, then the index.
    assert_eq!(s.script_value("device_group", "gate"), Some(0xe564_0000));
    assert_eq!(s.script_value("device_group", "Bridge"), Some(0xe566_0002));
    assert_eq!(s.script_value("device_group", "none_such"), None);
    let rows = s.script_names();
    let groups = rows.iter().filter(|r| r.kind == NameKind::DeviceGroup);
    assert_eq!(
        groups
            .map(|r| (r.index, r.name.as_str()))
            .collect::<Vec<_>>(),
        [(0, "gate"), (1, "lift"), (2, "bridge")]
    );

    s.set_script_uses(&[(NameKind::DeviceGroup, 2)]);
    for group in [2, 0] {
        let why = s.device_group_remove_refusal(group).expect("held");
        assert!(why.contains("compiled script"), "{why}");
        assert!(s.remove(GROUPS, group).is_err());
    }

    // The step that added a group a script names stays.
    let mut h = History::default();
    let op = add(&s, GROUPS);
    run(&mut h, &mut s, vec![op]).unwrap();
    s.set_script_uses(&[(NameKind::DeviceGroup, 3)]);
    let e = h.undo(&mut s).unwrap_err();
    assert!(e.to_string().contains("a device group"), "{e}");
    assert_eq!(s.block(GROUPS).len(), 4);
    s.set_script_uses(&[]);
    h.undo(&mut s).unwrap();
    assert_eq!(s.block(GROUPS).len(), 3);
}
