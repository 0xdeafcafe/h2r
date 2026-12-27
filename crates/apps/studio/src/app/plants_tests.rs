use scenario_edit::fixture;

use super::super::Action;
use super::super::interact::asset_    let id = format!("tag:{REEDS}");
    assert!(app.palettes.shelf().recent.contains(&id), "it is one of the last things laid: {:?}", app.palettes.shelf().recent);;
use super::super::level_file::tests::{Temp, said};
use super::*;
use crate::app::terrain::coat::usual_room;

/// The invented level's one decorator set.
const REEDS: &str = r"DECR:objects\test\kit";

fn open(name: &str) -> (Temp, App) {
    let t = Temp::with(name, &fixture::fixture_with_spare(*b"DECR"));
    let app = t.open();
    (t, app)
}

fn reeds(app: &mut App) -> Item {
    app.sync_tags();
    let id = asset_tag(&app.tags, REEDS).unwrap().id;
    app.brush_item(id).unwrap()
}

fn at(x: f32) -> Point {
    Point { at: [x, 0.0, 0.0], ypr: [1.0, 0.0, 0.0], scale: 1.0, normal: [0.0, 0.0, 1.0] }
}

/// Lays reeds at each of `xs`, as one stroke does.
fn lay(app: &mut App, xs: &[f32]) {
    let item = reeds(app);
    let points: Vec<Point> = xs.iter().map(|x| at(*x)).collect();
    let placed = app.brush_commit(&[item], &points, &vec![0; xs.len()]).unwrap();
    assert!(placed.is_empty(), "a plant is an entry of no block");
}

fn count(app: &App) -> usize {
    app.session.plants().unwrap().count()
}

fn around(x: f32, radius: f32) -> Region {
    Region::Circle { center: [x, 0.0, 0.0], radius, height: 2.0 }
}

#[test]
fn plants_are_laid_and_taken_off_as_undo_steps() {
    let (_t, mut app) = open("plants-steps");
    lay(&mut app, &[0.0, 1.0, 8.0]);
    let laid = app.session.plants().unwrap().clone();
    assert_eq!((laid.0.len(), laid.0[0].set.as_str(), laid.count()), (1, REEDS, 3));
    assert!(laid.0[0].plants.iter().all(|p| p.up == [0.0, 0.0, 1.0] && p.turn == 1.0));
    assert!(said(&app).contains("scattered 3 plants"), "{}", said(&app));
    let recent = &app.palettes.shelf().recent;
    assert!(recent.contains(&format!("tag:{REEDS}")), "it is one of the last things laid: {recent:?}");

    assert_eq!(app.plants_take(&around(0.0, 2.0), Some("DECR:other")), Ok(0));
    assert_eq!(app.plants_take(&around(0.0, 2.0), Some(REEDS)), Ok(2));
    assert_eq!(count(&app), 1);
    app.dispatch(Action::Undo);
    assert_eq!(app.session.plants(), Some(&laid));
    app.dispatch(Action::Undo);
    assert_eq!(count(&app), 0);
}

#[test]
fn plants_are_saved_in_the_package_and_open_again() {
    let (t, mut app) = open("plants-round");
    lay(&mut app, &[0.0, 1.0]);
    assert!(app.is_dirty());
    app.dispatch(Action::Save);
    assert!(said(&app).contains("2 plants in mine"), "{}", said(&app));
    assert!(!app.is_dirty());
    let file = t.package("mine").join(plants_doc::file("example"));
    assert!(file.is_file());
    let laid = app.session.plants().unwrap().clone();

    let mut again = t.open();
    assert_eq!(again.session.plants(), Some(&laid));
    assert_eq!(again.level_file.plants.package.as_deref(), Some("mine"));
    assert!(!again.is_dirty(), "what was opened is saved");

    // With the last one gone, so is the document.
    assert_eq!(again.plants_take(&around(0.0, 5.0), None), Ok(2));
    again.dispatch(Action::Save);
    assert!(!again.is_dirty(), "{}", said(&again));
    assert!(!file.exists());
    assert_eq!(count(&t.open()), 0);
}

#[test]
fn a_plants_document_that_does_not_open_is_left_alone() {
    let (t, mut app) = open("plants-unread");
    lay(&mut app, &[0.0]);
    app.dispatch(Action::Save);
    let file = t.package("mine").join(plants_doc::file("example"));
    let newer = std::fs::read_to_string(&file).unwrap().replacen("version = 1", "version = 99", 1);
    std::fs::write(&file, &newer).unwrap();

    let mut again = t.open();
    assert_eq!(count(&again), 0);
    assert!(said(&again).contains("version 99"), "{}", said(&again));
    again.sync_tags();
    let id = asset_tag(&again.tags, REEDS).unwrap().id;
    assert!(again.brush_item(id).unwrap_err().contains("did not open"));
    again.dispatch(Action::Save);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
}

#[test]
fn plants_need_a_package_to_be_kept_in() {
    let t = Temp::with("plants-nowhere", &fixture::fixture_with_spare(*b"DECR"));
    let map = t.data().parent().unwrap().join("example.map");
    let mut app = App::new();
    app.set_data_root(t.data());
    app.dispatch(Action::OpenSource(map));
    app.sync_tags();
    let id = asset_tag(&app.tags, REEDS).unwrap().id;
    assert!(app.brush_item(id).unwrap_err().contains("kept in a package"));
}

#[test]
fn a_brush_of_plants_lays_them_thick_until_it_is_told() {
    let (_t, mut app) = open("plants-room");
    let item = reeds(&mut app);
    let room = |app: &App| (app.place_tools.scatter.density, app.place_tools.scatter.spec.spacing);
    assert_eq!(room(&app), usual_room(false));
    app.sync_tags();
    app.paint_pick(&format!("tag:{REEDS}"), true).unwrap();
    app.paint_pieces();
    assert_eq!(app.place_tools.scatter.brush.pieces[0].0, item);
    assert!(app.paints_plants());
    assert_eq!(room(&app), usual_room(true));
    app.place_tools.scatter.density = 60.0;
    app.paint_pick(&format!("tag:{REEDS}"), false).unwrap();
    app.paint_pieces();
    assert_eq!(room(&app).0, 60.0, "what a person set stays");
}

#[test]
fn an_area_says_which_plants_are_in_it() {
    let stroke = Region::stroke(&[[0.0; 3], [10.0, 0.0, 0.0]], 1.0, 2.0);
    for (at, held) in [([5.0, 0.9, 0.0], true), ([5.0, 1.1, 0.0], false), ([5.0, 0.0, 3.0], false)] {
        assert_eq!(inside(&stroke, at), Ok(held), "{at:?}");
    }
    let square = Region::Box { min: [0.0; 3], max: [1.0; 3] };
    assert_eq!(inside(&square, [0.5; 3]), Ok(true));
    assert_eq!(inside(&square, [1.5, 0.5, 0.5]), Ok(false));
}
