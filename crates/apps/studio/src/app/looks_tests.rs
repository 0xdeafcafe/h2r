use std::sync::OnceLock;

use content::fog_doc::Shape;
use scenario_edit::fixture;

use super::super::environment::{SunAt, level_docs};
use super::super::level_file::tests::Temp;
use super::super::mist_places;
use super::super::Action;
use super::*;

fn dusk_with_mist() -> &'static Look {
    static LOOK: OnceLock<Look> = OnceLock::new();
    LOOK.get_or_init(|| {
        let mut look = *looks::named("golden dusk").unwrap();
        look.name = "dusk with mist";
        look.mist = Some("marsh");
        look
    })
}

fn open(name: &str) -> (Temp, App) {
    let t = Temp::with(name, &fixture::fixture_with_spare(*b"DECR"));
    let mut app = t.open();
    mist_places::tests::pit(&mut app);
    (t, app)
}

/// Clouds with depth of the level's own.
fn with_clouds(t: &Temp, app: &mut App) {
    let sky = t.data().join("sky");
    std::fs::create_dir_all(sky.join("tags")).unwrap();
    std::fs::write(sky.join("package.toml"), "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n").unwrap();
    app.pairing.engine.sky_package = Some(sky);
    clouds::add(app).unwrap();
}

fn layer(app: &mut App) -> sky_clouds::SkyClouds {
    let tag = clouds::find(app).unwrap();
    clouds::now(app, &tag).expect("the level has clouds")
}

/// Draws until the look that is pointed at is in the picture.
fn until_shown(app: &mut App, look: &'static Look) {
    for _ in 0..4_000 {
        app.look_show(look);
        level_docs::tick(app, Instant::now());
        if app.pairing.environment.own.look().is_some_and(|worn| worn.look == Some(look)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("it was never drawn");
}

#[test]
fn a_look_sets_the_sky_the_clouds_and_the_mist_in_one_step_and_undo_takes_it_all_back() {
    let _turn = clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let (t, mut app) = open("look-give");
    with_clouds(&t, &mut app);
    level_docs::tick(&mut app, Instant::now());
    let (sky, fog, had) = (app.level_sky().cloned(), app.session.fog().cloned(), layer(&mut app));
    let look = dusk_with_mist();
    app.give_look(look).unwrap();
    let expected_sky = look.sky();
    assert_eq!(app.level_sky(), Some(&expected_sky));
    let depth = expected_sky.depth(expected_sky.day.hour(0.0));
    assert!(depth.is_some_and(|depth| depth != had) && Some(layer(&mut app)) == depth, "the layer is that of the sky's clouds");
    assert_eq!(clouds::drawn(&mut app), None, "and Studio paints them");
    let given = app.session.fog().cloned().unwrap();
    assert!(given.mist.is_some() && given.air.is_some(), "a level of the disc has its air with its mist");
    assert!(app.fog_is_of(look));

    assert!(app.environment_undo_redo(true));
    assert_eq!((app.level_sky().cloned(), app.session.fog().cloned(), layer(&mut app)), (sky, fog, had));
    assert!(!app.environment_undo_redo(true), "it was the one step");
    assert!(app.environment_undo_redo(false));
    assert_eq!((app.session.fog(), app.level_sky()), (Some(&given), Some(&expected_sky)));
    assert_eq!(Some(layer(&mut app)), depth);
}

#[test]
fn a_look_leaves_the_mist_that_was_placed_and_says_so() {
    let (_t, mut app) = open("look-keeps");
    assert_eq!(app.look_keeps(), None);
    app.mist_new(Shape::Rectangle { at: [0.0; 2], size: [4.0; 2], turn: 0.0 }, 0.0).unwrap();
    let placed = app.placed_mists().to_vec();
    app.give_look(dusk_with_mist()).unwrap();
    assert_eq!(app.placed_mists(), placed, "dusk with mist");
    app.look_give("clear noon").unwrap();
    assert_eq!(app.placed_mists(), placed, "clear noon");
    assert!(app.level_mist().is_none(), "noon has none over the ground");
    assert!(app.look_keeps().is_some_and(|said| said.contains("stays")));
}

#[test]
fn a_level_with_no_clouds_of_depth_gets_the_painted_ones() {
    let (_t, mut app) = open("look-painted");
    app.look_give("clear noon").unwrap();
    let look = looks::named("clear noon").unwrap();
    assert_eq!(app.level_sky(), Some(&look.sky()));
    assert_eq!(app.look_now(), Some(look));
    assert!(app.look_give("soup").unwrap_err().contains("storm"));
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    assert_eq!(app.look_now(), None, "one that was changed is the level's own");
}

#[test]
fn a_look_that_is_pointed_at_is_in_the_picture_alone() {
    let _turn = clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let (t, mut app) = open("look-trying");
    with_clouds(&t, &mut app);
    level_docs::tick(&mut app, Instant::now());
    let (sky, fog, had) = (app.level_sky().cloned(), app.session.fog().cloned(), layer(&mut app));
    let (bare, air) = (app.pairing.environment.own.dressing(), app.level_haze());
    let look = dusk_with_mist();
    until_shown(&mut app, look);
    assert_ne!(app.pairing.environment.own.dressing(), bare, "its sky is over the level's");
    let haze = app.level_haze();
    assert!(haze != air && haze.mist.is_some_and(|m| m.fog.mist.is_some()));
    let worn = app.pairing.environment.own.look().unwrap();
    assert!(matches!(worn.light.0, SunAt::Angles(_)), "and its sun lights it");
    assert!(worn.own_light.is_some() && worn.own_light != app.pairing.environment.draft.own_light, "its clouds and its mist too");
    assert_eq!(clouds::drawn(&mut app), None, "which has its clouds painted");
    assert_eq!((app.level_sky().cloned(), app.session.fog().cloned(), layer(&mut app)), (sky, fog, had));
    assert!(!app.pairing.environment.history.can_undo());

    app.looks.asked = None;
    level_docs::tick(&mut app, Instant::now());
    assert_eq!((app.pairing.environment.own.dressing(), app.level_haze()), (bare, air));
    assert_eq!(clouds::drawn(&mut app), Some(had), "and the level's own are back");
}

#[test]
fn a_map_saved_as_a_file_of_its_own_says_why_it_takes_no_look() {
    let t = Temp::with("look-nowhere", &fixture::fixture_with_spare(*b"DECR"));
    let mut app = App::new();
    app.set_data_root(t.data());
    app.dispatch(Action::OpenSource(t.data().parent().unwrap().join("example.map")));
    assert!(app.look_off().is_some() && app.look_give("golden dusk").is_err());
    assert!(app.level_sky().is_none(), "nothing of it is done");
}
