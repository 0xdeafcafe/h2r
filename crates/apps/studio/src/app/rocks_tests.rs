//! Rocks that wait to be built in, over an invented level and palette.
use level_palettes::{Entry, Evidence, Kind, Place, Source, Spot};

use super::super::Action;
use super::super::shell_tests::{Temp, level_app};
use super::super::terrain::coat::is_rock;
use super::*;

const ROCK: &str = "level:one:0:7";

fn point(x: f32, yaw: f32) -> Point {
    Point { at: [x, 0.0, 0.0], ypr: [yaw, 0.3, 0.0], scale: 1.0, normal: [0.0, 0.0, 1.0] }
}

fn recipe() -> Recipe {
    let words = serde_json::json!({
        "key": "one-rock-0-7", "name": "Rock 1 (One)", "level": "one", "style": "human", "kind": "rock",
        "ground": 2.0, "cut": [{"centre": [0.0, 0.0, 2.0], "size": [3.0, 3.0, 3.0]}],
    });
    serde_json::from_value(words).unwrap()
}

/// The palettes as the disc would give them, with one rock.
fn palettes(t: &Temp) {
    let thing = Evidence { extents: Some([4.0, 2.0, 2.0]), ..Evidence::new(Kind::Scenery, "scen", "objects\\test\\rock", "one") };
    let names = |paths: &[String]| paths.to_vec();
    let mut all = level_palettes::Catalogue::build(vec![thing], Vec::new(), &[], &names);
    let rock = Entry {
        name: "Rock 1 (One)".into(),
        kind: Kind::Geometry,
        source: Source::Level(vec![Spot { level: "one".into(), bsp: 0, object: 7, times: 1, first: None }]),
        place: Place::Palette(level_palettes::Palette::Rocks),
        recipe: Some(recipe()),
        ..all.entries[0].clone()
    };
    all.entries.push(rock);
    let file = t.0.join("data/studio/palettes.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, serde_json::to_vec(&all).unwrap()).unwrap();
}

/// A level open as the map `yard`, which New map made.
fn yard(name: &str) -> (Temp, App) {
    let t = Temp::new(name);
    palettes(&t);
    let mut app = level_app(&t.0);
    app.set_data_root(t.0.join("data"));
    app.palettes.catalogue().unwrap().expect("the palettes read");
    let dir = app.structure_package_dir("yard").unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"kind":"multiplayer"}"#).unwrap();
    app.open_package_for_test("yard");
    (t, app)
}

/// Ground that goes up by `rise` a unit along x, through the middle.
fn slope(rise: f32) -> Vec<Tri> {
    let n = scenario_edit::geometry::normalize([-rise, 0.0, 1.0]);
    let at = |x: f32, y: f32| [x, y, rise * x];
    let (a, b, c, d) = (at(-50.0, -50.0), at(50.0, -50.0), at(50.0, 70.0), at(-50.0, 70.0));
    vec![Tri { p: [a, b, c], n }, Tri { p: [a, c, d], n }]
}

#[test]
fn a_rock_on_a_slope_is_sunk_to_the_lowest_ground_under_its_edge() {
    let foot = Footing { ground: 2.0, shows: 3.0, across: [[-2.0, -1.0], [2.0, 1.0]], met: true };
    let rock = |footing| Rock { id: ROCK.into(), recipe: recipe(), radius: 2.0, footing };
    let stands = |foot: Footing, p: Point, rise: f32| rock(Some(foot)).height(&p, &slope(rise));
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} is not {b}");
    let quarter = std::f32::consts::FRAC_PI_2;
    near(stands(foot, point(0.0, 0.0), 0.0), 0.0);
    // It reaches two units down the slope, and one when it is turned.
    near(stands(foot, point(0.0, 0.0), 0.5), -1.0);
    near(stands(foot, point(0.0, quarter), 0.5), -0.5);
    // Half of what shows stays in sight.
    near(stands(foot, point(0.0, 0.0), 1.5), -1.5);
    // A tree goes by its stem, which is not under its middle.
    let stem = Footing { across: [[1.0, -0.1], [1.2, 0.1]], ..foot };
    near(stands(stem, point(0.0, 0.0), 0.5), 0.5);
    // One laid over the ground keeps its height, as does one of no footing.
    let raised = Point { at: [0.0, 0.0, 0.4], ..point(0.0, 0.0) };
    near(stands(foot, raised, 0.5), 0.4);
    near(rock(None).height(&point(0.0, 0.0), &slope(0.5)), 0.0);
}

#[test]
fn a_rock_is_laid_only_where_the_ground_can_be_built_again() {
    let (_t, mut app) = yard("rocks-where");
    assert!(is_rock(ROCK) && !is_rock("tag:scen:objects\\test\\rock"));
    let item = app.rock_item(ROCK).unwrap();
    assert_eq!(app.rock_item(ROCK).unwrap(), item, "it is known once");
    assert_eq!(app.thing_radius(&item), 2.0, "half its longer side");
    assert_eq!(app.scatter_item_refusal(&item), None);
    assert!(app.rock_item("level:one:0:9").unwrap_err().contains("in the palettes"));
    app.open_package_for_test("someone-elses");
    assert!(app.rock_item(ROCK).unwrap_err().contains("New map"));
}

#[test]
fn a_stroke_of_rocks_waits_and_comes_back_up_while_it_is_the_last_thing_done() {
    let (_t, mut app) = yard("rocks-wait");
    let item = app.rock_item(ROCK).unwrap();
    let before = app.session.markers().len();
    assert_eq!(app.brush_commit(&[item], &[point(1.0, 1.0), point(5.0, 0.0)], &[0, 0]), Ok(Vec::new()));
    assert_eq!(app.place_tools.rocks.waiting(), 2);
    assert_eq!(app.session.markers().len(), before, "the level itself is as it was");
    assert!(app.desk().placement_points().contains(&[5.0, 0.0, 0.0]), "the next stroke keeps clear of them");
    assert_eq!(app.palettes.shelf().recent, [ROCK.to_owned()]);

    assert!(app.paints_things());
    app.dispatch(Action::Undo);
    assert_eq!(app.place_tools.rocks.waiting(), 0);
    app.dispatch(Action::Redo);
    assert_eq!(app.place_tools.rocks.waiting(), 2);

    let (add, recipes) = app.place_tools.rocks.asked(1);
    assert_eq!((add[0].key.as_str(), add[0].at), ("one-rock-0-7", [1.0, 0.0, 0.0]));
    assert!((add[0].turn - 1f32.to_degrees()).abs() < 1e-3, "it stands upright and turns about that alone");
    assert_eq!(recipes, [recipe()], "each is cut once");
}

#[test]
fn no_more_wait_than_a_level_is_built_with_at_once() {
    let (_t, mut app) = yard("rocks-most");
    let item = app.rock_item(ROCK).unwrap();
    let many = vec![point(0.0, 0.0); MOST + 1];
    assert!(app.brush_commit(&[item], &many, &vec![0; many.len()]).unwrap_err().contains("build in"));
    assert_eq!(app.place_tools.rocks.waiting(), 0);
    assert!(app.rocks_build().unwrap_err().contains("no rocks"));
}

#[test]
fn a_level_being_built_takes_no_edit_and_is_seen_again_as_it_was() {
    let (_t, mut app) = yard("rocks-seen");
    let item = app.rock_item(ROCK).unwrap();
    app.brush_commit(&[item], &[point(1.0, 0.0)], &[0]).unwrap();
    let mut camera = *app.session.camera();
    camera.target = [3.0, 4.0, 5.0];
    *app.session.camera_mut() = camera;
    let selected = vec![(BlockKind::Weapons, 0), (BlockKind::Weapons, 10_000)];
    app.place_tools.rocks.building = Some(1);
    app.place_tools.rocks.seen = Some(Seen { package: "yard".into(), camera, selected });
    app.session.hold(Some(BUILDING));
    assert!(app.brush_commit(&[item], &[point(9.0, 0.0)], &[0]).unwrap_err().contains("being built"));

    app.rocks_built(true);
    app.rocks_left();
    assert_eq!(app.place_tools.rocks.waiting(), 0, "they are in the ground");
    *app.session.camera_mut() = Camera::default();
    app.rocks_seen_again("yard");
    assert_eq!(*app.session.camera(), camera);
    assert_eq!(app.session.selection(), [(BlockKind::Weapons, 0)]);
}

#[test]
fn rocks_whose_build_failed_still_wait() {
    let (_t, mut app) = yard("rocks-failed");
    let item = app.rock_item(ROCK).unwrap();
    app.brush_commit(&[item], &[point(1.0, 0.0)], &[0]).unwrap();
    app.place_tools.rocks.building = Some(1);
    app.rocks_built(false);
    assert_eq!(app.place_tools.rocks.waiting(), 1);
    assert!(!app.place_tools.rocks.building());
}
