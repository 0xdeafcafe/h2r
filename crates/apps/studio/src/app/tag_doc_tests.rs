//! The form's block commands and the bring-in, on the invented weapon of
//! `app/tag_tests.rs`: two parts (the kit with value 7; none with 9) in a
//! block with room for two.
use super::*;
use crate::app::{Action, App, tag_api, tag_tests};
use serde_json::{Value, json};

struct Temp(std::path::PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir()
            .join(format!("h2studio-form-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn block(app: &mut App, op: BlockOp) -> Result<(), String> {
    let action = tag_api::block(&app.tags, tag_tests::weap_id(), "parts", op)?;
    app.dispatch(Action::Tag(action));
    Ok(())
}

fn values(app: &App) -> Vec<Value> {
    let fields = tag_api::read_tag(&app.tags, tag_tests::weap_id()).unwrap()["fields"].clone();
    fields["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["value"].clone())
        .collect()
}

/// Insert puts a blank element at the index and moves the rest up;
/// the count is a place too (an append); past it there is none.
#[test]
fn insert_puts_a_blank_element_at_the_index() {
    let t = Temp::new("insert");
    let (mut app, ..) = tag_tests::app(&t.0);
    // Full: no room to insert.
    assert_eq!(block(&mut app, BlockOp::Insert(0)), Err(GROWTH_REFUSAL.into()));
    block(&mut app, BlockOp::Remove(1)).unwrap();
    assert_eq!(values(&app), [json!(7)]);
    assert_eq!(block(&mut app, BlockOp::Insert(2)), Err("no such element".into()));
    block(&mut app, BlockOp::Insert(0)).unwrap();
    assert_eq!(values(&app), [json!(0), json!(7)]);
    let fields = tag_api::read_tag(&app.tags, tag_tests::weap_id()).unwrap()["fields"].clone();
    assert_eq!(fields["parts"][0]["item"], json!(null), "a blank reference names no tag");
    // One undo step: the element is gone and the kit is first again.
    app.dispatch(Action::Undo);
    assert_eq!(values(&app), [json!(7)]);
    block(&mut app, BlockOp::Insert(1)).unwrap();
    assert_eq!(values(&app), [json!(7), json!(0)], "the count appends");
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(values(&app), [json!(7), json!(9)]);
    assert!(app.tags.patches().is_empty(), "{:x?}", app.tags.patches());
}

/// A full block grows for an insert while growth is allowed, the new
/// element in its place among the copied ones.
#[test]
fn insert_grows_a_full_block_when_allowed() {
    let t = Temp::new("insert-grow");
    let (mut app, ..) =
        tag_tests::app_with_registry(&t.0, tag_tests::map_at_end(), tag_tests::registry());
    app.dispatch(Action::SetAllowGrowth(true));
    block(&mut app, BlockOp::Insert(1)).unwrap();
    assert_eq!(values(&app), [json!(7), json!(0), json!(9)]);
    assert_eq!(app.tags.capacity(tag_tests::weap_id(), tag_tests::WEAP + 8), 4);
    app.dispatch(Action::Undo);
    assert_eq!(values(&app), [json!(7), json!(9)]);
}

/// Delete all empties the list in one undo step and keeps its room;
/// an empty list has nothing to delete.
#[test]
fn delete_all_empties_the_list_and_keeps_its_room() {
    let t = Temp::new("clear");
    let (mut app, ..) = tag_tests::app(&t.0);
    let weap = tag_tests::weap_id();
    block(&mut app, BlockOp::Clear).unwrap();
    assert!(values(&app).is_empty());
    assert_eq!(app.tags.capacity(weap, tag_tests::WEAP + 8), 2);
    assert_eq!(block(&mut app, BlockOp::Clear), Err(ALREADY_EMPTY.into()));
    // The room the source had takes two new elements, not a third.
    block(&mut app, BlockOp::Add).unwrap();
    block(&mut app, BlockOp::Add).unwrap();
    assert_eq!(values(&app), [json!(0), json!(0)]);
    assert_eq!(block(&mut app, BlockOp::Add), Err(GROWTH_REFUSAL.into()));
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert!(values(&app).is_empty());
    app.dispatch(Action::Undo);
    assert_eq!(values(&app), [json!(7), json!(9)], "one step brings both back");
    assert!(app.tags.patches().is_empty(), "{:x?}", app.tags.patches());
}

/// The first edit of a disc tag brings it into the project, a field
/// write or a block command alike; an undo to the disc's bytes takes
/// it out, and a redo brings it back. Other tags stay the disc's.
#[test]
fn the_first_edit_brings_a_disc_tag_into_the_project() {
    let t = Temp::new("bring-in");
    let (mut app, ..) = tag_tests::app(&t.0);
    let weap = tag_tests::weap_id();
    let kit = scenario_edit::fixture::id(3);
    assert!(!app.tags.in_project(weap), "as the disc ships it");
    let set = tag_api::set_field(&app.tags, weap, "speed", &json!(4.0)).unwrap();
    app.dispatch(Action::Tag(set));
    assert!(app.tags.in_project(weap));
    assert!(!app.tags.in_project(kit), "an untouched tag stays the disc's");
    app.dispatch(Action::Undo);
    assert!(!app.tags.in_project(weap), "back to the disc's bytes");
    app.dispatch(Action::Redo);
    assert!(app.tags.in_project(weap));
    app.dispatch(Action::Undo);
    block(&mut app, BlockOp::Remove(0)).unwrap();
    assert!(app.tags.in_project(weap), "a block command brings it in too");
}

/// Reset to file value and the changed mark follow each element across
/// a removal, an insert and their undo and redo: an element that moved
/// to another slot keeps its own file value, and a new element has
/// none.
#[test]
fn reset_and_the_changed_mark_follow_the_element_across_list_edits() {
    let t = Temp::new("reset-identity");
    let (mut app, ..) = tag_tests::app(&t.0);
    let weap = tag_tests::weap_id();
    let reset = |app: &App, path: &str| tag_api::reset(&app.tags, weap, path);
    let set = |app: &mut App, path: &str, v: i64| {
        let a = tag_api::set_field(&app.tags, weap, path, &json!(v)).unwrap();
        app.dispatch(Action::Tag(a));
        app.dispatch(Action::Tag(TagAction::Seal));
    };
    assert_eq!(values(&app), [json!(7), json!(9)]);
    // A (7) goes; B (9) moves into its slot with its own file value.
    block(&mut app, BlockOp::Remove(0)).unwrap();
    assert_eq!(values(&app), [json!(9)]);
    assert_eq!(reset(&app, "parts[0].value"), Ok(None), "B is as the file has it");
    assert_eq!(crate::fields::row::unsaved(&app.tags, weap), Some(1), "only the count changed");
    set(&mut app, "parts[0].value", 5);
    let back = reset(&app, "parts[0].value").unwrap().expect("B changed");
    app.dispatch(Action::Tag(back));
    assert_eq!(values(&app), [json!(9)], "B's own value, not A's");
    // A blank element before B: B moves up, the new one has no file value.
    block(&mut app, BlockOp::Insert(0)).unwrap();
    assert_eq!(values(&app), [json!(0), json!(9)]);
    assert_eq!(reset(&app, "parts[0].value"), Err(NEW_ELEMENT.into()));
    assert_eq!(reset(&app, "parts[1].value"), Ok(None));
    // Undo the insert, the reset, the set and the removal: each element
    // is back where the file has it.
    for _ in 0..4 {
        app.dispatch(Action::Undo);
    }
    assert_eq!(values(&app), [json!(7), json!(9)]);
    assert_eq!(reset(&app, "parts[0].value"), Ok(None));
    assert_eq!(reset(&app, "parts[1].value"), Ok(None));
    // Redo the removal: B is in slot 0 again with its own file value.
    app.dispatch(Action::Redo);
    assert_eq!(values(&app), [json!(9)]);
    set(&mut app, "parts[0].value", 3);
    let back = reset(&app, "parts[0].value").unwrap().expect("B changed");
    app.dispatch(Action::Tag(back));
    assert_eq!(values(&app), [json!(9)]);
}
