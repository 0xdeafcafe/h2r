//! Palettes that grow, on the invented map: a weapon the map holds and no
//! palette lists ([`crate::fixture::fixture_with_spare_weapon`]).
use std::io::Cursor;

use map::{FourCC, Map};

use super::palette::PaletteSlot;
use super::*;
use crate::edit::{Command, History, Op, SetField};
use crate::fixture::*;

const WEAPONS: BlockKind = BlockKind::Weapons;

fn spare() -> TagRef {
    TagRef {
        group: FourCC(*b"weap"),
        id: id(3),
    }
}

fn read(bytes: &[u8]) -> Scenario {
    Scenario::read(&mut Map::from_reader(Cursor::new(bytes.to_vec())).unwrap()).unwrap()
}

/// The command that places the spare weapon at `at`.
fn place(s: &Scenario, at: [f32; 3]) -> Command {
    let slot = s.palette_slot(spare().id).unwrap();
    let mut entry = s.new_entry(slot.kind, None, Some(at)).unwrap();
    entry[..2].copy_from_slice(&slot.index.to_le_bytes());
    let ops = slot
        .op()
        .into_iter()
        .chain([Op::Add {
            block: slot.kind,
            entry,
        }])
        .collect();
    Command {
        label: "place".into(),
        ops,
        merge: None,
    }
}

#[test]
fn a_tag_no_palette_lists_gets_an_entry_with_its_placement_in_one_step() {
    let mut s = read(&fixture_with_spare_weapon());
    let mut h = History::default();
    assert_eq!(
        s.palette_slot(spare().id),
        Some(PaletteSlot {
            kind: WEAPONS,
            index: 1,
            add: Some(spare())
        })
    );
    let command = place(&s, [1.0, 2.0, 3.0]);
    h.apply(&mut s, command).unwrap();
    assert!(s.is_modified());
    assert_eq!(s.block(WEAPONS).palette.len(), 2);
    assert_eq!(s.object_tag(WEAPONS, 2), Some(spare()));
    // Listed from here on: the next placement adds no entry.
    assert_eq!(
        s.palette_slot(spare().id),
        Some(PaletteSlot {
            kind: WEAPONS,
            index: 1,
            add: None
        })
    );

    h.undo(&mut s).unwrap();
    assert!(!s.is_modified() && s.changes().is_empty());
    assert_eq!(
        (s.block(WEAPONS).len(), s.block(WEAPONS).palette.len()),
        (2, 1)
    );
    h.redo(&mut s).unwrap();
    assert_eq!(s.object_tag(WEAPONS, 2), Some(spare()));
}

/// A tag a package adds places, undoes and goes through the level document
/// by its path. A map is refused with it in, and a play copy leaves it out.
#[test]
fn a_tag_to_come_places_and_saves_in_the_level_but_not_in_a_map() {
    let src = fixture_with_spare_weapon();
    let mut s = read(&src);
    let weap = FourCC(*b"weap");
    assert_eq!(s.expect_tag(weap, s.tags[&spare().id].name.clone().unwrap().as_str()), spare().id, "the map's own");
    let new = s.expect_tag(weap, "objects\\test\\new");
    assert_eq!(s.expect_tag(weap, "Objects\\Test\\New"), new);
    assert!(s.is_expected(new) && !s.is_modified() && s.changes().is_empty());
    let mine = TagId(0xffff_0007);
    let mut other = read(&src);
    assert!(other.expect_tag_as(mine, weap, "objects\\test\\mine") && other.is_expected(mine));
    assert_eq!(other.expect_tag(weap, "objects\\test\\mine"), mine);
    assert!(!other.expect_tag_as(mine, weap, "objects\\test\\another"), "the id is taken");
    assert!(!other.expect_tag_as(TagId(0xffff_0008), weap, "objects\\test\\mine"), "it has another id");

    let step = |s: &Scenario, at: [f32; 3], tag: TagId| {
        let slot = s.palette_slot(tag).unwrap();
        let mut entry = s.new_entry(slot.kind, None, Some(at)).unwrap();
        entry[..2].copy_from_slice(&slot.index.to_le_bytes());
        let ops = slot.op().into_iter().chain([Op::Add { block: slot.kind, entry }]).collect();
        Command { label: "place".into(), ops, merge: None }
    };
    let mut h = History::default();
    let command = step(&s, [1.0, 2.0, 3.0], new);
    h.apply(&mut s, command).unwrap();
    let command = step(&s, [4.0, 5.0, 6.0], spare().id);
    h.apply(&mut s, command).unwrap();
    assert_eq!(s.expected_rows(), [(WEAPONS, 2)]);
    assert!(s.changes().level_refusal.is_some_and(|why| why.contains("weap:objects\\test\\new")));

    // The map refuses it; the play copy has the other new weapon only.
    let mut map = Map::from_reader(Cursor::new(src.clone())).unwrap();
    assert!(crate::save::write_patched(&mut map, &s, &mut Cursor::new(Vec::new())).is_err());
    let play = s.playable().unwrap().unwrap();
    let mut out = Cursor::new(Vec::new());
    crate::save::write_patched(&mut map, &play, &mut out).unwrap();
    let copy = read(&out.into_inner());
    assert_eq!(copy.block(WEAPONS).len(), 3);
    assert_eq!(copy.object_tag(WEAPONS, 2), Some(spare()));

    // The level document names it, and opens where the tag is expected.
    let doc = s.level_doc("example").unwrap().unwrap();
    let mut again = read(&src);
    assert!(again.load_level(&doc).is_err());
    again.expect_tag(weap, "objects\\test\\new");
    again.load_level(&doc).unwrap();
    assert_eq!(again.expected_rows(), [(WEAPONS, 2)]);

    h.undo(&mut s).unwrap();
    h.undo(&mut s).unwrap();
    assert!(!s.is_modified() && s.changes().is_empty() && s.playable().unwrap().is_none());
}

/// What a copy was written without goes back through a level document, in
/// the rows it had, when a build over the copy adds the tag.
#[test]
fn what_a_play_copy_was_written_without_goes_back_in_its_place() {
    let src = fixture_with_spare_weapon();
    let mut s = read(&src);
    let weap = FourCC(*b"weap");
    let place = |s: &mut Scenario, tag: TagId, at: [f32; 3]| {
        let slot = s.palette_slot(tag).unwrap();
        if let Some(new) = slot.add {
            s.add_palette(slot.kind, new).unwrap();
        }
        let mut entry = s.new_entry(slot.kind, None, Some(at)).unwrap();
        entry[..2].copy_from_slice(&slot.index.to_le_bytes());
        s.add(slot.kind, entry).unwrap()
    };
    let (new, other) = (s.expect_tag(weap, "objects\\test\\new"), s.expect_tag(weap, "objects\\test\\other"));
    place(&mut s, new, [1.0, 2.0, 3.0]);
    place(&mut s, other, [2.0, 2.0, 3.0]);
    place(&mut s, spare().id, [4.0, 5.0, 6.0]);
    place(&mut s, new, [7.0, 8.0, 9.0]);

    let play = s.playable().unwrap().unwrap();
    let mut out = Cursor::new(Vec::new());
    crate::save::write_patched(&mut Map::from_reader(Cursor::new(src.clone())).unwrap(), &play, &mut out).unwrap();
    let copy = out.into_inner();
    assert!(s.left_out_doc(&mut read(&copy), "example", &|_| false).unwrap().is_none());

    let doc = s.left_out_doc(&mut read(&copy), "example", &|_| true).unwrap().unwrap();
    let mut whole = read(&copy);
    whole.expect_tag(weap, "objects\\test\\new");
    whole.expect_tag(weap, "objects\\test\\other");
    whole.load_level(&doc).unwrap();
    assert_eq!(whole.block(WEAPONS).len(), s.block(WEAPONS).len());
    let row = |s: &Scenario, i: usize| {
        let tag = s.object_tag(WEAPONS, i).unwrap();
        (s.tags[&tag.id].name.clone(), s.get(WEAPONS, i, "position").unwrap())
    };
    for i in 0..s.block(WEAPONS).len() {
        assert_eq!(row(&whole, i), row(&s, i), "row {i}");
    }

    // With one of the two built, the other's row alone is out.
    let doc = s.left_out_doc(&mut read(&copy), "example", &|id| id == new).unwrap().unwrap();
    let mut part = read(&copy);
    part.expect_tag(weap, "objects\\test\\new");
    part.load_level(&doc).unwrap();
    assert_eq!(part.block(WEAPONS).len(), s.block(WEAPONS).len() - 1);
}

#[test]
fn a_grown_palette_saves_whole_and_reads_back() {
    let src = fixture_with_spare_weapon();
    let mut s = read(&src);
    let command = place(&s, [1.0, 2.0, 3.0]);
    History::default().apply(&mut s, command).unwrap();
    let mut out = Cursor::new(Vec::new());
    crate::save::write_patched(
        &mut Map::from_reader(Cursor::new(src.clone())).unwrap(),
        &s,
        &mut out,
    )
    .unwrap();
    let out = out.into_inner();
    Map::from_reader(Cursor::new(out.clone()))
        .unwrap()
        .validate_checksum()
        .unwrap();

    let back = read(&out);
    assert_eq!(
        back.block(WEAPONS).palette,
        [
            TagRef {
                group: FourCC(*b"weap"),
                id: id(2)
            },
            spare()
        ]
    );
    assert_eq!(
        back.object_tag(WEAPONS, 0),
        s.object_tag(WEAPONS, 0),
        "the source's index holds"
    );
    assert_eq!(back.object_tag(WEAPONS, 2), Some(spare()));
    assert!(!back.is_modified());
    // The source's entry is copied whole, its unnamed bytes included; the
    // added one is zero past its reference.
    let row = &src[sfile(WEAPON_PALETTE_AT)..][..0x28];
    assert_eq!(back.block(WEAPONS).palette_rows[0], row);
    assert!(
        back.block(WEAPONS).palette_rows[1][8..]
            .iter()
            .all(|&b| b == 0)
    );
}

#[test]
fn a_palette_takes_only_its_own_kind_and_each_tag_once() {
    let mut s = read(&fixture_with_spare_weapon());
    // The scenario and the globals are no objects, and a tag of another
    // map is not here to place.
    for other in [id(0), id(1), id(9)] {
        assert_eq!(s.palette_slot(other), None);
    }
    assert!(
        s.add_palette(BlockKind::Scenery, spare()).is_err(),
        "a weapon in the scenery palette"
    );
    assert!(
        s.add_palette(BlockKind::NetgameFlags, spare()).is_err(),
        "a block with no palette"
    );
    assert!(
        s.add_palette(
            WEAPONS,
            TagRef {
                group: FourCC(*b"weap"),
                id: id(1)
            }
        )
        .is_err(),
        "not a weapon"
    );
    assert!(
        s.add_palette(
            WEAPONS,
            TagRef {
                group: FourCC(*b"weap"),
                id: id(9)
            }
        )
        .is_err(),
        "not in the map"
    );
    assert_eq!(s.add_palette(WEAPONS, spare()).unwrap(), 1);
    assert!(s.add_palette(WEAPONS, spare()).is_err(), "listed already");
    s.unadd_palette(WEAPONS, spare()).unwrap();
    let source = s.block(WEAPONS).palette[0];
    assert!(
        s.unadd_palette(WEAPONS, source).is_err(),
        "the source's entries stay"
    );
    assert!(!s.is_modified());
}

#[test]
fn a_failed_placement_takes_its_palette_entry_back() {
    let mut s = read(&fixture_with_spare_weapon());
    let mut command = place(&s, [0.0; 3]);
    command.ops.push(Op::Remove {
        block: WEAPONS,
        index: 99,
    });
    assert!(History::default().apply(&mut s, command).is_err());
    assert!(!s.is_modified());
}

/// A netgame item names its collection itself, with no palette: one of its
/// own is a tag to come like any other.
#[test]
fn an_item_that_names_a_tag_to_come_is_left_out_of_play_and_put_back() {
    const ITEMS: BlockKind = BlockKind::NetgameEquipment;
    let src = fixture();
    let mut s = read(&src);
    let was = s.object_tag(ITEMS, 0).unwrap();
    let own = TagRef { group: was.group, id: s.expect_tag(was.group, "items\\own") };
    let mut h = History::default();
    let command = Command {
        label: "only here".into(),
        ops: vec![Op::Set(SetField { block: ITEMS, index: 0, field: "item", value: Value::Tag(own) })],
        merge: None,
    };
    h.apply(&mut s, command).unwrap();
    assert_eq!(s.placed_tags(ITEMS, 0), [own]);
    assert_eq!(s.expected_rows(), [(ITEMS, 0)]);
    assert_eq!(s.left_out_of_play(), [(ITEMS, 0)]);
    assert!(s.changes().level_refusal.is_some_and(|why| why.contains("items\\own")));

    let play = s.playable().unwrap().unwrap();
    assert_eq!(play.block(ITEMS).len(), 0);
    let mut out = Cursor::new(Vec::new());
    crate::save::write_patched(&mut Map::from_reader(Cursor::new(src.clone())).unwrap(), &play, &mut out).unwrap();
    let copy = out.into_inner();
    let doc = s.left_out_doc(&mut read(&copy), "example", &|id| id == own.id).unwrap().unwrap();
    let mut whole = read(&copy);
    let there = whole.expect_tag(was.group, "items\\own");
    whole.load_level(&doc).unwrap();
    assert_eq!(whole.object_tag(ITEMS, 0).unwrap().id, there);

    // The level's own document names it too.
    let doc = s.level_doc("example").unwrap().unwrap();
    let mut again = read(&src);
    again.expect_tag(was.group, "items\\own");
    again.load_level(&doc).unwrap();
    assert_eq!(again.expected_rows(), [(ITEMS, 0)]);
    h.undo(&mut s).unwrap();
    assert!(s.playable().unwrap().is_none() && s.expected_rows().is_empty());
}

/// The palette keeps an entry of a copy that was taken back, since others
/// are named by their place; the document asks no build for its tag.
#[test]
fn a_level_does_not_ask_for_a_tag_to_come_that_nothing_places() {
    let src = fixture_with_spare_weapon();
    let mut s = read(&src);
    let weap = FourCC(*b"weap");
    let [first, last] = ["objects\\test\\first", "objects\\test\\last"].map(|path| s.expect_tag(weap, path));
    let listed = s.block(WEAPONS).palette[0];
    for id in [first, spare().id, last] {
        s.add_palette(WEAPONS, TagRef { group: weap, id }).unwrap();
    }
    s.set(WEAPONS, 0, "palette index", Value::Int(2)).unwrap();
    let doc = s.level_doc("example").unwrap().unwrap();
    let mut again = read(&src);
    again.load_level(&doc).unwrap();
    assert_eq!(again.block(WEAPONS).palette, [listed, listed, spare()]);
    assert_eq!(again.object_tag(WEAPONS, 0), Some(spare()));
}
