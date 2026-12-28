//! `env.get` and `env.set` (docs/apps/studio/light-lens.md, "Time of day")
//! over the invented tree of `bench_tests`, with a stubbed game: what the
//! link published and the parameters the game listed.

use super::bench_tests::ready;
use super::*;
use crate::app::environment::{PERIOD_PARAM, START_PARAM};
use crate::play::engine::Lighting;

/// The local package `mine` as the edit target: a save of the environment
/// is for it.
fn target(api: &mut Api, app: &mut App) {
    call(api, app, m::PACKAGE_NEW, json!({"id": "mine", "name": "mine"}));
    call(api, app, m::PACKAGE_TARGET, json!({"id": "mine"}));
}

/// No game: a read answers, a change goes in the draft (Studio's viewport
/// previews it) with nothing sent, and a save is read back.
#[test]
fn without_a_game_env_changes_the_draft_and_saves() {
    let t = Temp::new("env-no-game");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);

    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["map"], "example");
    assert_eq!(v["saved"], Value::Null);
    assert_eq!(v["draft"]["cycle"], "static");
    assert_eq!(v["presets"].as_array().unwrap().len(), 4);

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"time": 18.0}));
    assert_eq!((v["draft"]["hour"].clone(), v["clock"].clone()), (json!(18.0), json!("18:00")));
    let clock = v["sent"]["params"].as_array().unwrap().iter().find(|p| p["name"] == START_PARAM).cloned().unwrap();
    assert_eq!(clock["value"], json!(18.0), "the clock goes straight into the renderer's state");
    for bad in [json!({"cloud_cover": 1.5}), json!({"cloud_cover": -0.1})] {
        assert_eq!(code_of(api.call(&mut app, m::ENV_SET, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "cycle", "period_minutes": 30.0, "time": 5.5, "save": true}));
    assert!(v["sent"]["params"].as_array().unwrap().iter().any(|p| p["name"] == START_PARAM));
    assert!(v["saved_to"].as_str().unwrap().ends_with("example.json"), "{v}");
    assert_eq!(v["saved"]["cycle"], "cycle");
    assert_eq!(v["saved"]["start_hour"], 5.5);
    assert_eq!(v["dirty"], false);
    assert_eq!(v["saved_package"], "mine", "the save is for the edit target: {v}");
    assert_eq!(v["saved"]["package"], "mine");
    let text = std::fs::read_to_string(sky_light::environment::path(&app.data_root(), "example")).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["package"], "mine", "{text}");

    // Read again by a fresh section: the store has it.
    app.pairing.environment = Default::default();
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["draft"]["period_minutes"], 30.0);

    for bad in [json!({"time": 25.0, "save": true}), json!({"cycle": "spin", "save": true}), json!({"strength": 9, "save": true})] {
        assert_eq!(code_of(api.call(&mut app, m::ENV_SET, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

/// A file saved before the `package` field reads, and its next save names
/// the edit target.
#[test]
fn an_old_environment_file_reads_and_its_save_names_the_package() {
    let t = Temp::new("env-old-file");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);
    let file = sky_light::environment::path(&app.data_root(), "example");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, r#"{"cycle": "static", "hour": 7.0, "strength": 1.2}"#).unwrap();
    app.pairing.environment = Default::default();

    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["saved"]["hour"], 7.0, "{v}");
    assert!(v["saved"].get("package").is_none(), "no package in the old file: {v}");
    assert_eq!(v["dirty"], false);

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"save": true}));
    assert_eq!(v["saved_package"], "mine", "{v}");
    assert_eq!(v["dirty"], false, "the package is the save's, not an edit");
    let text = std::fs::read_to_string(&file).unwrap();
    let saved: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((saved["package"].clone(), saved["hour"].clone()), (json!("mine"), json!(7.0)), "{text}");
}

/// With no edit target a save goes to Unsorted (`scratch`): the file names
/// it as its `package`, and nothing asks.
#[test]
fn an_environment_save_with_no_edit_target_saves_to_unsorted() {
    let t = Temp::new("env-no-target");
    let (mut app, mut api) = ready(&t);
    let file = sky_light::environment::path(&app.data_root(), "example");

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"time": 9.0, "save": true}));
    assert_eq!(v["saved_package"], "scratch", "{v}");
    assert!(app.data_root().join("packages/scratch/package.toml").is_file(), "Unsorted is made");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["package"], "scratch", "{saved}");
    let v = call(&mut api, &mut app, m::ENV_SKY, json!({"save": true}));
    assert_eq!(v["saved_package"], "scratch", "{v}");
    std::fs::remove_file(&file).unwrap();

    // A change without a save still goes in the draft.
    let v = call(&mut api, &mut app, m::ENV_SET, json!({"time": 9.0}));
    assert_eq!(v["draft"]["hour"], 9.0);
    assert!(!file.exists());
}

/// A static hour is the renderer's clock under Lighting Dynamic, a cycle is
/// the two params, a scripted map refuses a time: all written into Studio's
/// own state, with no game.
#[test]
fn env_sets_the_sun_and_the_cycle_in_studios_own_state() {
    let t = Temp::new("env-own-state");
    let (mut app, mut api) = ready(&t);
    // Studio starts under Dynamic; nothing chose it yet.
    app.pairing.engine.lighting = None;
    let hub = hot_render::global();

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"time": 12.0}));
    assert_eq!(v["sent"]["lighting"], "dynamic");
    assert_eq!(app.pairing.engine.lighting, Some(Lighting::Dynamic));
    assert_eq!((hub.param(START_PARAM), hub.param(PERIOD_PARAM)), (Some(12.0), Some(0.0)));
    assert_eq!(v["clock"], "12:00");

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "cycle", "period_minutes": 20.0, "start_hour": 6.0}));
    assert_eq!(v["draft"]["cycle"], "cycle");
    assert_eq!(hub.param(START_PARAM), Some(6.0));
    let speed = hub.param(PERIOD_PARAM).unwrap();
    assert!((speed - crate::app::environment::speed_of(20.0) as f32).abs() < 1e-6, "{speed}");

    call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "scripted"}));
    assert_eq!(hub.param(PERIOD_PARAM), Some(0.0), "a scripted map's clock stands");
    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, json!({"time": 9.0}))), code::REFUSED);
}

/// `env.sun`, the drag's equivalent: with the sky's sun known, a sun on the
/// day's path takes its hour; off it the sun is custom until a time or
/// `own_sun`. The renderer gets the Sun strip's angles; a scripted map
/// refuses.
#[test]
fn env_sun_takes_the_paths_hour_or_stands_as_a_custom_sun() {
    use crate::app::environment as env;
    let t = Temp::new("env-sun");
    let (mut app, mut api) = ready(&t);
    call(&mut api, &mut app, m::ENV_GET, json!({}));
    // The invented level's sky: a sun 60 degrees up at yaw 30.
    let tag = env::dir_of([30.0, 60.0]);
    app.pairing.environment.tag_sun = Some(((app.tags.rev(), app.session.world_rev()), Some((tag, [1.0; 3]))));
    let world = env::world(&mut app);

    let on = env::angles_of(world.sun_at(tag, 9.0).0);
    let v = call(&mut api, &mut app, m::ENV_SUN, json!({"yaw": on[0], "pitch": on[1]}));
    assert!((v["path_hour"].as_f64().unwrap() - 9.0).abs() < 0.05, "{v}");
    assert_eq!(v["custom_sun"], Value::Null);
    assert_eq!(v["day_sun"]["on_path"], true);

    let v = call(&mut api, &mut app, m::ENV_SUN, json!({"yaw": 30.0, "pitch": 10.0}));
    assert_eq!(v["path_hour"], Value::Null, "50 degrees off the path: custom");
    assert_eq!(v["custom_sun"]["pitch"], 10.0);
    assert_eq!(v["day_sun"]["on_path"], false);
    assert!((v["day_sun"]["pitch"].as_f64().unwrap() - 10.0).abs() < 1e-3);
    let v = call(&mut api, &mut app, m::ENV_SET, json!({"own_sun": true}));
    assert_eq!(v["custom_sun"], Value::Null, "own_sun drops the custom sun");

    for bad in [json!({"yaw": 10.0}), json!({"yaw": 10.0, "pitch": 95.0})] {
        assert_eq!(code_of(api.call(&mut app, m::ENV_SUN, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }

    // The custom sun goes out as the Sun strip's yaw and pitch, and the clock stops.
    let v = call(&mut api, &mut app, m::ENV_SUN, json!({"yaw": 30.0, "pitch": 10.0}));
    assert_eq!(v["sent"]["sun"]["pitch"], 10.0, "{v}");
    assert_eq!(v["sent"]["params"][0]["name"], PERIOD_PARAM, "the clock stops");
    let sun = app.pairing.engine.sun.take().unwrap();
    assert!((sun["yaw"].as_f64().unwrap() - 30.0).abs() < 1e-3, "{sun}");

    call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "scripted"}));
    assert_eq!(code_of(api.call(&mut app, m::ENV_SUN, json!({"yaw": 0.0, "pitch": 45.0}))), code::REFUSED);
}

/// The level frame's inputs, read each frame (`app::environment::level_inputs`),
/// follow `env.set` and `env.sun` at once: the hour, then the custom sun's
/// angles, under Lighting Dynamic; the frame's look puts that sun in force.
#[test]
fn the_level_frame_follows_env_set_and_env_sun_under_dynamic() {
    use crate::app::environment::level_inputs;
    use level_frame::Sun;
    let t = Temp::new("env-frame");
    let (mut app, mut api) = ready(&t);
    app.pairing.engine.lighting = None;
    let now = timeline::host_clock::Instant::now();

    call(&mut api, &mut app, m::ENV_SET, json!({"time": 18.0}));
    let inputs = level_inputs(&mut app, now);
    assert_eq!((inputs.sun, inputs.lighting), (Sun::Hour(18.0), native_render::Lighting::Dynamic));

    call(&mut api, &mut app, m::ENV_SUN, json!({"yaw": 30.0, "pitch": 10.0}));
    let Sun::Angles([yaw, pitch]) = level_inputs(&mut app, now).sun else { panic!("a custom sun") };
    assert!((yaw - 30.0).abs() < 1e-3 && (pitch - 10.0).abs() < 1e-3, "{yaw} {pitch}");

    call(&mut api, &mut app, m::ENV_SET, json!({"time": 6.0}));
    assert_eq!(level_inputs(&mut app, now).sun, Sun::Hour(6.0), "a time drops the custom sun");
}

/// A `content/sky` package of the test's own with only its header.
fn sky_package(t: &Temp, app: &mut App) -> std::path::PathBuf {
    let sky = t.0.join("sky");
    std::fs::create_dir_all(sky.join("tags")).unwrap();
    std::fs::write(sky.join("package.toml"), "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n").unwrap();
    app.pairing.engine.sky_package = Some(sky.clone());
    sky
}

/// The cloud cover is the map's `clds` tag: refused on a map with none;
/// once an item gives the map one, a change is kept over the source while
/// the open map holds no tag, and `save` writes it into the source.
#[test]
fn env_cloud_cover_edits_the_clds_tag_and_saves_its_source() {
    let t = Temp::new("env-clouds");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);
    let sky = sky_package(&t, &mut app);
    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, json!({"cloud_cover": 0.8}))), code::REFUSED, "no clds tag");
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!((v["cloud_cover"].clone(), v["clouds"]["can_add"].clone()), (Value::Null, json!(true)), "{v}");

    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["cloud_cover"].as_f64().map(|c| (c * 100.0).round()), Some(35.0), "the defaults: {v}");
    let v = call(&mut api, &mut app, m::ENV_SET, json!({"cloud_cover": 0.8, "save": true}));
    assert_eq!(v["tags"]["clouds"], "draft", "the open map holds no clds tag yet: {v}");
    assert_eq!(v["tags_saved"].as_array().map(Vec::len), Some(1), "{v}");
    let text = std::fs::read_to_string(sky.join("tags/example.clds.yaml")).unwrap();
    assert!(text.contains("  coverage: 0.8\n"), "{text}");

    app.pairing.environment = Default::default();
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["cloud_cover"].as_f64().map(|c| (c * 10.0).round()), Some(8.0), "read back from the source: {v}");
    assert_eq!(v["clouds"]["changed"], json!([]));
    assert_eq!(code_of(api.call(&mut app, m::CLOUDS_SAVE, json!({}))), code::REFUSED, "nothing changed");
}

/// The world is the map's `wrld` tag: `env.set {world}` edits it (kept
/// over the source while the open map holds none), `save` writes the
/// source, and the time bar's Real time follows its day.
#[test]
fn env_world_edits_the_wrld_tag_and_real_time_follows_its_day() {
    let t = Temp::new("env-world");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);
    let sky = sky_package(&t, &mut app);
    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, json!({"world": {"kind": "ring"}}))), code::REFUSED, "no wrld tag");
    let mut manifest = std::fs::read_to_string(sky.join("package.toml")).unwrap();
    manifest.push_str("\n[[item]]\nkind = \"tag\"\nsource = \"tags/example.wrld.yaml\"\ntag = 'sky\\world'\nmaps = [\"example\"]\n");
    std::fs::write(sky.join("package.toml"), manifest).unwrap();
    std::fs::write(sky.join("tags/example.wrld.yaml"), "# a ring\nfields:\n  kind: ring\n").unwrap();
    app.pairing.environment = Default::default();

    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["world"], "ring", "{v}");
    assert_eq!(v["speeds"][4]["period_minutes"], 75.0, "a ring's day is 1.25 hours: {v}");
    let v = call(&mut api, &mut app, m::ENV_SET, json!({"world": {"day_length_hours": 2.0}, "save": true}));
    assert_eq!(v["tags"]["world"], "draft", "{v}");
    assert_eq!(v["speeds"][4]["period_minutes"], 120.0, "{v}");
    let text = std::fs::read_to_string(sky.join("tags/example.wrld.yaml")).unwrap();
    assert_eq!(text, "# a ring\nfields:\n  kind: ring\n  flags: [own_day_length]\n  day_length_hours: 2.0\n");
    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, json!({"world": {"latitude": 10.0}}))), code::INVALID_PARAMS, "a latitude means nothing on a ring");
}

/// Every cloud edit puts its layer in the state the renderer reads
/// (`sky_clouds::get`, what the game's cloud pass, the editor's picture
/// and the World viewport take) as it is made, an undo puts the old one
/// back, and the picture drawn from that state changes with the coverage
/// (the GPU half skipped with no GPU).
#[test]
fn a_cloud_edit_is_the_layer_the_renderer_reads_that_frame() {
    use crate::app::clouds;
    let _turn = crate::app::clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-cloud-live");
    let (mut app, mut api) = ready(&t);
    sky_package(&t, &mut app);
    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));
    let read = || sky_clouds::get().expect("a layer in force");

    clouds::set_cover(&mut app, Some(0.05), true).unwrap();
    assert_eq!(read().coverage, 0.05, "the edit is in force the moment it is made");
    clouds::set_fields(&mut app, &[("altitude", Some(1234.0))], "clouds base", true).unwrap();
    assert_eq!(read().altitude, 1234.0);
    clouds::set_cover(&mut app, Some(0.9), true).unwrap();
    assert_eq!(read().coverage, 0.9);
    assert!(app.environment_step(true));
    assert_eq!((read().coverage, read().altitude), (0.05, 1234.0), "an undo puts the old layer back");
    assert!(app.environment_step(false));
    assert_eq!(read().coverage, 0.9, "and Redo the new one");

    let out = t.0.join("full.png");
    let full = match api.call(&mut app, m::CLOUDS_RENDER, json!({"path": out, "size": [96, 54], "pitch": 25.0})) {
        Err(e) if e.code == code::NO_GPU => return,
        r => r.unwrap_or_else(|e| panic!("{e}")),
    };
    clouds::set_cover(&mut app, Some(0.05), true).unwrap();
    let thin = call(&mut api, &mut app, m::CLOUDS_RENDER, json!({"path": t.0.join("thin.png"), "size": [96, 54], "pitch": 25.0}));
    let share = |v: &Value| v["cloud_share"].as_f64().unwrap();
    assert!(share(&full) > share(&thin), "more coverage, more cloud in the picture: {full} {thin}");
}

/// The clouds with depth are taken hold of in the sky, hidden and shown for a
/// moment (`app::clouds_hands`, `app::clouds`): a drag is one step of Undo,
/// a drag that is put back is none, and hiding changes nothing that is kept.
#[test]
fn the_clouds_are_dragged_in_the_sky_and_hidden_from_it() {
    use crate::app::clouds;
    use crate::app::sky_list::{Arrange, Item, Turns};
    let _turn = crate::app::clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-cloud-hands");
    let (mut app, mut api) = ready(&t);
    sky_package(&t, &mut app);
    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));
    clouds::set_fields(&mut app, &[("altitude", Some(2_000.0)), ("own_place", Some(1.0))], "clouds", true).unwrap();
    let was = clouds::drawn(&mut app).unwrap();
    app.sky_pick(vec![Item::Volume]);
    app.sky_list.turns = Turns::Picked;

    let way = |round: f32| sky_edit::way(round, 40.0);
    for put_back in [true, false] {
        app.sky_turn_begin(way(0.0)).unwrap();
        for round in [2.0, 6.0, 10.0] {
            app.sky_turn_to(way(round), false).unwrap();
        }
        assert_ne!(clouds::drawn(&mut app).unwrap().offset, was.offset);
        app.sky_turn_end(put_back).unwrap();
        assert!(!app.sky_turning());
        assert_eq!(clouds::drawn(&mut app).unwrap().offset == was.offset, put_back);
    }
    assert!(app.environment_step(true));
    assert_eq!(clouds::drawn(&mut app).unwrap(), was, "the whole drag is one step");

    app.sky_arrange(&Arrange::Hide(true)).unwrap();
    assert_eq!((clouds::drawn(&mut app), clouds::hidden(&app)), (None, true));
    assert!(app.sky_rows().iter().any(|row| row.item == Item::Volume && row.hidden), "its row is still there");
    let tag = clouds::find(&mut app).unwrap();
    assert_eq!(clouds::now(&mut app, &tag), Some(was), "the level keeps them");
    app.sky_arrange(&Arrange::ShowAll).unwrap();
    assert_eq!(clouds::drawn(&mut app), Some(was));

    let other = sky_clouds::SkyClouds { coverage: 0.77, ..was };
    clouds::show_now(&mut app, other);
    assert_eq!(clouds::drawn(&mut app), Some(other));
    assert_eq!(clouds::now(&mut app, &tag), Some(was), "what is shown for a moment is not kept");
    clouds::show_over(&mut app);
    assert_eq!(clouds::drawn(&mut app), Some(was));

    clouds::set_fields(&mut app, &[("own_place", Some(0.0))], "clouds", true).unwrap();
    sky_clouds::note_drawn(true, true);
    let held = app.sky_turn_begin(way(0.0));
    sky_clouds::note_drawn(false, false);
    assert!(held.is_err(), "the painted sky places them");
}

/// An item with no `clds` tag in the open map draws at once: Add clouds
/// puts the source's layer in force with no build, and a field edited in
/// the yaml on disk is the layer the next frame draws.
#[test]
fn clouds_added_to_a_scenario_draw_now_and_follow_their_yaml() {
    use crate::app::clouds;
    let _turn = crate::app::clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-cloud-yaml");
    let (mut app, mut api) = ready(&t);
    let sky = sky_package(&t, &mut app);
    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));
    let drawn = clouds::drawn(&mut app).expect("the layer draws with no build");
    assert_eq!(clouds::find(&mut app).unwrap().doc, None, "the open map holds no clds tag");
    let file = sky.join("tags/example.clds.yaml");
    let text = std::fs::read_to_string(&file).unwrap();
    let was = format!("  coverage: {:?}\n", drawn.coverage);
    assert!(text.contains(&was), "{was:?} in {text}");
    std::fs::write(&file, text.replace(&was, "  coverage: 0.25\n")).unwrap();
    // The stamp is the file's mtime: make sure it moves on coarse clocks.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
    assert_eq!(clouds::drawn(&mut app).unwrap().coverage, 0.25, "the yaml's edit is the layer drawn");
}

/// `clouds.style` puts a style on the map's `clds` tag (refused on a map
/// with none; an unknown name is named), the save writes its shape into
/// the source, and `clouds.render` draws the layer in 3D as a PNG whose
/// clouds change the plain sky (skipped with no GPU).
#[test]
fn clouds_style_shapes_the_clds_tag_and_render_draws_it() {
    let _turn = crate::app::clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-cloud-style");
    let (mut app, mut api) = ready(&t);
    let sky = sky_package(&t, &mut app);
    assert_eq!(code_of(api.call(&mut app, m::CLOUDS_STYLE, json!({"name": "cumulus"}))), code::REFUSED, "no clds tag");
    let out = t.0.join("clouds.png");
    let refused = api.call(&mut app, m::CLOUDS_RENDER, json!({"path": out, "size": [96, 54]}));
    assert!(matches!(code_of(refused), code::REFUSED | code::NO_GPU), "no clds tag");
    let v = call(&mut api, &mut app, m::CLOUDS_STYLE, json!({}));
    assert_eq!(v["styles"].as_array().map(Vec::len), Some(9), "{v}");
    assert_eq!(v["styles"][1]["label"], "Nimbus");

    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));
    assert_eq!(code_of(api.call(&mut app, m::CLOUDS_STYLE, json!({"name": "mammatus"}))), code::INVALID_PARAMS);
    let v = call(&mut api, &mut app, m::CLOUDS_STYLE, json!({"name": "cumulonimbus"}));
    assert_eq!((v["style"].clone(), v["wrote"].clone()), (json!("cumulonimbus"), json!("draft")), "the open map holds no clds tag yet: {v}");
    assert_eq!((v["layer"]["cloud_type"].clone(), v["layer"]["thickness"].clone()), (json!(1.0), json!(3600.0)), "{v}");
    let e = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(e["cloud_cover"], json!(0.5), "{e}");

    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"write": true}));
    let text = std::fs::read_to_string(sky.join("tags/example.clds.yaml")).unwrap();
    for line in ["  cloud_type: 1.0\n", "  thickness: 3600.0\n", "  coverage: 0.5\n"] {
        assert!(text.contains(line), "{line:?} in {text}");
    }
    let (saved, _) = sky_clouds::tag::read_source(&text).unwrap();
    assert_eq!(crate::app::clouds_style::matching(&saved), Some("cumulonimbus"));

    let r = match api.call(&mut app, m::CLOUDS_RENDER, json!({"path": out, "size": [96, 54], "pitch": 25.0})) {
        Err(e) if e.code == code::NO_GPU => return,
        r => r.unwrap_or_else(|e| panic!("{e}")),
    };
    assert_eq!((r["width"].clone(), r["height"].clone()), (json!(96), json!(54)), "{r}");
    assert!(out.exists());
    assert!(r["cloud_share"].as_f64().is_some_and(|s| s > 0.01), "the clouds show: {r}");
    let clear = call(&mut api, &mut app, m::CLOUDS_RENDER, json!({"path": t.0.join("clear.png"), "size": [96, 54], "style": "clear"}));
    assert!(clear["cloud_share"].as_f64().is_some_and(|s| s < r["cloud_share"].as_f64().unwrap()), "clear draws less: {clear}");
    assert_eq!(code_of(api.call(&mut app, m::CLOUDS_RENDER, json!({"path": out, "style": "mammatus"}))), code::INVALID_PARAMS);
}

/// The cover slider (the time bar's, `clouds::set_cover`, and `env.set
/// {cloud_cover}`): the draft and Studio's preview move; more cover is a
/// dimmer, greyer sun and a cooler sky light in the layer, and back at the
/// source's cover the light is the source's. While the open map holds no
/// `clds` tag the edit is the draft, and it is put in force as
/// `clouds.<field>` over the map's layer, one set a drag frame; back at
/// the source's value the overrides are reset, as they are when the map
/// changes.
#[test]
fn the_cover_slider_writes_the_coverage_and_puts_it_in_force() {
    use crate::app::clouds::{self, Wrote};
    let _turn = crate::app::clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-cover-live");
    let (mut app, mut api) = ready(&t);
    sky_package(&t, &mut app);
    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));
    let source = sky_clouds::SkyClouds::default();

    // Studio's own preview follows the draft.
    assert_eq!(clouds::set_cover(&mut app, Some(0.9), true), Ok(Wrote::Draft));
    assert_eq!(clouds::cover_over_built(&mut app), Some((0.9, source.coverage)), "the viewport's preview takes the new cover");
    let draft = &app.pairing.environment.draft.clouds;
    assert!(draft["sun_strength"] < source.sun_strength, "a dimmer sun: {draft:?}");
    let ambient = [draft["ambient.r"] / source.ambient[0], draft["ambient.b"] / source.ambient[2]];
    assert!(ambient[0] < ambient[1] && ambient[1] <= 1.0, "a cooler, dimmer sky light: {draft:?}");
    assert!(draft["sun_tint.r"] / source.sun_tint[0] < draft["sun_tint.b"] / source.sun_tint[2], "a greyer sun: {draft:?}");
    assert_eq!(clouds::set_cover(&mut app, Some(source.coverage), false), Ok(Wrote::Draft));
    assert!(app.pairing.environment.draft.clouds.is_empty(), "back at the source's cover, the source's light: {:?}", app.pairing.environment.draft.clouds);

    // The draft's cloud fields are the renderer's overrides over the map's
    // layer, in Studio's own state, at each edit.
    let hub = hot_render::global();
    let field = |name: &str| hub.param(name).filter(|v| v.is_finite());

    assert_eq!(clouds::set_cover(&mut app, Some(0.5), true), Ok(Wrote::Draft));
    assert_eq!(clouds::set_cover(&mut app, Some(0.75), false), Ok(Wrote::Draft));
    assert_eq!(clouds::cover(&mut app), Some((0.75, true)));
    assert_eq!(app.pairing.environment.draft.clouds.get("coverage").copied(), Some(0.75));
    assert_eq!(field("clouds.coverage"), Some(0.75), "the last change is in force");
    assert!(field("clouds.sun_strength").is_some(), "the weather goes too");
    assert!(app.pairing.environment.cloud_live.contains(&"clouds.coverage".to_owned()));
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["cloud_cover"], json!(0.75), "{v}");

    assert_eq!(clouds::set_cover(&mut app, None, false), Ok(Wrote::Draft));
    assert_eq!(field("clouds.coverage"), None, "back at the source's: the override is reset");
    assert!(app.pairing.environment.cloud_live.is_empty(), "{:?}", app.pairing.environment.cloud_live);

    call(&mut api, &mut app, m::ENV_SET, json!({"cloud_cover": 1.0}));
    assert_eq!(field("clouds.coverage"), Some(1.0), "env.set");

    // Another map: the overrides are reset.
    app.pairing.environment.map = Some("elsewhere".into());
    let _ = crate::app::environment::ensure(&mut app);
    assert_eq!(field("clouds.coverage"), None, "another map");
    assert!(app.pairing.environment.cloud_live.is_empty());
}

/// What the viewport draws is what the Clouds panel says: a map with no
/// layer draws none whatever else sits in the renderer's state (a layer a
/// map load left, a saved file's fields, the draft's overrides), and Remove
/// clears every one of them at once, not from the map's next build.
#[test]
fn the_viewport_draws_the_layer_the_panel_names_and_remove_clears_every_source() {
    use crate::app::clouds;
    let _turn = crate::app::clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-cloud-truth");
    let (mut app, mut api) = ready(&t);
    sky_package(&t, &mut app);
    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));

    // The map's layer is what draws; edits over it are overrides.
    clouds::sync(&mut app);
    assert_eq!(sky_clouds::loaded(), clouds::drawn(&mut app));
    assert!(sky_clouds::loaded().is_some(), "the map has its layer");
    // The open map was not built with it, so the game is sent it.
    assert!(!clouds::in_the_map(&mut app));
    assert_eq!(clouds::set_cover(&mut app, Some(0.9), true), Ok(clouds::Wrote::Draft));
    assert!(clouds::drawn(&mut app).is_some());
    sky_clouds::set_override("density", Some(0.3)).unwrap();
    let names = clouds::overrides(&app);
    assert!(names.contains(&"clouds.coverage".to_owned()) && names.contains(&"clouds.density".to_owned()), "{names:?}");

    // Remove: no layer, no override, nothing left to bring it back.
    clouds::remove(&mut app).unwrap();
    assert_eq!(sky_clouds::loaded(), None, "the layer is out of the renderer at once");
    assert_eq!(sky_clouds::get(), None);
    assert!(clouds::overrides(&app).is_empty(), "{:?}", clouds::overrides(&app));
    assert!(sky_clouds::overrides().iter().all(|(n, _)| *n != "coverage" && *n != "density"), "{:?}", sky_clouds::overrides());
    assert!(app.pairing.environment.cloud_live.is_empty());
    clouds::sync(&mut app);
    assert_eq!(sky_clouds::get(), None, "a frame's sync keeps it so");

    // Something else puts a layer in force (a map load, an earlier map):
    // the next sync takes it away, as the panel says there is none.
    sky_clouds::set(Some(sky_clouds::SkyClouds::default()));
    clouds::sync(&mut app);
    assert_eq!(sky_clouds::get(), None, "the panel says no clouds");

    // Overrides with no layer draw nothing either.
    sky_clouds::set_override("coverage", Some(1.0)).unwrap();
    assert_eq!(sky_clouds::get(), None, "an override alone is not a layer");
    clouds::clear_overrides(&mut app);

    // Add brings the layer back.
    clouds::add(&mut app).unwrap();
    clouds::sync(&mut app);
    assert!(sky_clouds::get().is_some(), "Add draws it again");
    sky_clouds::set(None);
}

/// Cmd+Z in the Sky tool takes back its own last edit, whatever
/// kind and however it was made (a value typed into a dial commits as one
/// change, so it is a step the moment it lands), and Cmd+Shift+Z puts it
/// back. Nothing waits for a game or for a field to let go.
#[test]
fn undo_takes_back_the_last_environment_edit_and_redo_puts_it_back() {
    use crate::app::environment as env;
    use crate::app::environment_undo as undo;
    use crate::app::level_tab::LevelTab;
    let t = Temp::new("env-undo");
    let (mut app, mut api) = ready(&t);
    call(&mut api, &mut app, m::ENV_GET, json!({}));
    app.choose_level_tab(LevelTab::Environment);
    assert_eq!(app.level_tab(), Some(LevelTab::Environment));
    assert!(!app.can_undo() || !app.pairing.environment.history.can_undo(), "nothing made yet");

    let set = |app: &App, name: &str| app.pairing.engine.param(name).map(|r| (r["set"].as_bool().unwrap(), r["value"].as_f64().unwrap()));
    undo::set_dial(&mut app, "sky.authored", Some(0.25));
    undo::set_dial(&mut app, "atmo.mie", Some(2.0));
    env::set_hour(&mut app, 18.0).unwrap();
    assert_eq!(set(&app, "atmo.mie"), Some((true, 2.0)));
    assert_eq!(hot_render::global().param(START_PARAM), Some(18.0), "the clock is the renderer's");
    assert!(app.can_undo());

    app.dispatch(crate::app::Action::Undo);
    assert_eq!(app.pairing.environment.draft.hour, None, "the hour is taken back");
    assert!(hot_render::global().param(START_PARAM).is_some_and(f32::is_nan), "and the renderer's clock with it");
    assert_eq!(set(&app, "atmo.mie"), Some((true, 2.0)), "the dials before it stay");

    app.dispatch(crate::app::Action::Undo);
    assert_eq!(set(&app, "atmo.mie").map(|s| s.0), Some(false), "the typed dial is taken back at once");
    assert!(native_render::atmosphere::overrides().iter().all(|(n, _)| *n != "atmo.mie"));

    app.dispatch(crate::app::Action::Redo);
    assert_eq!(set(&app, "atmo.mie"), Some((true, 2.0)), "redo puts it back");
    assert!(native_render::atmosphere::overrides().iter().any(|(n, v)| *n == "atmo.mie" && *v == 2.0));

    app.dispatch(crate::app::Action::Undo);
    app.dispatch(crate::app::Action::Undo);
    assert_eq!(set(&app, "sky.authored").map(|s| s.0), Some(false));
    assert!(!app.pairing.environment.history.can_undo());
}

/// A world edit moves the sky with no game: the `wrld` tag's values are put
/// in force as the renderer's world at the edit (`day_cycle::world`, which
/// the sun, the moon and the stars read), and Cmd+Z puts the old world
/// back there too.
#[test]
fn a_world_edit_changes_the_world_the_sky_reads_and_undo_changes_it_back() {
    use crate::app::level_tab::LevelTab;
    use native_render::day_cycle;
    let t = Temp::new("env-world-sky");
    let (mut app, mut api) = ready(&t);
    let sky = sky_package(&t, &mut app);
    let mut manifest = std::fs::read_to_string(sky.join("package.toml")).unwrap();
    manifest.push_str("\n[[item]]\nkind = \"tag\"\nsource = \"tags/example.wrld.yaml\"\ntag = 'sky\\world'\nmaps = [\"example\"]\n");
    std::fs::write(sky.join("package.toml"), manifest).unwrap();
    std::fs::write(sky.join("tags/example.wrld.yaml"), "# a planet\nfields:\n  kind: planet\n").unwrap();
    app.pairing.environment = Default::default();
    app.choose_level_tab(LevelTab::Environment);

    call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(day_cycle::world().kind, day_cycle::Kind::Planet, "the map's own world is in force once it opens");
    let before = day_cycle::generation();
    call(&mut api, &mut app, m::ENV_SET, json!({"world": {"kind": "ring", "day_length_hours": 2.0}}));
    let w = day_cycle::world();
    assert_eq!((w.kind, w.day_length_hours), (day_cycle::Kind::Ring, 2.0), "the sky reads the edited world");
    assert!(day_cycle::generation() > before, "its caches key on a new generation");

    app.dispatch(crate::app::Action::Undo);
    assert_eq!(day_cycle::world().kind, day_cycle::Kind::Planet, "Cmd+Z puts the old world back in the sky");
    app.dispatch(crate::app::Action::Redo);
    assert_eq!(day_cycle::world().kind, day_cycle::Kind::Ring);
}

/// `env.sky`: the map's sky is the original until chosen; the 3D sky reads
/// its ring, one planet and one moon from the level's own sky model (a
/// fourth sphere is left), is in Studio's renderer at once, edits a body
/// by its fields, saves with the map's environment and switches back with
/// the bodies kept. A level whose sky names no body refuses the 3D sky.
#[test]
fn env_sky_rebuilds_the_levels_own_sky_and_switches_back() {
    use native_render::{day_cycle, sky_bodies};
    use scenario_edit::scene::{Image, Mesh, Scene, SceneSky, SkyPart};
    let t = Temp::new("env-sky");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);
    let unit = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|c| c / l)
    };
    // An arch about +x, a planet quad low in the west, a moon, and a third
    // sphere the sky has no place for.
    let arch: Vec<[f32; 3]> = (0..=36)
        .flat_map(|i| {
            let e = (i as f32 * 5.0).to_radians();
            [unit([0.015, e.cos(), e.sin()]), unit([-0.015, e.cos(), e.sin()])]
        })
        .collect();
    let quad = |c: [f32; 3], h: f32| -> Vec<[f32; 3]> {
        [(-h, -h), (h, -h), (h, h), (-h, h)].iter().map(|(a, b)| unit([c[0] + a, c[1], c[2] + b])).collect()
    };
    let white = Image { width: 2, height: 2, rgba: vec![200; 16] };
    let part = |shader: &str, directions: Vec<[f32; 3]>| SkyPart { shader: shader.into(), directions, texture: Some(0), corners: Vec::new(), bitmap: None };
    let scene = Scene {
        textures: vec![white],
        sky: Some(SceneSky {
            name: "coagulation".into(),
            mesh: Mesh::default(),
            clear: [0.0; 3],
            parts: vec![
                part(r"skies\coag\shaders\coag_ring", arch),
                part(r"skies\coag\shaders\coag_moon", quad([-1.0, 0.0, 0.1], 0.15)),
                part(r"skies\coag\shaders\coag_moon2", quad([0.0, -1.0, 0.5], 0.03)),
                part(r"skies\coag\shaders\coag_moon3", quad([0.0, 1.0, 0.5], 0.01)),
                part(r"skies\coag\shaders\coag_cloudcover", quad([0.0, 0.0, 1.0], 0.9)),
            ],
        }),
        ..Scene::default()
    };
    app.session.set_scene_for_tests(scene);

    let v = call(&mut api, &mut app, m::ENV_SKY, json!({}));
    assert_eq!(v["sky"]["choice"], "original", "the original sky is the default");
    assert_eq!(v["survey"]["bodies"].as_array().unwrap().len(), 3, "{v}");

    let v = call(&mut api, &mut app, m::ENV_SKY, json!({"choice": "3d"}));
    let kinds: Vec<&str> = v["sky"]["bodies"].as_array().unwrap().iter().map(|b| b["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["ring", "planet", "moon"], "{v}");
    assert_eq!(v["sky"]["bodies"][1]["source"], r"skies\coag\shaders\coag_moon", "the larger sphere is the planet");
    assert!(v["said"].as_str().unwrap().contains("coag_moon3"), "the extra sphere is left: {}", v["said"]);
    // In Studio's renderer at once; the test's scene offers the renderer no
    // painted part, so the bodies are asked for and none is in force.
    assert!(day_cycle::sky_3d() && sky_bodies::wanted_placed().len() == 3, "in ick's renderer at once");
    assert_eq!(app.pairing.engine.lighting, None, "the 3D sky draws under every Lighting: choosing it leaves the Lighting alone");
    let planet_yaw = v["sky"]["bodies"][1]["yaw"].as_f64().unwrap();
    assert!((planet_yaw.rem_euclid(360.0) - 180.0).abs() < 1.0, "where its part is painted: {planet_yaw}");

    let v = call(&mut api, &mut app, m::ENV_SKY, json!({"body": {"index": 1, "pitch": 4.0, "size": 9.0}}));
    assert_eq!((v["sky"]["bodies"][1]["pitch"].clone(), v["sky"]["bodies"][1]["size"].clone()), (json!(4.0), json!(9.0)));
    for bad in [json!({"body": {"index": 1, "size": 99.0}}), json!({"body": {"index": 7, "yaw": 0.0}}), json!({"choice": "flat"})] {
        assert_eq!(code_of(api.call(&mut app, m::ENV_SKY, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    let v = call(&mut api, &mut app, m::ENV_SKY, json!({"save": true}));
    assert!(v["saved_to"].as_str().unwrap().ends_with("example.json"));
    assert_eq!(v["sky"]["dirty"], false);

    // Read again by a fresh section: saved with the map's environment.
    app.pairing.environment = Default::default();
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["sky"]["choice"], "3d");
    assert_eq!(v["sky"]["bodies"][1]["pitch"], 4.0);

    // Back to the original: nothing drawn, the bodies kept for next time.
    let v = call(&mut api, &mut app, m::ENV_SKY, json!({"choice": "original"}));
    assert_eq!(v["sky"]["drawn"], false);
    assert_eq!(v["sky"]["bodies"].as_array().unwrap().len(), 3);
    assert!(!day_cycle::sky_3d());

    // A level whose sky paints no body keeps its original sky.
    app.session.set_scene_for_tests(Scene::default());
    app.pairing.environment = Default::default();
    std::fs::remove_file(sky_light::environment::path(&app.data_root(), "example")).unwrap();
    assert_eq!(code_of(api.call(&mut app, m::ENV_SKY, json!({"choice": "3d"}))), code::REFUSED);
    day_cycle::set_sky_3d(false);
    sky_bodies::set_bodies(&[]);
}

/// The invented level's sky for the preset tests: an arch, a planet, a moon
/// and a cloud card, wearing `coag_*` shaders.
pub(super) fn coag_scene() -> scenario_edit::scene::Scene {
    use scenario_edit::scene::{Image, Mesh, Scene, SceneSky, SkyPart};
    let unit = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|c| c / l)
    };
    let arch: Vec<[f32; 3]> = (0..=36)
        .flat_map(|i| {
            let e = (i as f32 * 5.0).to_radians();
            [unit([0.015, e.cos(), e.sin()]), unit([-0.015, e.cos(), e.sin()])]
        })
        .collect();
    let quad = |c: [f32; 3], h: f32| -> Vec<[f32; 3]> {
        [(-h, -h), (h, -h), (h, h), (-h, h)].iter().map(|(a, b)| unit([c[0] + a, c[1], c[2] + b])).collect()
    };
    let part = |shader: &str, directions: Vec<[f32; 3]>| SkyPart { shader: shader.into(), directions, texture: Some(0), corners: Vec::new(), bitmap: None };
    Scene {
        textures: vec![Image { width: 2, height: 2, rgba: vec![200; 16] }],
        sky: Some(SceneSky {
            name: "coagulation".into(),
            mesh: Mesh::default(),
            clear: [0.0; 3],
            parts: vec![
                part(r"skies\coag\shaders\coag_ring", arch),
                part(r"skies\coag\shaders\coag_moon", quad([-1.0, 0.0, 0.1], 0.15)),
                part(r"skies\coag\shaders\coag_moon2", quad([0.0, -1.0, 0.5], 0.03)),
                part(r"skies\coag\shaders\coag_cloudcover", quad([0.0, 0.0, 1.0], 0.9)),
            ],
        }),
        ..Scene::default()
    }
}

/// A package with two presets: `delta`, this map's own, and `moon_only`,
/// another sky's (Earth), with art by shader name.
pub(super) fn preset_package(t: &Temp, app: &mut App) {
    let sky = sky_package(t, app);
    let mut manifest = std::fs::read_to_string(sky.join("package.toml")).unwrap();
    for (name, maps) in [("delta", "example"), ("moon_only", "zanzibar")] {
        manifest.push_str(&format!("\n[[item]]\nkind = \"sky-preset\"\nsource = \"tags/{name}.skyp.yaml\"\nmaps = [\"{maps}\"]\n"));
    }
    std::fs::write(sky.join("package.toml"), manifest).unwrap();
    let delta = r"format: 1
label: Delta Halo
seed: 'skies\coag'
bodies:
  - {kind: ring, art: {shader: 'skies\coag\shaders\coag_ring'}}
  - {kind: planet, art: {shader: 'skies\coag\shaders\coag_moon'}}
  - {kind: moon, art: {shader: 'skies\coag\shaders\coag_moon2'}}
";
    std::fs::write(sky.join("tags/delta.skyp.yaml"), delta).unwrap();
    let moon = r"format: 1
label: Earth coast
bodies:
  - {kind: moon, art: {shader: 'skies\coag\shaders\coag_moon2'}}
";
    std::fs::write(sky.join("tags/moon_only.skyp.yaml"), moon).unwrap();
}

/// The Sky section's preset picker: `env.sky` lists every preset with its
/// family, bodies, layers and which is the level's own; a pick puts its
/// bodies in the draft and the pick in `sky.preset`; the dials tuned over
/// it and **Reset to preset** back; the pick saves and reads back with the
/// map's environment. The picker's rows come from the same list.
#[test]
fn a_preset_pick_round_trips_and_reset_takes_the_dials_back() {
    use native_render::{day_cycle, sky_bodies};
    let t = Temp::new("env-sky-preset");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);
    preset_package(&t, &mut app);
    app.session.set_scene_for_tests(coag_scene());

    let v = call(&mut api, &mut app, m::ENV_SKY, json!({}));
    let list = v["sky"]["presets"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{v}");
    let delta = list.iter().find(|p| p["name"] == "delta").unwrap();
    assert_eq!((delta["own"].clone(), delta["family"].clone()), (json!(true), json!("Halo 2")));
    assert_eq!(delta["layers"], json!([]), "the painted clouds belong to the level");
    assert_eq!(delta["bodies"], json!(["ring", "planet", "moon"]));
    let other = list.iter().find(|p| p["name"] == "moon_only").unwrap();
    assert_eq!((other["own"].clone(), other["bodies"].clone()), (json!(false), json!(["moon"])));

    // The dialog's rows are those, grouped and searchable.
    crate::app::sky_presets::refresh(&mut app);
    let rows = crate::app::sky_presets::rows_for(&app).unwrap();
    assert_eq!(crate::app::sky_presets::current(&app).map(|e| e.name.as_str()), Some("delta"), "the level's own, until one is picked");
    let groups = crate::app::sky_presets::grouped(&rows, "moon");
    assert_eq!(groups.iter().map(|g| g.entries.len()).sum::<usize>(), 2);

    // Pick, tune, reset.
    let v = call(&mut api, &mut app, m::ENV_SKY, json!({"preset": "delta"}));
    assert_eq!((v["sky"]["choice"].clone(), v["sky"]["preset"].clone()), (json!("3d"), json!("delta")), "{v}");
    let before = v["sky"]["bodies"].clone();
    assert_eq!(before.as_array().unwrap().len(), 3);
    let v = call(&mut api, &mut app, m::ENV_SKY, json!({"body": {"index": 1, "size": 12.0, "pitch": 3.0}}));
    assert_ne!(v["sky"]["bodies"], before, "the dials are overrides on the pick");
    assert_eq!(v["sky"]["preset"], "delta", "tuning keeps the pick");
    assert_eq!((v["sky"]["resolved"].clone(), v["sky"]["edits"].as_array().map(Vec::len)), (json!(true), Some(1)), "a tuned dial is an edit of the part it wears, apart from the pick: {v}");
    crate::app::sky3d::reset_to_preset(&mut app).unwrap();
    let v = call(&mut api, &mut app, m::ENV_SKY, json!({}));
    assert_eq!(v["sky"]["bodies"], before, "Reset to preset: every dial back");
    assert_eq!(v["sky"]["edits"], json!([]), "and no edit left");

    // A request is checked whole before any of it is done: a bad body index
    // after a good pick leaves the draft as it was.
    let was = call(&mut api, &mut app, m::ENV_SKY, json!({}))["sky"].clone();
    let bad = json!({"preset": "moon_only", "body": {"index": 9, "yaw": 1.0}});
    assert_eq!(code_of(api.call(&mut app, m::ENV_SKY, bad)), code::INVALID_PARAMS);
    assert_eq!(call(&mut api, &mut app, m::ENV_SKY, json!({}))["sky"], was, "a refused request changes nothing");
    let both = json!({"preset": "moon_only", "resurvey": true});
    assert_eq!(code_of(api.call(&mut app, m::ENV_SKY, both)), code::REFUSED);

    // A preset that is not this level's draws only the bodies its sky holds.
    let v = call(&mut api, &mut app, m::ENV_SKY, json!({"preset": "moon_only"}));
    assert_eq!(v["sky"]["bodies"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["sky"]["bodies"][0]["kind"], "moon");
    assert_eq!(code_of(api.call(&mut app, m::ENV_SKY, json!({"preset": "nope"}))), code::REFUSED);

    // Save, read again by a fresh section.
    let v = call(&mut api, &mut app, m::ENV_SKY, json!({"save": true}));
    assert_eq!(v["sky"]["dirty"], false);
    app.pairing.environment = Default::default();
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!((v["sky"]["choice"].clone(), v["sky"]["preset"].clone()), (json!("3d"), json!("moon_only")));
    let text = std::fs::read_to_string(sky_light::environment::path(&app.data_root(), "example")).unwrap();
    assert!(text.contains("moon_only"), "{text}");
    day_cycle::set_sky_3d(false);
    sky_bodies::set_bodies(&[]);
}

/// A ring the owner widened past its painted band is kept (a save and a
/// read again leave it), a moon moved out until it is the larger sphere is
/// refused (the renderer would swap the planet and the moon), the distance
/// bar's range follows the radius limits, and a 3D sky with nothing to draw
/// does not save.
#[test]
fn tuned_bodies_keep_their_widths_and_roles_and_an_empty_sky_does_not_save() {
    use native_render::{day_cycle, sky_bodies};
    let t = Temp::new("env-sky-roles");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);
    app.session.set_scene_for_tests(coag_scene());
    let v = call(&mut api, &mut app, m::ENV_SKY, json!({"choice": "3d"}));
    let kinds: Vec<&str> = v["sky"]["bodies"].as_array().unwrap().iter().map(|b| b["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["ring", "planet", "moon"], "{v}");

    let wide = v["sky"]["bodies"][0]["size"].as_f64().unwrap() * 2.0;
    call(&mut api, &mut app, m::ENV_SKY, json!({"body": {"index": 0, "size": wide}, "save": true}));
    app.pairing.environment = Default::default();
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["sky"]["bodies"][0]["size"].as_f64().unwrap(), wide, "a deliberately widened ring is not read as stale");

    let moon = &v["sky"]["bodies"][2];
    let (lo, hi) = (moon["ranges"]["distance_km"][0].as_f64().unwrap(), moon["ranges"]["distance_km"][1].as_f64().unwrap());
    let s = moon["size"].as_f64().unwrap().to_radians().sin();
    // The bar is the slider's: inside the radius limits at this size, and
    // kept off the planet's distance (a moon stays nearer than its planet).
    assert!(lo < hi && lo * s >= 1.0 - 1e-2 && hi * s <= 1_000_000.0 + 1.0, "the bar runs inside the radius limits at this size: {lo} {hi}");
    let planet_before = v["sky"]["bodies"][1].clone();
    assert_eq!(code_of(api.call(&mut app, m::ENV_SKY, json!({"body": {"index": 2, "distance_km": 2_000_000.0}}))), code::INVALID_PARAMS);
    let v = call(&mut api, &mut app, m::ENV_SKY, json!({}));
    assert_eq!(v["sky"]["bodies"][2]["kind"], "moon");
    assert_eq!(v["sky"]["bodies"][1], planet_before, "the refusal changed nothing");

    // Bodies emptied under the 3D sky, with no preset to resolve at load.
    app.pairing.environment.draft.bodies.clear();
    assert_eq!(code_of(api.call(&mut app, m::ENV_SKY, json!({"save": true}))), code::REFUSED);
    day_cycle::set_sky_3d(false);
    sky_bodies::set_bodies(&[]);
}

/// `env.tab` shows a section of the Sky or the Light tool by id, reads it
/// back and refuses a name neither has; Content > Sky asks for Sky.
#[test]
fn env_tab_picks_the_section() {
    let t = Temp::new("env-tab");
    let (mut app, mut api) = ready(&t);
    let v = call(&mut api, &mut app, m::ENV_TAB, json!({}));
    assert_eq!(v["tab"], "sun");
    assert_eq!(v["tabs"], json!(["sun", "sky", "clouds", "fog", "world", "weather", "air", "bounce", "more"]));
    assert_eq!(code_of(api.call(&mut app, m::ENV_TAB, json!({"tab":"bake"}))), code::REFUSED);
    let v = call(&mut api, &mut app, m::ENV_TAB, json!({"tab": "Sky"}));
    assert_eq!(v["tab"], "sky");
    assert_eq!(app.env_tab.want, Some("sky"));
    assert_eq!(app.level_tab(), Some(crate::app::level_tab::LevelTab::Environment));
    call(&mut api, &mut app, m::ENV_TAB, json!({"tab": "more"}));
    assert_eq!(app.level_tab(), Some(crate::app::level_tab::LevelTab::Lighting), "the Light tool has the rest");
    assert_eq!(code_of(api.call(&mut app, m::ENV_TAB, json!({"tab": "nope"}))), code::INVALID_PARAMS);
    app.env_tab.now = "world";
    app.dispatch(crate::app::Action::OpenSky);
    assert_eq!(app.env_tab.want, Some("sky"), "Content > Sky lands on the Sky section");
}

#[test]
fn comparing_retail_keeps_the_draft_and_running_clock() {
    let t = Temp::new("env-compare");
    let (mut app, mut api) = ready(&t);
    let draft = call(&mut api, &mut app, m::ENV_SET, json!({"cycle":"cycle","time":"18:30"}));
    let at = app.pairing.environment.cycle_from;
    assert!(at.is_some());
    for mode in ["retail","dynamic"] {
        let v = call(&mut api, &mut app, m::ENV_SET, json!({"compare":mode}));
        assert_eq!(v["selected_lighting"], mode);
        assert_eq!(v["draft"], draft["draft"]);
        assert_eq!(app.pairing.environment.cycle_from, at);
    }
    let bad = json!({"compare":"retail","save":true});
    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, bad)), code::INVALID_PARAMS);
    assert_eq!(app.pairing.engine.lighting_shown(), Lighting::Dynamic);
}

#[test]
fn night_and_exposure_save_together_and_a_bad_pair_does_not_change_the_draft() {
    let t = Temp::new("env-night-exposure");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);
    let edits = json!({
        "night": {"moon.strength": 0.25, "night.fog.b": 0.125},
        "exposure": {"target": -3.5, "night_max": 2.0},
        "save": true
    });
    let written = call(&mut api, &mut app, m::ENV_SET, edits);
    assert_eq!(written["dirty"], false);
    app.pairing.environment = Default::default();
    let read = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(read["night"]["set"]["moon.strength"], 0.25);
    assert_eq!(read["exposure"]["target"], -3.5);
    let bad = json!({"night": null, "exposure": {"day_max": 3.0}});
    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, bad)), code::INVALID_PARAMS);
    let kept = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(kept["night"], read["night"]);
    assert_eq!(kept["exposure"], read["exposure"]);
    let reset = call(&mut api, &mut app, m::ENV_SET, json!({
        "night": {"moon.strength": null}, "exposure": null
    }));
    assert_eq!(reset["night"]["set"], json!({"night.fog.b": 0.125}));
    assert_eq!(reset["exposure"], sky_light::exposure::ExposureDoc::default().json());
    assert_eq!(reset["dirty"], true);
}

/// Closing a level with its changes dropped drops the sky's too. Kept, they
/// held up the next level with a question whose Discard could not find them.
#[test]
fn a_level_closed_with_discard_leaves_no_draft_of_its_sky() {
    use crate::app::clouds;
    use crate::app::pending_edits::PendingEdit;
    let _turn = crate::app::clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-closed-drafts");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);
    sky_package(&t, &mut app);
    clouds::add(&mut app).unwrap();
    clouds::set_cover(&mut app, Some(0.8), true).unwrap();
    assert!(app.pairing.environment.cloud_draft().is_some());
    call(&mut api, &mut app, m::DOC_CLOSE, json!({"doc": "map", "discard": true}));
    assert!(!app.pairing.environment.any_unsaved(), "{:?}", app.pairing.environment.draft.clouds);

    // One left of a level that is closed already is dropped, with no error.
    app.pairing.environment.draft.clouds.insert("cover".into(), 0.8);
    app.discard_pending(&PendingEdit::Clouds { map: "example".into(), package: "sky".into() });
    assert!(app.pairing.environment.draft.clouds.is_empty());
}

/// A cloud or world edit kept over its source (the open map holds no
/// `clds` or `wrld` tag) is a row of the unsaved-edits list of its own,
/// beside the time of day's: Close scenario and Quit wait on it, the time
/// of day's Save leaves it, its own Save writes its source, and Discard
/// puts the source's back.
#[test]
fn cloud_and_world_drafts_are_unsaved_rows_of_their_own() {
    use sky_light::world::WorldKind;

    use crate::app::pending_edits::PendingEdit;
    use crate::app::{Answer, Doc, clouds, world_tag};
    let _turn = crate::app::clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-source-drafts");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);
    let sky = sky_package(&t, &mut app);
    clouds::add(&mut app).unwrap();
    world_tag::add(&mut app).unwrap();
    let rows = |app: &App| app.pending_list().map(|l| l.edits.clone()).unwrap_or_default();
    let cloud_row = PendingEdit::Clouds { map: "example".into(), package: "sky".into() };
    let world_row = PendingEdit::World { map: "example".into(), package: "sky".into() };
    let time_row = PendingEdit::Environment { map: "example".into() };
    let cloud_source = || std::fs::read_to_string(sky.join("tags/example.clds.yaml")).unwrap();
    let world_source = || std::fs::read_to_string(sky.join("tags/example.wrld.yaml")).unwrap();
    let (clouds_saved, world_saved) = (cloud_source(), world_source());

    // The clouds alone, the time of day untouched: Close scenario waits.
    assert_eq!(clouds::set_cover(&mut app, Some(0.8), true).unwrap(), clouds::Wrote::Draft);
    assert!(!app.pairing.environment.dirty(), "the time of day is as saved");
    assert!(app.pairing.environment.any_unsaved(), "the clouds are not");
    app.dispatch(Action::CloseDoc(Doc::Map));
    let held = rows(&app);
    assert!(held.contains(&cloud_row) && !held.contains(&time_row), "{held:?}");
    assert!(cloud_row.saves_here());
    assert_eq!(cloud_row.label(&app), "Clouds · example · sky");
    app.resolve(Answer::Cancel);
    assert!(app.pairing.environment.cloud_draft().is_some(), "Cancel keeps the draft");

    // Discard puts the source's layer back.
    app.discard_pending(&cloud_row);
    assert!(app.pairing.environment.cloud_draft().is_none());
    assert!(app.pairing.environment.draft.clouds.is_empty());
    assert_eq!(cloud_source(), clouds_saved, "nothing written");

    // The clouds, the world and the time of day at once: three rows.
    clouds::set_cover(&mut app, Some(0.8), true).unwrap();
    let ring = world_tag::with_kind(&world_tag::world_now(&mut app).unwrap(), WorldKind::Ring);
    world_tag::set(&mut app, ring, true).unwrap();
    assert!(app.pairing.environment.world_source_draft().is_some(), "kept over the source");
    app.pairing.environment.draft.hour = Some(18.5);
    app.dispatch(Action::Quit);
    let held = rows(&app);
    for row in [&time_row, &cloud_row, &world_row] {
        assert!(held.contains(row), "{row:?} in {held:?}");
    }

    // The time of day's Save leaves the clouds and the world unsaved.
    app.save_pending_row(&time_row);
    assert!(!app.should_quit());
    let held = rows(&app);
    assert!(!held.contains(&time_row), "{held:?}");
    assert!(held.contains(&cloud_row) && held.contains(&world_row), "{held:?}");
    assert!(!app.pairing.environment.draft.clouds.is_empty(), "the cloud draft outlives the time of day's save");

    // The clouds' own Save writes its source; the world still waits.
    app.save_pending_row(&cloud_row);
    assert!(cloud_source().contains("  coverage: 0.8\n"), "{}", cloud_source());
    assert!(!app.should_quit());
    assert_eq!(rows(&app).iter().filter(|r| **r == world_row).count(), 1);

    // Discard drops the world's draft and the quit goes on.
    app.resolve(Answer::Discard);
    assert!(app.should_quit());
    assert!(app.pairing.environment.world_draft.is_none());
    assert_eq!(world_source(), world_saved, "the world's source as it was");
}

/// The Environment header's Save writes the clouds with the time of day
/// (`environment::save_all`): saving the time of day leaves no cloud edit
/// behind; Revert drops a cloud draft too.
#[test]
fn the_environment_save_writes_the_cloud_draft_with_the_time_of_day() {
    use crate::app::{clouds, environment as env};
    let _turn = crate::app::clouds::CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-save-all");
    let (mut app, mut api) = ready(&t);
    target(&mut api, &mut app);
    let sky = sky_package(&t, &mut app);
    clouds::add(&mut app).unwrap();
    clouds::set_cover(&mut app, Some(0.7), true).unwrap();
    app.pairing.environment.draft.hour = Some(9.0);
    let wrote = env::save_all(&mut app).unwrap();
    assert_eq!(wrote.len(), 2, "{wrote:?}");
    assert!(!app.pairing.environment.any_unsaved());
    let text = std::fs::read_to_string(sky.join("tags/example.clds.yaml")).unwrap();
    assert!(text.contains("  coverage: 0.7\n"), "{text}");

    clouds::set_cover(&mut app, Some(0.2), true).unwrap();
    assert!(app.pairing.environment.cloud_draft().is_some());
    env::revert_all(&mut app).unwrap();
    assert!(!app.pairing.environment.any_unsaved());
    assert_eq!(std::fs::read_to_string(sky.join("tags/example.clds.yaml")).unwrap(), text, "Revert writes nothing");
}
