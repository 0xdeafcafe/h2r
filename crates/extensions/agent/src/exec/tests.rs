use std::sync::mpsc::{Receiver, sync_channel};
use std::thread;

use serde_json::json;

use super::*;
use crate::reader::GameStatus;

/// A game in a jar: a status and a list of objects, changed by the test.
#[derive(Default, Clone)]
struct Fake {
    status: GameStatus,
    objects: Vec<Object>,
    fail: bool,
}

impl Reader for Fake {
    fn status(&mut self) -> GameStatus {
        self.status.clone()
    }
    fn objects(&mut self) -> Result<Vec<Object>, String> {
        if self.fail {
            Err("fault at 0x1000".into())
        } else {
            Ok(self.objects.clone())
        }
    }
}

impl Agent {
    /// Move one test connection's deferred deadline to the next boundary.
    pub(crate) fn expire_deferred_for_test(&self, conn: ConnId) {
        self.lock().deferred.iter_mut()
            .find(|answer| answer.conn == conn)
            .expect("a deferred answer")
            .deadline = Instant::now();
    }
}

fn obj(id: &str, kind: Kind, pos: [f64; 3], team: Option<i32>) -> Object {
    Object {
        id: id.into(),
        kind,
        pos: Some(pos),
        team,
        ..Default::default()
    }
}

fn level() -> Fake {
    Fake {
        status: GameStatus {
            tick: Some(100),
            map: Some("03a_oldmombasa".into()),
            mode: Some("campaign".into()),
            bsp: Some(0),
        },
        objects: vec![
            obj("player.0", Kind::Player, [0.0, 0.0, 0.0], Some(0)),
            obj("actor.e0010001", Kind::Actor, [3.0, 4.0, 0.0], Some(3)),
            obj("actor.e0020002", Kind::Actor, [30.0, 0.0, 0.0], Some(3)),
            obj("actor.e0030003", Kind::Actor, [1.0, 0.0, 0.0], Some(1)),
            obj("vehicle.e0040004", Kind::Vehicle, [2.0, 0.0, 0.0], None),
        ],
        fail: false,
    }
}

fn client(a: &Agent) -> (ConnId, Receiver<String>) {
    let (tx, rx) = sync_channel(1024);
    (a.connect(tx), rx)
}

fn ask(a: &Agent, conn: ConnId, id: u64, method: &str, params: Value) {
    let r = Request::new(id, method, params);
    a.submit(conn, &serde_json::to_string(&r).unwrap());
}

fn next(rx: &Receiver<String>) -> Value {
    let line = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a line from the server");
    serde_json::from_str(&line).unwrap()
}

fn none(rx: &Receiver<String>) {
    assert!(rx.try_recv().is_err(), "nothing more expected");
}

#[test]
fn status_is_answered_between_slices_when_the_game_is_not_ticking() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    ask(&a, c, 1, method::STATUS, Value::Null);
    a.between_slices(&mut Fake::default(), 7);
    let v = next(&rx);
    assert_eq!(v["id"], 1);
    let at = &v["result"]["at"];
    assert_eq!(at["phase"], "loading");
    assert_eq!(at["boundary"], "slice");
    assert_eq!(at["present"], 7);
    assert_eq!(v["result"]["protocol"], PROTOCOL);
    assert_eq!(v["result"]["controller"], false);
}

fn activating() -> Option<LoadState> {
    Some(LoadState { stage: "activate".into(), fraction: 0.45, elapsed_ms: 1200 })
}

#[test]
fn status_is_answered_at_once_during_a_load_even_behind_a_queued_call() {
    let a = Agent::new();
    a.set_load_probe(activating);
    let (c, rx) = client(&a);
    // No boundary is reached: the connection's own thread answers.
    ask(&a, c, 1, method::STATUS, Value::Null);
    let v = next(&rx);
    assert_eq!(v["id"], 1);
    assert_eq!(v["result"]["protocol"], PROTOCOL);
    assert_eq!(v["result"]["controller"], false);
    assert_eq!(v["result"]["at"]["phase"], "loading");
    assert_eq!(v["result"]["load"]["stage"], "activate");
    assert_eq!(v["result"]["load"]["elapsed_ms"], 1200);
    // A call of the connection's own already waits for the load. The
    // status still goes out at once: held behind that call, the client
    // could not tell a load from a hung game (Studio's link starved so).
    ask(&a, c, 2, method::WORLD_COUNT, Value::Null);
    ask(&a, c, 3, method::STATUS, Value::Null);
    assert_eq!(next(&rx)["id"], 3, "the status passes the waiting read");
    none(&rx);
    a.between_slices(&mut Fake::default(), 5);
    assert_eq!(next(&rx)["id"], 2, "the read is answered once the game reaches a boundary");
    // Another connection gets its answer at once too.
    let (other, other_rx) = client(&a);
    ask(&a, other, 9, method::STATUS, Value::Null);
    assert_eq!(next(&other_rx)["id"], 9);
}

#[test]
fn a_method_that_needs_the_level_is_refused_at_once_during_a_load() {
    let a = Agent::new();
    a.add_method("render.view", Access::Read, |_| Ok(json!({"ok": true})));
    a.refuse_while_loading("render.view");
    let loading = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let probe = loading.clone();
    a.set_load_probe(move || probe.load(std::sync::atomic::Ordering::Relaxed).then(activating).flatten());
    let (c, rx) = client(&a);
    // No boundary is reached, and still the refusal comes back.
    ask(&a, c, 1, "render.view", json!({}));
    let v = next(&rx);
    assert_eq!(v["id"], 1);
    assert_eq!(v["error"]["code"], code::LOADING);
    assert_eq!(v["error"]["data"]["stage"], "activate");
    assert!(v["error"]["message"].as_str().unwrap().contains("activate, 45%"), "{v}");
    // A method that does not need the level still waits for a boundary.
    ask(&a, c, 2, method::WORLD_COUNT, Value::Null);
    none(&rx);
    // A load that still reaches boundaries (a copy over many slices)
    // answers the method there, so it is not refused.
    a.between_slices(&mut Fake::default(), 5);
    assert_eq!(next(&rx)["id"], 2);
    ask(&a, c, 3, "render.view", json!({}));
    none(&rx);
    a.between_slices(&mut Fake::default(), 6);
    let v = next(&rx);
    assert_eq!(v["id"], 3);
    assert_eq!(v["result"]["ok"], true);
    // Once the load ends, the method is answered as before.
    loading.store(false, std::sync::atomic::Ordering::Relaxed);
    // With no load, the status carries no load state.
    ask(&a, c, 4, method::STATUS, Value::Null);
    a.between_slices(&mut Fake::default(), 7);
    let v = next(&rx);
    assert_eq!(v["id"], 4);
    assert!(v["result"].get("load").is_none(), "{v}");
}

#[test]
fn world_reads_wait_for_a_tick_while_the_game_is_ticking() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    a.on_tick(&mut g);
    ask(&a, c, 1, method::WORLD_COUNT, Value::Null);
    ask(&a, c, 2, method::STATUS, Value::Null);
    a.between_slices(&mut g, 1);
    // Status goes out at once; the world read waits for the tick.
    assert_eq!(next(&rx)["id"], 2);
    none(&rx);
    a.on_tick(&mut g);
    let v = next(&rx);
    assert_eq!(v["id"], 1);
    assert_eq!(v["result"]["at"]["boundary"], "tick");
    assert_eq!(v["result"]["at"]["phase"], "gameplay");
    assert_eq!(v["result"]["at"]["ticks"], 2);
    assert_eq!(v["result"]["total"], 5);
    assert_eq!(v["result"]["groups"]["actor"], 3);
    assert_eq!(v["result"]["groups"]["vehicle"], 1);
}

#[test]
fn world_reads_are_answered_between_slices_once_ticks_stop() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    ask(&a, c, 1, method::WORLD_COUNT, json!({"group_by": "team"}));
    a.between_slices(&mut g, 0);
    let v = next(&rx);
    assert_eq!(v["result"]["at"]["boundary"], "slice");
    assert_eq!(v["result"]["groups"]["3"], 2);
    assert_eq!(v["result"]["groups"]["none"], 1);
}

#[test]
fn a_failed_read_is_unavailable_and_stamped() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    g.fail = true;
    ask(&a, c, 1, method::WORLD_QUERY, Value::Null);
    a.between_slices(&mut g, 0);
    let v = next(&rx);
    assert_eq!(v["error"]["code"], code::UNAVAILABLE);
    assert!(v["error"]["message"].as_str().unwrap().contains("0x1000"));
    assert_eq!(v["error"]["data"]["map"], "03a_oldmombasa");
}

#[test]
fn query_filters_by_kind_and_distance_nearest_first() {
    let p = QueryParams {
        kind: Some(vec![Kind::Actor]),
        near: Some(agent_proto::Near {
            player: Some(0),
            radius: 10.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    let page = query(level().objects, &p).unwrap();
    let ids: Vec<&str> = page
        .objects
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["actor.e0030003", "actor.e0010001"]);
    assert_eq!(page.objects[1]["distance"], 5.0);
    assert_eq!((page.total, page.more), (2, false));
}

/// Blood Gulch's teleporter bases and a Warthog, named.
fn named_level() -> Vec<Object> {
    let named = |id: &str, kind, pos, tag: &str, name: &str| Object {
        tag: Some(tag.into()),
        tag_name: Some(name.into()),
        ..obj(id, kind, pos, None)
    };
    let base = "scenery\\teleporter_base\\teleporter_base";
    vec![
        obj("player.0", Kind::Player, [0.0, 0.0, 0.0], Some(0)),
        named(
            "scenery.e1000001",
            Kind::Scenery,
            [40.0, 0.0, 0.0],
            "e1230045",
            base,
        ),
        named(
            "scenery.e1010002",
            Kind::Scenery,
            [5.0, 0.0, 0.0],
            "e1230045",
            base,
        ),
        named(
            "scenery.e1020003",
            Kind::Scenery,
            [6.0, 0.0, 0.0],
            "e1230046",
            "scenery\\rocks\\boulder",
        ),
        named(
            "vehicle.e1030004",
            Kind::Vehicle,
            [7.0, 0.0, 0.0],
            "e1230047",
            "objects\\vehicles\\warthog\\warthog",
        ),
    ]
}

#[test]
fn query_filters_by_tag_name_or_datum() {
    let ids = |p: &QueryParams| -> Vec<String> {
        query(named_level(), p)
            .unwrap()
            .objects
            .iter()
            .map(|o| o["id"].as_str().unwrap().to_owned())
            .collect()
    };
    // Any case, `/` for `\`, nearest first with `near`.
    let p = QueryParams {
        tag: Some("Scenery/Teleporter_Base".into()),
        near: Some(agent_proto::Near {
            player: Some(0),
            radius: 100.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(ids(&p), ["scenery.e1010002", "scenery.e1000001"]);
    let p = QueryParams {
        tag: Some("0xe1230047".into()),
        ..Default::default()
    };
    assert_eq!(ids(&p), ["vehicle.e1030004"]);
    let p = QueryParams {
        tag: Some("warthog".into()),
        kind: Some(vec![Kind::Scenery]),
        ..Default::default()
    };
    assert!(ids(&p).is_empty(), "kind and tag both filter");
    // An object without a name matches no name.
    let mut unnamed = named_level();
    unnamed[1].tag_name = None;
    let p = QueryParams {
        tag: Some("teleporter".into()),
        ..Default::default()
    };
    assert_eq!(query(unnamed, &p).unwrap().total, 1);
}

struct Names;
impl crate::TagNames for Names {
    fn names(&mut self, datums: &[u32]) -> Vec<Option<String>> {
        datums
            .iter()
            .map(|d| {
                (*d == 0xe123_0045).then(|| "scenery\\teleporter_base\\teleporter_base".into())
            })
            .collect()
    }
}

#[test]
fn world_results_carry_tag_names_when_the_host_gives_them() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    g.objects.push(Object {
        tag: Some("e1230045".into()),
        ..obj("scenery.e1000001", Kind::Scenery, [5.0, 0.0, 0.0], None)
    });
    ask(
        &a,
        c,
        1,
        method::WORLD_QUERY,
        json!({"tag": "teleporter_base"}),
    );
    a.between_slices(&mut g, 0);
    let v = next(&rx);
    assert_eq!(v["result"]["total"], 0, "no names yet: {v}");
    a.set_tag_names(Box::new(Names));
    ask(
        &a,
        c,
        2,
        method::WORLD_QUERY,
        json!({"tag": "teleporter_base"}),
    );
    a.between_slices(&mut g, 0);
    let v = next(&rx);
    assert_eq!(v["result"]["total"], 1, "{v}");
    let o = &v["result"]["objects"][0];
    assert_eq!(o["kind"], "scenery");
    assert_eq!(o["tag_name"], "scenery\\teleporter_base\\teleporter_base");
    ask(&a, c, 3, method::WORLD_COUNT, Value::Null);
    a.between_slices(&mut g, 0);
    assert_eq!(next(&rx)["result"]["groups"]["scenery"], 1);
}

#[test]
fn query_pages_and_trims_fields() {
    let p = QueryParams {
        fields: Some(vec!["team".into()]),
        limit: Some(2),
        offset: Some(1),
        ..Default::default()
    };
    let page = query(level().objects, &p).unwrap();
    assert_eq!((page.total, page.offset, page.more), (5, 1, true));
    assert_eq!(page.objects.len(), 2);
    assert_eq!(
        page.objects[0],
        json!({"id": "actor.e0010001", "kind": "actor", "team": 3})
    );
}

#[test]
fn query_near_a_player_without_a_unit_is_gone() {
    let mut objects = level().objects;
    objects[0].pos = None;
    let p = QueryParams {
        near: Some(agent_proto::Near {
            player: Some(0),
            radius: 1.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(query(objects, &p).unwrap_err().code, code::GONE);
    let both = QueryParams {
        near: Some(agent_proto::Near {
            player: Some(0),
            point: Some([0.0; 3]),
            radius: 1.0,
        }),
        ..Default::default()
    };
    assert_eq!(query(vec![], &both).unwrap_err().code, code::INVALID_PARAMS);
}

#[test]
fn an_unknown_field_is_refused_with_the_list() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    ask(&a, c, 1, method::WORLD_QUERY, json!({"fields": ["health"]}));
    a.between_slices(&mut level(), 0);
    let v = next(&rx);
    assert_eq!(v["error"]["code"], code::INVALID_PARAMS);
    assert!(v["error"]["message"].as_str().unwrap().contains("velocity"));
}

#[test]
fn world_object_finds_by_id_and_says_gone() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    ask(
        &a,
        c,
        1,
        method::WORLD_OBJECT,
        json!({"id": "vehicle.e0040004"}),
    );
    // Same slot, different salt: another object.
    ask(
        &a,
        c,
        2,
        method::WORLD_OBJECT,
        json!({"id": "vehicle.e0050004"}),
    );
    ask(&a, c, 3, method::WORLD_OBJECT, json!({"id": "warthog"}));
    a.between_slices(&mut level(), 0);
    assert_eq!(next(&rx)["result"]["object"]["pos"], json!([2.0, 0.0, 0.0]));
    assert_eq!(next(&rx)["error"]["code"], code::GONE);
    assert_eq!(next(&rx)["error"]["code"], code::INVALID_PARAMS);
}

#[test]
fn world_object_takes_a_bare_handle_as_the_docs_say() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    // The same object as `vehicle.e0040004`, by the handle sim.objects names.
    ask(&a, c, 1, method::WORLD_OBJECT, json!({"id": "0xe0040004"}));
    // Another salt on the slot, a short handle, and one that is no object.
    ask(&a, c, 2, method::WORLD_OBJECT, json!({"id": "0xe0050004"}));
    ask(&a, c, 3, method::WORLD_OBJECT, json!({"id": "0xe004"}));
    a.between_slices(&mut level(), 0);
    let found = next(&rx);
    assert_eq!(found["result"]["object"]["id"], "vehicle.e0040004", "{found}");
    assert_eq!(found["result"]["object"]["pos"], json!([2.0, 0.0, 0.0]));
    assert_eq!(next(&rx)["error"]["code"], code::GONE);
    let short = next(&rx);
    assert_eq!(short["error"]["code"], code::INVALID_PARAMS);
    assert!(short["error"]["message"].as_str().unwrap().contains("0x handle"), "{short}");
}

#[test]
fn control_needs_a_claim_and_only_one_holds_it() {
    let a = Agent::new();
    let (c1, rx1) = client(&a);
    let (c2, rx2) = client(&a);
    let mut g = level();
    ask(&a, c1, 1, method::PAUSE, Value::Null);
    ask(&a, c1, 2, method::CLAIM, Value::Null);
    ask(&a, c2, 3, method::CLAIM, Value::Null);
    a.between_slices(&mut g, 0);
    assert_eq!(next(&rx1)["error"]["code"], code::NOT_CONTROLLER);
    assert_eq!(next(&rx1)["result"]["controller"], true);
    assert_eq!(next(&rx2)["error"]["code"], code::NOT_CONTROLLER);
    // The holder leaves: the other may claim.
    a.disconnect(c1);
    ask(&a, c2, 4, method::CLAIM, Value::Null);
    a.between_slices(&mut g, 0);
    assert_eq!(next(&rx2)["result"]["controller"], true);
}

#[test]
fn region_writer_loses_authority_during_preparation() {
    let a = Agent::new();
    a.add_game_method("test.region", Access::Act, |_, ctx| {
        ctx.defer_file(Box::new(|ctx| Some(ctx.check_act().map(|_| Value::Null))));
        Ok(Value::Null)
    });
    let (writer, pending) = client(&a);
    let (owner, claimed) = client(&a);
    let mut g = level();
    ask(&a, writer, 1, "test.region", Value::Null);
    a.on_tick(&mut g);
    none(&pending);
    ask(&a, owner, 2, method::CLAIM, Value::Null);
    g.status.tick = Some(101);
    a.on_tick(&mut g);
    assert_eq!(next(&claimed)["result"]["controller"], true);
    assert_eq!(next(&pending)["error"]["code"], code::NOT_CONTROLLER);
}

/// Runs the "game thread" until `stop`: ticks, as a game would.
fn game_thread(a: &Agent, ticks: u64) -> thread::JoinHandle<u64> {
    let a = a.clone();
    thread::spawn(move || {
        let mut g = level();
        for t in 0..ticks {
            g.status.tick = Some(100 + t);
            a.on_tick(&mut g);
        }
        ticks
    })
}

/// Reads lines until the response with `id`, keeping events seen on the way.
fn reply(rx: &Receiver<String>, id: u64, events: &mut Vec<Value>) -> Value {
    loop {
        let v = next(rx);
        if v["method"] == "event" {
            events.push(v["params"].clone());
        } else if v["id"] == id {
            return v;
        } else {
            panic!("unexpected line while waiting for {id}: {v}");
        }
    }
}

/// Queues claim, subscribe and pause, then starts a game of `ticks` ticks;
/// it pauses at its first tick.
fn paused_game(
    a: &Agent,
    c: ConnId,
    rx: &Receiver<String>,
    pause: Value,
    ticks: u64,
) -> (thread::JoinHandle<u64>, Vec<Value>) {
    let mut events = Vec::new();
    ask(a, c, 1, method::CLAIM, Value::Null);
    ask(a, c, 2, method::SUBSCRIBE, json!({"events": ["pause"]}));
    ask(a, c, 3, method::PAUSE, pause);
    let game = game_thread(a, ticks);
    for id in 1..=3 {
        assert!(reply(rx, id, &mut events).get("result").is_some());
    }
    (game, events)
}

#[test]
fn a_pause_holds_the_tick_answers_and_steps() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let (game, mut events) = paused_game(&a, c, &rx, Value::Null, 10);
    assert_eq!(events.remove(0)["kind"], "paused");
    // Paused at the first tick, still answering.
    ask(&a, c, 4, method::STATUS, Value::Null);
    let v = reply(&rx, 4, &mut events);
    assert_eq!(v["result"]["at"]["paused"], true);
    assert_eq!(v["result"]["at"]["ticks"], 1);
    assert_eq!(v["result"]["at"]["boundary"], "tick");
    assert!(!game.is_finished());
    // Three ticks, then paused again.
    ask(&a, c, 5, method::STEP, json!({"ticks": 3}));
    let v = reply(&rx, 5, &mut events);
    assert_eq!(v["result"]["ticks"], 3);
    assert_eq!(v["result"]["at"]["ticks"], 4);
    assert_eq!(v["result"]["at"]["paused"], true);
    assert!(!game.is_finished());
    ask(&a, c, 6, method::RESUME, Value::Null);
    reply(&rx, 6, &mut events);
    assert_eq!(game.join().unwrap(), 10);
    let kinds: Vec<&str> = events.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["paused", "resumed"]);
    assert_eq!(events[1]["why"], "request");
}

#[test]
fn a_forgotten_pause_resumes_by_itself() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let (game, mut events) = paused_game(&a, c, &rx, json!({"max_ms": 30}), 3);
    assert_eq!(game.join().unwrap(), 3);
    while let Ok(line) = rx.recv_timeout(Duration::from_millis(100)) {
        events.push(serde_json::from_str::<Value>(&line).unwrap()["params"].clone());
    }
    assert!(
        events
            .iter()
            .any(|e| e["kind"] == "resumed" && e["why"] == "timeout")
    );
}

#[test]
fn a_held_game_pauses_with_no_client() {
    let a = Agent::new();
    assert!(!a.is_paused());
    a.hold();
    assert!(a.is_paused());
    a.hold();
    assert!(a.is_paused());
}

#[test]
fn the_controller_leaving_releases_a_pause() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let (game, _) = paused_game(&a, c, &rx, Value::Null, 3);
    assert!(a.is_paused());
    a.disconnect(c);
    assert_eq!(game.join().unwrap(), 3);
    assert!(!a.is_paused());
}

#[test]
fn shutdown_lets_a_paused_game_go_and_fails_waits() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let (game, mut events) = paused_game(&a, c, &rx, Value::Null, 3);
    ask(&a, c, 4, method::WAIT, json!({"until": {"map": "nowhere"}}));
    // Let the paused loop pick the wait up before shutting down.
    thread::sleep(Duration::from_millis(100));
    a.shutdown();
    assert_eq!(game.join().unwrap(), 3);
    assert_eq!(reply(&rx, 4, &mut events)["error"]["code"], code::SHUTDOWN);
}

#[test]
fn step_needs_a_pause_and_a_sane_count() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    ask(&a, c, 1, method::CLAIM, Value::Null);
    ask(&a, c, 2, method::STEP, json!({"ticks": 2}));
    ask(&a, c, 3, method::STEP, json!({"ticks": 0}));
    ask(&a, c, 4, method::STEP, Value::Null);
    a.between_slices(&mut level(), 0);
    next(&rx);
    assert_eq!(next(&rx)["error"]["code"], code::INVALID_REQUEST);
    assert_eq!(next(&rx)["error"]["code"], code::INVALID_PARAMS);
    assert_eq!(next(&rx)["error"]["code"], code::INVALID_PARAMS);
}

#[test]
fn waits_settle_on_ticks_conditions_and_limits() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    ask(&a, c, 1, method::WAIT, json!({"until": {"ticks": 3}}));
    ask(
        &a,
        c,
        2,
        method::WAIT,
        json!({"until": {"map": "05a_deltaapproach"}, "timeout_ticks": 2}),
    );
    ask(&a, c, 3, method::WAIT, json!({"until": {}}));
    ask(&a, c, 4, method::WAIT, json!({"until": {"tick": 50}}));
    a.on_tick(&mut g);
    // Bad until, and one already true, are answered on the first tick.
    assert_eq!(next(&rx)["error"]["code"], code::INVALID_PARAMS);
    let v = next(&rx);
    assert_eq!(
        (v["id"].clone(), v["result"]["ticks"].clone()),
        (json!(4), json!(0))
    );
    none(&rx);
    a.on_tick(&mut g);
    a.on_tick(&mut g);
    let v = next(&rx);
    assert_eq!(v["id"], 2);
    assert_eq!(v["error"]["code"], code::TIMEOUT);
    assert_eq!(v["error"]["data"]["map"], "03a_oldmombasa");
    none(&rx);
    a.on_tick(&mut g);
    let v = next(&rx);
    assert_eq!(
        (v["id"].clone(), v["result"]["ticks"].clone()),
        (json!(1), json!(3))
    );
}

/// A load whose level turns out not to be served ends the waits for that
/// level at once with the reason, and only those; a level that runs ends
/// the watch.
#[test]
fn a_load_that_is_refused_ends_the_waits_for_its_level() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let why: Arc<Mutex<Option<String>>> = Arc::default();
    let told = Arc::clone(&why);
    a.add_game_method("test.load", Access::Read, move |_, ctx| {
        let told = Arc::clone(&told);
        ctx.watch_load("halo1_lockout", Box::new(move || told.lock().unwrap().clone()));
        Ok(json!({}))
    });
    let mut g = level();
    g.status.map = Some("mainmenu".into());
    g.status.mode = Some("main_menu".into());
    ask(&a, c, 1, "test.load", Value::Null);
    ask(&a, c, 2, method::WAIT, json!({"until": {"map": "lockout", "phase": "gameplay"}}));
    ask(&a, c, 3, method::WAIT, json!({"until": {"phase": "gameplay"}}));
    ask(&a, c, 4, method::WAIT, json!({"until": {"map": "midship"}}));
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["id"], 1);
    none(&rx);

    *why.lock().unwrap() = Some("lockout cannot be loaded: no room".into());
    a.on_tick(&mut g);
    for id in [2, 3] {
        let v = next(&rx);
        assert_eq!(v["id"], id);
        assert_eq!(v["error"]["code"], code::UNAVAILABLE);
        assert_eq!(v["error"]["message"], "lockout cannot be loaded: no room");
        assert_eq!(v["error"]["data"]["map"], "mainmenu");
    }
    none(&rx);
    // Asked after the failure: told at once.
    ask(&a, c, 5, method::WAIT, json!({"until": {"map": "lockout"}}));
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["error"]["code"], code::UNAVAILABLE);

    // Another level runs: the failed load is over.
    g.status.map = Some("midship".into());
    g.status.mode = Some("multiplayer".into());
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["id"], 4);
    ask(&a, c, 6, method::WAIT, json!({"until": {"map": "lockout"}, "timeout_ticks": 1}));
    a.on_tick(&mut g);
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["error"]["code"], code::TIMEOUT);
}

#[test]
fn when_is_wait_with_the_timeout_required() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    ask(&a, c, 1, method::WHEN, json!({"until": {"ticks": 2}}));
    ask(&a, c, 2, method::WHEN, json!({"until": {"ticks": 2}, "timeout_ticks": 9}));
    ask(&a, c, 3, method::WHEN, json!({"until": {"map": "nowhere"}, "timeout_ticks": 1}));
    for _ in 0..5 {
        a.on_tick(&mut g);
    }
    let mut got: Vec<Value> = rx.try_iter().map(|l| serde_json::from_str(&l).unwrap()).collect();
    got.sort_by_key(|v| v["id"].as_i64());
    assert_eq!(got.len(), 3, "{got:?}");
    // Without a timeout it is refused.
    assert_eq!((got[0]["id"].clone(), got[0]["error"]["code"].clone()), (json!(1), json!(code::INVALID_PARAMS)));
    assert_eq!((got[1]["id"].clone(), got[1]["result"]["ticks"].clone()), (json!(2), json!(2)));
    assert_eq!((got[2]["id"].clone(), got[2]["error"]["code"].clone()), (json!(3), json!(code::TIMEOUT)));
}

#[test]
fn a_wall_clock_timeout_fires_between_slices() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    ask(
        &a,
        c,
        1,
        method::WAIT,
        json!({"until": {"phase": "gameplay"}, "timeout_ms": 10}),
    );
    a.between_slices(&mut Fake::default(), 0);
    none(&rx);
    thread::sleep(Duration::from_millis(20));
    a.between_slices(&mut Fake::default(), 0);
    assert_eq!(next(&rx)["error"]["code"], code::TIMEOUT);
}

#[test]
fn map_phase_and_bsp_changes_are_events_for_subscribers_only() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let (_quiet, quiet_rx) = client(&a);
    ask(
        &a,
        c,
        1,
        method::SUBSCRIBE,
        json!({"events": ["map", "phase", "bsp"]}),
    );
    let mut g = Fake {
        status: GameStatus {
            tick: Some(1),
            map: Some("mainmenu".into()),
            mode: Some("main_menu".into()),
            bsp: Some(0),
        },
        ..Default::default()
    };
    a.on_tick(&mut g);
    let mut events = Vec::new();
    reply(&rx, 1, &mut events);
    g.status = level().status;
    g.status.bsp = Some(1);
    a.on_tick(&mut g);
    while let Ok(line) = rx.try_recv() {
        events.push(serde_json::from_str::<Value>(&line).unwrap()["params"].clone());
    }
    let seen: Vec<(String, String)> = events
        .iter()
        .map(|e| {
            let to = e.get("to").map_or(String::new(), |t| t.to_string());
            (e["kind"].as_str().unwrap().to_owned(), to)
        })
        .collect();
    // Subscribed after the first tick's read: the menu loading isn't seen.
    assert_eq!(
        seen,
        [
            ("map".into(), "\"03a_oldmombasa\"".into()),
            ("bsp".into(), "1".into()),
            ("phase".into(), "\"gameplay\"".into()),
        ]
    );
    none(&quiet_rx);
}

#[test]
fn a_cutscene_is_its_own_phase_and_ends_with_its_map() {
    let a = Agent::new();
    let mut g = level();
    a.set_cinematic(true);
    a.on_tick(&mut g);
    let (c, rx) = client(&a);
    ask(&a, c, 1, method::STATUS, Value::Null);
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["result"]["at"]["phase"], "cinematic");
    g.status.map = Some("03b_newmombasa".into());
    ask(&a, c, 2, method::STATUS, Value::Null);
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["result"]["at"]["phase"], "gameplay");
}

#[test]
fn bad_lines_get_json_rpc_errors_and_notifications_get_nothing() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    a.submit(c, "{not json");
    a.submit(c, r#"{"jsonrpc":"1.0","id":7,"method":"session.status"}"#);
    a.submit(c, r#"{"method":"session.status"}"#);
    ask(&a, c, 8, "session.dance", Value::Null);
    a.between_slices(&mut level(), 0);
    assert_eq!(next(&rx)["error"]["code"], code::PARSE);
    let v = next(&rx);
    assert_eq!(
        (v["id"].clone(), v["error"]["code"].clone()),
        (json!(7), json!(code::INVALID_REQUEST))
    );
    let v = next(&rx);
    assert_eq!(
        (v["id"].clone(), v["error"]["code"].clone()),
        (json!(8), json!(code::METHOD_NOT_FOUND))
    );
    none(&rx);
}

#[test]
fn methods_and_features_list() {
    let a = Agent::new();
    a.set_plan(vec!["lockstep: on".into(), "agent: on".into()]);
    let (c, rx) = client(&a);
    ask(&a, c, 1, method::METHODS, Value::Null);
    ask(&a, c, 2, method::FEATURES, Value::Null);
    a.between_slices(&mut level(), 0);
    assert_eq!(
        next(&rx)["result"].as_array().unwrap().len(),
        method::ALL.len()
            + agent_proto::trace::method::ALL.len()
            + agent_proto::guest_watch::method::ALL.len()
            + agent_proto::state::method::ALL.len()
            + agent_proto::live::METHODS.len()
            + agent_proto::picture::METHODS.len()
    );
    assert_eq!(next(&rx)["result"]["plan"][1], "agent: on");
}

// ---- review findings ----

#[test]
fn a_long_pause_then_step_never_reports_loading() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    a.on_tick(&mut g);
    ask(&a, c, 1, method::SUBSCRIBE, json!({"events": ["phase"]}));
    ask(&a, c, 2, method::CLAIM, Value::Null);
    ask(&a, c, 3, method::PAUSE, Value::Null);
    // The game: a tick, then a slice, as boot runs them.
    let game = {
        let a = a.clone();
        thread::spawn(move || {
            let mut g = level();
            for _ in 0..3 {
                a.on_tick(&mut g);
                a.between_slices(&mut g, 0);
            }
        })
    };
    let mut events = Vec::new();
    for id in 1..=3 {
        reply(&rx, id, &mut events);
    }
    // Held longer than a tick may go missing before it counts as loading.
    thread::sleep(TICK_STALE + Duration::from_millis(100));
    ask(&a, c, 4, method::STEP, json!({"ticks": 1}));
    assert_eq!(reply(&rx, 4, &mut events)["result"]["ticks"], 1);
    ask(&a, c, 5, method::RESUME, Value::Null);
    reply(&rx, 5, &mut events);
    game.join().unwrap();
    assert!(events.is_empty(), "no phase change: {events:?}");
}

#[test]
fn a_pause_asked_while_loading_still_runs_out() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    ask(&a, c, 1, method::CLAIM, Value::Null);
    ask(&a, c, 2, method::PAUSE, json!({"max_ms": 20}));
    a.between_slices(&mut level(), 0);
    next(&rx);
    next(&rx);
    assert!(a.is_paused());
    thread::sleep(Duration::from_millis(30));
    a.between_slices(&mut level(), 0);
    assert!(!a.is_paused());
}

#[test]
fn without_the_tick_hook_nothing_pauses_and_the_mode_gives_the_phase() {
    let a = Agent::new();
    a.set_no_tick_hook();
    let (c, rx) = client(&a);
    ask(&a, c, 1, method::CLAIM, Value::Null);
    ask(&a, c, 2, method::PAUSE, Value::Null);
    ask(&a, c, 3, method::STEP, json!({"ticks": 1}));
    ask(&a, c, 4, method::WORLD_COUNT, Value::Null);
    a.between_slices(&mut level(), 0);
    next(&rx);
    assert_eq!(next(&rx)["error"]["code"], code::UNAVAILABLE);
    assert_eq!(next(&rx)["error"]["code"], code::UNAVAILABLE);
    let v = next(&rx);
    assert_eq!(v["result"]["total"], 5);
    assert_eq!(v["result"]["at"]["phase"], "gameplay");
    assert_eq!(v["result"]["at"]["boundary"], "slice");
}

#[test]
fn a_resume_during_a_step_answers_the_step() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let (game, mut events) = paused_game(&a, c, &rx, Value::Null, 3);
    ask(&a, c, 4, method::STEP, json!({"ticks": 10}));
    // The game runs its last two ticks and ends, short of ten.
    game.join().unwrap();
    ask(&a, c, 5, method::RESUME, Value::Null);
    a.between_slices(&mut level(), 0);
    let v = reply(&rx, 4, &mut events);
    assert_eq!(v["error"]["code"], code::INTERRUPTED);
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("after 2 ticks")
    );
    assert!(reply(&rx, 5, &mut events).get("result").is_some());
}

#[test]
fn a_second_pause_during_a_step_answers_the_step() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let (game, mut events) = paused_game(&a, c, &rx, Value::Null, 2);
    ask(&a, c, 4, method::STEP, json!({"ticks": 10}));
    game.join().unwrap();
    ask(&a, c, 5, method::PAUSE, Value::Null);
    a.between_slices(&mut level(), 0);
    assert_eq!(
        reply(&rx, 4, &mut events)["error"]["code"],
        code::INTERRUPTED
    );
    reply(&rx, 5, &mut events);
    assert!(a.is_paused());
}

#[test]
fn a_half_closed_connection_still_gets_its_answers_then_goes() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    ask(&a, c, 1, method::STATUS, Value::Null);
    a.disconnect(c);
    a.between_slices(&mut level(), 0);
    assert_eq!(next(&rx)["id"], 1);
    // Nothing left to answer: dropped, so its writer ends.
    assert!(matches!(
        rx.recv_timeout(Duration::from_millis(100)),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn requests_after_shutdown_are_refused() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    a.shutdown();
    ask(&a, c, 1, method::STATUS, Value::Null);
    assert_eq!(next(&rx)["error"]["code"], code::SHUTDOWN);
}

#[test]
fn non_requests_are_invalid_and_unknown_params_refused() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    a.submit(c, r#"{"id": 3}"#);
    a.submit(c, "[1, 2]");
    ask(
        &a,
        c,
        4,
        method::WAIT,
        json!({"until": {"phase": "gameplay", "mapp": "x"}}),
    );
    a.between_slices(&mut level(), 0);
    let v = next(&rx);
    assert_eq!(
        (v["id"].clone(), v["error"]["code"].clone()),
        (json!(3), json!(code::INVALID_REQUEST))
    );
    assert_eq!(next(&rx)["error"]["code"], code::INVALID_REQUEST);
    let v = next(&rx);
    assert_eq!(v["error"]["code"], code::INVALID_PARAMS);
    assert!(v["error"]["message"].as_str().unwrap().contains("mapp"));
}

#[test]
fn a_closed_connection_cannot_take_control() {
    let a = Agent::new();
    let (c1, rx1) = client(&a);
    ask(&a, c1, 1, method::CLAIM, Value::Null);
    ask(&a, c1, 2, method::PAUSE, json!({"max_ms": 60000}));
    a.disconnect(c1);
    a.between_slices(&mut level(), 0);
    assert_eq!(next(&rx1)["error"]["code"], code::NOT_CONTROLLER);
    assert_eq!(next(&rx1)["error"]["code"], code::NOT_CONTROLLER);
    assert!(!a.is_paused());
    let (c2, rx2) = client(&a);
    ask(&a, c2, 3, method::CLAIM, Value::Null);
    a.between_slices(&mut level(), 0);
    assert_eq!(next(&rx2)["result"]["controller"], true);
}

/// Seen on the real main menu: its background runs `cinematic_start`.
#[test]
fn the_main_menu_is_menu_even_under_its_cutscene() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    a.set_cinematic(true);
    ask(&a, c, 1, method::STATUS, Value::Null);
    a.on_tick(&mut Fake {
        status: GameStatus {
            tick: Some(1),
            map: Some("mainmenu".into()),
            mode: Some("main_menu".into()),
            bsp: Some(0),
        },
        ..Default::default()
    });
    assert_eq!(next(&rx)["result"]["at"]["phase"], "menu");
}

/// Seen on a real level: its first tick comes before the opening cutscene,
/// so the stamp says how long the map has run.
#[test]
fn map_ticks_count_from_each_map_load() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    ask(
        &a,
        c,
        1,
        method::WAIT,
        json!({"until": {"phase": "gameplay", "map_ticks": 3}}),
    );
    a.on_tick(&mut g);
    a.on_tick(&mut g);
    none(&rx);
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["result"]["at"]["map_ticks"], 3);
    g.status.map = Some("03b_newmombasa".into());
    ask(&a, c, 2, method::STATUS, Value::Null);
    a.on_tick(&mut g);
    let v = next(&rx);
    assert_eq!(
        (
            v["result"]["at"]["map_ticks"].clone(),
            v["result"]["at"]["ticks"].clone()
        ),
        (json!(1), json!(4))
    );
}

#[test]
fn a_restore_counts_map_ticks_from_the_saved_full_start() {
    let a = Agent::new();
    let mut g = level();
    for _ in 0..7 {
        a.on_tick(&mut g);
    }
    a.game_started(24);
    a.on_tick(&mut g);
    let saved = a.save_state();
    a.on_tick(&mut g);
    a.load_state(&saved).unwrap();
    assert_eq!(a.lock().at().map_ticks, 1);
    assert_eq!(a.lock().at().activation, 0);

    // Fresh-process restore reads exactly the same v2 field.
    let fresh = Agent::new();
    fresh.load_state(&saved).unwrap();
    fresh.on_tick(&mut g);
    assert_eq!(fresh.lock().at().map_ticks, 2);
}

#[test]
fn only_the_requested_full_start_satisfies_a_reload_wait() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    a.game_started(10);
    a.on_tick(&mut g);
    let saved = a.save_state();
    ask(
        &a,
        c,
        1,
        method::WAIT,
        json!({"until": {"activation": 12, "map": g.status.map, "phase": "gameplay", "map_ticks": 1}}),
    );
    a.on_tick(&mut g);
    // Both GAME_ACTIVATE during checkpoint reactivation and the revert
    // return cut the epoch. Neither completed a new full game start.
    a.live_cut();
    a.live_cut();
    a.on_tick(&mut g);
    none(&rx);
    a.load_state(&saved).unwrap();
    a.game_started(13);
    a.on_tick(&mut g);
    none(&rx);
    a.game_started(12);
    a.on_tick(&mut g);
    let at = next(&rx)["result"]["at"].clone();
    assert_eq!(at["activation"], 12);
    assert_eq!(at["map_ticks"], 1);
}

/// A snapshot loaded mid-cutscene still answers `cinematic`, and the
/// map's ticks count on from the saved ones rather than from a map change.
#[test]
fn a_snapshot_carries_the_cutscene_and_the_maps_ticks() {
    let a = Agent::new();
    let mut g = level();
    a.set_cinematic(true);
    a.on_tick(&mut g);
    a.on_tick(&mut g);
    let bytes = a.save_state();

    let b = Agent::new();
    assert!(b.load_state(&bytes[..bytes.len() - 1]).is_err());
    assert_eq!(
        b.save_state(),
        Agent::new().save_state(),
        "bad bytes change nothing"
    );
    b.load_state(&bytes).unwrap();
    assert_eq!(b.save_state(), bytes, "the same state again");
    let (c, rx) = client(&b);
    ask(&b, c, 1, method::STATUS, Value::Null);
    b.on_tick(&mut g);
    let v = next(&rx);
    assert_eq!(
        (
            v["result"]["at"]["phase"].clone(),
            v["result"]["at"]["map_ticks"].clone()
        ),
        (json!("cinematic"), json!(3))
    );
}

// ---- from the real-game runs ----

/// A read between slices while the game ticks could catch a tick half done
/// (seen: a BSP switch read as 0, none, 3): answers keep the last tick's.
#[test]
fn slices_while_ticking_keep_the_last_ticks_state() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    ask(&a, c, 1, method::SUBSCRIBE, json!({"events": ["bsp"]}));
    let mut g = level();
    a.on_tick(&mut g);
    next(&rx);
    g.status.bsp = None;
    ask(&a, c, 2, method::STATUS, Value::Null);
    a.between_slices(&mut g, 5);
    let v = next(&rx);
    assert_eq!(v["result"]["at"]["bsp"], 0);
    assert_eq!(v["result"]["at"]["boundary"], "tick");
    assert_eq!(v["result"]["at"]["present"], 5);
    none(&rx);
}

/// Arm a tick-only capture and let one sample land before a simulated load.
/// The request tick itself is skipped by the deferred answer's freshness check.
fn capture_across_load() -> (Agent, Fake, ConnId, Receiver<String>) {
    let a = Agent::new();
    a.add_game_method("test.capture", Access::Read, |_, ctx| {
        let mut samples = Vec::new();
        ctx.defer(
            4,
            Box::new(move |ctx| {
                if ctx.at.boundary != Boundary::Tick {
                    return None;
                }
                samples.push(ctx.at.tick);
                (samples.len() == 2).then(|| Ok(json!({"samples": samples})))
            }),
        );
        Ok(Value::Null)
    });
    let (c, rx) = client(&a);
    let mut g = level();
    ask(&a, c, 1, "test.capture", Value::Null);
    a.on_tick(&mut g);
    g.status.tick = Some(101);
    a.on_tick(&mut g);
    none(&rx);
    g.status.bsp = None;
    a.lock().last_tick = Some(Instant::now() - TICK_STALE);
    (a, g, c, rx)
}

#[test]
fn idle_slices_during_a_bsp_load_do_not_replay_a_tick() {
    let (a, mut g, _c, rx) = capture_across_load();
    a.between_slices(&mut g, 5);
    a.between_slices(&mut g, 6);
    none(&rx);
    g.status.bsp = Some(1);
    g.status.tick = Some(102);
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["result"]["samples"], json!([101, 102]));
}

#[test]
fn a_stalled_tick_capture_expires_between_slices() {
    let (a, mut g, c, rx) = capture_across_load();
    a.expire_deferred_for_test(c);
    a.between_slices(&mut g, 5);
    let v = next(&rx);
    assert_eq!(v["error"]["code"], code::TIMEOUT);
    assert_eq!(v["error"]["data"]["boundary"], "slice");
    assert_eq!(v["error"]["data"]["tick"], 101);
}

#[test]
fn a_maps_first_tick_says_one_in_its_events() {
    let a = Agent::new();
    let (c, rx) = client(&a);
    ask(&a, c, 1, method::SUBSCRIBE, json!({"events": ["map"]}));
    a.between_slices(&mut Fake::default(), 0);
    next(&rx);
    a.on_tick(&mut level());
    let v = next(&rx);
    assert_eq!(v["params"]["kind"], "map");
    assert_eq!(v["params"]["at"]["map_ticks"], 1);
}

#[test]
fn a_client_that_stops_reading_is_dropped() {
    let a = Agent::new();
    let (tx, rx) = sync_channel(1);
    let c = a.connect(tx);
    ask(&a, c, 1, method::CLAIM, Value::Null);
    for id in 2..6 {
        ask(&a, c, id, method::STATUS, Value::Null);
    }
    // The game thread never blocks on the full queue.
    a.between_slices(&mut level(), 0);
    assert_eq!(next(&rx)["id"], 1);
    assert!(matches!(
        rx.recv_timeout(Duration::from_millis(100)),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
    ));
    // Its control went with it.
    let (c2, rx2) = client(&a);
    ask(&a, c2, 7, method::CLAIM, Value::Null);
    a.between_slices(&mut level(), 0);
    assert_eq!(next(&rx2)["result"]["controller"], true);
}

/// One read of controller `handle` through the agent's tap, from a live
/// pad that is all zeros.
fn tap_read(t: &mut crate::AgentTap, handle: u32) -> ::input::gamepad::Gamepad {
    use xapi::tap::InputTap;
    let (mut status, mut p) = (0, [0; xapi::tap::PACKET]);
    t.read(handle, &mut status, &mut p);
    ::input::gamepad::Gamepad::from_bytes(p[4..].try_into().unwrap())
}

#[test]
fn pad_steps_reach_the_guest_read_at_their_tick_and_respect_control() {
    use xapi::tap::InputTap;
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    // No tap yet: the game has no XAPI input, so no input methods.
    ask(
        &a,
        c,
        1,
        method::INPUT_PAD,
        json!({"steps": [{"buttons": ["a"]}]}),
    );
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["error"]["code"], code::METHOD_NOT_FOUND);

    let mut tap = a.input_tap(None);
    tap.opened(0x5800_0000, 0);
    // Acting needs no claim while nobody holds control...
    ask(
        &a,
        c,
        2,
        method::INPUT_PAD,
        json!({"steps": [{"buttons": ["b"]}]}),
    );
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["result"]["queued"], 1);
    // ...but only the controller may once someone does.
    ask(&a, c, 3, method::CLAIM, Value::Null);
    let (other, orx) = client(&a);
    ask(
        &a,
        other,
        4,
        method::INPUT_PAD,
        json!({"steps": [{"buttons": ["a"]}]}),
    );
    a.on_tick(&mut g);
    next(&rx);
    assert_eq!(next(&orx)["error"]["code"], code::NOT_CONTROLLER);
    ask(&a, other, 5, method::INPUT_STATE, Value::Null);
    a.on_tick(&mut g);
    // Reading is open; the step starts at the game's next read.
    assert_eq!(next(&orx)["result"]["pad"]["queued"], 1);

    // The stamp's tick is 100: a step from 101 held for 2 ticks, replacing b.
    ask(
        &a,
        c,
        6,
        method::INPUT_PAD,
        json!({"at_tick": 101, "steps": [{"ticks": 2, "buttons": ["a"], "left": [0, 1]}]}),
    );
    a.between_slices(&mut g, 0);
    let v = next(&rx);
    assert_eq!(v["result"]["queued"], 1, "{v}");
    assert_eq!(v["result"]["open"], true);
    assert_eq!(v["result"]["at"]["tick"], 100);
    assert_eq!(tap_read(&mut tap, 0x5800_0000).analog[0], 0, "not yet");
    for tick in [101, 102] {
        g.status.tick = Some(tick);
        a.on_tick(&mut g);
        let pad = tap_read(&mut tap, 0x5800_0000);
        assert_eq!((pad.analog[0], pad.thumb_ly), (255, 32767), "tick {tick}");
    }
    g.status.tick = Some(103);
    a.on_tick(&mut g);
    assert_eq!(tap_read(&mut tap, 0x5800_0000).analog[0], 0, "released");

    ask(&a, c, 7, method::INPUT_STATE, Value::Null);
    a.on_tick(&mut g);
    let v = next(&rx);
    assert_eq!(v["result"]["open"], json!([0]));
    assert_eq!(v["result"]["mode"], "live");
    assert_eq!(v["result"]["pads"][0]["done"], 1);
    assert_eq!(v["result"]["pads"][0]["active"], false);
}

#[test]
fn bad_pad_steps_are_refused_and_a_map_change_drops_the_queue() {
    use xapi::tap::InputTap;
    let a = Agent::new();
    let (c, rx) = client(&a);
    let mut g = level();
    let mut tap = a.input_tap(None);
    tap.opened(0x5800_0004, 1);
    let step = json!([{"buttons": ["start"]}]);
    ask(
        &a,
        c,
        1,
        method::INPUT_PAD,
        json!({"player": 7, "steps": step}),
    );
    ask(
        &a,
        c,
        2,
        method::INPUT_PAD,
        json!({"steps": [{"hold_ticks": 1}]}),
    );
    ask(
        &a,
        c,
        3,
        method::INPUT_PAD,
        json!({"steps": [{"buttons": ["turbo"]}]}),
    );
    ask(
        &a,
        c,
        4,
        method::INPUT_PAD,
        json!({"at_tick": "later", "steps": step}),
    );
    ask(
        &a,
        c,
        5,
        method::INPUT_PAD,
        json!({"player": 1, "at_tick": "now", "steps": [{"ticks": 600, "buttons": ["start"]}]}),
    );
    a.on_tick(&mut g);
    for id in 1..=4 {
        let v = next(&rx);
        assert_eq!(v["id"], id);
        assert_eq!(v["error"]["code"], code::INVALID_PARAMS, "{v}");
    }
    let v = next(&rx);
    assert_eq!(
        (
            v["result"]["player"].as_u64(),
            v["result"]["open"].as_bool()
        ),
        (Some(1), Some(true))
    );
    assert_ne!(tap_read(&mut tap, 0x5800_0004).buttons.0, 0);
    g.status.map = Some("04a_gasgiant".into());
    g.status.tick = Some(1);
    a.on_tick(&mut g);
    assert_eq!(tap_read(&mut tap, 0x5800_0004).buttons.0, 0);
    // input.release lets go of every player.
    ask(
        &a,
        c,
        6,
        method::INPUT_PAD,
        json!({"player": 1, "steps": step}),
    );
    ask(&a, c, 7, method::INPUT_RELEASE, Value::Null);
    a.on_tick(&mut g);
    next(&rx);
    assert_eq!(next(&rx)["result"]["pad"]["active"], false);
    assert_eq!(tap_read(&mut tap, 0x5800_0004).buttons.0, 0);
}

/// A scratch directory for files the agent writes.
fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("h2-agent-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn a_recording_over_the_api_is_written_by_name_and_replays_with_its_counts() {
    use xapi::tap::InputTap;
    let dir = scratch("record");
    let a = Agent::new();
    a.set_dir(dir.clone());
    let (c, rx) = client(&a);
    let mut g = level();
    let mut tap = a.input_tap(None);
    tap.opened(0x5800_0000, 0);
    let call = |id: u64, m: &str, p: Value, g: &mut Fake| {
        ask(&a, c, id, m, p);
        a.on_tick(g);
        next(&rx)
    };
    for bad in [json!({"name": "../escape"}), json!({"name": ""})] {
        assert_eq!(
            call(2, method::INPUT_RECORD, bad, &mut g)["error"]["code"],
            code::INVALID_PARAMS
        );
    }
    let v = call(3, method::INPUT_RECORD, json!({"name": "fight"}), &mut g);
    assert_eq!(v["result"]["mode"], "recording", "{v}");
    let v = call(
        4,
        method::INPUT_PAD,
        json!({"steps": [{"buttons": ["y"], "ticks": 3}]}),
        &mut g,
    );
    assert!(v["result"].is_object(), "{v}");
    let mut seen = Vec::new();
    for _ in 0..4 {
        seen.push(tap_read(&mut tap, 0x5800_0000));
    }
    let v = call(5, method::INPUT_STATE, Value::Null, &mut g);
    assert_eq!(
        (v["result"]["mode"].as_str(), v["result"]["reads"].as_u64()),
        (Some("recording"), Some(4))
    );
    let v = call(6, method::INPUT_STOP, Value::Null, &mut g);
    let path = v["result"]["path"].as_str().unwrap().to_owned();
    assert_eq!(path, dir.join("inputs/fight.input").display().to_string());
    assert_eq!(v["result"]["reads"], 4);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .starts_with(xapi::tap::HEADER)
    );
    assert_eq!(
        call(7, method::INPUT_STOP, Value::Null, &mut g)["error"]["code"],
        code::INVALID_REQUEST
    );
    // Taken again only when asked to replace it.
    let v = call(8, method::INPUT_RECORD, json!({"name": "fight"}), &mut g);
    assert_eq!(v["error"]["code"], code::INVALID_PARAMS);

    let v = call(9, method::INPUT_REPLAY, json!({"name": "fight"}), &mut g);
    assert_eq!(v["result"]["reads"], 4, "{v}");
    let mut got = Vec::new();
    for _ in 0..5 {
        got.push(tap_read(&mut tap, 0x5800_0000));
    }
    assert_eq!(got[..4], seen[..]);
    let v = call(10, method::INPUT_STATE, Value::Null, &mut g);
    let r = &v["result"];
    assert_eq!(r["mode"], "replaying");
    assert_eq!(
        (r["replayed"].as_u64(), r["matched"].as_u64()),
        (Some(4), Some(4))
    );
    assert_eq!(r["past_end"], 1);
    let v = call(11, method::INPUT_REPLAY, json!({"name": "other"}), &mut g);
    assert!(v["error"].is_object());
    let v = call(12, method::INPUT_STOP, Value::Null, &mut g);
    assert_eq!(v["result"]["mode"], "replaying");
    assert_eq!(
        call(13, method::INPUT_REPLAY, json!({"name": "missing"}), &mut g)["error"]["code"],
        code::INVALID_PARAMS
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_recording_left_running_is_written_when_the_game_exits() {
    use xapi::tap::InputTap;
    let dir = scratch("exit");
    let a = Agent::new();
    a.set_dir(dir.clone());
    let (c, rx) = client(&a);
    let mut tap = a.input_tap(None);
    tap.opened(0x5800_0000, 0);
    ask(&a, c, 2, method::INPUT_RECORD, json!({"name": "left"}));
    a.on_tick(&mut level());
    next(&rx);
    tap_read(&mut tap, 0x5800_0000);
    a.shutdown();
    let text = std::fs::read_to_string(dir.join("inputs/left.input")).unwrap();
    assert_eq!(xapi::tap::InputLog::parse(&text).unwrap().reads.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Frame stats in a jar: frames the test hands over as they "present".
#[derive(Clone, Default)]
struct Frames {
    off: bool,
    kept: Arc<Mutex<Option<Vec<timeline::phase::FrameSample>>>>,
}

impl Frames {
    /// A frame of `ms` that ends now, `cpu` all of it.
    fn present(&self, index: u64, ms: u64) {
        let mut f = timeline::phase::FrameSample {
            index,
            end_ns: timeline::now_ns(),
            total_ns: ms * 1_000_000,
            ..Default::default()
        };
        f.phase_ns[timeline::phase::Phase::Guest as usize] = ms * 1_000_000;
        f.counts[timeline::phase::Counter::Draws as usize] = ms * 10;
        if let Some(v) = self.kept.lock().unwrap().as_mut() {
            v.push(f);
        }
    }
}

impl FrameSource for Frames {
    fn begin(&mut self) -> bool {
        if self.off {
            return false;
        }
        *self.kept.lock().unwrap() = Some(Vec::new());
        true
    }
    fn end(&mut self) -> Option<Vec<timeline::phase::FrameSample>> {
        self.kept.lock().unwrap().take()
    }
}

struct FakeSampler(Arc<Mutex<Vec<String>>>);

impl Sampler for FakeSampler {
    fn start(&mut self) -> Result<(), String> {
        self.0.lock().unwrap().push("start".into());
        Ok(())
    }
    fn finish(&mut self) -> Result<Value, String> {
        self.0.lock().unwrap().push("finish".into());
        Ok(json!({"file": "/x/profile.h2prof", "samples": 12}))
    }
}

#[test]
fn a_capture_by_ticks_reports_percentiles_spikes_with_their_tick_and_a_csv() {
    let dir = scratch("capture");
    let a = Agent::new();
    a.set_dir(dir.clone());
    let frames = Frames::default();
    a.set_frame_source(Box::new(frames.clone()));
    let (c, rx) = client(&a);
    let mut g = level();
    ask(&a, c, 1, method::PROFILE_CAPTURE, json!({"ticks": 2}));
    a.on_tick(&mut g); // starts at tick 100
    frames.present(10, 48);
    g.status.tick = Some(101);
    a.on_tick(&mut g);
    none(&rx);
    frames.present(11, 16);
    frames.present(12, 17);
    g.status.tick = Some(102);
    a.on_tick(&mut g);
    let v = next(&rx);
    let r = &v["result"];
    assert_eq!(r["frames"], 3, "{v}");
    assert_eq!(r["ticks"], 2);
    assert_eq!(r["complete"], true);
    assert_eq!(r["frame_ms"]["max"], 48.0);
    assert_eq!(r["frame_ms"]["p50"], 17.0);
    assert_eq!(r["phases"]["cpu"]["total"], 81.0);
    assert_eq!(r["counts"]["draws"]["max"], 480);
    assert_eq!(r["over_budget"], 1);
    let spike = &r["spikes"][0];
    assert_eq!(spike["present"], 10);
    assert_eq!(spike["tick"], 100);
    assert_eq!(spike["map"], "03a_oldmombasa");
    assert_eq!(spike["top"], json!(["cpu"]));
    assert!(r.get("sampling").is_none(), "not asked for");
    let csv = std::fs::read_to_string(r["csv"].as_str().unwrap()).unwrap();
    assert_eq!(csv.lines().count(), 4);
    assert!(csv.lines().nth(2).unwrap().starts_with("11,"));
    assert!(csv.lines().nth(2).unwrap().contains(",101,03a_oldmombasa,"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A held method in a jar: it answers once `ticks` ticks have passed since
/// it started, and logs what the executor called.
#[derive(Clone, Default)]
struct Countdown {
    calls: Arc<Mutex<Vec<String>>>,
    from: Arc<Mutex<Option<(u64, u64)>>>,
}

impl HeldMethod for Countdown {
    fn start(&mut self, params: Value, ctx: &HeldCtx<'_>) -> Result<(), RpcError> {
        let ticks = params["ticks"]
            .as_u64()
            .filter(|t| *t > 0)
            .ok_or_else(|| RpcError::new(code::INVALID_PARAMS, "ticks must be above 0"))?;
        self.calls.lock().unwrap().push("start".into());
        *self.from.lock().unwrap() = Some((ctx.ticks, ticks));
        Ok(())
    }
    fn settle(&mut self, ctx: &HeldCtx<'_>) -> Option<Result<Value, RpcError>> {
        let (from, ticks) = (*self.from.lock().unwrap())?;
        (ctx.ticks - from >= ticks).then(|| {
            *self.from.lock().unwrap() = None;
            Ok(json!({"ticks": ctx.ticks - from, "dir": ctx.dir.display().to_string()}))
        })
    }
    fn cancel(&mut self) {
        self.calls.lock().unwrap().push("cancel".into());
        *self.from.lock().unwrap() = None;
    }
}

#[test]
fn a_held_method_answers_when_its_window_passes_one_call_at_a_time() {
    let dir = scratch("held");
    let a = Agent::new();
    a.set_dir(dir.clone());
    let held = Countdown::default();
    a.add_held_method("test.countdown", Access::Read, Box::new(held.clone()));
    let (c, rx) = client(&a);
    let mut g = level();
    ask(&a, c, 1, method::METHODS, Value::Null);
    a.on_tick(&mut g);
    let listed = next(&rx);
    assert!(listed["result"].as_array().unwrap().iter().any(|m| m == "test.countdown"), "{listed}");
    ask(&a, c, 2, "test.countdown", json!({"ticks": 0}));
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["error"]["code"], code::INVALID_PARAMS);
    ask(&a, c, 3, "test.countdown", json!({"ticks": 2}));
    a.on_tick(&mut g);
    none(&rx);
    ask(&a, c, 4, "test.countdown", json!({"ticks": 1}));
    a.on_tick(&mut g);
    let busy = next(&rx);
    assert_eq!(busy["id"], 4);
    assert_eq!(busy["error"]["code"], code::UNAVAILABLE, "{busy}");
    a.on_tick(&mut g);
    let v = next(&rx);
    assert_eq!(v["id"], 3);
    assert_eq!(v["result"]["ticks"], 2, "{v}");
    assert_eq!(v["result"]["dir"], dir.display().to_string());
    assert_eq!(*held.calls.lock().unwrap(), ["start"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_held_call_is_cancelled_when_its_connection_closes() {
    let a = Agent::new();
    let held = Countdown::default();
    a.add_held_method("test.countdown", Access::Read, Box::new(held.clone()));
    let (c, rx) = client(&a);
    let mut g = level();
    ask(&a, c, 1, "test.countdown", json!({"ticks": 50}));
    a.on_tick(&mut g);
    none(&rx);
    drop(rx);
    a.disconnect(c);
    a.on_tick(&mut g);
    assert_eq!(*held.calls.lock().unwrap(), ["start", "cancel"]);
}

#[test]
fn a_capture_by_time_settles_between_slices_and_samples_when_it_can() {
    let dir = scratch("capture-ms");
    let a = Agent::new();
    a.set_dir(dir.clone());
    let frames = Frames::default();
    a.set_frame_source(Box::new(frames.clone()));
    let (c, rx) = client(&a);
    let mut g = level();
    // No sampler: the capture still runs, and says why there are no stacks.
    ask(
        &a,
        c,
        1,
        method::PROFILE_CAPTURE,
        json!({"ms": 1, "sample": true}),
    );
    a.between_slices(&mut g, 0);
    thread::sleep(Duration::from_millis(5));
    a.between_slices(&mut g, 0);
    let v = next(&rx);
    assert_eq!(v["result"]["frames"], 0, "{v}");
    assert!(
        v["result"]["sampling"]["unavailable"]
            .as_str()
            .unwrap()
            .contains("--features perf")
    );
    let calls = Arc::new(Mutex::new(Vec::new()));
    a.set_sampler(Box::new(FakeSampler(Arc::clone(&calls))));
    ask(
        &a,
        c,
        2,
        method::PROFILE_CAPTURE,
        json!({"ms": 1, "sample": true, "budget_ms": 10}),
    );
    a.between_slices(&mut g, 0);
    frames.present(1, 12);
    thread::sleep(Duration::from_millis(5));
    a.between_slices(&mut g, 0);
    let v = next(&rx);
    assert_eq!(v["result"]["sampling"]["file"], "/x/profile.h2prof");
    assert_eq!(v["result"]["over_budget"], 1);
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(*calls, ["start", "finish"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn captures_are_refused_when_badly_asked_busy_or_without_frame_stats() {
    let a = Agent::new();
    a.set_dir(scratch("capture-bad"));
    let (c, rx) = client(&a);
    let mut g = level();
    a.set_frame_source(Box::new(Frames {
        off: true,
        ..Default::default()
    }));
    ask(&a, c, 1, method::PROFILE_CAPTURE, json!({"ticks": 5}));
    for (id, p) in [
        (2, json!({})),
        (3, json!({"ticks": 5, "ms": 5})),
        (4, json!({"ticks": 0})),
        (5, json!({"ms": 600_001})),
        (6, json!({"ticks": 5, "budget_ms": 0})),
        (7, json!({"ticks": 5, "spikes": 501})),
    ] {
        ask(&a, c, id, method::PROFILE_CAPTURE, p);
    }
    a.on_tick(&mut g);
    assert_eq!(next(&rx)["error"]["code"], code::UNAVAILABLE);
    for id in 2..=7 {
        let v = next(&rx);
        assert_eq!(
            (v["id"].as_u64(), &v["error"]["code"]),
            (Some(id), &json!(code::INVALID_PARAMS))
        );
    }
    a.set_frame_source(Box::new(Frames::default()));
    ask(&a, c, 8, method::PROFILE_CAPTURE, json!({"ticks": 50}));
    ask(&a, c, 9, method::PROFILE_CAPTURE, json!({"ticks": 50}));
    a.on_tick(&mut g);
    let v = next(&rx);
    assert_eq!(
        (v["id"].as_u64(), &v["error"]["code"]),
        (Some(9), &json!(code::UNAVAILABLE))
    );
    // The game exits: the running one is answered.
    a.shutdown();
    let v = next(&rx);
    assert_eq!(
        (v["id"].as_u64(), &v["error"]["code"]),
        (Some(8), &json!(code::SHUTDOWN))
    );
}

#[test]
fn live_game_closes_menu_subscriber_and_refuses_a_new_stream() {
    let agent = Agent::new();
    // This synthetic reader has no guest. Without proof that the
    // running match is local, a protected host refuses capture.
    agent.set_live_session_probe(|_| true);
    let mut game = level();
    game.status.mode = Some("main_menu".into());
    let (tx, output) = sync_channel(4);
    let stream = agent.connect_socket(tx);
    ask(&agent, stream, 1, agent_proto::live::SUBSCRIBE, json!({"layers": ["objects"]}));
    agent.on_tick(&mut game);
    let crate::server::Output::Upgrade { line, frames: _frames } = output.try_recv().unwrap() else {
        panic!("menu subscription should open")
    };
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["result"]["stream"], stream);

    let (tx, denied) = sync_channel(4);
    let second = agent.connect_socket(tx);
    ask(&agent, second, 2, agent_proto::live::SUBSCRIBE, json!({"layers": ["objects"]}));
    let (control, replies) = client(&agent);
    game.status.mode = Some("multiplayer".into());
    agent.on_tick(&mut game);
    let crate::server::Output::Line(line) = denied.try_recv().unwrap() else {
        panic!("Live match must refuse the subscription")
    };
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["error"]["code"], code::UNAVAILABLE);
    ask(&agent, control, 3, agent_proto::live::STATUS, json!({}));
    agent.on_tick(&mut game);
    assert_eq!(next(&replies)["result"]["streams"], json!([]));
}

#[test]
fn a_connection_read_leaves_the_game_and_other_clients_running() {
    let a = Agent::new();
    let (caller, reply) = client(&a);
    let (viewer, status) = client(&a);
    let (begin, started) = sync_channel(1);
    let (finish, done) = sync_channel(1);
    let done = Mutex::new(done);
    a.add_connection_read("fixture.verify", move |_| {
        begin.send(()).unwrap();
        done.lock().unwrap().recv_timeout(Duration::from_secs(5)).unwrap();
        Ok(json!({"checked": 30}))
    });
    let worker = a.clone();
    let req = thread::spawn(move || ask(&worker, caller, 1, "fixture.verify", json!({})));
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(a.connection_read_pending());
    ask(&a, viewer, 2, method::STATUS, Value::Null);
    a.between_slices(&mut Fake::default(), 8);
    assert_eq!(next(&status)["result"]["at"]["present"], 8);
    finish.send(()).unwrap();
    req.join().unwrap();
    assert_eq!(next(&reply)["result"]["checked"], 30);
    assert!(!a.connection_read_pending());
}

/// A level whose tick boundary always yields a live capture.
struct Streamed(Fake);

impl Reader for Streamed {
    fn status(&mut self) -> GameStatus {
        self.0.status()
    }
    fn objects(&mut self) -> Result<Vec<Object>, String> {
        self.0.objects()
    }
    fn live_capture(
        &mut self,
        _: agent_proto::live::Layers,
        world: &mut agent_proto::live::World,
    ) -> bool {
        world.objects.clear();
        world.players.clear();
        true
    }
}

fn subscribe_camera(agent: &Agent, game: &mut Streamed) -> (Value, crate::live::Frames) {
    let (tx, output) = sync_channel(4);
    let stream = agent.connect_socket(tx);
    ask(
        agent,
        stream,
        1,
        agent_proto::live::SUBSCRIBE,
        json!({"layers": ["objects", "camera"]}),
    );
    agent.on_tick(game);
    let crate::server::Output::Upgrade { line, frames } = output.try_recv().unwrap() else {
        panic!("the subscription should open")
    };
    let hello: Value = serde_json::from_str(&line).unwrap();
    (hello["result"].clone(), frames)
}

#[test]
fn camera_layer_is_refused_without_a_sealed_scene_source() {
    let agent = Agent::new();
    let mut game = Streamed(level());
    let (hello, _frames) = subscribe_camera(&agent, &mut game);
    assert_eq!(hello["layers"], json!(["objects"]));
    assert_eq!(hello["refused"]["camera"], super::mirror::NO_CAMERA);

    // The host's reason wins over a source registered beside it.
    let agent = Agent::new();
    agent.set_camera_source(Arc::new(|_: &mut Vec<agent_proto::live::View>| {
        Ok::<(), String>(())
    }));
    agent.set_camera_unavailable("this host has no window");
    agent.set_camera_unavailable("frame scene capture is off");
    let (hello, _frames) = subscribe_camera(&agent, &mut game);
    assert_eq!(hello["layers"], json!(["objects"]));
    assert_eq!(hello["refused"]["camera"], "this host has no window");
}

#[test]
fn camera_layer_carries_the_sealed_scene_views_sorted_by_key() {
    use agent_proto::live::{View, World, view_key};
    let view = |key, x| View {
        key,
        scene_tick: 99,
        position: [x, 0., 1.],
        forward: [0., 1., 0.],
        up: [0., 0., 1.],
        fov: 1.1,
        near: 0.1,
        far: 500.,
        viewport: [0, 0, 480, 640],
        cut: false,
        drawn: vec![0x10001],
    };
    let views = vec![
        view(view_key(0, 1, 0), 4.),
        view(view_key(0, 0, 0), 2.),
        view(0, 9.),
    ];
    let agent = Agent::new();
    let source = views.clone();
    agent.set_camera_source(Arc::new(move |out: &mut Vec<View>| {
        out.extend(source.iter().cloned());
        Ok::<(), String>(())
    }));
    let mut game = Streamed(level());
    let (hello, frames) = subscribe_camera(&agent, &mut game);
    assert_eq!(hello["layers"], json!(["objects", "camera"]));
    assert_eq!(hello["refused"], json!({}));
    game.0.status.tick = Some(101);
    agent.on_tick(&mut game);
    let frame = frames
        .next(Duration::from_secs(5))
        .expect("a frame with the camera");
    let mut world = World::default();
    frame.apply(&mut world).unwrap();
    // Sorted, and the second view under key 0 dropped rather than sent twice.
    assert_eq!(world.cameras, [views[1].clone(), views[0].clone()]);
}

#[test]
fn a_ticker_runs_once_a_tick_with_the_game_at_the_boundary_and_never_between_slices() {
    let a = Agent::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    a.add_ticker("test", move |ctx| {
        log.lock().unwrap().push((ctx.at.ticks, ctx.conn, ctx.at.boundary));
    });
    let mut g = level();
    a.on_tick(&mut g);
    a.between_slices(&mut g, 1);
    a.on_tick(&mut g);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert_eq!((seen[0].0, seen[1].0), (1, 2));
    assert!(seen.iter().all(|s| s.1 == TICKER_CONN && s.2 == Boundary::Tick));
    // The same name replaces it.
    a.add_ticker("test", |_| {});
    a.on_tick(&mut g);
}
