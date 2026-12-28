use scenario_edit::fixture;

use super::super::Action;
use super::super::interact::asset_tag;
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

#[test]
fn a_layer_grows_its_own_plants_as_thick_as_it_says_and_only_where_it_lies() {
    use crate::app::terrain::sheet::Recipe;
    use ground_edit::{Brush, Op, Stroke};
    let (_t, mut app) = open("plants-layer");
    app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], z: 6.0, steps: Vec::new(), pools: Vec::new() }).unwrap();
    for _ in 0..200 {
        app.desk_mut().terrain_tick();
    }
    app.coat_add("starter/grass").unwrap();
    app.coat_add("starter/dirt").unwrap();
    let dirt = Stroke::new(Brush::Paint { material: Some(1), strength: 1.0 }, vec![[0.0, 0.0]], 10.0);
    app.desk_mut().terrain_do("Paint", vec![Op::Stroke(dirt)]).unwrap();
    lay(&mut app, &[20.0]);
    let before = app.session.plants().unwrap().clone();

    let n = app.layer_grow(1, None, Some(REEDS), 0.5).unwrap();
    let half = app.session.plants().unwrap().clone();
    assert!(n > 100 && half.count() == n + 1, "{n}");
    let ground = app.terrain.sheet().unwrap().ground();
    assert_eq!(half.0[0].plants.iter().filter(|p| ground.material_at([p.at[0], p.at[1]]) == Some(1)).count(), n);
    assert!(half.0[0].plants.iter().filter(|p| p.at[0] < 15.0).all(|p| p.at[2] == 6.0), "they stand on the ground");
    let grown = app.layer_plants(1, None);
    assert!(grown.set.as_deref() == Some(REEDS) && (0.35..0.65).contains(&grown.thick), "{grown:?}");
    assert!(app.layer_plants(0, None).thick < 0.01);

    // Thicker keeps those there are, and is a step of its own.
    app.layer_grow(1, Some(REEDS), Some(REEDS), 1.0).unwrap();
    let full = app.session.plants().unwrap().clone();
    assert!(full.count() > half.count() && half.0[0].plants.iter().all(|p| full.0[0].plants.contains(p)));
    app.dispatch(Action::Undo);
    assert_eq!(app.session.plants(), Some(&half));
    app.layer_grow(1, Some(REEDS), None, 0.0).unwrap();
    assert_eq!(app.session.plants(), Some(&before), "the brush's own plant elsewhere stays");
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(app.session.plants(), Some(&before));
}

/// A map made here has its plants in the map itself, and beside its ground for
/// the next build of it (`starter_map::plants`).
#[test]
fn a_map_made_here_lays_all_its_plants_and_keeps_them_for_its_next_build() {
    let (t, mut app) = open("plants-made");
    let level = |app: &App| app.session.scenario().unwrap().clone();
    lay(&mut app, &[0.0, 1.0]);
    assert_eq!(app.plants_to_lay(&level(&app)), Ok(None), "a level of the disc has them in its package");

    let dir = content::store::maps_dir(&t.data()).join("ours");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"kind": "multiplayer", "template": "courtyard"}"#).unwrap();
    app.opened_package = Some("ours".to_owned());
    assert_eq!(app.plants_refusal(), None);
    let doc = app.plants_to_lay(&level(&app)).unwrap().unwrap();
    assert_eq!((doc.whole, doc.plants.count()), (true, 2));

    app.plants_built_in(&level(&app));
    let file = made_sources(&app).unwrap().join(starter_map::plants::FILE);
    let kept = PlantsDoc::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!((kept.whole, &kept.plants), (true, app.session.plants().unwrap()));
    assert_eq!(app.plants_take(&around(0.0, 5.0), None), Ok(2));
    app.plants_built_in(&level(&app));
    assert!(!file.exists(), "with the last one gone, so is the file");
}
