//! The map's one timeline, on the invented map and tag layout of
//! `app/tag_tests.rs`.
use super::super::tag_api::{read_tag, set_field};
use super::super::tag_tests::{app as tag_app, map, weap_id};
use super::super::{Action, App, Doc, TagAction, ToolKind};
use scenario_edit::{BlockKind, Command, Value};
use serde_json::{Value as Json, json};
use std::path::PathBuf;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-{tag}-{}", std::process::id()));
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

fn set_speed(app: &mut App, speed: f32) {
    let edit = set_field(&app.tags, weap_id(), "speed", &json!(speed)).unwrap();
    app.dispatch(Action::Tag(edit));
}

fn speed(app: &App) -> Json {
    read_tag(&app.tags, weap_id()).unwrap()["fields"]["speed"].clone()
}

fn flag(x: f32) -> Command {
    Command::set(BlockKind::NetgameFlags, 0, "position", Value::Vec3([x, 3.0, 3.0]))
}

fn flag_x(app: &App) -> f32 {
    app.session
        .scenario()
        .unwrap()
        .get(BlockKind::NetgameFlags, 0, "position")
        .unwrap()
        .as_vec3()
        .unwrap()[0]
}

#[test]
fn placements_and_tag_edits_undo_and_redo_in_the_order_made() {
    let t = Temp::new("map-undo-order");
    let (mut app, ..) = tag_app(&t.0);
    let was = flag_x(&app);
    app.session.apply(flag(10.0)).unwrap();
    set_speed(&mut app, 4.0);
    app.session.apply(flag(20.0)).unwrap();
    assert_eq!(app.doc_can(Doc::Map), (true, false));

    // Either tool, and the map's document, step the one timeline.
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(4.0)));
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(2.5)));
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (was, json!(2.5)));
    assert_eq!(app.doc_can(Doc::Map), (false, true));

    app.dispatch(Action::RedoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(2.5)));
    app.dispatch(Action::RedoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(4.0)));
    app.dispatch(Action::RedoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (20.0, json!(4.0)));
    assert_eq!(app.doc_can(Doc::Map), (true, false));
}

#[test]
fn a_step_made_after_an_undo_leaves_older_undone_steps_behind() {
    let t = Temp::new("map-undo-newer");
    let (mut app, ..) = tag_app(&t.0);
    set_speed(&mut app, 4.0);
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!(app.doc_can(Doc::Map), (false, true));
    app.session.apply(flag(10.0)).unwrap();
    assert_eq!(app.doc_can(Doc::Map), (true, false));
    app.dispatch(Action::RedoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(2.5)));
    // The tag's own tab still has its step.
    assert_eq!(app.doc_can(Doc::Tag(weap_id())), (false, true));
}

#[test]
fn a_browsed_maps_draft_keeps_its_own_stack() {
    let t = Temp::new("map-undo-browse");
    let (mut app, ..) = tag_app(&t.0);
    std::fs::write(t.0.join("shared.map"), map()).unwrap();
    app.session.apply(flag(10.0)).unwrap();
    app.inline(|app| app.dispatch(Action::BrowseTags(Some("shared".into()))));
    assert_eq!(app.browsing(), Some("shared"));
    app.dispatch(Action::Tag(TagAction::Select(weap_id())));
    let edit = set_field(app.shown_tags(), weap_id(), "speed", &json!(1.0)).unwrap();
    app.dispatch(Action::Tag(edit));
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    let shown = read_tag(app.shown_tags(), weap_id()).unwrap();
    assert_eq!(shown["fields"]["speed"], json!(2.5));
    // With the draft's steps gone, the open map's are not taken for it.
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    assert_eq!(flag_x(&app), 10.0);
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_ne!(flag_x(&app), 10.0);
}

#[test]
fn a_tag_edit_ends_a_drag() {
    let t = Temp::new("map-undo-drag");
    let (mut app, ..) = tag_app(&t.0);
    let was = flag_x(&app);
    app.session.apply(flag(10.0).merging(7)).unwrap();
    app.session.apply(flag(11.0).merging(7)).unwrap();
    set_speed(&mut app, 4.0);
    app.session.apply(flag(12.0).merging(7)).unwrap();
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (11.0, json!(4.0)));
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (was, json!(2.5)));
}
