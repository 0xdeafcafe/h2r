use super::super::tag_api::set_field;
use super::super::tag_tests::{app as tag_app, weap_id};
use super::super::{Action, App, Doc};
use super::*;
use crate::app::game_setup::{SetupAction, skulls::SkullsEdit};
use scenario_edit::{BlockKind, Command, Value};
use serde_json::json;

fn point(x: f32, turn: f32) -> Point {
    Point { position: [x, 0.0, 0.0], orientation: [0.0, turn, 0.0, 1.0] }
}

/// A placement, a tag, a placement: one list in the order they were made,
/// and a pick in it takes that one and those over it.
#[test]
fn the_maps_steps_are_one_list_and_a_pick_goes_back_to_one_of_them() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ..) = tag_app(dir.path());
    let flag = |x: f32| Command::set(BlockKind::NetgameFlags, 0, "position", Value::Vec3([x, 3.0, 3.0]));
    app.tool = ToolKind::Scenario;
    app.session.apply(flag(10.0)).unwrap();
    let edit = set_field(&app.tags, weap_id(), "speed", &json!(4.0)).unwrap();
    app.dispatch(Action::Tag(edit));
    app.tool = ToolKind::Scenario;
    app.session.apply(Command { label: "rename the flag".into(), ..flag(20.0) }).unwrap();

    let steps = app.doc_steps(Doc::Map, true, 15);
    assert_eq!(steps.len(), 3, "{steps:?}");
    assert_eq!((steps[0].as_str(), steps[2].as_str()), ("rename the flag", "set position"));
    assert!(steps[1].contains("speed"), "{steps:?}");
    assert_eq!(app.doc_steps(Doc::Map, true, 1), steps[..1]);

    let names = app.edit_steps(true, 15);
    assert_eq!(names.len(), 3, "{names:?}");
    app.dispatch(Action::Steps { undo: true, count: names.len() });
    assert!(!app.can_undo(), "{:?}", app.edit_steps(true, 15));
    assert_eq!(app.edit_steps(false, 15), names.iter().rev().cloned().collect::<Vec<_>>(), "Redo has them the other way round");
    app.dispatch(Action::Steps { undo: false, count: 1 });
    assert_eq!(app.edit_steps(true, 15), names[names.len() - 1..]);
}

/// A step made after an undo leaves the undone ones wrong: none is listed.
#[test]
fn redo_lists_no_step_made_wrong_by_a_later_one() {
    let steps = || vec![(3, "c".into()), (9, "i".into()), (7, "g".into())];
    assert_eq!(in_order(steps(), true, 0, 2), ["i", "g"]);
    assert_eq!(in_order(steps(), false, 5, 15), ["g", "i"]);
    assert!(in_order(steps(), false, 9, 15).is_empty());
}

#[test]
fn a_page_that_keeps_its_document_names_what_differs() {
    let mut app = App::new();
    app.open_page("skulls").unwrap();
    for index in [11, 12] {
        app.dispatch(Action::GameSetup(SetupAction::Skulls(SkullsEdit::Switch { index, on: true })));
    }
    app.dispatch(Action::GameSetup(SetupAction::Skulls(SkullsEdit::Name("Hard".into()))));
    let steps = app.edit_steps(true, 15);
    assert_eq!((steps.len(), steps[0].as_str(), steps[2].as_str()), (3, "Change the name", "Turn on Iron"), "{steps:?}");
    // Past the end takes what there is.
    app.dispatch(Action::Steps { undo: true, count: 9 });
    assert!(app.game_setup.skulls.set.on.is_empty() && !app.can_undo());
}

#[test]
fn an_edit_is_named_after_what_differs() {
    let track = [point(0.0, 0.0), point(1.0, 0.0), point(2.0, 0.0)];
    let with = |i: usize, p: Point| {
        let mut to = track;
        to[i] = p;
        to
    };
    assert_eq!(points_change(&track, &with(1, point(5.0, 0.0))), "move point 1");
    assert_eq!(points_change(&track, &with(2, point(2.0, 1.0))), "turn point 2");
    assert_eq!(points_change(&track, &track[..2]), "remove a point");
    assert_eq!(points_change(&track[..1], &track), "add 2 points");

    assert_eq!(text_change("a = 1\nb = 2\n", "a = 1\nb = 3\n"), "change to b = 3");
    assert_eq!(text_change("a = 1\n", "a = 1\n  b = 2\n"), "add b = 2");
    assert_eq!(text_change("a = 1\nb = 2\n", "b = 2\n"), "remove a = 1");

    assert_eq!(spoken("set starting_profile"), "set starting profile");
    assert_eq!(spoken("remove NetgameFlags 4"), "remove netgame flags 4");
    assert_eq!(spoken("Halo2 left alone"), "Halo2 left alone");
}
