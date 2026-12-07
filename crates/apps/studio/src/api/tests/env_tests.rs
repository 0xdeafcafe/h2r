//! `env.get` and `env.set` (docs/apps/studio/light-lens.md, "Time of day")
//! over the invented tree of `bench_tests`, with a stubbed game: what the
//! link published and the parameters the game listed.

use super::bench_tests::ready;
use super::*;
use crate::app::environment::{PERIOD_PARAM, START_PARAM};
use crate::play::engine::{self, Ask, Lighting};

fn row(name: &str, value: f64) -> Value {
    json!({"name": name, "value": value, "default": value, "about": "", "set": false})
}

/// No game: a read answers, a change goes in the draft (Studio's viewport
/// previews it) with nothing sent, and a save is read back.
#[test]
fn without_a_game_env_changes_the_draft_and_saves() {
    let t = Temp::new("env-no-game");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["map"], "example");
    assert_eq!(v["paired"], false);
    assert_eq!(v["saved"], Value::Null);
    assert_eq!(v["draft"]["cycle"], "static");
    assert_eq!(v["presets"].as_array().unwrap().len(), 4);

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"time": 18.0}));
    assert_eq!((v["sent"].clone(), v["draft"]["hour"].clone(), v["clock"].clone()), (Value::Null, json!(18.0), json!("18:00")));
    for bad in [json!({"cloud_cover": 1.5}), json!({"cloud_cover": -0.1})] {
        assert_eq!(code_of(api.call(&mut app, m::ENV_SET, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "cycle", "period_minutes": 30.0, "time": 5.5, "save": true}));
    assert_eq!(v["sent"], Value::Null);
    assert!(v["saved_to"].as_str().unwrap().ends_with("example.json"), "{v}");
    assert_eq!(v["saved"]["cycle"], "cycle");
    assert_eq!(v["saved"]["start_hour"], 5.5);
    assert_eq!(v["dirty"], false);

    // Read again by a fresh section: the store has it.
    app.pairing.environment = Default::default();
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["draft"]["period_minutes"], 30.0);

    for bad in [json!({"time": 25.0, "save": true}), json!({"cycle": "spin", "save": true}), json!({"strength": 9, "save": true})] {
        assert_eq!(code_of(api.call(&mut app, m::ENV_SET, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

/// A game: a static hour is the Sun strip's pose under Lighting Dynamic, a
/// cycle is the two params, a scripted map refuses a time, and a game with
/// no cycle param refuses a cycle.
#[test]
fn with_a_game_env_sets_the_sun_and_the_cycle() {
    let t = Temp::new("env-game");
    let (mut app, mut api) = ready(&t);
    app.pairing.published = Some(json!({"map": "maps/Example.map"}));
    app.pairing.engine.params = Some(engine::params_of(&json!({"params": [row("sun.yaw", f64::NAN)]})));
    // Studio starts under Dynamic; this game is not on it yet.
    app.pairing.engine.lighting = None;

    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, json!({"cycle": "cycle"}))), code::REFUSED, "no cycle param");

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"time": 12.0}));
    assert_eq!(v["sent"]["lighting"], "dynamic");
    assert_eq!(app.pairing.engine.lighting, Some(Lighting::Dynamic));
    let sun = app.pairing.engine.sun.take().unwrap();
    assert!((sun["yaw"].as_f64().unwrap() - 90.0).abs() < 1e-3 && (sun["pitch"].as_f64().unwrap() - 90.0).abs() < 1e-3, "{sun}");
    assert_eq!(v["clock"], "12:00");

    app.pairing.engine.params =
        Some(engine::params_of(&json!({"params": [row(PERIOD_PARAM, 0.0), row(START_PARAM, 12.0)]})));
    app.pairing.engine.asks.clear();
    let v = call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "cycle", "period_minutes": 20.0, "start_hour": 6.0}));
    assert_eq!(v["draft"]["cycle"], "cycle");
    assert_eq!(
        app.pairing.engine.asks,
        [
            Ask::Param { name: START_PARAM.into(), value: json!(6.0) },
            Ask::Param { name: PERIOD_PARAM.into(), value: json!(crate::app::environment::speed_of(20.0)) },
        ]
    );

    app.pairing.engine.asks.clear();
    call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "scripted"}));
    assert_eq!(app.pairing.engine.asks, [Ask::Param { name: PERIOD_PARAM.into(), value: Value::Null }]);
    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, json!({"time": 9.0}))), code::REFUSED);
}

/// `env.sun`, the drag's equivalent: with the sky's sun known, a sun on the
/// day's path takes its hour; off it the sun is custom until a time or
/// `own_sun`. A paired game gets the Sun strip's angles; a scripted map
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

    // A game: the custom sun goes out as the Sun strip's yaw and pitch.
    app.pairing.published = Some(json!({"map": "maps/Example.map"}));
    app.pairing.engine.params =
        Some(engine::params_of(&json!({"params": [row(PERIOD_PARAM, 0.0), row(START_PARAM, 12.0)]})));
    app.pairing.engine.asks.clear();
    let v = call(&mut api, &mut app, m::ENV_SUN, json!({"yaw": 30.0, "pitch": 10.0}));
    assert_eq!(v["sent"]["sun"]["pitch"], 10.0, "{v}");
    assert_eq!(v["sent"]["params"][0]["name"], PERIOD_PARAM, "the game's clock stops");
    let sun = app.pairing.engine.sun.take().unwrap();
    assert!((sun["yaw"].as_f64().unwrap() - 30.0).abs() < 1e-3, "{sun}");

    call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "scripted"}));
    assert_eq!(code_of(api.call(&mut app, m::ENV_SUN, json!({"yaw": 0.0, "pitch": 45.0}))), code::REFUSED);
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

/// The cloud layer in force is process-global (`sky_clouds::set`): the
/// tests that edit the clouds take turns.
static CLOUD_STATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Every cloud edit puts its layer in the state the renderer reads
/// (`sky_clouds::get`, what the game's cloud pass, the editor's picture
/// and the World viewport take) as it is made, an undo puts the old one
/// back, and the picture drawn from that state changes with the coverage
/// (the GPU half skipped with no GPU).
#[test]
fn a_cloud_edit_is_the_layer_the_renderer_reads_that_frame() {
    use crate::app::clouds;
    let _turn = CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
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
    assert!(clouds::undo(&mut app));
    assert_eq!((read().coverage, read().altitude), (0.05, 1234.0), "an undo puts the old layer back");
    clouds::set_cover(&mut app, Some(0.9), true).unwrap();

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

/// `clouds.style` puts a style on the map's `clds` tag (refused on a map
/// with none; an unknown name is named), the save writes its shape into
/// the source, and `clouds.render` draws the layer in 3D as a PNG whose
/// clouds change the plain sky (skipped with no GPU).
#[test]
fn clouds_style_shapes_the_clds_tag_and_render_draws_it() {
    let _turn = CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-cloud-style");
    let (mut app, mut api) = ready(&t);
    let sky = sky_package(&t, &mut app);
    assert_eq!(code_of(api.call(&mut app, m::CLOUDS_STYLE, json!({"name": "cumulus"}))), code::REFUSED, "no clds tag");
    let out = t.0.join("clouds.png");
    let refused = api.call(&mut app, m::CLOUDS_RENDER, json!({"path": out, "size": [96, 54]}));
    assert!(matches!(code_of(refused), code::REFUSED | code::NO_GPU), "no clds tag");
    let v = call(&mut api, &mut app, m::CLOUDS_STYLE, json!({}));
    assert_eq!(v["styles"].as_array().map(Vec::len), Some(8), "{v}");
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
/// {cloud_cover}`): with no game, the draft and Studio's preview move and
/// nothing is sent; more cover is a dimmer, greyer sun and a cooler sky
/// light in the layer, and back at the source's cover the light is the
/// source's. With a stubbed game, while the open map holds no `clds` tag
/// the edit is the draft and the game is sent it as `clouds.<field>`
/// over its own tag, one set a drag frame; back at the source's value
/// the overrides are reset, as they are when the map changes.
#[test]
fn the_cover_slider_writes_the_coverage_and_sends_it_to_the_game() {
    use crate::app::clouds::{self, Wrote};
    let _turn = CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("env-cover-live");
    let (mut app, mut api) = ready(&t);
    sky_package(&t, &mut app);
    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));
    let source = sky_clouds::SkyClouds::default();

    // No game: Studio's own preview follows the draft.
    assert_eq!(clouds::set_cover(&mut app, Some(0.9), true), Ok(Wrote::Draft));
    assert_eq!(clouds::cover_over_built(&mut app), Some((0.9, source.coverage)), "the viewport's preview takes the new cover");
    let draft = &app.pairing.environment.draft.clouds;
    assert!(draft["sun_strength"] < source.sun_strength, "a dimmer sun: {draft:?}");
    let ambient = [draft["ambient.r"] / source.ambient[0], draft["ambient.b"] / source.ambient[2]];
    assert!(ambient[0] < ambient[1] && ambient[1] <= 1.0, "a cooler, dimmer sky light: {draft:?}");
    assert!(draft["sun_tint.r"] / source.sun_tint[0] < draft["sun_tint.b"] / source.sun_tint[2], "a greyer sun: {draft:?}");
    assert!(app.pairing.engine.asks.is_empty(), "no game, nothing sent: {:?}", app.pairing.engine.asks);
    assert_eq!(clouds::set_cover(&mut app, Some(source.coverage), false), Ok(Wrote::Draft));
    assert!(app.pairing.environment.draft.clouds.is_empty(), "back at the source's cover, the source's light: {:?}", app.pairing.environment.draft.clouds);

    app.pairing.published = Some(json!({"map": "maps/Example.map"}));
    app.pairing.engine.params = Some(engine::params_of(&json!({"params": [row("clouds.coverage", 0.35)]})));
    app.pairing.engine.asks.clear();
    let sent = |v: Value| Ask::Param { name: "clouds.coverage".into(), value: v };
    let coverage = |app: &App| -> Vec<Ask> {
        app.pairing.engine.asks.iter().filter(|a| matches!(a, Ask::Param { name, .. } if name == "clouds.coverage")).cloned().collect()
    };

    assert_eq!(clouds::set_cover(&mut app, Some(0.5), true), Ok(Wrote::Draft));
    assert_eq!(clouds::set_cover(&mut app, Some(0.75), false), Ok(Wrote::Draft));
    assert_eq!(clouds::cover(&mut app), Some((0.75, true)));
    assert_eq!(app.pairing.environment.draft.clouds.get("coverage").copied(), Some(0.75));
    assert_eq!(coverage(&app), [sent(json!(0.75))], "one set a frame, the last");
    assert!(app.pairing.engine.asks.iter().any(|a| matches!(a, Ask::Param { name, .. } if name == "clouds.sun_strength")), "the weather goes too");
    assert!(app.pairing.environment.cloud_live.contains(&"clouds.coverage".to_owned()));
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["cloud_cover"], json!(0.75), "{v}");

    app.pairing.engine.asks.clear();
    assert_eq!(clouds::set_cover(&mut app, None, false), Ok(Wrote::Draft));
    assert_eq!(coverage(&app), [sent(Value::Null)], "back at the source's: the override is reset");
    assert!(app.pairing.environment.cloud_live.is_empty(), "{:?}", app.pairing.environment.cloud_live);

    app.pairing.engine.asks.clear();
    call(&mut api, &mut app, m::ENV_SET, json!({"cloud_cover": 1.0}));
    assert!(app.pairing.engine.asks.contains(&sent(json!(1.0))), "env.set: {:?}", app.pairing.engine.asks);

    app.pairing.engine.asks.clear();
    app.pairing.published = Some(json!({"map": "maps/Other.map"}));
    let _ = crate::app::environment::ensure(&mut app);
    assert!(app.pairing.engine.asks.contains(&sent(Value::Null)), "another map: {:?}", app.pairing.engine.asks);
    assert!(app.pairing.environment.cloud_live.is_empty());
}
