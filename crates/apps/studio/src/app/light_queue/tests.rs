//! The bake queue: its order, its advance, Cancel, a failed map, the
//! maps `all` takes, the dialog's plan, and the queue's API shapes. The
//! jobs run a fake `h2` (a shell script printing what
//! `h2 lighting lightmaps` prints).
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use super::*;

fn plan(maps: &[&str]) -> Plan {
    Plan {
        maps: maps.iter().map(|m| (*m).to_owned()).collect(),
        bsps: Bsps::All,
        tier: "standard".into(),
        memory: "balanced".into(),
        skip_up_to_date: true,
    }
}

fn obs(done: bool, state: &str, finished: usize, baked: usize) -> Obs {
    Obs {
        done,
        failed: matches!(state, "failed" | "stopped"),
        state: state.into(),
        error: (state == "failed").then(|| "boom".to_owned()),
        finished,
        kept: finished - baked,
        baked,
        seconds: 1.0,
        progress: 0,
    }
}

#[test]
fn the_queue_runs_its_maps_in_order_one_at_a_time() {
    let mut q = Queue::new(&plan(&["a", "b", "c"]), |_| None);
    assert!(q.active());
    assert_eq!(q.next(), Some(0));
    q.begin(0, 10);
    assert_eq!(q.next(), None, "one runs at a time");
    q.observe(0, &obs(false, "running", 1, 1));
    assert_eq!((q.items[0].state.clone(), q.items[0].percent), (ItemState::Running, 50), "1 of the 2 BSPs assumed");
    q.observe(0, &obs(true, "success", 2, 2));
    assert_eq!(q.items[0].state, ItemState::Done);
    assert_eq!(q.next(), Some(1));
    q.begin(1, 11);
    q.observe(1, &obs(true, "success", 2, 2));
    q.begin(2, 12);
    assert_eq!(q.counts(), [0, 1, 2, 0, 0, 0]);
    q.observe(2, &obs(true, "success", 2, 2));
    assert!(!q.active());
    assert_eq!((q.state_name(), q.percent(), q.next()), ("done", 100, None));
    assert_eq!(q.items.iter().map(|i| i.job).collect::<Vec<_>>(), [Some(10), Some(11), Some(12)]);
}

#[test]
fn a_failed_map_does_not_stop_the_queue_and_a_current_one_reads_kept() {
    let mut q = Queue::new(&plan(&["a", "b", "c"]), |_| None);
    q.begin(0, 1);
    q.observe(0, &obs(true, "failed", 1, 0));
    assert_eq!(q.items[0].state, ItemState::Failed("boom".into()));
    assert_eq!(q.next(), Some(1), "the next map starts after a failure");
    q.fail(1, "no GPU".into());
    assert_eq!(q.next(), Some(2));
    q.begin(2, 3);
    q.observe(2, &obs(true, "success", 2, 0));
    assert_eq!(q.items[2].state, ItemState::Kept, "every BSP was up to date");
    assert_eq!(q.counts(), [0, 0, 0, 1, 2, 0]);
    assert!(!q.active());
}

#[test]
fn cancel_stops_the_running_job_and_drops_the_rest() {
    let mut q = Queue::new(&plan(&["a", "b", "c"]), |_| None);
    q.begin(0, 7);
    assert_eq!(q.cancel(), Some(7), "the job to stop");
    assert_eq!(q.dropped(), 2);
    assert_eq!(q.next(), None, "nothing starts after Cancel");
    assert!(q.active(), "the running map is still ending");
    q.observe(0, &obs(true, "stopped", 0, 0));
    assert_eq!(q.items[0].state, ItemState::Cancelled);
    assert!(!q.active());
    assert_eq!((q.items[0].percent, q.percent()), (0, 0), "nothing of it was baked");
    assert_eq!(q.state_name(), "cancelled");
    // A job that failed as it was killed reads cancelled too.
    let mut q = Queue::new(&plan(&["a"]), |_| None);
    q.begin(0, 1);
    q.cancel();
    q.observe(0, &obs(true, "failed", 0, 0));
    assert_eq!(q.items[0].state, ItemState::Cancelled);
}

#[test]
fn the_percents_the_summary_and_the_estimate() {
    assert_eq!(item_percent(40, 0, 2), 20, "a paced bake's own");
    assert_eq!(item_percent(0, 1, 4), 25);
    assert_eq!(item_percent(0, 5, 4), 83, "more BSPs than expected never reads 100");
    let mut q = Queue::new(&Plan { bsps: Bsps::One(0), ..plan(&["a", "b"]) }, |_| Some(9));
    assert_eq!(q.items[0].total, 1, "a picked BSP is one");
    assert_eq!(q.estimate_seconds(), 12.0);
    q.begin(0, 1);
    q.observe(0, &obs(true, "success", 1, 1));
    assert_eq!((q.percent(), q.estimate_seconds()), (50, 6.0));
    let q = Queue::new(&plan(&["a", "b"]), |m| (m == "a").then_some(5));
    assert_eq!(q.items.iter().map(|i| i.total).collect::<Vec<_>>(), [5, ASSUMED_BSPS]);
    assert_eq!(summary(12, 31, 31.0 * 6.0), "12 levels, 31 BSPs, about 4 min");
    assert_eq!(summary(1, 1, 6.0), "1 level, 1 BSP, about 6 s");
}

#[test]
fn the_dialog_plans_its_scope() {
    let mut d = Dialog::default();
    let all = vec!["a".to_owned(), "b".to_owned()];
    // Current map, every BSP, then a picked one.
    let p = d.plan(Some("ascension"), &all).unwrap();
    assert_eq!((p.maps, p.bsps, p.tier.as_str(), p.memory.as_str(), p.skip_up_to_date), (vec!["ascension".to_owned()], Bsps::All, "standard", "balanced", true));
    d.all_bsps = false;
    d.bsp = 2;
    assert_eq!(d.plan(Some("ascension"), &all).unwrap().bsps, Bsps::One(2));
    assert!(d.plan(None, &all).is_err(), "no open level");
    // Picked maps, sorted; none picked is refused.
    d.scope = Scope::Maps;
    assert!(d.plan(Some("x"), &all).unwrap_err().contains("at least one"));
    d.picked.insert("zanzibar".into());
    d.picked.insert("lockout".into());
    d.tier = 2;
    d.memory = 0;
    d.skip_up_to_date = false;
    let p = d.plan(None, &all).unwrap();
    assert_eq!((p.maps.clone(), p.bsps, p.tier.as_str(), p.memory.as_str(), p.skip_up_to_date), (vec!["lockout".to_owned(), "zanzibar".to_owned()], Bsps::All, "final", "low", false));
    d.counts.insert("lockout".into(), 3);
    assert_eq!(d.summary_of(&p), "2 levels, 5 areas, about 30 s");
    d.scope = Scope::All;
    assert_eq!(d.plan(None, &all).unwrap().maps, all);
    assert!(d.plan(None, &[]).is_err());
}

#[test]
fn a_queue_refuses_what_the_verb_would() {
    let mut app = App::new();
    let mut p = plan(&["a"]);
    p.tier = "ultra".into();
    assert!(app.light_queue_start(p).unwrap_err().contains("tier"));
    let mut p = plan(&["a"]);
    p.memory = "huge".into();
    assert!(app.light_queue_start(p).unwrap_err().contains("memory"));
    assert!(app.light_queue_start(plan(&[" "])).unwrap_err().contains("no levels to bake"));
    assert!(app.light_queue_cancel().is_err(), "nothing to cancel");
}

/// A fake `h2` that writes its arguments to `args` and runs `body`.
#[cfg(unix)]
fn fake_h2(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("h2");
    let args = dir.join("args");
    std::fs::write(&script, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nprintf -- '--\\n' >> '{}'\n{body}\n", args.display(), args.display())).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
fn app_with(dir: &Path, body: &str) -> App {
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    app.jobs.set_program(fake_h2(dir, body));
    // Every map these tests queue is a custom one (`light_bake::gate`).
    for map in ["a", "b", "c", "x", "alpha", "bad", "same", "gamma", "busy", "ascension", "zanzibar"] {
        crate::app::light_bake::gate::studio_map(&dir.join("data"), map);
    }
    app
}

/// Ticks the queue until it has nothing left to run.
#[cfg(unix)]
fn drain(app: &mut App) {
    for _ in 0..600 {
        app.light_queue_tick();
        if !app.light_bake.queue.active() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the queue did not end: {}", app.light_bake.queue.json());
}

/// `$3` is the map: `bad` fails, `same` keeps, the rest bake.
#[cfg(unix)]
const BODY: &str = "echo \"lightmaps: $3 BSP 0: baking at standard\"\n\
case \"$3\" in\n\
bad) echo \"lightmaps: $3 BSP 0: failed in 1.0 s: boom\" >&2; exit 1;;\n\
same) echo \"lightmaps: $3 BSP 0 standard: kept in 0.0 s, 100 bytes\";;\n\
*) echo \"lightmaps: $3 BSP 0 standard: baked in 0.1 s, 100 bytes\";;\n\
esac";

#[cfg(unix)]
#[test]
fn the_queue_bakes_each_map_through_the_job_and_goes_on_past_a_failure() {
    let t = tempfile::tempdir().unwrap();
    let mut app = app_with(t.path(), BODY);
    let mut p = plan(&["alpha", "bad", "same", "gamma"]);
    p.memory = "low".into();
    assert_eq!(app.light_queue_start(p).unwrap(), 4);
    assert!(app.light_queue_start(plan(&["x"])).unwrap_err().contains("queue is running"));
    drain(&mut app);
    let q = &app.light_bake.queue;
    let states: Vec<&str> = q.items.iter().map(|i| i.state.name()).collect();
    assert_eq!(states, ["done", "failed", "kept", "done"]);
    assert_eq!(q.items[1].state, ItemState::Failed("lightmaps: bad BSP 0: failed in 1.0 s: boom".into()), "{:?}", q.items[1].state);
    let jobs: Vec<u64> = q.items.iter().map(|i| i.job.unwrap()).collect();
    assert!(jobs.windows(2).all(|w| w[0] < w[1]), "started in order: {jobs:?}");
    assert_eq!(q.percent(), 100);
    // Each run got its map, the tier, the memory profile and `--resume`.
    let args = std::fs::read_to_string(t.path().join("args")).unwrap();
    let runs: Vec<Vec<&str>> = args.split("--\n").filter(|r| !r.is_empty()).map(|r| r.lines().collect()).collect();
    assert_eq!(runs.len(), 4);
    assert_eq!(&runs[0][..3], ["lighting", "lightmaps", "alpha"]);
    assert_eq!(runs[3][2], "gamma");
    for run in &runs {
        for flag in ["--all", "--tier", "standard", "--memory", "low", "--resume"] {
            assert!(run.contains(&flag), "{flag} in {run:?}");
        }
    }
    // A finished queue starts another.
    assert!(app.light_queue_start(plan(&["alpha"])).is_ok());
    drain(&mut app);
}

#[cfg(unix)]
#[test]
fn skipping_up_to_date_maps_off_leaves_out_resume() {
    let t = tempfile::tempdir().unwrap();
    let mut app = app_with(t.path(), BODY);
    let mut p = plan(&["alpha"]);
    p.skip_up_to_date = false;
    app.light_queue_start(p).unwrap();
    drain(&mut app);
    let args = std::fs::read_to_string(t.path().join("args")).unwrap();
    assert!(!args.contains("--resume"), "{args}");
}

#[cfg(unix)]
#[test]
fn cancelling_the_queue_stops_the_job_and_drops_the_rest() {
    let t = tempfile::tempdir().unwrap();
    let mut app = app_with(t.path(), "echo \"lightmaps: $3 BSP 0: baking at standard\"\nsleep 30");
    app.light_queue_start(plan(&["a", "b", "c"])).unwrap();
    assert_eq!(app.light_bake.queue.running(), Some(0));
    assert_eq!(app.light_queue_cancel().unwrap(), 2);
    drain(&mut app);
    let q = &app.light_bake.queue;
    assert_eq!(q.items.iter().map(|i| i.state.name()).collect::<Vec<_>>(), ["cancelled", "cancelled", "cancelled"]);
    assert_eq!(q.items.iter().filter(|i| i.job.is_some()).count(), 1, "only the first ever started");
    assert_eq!(q.state_name(), "cancelled");
    assert!(!app.light_bake.queue.active());
    // The next bake of its own is not the stopped queue's.
    for _ in 0..200 {
        app.poll_jobs();
        if !app.light_bake_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let ask = BakeAsk { map: "a".into(), bsps: crate::app::light_bake::Bsps::All, tier: "draft".into(), pages: Vec::new(), background: false, memory: None, resume: false };
    let job = app.light_bake_start(ask).unwrap();
    assert!(app.light_bake.queue.items.is_empty());
    app.light_bake_cancel(job).unwrap();
}

/// The lens's Cancel names the running item's job: it cancels the whole
/// queue, and nothing starts again however often the frame pumps.
#[cfg(unix)]
#[test]
fn cancelling_the_running_job_of_a_queue_starts_nothing_again() {
    let t = tempfile::tempdir().unwrap();
    let mut app = app_with(t.path(), "echo \"lightmaps: $3 BSP 0: baking at standard\"\nsleep 30");
    app.light_queue_start(plan(&["a", "b", "c"])).unwrap();
    let job = app.light_bake.queue.items[0].job.unwrap();
    // The child has started once its shell has written its arguments: a
    // Cancel before that stops a process that never ran (and a loaded
    // machine can be slow to run the shell).
    let started = std::time::Instant::now();
    while !t.path().join("args").exists() {
        assert!(started.elapsed() < Duration::from_secs(20), "the fake h2 never started");
        std::thread::sleep(Duration::from_millis(10));
    }
    app.light_bake_cancel(job).unwrap();
    for _ in 0..40 {
        app.light_queue_tick();
        app.light_bake_auto_tick(1_000_000);
        app.light_bake_settle();
        std::thread::sleep(Duration::from_millis(25));
    }
    let q = &app.light_bake.queue;
    assert!(!q.active());
    assert!(q.items.iter().all(|i| i.state == ItemState::Cancelled), "{:?}", q.items);
    assert!(!app.light_bake_running(), "no job is running");
    let args = std::fs::read_to_string(t.path().join("args")).unwrap();
    assert_eq!(args.matches("--\n").count(), 1, "one child was ever started: {args}");
}

#[cfg(unix)]
#[test]
fn the_queue_waits_for_a_bake_that_is_running_and_the_background_bake_waits_for_the_queue() {
    use crate::app::light_bake::Bsps as B;
    let t = tempfile::tempdir().unwrap();
    let mut app = app_with(t.path(), "echo \"lightmaps: $3 BSP 0: baking at standard\"\nsleep 1");
    let ask = BakeAsk { map: "busy".into(), bsps: B::One(0), tier: "standard".into(), pages: Vec::new(), background: true, memory: None, resume: false };
    let first = app.light_bake_start(ask).unwrap();
    // A bake is running: the queue refuses to start on top of it.
    assert!(app.light_queue_start(plan(&["a"])).unwrap_err().contains("is running"));
    app.light_bake_cancel(first).unwrap();
    for _ in 0..200 {
        app.poll_jobs();
        if !app.light_bake_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    app.light_queue_start(plan(&["a"])).unwrap();
    assert!(app.light_bake.queue.active());
    // While the queue has work the background bake takes no scan.
    app.light_bake.auto.enabled = true;
    app.light_bake_auto_tick(1_000);
    assert!(app.light_bake.auto.scheduler().is_none(), "paused");
    app.light_queue_cancel().unwrap();
    drain(&mut app);
}

#[test]
fn a_queue_naming_a_map_that_is_not_custom_is_refused_whole() {
    let t = tempfile::tempdir().unwrap();
    let data = t.path().join("data");
    crate::app::light_bake::gate::studio_map(&data, "courtyard");
    let mut app = App::new();
    app.set_data_root(data);
    app.jobs.set_program(t.path().join("absent-h2"));
    let why = app.light_queue_start(plan(&["courtyard", "ascension"])).unwrap_err();
    assert!(why.contains("ascension is not a level made in ick"), "{why}");
    assert!(!app.light_bake.queue.active() && app.light_bake.queue.items.is_empty(), "nothing queued");
    let why = app.light_queue_start(plan(&["lockout", "zanzibar"])).unwrap_err();
    assert!(why.starts_with("2 levels were not made in ick"), "{why}");
    // All maps: the custom ones alone.
    assert_eq!(app.light_queue_all_maps(), ["courtyard"]);
    assert!(app.light_queue_sections("").iter().all(|s| s.maps.iter().all(|(stem, _)| stem == "courtyard")));
}

#[test]
fn the_api_lists_the_queue_and_takes_maps() {
    use studio_proto::{code, method as m};
    let t = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.set_data_root(t.path().join("data"));
    let mut api = crate::api::Api::new();
    let names: Vec<&str> = api.methods().iter().map(|d| d.name).collect();
    assert!(names.contains(&m::LIGHTING_BAKE_QUEUE));
    // Nothing queued: an idle queue with its shape.
    let v = api.call(&mut app, m::LIGHTING_BAKE_QUEUE, json!({})).unwrap();
    assert_eq!((v["state"].clone(), v["active"].clone(), v["percent"].clone(), v["items"].clone()), (json!("idle"), json!(false), json!(0), json!([])));
    for key in ["tier", "memory", "skip_up_to_date", "counts", "estimate_seconds", "summary"] {
        assert!(v.get(key).is_some(), "{key}");
    }
    // `maps` and `map` are two ways to name the map.
    let e = api.call(&mut app, m::LIGHTING_BAKE, json!({"maps": ["a"], "map": "b"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = api.call(&mut app, m::LIGHTING_BAKE, json!({"maps": []})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = api.call(&mut app, m::LIGHTING_BAKE, json!({"maps": "some"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = api.call(&mut app, m::LIGHTING_BAKE, json!({"maps": [1]})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = api.call(&mut app, m::LIGHTING_BAKE, json!({"maps": ["a", "b"], "bsp": 1})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "a BSP is of one map");
    let e = api.call(&mut app, m::LIGHTING_BAKE, json!({"maps": ["a"], "memory": "huge"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = api.call(&mut app, m::LIGHTING_BAKE, json!({"maps": ["a"], "tier": "ultra"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    // No level made in ick here: `all` finds none.
    let e = api.call(&mut app, m::LIGHTING_BAKE, json!({"maps": "all"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    // Cancel with no queue and no bake is refused as before.
    assert!(api.call(&mut app, m::LIGHTING_BAKE_CANCEL, json!({})).is_err());
}

#[cfg(unix)]
#[test]
fn the_api_starts_reads_and_cancels_a_queue() {
    use studio_proto::method as m;
    let t = tempfile::tempdir().unwrap();
    let mut app = app_with(t.path(), "echo \"lightmaps: $3 BSP 0: baking at standard\"\nsleep 30");
    let mut api = crate::api::Api::new();
    let v = api
        .call(&mut app, m::LIGHTING_BAKE, json!({"maps": ["ascension", "zanzibar", "Ascension"], "tier": "draft", "memory": "high", "skip_up_to_date": false}))
        .unwrap();
    assert_eq!((v["queued"].clone(), v["tier"].clone(), v["all"].clone()), (json!(2), json!("draft"), json!(true)), "a map once");
    assert_eq!(v["queue"]["items"][0]["map"], "ascension");
    let q = api.call(&mut app, m::LIGHTING_BAKE_QUEUE, json!({})).unwrap();
    assert_eq!((q["state"].clone(), q["skip_up_to_date"].clone(), q["memory"].clone()), (json!("running"), json!(false), json!("high")));
    assert_eq!((q["items"][0]["state"].clone(), q["items"][1]["state"].clone()), (json!("running"), json!("queued")));
    assert_eq!(q["counts"]["queued"], 1);
    let e = api.call(&mut app, m::LIGHTING_BAKE, json!({"maps": ["x"]})).unwrap_err();
    assert!(e.message.contains("running"), "{}", e.message);
    let c = api.call(&mut app, m::LIGHTING_BAKE_CANCEL, json!({})).unwrap();
    assert_eq!((c["queue"].clone(), c["dropped"].clone()), (json!("cancelled"), json!(1)));
    let q = api.call(&mut app, m::LIGHTING_BAKE_QUEUE, json!({"wait_ms": 20_000})).unwrap();
    assert_eq!((q["state"].clone(), q["active"].clone()), (json!("cancelled"), json!(false)));
    assert_eq!(q["items"][1]["state"], "cancelled");
}
