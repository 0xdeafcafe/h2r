//! The background bake: a scan taken in as edits, and the scheduler's
//! pieces run as console jobs over a fake `h2`.
use std::path::{Path, PathBuf};
use std::time::Duration;

use level_light::bake_sched::Phase;
use serde_json::json;

use super::*;
use crate::app::light_bake::gate;

fn scan(bundles: &[(u16, Bundle)], sky: u8) -> Scan {
    Scan {
        inputs: Inputs {
            recipe: bake_dirty::recipe_fields(&Default::default()),
            map_checksum: 1,
            structures: bundles.iter().map(|(b, _)| (*b, 10 + u32::from(*b))).collect(),
            lights: vec![("sky[0] sky\\clear".into(), vec![sky])],
            materials: BTreeMap::new(),
        },
        bundles: bundles.iter().copied().collect(),
        names: Names::new(),
        carried: BTreeMap::new(),
    }
}

/// The bake's parts of one light at `x` along a floor, a metre over it:
/// `lightmap` 0 is drawn live only, 1 live and baked.
fn lamp(x: f32, lightmap: u8) -> Vec<(String, Vec<u8>)> {
    let mut row = vec![0u8; 0x6c];
    for (k, v) in [x, 1.0, 1.0].into_iter().enumerate() {
        row[8 + 4 * k..12 + 4 * k].copy_from_slice(&f32::to_le_bytes(v));
    }
    // A sphere of 1.2 units; the setting is after the values and one hole.
    let mut light = vec![0u8; 0xac];
    light[0x18..0x1c].copy_from_slice(&1.2f32.to_le_bytes());
    light[0x8c] = lightmap;
    vec![(r"fixture[0] lights\lamp".into(), row), (r"ligh lights\lamp".into(), light)]
}

/// BSP 0's floor: tiles of 2 by 2 along `x`, a page each.
fn floor() -> Surfaces {
    let tile = |page: u32| {
        let x = page as f32 * 2.0;
        ([[x, 0.0, 0.0], [x + 2.0, 0.0, 0.0], [x + 2.0, 2.0, 0.0]], page)
    };
    Surfaces::of_test([(0, cmd_live::lighting::pages::Pages::new((0..8).map(tile).collect()))].into())
}

fn lit(bundle: Bundle, lights: Vec<(String, Vec<u8>)>) -> Scan {
    let mut s = scan(&[(0, bundle)], 1);
    s.inputs.lights = lights;
    s
}

fn queue(auto: &Auto) -> Vec<Piece> {
    let areas = LightAreas { pages: &auto.surfaces.pages, lights: [&[], &[]] };
    auto.scheduler().unwrap().status(0, &areas, None).queue
}

#[test]
fn a_moved_light_bakes_the_pages_under_where_it_was_and_where_it_is() {
    let mut auto = Auto::default();
    auto.observe("ascension", lit(Bundle::Current, lamp(1.0, 1)), 0);
    auto.surfaces = floor();
    auto.observe("ascension", lit(Bundle::Stale, lamp(7.0, 1)), 100);
    let pages = std::collections::BTreeSet::from([0, 3]);
    assert_eq!(queue(&auto), vec![Piece::Pages { bsp: 0, areas: pages.clone(), pages }]);
    // Before the pages are read, the level.
    let mut auto = Auto::default();
    auto.observe("ascension", lit(Bundle::Current, lamp(1.0, 1)), 0);
    auto.observe("ascension", lit(Bundle::Stale, lamp(7.0, 1)), 100);
    assert_eq!(queue(&auto), vec![Piece::Bsp(0)]);
}

#[test]
fn an_area_out_of_date_says_how_many_of_its_lights_changed_since_its_bake() {
    let mut auto = Auto::default();
    auto.observe("ascension", lit(Bundle::Current, lamp(1.0, 1)), 0);
    auto.surfaces = floor();
    assert!(auto.out_of_date().is_empty());
    auto.observe("ascension", lit(Bundle::Stale, lamp(7.0, 1)), 100);
    assert_eq!(auto.out_of_date(), [(0, Some(1))], "a light moved is one light");
    // Moved again: it is still one since the bake.
    auto.observe("ascension", lit(Bundle::Stale, lamp(5.0, 1)), 200);
    assert_eq!(auto.out_of_date(), [(0, Some(1))]);
    // A level opened out of date does not know what changed.
    let mut auto = Auto::default();
    auto.observe("ascension", lit(Bundle::Stale, lamp(1.0, 1)), 0);
    auto.surfaces = floor();
    assert_eq!(auto.out_of_date(), [(0, None)]);
    assert_eq!(auto.bsps(), 1);
}

#[test]
fn a_light_drawn_live_only_dirties_nothing_and_its_bsps_bundle_is_refiled() {
    use content_hash::Sha256;
    use level_packs::lightmap_bundle::{Bundle as File, Manifest};
    let dir = std::env::temp_dir().join(format!("h2-bake-auto-refile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let [was, is] = [&b"was"[..], b"is"].map(Sha256::of);
    let named = |state: Sha256| -> Names { [(0, (dir.join(format!("{state}.h2lm")), state))].into() };
    let path = |state: Sha256| named(state)[&0].0.clone();
    File::halo2(Manifest::new("ascension", 1, 10, 0, was, "standard", 2, Vec::new()), Vec::new()).write(&path(was)).unwrap();
    let mut auto = Auto::default();
    let mut first = lit(Bundle::Current, lamp(1.0, 0));
    first.names = named(was);
    auto.observe("ascension", first, 0);
    auto.surfaces = floor();
    let mut moved = lit(Bundle::Stale, lamp(7.0, 0));
    moved.names = named(is);
    auto.observe("ascension", moved, 100);
    assert!(!auto.dirty(), "no page holds its light");
    // A bake that runs is let finish first.
    auto.kept.step(false).unwrap();
    assert!(!auto.kept.moving());
    auto.kept.step(true).unwrap();
    for _ in 0..400 {
        if !auto.kept.moving() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
        auto.kept.step(true).unwrap();
    }
    assert_eq!(File::read_manifest(&path(is)).unwrap().state_hash, is);
    assert!(!path(was).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_partial_bake_leaves_the_rest_marked_until_the_bsp_bakes_whole() {
    let partly = || {
        let mut s = scan(&[(0, Bundle::Current), (1, Bundle::Current)], 1);
        s.carried = [(1, 5)].into();
        s
    };
    let mut app = custom_app("rest");
    app.loaded = Some("ascension".into());
    app.light_bake.auto.observe("ascension", partly(), 0);
    app.light_bake.auto.seen = (app.session.world_rev(), app.package_sets.rev(), 0);
    let v = app.light_bake_auto_json(false, 10_000);
    assert_eq!((v["phase"].clone(), v["words"].clone(), v["ask"].clone()), (json!("rest"), json!(REST_WORDS), json!(false)));
    assert_eq!((v["rest"].clone(), v["error"].clone()), (json!([{"bsp": 1, "pages": 5}]), Value::Null));
    assert_eq!(app.light_bake_words(10_000).as_deref(), Some(REST_WORDS));
    assert!(app.lightmaps_stale().unwrap().starts_with("Partly out of date"));
    nothing_started(&mut app, 60_000);
    // Asked for, its BSP bakes whole.
    app.light_bake_ask_accept();
    assert_eq!(queue(&app.light_bake.auto), vec![Piece::Bsp(1)]);
    // Whatever baked it, a whole bundle of the state is the end of it.
    app.light_bake.auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Current)], 1), 70_000);
    assert!(!app.light_bake.auto.dirty() && app.light_bake.auto.rest.is_empty());
    assert_eq!(app.lightmaps_stale(), None);
}

#[test]
fn a_level_that_bakes_by_itself_bakes_the_rest_once_edits_have_stopped() {
    let mut app = custom_app("rest-idle");
    app.loaded = Some("ascension".into());
    let mut partly = scan(&[(0, Bundle::Current)], 1);
    partly.carried = [(0, 2)].into();
    app.light_bake.auto.observe("ascension", partly, 100_000);
    app.light_bake.auto.seen = (app.session.world_rev(), app.package_sets.rev(), 0);
    app.light_bake.auto.enabled = true;
    app.light_bake_auto_tick(100_000 + REST_IDLE_MS - 1);
    assert!(!app.light_bake.auto.dirty());
    app.light_bake_auto_tick(100_000 + REST_IDLE_MS);
    assert_eq!(queue(&app.light_bake.auto), vec![Piece::Bsp(0)]);
}

#[test]
fn an_up_to_date_level_that_waits_to_be_asked_says_so() {
    let mut app = custom_app("clean");
    app.loaded = Some("ascension".into());
    app.light_bake.auto.observe("ascension", scan(&[(0, Bundle::Current)], 1), 0);
    app.light_bake.auto.seen = (app.session.world_rev(), app.package_sets.rev(), 0);
    let v = app.light_bake_auto_json(false, 10_000);
    assert_eq!((v["phase"].clone(), v["words"].clone()), (json!("up_to_date"), json!("Lighting up to date")));
    assert_eq!(app.light_bake_words(10_000).as_deref(), Some("Lighting up to date"));
}

#[test]
fn a_level_opened_current_is_up_to_date_and_one_opened_stale_is_not() {
    let mut auto = Auto::default();
    auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Current)], 1), 0);
    assert_eq!(auto.words(10).as_deref(), Some("Lighting up to date"));
    let mut auto = Auto::default();
    auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Stale)], 1), 0);
    let s = auto.scheduler().unwrap().status(10, &NoAreas, None);
    assert_eq!(s.whole_bsps, vec![1]);
    assert_eq!(s.phase, Phase::Settling { at_ms: 2_000 });
    let mut auto = Auto::default();
    auto.observe("ascension", scan(&[(0, Bundle::Missing)], 1), 0);
    assert_eq!(auto.words(10).as_deref(), Some("Lighting the level \u{b7} starts in a moment"));
}

#[test]
fn a_later_scan_dirties_what_changed_since_the_last() {
    let mut auto = Auto::default();
    let level = [(0, Bundle::Current), (1, Bundle::Current)];
    auto.observe("ascension", scan(&level, 1), 0);
    auto.observe("ascension", scan(&level, 1), 100);
    assert_eq!(auto.words(200).as_deref(), Some("Lighting up to date"), "the same scan is no edit");
    auto.observe("ascension", scan(&level, 2), 300);
    let s = auto.scheduler().unwrap().status(400, &NoAreas, None);
    assert_eq!(s.whole_bsps, vec![0, 1], "the sky reaches every BSP");
    assert_eq!(s.causes.iter().map(Cause::words).collect::<Vec<_>>(), vec!["sky: clear".to_owned()]);
}

#[test]
fn another_map_starts_over() {
    let mut auto = Auto::default();
    auto.observe("ascension", scan(&[(0, Bundle::Stale)], 1), 0);
    auto.observe("zanzibar", scan(&[(0, Bundle::Current)], 1), 5);
    assert_eq!(auto.words(10).as_deref(), Some("Lighting up to date"));
}

/// A fake `h2` that writes its arguments to `args` and prints the bake's lines.
#[cfg(unix)]
fn fake_h2(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("h2");
    let args = dir.join("args");
    std::fs::write(&script, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n{body}\n", args.display())).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("h2-bake-auto-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(unix)]
#[test]
fn the_scheduler_runs_a_piece_as_a_low_priority_job_and_cleans_it() {
    let dir = temp("job");
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    gate::studio_map(&dir.join("data"), "ascension");
    app.loaded = Some("ascension".into());
    app.jobs.set_program(fake_h2(
        &dir,
        "echo 'lightmaps: ascension BSP 1: baking at standard'\necho 'lightmaps: progress 50%, about 3 s left'\necho 'lightmaps: ascension BSP 1 standard: baked in 0.1 s, 10 bytes'",
    ));
    let mut auto = Auto::default();
    auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Stale)], 1), 0);
    let mut sched = auto.sched.take().unwrap();
    let mut started = false;
    for step in 0..400u64 {
        sched.tick(3_000 + step * 50, &mut JobRunner(&mut app), &NoAreas, None);
        started |= sched.status(0, &NoAreas, None).running.is_some();
        if sched.dirty().is_clean() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(started, "the piece ran");
    assert!(sched.dirty().is_clean(), "and its BSP is clean");
    assert_eq!(sched.take_applied(), vec![Piece::Bsp(1)]);
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert!(args.windows(2).any(|w| w == ["--bsp", "1"]), "{args:?}");
    // A whole BSP bakes at the full share.
    assert!(!args.contains(&"--gpu-share"), "{args:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn pages_go_to_the_baker_as_a_page_list_of_one_bsp() {
    let dir = temp("pages");
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    gate::studio_map(&dir.join("data"), "ascension");
    app.loaded = Some("ascension".into());
    app.jobs.set_program(fake_h2(&dir, "echo 'lightmaps: ascension BSP 0 standard: baked in 0.1 s, 10 bytes'"));
    let piece = Piece::Pages { bsp: 0, areas: [4].into(), pages: [2, 9].into() };
    let run = JobRunner(&mut app).start(&piece).unwrap();
    for _ in 0..400 {
        if !matches!(JobRunner(&mut app).poll(run), RunState::Running { .. }) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert!(args.windows(2).any(|w| w == ["--pages", "2,9"]), "{args:?}");
    assert!(args.windows(2).any(|w| w == ["--bsp", "0"]), "{args:?}");
    // An edit's pages bake low beside the editor.
    assert!(args.windows(2).any(|w| w == ["--gpu-share", "low"]), "{args:?}");
    assert!(args.windows(2).any(|w| w == ["--memory", "low"]), "{args:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn another_bake_running_holds_the_scheduler_back() {
    let mut app = App::new();
    assert!(!JobRunner(&mut app).busy());
}

#[test]
fn the_status_json_says_the_state_in_words_with_no_level() {
    let mut app = App::new();
    let v = app.light_bake_auto_json(false, 0);
    assert_eq!(v["phase"], "no_level");
    // The background bake never starts by itself: off until asked.
    assert_eq!(v["enabled"], false);
}

#[test]
fn the_api_reports_the_background_bake_and_steers_it() {
    use studio_proto::method as m;
    let mut app = custom_app("api");
    let mut api = crate::api::Api::new();
    let names: Vec<&str> = api.methods().iter().map(|d| d.name).collect();
    assert!(names.contains(&m::LIGHTING_BAKE_STATUS) && names.contains(&m::LIGHTING_BAKE_AUTO));
    let v = api.call(&mut app, m::LIGHTING_BAKE_STATUS, json!({})).unwrap();
    assert_eq!((v["phase"].clone(), v["enabled"].clone(), v["page_seam"].clone()), (json!("no_level"), json!(false), json!(false)));
    // A level with edits waiting: the status names them and the foot line says so.
    app.light_bake.auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Current)], 1), 0);
    app.light_bake.auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Current)], 2), now_ms());
    app.loaded = Some("ascension".into());
    app.light_bake.auto.seen = (app.session.world_rev(), app.package_sets.rev(), 0);
    let v = api.call(&mut app, m::LIGHTING_BAKE_STATUS, json!({})).unwrap();
    assert_eq!(v["phase"], "settling", "baking waits to be asked for");
    assert_eq!(v["areas_left"], 2);
    assert_eq!(v["dirty"]["bsps"], json!([0, 1]));
    assert_eq!(v["queue"].as_array().unwrap().len(), 2);
    assert_eq!(v["words"], "Lighting out of date");
    let v = api.call(&mut app, m::LIGHTING_BAKE_AUTO, json!({"enabled": true, "mode": "on_save"})).unwrap();
    assert_eq!((v["phase"].clone(), v["mode"].clone()), (json!("waiting_for_save"), json!("on_save")));
    let e = api.call(&mut app, m::LIGHTING_BAKE_AUTO, json!({"mode": "never"})).unwrap_err();
    assert_eq!(e.code, studio_proto::code::INVALID_PARAMS);
    let v = api.call(&mut app, m::LIGHTING_BAKE_AUTO, json!({"enabled": false})).unwrap();
    assert_eq!(v["enabled"], false);
    assert_eq!(app.light_bake_words(0).as_deref(), Some("Lighting out of date"), "off: dirty work asks");
}

/// An app whose data root holds a Studio map called `ascension` (`gate`),
/// in a folder of its own under the temp dir.
fn custom_app(name: &str) -> App {
    // One folder a call: tests run in parallel.
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let data = std::env::temp_dir().join(format!("h2-bake-auto-data-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    gate::studio_map(&data, "ascension");
    let mut app = App::new();
    app.set_data_root(data);
    app
}

fn stale_level_app() -> App {
    let mut app = custom_app("stale");
    app.loaded = Some("ascension".into());
    app.light_bake.auto.observe("ascension", scan(&[(0, Bundle::Stale)], 1), 0);
    app.light_bake.auto.seen = (app.session.world_rev(), app.package_sets.rev(), 0);
    app
}

/// No piece was started: a start with no `h2` would have failed the scheduler.
fn nothing_started(app: &mut App, now: u64) {
    let v = app.light_bake_auto_json(false, now);
    assert_eq!(v["running"], serde_json::Value::Null);
    assert_ne!(v["phase"], "failed");
    assert_ne!(v["phase"], "baking");
    assert!(!app.light_bake_running());
}

#[test]
fn dirty_work_asks_once_edits_settle_and_nothing_starts_by_itself() {
    let mut app = stale_level_app();
    assert!(!app.light_bake.auto.enabled, "automatic baking is an opt-in");
    for step in 0..10 {
        app.light_bake_auto_tick(10_000 + step * 1_000);
    }
    let v = app.light_bake_auto_json(false, 30_000);
    assert_eq!((v["phase"].clone(), v["ask"].clone()), (json!("asking"), json!(true)));
    assert_eq!(app.light_bake_words(30_000).as_deref(), Some("Lighting out of date"));
    nothing_started(&mut app, 31_000);
    // Not settled yet: no chip.
    app.light_bake.auto.last_edit_ms = 30_500;
    assert!(!app.light_bake.auto.ask_up(31_000));
    // Dismissed: no chip, still nothing baking.
    app.light_bake_ask_dismiss();
    assert!(!app.light_bake.auto.ask_up(60_000));
    nothing_started(&mut app, 60_000);
}

#[test]
fn play_holds_the_scheduler_and_hides_the_chip_until_stop() {
    use crate::play::warm::PlayState;
    let mut app = stale_level_app();
    app.pairing.play_state = PlayState::Playing;
    for step in 0..10 {
        app.light_bake_auto_tick(10_000 + step * 1_000);
    }
    let v = app.light_bake_auto_json(false, 30_000);
    assert_eq!((v["phase"].clone(), v["playing"].clone(), v["ask"].clone()), (json!("waiting_for_stop"), json!(true), json!(false)));
    assert_eq!(app.light_bake_words(0).as_deref(), Some("Lighting out of date \u{b7} updates after you stop the game"));
    nothing_started(&mut app, 31_000);
    // Stop: the chip is back, and still nothing starts unasked.
    app.pairing.play_state = PlayState::Warm;
    for step in 0..10 {
        app.light_bake_auto_tick(40_000 + step * 1_000);
    }
    let v = app.light_bake_auto_json(false, 60_000);
    assert_eq!((v["phase"].clone(), v["ask"].clone()), (json!("asking"), json!(true)));
    nothing_started(&mut app, 61_000);
    // A dismissed chip comes back after the next Play and Stop.
    app.light_bake_ask_dismiss();
    app.pairing.play_state = PlayState::Playing;
    app.light_bake_auto_tick(70_000);
    app.pairing.play_state = PlayState::Idle;
    app.light_bake_auto_tick(71_000);
    assert!(app.light_bake.auto.ask_up(80_000));
}

#[test]
fn bake_lets_the_scheduler_go_and_opt_in_bakes_by_itself() {
    let mut app = stale_level_app();
    app.light_bake_auto_tick(10_000);
    assert!(app.light_bake.auto.scheduler().unwrap().held());
    app.light_bake_ask_accept();
    app.light_bake_auto_tick(11_000);
    assert!(!app.light_bake.auto.scheduler().unwrap().held(), "Bake starts the work");
    assert!(!app.light_bake.auto.ask_up(12_000), "the chip is down while it bakes");
    // Opt-in: no chip, the scheduler is never held (outside a game).
    let mut app = stale_level_app();
    app.light_bake.auto.enabled = true;
    app.light_bake_auto_tick(10_000);
    assert!(!app.light_bake.auto.scheduler().unwrap().held());
    assert!(!app.light_bake.auto.ask_up(30_000));
}

#[test]
fn a_map_that_is_not_custom_is_never_scanned_asked_or_baked() {
    let data = std::env::temp_dir().join(format!("h2-bake-auto-data-retail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let mut app = App::new();
    app.set_data_root(data.clone());
    app.loaded = Some("ascension".into());
    app.light_bake.auto.enabled = true;
    for step in 0..10 {
        app.light_bake_auto_tick(10_000 + step * 1_000);
    }
    assert!(app.light_bake.auto.scheduler().is_none(), "nothing is kept");
    assert!(!app.light_bake.auto.ask_up(60_000), "no chip");
    assert_eq!(app.light_bake_words(60_000), None);
    let v = app.light_bake_auto_json(true, 60_000);
    assert_eq!(v["phase"], "not_custom");
    assert!(v["refused"].as_str().unwrap().contains("ascension is not a level made in ick"), "{v}");
    assert!(!app.light_bake_running());
    // A scheduler kept for a level made in ick is dropped when a disc map opens.
    let mut app = stale_level_app();
    app.light_bake_auto_tick(10_000);
    assert!(app.light_bake.auto.scheduler().is_some());
    app.loaded = Some("lockout".into());
    app.light_bake_auto_tick(11_000);
    assert!(app.light_bake.auto.scheduler().is_none() && !app.light_bake.auto.dirty());
    let _ = std::fs::remove_dir_all(&data);
}
