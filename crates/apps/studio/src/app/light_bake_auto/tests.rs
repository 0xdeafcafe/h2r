//! The background bake: a scan taken in as edits, and the scheduler's
//! pieces run as console jobs over a fake `h2`.
use std::path::{Path, PathBuf};
use std::time::Duration;

use level_light::bake_sched::Phase;
use serde_json::json;

use super::*;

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
    }
}

#[test]
fn a_level_opened_current_is_up_to_date_and_one_opened_stale_is_not() {
    let mut auto = Auto::default();
    auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Current)], 1), &NoAreas, 0);
    assert_eq!(auto.words(10).as_deref(), Some("Lighting up to date"));
    let mut auto = Auto::default();
    auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Stale)], 1), &NoAreas, 0);
    let s = auto.scheduler().unwrap().status(10, &NoAreas, None);
    assert_eq!(s.whole_bsps, vec![1]);
    assert_eq!(s.phase, Phase::Settling { at_ms: 2_000 });
    let mut auto = Auto::default();
    auto.observe("ascension", scan(&[(0, Bundle::Missing)], 1), &NoAreas, 0);
    assert_eq!(auto.words(10).as_deref(), Some("Lighting the level \u{b7} starts in a moment"));
}

#[test]
fn a_later_scan_dirties_what_changed_since_the_last() {
    let mut auto = Auto::default();
    let level = [(0, Bundle::Current), (1, Bundle::Current)];
    auto.observe("ascension", scan(&level, 1), &NoAreas, 0);
    auto.observe("ascension", scan(&level, 1), &NoAreas, 100);
    assert_eq!(auto.words(200).as_deref(), Some("Lighting up to date"), "the same scan is no edit");
    auto.observe("ascension", scan(&level, 2), &NoAreas, 300);
    let s = auto.scheduler().unwrap().status(400, &NoAreas, None);
    assert_eq!(s.whole_bsps, vec![0, 1], "the sky reaches every BSP");
    assert_eq!(s.causes.iter().map(Cause::words).collect::<Vec<_>>(), vec!["sky: clear".to_owned()]);
}

#[test]
fn another_map_starts_over() {
    let mut auto = Auto::default();
    auto.observe("ascension", scan(&[(0, Bundle::Stale)], 1), &NoAreas, 0);
    auto.observe("zanzibar", scan(&[(0, Bundle::Current)], 1), &NoAreas, 5);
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
    app.loaded = Some("ascension".into());
    app.jobs.set_program(fake_h2(
        &dir,
        "echo 'lightmaps: ascension BSP 1: baking at standard'\necho 'lightmaps: progress 50%, about 3 s left'\necho 'lightmaps: ascension BSP 1 standard: baked in 0.1 s, 10 bytes'",
    ));
    let mut auto = Auto::default();
    auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Stale)], 1), &NoAreas, 0);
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
    assert!(!args.iter().any(|a| *a == "--gpu-share"), "{args:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn pages_go_to_the_baker_as_a_page_list_of_one_bsp() {
    let dir = temp("pages");
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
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
    assert_eq!(v["enabled"], true);
}

#[test]
fn the_api_reports_the_background_bake_and_steers_it() {
    use studio_proto::method as m;
    let mut app = App::new();
    let mut api = crate::api::Api::new();
    let names: Vec<&str> = api.methods().iter().map(|d| d.name).collect();
    assert!(names.contains(&m::LIGHTING_BAKE_STATUS) && names.contains(&m::LIGHTING_BAKE_AUTO));
    let v = api.call(&mut app, m::LIGHTING_BAKE_STATUS, json!({})).unwrap();
    assert_eq!((v["phase"].clone(), v["enabled"].clone(), v["page_seam"].clone()), (json!("no_level"), json!(true), json!(false)));
    // A level with edits waiting: the status names them and the foot line says so.
    app.light_bake.auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Current)], 1), &NoAreas, 0);
    app.light_bake.auto.observe("ascension", scan(&[(0, Bundle::Current), (1, Bundle::Current)], 2), &NoAreas, now_ms());
    app.loaded = Some("ascension".into());
    app.light_bake.auto.seen = (app.session.world_rev(), app.package_sets.rev(), 0);
    let v = api.call(&mut app, m::LIGHTING_BAKE_STATUS, json!({})).unwrap();
    assert_eq!(v["phase"], "settling");
    assert_eq!(v["areas_left"], 2);
    assert_eq!(v["dirty"]["bsps"], json!([0, 1]));
    assert_eq!(v["queue"].as_array().unwrap().len(), 2);
    assert_eq!(v["words"], "Lighting out of date \u{b7} updates when you stop editing");
    let v = api.call(&mut app, m::LIGHTING_BAKE_AUTO, json!({"mode": "on_save"})).unwrap();
    assert_eq!((v["phase"].clone(), v["mode"].clone()), (json!("waiting_for_save"), json!("on_save")));
    let e = api.call(&mut app, m::LIGHTING_BAKE_AUTO, json!({"mode": "never"})).unwrap_err();
    assert_eq!(e.code, studio_proto::code::INVALID_PARAMS);
    let v = api.call(&mut app, m::LIGHTING_BAKE_AUTO, json!({"enabled": false})).unwrap();
    assert_eq!(v["enabled"], false);
    assert_eq!(app.light_bake_words(0), None, "off: the foot line says nothing");
}

fn stale_level_app() -> App {
    let mut app = App::new();
    app.loaded = Some("ascension".into());
    app.light_bake.auto.observe("ascension", scan(&[(0, Bundle::Stale)], 1), &NoAreas, 0);
    app.light_bake.auto.seen = (app.session.world_rev(), app.package_sets.rev(), 0);
    app
}

#[test]
fn play_holds_the_background_bake_and_nothing_starts_while_it_runs() {
    use crate::play::warm::PlayState;
    let mut app = stale_level_app();
    app.pairing.play_state = PlayState::Playing;
    for step in 0..10 {
        app.light_bake_auto_tick(10_000 + step * 1_000);
    }
    // No piece was started (a start with no `h2` would have failed the scheduler).
    let v = app.light_bake_auto_json(false, 30_000);
    assert_eq!(v["phase"], "waiting_for_stop");
    assert_eq!(v["playing"], true);
    assert_eq!(v["running"], serde_json::Value::Null);
    assert!(!app.light_bake_running());
    assert_eq!(app.light_bake_words(0).as_deref(), Some("Lighting out of date \u{b7} waits for Stop"));
}

#[test]
fn stop_raises_the_ask_and_no_job_starts_unasked() {
    use crate::play::warm::PlayState;
    let mut app = stale_level_app();
    app.pairing.play_state = PlayState::Playing;
    app.light_bake_auto_tick(10_000);
    app.pairing.play_state = PlayState::Warm;
    for step in 0..10 {
        app.light_bake_auto_tick(20_000 + step * 1_000);
    }
    assert!(app.light_bake.auto.ask, "dirty work asks after Stop");
    let v = app.light_bake_auto_json(false, 40_000);
    assert_eq!((v["phase"].clone(), v["ask"].clone()), (json!("asking"), json!(true)));
    assert!(app.light_bake.auto.scheduler().unwrap().held(), "held: it never bakes by itself");
    assert!(!app.light_bake_running());
    // Dismiss bakes nothing and keeps it held.
    app.light_bake_ask_dismiss();
    app.light_bake_auto_tick(50_000);
    assert!(!app.light_bake.auto.ask && app.light_bake.auto.scheduler().unwrap().held());
    // A second Play and Stop asks again; Bake lets the scheduler go.
    app.pairing.play_state = PlayState::Playing;
    app.light_bake_auto_tick(60_000);
    app.pairing.play_state = PlayState::Idle;
    app.light_bake_auto_tick(61_000);
    assert!(app.light_bake.auto.ask);
    app.light_bake_ask_accept();
    assert!(!app.light_bake.auto.ask && !app.light_bake.auto.scheduler().unwrap().held());
}

#[test]
fn stop_with_nothing_dirty_lets_go_without_asking() {
    use crate::play::warm::PlayState;
    let mut app = App::new();
    app.loaded = Some("ascension".into());
    app.light_bake.auto.observe("ascension", scan(&[(0, Bundle::Current)], 1), &NoAreas, 0);
    app.light_bake.auto.seen = (app.session.world_rev(), app.package_sets.rev(), 0);
    app.pairing.play_state = PlayState::Playing;
    app.light_bake_auto_tick(10_000);
    app.pairing.play_state = PlayState::Idle;
    app.light_bake_auto_tick(11_000);
    assert!(!app.light_bake.auto.ask);
    assert!(!app.light_bake.auto.scheduler().unwrap().held());
}
