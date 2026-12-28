//! `playtest.static` over the invented map with sectors
//! (`fixture::fixture_with_pathfinding`: the room at `ROOM_AT`, walled at
//! its low and high x) and an invented bots' mesh: two floor halves
//! walked between, and an island past the room's far wall
//! (docs/apps/studio/playtest.md, "Static checks", slice PT1).

use super::*;

/// The bots' cache for the fixture map: polygon 0 the room's low-x half,
/// polygon 1 its high-x half, linked both ways; polygon 2 a 5 by 5 square
/// 10 units past the far wall, linked to nothing. An empty spots file so
/// nothing is scanned.
fn invented_mesh(data: &Path, map_bytes: &[u8]) {
    use bots::nav::{Edge, Kind, NavMesh, Poly};
    let dir = bots::cache::dir(data);
    std::fs::create_dir_all(&dir).unwrap();
    let fingerprint = bots::autonav::fingerprint(&map_bytes[..bots::autonav::MAP_HEADER_LEN]);
    let [x, y, _] = fixture::ROOM_AT;
    let quad = |x0: f32, y0: f32, w: f32, h: f32| {
        Poly::new(vec![
            [x + x0, y + y0, 0.0],
            [x + x0 + w, y + y0, 0.0],
            [x + x0 + w, y + y0 + h, 0.0],
            [x + x0, y + y0 + h, 0.0],
        ])
    };
    let edge = |from, to| Edge {
        from,
        to,
        a: [x + 5.0, y, 0.0],
        b: [x + 5.0, y + 10.0, 0.0],
        kind: Kind::Walk,
    };
    let nav = NavMesh::new(
        vec![
            quad(0.0, 0.0, 5.0, 10.0),
            quad(5.0, 0.0, 5.0, 10.0),
            quad(20.0, 0.0, 5.0, 5.0),
        ],
        vec![edge(0, 1), edge(1, 0)],
    );
    let file = bots::cache::MapData {
        nav,
        walls: bots::los::Walls::new(Vec::new()),
        places: Default::default(),
    };
    std::fs::write(
        dir.join(bots::cache::file_name("fixture", 0)),
        file.to_bytes(bots::cache::Stamp::now(fingerprint)),
    )
    .unwrap();
    bots::spots::write(&dir, "fixture", bots::spots::stamp(fingerprint), &[]).unwrap();
}

fn set(api: &mut Api, app: &mut App, index: usize, field: &str, value: Value) {
    call(
        api,
        app,
        m::SCENARIO_SET,
        json!({"block": "starting_locations", "index": index, "field": field, "value": value}),
    );
}

/// The info findings of one kind: a start in sight of another side's is
/// what a retail map has by design, so info, never a problem.
fn info_of(r: &Value, kind: &str) -> Vec<Value> {
    r["info"].as_array().unwrap().iter().filter(|p| p["kind"] == kind).cloned().collect()
}

fn of_kind(r: &Value, kind: &str) -> Vec<Value> {
    r["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["kind"] == kind)
        .cloned()
        .collect()
}

fn ready(r: &Value, game_type: &str) -> Value {
    r["ready"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["game_type"] == game_type)
        .unwrap_or_else(|| panic!("no {game_type} in {r}"))
        .clone()
}

fn targets(problems: &[Value]) -> Vec<Value> {
    problems.iter().map(|p| p["target"].clone()).collect()
}

/// An off-mesh spawn, an island, two spawns in sight and a missing flag
/// are each found; moving a start onto the island makes it unreachable,
/// and the room's wall hides it from the other.
#[test]
fn playtest_static_finds_each_problem_on_the_invented_map() {
    let t = Temp::new("playtest-static");
    let mut app = app(&t);
    let mut api = Api::new();
    let bytes = fixture::fixture_with_pathfinding();
    invented_mesh(&t.path("data"), &bytes);
    open_map(&mut api, &mut app, &t, "playtest.map", bytes);
    let [x, y, _] = fixture::ROOM_AT;

    // Start 0 on the low half; start 1 where the fixture has it, far off
    // the mesh. Both are team 1.
    set(
        &mut api,
        &mut app,
        0,
        "position",
        json!([x + 2.0, y + 5.0, 0.0]),
    );
    let r = call(
        &mut api,
        &mut app,
        m::PLAYTEST_STATIC,
        json!({"wait": true}),
    );
    assert_eq!(r["nav"], "ready", "{r}");
    assert_eq!(r["ok"], false);
    assert_eq!(
        targets(&of_kind(&r, "off_mesh")),
        [json!({"block": "starting_locations", "index": 1})],
        "{r}"
    );
    // An item or flag off the floor is info.
    let info: Vec<Value> = r["info"].as_array().unwrap().iter().filter(|p| p["kind"] == "off_mesh").cloned().collect();
    assert_eq!(
        targets(&info),
        [
            json!({"block": "netgame_equipment", "index": 0}),
            json!({"block": "netgame_flags", "index": 0}),
        ],
        "{r}"
    );
    assert!(of_kind(&r, "island").is_empty(), "an island is info: {r}");
    let islands: Vec<Value> = r["info"].as_array().unwrap().iter().filter(|p| p["kind"] == "island").cloned().collect();
    assert_eq!(
        targets(&islands),
        [json!({"kind": "poly", "index": 2})],
        "{r}"
    );
    assert!(
        islands[0]["text"]
            .as_str()
            .unwrap()
            .contains("25.0 square units")
    );
    assert!(info_of(&r, "in_sight").is_empty(), "one team: {r}");
    let slayer = ready(&r, "Slayer");
    assert_eq!(slayer["ok"], false, "one start on the mesh: {r}");
    // The fixture's one flag is an Assault bomb spawn: no CTF flag.
    let ctf = ready(&r, "Capture the Flag");
    assert_eq!(ctf["ok"], false);
    assert!(
        ctf["missing"]
            .as_array()
            .unwrap()
            .contains(&json!("a ctf_flag_spawn flag for team 0")),
        "{ctf}"
    );

    // Start 1 on the high half, on team 0: both on the mesh, in sight.
    set(
        &mut api,
        &mut app,
        1,
        "position",
        json!([x + 8.0, y + 5.0, 0.0]),
    );
    set(&mut api, &mut app, 1, "team", json!(0));
    let r = call(
        &mut api,
        &mut app,
        m::PLAYTEST_STATIC,
        json!({"wait": true}),
    );
    let off = targets(&of_kind(&r, "off_mesh"));
    assert!(
        !off.contains(&json!({"block": "starting_locations", "index": 1})),
        "{r}"
    );
    let seen = info_of(&r, "in_sight");
    assert_eq!(
        targets(&seen),
        [json!({"block": "starting_locations", "index": 0})],
        "{r}"
    );
    assert!(seen[0]["text"].as_str().unwrap().contains("0 and 1"), "{r}");
    assert!(of_kind(&r, "unreachable").is_empty(), "{r}");
    assert_eq!(ready(&r, "Slayer")["ok"], true, "{r}");
    assert_eq!(ready(&r, "Capture the Flag")["ok"], false);

    // Start 1 on the island: neither start reaches the other, the island
    // is reached, and the far wall hides one from the other.
    set(
        &mut api,
        &mut app,
        1,
        "position",
        json!([x + 22.0, y + 2.0, 0.0]),
    );
    let r = call(
        &mut api,
        &mut app,
        m::PLAYTEST_STATIC,
        json!({"wait": true}),
    );
    assert_eq!(
        targets(&of_kind(&r, "unreachable")),
        [
            json!({"block": "starting_locations", "index": 0}),
            json!({"block": "starting_locations", "index": 1}),
        ],
        "{r}"
    );
    assert!(r["info"].as_array().unwrap().iter().all(|p| p["kind"] != "island"), "{r}");
    assert!(info_of(&r, "in_sight").is_empty(), "the wall: {r}");
}

/// With no map open there is nothing to check.
#[test]
fn playtest_static_needs_a_map() {
    let mut app = App::new();
    let mut api = Api::new();
    assert_eq!(
        code_of(api.call(&mut app, m::PLAYTEST_STATIC, json!({}))),
        code::NO_DOCUMENT
    );
}

// ---- playtest.run and its readers, over a fake sim (slice PT4) ----

use crate::app::playtest::fake::Fake;

fn provider(t: &Temp) -> (crate::api::playtest::Playtest, Fake) {
    let fake = Fake::new(t.path("playtest"));
    (
        crate::api::playtest::Playtest::with_source(Box::new(fake.clone())),
        fake,
    )
}

fn ask(
    p: &mut crate::api::playtest::Playtest,
    app: &mut App,
    method: &str,
    params: Value,
) -> Reply {
    use crate::api::Provider;
    p.call(app, method, &params)
        .expect("the provider answers it")
}

fn ok(p: &mut crate::api::playtest::Playtest, app: &mut App, method: &str, params: Value) -> Value {
    ask(p, app, method, params.clone()).unwrap_or_else(|e| panic!("{method} {params}: {e}"))
}

/// The invented map with both starts on the bots' mesh, so Slayer is
/// ready.
fn ready_map(t: &Temp, api: &mut Api, app: &mut App) {
    let bytes = fixture::fixture_with_pathfinding();
    invented_mesh(&t.path("data"), &bytes);
    open_map(api, app, t, "playtest.map", bytes);
    let [x, y, _] = fixture::ROOM_AT;
    set(api, app, 0, "position", json!([x + 2.0, y + 5.0, 0.0]));
    set(api, app, 1, "position", json!([x + 8.0, y + 5.0, 0.0]));
    set(api, app, 1, "team", json!(0));
}

/// With nothing ready to play (no runner found, or no game type the static
/// checks call ready) the call is refused; the readers say there is nothing.
#[test]
fn playtest_run_is_refused_with_nothing_ready_to_play() {
    let t = Temp::new("playtest-no-runner");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(
        code_of(api.call(&mut app, m::PLAYTEST_RUN, json!({"wait": true, "preset": "probe"}))),
        code::REFUSED
    );
    let s = call(&mut api, &mut app, m::PLAYTEST_STATUS, json!({}));
    assert_eq!(
        (s["state"].clone(), s["run"].clone()),
        (json!("none"), Value::Null)
    );
    assert_eq!(
        call(&mut api, &mut app, m::PLAYTEST_RESULT, json!({}))["state"],
        "none"
    );
    assert_eq!(
        call(&mut api, &mut app, m::PLAYTEST_CANCEL, json!({})),
        json!({"cancelled": false})
    );
}

/// A run, its progress, its partial and whole result, a repeat from the
/// cache and a cancel.
#[test]
fn playtest_run_status_result_and_cancel_over_a_fake_sim() {
    let t = Temp::new("playtest-run");
    let mut app = app(&t);
    let mut api = Api::new();
    ready_map(&t, &mut api, &mut app);
    let (mut p, fake) = provider(&t);

    // Bad calls start nothing.
    for params in [
        json!({"preset": "sprint"}),
        json!({"seeds": 0}),
        json!({"bots": 99}),
        json!({"game_types": "slayer"}),
        json!({"minutes": -1}),
    ] {
        let e = ask(&mut p, &mut app, m::PLAYTEST_RUN, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}");
    }
    let e = ask(
        &mut p,
        &mut app,
        m::PLAYTEST_RUN,
        json!({"wait": true, "game_types": ["ctf"]}),
    )
    .unwrap_err();
    assert_eq!(e.code, code::FAILED, "Capture the Flag is not ready: {e}");
    assert!(fake.w().batches.is_empty());

    let r = ok(
        &mut p,
        &mut app,
        m::PLAYTEST_RUN,
        json!({"wait": true, "preset": "probe", "seeds": 2}),
    );
    assert_eq!(
        r,
        json!({"run": "r1", "build": "b1", "state": "running", "preparing": null, "why": null, "matches": 2, "parallel": 2, "cached": false})
    );
    let s = ok(&mut p, &mut app, m::PLAYTEST_STATUS, json!({}));
    assert_eq!(
        (s["state"].clone(), s["done"].clone(), s["total"].clone()),
        (json!("running"), json!(0), json!(2))
    );
    let nothing = ok(&mut p, &mut app, m::PLAYTEST_RESULT, json!({}));
    assert_eq!(
        (nothing["traces"].clone(), nothing["partial"].clone()),
        (json!(0), json!(true))
    );

    // One match ends: its heat shows, its other measures are refused.
    let jobs = fake.jobs();
    fake.end(&jobs[0]);
    fake.fail(&jobs[1], "the guest faulted");
    let s = ok(&mut p, &mut app, m::PLAYTEST_STATUS, json!({"run": "r1"}));
    assert_eq!(s["done"], 2);
    assert_eq!(s["state"], "done");
    assert_eq!(s["coarse"], true);
    assert_eq!(s["failed"][0]["died"]["outcome"], "the guest faulted");
    let mut failed = s["failed"].clone();
    failed[0].as_object_mut().unwrap().remove("died");
    assert_eq!(
        failed,
        json!([{"game_type": "slayer", "seed": 2, "swapped": false, "why": "the guest faulted"}])
    );
    let r = ok(&mut p, &mut app, m::PLAYTEST_RESULT, json!({}));
    assert_eq!(
        (
            r["game_type"].clone(),
            r["traces"].clone(),
            r["partial"].clone()
        ),
        (json!("slayer"), json!(1), json!(false))
    );
    assert_eq!(r["seeds"], json!([1, 2]));
    assert_eq!(Path::new(r["match_file"].as_str().unwrap()), t.path("playtest/r1/match.json"), "{r}");
    assert_eq!(r["measures"]["heat"], json!({"ok": true}));
    assert_eq!(r["measures"]["spawns"]["ok"], false);
    assert_eq!(r["measures"]["spawns"]["refused"]["need"], 8);
    let heat = ok(
        &mut p,
        &mut app,
        m::PLAYTEST_RESULT,
        json!({"measure": "heat"}),
    );
    assert_eq!(heat["ok"], true);
    assert!(
        heat["value"]["deaths"]
            .as_array()
            .is_some_and(|d| !d.is_empty()),
        "{heat}"
    );
    let spawns = ok(
        &mut p,
        &mut app,
        m::PLAYTEST_RESULT,
        json!({"measure": "spawns"}),
    );
    assert_eq!(spawns["ok"], false);
    assert_eq!(spawns["refused"]["what"], "spawns");
    for bad in [
        json!({"measure": "nope"}),
        json!({"game_type": "ctf"}),
        json!({"run": "r9"}),
    ] {
        let e = ask(&mut p, &mut app, m::PLAYTEST_RESULT, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}");
    }

    // A run that had a failure plays again; one that did not reads the
    // cache.
    let again = ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"wait": true, "seeds": 1}));
    assert_eq!(again["cached"], false);
    fake.end_all();
    ok(&mut p, &mut app, m::PLAYTEST_STATUS, json!({}));
    let hit = ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"wait": true, "seeds": 1}));
    assert_eq!(
        (hit["run"].clone(), hit["cached"].clone()),
        (again["run"].clone(), json!(true))
    );

    // A cancel stops a running one.
    let third = ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"wait": true, "seeds": 3}));
    assert_eq!(
        ok(&mut p, &mut app, m::PLAYTEST_CANCEL, json!({})),
        json!({"cancelled": true})
    );
    let s = ok(
        &mut p,
        &mut app,
        m::PLAYTEST_STATUS,
        json!({"run": third["run"].clone()}),
    );
    assert_eq!(s["state"], "cancelled");
    assert_eq!(
        ok(&mut p, &mut app, m::PLAYTEST_CANCEL, json!({})),
        json!({"cancelled": false})
    );
}

/// Asks how the newest run is until `done` says so, as the page does each
/// frame. The checks are on a thread of their own.
fn look_until(p: &mut crate::api::playtest::Playtest, app: &mut App, done: impl Fn(&Value) -> bool) -> Value {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let s = ok(p, app, m::PLAYTEST_STATUS, json!({}));
        if done(&s) {
            return s;
        }
        assert!(std::time::Instant::now() < end, "{s}");
        std::thread::yield_now();
    }
}

/// `playtest.run` answers before the level is checked, and the matches
/// begin behind it. The same run again has the first one's result, and one
/// stopped before its matches begin never plays.
#[test]
fn playtest_run_answers_at_once_and_its_matches_begin_behind_it() {
    let t = Temp::new("playtest-at-once");
    let mut app = app(&t);
    let mut api = Api::new();
    ready_map(&t, &mut api, &mut app);
    let (mut p, fake) = provider(&t);

    let r = ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"seeds": 2}));
    assert_eq!((r["run"].clone(), r["state"].clone()), (json!("r1"), json!("running")), "{r}");
    assert!(r["preparing"].is_string(), "{r}");
    assert!(fake.w().batches.is_empty(), "nothing is played before the level is checked");
    let s = look_until(&mut p, &mut app, |s| s["preparing"].is_null());
    assert_eq!((s["state"].clone(), s["total"].clone()), (json!("running"), json!(2)), "{s}");
    fake.end_all();
    assert_eq!(ok(&mut p, &mut app, m::PLAYTEST_STATUS, json!({}))["state"], "done");

    ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"seeds": 2}));
    let s = look_until(&mut p, &mut app, |s| s["preparing"].is_null());
    assert_eq!(
        (s["run"].clone(), s["answered_by"].clone(), s["state"].clone(), s["done"].clone()),
        (json!("r2"), json!("r1"), json!("done"), json!(2)),
        "{s}"
    );
    assert_eq!(fake.w().batches.len(), 1, "the same matches are not played twice");

    ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"seeds": 3}));
    assert_eq!(ok(&mut p, &mut app, m::PLAYTEST_CANCEL, json!({})), json!({"cancelled": true}));
    let s = ok(&mut p, &mut app, m::PLAYTEST_STATUS, json!({}));
    assert_eq!((s["state"].clone(), s["preparing"].clone()), (json!("cancelled"), Value::Null), "{s}");
    assert_eq!(fake.w().batches.len(), 1);
}

/// A run whose matches cannot begin fails and says why.
#[test]
fn a_run_with_nothing_ready_fails_with_what_is_lacking() {
    let t = Temp::new("playtest-at-once-lacks");
    let mut app = app(&t);
    let mut api = Api::new();
    let bytes = fixture::fixture_with_pathfinding();
    invented_mesh(&t.path("data"), &bytes);
    open_map(&mut api, &mut app, &t, "playtest.map", bytes);
    let (mut p, fake) = provider(&t);
    ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({}));
    let s = look_until(&mut p, &mut app, |s| s["state"] != "running");
    assert_eq!(s["state"], "failed");
    assert!(s["why"].as_str().is_some_and(|w| w.contains("Slayer lacks")), "{s}");
    assert!(fake.w().batches.is_empty());
}

/// With no game type ready the call says what each lacks.
#[test]
fn playtest_run_names_what_a_map_lacks() {
    let t = Temp::new("playtest-lacks");
    let mut app = app(&t);
    let mut api = Api::new();
    let bytes = fixture::fixture_with_pathfinding();
    invented_mesh(&t.path("data"), &bytes);
    open_map(&mut api, &mut app, &t, "playtest.map", bytes);
    let (mut p, fake) = provider(&t);
    let e = ask(&mut p, &mut app, m::PLAYTEST_RUN, json!({"wait": true})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(
        e.message.contains("no game type is ready") && e.message.contains("Slayer lacks"),
        "{}",
        e.message
    );
    assert!(fake.w().batches.is_empty());
    assert_eq!(fake.w().builds, 0);
}

/// The playtest layers (slice PT5): hidden and empty before a run, each
/// counting its marks once the matches end, a refused measure counting
/// none and saying why, and shown ones changing the snapshot.
#[test]
fn playtest_layers_count_the_result_and_draw_in_the_snapshot() {
    let t = Temp::new("playtest-layers");
    let mut app = app(&t);
    let mut api = Api::new();
    ready_map(&t, &mut api, &mut app);
    let (mut p, fake) = provider(&t);
    let names = [
        "playtest_kills",
        "playtest_deaths",
        "playtest_spawns",
        "playtest_traffic",
        "playtest_flow",
        "playtest_unvisited",
        "playtest_sightlines",
        "playtest_weapon_use",
        "playtest_stuck",
    ];
    let rows = |api: &mut Api, app: &mut App| -> Vec<Value> {
        let r = call(api, app, m::VIEW_LAYERS, Value::Null);
        names
            .iter()
            .map(|n| r["layers"].as_array().unwrap().iter().find(|x| x["name"] == *n).unwrap().clone())
            .collect()
    };
    for row in rows(&mut api, &mut app) {
        assert_eq!((row["on"].clone(), row["count"].clone(), row["group"].clone()), (json!(false), json!(0), json!("Playtest")));
        assert_eq!(row["refused"], Value::Null);
    }

    ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"wait": true, "preset": "probe", "seeds": 2}));
    fake.end_all();
    ok(&mut p, &mut app, m::PLAYTEST_STATUS, json!({}));
    let r = rows(&mut api, &mut app);
    // The invented matches have twelve kills each at one place, victims on
    // three polygons; the sightlines have a segment per kill, and every
    // other measure had too few events.
    assert_eq!((r[0]["count"].clone(), r[1]["count"].clone()), (json!(1), json!(3)), "{r:?}");
    assert_eq!(r[0]["refused"], Value::Null);
    assert!(r[6]["count"].as_u64().unwrap() > 0, "{r:?}");
    assert_eq!(r[6]["refused"], Value::Null);
    for row in r[2..].iter().filter(|x| x["name"] != "playtest_sightlines") {
        assert_eq!(row["count"], 0, "{row}");
        assert!(row["refused"].as_str().is_some_and(|s| s.contains("too few")), "{row}");
    }

    // The same result for a named game type; the result stays on show.
    ok(&mut p, &mut app, m::PLAYTEST_RESULT, json!({"game_type": "slayer"}));
    assert_eq!(app.playtest.game_type, "slayer");

    // The layers draw over the map.
    let out = t.path("playtest.png");
    let params = json!({
        "out": out, "size": [128, 96],
        "camera": {"target": [0, 1, 0], "distance": 12, "yaw": 30, "pitch": 60}
    });
    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"set": {"structure": false}}));
    match api.call(&mut app, m::VIEW_SNAPSHOT, params.clone()) {
        Err(e) if e.code == code::NO_GPU => return,
        Ok(_) => {}
        Err(e) => panic!("view.snapshot: {e}"),
    }
    let hidden = png_pixels(&out);
    call(&mut api, &mut app, m::VIEW_LAYERS, json!({"set": {"playtest_kills": true, "playtest_deaths": true}}));
    call(&mut api, &mut app, m::VIEW_SNAPSHOT, params.clone());
    let shown = png_pixels(&out);
    let marks = shown.chunks_exact(4).zip(hidden.chunks_exact(4)).filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 6)).count();
    assert!(marks > 0, "the kill and death layers must draw marks");
    // A new result with nothing in it clears them.
    ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"wait": true, "preset": "probe", "seeds": 3}));
    call(&mut api, &mut app, m::VIEW_SNAPSHOT, params);
    // The renderer's dither moves a texel by a level or two between frames;
    // a mark moves it by far more.
    let after = png_pixels(&out);
    let marked = after.chunks_exact(4).zip(hidden.chunks_exact(4)).filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 6)).count();
    assert_eq!(marked, 0, "a run with no match ended draws nothing");
}

/// Before and after (slice PT6): `playtest.compare` between the baseline
/// and a new run, and `view.layers {diff}` drawing the same layers as
/// differences, refused while there is nothing to compare.
#[test]
fn playtest_compare_and_difference_layers_over_a_fake_sim() {
    let t = Temp::new("playtest-compare");
    let mut app = app(&t);
    let mut api = Api::new();
    ready_map(&t, &mut api, &mut app);
    let (mut p, fake) = provider(&t);
    let layer = |api: &mut Api, app: &mut App, params: Value, name: &str| -> Value {
        let r = call(api, app, m::VIEW_LAYERS, params);
        r["layers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == name)
            .unwrap()
            .clone()
    };

    // Nothing to compare yet.
    let c = ok(&mut p, &mut app, m::PLAYTEST_COMPARE, json!({}));
    assert_eq!(c["compared"], false);

    fake.w().jitter = true;
    ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"wait": true, "seeds": 8}));
    let first = ok(&mut p, &mut app, m::PLAYTEST_STATUS, json!({}));
    assert_eq!(first["compare_to"], Value::Null);
    fake.end_all();
    ok(&mut p, &mut app, m::PLAYTEST_STATUS, json!({}));
    let c = ok(&mut p, &mut app, m::PLAYTEST_COMPARE, json!({}));
    assert_eq!(c["compared"], false, "the baseline alone has nothing to be compared with: {c}");

    // The run shown is the baseline: a difference is refused and the
    // layers stay as they were.
    let e = api
        .call(&mut app, m::VIEW_LAYERS, json!({"diff": true}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{}", e.message);
    assert!(app.playtest.diff_with().is_none());
    let e = api
        .call(&mut app, m::VIEW_LAYERS, json!({"diff": 3}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);

    // The edit: a new build where the fights are three times as many.
    {
        let mut w = fake.w();
        w.build_key = "b2".into();
        w.kills = 36;
    }
    let r = ok(
        &mut p,
        &mut app,
        m::PLAYTEST_RUN,
        json!({"wait": true, "seeds": 8, "compare_to": "baseline"}),
    );
    assert_eq!(r["run"], "r2");
    fake.end_all();
    let s = ok(&mut p, &mut app, m::PLAYTEST_STATUS, json!({}));
    assert_eq!(s["compare_to"], "baseline");

    let c = ok(&mut p, &mut app, m::PLAYTEST_COMPARE, json!({}));
    assert_eq!((c["compared"].clone(), c["a"].clone(), c["b"].clone()), (json!(true), json!("r1"), json!("r2")));
    assert!(
        c["changed"].as_array().unwrap().contains(&json!("deaths_per_min")),
        "{c}"
    );
    let deaths = c["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "deaths_per_min")
        .unwrap();
    assert_eq!(deaths["changed"], true);
    assert!(deaths["spread"].as_f64().unwrap() >= 0.0);
    assert!(c["layers"]["deaths"]["marks"].as_u64().unwrap() > 0, "{c}");
    assert!(c["layers"]["traffic"]["refused"].as_str().is_some());
    assert_eq!(c["static"], json!({"gained": [], "lost": []}));
    for bad in [json!({"a": "r9"}), json!({"b": "r9"}), json!({"game_type": "ctf"})] {
        let e = ask(&mut p, &mut app, m::PLAYTEST_COMPARE, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}");
    }
    let same = ok(&mut p, &mut app, m::PLAYTEST_COMPARE, json!({"a": "r1", "b": "r1"}));
    assert_eq!(same["changed"], json!([]));

    // The layers as differences: more deaths at each polygon.
    let plain = layer(&mut api, &mut app, json!({"set": {"playtest_deaths": true}}), "playtest_deaths");
    assert_eq!(plain["count"], 3);
    let r = call(&mut api, &mut app, m::VIEW_LAYERS, json!({"diff": true}));
    assert_eq!(r["diff"], json!({"a": "r1", "b": "r2", "game_type": "slayer"}));
    let row = layer(&mut api, &mut app, Value::Null, "playtest_deaths");
    assert_eq!(row["count"], c["layers"]["deaths"]["marks"], "{row}");
    let sight = layer(&mut api, &mut app, Value::Null, "playtest_sightlines");
    assert!(sight["refused"].as_str().is_some_and(|s| s.contains("no difference layer")));
    // A named run does the same; false is the result itself again.
    let r = call(&mut api, &mut app, m::VIEW_LAYERS, json!({"diff": "r1"}));
    assert_eq!(r["diff"]["a"], "r1");
    let r = call(&mut api, &mut app, m::VIEW_LAYERS, json!({"diff": false}));
    assert_eq!(r["diff"], Value::Null);
    assert_eq!(layer(&mut api, &mut app, Value::Null, "playtest_deaths")["count"], 3);
}

#[test]
fn live_simulation_rejects_invalid_runs_before_launch() {
    let mut api = Api::new();
    let mut app = App::new();
    let m = m::PLAYTEST_SIMULATION;
    let idle = api.call(&mut app, m, json!({})).unwrap();
    assert_eq!(idle["state"], "idle");
    assert_eq!(idle["busy"], false);
    for bad in [
        json!({"action":"run","speed":3}),
        json!({"action":"run","kind":"chains","chain":7}),
        json!({"action":"run","kind":"drops","chain":3}),
        json!({"action":"run","seats":0}),
        json!({"action":"run","page_size":0}),
        json!({"action":"run","kind":"monster","page_size":437}),
        json!({"speed":2}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m, bad)), code::INVALID_PARAMS);
    }
    assert_eq!(code_of(api.call(&mut app, m, json!({"action":"save"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m, json!({"action":"run","speed":4,"kind":"chains"}))), code::NO_DOCUMENT);
}

/// The bots' mesh is read behind the answer, and `why` it never began is said.
#[test]
fn live_simulation_answers_before_the_level_is_read() {
    let t = Temp::new("sim-at-once");
    let mut app = app(&t);
    let mut api = Api::new();
    let bytes = fixture::fixture_with_pathfinding();
    invented_mesh(&t.path("data"), &bytes);
    open_map(&mut api, &mut app, &t, "playtest.map", bytes);
    assert!(app.session.bot_nav().is_none(), "nothing has read it yet");
    let m = m::PLAYTEST_SIMULATION;
    let run = json!({"action": "run", "scope": "all"});
    let asked = call(&mut api, &mut app, m, run.clone());
    assert_eq!((asked["state"].as_str(), asked["busy"].as_bool()), (Some("waiting"), Some(true)), "{asked}");
    assert_eq!(asked["preparing"], "Loading where the bots can walk");
    assert_eq!(code_of(api.call(&mut app, m, run.clone())), code::REFUSED, "one at a time");

    let stopped = call(&mut api, &mut app, m, json!({"action": "stop"}));
    assert_eq!((stopped["state"].as_str(), &stopped["preparing"]), (Some("cancelled"), &Value::Null), "{stopped}");

    // The invented level has no spots, so the run ends there and says so.
    call(&mut api, &mut app, m, run);
    app.wait_bot_nav();
    let ended = call(&mut api, &mut app, m, json!({}));
    assert_eq!((ended["state"].as_str(), ended["busy"].as_bool()), (Some("failed"), Some(false)), "{ended}");
    assert!(ended["status"].as_str().is_some_and(|why| why.contains("no") && why.contains("spots")), "{ended}");
}

#[test]
fn map_review_uses_the_draft_and_refuses_a_jump_after_an_edit() {
    let t = Temp::new("map-review");
    let mut app = app(&t);
    let mut api = Api::new();
    let bytes = fixture::fixture_with_pathfinding();
    invented_mesh(&t.path("data"), &bytes);
    open_map(&mut api, &mut app, &t, "playtest.map", bytes);
    let [x, y, _] = fixture::ROOM_AT;
    for i in 0..2 {
        set(&mut api, &mut app, i, "position", json!([x + 2.0, y + 5.0, 0.0]));
    }
    let r = call(&mut api, &mut app, m::MAP_REVIEW, json!({"wait":true,"show":true}));
    assert_eq!(r["show"], true);
    assert_eq!(r["busy"], false);
    assert_eq!(r["stale"], false);
    let i = r["findings"].as_array().unwrap().iter().position(|f| f["kind"] == "overlapping_spawns").unwrap();
    let jump = call(&mut api, &mut app, m::MAP_REVIEW, json!({"go":i}));
    assert_eq!(jump["selected"], i);
    let hidden = call(&mut api, &mut app, m::MAP_REVIEW, json!({"show":false}));
    assert_eq!(hidden["show"], false);
    assert_eq!(hidden["findings"], r["findings"]);
    set(&mut api, &mut app, 1, "position", json!([x + 5.0, y + 5.0, 0.0]));
    assert_eq!(code_of(api.call(&mut app, m::MAP_REVIEW, json!({"go":i}))), code::REFUSED);
    let again = call(&mut api, &mut app, m::MAP_REVIEW, json!({"wait":true,"refresh":true}));
    assert!(again["findings"].as_array().unwrap().iter().all(|f| f["kind"] != "overlapping_spawns"));
    app.modeling.level_collision_rev += 1;
    assert!(app.review_stale(), "collision edits invalidate a review independently of mesh edits");
}

/// What each match came to, one of them whole, and gone over in the World
/// with no game.
#[test]
fn a_match_that_ended_is_read_and_watched_with_no_game() {
    let t = Temp::new("playtest-watch");
    let mut app = app(&t);
    let mut api = Api::new();
    ready_map(&t, &mut api, &mut app);
    let (mut p, fake) = provider(&t);
    let map = app.loaded_map().unwrap().to_owned();
    fake.w().map = map.clone();
    assert_eq!(ok(&mut p, &mut app, m::PLAYTEST_MATCHES, json!({}))["state"], "none");
    assert_eq!(ask(&mut p, &mut app, m::PLAYTEST_WATCH, json!({"match": "slayer-s1"})).unwrap_err().code, code::REFUSED);

    ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"wait": true, "seeds": 2}));
    let jobs = fake.jobs();
    fake.end(&jobs[0]);
    fake.w().ended.last_mut().unwrap().trace = Ok(crate::app::training::watch::tests::trace(&map));
    let r = ok(&mut p, &mut app, m::PLAYTEST_MATCHES, json!({"match": "slayer-s1"}));
    let one = &r["matches"][0];
    assert_eq!((one["match"].as_str(), one["end"].as_str(), one["speed"].as_f64()), (Some("slayer-s1"), Some("game_over"), Some(15.0)));
    assert!(one["walked"].as_f64().unwrap() > 40.0, "blue walks: {one}");
    assert_eq!(r["matches"].as_array().unwrap().len(), 1, "the other has not ended");
    let death = &r["match"]["events"][0];
    assert_eq!((death["at"].as_f64(), death["kind"].as_str()), (Some(4.0), Some("kill")));
    assert_eq!(ask(&mut p, &mut app, m::PLAYTEST_MATCHES, json!({"match": "slayer-s2"})).unwrap_err().code, code::INVALID_PARAMS);

    let w = &ok(&mut p, &mut app, m::PLAYTEST_WATCH, json!({"match": "slayer-s1", "at": 4, "play": false}))["watching"];
    assert_eq!((w["run"].as_str(), w["match"].as_str(), w["open"].as_bool()), (Some("r1"), Some("slayer-s1"), Some(true)));
    assert_eq!(w["bots"][1]["name"], "Bot 2");
    assert_eq!((w["bots"][1]["kills"].as_u64(), w["bots"][0]["deaths"].as_u64()), (Some(1), Some(1)));
    assert_eq!(ok(&mut p, &mut app, m::PLAYTEST_WATCH, json!({"close": true}))["watching"], Value::Null);
}

/// A script is played whatever the level is ready for, and one that does
/// not build plays nothing.
#[test]
fn a_rules_script_is_played_in_place_of_a_game_type() {
    let t = Temp::new("playtest-script");
    let mut app = app(&t);
    let mut api = Api::new();
    ready_map(&t, &mut api, &mut app);
    let (mut p, fake) = provider(&t);
    let play = |app: &mut App, p: &mut crate::api::playtest::Playtest, script: &str| ask(p, app, m::PLAYTEST_RUN, json!({"wait": true, "script": script, "seeds": 1}));
    for bad in ["no such script", "/no/such/file.rules"] {
        assert_eq!(play(&mut app, &mut p, bad).unwrap_err().code, code::INVALID_PARAMS, "{bad}");
    }
    app.rules.text = "this is no script".into();
    assert!(play(&mut app, &mut p, "open").unwrap_err().message.contains("does not build"));
    assert!(fake.w().batches.is_empty());

    app.rules.open_starter("Slayer").unwrap();
    play(&mut app, &mut p, "open").unwrap();
    assert_eq!(fake.jobs()[0].id(), "script-s1");
    let s = ok(&mut p, &mut app, m::PLAYTEST_STATUS, json!({}));
    assert_eq!(s["script"].as_str(), Some(app.rules.title.as_str()));
}

#[test]
fn what_runs_with_no_picture_is_listed_with_what_is_lacking() {
    let t = Temp::new("playtest-kinds");
    let mut app = app(&t);
    let mut api = Api::new();
    let r = call(&mut api, &mut app, m::PLAYTEST_KINDS, json!({}));
    assert!(r["at_once"].as_u64().unwrap() >= 1);
    let of = |id: &str| r["kinds"].as_array().unwrap().iter().find(|k| k["id"] == id).unwrap().clone();
    assert_eq!(of("script")["method"], m::PLAYTEST_RUN);
    assert_eq!(of("campaign")["method"], m::PLAYTEST_LEVEL);
    for id in ["squads", "damage", "physics"] {
        assert_eq!(of(id)["method"], m::PLAYTEST_LEVEL, "{id}");
    }
    for id in ["match_now", "match_pace"] {
        assert_eq!(of(id)["method"], m::PLAYTEST_WATCH, "{id}");
    }
    assert!(of("events")["lacks"].is_string());
    assert!(of("events")["method"].is_null());
}

/// A match with a film is watched before it ends. One whose `h2` opened no
/// socket is not re-paced.
#[test]
fn a_match_that_is_played_is_named_and_watched() {
    let t = Temp::new("playtest-now");
    let mut app = app(&t);
    let mut api = Api::new();
    ready_map(&t, &mut api, &mut app);
    let (mut p, fake) = provider(&t);
    let map = app.loaded_map().unwrap().to_owned();
    fake.w().map = map.clone();
    let bad = json!({"seeds": 2, "films": "some"});
    assert_eq!(ask(&mut p, &mut app, m::PLAYTEST_RUN, bad).unwrap_err().code, code::INVALID_PARAMS);
    ok(&mut p, &mut app, m::PLAYTEST_RUN, json!({"wait": true, "seeds": 2, "films": "all"}));
    assert_eq!(ok(&mut p, &mut app, m::PLAYTEST_MATCHES, json!({}))["now"], json!([]), "none has begun its film");

    let job = fake.jobs()[1].clone();
    let files = crate::app::playtest_sim::run_dir(&t.path("playtest").join("r1"), &map, &job);
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join(crate::app::playtest_sim::FILM), b"").unwrap();
    assert_eq!(ok(&mut p, &mut app, m::PLAYTEST_MATCHES, json!({}))["now"], json!(["slayer-s2"]));

    let w = &ok(&mut p, &mut app, m::PLAYTEST_WATCH, json!({"match": "slayer-s2"}))["watching"];
    assert_eq!((w["match"].as_str(), w["live"].as_bool()), (Some("slayer-s2"), Some(true)));
    assert!(w["game"].is_null(), "it answers on nothing: {w}");
    let no = ask(&mut p, &mut app, m::PLAYTEST_WATCH, json!({"pace": "x4"})).unwrap_err();
    assert_eq!((no.code, no.message.as_str()), (code::REFUSED, crate::app::sim_work::Lack::Matches.says()));
}

#[test]
fn a_level_with_no_picture_says_why_nothing_is_done() {
    let mut api = Api::new();
    let mut app = App::new();
    let level = |api: &mut Api, app: &mut App, p: Value| api.call(app, m::PLAYTEST_LEVEL, p);
    assert_eq!(level(&mut api, &mut app, json!({})).unwrap()["state"], "none");
    let at = json!([0, 0, 0]);
    for p in [
        json!({"action": "start"}),
        json!({"action": "look"}),
        json!({"action": "stop"}),
        json!({"action": "follow"}),
        json!({"action": "squads"}),
        json!({"action": "place", "squad": 0, "at": at}),
        json!({"action": "drop", "tag": "vehi:objects/none", "at": at}),
        json!({"action": "shoot", "projectile": "proj:objects/none", "target": 1, "from": at, "to": [1, 0, 0]}),
    ] {
        assert_eq!(code_of(level(&mut api, &mut app, p.clone())), code::REFUSED, "{p}");
    }
    for p in [json!({"action": "place", "at": at}), json!({"action": "drop", "at": at}), json!({"action": "shoot", "from": at})] {
        assert_eq!(code_of(level(&mut api, &mut app, p.clone())), code::INVALID_PARAMS, "{p}");
    }
    assert_eq!(code_of(level(&mut api, &mut app, json!({"action": "pace"}))), code::INVALID_PARAMS, "which pace");
    assert_eq!(code_of(level(&mut api, &mut app, json!({"action": "pace", "pace": "x4"}))), code::REFUSED);
    assert_eq!(code_of(level(&mut api, &mut app, json!({"action": "sideways"}))), code::INVALID_PARAMS);
    level(&mut api, &mut app, json!({"action": "forget"})).unwrap();
}
