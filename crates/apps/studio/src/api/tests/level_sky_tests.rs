//! `level_sky.*` over the invented map (docs/apps/studio/water-and-sky.md, "In
//! the editor"): the document is started, changed a step of Undo at a time,
//! kept in the package, and is the one home of the level's light. What a sky
//! looks like is `sky_edit`'s own test, and what a build makes of it
//! `starter_map`'s.

use super::*;
use crate::app::environment::{self as env, CycleKind};

/// A sky of the level's own, and a picture in the test's folder.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp) {
    std::fs::create_dir_all(t.path("out")).unwrap();
    image::RgbaImage::from_pixel(64, 32, image::Rgba([90, 120, 200, 255])).save(t.path("out/sky.png")).unwrap();
    call(api, app, m::LEVEL_SKY_START, json!({"preset": "clear day"}));
}

fn sources(t: &Temp) -> PathBuf {
    t.path("data/packages/scratch/sources/example")
}

/// The environment file the game reads when it loads the map.
fn game_file(app: &App) -> env::EnvDoc {
    sky_light::environment::load(&app.data_root(), "example").unwrap().expect("a file")
}

#[test]
fn every_level_sky_method_has_a_short_one_line_help() {
    let brief = call(&mut Api::new(), &mut App::new(), m::METHODS, json!({"prefix": "level_sky.", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert_eq!(brief.len(), 7, "{brief:?}");
    for d in brief {
        let help = d["help"].as_str().unwrap();
        assert!(!help.is_empty() && !help.ends_with('\u{2026}') && help.chars().count() <= 100, "{d}");
    }
}

#[test]
fn a_level_has_no_sky_of_its_own_until_one_is_started() {
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut App::new(), m::LEVEL_SKY_STATE, json!({}))), code::NO_DOCUMENT);

    let t = Temp::new("level-sky-start");
    let mut app = app(&t);
    let none = call(&mut api, &mut app, m::LEVEL_SKY_STATE, json!({}));
    assert_eq!((&none["sky"], &none["light"], &none["built"]), (&Value::Null, &Value::Null, &json!("never")));
    let dim = json!({"ops": [{"op": "number", "name": "sun.strength", "value": 0.5}]});
    assert_eq!(code_of(api.call(&mut app, m::LEVEL_SKY_DO, dim.clone())), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::LEVEL_SKY_START, json!({"preset": "soup"}))), code::INVALID_PARAMS);
    assert!(!sources(&t).exists(), "nothing was written by asking");

    let name = none["presets"][0].clone();
    let started = call(&mut api, &mut app, m::LEVEL_SKY_START, json!({"preset": name}));
    assert!(started["light"]["sun"].is_object(), "{started}");
    let kept = starter_map::sky::read(&sources(&t)).unwrap().expect("it is in the package");
    assert_eq!(Some(&kept), app.level_sky());

    let dimmed = call(&mut api, &mut app, m::LEVEL_SKY_DO, dim);
    assert_eq!(dimmed["sky"]["sun"]["strength"], json!(0.5));
    let dials = call(&mut api, &mut app, m::LEVEL_SKY_STATE, json!({"dials": true}));
    let strength =
        dials["dials"].as_array().unwrap().iter().find(|d| d["name"] == "sun.strength").expect("the dial").clone();
    assert_eq!(strength["worth"]["number"]["value"], json!(0.5));
}

#[test]
fn all_of_a_call_goes_in_or_none_and_undo_takes_it_back_in_the_package_too() {
    let t = Temp::new("level-sky-undo");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let first = app.level_sky().cloned();
    let turn = json!({"op": "turn", "degrees": 40});
    let bad = json!({"ops": [turn, {"op": "remove", "id": "nobody"}]});
    assert_eq!(code_of(api.call(&mut app, m::LEVEL_SKY_DO, bad)), code::INVALID_PARAMS);
    assert_eq!(app.level_sky().cloned(), first);

    call(&mut api, &mut app, m::LEVEL_SKY_DO, json!({"ops": [turn, {"op": "horizon", "on": false}]}));
    let turned = app.level_sky().cloned();
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    assert_eq!(app.level_sky().cloned(), first, "both went in as one step");
    assert_eq!(starter_map::sky::read(&sources(&t)).unwrap(), first);
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({"redo": true}));
    assert_eq!(app.level_sky().cloned(), turned);

    call(&mut api, &mut app, m::LEVEL_SKY_DROP, json!({}));
    assert!(app.level_sky().is_none() && !sources(&t).join("sky.json").exists());
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    assert_eq!(app.level_sky().cloned(), turned, "one that was taken away comes back");
    // The turn, and the start before it.
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    assert!(app.level_sky().is_none());
    assert_eq!(code_of(api.call(&mut app, m::LEVEL_SKY_UNDO, json!({}))), code::REFUSED);
}

#[test]
fn the_time_bar_and_the_sun_handle_change_the_sky_and_the_game_gets_what_it_can() {
    let t = Temp::new("level-sky-light");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    call(&mut api, &mut app, m::ENV_SET, json!({"time": 16.0}));
    let day = app.level_sky().unwrap().day;
    assert_eq!(day.clock, sky_edit::Clock::Still { hour: 16.0 });
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    assert_ne!(app.level_sky().unwrap().day.clock, day.clock, "it was one step");
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({"redo": true}));
    let e = api.call(&mut app, m::ENV_SET, json!({"strength": 2.0})).unwrap_err();
    assert!(e.message.contains("sun.strength"), "{e:?}");
    env::level_docs::flush(&mut app);
    let sun = game_file(&app).sun.expect("the game has where the sun stands");
    let [yaw, pitch] = sky_edit::angles(day.sun(16.0));
    assert!((sun[0] - yaw.rem_euclid(360.0)).abs() < 0.01 && (sun[1] - pitch).abs() < 0.01, "{sun:?}");

    // Along its path the handle sets the hour; off it the sun stays put.
    let [yaw, pitch] = sky_edit::angles(day.sun(9.0));
    let along = env::set_sun(&mut app, yaw, pitch).unwrap();
    assert!((along.hour.expect("on the path") - 9.0).abs() < 0.05);
    let off = env::set_sun(&mut app, 0.0, 80.0).unwrap();
    assert_eq!(off.hour, None);
    assert_eq!(app.level_sky().unwrap().day.path, sky_edit::Path::Fixed { azimuth: 0.0, up: 80.0 });
    env::reset_sun(&mut app).unwrap();
    assert!(matches!(app.level_sky().unwrap().day.path, sky_edit::Path::Arc { .. }));

    env::set_speed(&mut app, 12.0).unwrap();
    env::set_playing(&mut app, true).unwrap();
    assert!(matches!(app.level_sky().unwrap().day.clock, sky_edit::Clock::Runs { minutes: 12.0, .. }));
    env::level_docs::flush(&mut app);
    let runs = game_file(&app);
    assert_eq!((runs.kind, runs.period_minutes), (CycleKind::Cycle, 12.0));

    assert!(env::set_strength(&mut app, 1.5).unwrap_err().contains("sun.strength"), "one home for it");
    assert!(env::set_kind(&mut app, CycleKind::Scripted).is_err());
}

#[test]
fn a_sky_of_its_own_says_its_sun_is_under_the_horizon_after_dark() {
    let t = Temp::new("level-sky-night");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    for (hour, is_up) in [(13.0, true), (20.0, false)] {
        call(&mut api, &mut app, m::ENV_SET, json!({"time": hour}));
        // The sky tag of the map has a sun too, which stays where it is.
        app.sync_tags();
        let own = (env::dir_of([40.0, 25.0]), [1.0; 3]);
        app.pairing.environment.tag_sun = Some(((app.tags.rev(), app.session.world_rev()), Some(own)));
        let now = timeline::host_clock::Instant::now();
        let lights = crate::app::sky_pick::lights(&mut app, now).expect("a sun");
        assert_eq!(lights.sun, app.level_sky().unwrap().day.sun(hour), "at {hour}");
        assert_eq!(lights.sun[2] > 0.0, is_up, "at {hour}: {lights:?}");
    }
}

#[test]
fn a_file_that_does_not_read_is_said_and_not_written_over() {
    let t = Temp::new("level-sky-bad");
    let mut api = Api::new();
    {
        let mut app = app(&t);
        setup(&mut api, &mut app, &t);
    }
    let file = sources(&t).join("sky.json");
    std::fs::write(&file, "{\"sun\": 4}").unwrap();
    let mut app = app(&t);
    let v = call(&mut api, &mut app, m::LEVEL_SKY_STATE, json!({}));
    assert_eq!(v["sky"], Value::Null);
    assert!(v["problem"].as_str().unwrap().contains("sky.json"), "{v}");
    let e = api.call(&mut app, m::LEVEL_SKY_START, json!({})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"sun\": 4}");
}

#[test]
fn a_picture_is_put_in_the_package_once_and_the_sky_names_it() {
    let t = Temp::new("level-sky-picture");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let file = json!({"file": t.path("out/sky.png")});
    let backdrop = json!({"ops": [{"op": "backdrop", "backdrop": {"picture": {"name": "sky"}}}]});
    let missing = call(&mut api, &mut app, m::LEVEL_SKY_DO, backdrop);
    assert_eq!(missing["missing"].as_array().unwrap().len(), 1, "{missing}");
    assert_eq!(call(&mut api, &mut app, m::LEVEL_SKY_PICTURE, file.clone())["name"], json!("sky"));
    assert_eq!(call(&mut api, &mut app, m::LEVEL_SKY_PICTURE, file)["name"], json!("sky"), "the same picture again");
    assert_eq!(call(&mut api, &mut app, m::LEVEL_SKY_STATE, json!({}))["missing"], json!([]));

    image::RgbaImage::from_pixel(64, 32, image::Rgba([1, 2, 3, 255])).save(t.path("out/sky.png")).unwrap();
    let other = call(&mut api, &mut app, m::LEVEL_SKY_PICTURE, json!({"file": t.path("out/sky.png")}));
    assert_eq!(other["name"], json!("sky-2"), "another of that name");
    let text = t.path("example.map");
    assert_eq!(code_of(api.call(&mut app, m::LEVEL_SKY_PICTURE, json!({"file": text}))), code::REFUSED);
}

#[test]
fn a_weather_is_one_call_and_one_step() {
    let mut api = Api::new();
    let t = Temp::new("level-sky-weather");
    let mut app = app(&t);
    app.edits_to_target();
    let rain = call(&mut api, &mut app, m::LEVEL_SKY_WEATHER, json!({"words": "raining at dusk"}));
    assert_eq!((&rain["is"], &rain["weather"]), (&json!("Rain, 18:10"), &json!("rain")));
    let kept = starter_map::sky::read(&sources(&t)).unwrap().expect("it is in the package");
    assert_eq!(Some(&kept), app.level_sky());

    assert_eq!(call(&mut api, &mut app, m::LEVEL_SKY_STATE, json!({}))["before"], json!(null), "it had none of its own");
    let storm = call(&mut api, &mut app, m::LEVEL_SKY_WEATHER, json!({"weather": "storm", "amount": 1.0, "locked": ["wind"]}));
    assert_eq!((&storm["weather"], &storm["locked"]), (&json!("storm"), &json!(["wind"])));
    let rows = storm["rows"].as_array().unwrap();
    assert!(rows.contains(&json!("lightning")) && !rows.contains(&json!("wind")), "{rows:?}");
    assert_eq!(call(&mut api, &mut app, m::LEVEL_SKY_STATE, json!({}))["before"], json!("Rain, 18:10"));
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    assert_eq!(app.weather_said().as_deref(), Some("Rain, 18:10"));

    for bad in [json!({}), json!({"words": "elephants"}), json!({"weather": "soup"}), json!({"weather": "rain", "amount": 2}), json!({"locked": ["roof"]}), json!({"words": "rain", "hour": 3})] {
        assert_eq!(code_of(api.call(&mut app, m::LEVEL_SKY_WEATHER, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    let some = call(&mut api, &mut app, m::LEVEL_SKY_WEATHER, json!({"words": "snow and elephants"}));
    assert_eq!(some["weather"], json!("snow"));
    assert!(some["notes"].to_string().contains("elephants"), "{some}");
}
