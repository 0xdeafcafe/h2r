//! The Engine pages' reads (`play::engine::live`): the parsers, the gate
//! (one read in flight, nothing read while hidden, replies of an earlier
//! session dropped) and, on Unix, reads of an invented game over its
//! socket: populated, empty, and a new process at the same socket.
use super::*;

fn ok(method: &'static str, v: Value) -> Answer {
    Answer { method, result: Ok(v) }
}

fn failed(method: &'static str, code: Option<i64>, why: &str) -> Answer {
    Answer { method, result: Err(Failed { code, message: format!("{method}: {why}"), late: false }) }
}

/// A call the game was too busy to answer in time.
fn late(method: &'static str) -> Answer {
    let message = format!("{method}: Resource temporarily unavailable (os error 35)");
    Answer { method, result: Err(Failed { code: None, message, late: true }) }
}

fn pools() -> Value {
    json!({"at": {"tick": 5}, "actors": 12, "decals": 300, "particles": null,
        "capacity": {"decals": 1024, "particles": 2048}})
}

fn memory() -> Value {
    json!({"footprint_bytes": 2000, "peak_bytes": 3000, "soft": 4000, "hard": 0,
        "growth_bytes_per_min": -12.5, "samples": [[0, 1000], [90000, 2000]],
        "probes": {"native.light_model_entries": 7, "gfx.pipeline_cache_entries": 3, "note": "x"},
        "reports": []})
}

fn page(total: u64, objects: Value) -> Value {
    json!({"at": {"tick": 900}, "total": total, "offset": 0, "more": false, "objects": objects})
}

fn in_flight(live: &mut Live, nonce: u64, which: Which) -> u64 {
    live.in_flight_for_test(nonce, which)
}

fn answer_with(live: &mut Live, nonce: u64, job: Job, answers: Vec<Answer>) {
    live.answer_for_test(nonce, job, answers);
}

#[test]
fn pools_pair_each_count_with_its_capacity() {
    let bars = parse_pools(&pools());
    let names: Vec<&str> = bars.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["actors", "decals", "particles"]);
    assert_eq!(bars[0], PoolBar { name: "actors".into(), used: Some(12), capacity: None });
    assert_eq!(bars[1].fraction(), Some(300.0 / 1024.0));
    assert_eq!((bars[2].used, bars[2].capacity, bars[2].fraction()), (None, Some(2048), None));
}

#[test]
fn host_memory_reads_footprint_limits_probes_and_uptime() {
    let m = parse_memory(&memory()).unwrap();
    assert_eq!((m.footprint, m.peak, m.soft, m.hard), (2000, 3000, 4000, 0));
    assert_eq!((m.uptime_ms, m.growth_per_min), (Some(90000), Some(-12.5)));
    let names: Vec<&str> = m.probes.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(names, ["gfx.pipeline_cache_entries", "native.light_model_entries"]);
    assert_eq!(m.fraction(), Some((0.5, "soft limit")));
    let peak = parse_memory(&json!({"footprint_bytes": 50, "peak_bytes": 100})).unwrap();
    assert_eq!(peak.fraction(), Some((0.5, "peak")));
    assert!(parse_memory(&json!({"peak_bytes": 1})).is_none());
}

#[test]
fn a_filter_splits_into_kinds_for_the_game_and_tag_text() {
    let (kinds, tag) = Query::split("Weapon rifle vehicle weapon");
    assert_eq!((kinds, tag.as_str()), (vec!["weapon".to_owned(), "vehicle".to_owned()], "rifle"));
    let q = Query { kinds: vec!["weapon".into()], tag: "rifle".into(), offset: 500, selected: None };
    let p = q.params();
    assert_eq!((&p["kind"], &p["tag"], &p["offset"], &p["limit"]), (&json!(["weapon"]), &json!("rifle"), &json!(500), &json!(PAGE)));
    assert!(Query::default().params().get("kind").is_none(), "no filter: every kind");
}

#[test]
fn an_objects_read_asks_pools_memory_one_page_and_the_selected_object() {
    let q = Query { selected: Some("weapon.e0000002".into()), ..Query::default() };
    let mut asked = Vec::new();
    let answers = run(&Job::Objects(q), &mut |m, p| {
        asked.push((m, p));
        Err(Failed { code: Some(agent_proto::code::UNAVAILABLE), message: format!("{m}: no map"), late: false })
    });
    let names: Vec<&str> = asked.iter().map(|a| a.0).collect();
    assert_eq!(names, ["world.pools", "host.memory", "world.query", "world.object"]);
    assert_eq!(asked[2].1["limit"], PAGE, "a bounded page");
    assert_eq!(asked[3].1, json!({"id": "weapon.e0000002"}));
    assert_eq!(answers.len(), 4, "a failed call does not stop the others");
}

#[test]
fn a_session_read_skips_the_players_while_a_load_holds_the_level() {
    let mut asked = Vec::new();
    run(&Job::Session, &mut |m, _| {
        asked.push(m);
        Ok(if m == "session.status" { json!({"at": {"phase": "loading"}, "load": {"stage": "copy", "fraction": 0.2}}) } else { json!({}) })
    });
    assert!(!asked.contains(&"world.query"));
    let view = session_view(&[
        ok("session.status", json!({"at": {"map": "ascension", "mode": "multiplayer", "phase": "gameplay", "paused": false,
            "tick": 4200, "ticks": 4300, "map_ticks": 900, "present": 4000}, "protocol": 3, "fps": 59.5})),
        ok("session.takeover_info", json!({"window": true, "pid": 4242})),
        ok("game.code", json!({"tier": "clang", "full_speed": true, "stamp": "clang 2026-12-14\nmore", "background": {"state": "none"}})),
        ok("load.progress", json!({"phase": "idle", "fraction": 1.0, "loads": 2})),
        ok("host.memory", memory()),
        ok("world.query", json!({"objects": [{"id": "player.0", "kind": "player", "name": "Tester"}]})),
    ], None);
    assert_eq!((view.map.as_deref(), view.tick, view.fps, view.pid), (Some("ascension"), Some(4200), Some(59.5), Some(4242)));
    assert_eq!((view.load.clone(), view.loads, view.footprint, view.uptime_ms), (None, Some(2), Some(2000), Some(90000)));
    assert_eq!((view.tier.as_deref(), view.build.as_deref(), view.background), (Some("clang"), Some("clang 2026-12-14"), None));
    assert_eq!(view.players, Some(vec!["Tester".to_owned()]));
}

#[test]
fn a_read_goes_on_after_a_refusal_and_ends_where_no_game_answers() {
    let asked = |code: Option<i64>| {
        let mut asked = Vec::new();
        let answers = run(&Job::Session, &mut |m, _| {
            asked.push(m);
            if m == "session.takeover_info" { Err(Failed { code, message: format!("{m}: no"), late: false }) } else { Ok(json!({})) }
        });
        assert_eq!(answers.len(), asked.len(), "each call made has its answer");
        asked
    };
    assert_eq!(asked(None), ["session.status", "session.takeover_info"], "the others would each wait as long");
    assert!(asked(Some(agent_proto::code::METHOD_NOT_FOUND)).contains(&"host.memory"));
}

#[test]
fn a_game_that_never_answers_is_known_by_how_long_it_was_asked() {
    let mut live = Live::default();
    let nowhere = Endpoint::Unix(std::env::temp_dir().join(format!("h2e-live-mute-{}.sock", std::process::id())));
    let t0 = Instant::now();
    assert_eq!(live.waited(Which::Session, t0), None, "nothing asked");
    live.want(Which::Session);
    live.pump(Some((1, nowhere)), t0);
    assert_eq!(live.waited(Which::Session, t0 + EVERY * 7), Some(EVERY * 7));
    let id = live.gate(Which::Session).in_flight.unwrap();
    live.accept(Done { nonce: 1, id, job: Job::Session, answers: vec![failed("connect", None, "refused")] }, t0 + EVERY);
    assert_eq!(live.waited(Which::Session, t0 + EVERY * 7), Some(EVERY * 7), "a failure is no answer");
    assert_eq!(live.silent(Which::Session, t0 + EVERY * 7), Some(EVERY * 7), "nor is it a word of the game's");
    answer_with(&mut live, 1, Job::Session, vec![failed("session.status", Some(agent_proto::code::LOADING), "loading")]);
    assert_eq!(live.waited(Which::Session, t0 + EVERY * 7), Some(EVERY * 7));
    assert_eq!(live.silent(Which::Session, t0 + EVERY * 7), None, "it says it is loading");
    answer_with(&mut live, 1, Job::Session, vec![ok("session.status", json!({"at": {}}))]);
    assert_eq!(live.waited(Which::Session, t0 + EVERY * 9), None);
}

#[test]
fn a_populated_read_shows_each_part_and_a_failed_part_keeps_its_last_value() {
    let mut live = Live::default();
    assert_eq!(live.state(Which::Objects), State::Offline);
    let objects = json!([
        {"id": "weapon.e0000002", "kind": "weapon", "tag": "e1000007", "tag_name": "objects\\weapons\\rifle", "pos": [1.0, 2.0, 3.5]},
        {"id": "scenery.e0000001", "kind": "scenery", "tag": "00001234"},
    ]);
    let job = Job::Objects(Query::default());
    answer_with(&mut live, 1, job.clone(), vec![ok("world.pools", pools()), ok("host.memory", memory()), ok("world.query", page(2, objects))]);
    assert_eq!(live.state(Which::Objects), State::Ready);
    let table = &live.objects.table.as_ref().unwrap().value;
    assert_eq!((table.total, table.tick, table.truncated(), table.empty()), (2, Some(900), false, false));
    assert_eq!(table.rows[0].definition, "objects\\weapons\\rifle");
    assert_eq!(table.rows[0].position, Some([1.0, 2.0, 3.5]));
    assert_eq!((table.rows[1].definition.as_str(), table.rows[1].position), ("00001234", None));

    // The level loads: the query fails, pools and memory answer.
    let before = live.objects.table.clone();
    let loading = failed("world.query", Some(agent_proto::code::LOADING), "a map load is running");
    answer_with(&mut live, 1, job, vec![ok("world.pools", pools()), failed("host.memory", Some(agent_proto::code::METHOD_NOT_FOUND), "no such method"), loading]);
    assert_eq!(live.objects.table, before, "the table keeps its last page and its age");
    assert_eq!(live.gate(Which::Objects).failures, ["world.query: a map load is running"]);
    assert_eq!(live.gate(Which::Objects).absent, ["host.memory"], "a method the game lacks is not a failure");
    let v = live.json(Which::Objects, Instant::now());
    assert_eq!((v["state"].as_str(), v["table"]["total"].as_u64()), (Some("ready"), Some(2)));
}

/// A call that times out while a level loads is no failure: what the game
/// said before stays, part by part, and the read is marked as a load's.
#[test]
fn a_call_that_times_out_in_a_load_keeps_the_last_answers() {
    let mut live = Live::default();
    let playing = json!({"at": {"map": "ascension", "phase": "gameplay", "tick": 4200}, "fps": 59.5});
    answer_with(&mut live, 1, Job::Session, vec![
        ok("session.status", playing),
        ok("session.takeover_info", json!({"window": true, "pid": 4242})),
        ok("game.code", json!({"tier": "clang", "stamp": "clang 2026-12-14"})),
        ok("host.memory", memory()),
        ok("world.query", json!({"objects": [{"id": "player.0", "name": "Tester"}]})),
    ]);
    let gate = live.gate(Which::Session);
    let whole = gate.whole;
    assert!(whole.is_some() && !gate.loading);

    // The first call is answered from the load, the second is not in time.
    let loading = json!({"at": {"map": "ascension", "phase": "loading"}, "load": {"stage": "copy", "fraction": 0.2}});
    answer_with(&mut live, 1, Job::Session, vec![ok("session.status", loading), late("session.takeover_info")]);
    let view = live.session.clone().unwrap();
    assert_eq!((view.phase.as_deref(), view.load), (Some("loading"), Some(("copy".to_owned(), 0.2))), "what it said is new");
    assert_eq!((view.pid, view.windowed, view.uptime_ms), (Some(4242), Some(true), Some(90000)), "the rest is as it was");
    assert_eq!((view.code_read, view.tier.as_deref()), (true, Some("clang")));
    assert_eq!(view.players, None, "the players go with their level");
    let gate = live.gate(Which::Session);
    assert!(gate.loading && gate.refused.is_empty() && gate.failed.is_none());
    assert_eq!(gate.whole, whole, "the age of what is old");
    let v = live.json(Which::Session, Instant::now());
    assert_eq!((v["loading"].as_bool(), v["state"].as_str()), (Some(true), Some("ready")));
    assert_eq!(v["failures"].as_array().unwrap().len(), 1, "an agent reads the raw reason");

    // Nothing at all in time: still what it was, and no failure.
    answer_with(&mut live, 1, Job::Session, vec![late("session.status")]);
    assert_eq!((live.state(Which::Session), live.session.as_ref().unwrap().pid), (State::Ready, Some(4242)));
    assert_eq!(live.gate(Which::Session).failed, None);

    // A game that was never read is waited for, not failed.
    let mut live = Live::default();
    answer_with(&mut live, 2, Job::Session, vec![late("session.status")]);
    assert_eq!(live.state(Which::Session), State::Waiting);

    // Loaded, a call that fails is a failure again.
    answer_with(&mut live, 2, Job::Session, vec![ok("session.status", json!({"at": {}})), failed("game.code", None, "Broken pipe (os error 32)")]);
    let gate = live.gate(Which::Session);
    assert!(!gate.loading);
    assert_eq!(gate.refused, ["game.code: Broken pipe (os error 32)"]);
}

#[test]
fn an_empty_world_reads_empty_and_nothing_answering_reads_failed() {
    let mut live = Live::default();
    answer_with(&mut live, 3, Job::Objects(Query::default()), vec![ok("world.pools", pools()), ok("world.query", page(0, json!([])))]);
    let v = live.json(Which::Objects, Instant::now());
    assert_eq!((v["state"].as_str(), v["table"]["empty"].as_bool(), v["table"]["no_matches"].as_bool()), (Some("ready"), Some(true), Some(false)));
    assert!(v["failures"].as_array().unwrap().is_empty());

    let mut live = Live::default();
    answer_with(&mut live, 3, Job::Objects(Query::default()), vec![failed("connect", None, "refused")]);
    assert_eq!(live.state(Which::Objects), State::Failed);
    assert_eq!(live.gate(Which::Objects).failed.as_deref(), Some("connect: refused"));
}

#[test]
fn a_page_holds_truncation_and_a_selected_object_stays_through_gone() {
    let mut live = Live::default();
    let id = in_flight(&mut live, 1, Which::Objects);
    live.select(Some("weapon.e0000002".into()));
    live.set_offset(260);
    assert_eq!(live.query.offset, PAGE, "an offset is a page's first row");
    let q = live.query.clone();
    let rows: Vec<Value> = (0..PAGE).map(|i| json!({"id": format!("scenery.e{i:07x}"), "kind": "scenery"})).collect();
    let mut first = page(1204, json!(rows));
    first["offset"] = json!(PAGE);
    first["more"] = json!(true);
    let answers = vec![ok("world.query", first), ok("world.object", json!({"object": {"id": "weapon.e0000002", "kind": "weapon"}}))];
    live.accept(Done { nonce: 1, id, job: Job::Objects(q.clone()), answers }, Instant::now());
    let v = live.json(Which::Objects, Instant::now());
    assert_eq!((v["table"]["truncated"].as_bool(), v["table"]["offset"].as_u64()), (Some(true), Some(PAGE)));
    assert_eq!(v["selected"]["state"], "live");
    assert_eq!(v["selected"]["object"]["kind"], "weapon");

    let id = in_flight(&mut live, 1, Which::Objects);
    let gone = failed("world.object", Some(agent_proto::code::GONE), "the object is gone");
    live.accept(Done { nonce: 1, id, job: Job::Objects(q), answers: vec![gone] }, Instant::now());
    let v = live.json(Which::Objects, Instant::now());
    assert_eq!((v["selected"]["id"].as_str(), v["selected"]["state"].as_str()), (Some("weapon.e0000002"), Some("gone")));
    assert!(live.gate(Which::Objects).failures.is_empty(), "gone is the object's state, not a failed read");
}

#[test]
fn a_new_session_drops_the_last_ones_view_and_its_late_replies() {
    let mut live = Live::default();
    answer_with(&mut live, 1, Job::Objects(Query::default()), vec![ok("world.query", page(1, json!([{"id": "vehicle.e0000009", "kind": "vehicle"}])))]);
    live.select(Some("vehicle.e0000009".into()));
    let late = in_flight(&mut live, 1, Which::Objects);
    // The same socket, a new process: a new nonce.
    live.rekey(Some(2));
    assert_eq!(live.state(Which::Objects), State::Waiting);
    assert!(live.objects.table.is_none() && live.query.selected.is_none());
    let answers = vec![ok("world.query", page(1, json!([{"id": "vehicle.e0000009", "kind": "vehicle"}])))];
    live.accept(Done { nonce: 1, id: late, job: Job::Objects(Query::default()), answers: answers.clone() }, Instant::now());
    assert!(live.objects.table.is_none(), "a reply of the earlier session is dropped");
    // Nor is a reply the page no longer waits for taken.
    live.accept(Done { nonce: 2, id: 999, job: Job::Objects(Query::default()), answers }, Instant::now());
    assert!(live.objects.table.is_none());
}

#[test]
fn a_hidden_page_reads_nothing_and_a_shown_one_keeps_one_read_in_flight() {
    let mut live = Live::default();
    let nowhere = Endpoint::Unix(std::env::temp_dir().join(format!("h2e-live-none-{}.sock", std::process::id())));
    let t0 = Instant::now();
    live.pump(Some((1, nowhere.clone())), t0);
    assert!(live.worker.is_none() && live.gates.iter().all(|g| g.asked.is_none()), "nothing shown: nothing read");

    // A read in flight, the page shown again, due by the clock and with a
    // changed filter: no second read goes out.
    let first = in_flight(&mut live, 1, Which::Objects);
    live.want(Which::Objects);
    live.set_filter("weapon");
    live.pump(Some((1, nowhere.clone())), t0 + EVERY * 3);
    assert_eq!(live.gate(Which::Objects).in_flight, Some(first), "one read at a time");
    assert!(live.worker.is_none(), "nothing was sent");
    assert!(live.gate(Which::Objects).dirty, "the new filter waits for the read in flight");
    assert!(live.gate(Which::Session).asked.is_none(), "Session was never shown");

    // Shown with nothing in flight: one read goes to the session's worker.
    live.want(Which::Session);
    live.pump(Some((1, nowhere)), t0 + EVERY * 3);
    assert!(live.gate(Which::Session).in_flight() && live.worker.is_some());
}

/// Hold pauses the Objects page's background refresh, but a selection, a
/// filter or a page asked for is read once, as is a page with nothing read
/// yet: no "Reading the object" waits on a read that never starts.
#[test]
fn hold_pauses_the_clock_but_lets_an_asked_read_through() {
    let nowhere = Endpoint::Unix(std::env::temp_dir().join(format!("h2e-live-hold-{}.sock", std::process::id())));
    let t0 = Instant::now();
    let objects = Which::Objects.index();
    let mut held = Live { hold: true, ..Live::default() };
    let pump = |live: &mut Live, at: Instant| {
        live.want(Which::Objects);
        live.pump(Some((1, nowhere.clone())), at);
    };
    // Nothing read yet: the first read goes even held.
    pump(&mut held, t0);
    assert_eq!(held.gate(Which::Objects).asked, Some(t0), "a held page with nothing shown is read once");
    held.gates[objects].in_flight = None;

    // Due by the clock: held, nothing more.
    pump(&mut held, t0 + EVERY * 3);
    assert_eq!(held.gate(Which::Objects).asked, Some(t0), "the background refresh is paused");

    // Each explicit change is read once, through Hold.
    let mut at = t0 + EVERY * 3;
    for (what, change) in [
        ("select", (|l: &mut Live| l.select(Some("weapon.e0000002".into()))) as fn(&mut Live)),
        ("filter", |l: &mut Live| l.set_filter("weapon")),
        ("page", |l: &mut Live| l.set_offset(PAGE)),
    ] {
        at += EVERY;
        change(&mut held);
        assert!(held.gate(Which::Objects).dirty, "{what}");
        pump(&mut held, at);
        assert_eq!(held.gate(Which::Objects).asked, Some(at), "{what} is read while held");
        assert!(!held.gate(Which::Objects).dirty, "{what}");
        held.gates[objects].in_flight = None;
        pump(&mut held, at + EVERY * 3);
        assert_eq!(held.gate(Which::Objects).asked, Some(at), "{what}: once, then held again");
    }

    // Released: the clock reads again.
    held.hold = false;
    pump(&mut held, at + EVERY * 5);
    assert_eq!(held.gate(Which::Objects).asked, Some(at + EVERY * 5));
}

#[test]
fn sizes_and_spans_read_short() {
    assert_eq!(bytes(512), "512 B");
    assert_eq!(bytes(3 * 1024 * 1024), "3.0 MiB");
    assert_eq!(span(7_000), "7s");
    assert_eq!(span(250_000), "4m 10s");
    assert_eq!(span(7_380_000), "2h 03m");
}

/// An invented game on a Unix socket: `world.pools` and a world of
/// objects that `world.query` and `world.object` list.
#[cfg(unix)]
mod game {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use agent_proto::{Kind, Object};
    use serde_json::json;

    struct World {
        tick: u64,
        objects: Arc<Mutex<Vec<Object>>>,
    }

    impl agent::Reader for World {
        fn status(&mut self) -> agent::GameStatus {
            agent::GameStatus { tick: Some(self.tick), map: Some("ascension".into()), mode: Some("multiplayer".into()), bsp: Some(0) }
        }

        fn objects(&mut self) -> Result<Vec<Object>, String> {
            Ok(self.objects.lock().unwrap().clone())
        }
    }

    pub(super) struct Game {
        _server: agent::Server,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl Drop for Game {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    pub(super) fn object(id: &str, kind: Kind, tag_name: &str) -> Object {
        Object { id: id.into(), kind, pos: Some([1.0, 2.0, 3.0]), tag: Some("e1000007".into()), tag_name: Some(tag_name.into()), ..Default::default() }
    }

    pub(super) fn start(path: &Path, objects: Vec<Object>) -> Game {
        let agent = agent::Agent::new();
        let pools = json!({"actors": 4, "decals": 12, "particles": null, "capacity": {"decals": 1024, "particles": 2048}});
        agent.add_method("world.pools", agent::Access::Read, move |_| Ok(pools.clone()));
        let server = agent::Server::listen(path, agent.clone()).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (s, a) = (Arc::clone(&stop), agent.clone());
        let objects = Arc::new(Mutex::new(objects));
        let thread = std::thread::spawn(move || {
            let mut w = World { tick: 100, objects };
            while !s.load(Ordering::Relaxed) {
                w.tick += 1;
                a.on_tick(&mut w);
                a.between_slices(&mut w, 0);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Game { _server: server, stop, thread: Some(thread) }
    }
}

/// Pumps the Objects page of session `nonce` until `done` holds (10 s).
#[cfg(unix)]
fn read_until(live: &mut Live, nonce: u64, endpoint: &Endpoint, done: impl Fn(&Live) -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !done(live) {
        assert!(Instant::now() < until, "no answer: {}", live.json(Which::Objects, Instant::now()));
        live.want(Which::Objects);
        live.pump(Some((nonce, endpoint.clone())), Instant::now());
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
#[test]
fn a_populated_game_an_empty_one_and_a_new_process_at_the_same_socket() {
    use agent_proto::Kind;
    let path = std::env::temp_dir().join(format!("h2e-live-{}.sock", std::process::id()));
    let endpoint = Endpoint::Unix(path.clone());
    let first = game::start(
        &path,
        vec![game::object("weapon.e0000002", Kind::Weapon, "objects\\weapons\\rifle"), game::object("scenery.e0000001", Kind::Scenery, "scenery\\crate")],
    );
    let mut live = Live::default();

    // A known populated game: its objects and its pools, read over the socket.
    read_until(&mut live, 1, &endpoint, |l| l.objects.table.is_some());
    let table = &live.objects.table.as_ref().unwrap().value;
    assert_eq!(table.total, 2);
    let ids: Vec<&str> = table.rows.iter().map(|r| r.id.as_str()).collect();
    assert!(ids.contains(&"weapon.e0000002") && ids.contains(&"scenery.e0000001"), "{ids:?}");
    let pools = &live.objects.pools.as_ref().unwrap().value;
    assert_eq!((pools[1].used, pools[1].capacity), (Some(12), Some(1024)));

    // The filter goes to the game; the selection follows the object.
    live.set_filter("weapon");
    live.select(Some("weapon.e0000002".into()));
    read_until(&mut live, 1, &endpoint, |l| {
        l.objects.table.as_ref().is_some_and(|t| t.value.query.kinds == ["weapon"]) && l.objects.selected.is_some()
    });
    assert_eq!(live.objects.table.as_ref().unwrap().value.total, 1);
    assert!(matches!(&live.objects.selected.as_ref().unwrap().value, Selected::Object(o) if o["id"] == "weapon.e0000002"));

    // The game is replaced by a new process at the same socket, with an
    // empty world: Studio's session is a new one (a new nonce).
    drop(first);
    let _second = game::start(&path, Vec::new());
    live.set_filter("");
    let stale = Done {
        nonce: 1,
        id: live.next_id,
        job: Job::Objects(Query::default()),
        answers: vec![ok("world.query", page(5, json!([{"id": "vehicle.e0000009", "kind": "vehicle"}])))],
    };
    live.pump(Some((2, endpoint.clone())), Instant::now());
    assert!(live.objects.table.is_none() && live.query.selected.is_none(), "nothing of the old process stays");
    live.accept(stale, Instant::now());
    assert!(live.objects.table.is_none(), "a reply of the old process is dropped");
    read_until(&mut live, 2, &endpoint, |l| l.objects.table.is_some());
    let v = live.json(Which::Objects, Instant::now());
    assert_eq!((v["session"].as_u64(), v["table"]["total"].as_u64(), v["table"]["empty"].as_bool()), (Some(2), Some(0), Some(true)));
    assert!(v["failures"].as_array().unwrap().is_empty(), "{v}");
}
