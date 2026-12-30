//! The tool in a person's hand: two drags, words, options, one of them kept.
//! Nobody is asked: the options are the stand-in's.

use scenario_edit::geometry::{Bounds, Camera};

use super::pick::Drag;
use super::tests::yard;
use super::work::{Between, Stage, Way};
use super::*;
use crate::api::tour_state::join::{State, set};
use crate::app::Action;
use crate::app::shell_tests::Temp;
use crate::app::world_tool::WorldTool;
use crate::assistant::connect::Links;

/// A drag from above over what is round `x`, `y`.
fn over(x: f32, y: f32) -> Drag {
    let mut camera = Camera::frame(&Bounds { min: [x - 0.5, y - 0.5, 0.0], max: [x + 0.5, y + 0.5, 0.0] });
    camera.pitch = 1.4;
    Drag::new(camera, 1.0, [[0.4, 0.4], [0.6, 0.6]])
}

/// The yard, with the tool in hand and both floors read.
fn hand(name: &str) -> (Temp, App, [u32; 2]) {
    let (t, mut app, ids) = yard(name);
    app.shapes_are_read(&ids).unwrap();
    app.take_world_tool(WorldTool::Join).unwrap();
    app.follow_join();
    (t, app, ids)
}

fn of(app: &App) -> [Option<u32>; 2] {
    [0, 1].map(|n| app.join.work.side(n).and_then(|p| p.side.id))
}

fn both(app: &mut App) {
    app.join_drag(&over(-0.6, 0.0), Way::Fresh).unwrap();
    app.join_drag(&over(8.6, 0.0), Way::Fresh).unwrap();
    app.join_read().unwrap();
}

#[test]
fn two_drags_are_two_sides_and_one_is_redone_without_the_other() {
    let (_t, mut app, [west, east]) = hand("join-hand-drag");
    assert_eq!(app.join_drag(&over(-0.6, 0.0), Way::Fresh), Ok(0));
    assert_eq!((of(&app), app.join.work.next_side()), ([Some(west), None], Some(1)));
    assert_eq!(app.join_drag(&over(8.6, 0.0), Way::Fresh), Ok(1));
    assert_eq!(of(&app), [Some(west), Some(east)]);
    let was = app.join.work.side(1).unwrap().middle;

    assert_eq!(app.join_drag(&over(-0.6, 1.2), Way::Fresh), Ok(0), "the one on the same floor is redone");
    assert!(app.join.work.side(0).unwrap().middle[1] > 0.5);
    assert_eq!(app.join.work.side(1).unwrap().middle, was, "the other stays");

    let had = app.join.work.side(0).unwrap().side.area.points.len();
    assert_eq!(app.join_drag(&over(-0.6, -1.2), Way::Add), Ok(0));
    assert!(app.join.work.side(0).unwrap().side.area.points.len() > had);
    app.join_drag(&over(-0.6, -1.2), Way::Away).unwrap();
    assert!(app.join.work.side(0).unwrap().middle[1] > 0.5, "what was added is taken away again");

    app.join.work.let_go(0);
    assert_eq!(of(&app), [None, Some(east)]);
    assert!(app.join_drag(&over(400.0, 400.0), Way::Fresh).is_err(), "nothing is there");
    assert_eq!(of(&app), [None, Some(east)]);
}

#[test]
fn make_is_off_with_what_is_missing_until_nothing_is() {
    let (_t, mut app, _) = hand("join-hand-off");
    app.assistant_open();
    app.assistant.links = Links::signed_in_stand_in();
    let off = |app: &mut App| app.join_make_off();
    assert_eq!(off(&mut app).unwrap(), "Drag over the first area first");
    app.join_drag(&over(-0.6, 0.0), Way::Fresh).unwrap();
    assert_eq!(off(&mut app).unwrap(), "Drag over the second area first");
    app.join_drag(&over(8.6, 0.0), Way::Fresh).unwrap();
    assert_eq!(off(&mut app).unwrap(), "The two sides are being read");
    app.join_read().unwrap();
    assert!(matches!(app.join.work.between(), Between::Ready(_)));
    assert_eq!(off(&mut app).unwrap(), "Say what goes between them first");
    app.join.work.words = "  ".into();
    assert!(off(&mut app).is_some(), "a space says nothing");
    app.join.work.words = "A plank".into();
    assert_eq!(off(&mut app), None);

    app.assistant.links = Links::posed(&[]);
    assert!(off(&mut app).is_some_and(|why| why.contains("not installed")));
    assert_eq!(app.join_has_anyone(), Some(false));
    assert_eq!(app.join_sides_off(), None, "straight across asks nobody");
    assert!(app.join_run().is_none());
}

#[test]
fn options_go_round_and_one_that_is_kept_is_one_step() {
    let (_t, mut app, _) = hand("join-hand-options");
    app.assistant.links = State::Options.links();
    set(&mut app, State::Options).unwrap();
    let mut seen = Vec::new();
    for _ in 0..5 {
        seen.push(app.join.work.shown());
        app.join_step(1);
    }
    assert_eq!(seen, [1, 2, 3, 0, 1]);
    app.join_step(-1);
    app.join_show(3);
    assert!(!app.join_shown().unwrap().1.ends[1].is_met());
    app.join_fill().unwrap();
    assert!(app.join_shown().unwrap().1.ends[1].is_met(), "Fill takes it on to the edge");

    let stood = app.session.stood().len();
    let id = app.join_keep_shown().unwrap();
    assert_eq!(app.session.stood().len(), stood + 1);
    assert_eq!(app.structure_name(id).unwrap(), "Service walk");
    assert!(app.join_shown().is_none() && of(&app) == [None, None]);
    assert!(app.join_kept(id).unwrap().who.is_some());
    app.dispatch(Action::Undo);
    assert_eq!(app.session.stood().len(), stood, "one Undo takes all of it");
}

#[test]
fn those_that_are_not_in_are_passed_over_and_escape_stops_them() {
    let (_t, mut app, _) = hand("join-hand-making");
    app.assistant.links = State::Making.links();
    set(&mut app, State::Making).unwrap();
    app.join_show(2);
    assert_eq!(app.join.work.shown(), 1, "the third is not in");
    app.join_step(1);
    assert_eq!(app.join.work.shown(), 0);
    app.join_back();
    assert_eq!(app.join_turns()[2..], [Turn::Stopped, Turn::Stopped]);
    assert_eq!(app.join.work.stage(), Stage::Options, "those that are in stay");
    app.join_back();
    assert_eq!(app.join.work.stage(), Stage::Asking);
    assert!(app.join_has_options() && !app.join.work.words.is_empty());
    app.join_options();
    assert!(app.join_shown().is_some());
}

#[test]
fn straight_across_is_shown_and_kept_with_nobody_asked() {
    let (_t, mut app, ids) = hand("join-hand-straight");
    both(&mut app);
    app.join_straight().unwrap();
    assert!(app.join_shown().is_some());
    assert_eq!(app.session.stood().len(), 2, "it is only shown");
    app.join_back();
    assert!(app.join_shown().is_none() && of(&app) == ids.map(Some));
    app.join_straight().unwrap();
    let id = app.join_keep_shown().unwrap();
    assert_eq!(app.join_kept(id).unwrap().who, None);
    app.join_again(id).unwrap();
    assert_eq!(of(&app), ids.map(Some), "its two sides are in hand again");
    app.dispatch(Action::Undo);
    assert_eq!(app.session.stood().len(), 2);
}
