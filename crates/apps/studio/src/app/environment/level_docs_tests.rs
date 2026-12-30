use std::path::PathBuf;

use content::fog_doc::LevelMist;
use sky_edit::Op;
use sky_edit::air::{Ramp, Ramps};

use super::*;
use crate::app::Action;
use crate::app::world_tool::WorldTool;

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("h2s-level-docs-{tag}-{}", std::process::id()));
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

fn app(t: &Temp) -> App {
    let map = t.0.join("example.map");
    std::fs::write(&map, scenario_edit::fixture::fixture()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    assert!(app.session.is_open());
    app
}

/// A map made here, as far as its package says so.
fn made(t: &Temp, app: &mut App, name: &str) -> PathBuf {
    let dir = content::store::maps_dir(&t.0.join("data")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"kind": "multiplayer", "template": "courtyard"}"#).unwrap();
    app.opened_package = Some(name.to_owned());
    dir.join("sources").join(name)
}

fn draw_all(app: &mut App) {
    let later = Instant::now() + Duration::from_secs(5);
    let deadline = std::time::Instant::now() + Duration::from_secs(240);
    loop {
        tick(app, later);
        if !app.pairing.environment.own.drawing() {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "it was never drawn");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_drag_is_written_once_it_pauses_and_each_level_keeps_its_own() {
    let t = Temp::new("write");
    let mut app = app(&t);
    app.level_sky_start(None).unwrap();
    let edits = t.0.join("data/packages/scratch/sources/example/sky.json");
    tick(&mut app, Instant::now());
    assert!(!edits.exists(), "a drag writes nothing yet");
    tick(&mut app, Instant::now() + MERGE);
    assert!(edits.exists());

    // Another level opens before the last change was written.
    app.level_sky_edit(&Op::Turn { degrees: 30.0 }).unwrap();
    let there = made(&t, &mut app, "mine");
    tick(&mut app, Instant::now());
    let kept = starter_map::sky::read(edits.parent().unwrap()).unwrap().expect("it is kept");
    assert_eq!(kept.turn, 30.0, "written where it came from");
    assert!(app.level_sky().is_none() && !there.exists());
    assert!(!app.pairing.environment.history.can_undo(), "the other level's steps are not this one's");
    app.level_sky_start(Some("storm")).unwrap();
    flush(&mut app);
    assert!(there.join("sky.json").exists(), "a map made here has them in its own package, where a build looks");
}

#[test]
fn a_level_opens_when_its_sky_file_names_an_unknown_preset() {
    let t = Temp::new("unknown-sky");
    let mut app = app(&t);
    let sources = made(&t, &mut app, "mine");
    std::fs::create_dir_all(&sources).unwrap();
    let file = sources.join("sky.json");
    let text = r#"{"preset":"unlisted sky"}"#;
    std::fs::write(&file, text).unwrap();

    follow(&mut app).unwrap();
    assert!(app.session.is_open() && app.level_sky().is_none());
    let why = app.level_sky_start(Some("clear day")).unwrap_err();
    assert!(why.contains("preset"), "{why}");
    flush(&mut app);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn the_air_of_a_map_made_here_has_its_keys_in_the_day() {
    use crate::app::day_rows::{Line, Move, View};
    let t = Temp::new("air-day");
    let mut app = app(&t);
    made(&t, &mut app, "mine");
    tick(&mut app, Instant::now());
    app.level_sky_start(Some("clear day")).unwrap();
    // Undo is the air's while its tool is in hand.
    app.take_world_tool(WorldTool::Fog).unwrap();
    app.fog_preset("marsh").unwrap();
    app.day_key(&Line::Air.into(), 6.0).unwrap();
    app.day_key(&Line::Air.into(), 18.0).unwrap();
    let hours = |app: &App| app.day_rows(&View::default())[0].hours.clone();
    let was = hours(&app);
    assert!([6.0, 18.0].iter().all(|at| was.contains(at)), "{was:?}");
    for (to, done) in [(7.0, false), (8.0, true)] {
        app.day_move(&[Move { of: Line::Air.into(), from: 6.0, to, value: None }], done).unwrap();
    }
    assert!(hours(&app).contains(&8.0) && !hours(&app).contains(&6.0));
    app.dispatch(Action::Undo);
    assert_eq!(hours(&app), was, "a drag is one step");
    assert_eq!(app.fog_air_colours(5).len(), 5);
    let both = app.day_rows(&View { all: true, ..View::default() });
    let air = app.sky_fog().unwrap().id.clone();
    assert!(both.iter().any(|row| row.of == Line::Sky("sky".into()).into()), "the sky's rows are in the same day");
    assert!(both.iter().all(|row| row.of.line != Line::Sky(air.clone())), "and the air is there once");
}

/// A map made here with a sky of its own and the Fog tool in hand.
fn fogged(t: &Temp) -> App {
    let mut app = app(t);
    made(t, &mut app, "mine");
    tick(&mut app, Instant::now());
    app.level_sky_start(Some("clear day")).unwrap();
    app.take_world_tool(WorldTool::Fog).unwrap();
    app
}

/// Its air is whole at `full`. Every call is a change of the same control.
fn air(app: &mut App, full: f32) {
    let near = Ramp { full, ..app.usual_air().near.unwrap() };
    app.set_level_air(Ramps { near: Some(near), beyond: None }).unwrap();
}

fn mist(app: &mut App) {
    app.set_level_mist(Some(app.usual_mist())).unwrap();
    app.fog_let_go();
}

fn fog_now(app: &App) -> (Vec<sky_edit::Fog>, Option<LevelMist>) {
    (app.level_sky().unwrap().fog.clone(), app.level_mist().cloned())
}

#[test]
fn mist_with_the_wind_goes_along_when_the_wind_is_changed_and_that_is_one_step() {
    let t = Temp::new("fog-wind");
    let mut app = fogged(&t);
    mist(&mut app);
    let blows = |app: &mut App, towards: f32, speed: f32| {
        let wind = sky_edit::air::Wind { towards: towards.into(), speed: speed.into(), ..app.level_sky().unwrap().wind.clone() };
        app.level_sky_edit(&sky_edit::Op::Wind { wind }).unwrap();
    };
    let drift = |app: &App| app.level_mist().unwrap().body.drift;
    let own = drift(&app);
    blows(&mut app, 90.0, 2.0);
    assert_eq!(drift(&app), own, "it goes its own way");

    let mut with = app.level_mist().unwrap().clone();
    with.body.drift.wind = Some(0.5);
    app.set_level_mist(Some(with)).unwrap();
    app.fog_let_go();
    assert_eq!((drift(&app).towards, drift(&app).speed), (90.0, 1.0));
    blows(&mut app, 45.0, 4.0);
    assert_eq!((drift(&app).towards, drift(&app).speed), (45.0, 2.0));
    app.dispatch(Action::Undo);
    assert_eq!((drift(&app).towards, drift(&app).speed), (90.0, 1.0), "the wind and the mist are one step");
    assert_eq!(app.level_wind(), Some([90.0, 2.0]));
}

#[test]
fn undo_with_the_fog_tool_takes_the_air_and_the_mist_in_the_order_they_were_changed() {
    let t = Temp::new("fog-order");
    let mut app = fogged(&t);
    let mut was = vec![fog_now(&app)];
    air(&mut app, 500.0);
    was.push(fog_now(&app));
    mist(&mut app);
    was.push(fog_now(&app));
    air(&mut app, 900.0);
    was.push(fog_now(&app));
    assert!(was.windows(2).all(|two| two[0] != two[1]));
    let (sky, mist) = ("Change the level's sky", "Change the mist");
    assert_eq!(app.edit_steps(true, 3), [sky, mist, sky]);
    for at in [2, 1, 0] {
        app.dispatch(Action::Undo);
        assert_eq!(fog_now(&app), was[at], "undone to {at}");
    }
    assert_eq!(app.edit_steps(false, 9), [sky, mist, sky]);
    for at in [1, 2, 3] {
        app.dispatch(Action::Redo);
        assert_eq!(fog_now(&app), was[at], "done again to {at}");
    }
    assert!(app.edit_steps(false, 9).is_empty());
}

#[test]
fn a_change_of_the_air_or_the_mist_drops_what_was_undone_of_both() {
    let t = Temp::new("fog-dropped");
    let mut app = fogged(&t);
    air(&mut app, 500.0);
    let first = fog_now(&app);
    mist(&mut app);
    air(&mut app, 900.0);
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(app.edit_steps(false, 9).len(), 2);

    air(&mut app, 700.0);
    let second = fog_now(&app);
    assert!(app.edit_steps(false, 9).is_empty(), "the mist and the air that were undone are gone");
    app.dispatch(Action::Undo);
    assert_eq!(fog_now(&app), first);
    assert_eq!(app.edit_steps(false, 9), ["Change the level's sky"], "and stay gone once the new change is undone");
    app.dispatch(Action::Redo);
    assert_eq!(fog_now(&app), second);

    app.dispatch(Action::Undo);
    mist(&mut app);
    assert!(app.edit_steps(false, 9).is_empty(), "the air that was undone is gone");
    app.dispatch(Action::Undo);
    assert_eq!(fog_now(&app), first);
    assert_eq!(app.edit_steps(false, 9), ["Change the mist"]);
}

#[test]
fn a_drag_of_keys_of_the_air_and_of_the_mist_is_one_step() {
    use crate::app::day_rows::{Line, Move};
    let t = Temp::new("fog-day");
    let mut app = fogged(&t);
    app.fog_preset("marsh").unwrap();
    let lines = [Line::Air, Line::Level];
    for line in lines.clone() {
        app.day_key(&line.clone().into(), 6.0).unwrap();
        app.day_key(&line.into(), 18.0).unwrap();
    }
    let was = fog_now(&app);
    let steps = app.edit_steps(true, 20).len();
    for (to, done) in [(7.0, false), (7.5, false), (8.0, true)] {
        let moves = lines.clone().map(|line| Move { of: line.into(), from: 6.0, to, value: None });
        app.day_move(&moves, done).unwrap();
    }
    let moved = fog_now(&app);
    assert!(moved.0 != was.0 && moved.1 != was.1, "keys of both went");
    assert_eq!(app.edit_steps(true, 20).len(), steps + 1);
    app.dispatch(Action::Undo);
    assert_eq!(fog_now(&app), was);
    app.dispatch(Action::Redo);
    assert_eq!(fog_now(&app), moved);
}

#[test]
fn undo_with_the_light_tool_takes_a_dial_in_its_turn() {
    let t = Temp::new("dial-order");
    let mut app = fogged(&t);
    app.take_world_tool(WorldTool::Light).unwrap();
    // Nothing declares this one, so no other test reads it.
    let dial = |app: &mut App| crate::app::environment_undo::note_dial(app, "test.order");
    dial(&mut app);
    mist(&mut app);
    dial(&mut app);
    let (dialled, laid) = ("Change the test.order dial", "Change the mist");
    assert_eq!(app.edit_steps(true, 3), [dialled, laid, dialled]);
    app.dispatch(Action::Undo);
    assert!(app.level_mist().is_some());
    app.dispatch(Action::Undo);
    assert!(app.level_mist().is_none());
    app.dispatch(Action::Undo);
    assert_eq!(app.edit_steps(false, 9), [dialled, laid, dialled]);
}

#[test]
fn the_mist_of_a_map_made_here_is_written_as_it_goes_and_a_preset_is_one_step() {
    let t = Temp::new("mist");
    let mut app = app(&t);
    let sources = made(&t, &mut app, "mine");
    tick(&mut app, Instant::now());
    assert_eq!((app.fog_in_sky(), app.fog_refusal()), (true, None));
    assert!(app.fog_preset("marsh").is_err(), "its air is part of a sky, and it has none");
    app.level_sky_start(Some("clear day")).unwrap();
    let air = app.level_sky().unwrap().fog.clone();
    app.fog_preset("marsh").unwrap();
    assert!(app.level_mist().is_some() && app.level_sky().unwrap().fog != air);
    assert!(app.mist_waits_for_build());
    // The frame after the change notes it, and one that finds it at rest writes.
    tick(&mut app, Instant::now());
    tick(&mut app, Instant::now() + MERGE);
    assert_eq!(starter_map::fog::read(&sources).unwrap().as_ref(), app.session.fog());
    assert!(!app.session.is_dirty(), "what is written is saved");

    app.dispatch(Action::Undo);
    assert!(app.level_mist().is_none() && app.level_sky().unwrap().fog == air, "the air and the mist are one step");
    flush(&mut app);
    assert_eq!(starter_map::fog::read(&sources).unwrap(), None);
    app.dispatch(Action::Redo);
    let laid = app.session.fog().cloned();
    flush(&mut app);

    // The map opens again.
    app.dispatch(Action::OpenSource(t.0.join("example.map")));
    made(&t, &mut app, "mine");
    app.open_made_mist();
    assert_eq!(app.session.fog().cloned(), laid);
    assert!(!app.session.is_dirty());

    // A file that does not read is left as it is.
    let file = sources.join(content::fog_doc::MADE_FILE);
    std::fs::write(&file, "version = 99").unwrap();
    app.dispatch(Action::OpenSource(t.0.join("example.map")));
    made(&t, &mut app, "mine");
    app.open_made_mist();
    tick(&mut app, Instant::now());
    assert!(app.fog_refusal().is_some_and(|why| why.contains("99")));
    assert!(app.set_level_mist(None).is_err());
    tick(&mut app, Instant::now() + MERGE);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "version = 99");
}

#[test]
fn the_mist_a_page_keeps_is_the_level_s_fog_document_in_unsorted() {
    let t = Temp::new("page-mist");
    let mut app = app(&t);
    let data = t.0.join("data");
    let kept = || kept_mist(&data, "scratch", "example");
    assert_eq!(kept(), Ok(None), "there is no package yet");

    tick(&mut app, Instant::now());
    let mist = app.usual_mist();
    app.session.swap_fog(LevelFog { mist: Some(mist), ..LevelFog::default() }).unwrap();
    let doc = app.session.fog_doc().unwrap();
    app.pairing.environment.own.mist.put(doc.clone());
    assert!(doc.is_some() && app.session.is_dirty());
    flush(&mut app);
    assert_eq!(app.pairing.environment.own.problem(), None);
    assert_eq!(kept(), Ok(doc));
    assert!(!app.session.is_dirty(), "what is written is saved");
    let items = || package_doc::manifest_of(&data, "scratch").unwrap().items;
    let [item] = &items()[..] else { panic!("one item") };
    assert_eq!((item.kind, item.source.as_deref()), (Kind::Fog, Some("levels/example.fog.toml")));
    assert_eq!(item.maps, Maps::Names(vec!["example".into()]));
    assert_eq!(kept_mist(&data, "scratch", "another"), Ok(None), "each level has its own");

    app.pairing.environment.own.mist.put(None);
    flush(&mut app);
    assert!(items().is_empty() && kept() == Ok(None), "none is no document");

    let at = content::fog_doc::file("example");
    let maps = Maps::Names(vec!["example".into()]);
    package_doc::put_item_file(&data, "scratch", Kind::Fog, &at, maps, "version = 99").unwrap();
    assert!(kept().unwrap_err().contains("99"), "a newer one is said to be");
}

#[test]
fn a_map_made_here_wears_its_sky_and_says_whether_it_is_built_in() {
    let t = Temp::new("made");
    let mut app = app(&t);
    let sources = made(&t, &mut app, "mine");
    app.level_sky_start(Some("clear day")).unwrap();
    assert_eq!(app.level_sky_built(), level_sky::Built::No, "it was built under none");
    draw_all(&mut app);
    let inputs = super::super::level_inputs(&mut app, Instant::now());
    let own = app.pairing.environment.draft.own_light;
    assert!(own.is_some() && inputs.own_light == own, "its clouds and its mist have its light: {own:?}");
    let worn = inputs.dressing.0.expect("Studio's picture has it");
    assert!(worn.sky.is_some() && app.pairing.environment.own.built_air().is_some());
    assert_eq!(worn.check(), Ok(()));

    // As a build writes it down.
    let eye = starter_map::own_eye(sources.parent().unwrap().parent().unwrap(), "mine").expect("it was made here");
    let sky = starter_map::sky::read(&sources).unwrap().expect("a sky");
    let loaded = starter_map::sky::load(&sources, &sky);
    let dressed = starter_map::sky::dress(&sky, &loaded, eye, level_sky::ROWS_AT_REST).unwrap();
    std::fs::write(sources.join("sky-worn.json"), serde_json::to_vec(&dressed.worn).unwrap()).unwrap();
    read_again(&mut app);
    draw_all(&mut app);
    assert_eq!(app.level_sky_built(), level_sky::Built::Yes);
    assert_eq!(app.pairing.environment.draft.sun, None, "its light is in the map");
    app.level_sky_edit(&Op::Number { name: "sun.strength".into(), value: 0.5.into() }).unwrap();
    draw_all(&mut app);
    assert_eq!(app.level_sky_built(), level_sky::Built::No);
    assert!(app.pairing.environment.draft.strength < 1.0, "Dynamic lighting shows it before a build does");
}

/// The file the game reads is of the map as it was last built: a sky that is
/// built in is not set over the map again.
#[test]
fn a_build_under_a_sky_puts_the_environment_file_right() {
    let t = Temp::new("light-once");
    let mut app = app(&t);
    let sources = made(&t, &mut app, "mine");
    let eye = starter_map::own_eye(sources.parent().unwrap().parent().unwrap(), "mine").expect("it was made here");
    let build = |app: &mut App| {
        flush(app);
        let sky = starter_map::sky::read(&sources).unwrap().expect("a sky");
        let loaded = starter_map::sky::load(&sources, &sky);
        let dressed = starter_map::sky::dress(&sky, &loaded, eye, level_sky::ROWS_AT_REST).unwrap();
        std::fs::write(sources.join("sky-worn.json"), serde_json::to_vec(&dressed.worn).unwrap()).unwrap();
        read_again(app);
        tick(app, Instant::now());
    };
    let file = |app: &App| super::super::store(app).load("example").unwrap().expect("it is written");
    app.level_sky_start(Some("clear day")).unwrap();
    build(&mut app);
    app.level_sky_start(Some("night under the ring")).unwrap();
    flush(&mut app);
    let over = file(&app);
    assert!(over.sun.is_some() && over.strength < 0.9, "a moon over a map lit by day: {over:?}");
    build(&mut app);
    let once = file(&app);
    assert_eq!(once.sun, None);
    assert!((once.strength - 1.0).abs() < 1e-3, "{once:?}");
    assert!(once.own_light.is_some() && once.night == over.night, "the rest of the sky's light stays");
}

#[test]
fn a_level_of_the_disc_has_its_sky_as_an_item_of_the_package() {
    let t = Temp::new("item");
    let mut app = app(&t);
    app.level_sky_start(Some("clear day")).unwrap();
    // As a level with two skies has them.
    app.pairing.environment.own.sky_tags = vec![r"skies\dawn".into(), r"skies\dusk".into()];
    let data = t.0.join("data");
    let items = || -> Vec<Item> {
        let all = package_doc::manifest_of(&data, "scratch").unwrap().items;
        all.into_iter().filter(|i| i.kind == Kind::Skybox).collect()
    };
    let write = |app: &mut App| {
        flush(app);
        app.pairing.environment.own.problem.clone()
    };
    assert_eq!(write(&mut app), None);
    let [item] = &items()[..] else { panic!("one item") };
    assert_eq!(item.source.as_deref(), Some("sources/example/sky.json"));
    assert_eq!((item.tag.as_deref(), &item.maps), (Some(r"sky :skies\dawn"), &Maps::Names(vec!["example".into()])));
    assert_eq!(app.level_sky_built(), level_sky::Built::Given);

    // A picture it names is a file of the item, and there is no item while
    // it is not in the package.
    let backdrop = sky_edit::Backdrop::Picture(sky_edit::doc::Picture::new("dusk"));
    app.level_sky_edit(&Op::Backdrop { backdrop }).unwrap();
    assert!(write(&mut app).expect("it is said").contains("dusk.png"));
    assert!(items().is_empty() && app.level_sky_built() == level_sky::Built::Never);
    let file = t.0.join("dusk.png");
    image::RgbaImage::from_pixel(64, 32, image::Rgba([90, 60, 120, 255])).save(&file).unwrap();
    assert_eq!(app.level_sky_add_picture(&file).unwrap(), "dusk");
    assert_eq!(write(&mut app), None);
    assert_eq!(items()[0].inputs, ["sources/example/sky/dusk.png"]);

    app.level_sky_drop().unwrap();
    assert_eq!(write(&mut app), None);
    assert!(items().is_empty() && !data.join("packages/scratch/sources/example/sky.json").exists());
}

#[test]
fn undo_is_the_sky_s_while_its_pane_is_in_front() {
    let t = Temp::new("undo");
    let mut app = app(&t);
    app.level_sky_start(None).unwrap();
    app.level_docs_in_front(true);
    app.dispatch(Action::Undo);
    assert!(app.level_sky().is_none());
    app.dispatch(Action::Redo);
    assert!(app.level_sky().is_some());
}

/// The clouds of a map made here are its sky's, painted in Studio's picture. A
/// build gives them their depth, so there are no others to change.
#[test]
fn a_map_made_here_has_one_set_of_clouds() {
    use crate::app::clouds;
    use crate::app::sky_list::Item;
    let _turn = clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("look-clouds");
    let mut app = app(&t);
    let sources = made(&t, &mut app, "mine");
    tick(&mut app, Instant::now());
    app.look_give("clear noon").unwrap();
    flush(&mut app);
    let kept = starter_map::sky::read(&sources).unwrap().expect("a sky");
    let look = sky_edit::looks::named("clear noon").unwrap();
    assert_eq!((&kept, app.look_now()), (&look.sky(), Some(look)));
    assert_eq!(clouds::drawn(&mut app), None);
    assert!(!app.sky_items().contains(&Item::Volume));
    assert_eq!(clouds::set_field(&mut app, "altitude", Some(900.0), true), Err(clouds::IN_ITS_SKY.to_owned()));

    // The clouds' tool and the cover in the time bar are the sky's own.
    clouds::open_editor(&mut app).unwrap();
    assert!(matches!(app.sky_picked().all(), [Item::Layer(id)] if id.contains("clouds")), "{:?}", app.sky_picked());
    for (cover, begin) in [(0.2, true), (0.3, false)] {
        app.sky_set_cover(cover, begin).unwrap();
        assert_eq!(app.sky_cover().map(|(_, cover)| cover), Some(cover));
    }
    assert!(app.environment_undo_redo(true));
    assert_eq!(app.level_sky(), Some(&kept), "the drag was one step");
}

#[test]
fn a_failed_water_write_keeps_the_water_and_sky_for_the_next_save() {
    let t = Temp::new("write-retry");
    let mut app = app(&t);
    let sources = made(&t, &mut app, "mine");
    follow(&mut app).unwrap();
    app.level_sky_start(Some("storm")).unwrap();
    app.pairing.environment.own.water.put(Some(water_edit::Waters::default()));

    // An obstructed parent prevents both writes. Leave the drafts available
    // for a retry after the obstruction is removed.
    std::fs::create_dir_all(sources.parent().unwrap()).unwrap();
    std::fs::write(&sources, "obstructed").unwrap();
    assert!(flush_for_build(&mut app).is_err());
    assert!(app.pairing.environment.own.water.waits());
    assert!(app.pairing.environment.own.sky.waits());
    std::fs::remove_file(&sources).unwrap();

    flush_for_build(&mut app).unwrap();
    assert!(sources.join("water.json").is_file());
    assert!(sources.join("sky.json").is_file());
    assert!(!app.pairing.environment.own.unwritten());
}

/// A sky changed right after a level opens, before its water is drawn: the
/// game's copy of the water still has the sky from before.
#[test]
fn a_new_sky_has_the_game_given_the_water_again_even_before_it_is_drawn() {
    let t = Temp::new("sky-first");
    let mut app = app(&t);
    made(&t, &mut app, "mine");
    follow(&mut app).unwrap();
    app.pairing.environment.own.water.put(Some(water_edit::Waters::default()));
    assert!(!app.pairing.environment.own.to_game && app.pairing.environment.own.water_drawn.made.is_none());
    app.level_sky_start(Some("storm")).unwrap();
    assert!(app.pairing.environment.own.to_game);
    draw_all(&mut app);
    assert!(!app.pairing.environment.own.to_game, "it was given");
}

/// A build opens the level again, sooner than its water is drawn under a sky
/// just changed: the game kept the water with the sky from before.
#[test]
fn a_level_opened_again_before_the_game_had_its_water_still_gives_it() {
    let t = Temp::new("owed");
    let mut app = app(&t);
    made(&t, &mut app, "other");
    made(&t, &mut app, "mine");
    follow(&mut app).unwrap();
    app.level_sky_start(Some("storm")).unwrap();
    assert!(app.pairing.environment.own.to_game);
    app.opened_package = Some("other".into());
    follow(&mut app).unwrap();
    assert!(!app.pairing.environment.own.to_game, "it is the other one's");
    assert!(app.pairing.environment.owed.waits(), "and is made meanwhile");
    app.opened_package = Some("mine".into());
    follow(&mut app).unwrap();
    assert!(app.pairing.environment.own.to_game);
    draw_all(&mut app);
    assert!(!app.pairing.environment.own.to_game);
    app.opened_package = Some("other".into());
    follow(&mut app).unwrap();
    app.opened_package = Some("mine".into());
    follow(&mut app).unwrap();
    assert!(!app.pairing.environment.own.to_game, "once is enough");
}

/// The level is closed for good right after its sky changed.
#[test]
fn a_closed_level_s_water_still_reaches_the_game() {
    let t = Temp::new("closed");
    let mut app = app(&t);
    made(&t, &mut app, "other");
    made(&t, &mut app, "mine");
    follow(&mut app).unwrap();
    let map = app.pairing.environment.own.map().unwrap().to_owned();
    let pool = serde_json::json!({"id": "pool", "look": "sea", "shape": {"rectangle": {"at": [0, 0], "size": [12, 8], "z": 1.5}}});
    let waters: water_edit::Waters = serde_json::from_value(serde_json::json!({"bodies": [pool]})).unwrap();
    app.pairing.environment.own.water.put(Some(waters));
    app.level_sky_start(Some("storm")).unwrap();
    let file = t.0.join("data/packages/scratch/water").join(level_water::item_file(&map));
    assert!(!file.exists());
    // As a build leaves it.
    read_again(&mut app);
    app.opened_package = Some("other".into());
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    while !file.exists() {
        assert!(std::time::Instant::now() < deadline, "it was never given");
        tick(&mut app, Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(std::fs::read_to_string(&file).unwrap().contains("sky:"), "with the sky it was left under");
    assert!(!app.pairing.environment.owed.waits());
}
