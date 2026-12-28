use ::content::fog_doc::{Shape, by_hours};
use scenario_edit::fixture;
use sky_edit::{Clouds, Kind, Layer};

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

fn here(app: &App) -> Of {
    Line::Place(app.placed_mists()[0].id.clone()).into()
}

fn value(app: &App, name: &str) -> Of {
    Of { value: Some(name.to_owned()), ..here(app) }
}

fn hours(app: &App) -> Vec<f32> {
    app.day_mist(&here(app).line).unwrap().hours(None)
}

fn to(of: Of, from: f32, to: f32) -> Move {
    Move { of, from, to, value: None }
}

#[test]
fn a_closed_row_has_the_keys_of_all_its_values_and_an_open_one_a_row_for_each() {
    let (_t, app) = open("day-rows");
    let mut view = View::default();
    let rows = app.day_rows(&view);
    let row = rows.iter().find(|row| row.of == here(&app)).unwrap();
    assert_eq!((row.hours.as_slice(), row.open), ([6.0, 12.0, 18.0, 20.0].as_slice(), Some(false)));
    assert_eq!((row.line.len(), row.washes.len()), (97, 97));
    assert!((row.share_at(12.0).unwrap() - 0.2).abs() < 1e-3);
    assert!(row.share_at(13.0).unwrap() > 0.2);
    view.open.insert(here(&app).line);
    let open = app.day_rows(&view);
    assert_eq!(open.len(), rows.len() + 5);
    let of = |name: &str| open.iter().find(|row| row.of == value(&app, name)).unwrap();
    assert_eq!((of("ceiling").hours.as_slice(), of("amount").hours.as_slice()), ([6.0, 18.0].as_slice(), [6.0, 12.0, 20.0].as_slice()));
    assert!(of("floor").hours.is_empty() && of("colour").line.is_empty() && of("colour").washes.len() == 97);
    let ceiling = of("ceiling");
    assert!(ceiling.ends[0] < 1.0 && ceiling.ends[1] > 2.0, "there is room to drag it further");
    assert!((ceiling.value(ceiling.share_at(6.0).unwrap()) - 2.0).abs() < 1e-3);
}

#[test]
fn a_moved_key_takes_all_that_is_kept_at_its_hour_along() {
    let (_t, mut app) = open("day-move");
    let row = here(&app);
    // Each frame is made from what was there when it was taken.
    for (hour, done) in [(7.0, false), (13.0, false), (9.0, true)] {
        app.day_move(&[to(row.clone(), 6.0, hour)], done).unwrap();
    }
    assert_eq!(hours(&app), [9.0, 12.0, 18.0, 20.0]);
    let place = &app.placed_mists()[0];
    assert!((day::at(&place.amount, 9.0) - 1.0).abs() < 1e-3 && (day::at(&place.ceiling, 9.0) - 2.0).abs() < 1e-3);
    app.dispatch(Action::Undo);
    assert_eq!(hours(&app), [6.0, 12.0, 18.0, 20.0], "a drag is one step");
}

#[test]
fn a_key_of_one_value_leaves_the_others_where_they_are() {
    let (_t, mut app) = open("day-one");
    let ceiling = value(&app, "ceiling");
    app.day_move(&[Move { value: Some(3.0), ..to(ceiling.clone(), 6.0, 8.0) }], true).unwrap();
    let place = app.placed_mists()[0].clone();
    assert!((day::at(&place.ceiling, 8.0) - 3.0).abs() < 1e-3);
    assert!(day::key_at(&place.amount, 6.0).is_some() && day::key_at(&place.amount, 8.0).is_none());
    app.day_key(&value(&app, "sight"), 3.0).unwrap();
    let place = &app.placed_mists()[0];
    assert!(place.sight.is_keyed() && !place.colour.is_keyed() && day::key_at(&place.amount, 3.0).is_none());
    app.day_unkey(&[(ceiling, 8.0)]).unwrap();
    assert_eq!(app.day_mist(&here(&app).line).unwrap().hours(Some("ceiling")), [18.0]);
}

#[test]
fn a_key_on_another_takes_its_place_and_one_moved_up_is_more_mist() {
    let (_t, app) = open("day-over");
    let kept = app.day_mist(&here(&app).line).unwrap();
    assert_eq!(kept.moved(&[to(here(&app), 6.0, 12.0)]).unwrap().hours(None), [12.0, 18.0, 20.0]);
    let raise = |at: f32, up: f32| Move { value: Some(up), ..to(here(&app), at, at) };
    let Some(Kept::Place(up)) = kept.moved(&[raise(12.0, 0.6), raise(18.0, 0.1)]) else { panic!("it is a mist") };
    assert!((day::at(&up.amount, 12.0) - 0.6).abs() < 1e-3);
    assert_eq!(up.amount.curve().unwrap().keys().len(), 3, "a key of the ceiling alone has no amount");
}

#[test]
fn delete_is_the_picked_keys_before_it_is_the_mist() {
    let (_t, mut app) = open("day-delete");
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
    let (_t, mut app) = open("day-step");
    environment::set_hour(&mut app, 21.7).unwrap();
    app.day_step(1.0).unwrap();
    assert!((app.fog_hour() - 22.0).abs() < 1e-3);
    environment::set_hour(&mut app, 23.8).unwrap();
    app.day_step(1.0).unwrap();
    assert!(app.fog_hour() < 1e-3, "after the last quarter is the first");
    assert_eq!(app.day_key(&Line::Air.into(), 3.0), Err(STANDS.into()));
    app.day_key(&here(&app), 3.0).unwrap();
    assert_eq!(hours(&app)[0], 3.0);
}

#[test]
fn the_parts_of_a_sky_are_the_horizon_what_is_in_it_and_what_else_has_keys() {
    let clouds = |id: &str| Layer::new(id, Kind::Clouds(Clouds::default()));
    let mut sky = Sky { layers: vec![clouds("far"), clouds("near")], ..Sky::default() };
    for (name, hour) in [("near.tint", 6.0), ("near.strength", 6.01), ("near.tint", 18.0), ("sun.strength", 12.0)] {
        let op = sky.flip_key(name, hour).unwrap();
        sky.apply(&op).unwrap();
    }
    let part = |row: &DayRow| if let Line::Sky(part) = &row.of.line { part.clone() } else { panic!("{row:?}") };
    let days = Days::of(&sky, COLOURS);
    let mut view = View { sky: true, ..View::default() };
    let rows = days.sky(&sky, &view, None);
    assert_eq!(rows.iter().map(part).collect::<Vec<_>>(), ["sky", "sun", "light", "wind", "near", "far"]);
    assert!([0, 1, 4, 5].iter().all(|&n: &usize| rows[n].washes.len() == 25), "each has its colour all day");
    assert_eq!(rows[4].hours.len(), 2, "keys at one hour are one");
    assert_eq!(first(&sky, "far"), ["far.strength", "far.tint"], "a first key is on what is seen of it");
    assert_eq!(first(&sky, "near"), ["near.strength", "near.tint"], "another is on what has them");
    assert_eq!(days.sky(&sky, &view, Some("sun")).len(), 5, "the air has a row of its own");

    view.open.insert(Line::Sky("near".into()));
    let rows = days.sky(&sky, &view, None);
    let tint = rows.iter().find(|row| row.of.value.as_deref() == Some("tint")).unwrap();
    assert_eq!((tint.hours.as_slice(), tint.washes.len(), tint.line.len()), ([6.0, 18.0].as_slice(), 25, 0));
    view.all = true;
    assert!(days.sky(&sky, &view, None).iter().any(|row| row.of == Line::Sky("wind".into()).into()));
}
