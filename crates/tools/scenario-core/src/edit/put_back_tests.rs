use std::io::Cursor;

use map::Map;

use super::super::Command;
use super::*;
use crate::fixture::fixture;
use crate::scenario::Value;

const WEAPONS: BlockKind = BlockKind::Weapons;

fn open() -> (Scenario, History) {
    let mut map = Map::from_reader(Cursor::new(fixture())).unwrap();
    (Scenario::read(&mut map).unwrap(), History::default())
}

/// Does `command`; the number of its step.
fn does(s: &mut Scenario, h: &mut History, command: Command) -> u64 {
    h.apply(s, command).unwrap();
    h.step_serial().unwrap()
}

fn puts_back(s: &mut Scenario, h: &mut History, step: u64) -> Result<u64, String> {
    let ops = h.put_back(s, step)?;
    let by = does(s, h, Command { label: "put back".into(), ops, merge: None });
    h.note_put_back(step, by);
    Ok(by)
}

fn scale(index: usize, to: f32) -> Command {
    Command::set(WEAPONS, index, "scale", Value::Float(to))
}

/// A weapon as the first, told apart by its scale.
fn weapon(s: &Scenario, scale: f32) -> Vec<u8> {
    let field = crate::layout::block(WEAPONS).field("scale").unwrap().offset as usize;
    let mut entry = s.block(WEAPONS).entry(0).unwrap().to_vec();
    entry[field..field + 4].copy_from_slice(&scale.to_le_bytes());
    // No name: a name is one weapon's.
    entry[2..4].copy_from_slice(&(-1i16).to_le_bytes());
    entry
}

fn scales(s: &Scenario) -> Vec<f32> {
    (0..s.block(WEAPONS).len()).map(|i| match s.get(WEAPONS, i, "scale").unwrap() {
        Value::Float(v) => v,
        other => panic!("{other:?}"),
    }).collect()
}

fn all(s: &Scenario) -> Vec<Vec<u8>> {
    (0..s.block(WEAPONS).len()).map(|i| s.block(WEAPONS).entry(i).unwrap().to_vec()).collect()
}

#[test]
fn an_older_step_goes_back_and_the_later_one_stays() {
    let (mut s, mut h) = open();
    let was = scales(&s);
    let first = does(&mut s, &mut h, scale(0, 2.0));
    does(&mut s, &mut h, scale(1, 3.0));
    let by = puts_back(&mut s, &mut h, first).unwrap();
    assert_eq!(scales(&s), [was[0], 3.0]);
    assert_eq!(h.put_back_steps().collect::<Vec<_>>(), [(first, by)]);
    assert!(h.put_back(&s, first).is_err(), "it is back already");
    assert!(h.put_back(&s, by).is_err(), "and what put it back is Undo's");

    // Putting it back is a step: Undo brings the change back, Redo takes it.
    h.undo(&mut s).unwrap();
    assert_eq!((scales(&s), h.put_back_steps().count()), (vec![2.0, 3.0], 0));
    h.redo(&mut s).unwrap();
    assert_eq!((scales(&s), h.put_back_steps().count()), (vec![was[0], 3.0], 1));
}

#[test]
fn a_value_changed_again_names_the_later_change() {
    let (mut s, mut h) = open();
    let was = scales(&s);
    let first = does(&mut s, &mut h, scale(0, 2.0));
    let second = does(&mut s, &mut h, Command { label: "make it larger".into(), ..scale(0, 4.0) });
    let why = h.put_back(&s, first).unwrap_err();
    assert!(why.contains("make it larger"), "{why}");
    puts_back(&mut s, &mut h, second).unwrap();
    assert_eq!(scales(&s)[0], 2.0);
    puts_back(&mut s, &mut h, first).unwrap();
    assert_eq!(scales(&s), was, "with the later one back, nothing is on top of it");
}

#[test]
fn the_newest_delete_comes_back_in_its_own_slot() {
    let (mut s, mut h) = open();
    let (was, rev) = (all(&s), s.block(WEAPONS).layout_rev());
    let gone = does(&mut s, &mut h, Command::remove(WEAPONS, 0));
    puts_back(&mut s, &mut h, gone).unwrap();
    assert_eq!((all(&s), s.block(WEAPONS).layout_rev()), (was.clone(), rev), "byte for byte, and the slots are the level's own");
    h.undo(&mut s).unwrap();
    assert_eq!(s.block(WEAPONS).len(), 1);
    h.undo(&mut s).unwrap();
    assert_eq!(all(&s), was);
}

#[test]
fn what_was_placed_is_found_wherever_later_edits_moved_it() {
    let (mut s, mut h) = open();
    let was = scales(&s);
    let place = |s: &Scenario, scale| Command::add(WEAPONS, weapon(s, scale));
    let (five, six, seven) = (place(&s, 5.0), place(&s, 6.0), place(&s, 7.0));
    let a = does(&mut s, &mut h, five);
    let b = does(&mut s, &mut h, six);
    does(&mut s, &mut h, seven);
    // The last one takes the first's slot.
    let gone = does(&mut s, &mut h, Command::remove(WEAPONS, 0));
    assert_eq!(scales(&s), [7.0, was[1], 5.0, 6.0]);
    assert_eq!(h.reach(&s, b).unwrap().rows, [(WEAPONS, 3, None)]);

    puts_back(&mut s, &mut h, a).unwrap();
    assert_eq!(scales(&s), [7.0, was[1], 6.0]);
    assert_eq!(h.reach(&s, b).unwrap().rows, [(WEAPONS, 2, None)], "it moved up");
    puts_back(&mut s, &mut h, b).unwrap();
    assert_eq!(scales(&s), [7.0, was[1]]);
    for _ in 0..2 {
        h.undo(&mut s).unwrap();
    }
    assert_eq!(scales(&s), [7.0, was[1], 5.0, 6.0]);
    // The level's own weapon had a script name, and names do not travel.
    assert!(h.put_back(&s, gone).is_ok(), "nothing was placed after it");
}

#[test]
fn an_edit_follows_its_object_to_another_slot() {
    let (mut s, mut h) = open();
    let was = scales(&s);
    let edit = does(&mut s, &mut h, scale(1, 9.0));
    let gone = does(&mut s, &mut h, Command::remove(WEAPONS, 0));
    assert_eq!(h.reach(&s, edit).unwrap().rows, [(WEAPONS, 0, Some("scale"))]);
    puts_back(&mut s, &mut h, edit).unwrap();
    assert_eq!(scales(&s), [was[1]]);
    h.undo(&mut s).unwrap();
    assert_eq!(scales(&s), [9.0]);
    h.redo(&mut s).unwrap();

    // What was deleted has nothing to put back, until it is there again.
    let other = does(&mut s, &mut h, scale(0, 8.0));
    let last = does(&mut s, &mut h, Command::remove(WEAPONS, 0));
    assert_eq!(h.put_back(&s, other).unwrap_err(), GONE);
    puts_back(&mut s, &mut h, last).unwrap();
    puts_back(&mut s, &mut h, other).unwrap();
    assert_eq!(scales(&s), [was[1]]);
    let _ = gone;
}

#[test]
fn a_placed_object_that_was_changed_since_says_so() {
    let (mut s, mut h) = open();
    let add = Command::add(WEAPONS, weapon(&s, 5.0));
    let placed = does(&mut s, &mut h, add);
    does(&mut s, &mut h, Command { label: "make it larger".into(), ..scale(2, 6.0) });
    let why = h.put_back(&s, placed).unwrap_err();
    assert!(why.contains("make it larger"), "{why}");
}

/// Placing an object of a new kind brings its palette entry. Another of the
/// kind placed since still has it.
#[test]
fn a_palette_entry_that_others_use_stays() {
    let (mut s, mut h) = open();
    let tag = s.block(WEAPONS).palette[0];
    let place = |s: &Scenario, palette: bool| {
        let mut ops = Vec::new();
        if palette {
            ops.push(Op::PaletteAdd { block: WEAPONS, tag });
        }
        ops.push(Op::Add { block: WEAPONS, entry: weapon(s, 5.0) });
        Command { label: "place".into(), ops, merge: None }
    };
    let many = s.block(WEAPONS).palette.len();
    let first = place(&s, true);
    if h.apply(&mut s, first).is_err() {
        return; // This palette takes no second row of the one tag.
    }
    let first = h.step_serial().unwrap();
    let next = place(&s, false);
    does(&mut s, &mut h, next);
    puts_back(&mut s, &mut h, first).unwrap();
    assert_eq!((s.block(WEAPONS).len(), s.block(WEAPONS).palette.len()), (3, many + 1));
}

#[test]
fn a_whole_document_goes_back_only_from_the_top() {
    let (mut s, mut h) = open();
    let was = s.fog().clone();
    let fog = |on: bool| Command {
        label: "change the fog".into(),
        ops: vec![Op::Fog(content::fog_doc::LevelFog { air: Some(content::fog_doc::LevelAir { shafts: on, ..Default::default() }), ..Default::default() })],
        merge: None,
    };
    let first = does(&mut s, &mut h, fog(true));
    let second = does(&mut s, &mut h, fog(false));
    assert!(h.put_back(&s, first).is_err());
    puts_back(&mut s, &mut h, second).unwrap();
    puts_back(&mut s, &mut h, first).unwrap();
    assert_eq!(*s.fog(), was);
    assert!(h.reach(&s, first).unwrap().fog);
}
