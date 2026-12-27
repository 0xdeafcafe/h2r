use ::content::fog_doc::{Shape, by_hours};
use scenario_edit::fixture;

use super::super::Action;
use super::super::level_file::tests::Temp;
use super::super::mist_places::FogAction;
use super::super::mist_places::tests::pit;
use super::super::shortcuts::Command;
use super::super::world_tool::WorldTool;
use super::*;

fn open(name: &str) -> (Temp, App) {
    let t = Temp::with(name, &fixture::fixture_with_spare(*b"DECR"));
    let mut app = t.open();
    pit(&mut app);
    app.take_world_tool(WorldTool::Fog).unwrap();
    app.mist_new(Shape::Rectangle { at: [0.0; 2], size: [4.0; 2], turn: 0.0 }, 0.0).unwrap();
    let mut place = app.placed_mist().unwrap().clone();
    place.amount = by_hours(&[(6.0, 1.0), (12.0, 0.2), (20.0, 0.8)]);
    place.ceiling = by_hours(&[(6.0, 2.0), (18.0, 1.0)]);
    app.mist_put(place).unwrap();
    app.fog_let_go();
    (t, app)
}

fn here(app: &App) -> Line {
    Line::Place(app.placed_mists()[0].id.clone())
}

fn hours(app: &App) -> Vec<f64> {
    app.fog_day_kept(&here(app)).unwrap().hours()
}

fn to(from: f64, to: f32) -> Move {
    Move { from, to, amount: None }
}

#[test]
fn a_row_has_the_keys_of_all_its_values_and_its_line() {
    let (_t, app) = open("fog-day-rows");
    let rows = app.fog_day_rows();
    let row = rows.iter().find(|row| row.line == here(&app)).unwrap();
    assert_eq!(row.hours, [6.0, 12.0, 18.0, 20.0]);
    assert_eq!((row.amounts.len(), row.colours.len()), (97, 97));
    assert!((row.amount_at(12.0).unwrap() - 0.2).abs() < 1e-3);
    assert!(row.amount_at(13.0).unwrap() > 0.2);
}

#[test]
fn a_moved_key_takes_all_that_is_kept_at_its_hour_along() {
    let (_t, mut app) = open("fog-day-move");
    let kept = app.fog_day_kept(&here(&app)).unwrap();
    // Each frame is made from what was there when it was taken.
    for hour in [7.0, 13.0, 9.0] {
        app.fog_day_put(vec![kept.moved(&[to(6.0, hour)]).unwrap()]).unwrap();
    }
    app.fog_let_go();
    assert_eq!(hours(&app), [9.0, 12.0, 18.0, 20.0]);
    let place = &app.placed_mists()[0];
    assert!((day::at(&place.amount, 9.0) - 1.0).abs() < 1e-3 && (day::at(&place.ceiling, 9.0) - 2.0).abs() < 1e-3);
    app.dispatch(Action::Undo);
    assert_eq!(hours(&app), [6.0, 12.0, 18.0, 20.0], "a drag is one step");
}

#[test]
fn a_key_on_another_takes_its_place_and_one_moved_up_is_more_mist() {
    let (_t, app) = open("fog-day-over");
    let kept = app.fog_day_kept(&here(&app)).unwrap();
    assert_eq!(kept.moved(&[to(6.0, 12.0)]).unwrap().hours(), [12.0, 18.0, 20.0]);
    let up = kept.moved(&[Move { from: 12.0, to: 12.0, amount: Some(0.6) }, Move { from: 18.0, to: 18.0, amount: Some(0.1) }]);
    let Some(Kept::Place(up)) = up else { panic!("it is a mist") };
    assert!((day::at(&up.amount, 12.0) - 0.6).abs() < 1e-3);
    assert_eq!(up.amount.curve().unwrap().keys().len(), 3, "a key of the ceiling alone has no amount");
}

#[test]
fn delete_is_the_picked_keys_before_it_is_the_mist() {
    let (_t, mut app) = open("fog-day-delete");
    app.fog.placing.keys = vec![(here(&app), 6.0), (here(&app), 18.0)];
    assert_eq!(app.fog_key(Command::Delete, || None), Some(FogAction::Remove));
    app.fog_act(&FogAction::Remove).unwrap();
    assert_eq!((app.placed_mists().len(), hours(&app)), (1, vec![12.0, 20.0]));
    assert!(!app.placed_mists()[0].ceiling.is_keyed(), "without its last key it is the same all day");
    app.dispatch(Action::Undo);
    assert_eq!(hours(&app).len(), 4);
}

#[test]
fn the_day_goes_by_quarters_and_the_air_of_the_disc_has_no_keys() {
    let (_t, mut app) = open("fog-day-step");
    environment::set_hour(&mut app, 21.7).unwrap();
    app.fog_day_step(1.0).unwrap();
    assert!((app.fog_hour() - 22.0).abs() < 1e-3);
    environment::set_hour(&mut app, 23.8).unwrap();
    app.fog_day_step(1.0).unwrap();
    assert!(app.fog_hour() < 1e-3, "after the last quarter is the first");
    assert_eq!(app.fog_day_key(&Line::Air, 3.0), Err(STANDS.into()));
    app.fog_day_key(&here(&app), 3.0).unwrap();
    assert_eq!(hours(&app)[0], 3.0);
}
