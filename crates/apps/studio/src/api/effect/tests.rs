//! `effect.*` over two invented effects, made from `effect-edit`'s own
//! templates and put in the Pogo kit's invented map (no game data):
//! `burst`, an explosion, and `plume`, some smoke.

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use effect_edit::TICK;
use map::Map;
use map::build::{TagPayload, TagSet};
use tags::defs::{self, Defs};

use super::*;
use crate::api::Api;
use crate::app::{Action, tag_tests};

const BURST: &str = r"effe:invented\burst";
const PLUME: &str = r"effe:invented\plume";
/// The length of the event `burst` ends with.
const SMOKE: f64 = 0.5;

/// The Pogo kit's invented map with the two effects in it.
pub(crate) fn burst_map() -> Vec<u8> {
    let mut map = Map::from_reader(Cursor::new(content_kit::fixture::fixture(0))).unwrap();
    let mut set = TagSet::from_map(&mut map).unwrap();
    h1_assets::sounds::convert::make_index_room(&mut set);
    set.add_group(effect_edit::EFFE, None, None);
    let def = Defs::builtin().group(effect_edit::EFFE).unwrap();
    for (path, template) in [
        (r"invented\burst", Template::Explosion),
        (r"invented\plume", Template::Smoke),
    ] {
        let tag = EffectTag::new(path, template).unwrap().write().unwrap();
        let record = defs::decode(def, &tag).unwrap();
        let root = defs::to_built(def, &record, &mut |_| None).unwrap();
        set.add_tag(effect_edit::EFFE, path, TagPayload::Built(root))
            .unwrap();
    }
    set.build().unwrap().0
}

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-effect-{tag}-{}", std::process::id()));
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

fn open(t: &Temp) -> (App, Api) {
    open_map(t, burst_map())
}

fn open_map(t: &Temp, map: Vec<u8>) -> (App, Api) {
    let (mut app, ..) =
        tag_tests::app_with_registry(&t.0, map, tags::registry::Registry::builtin());
    app.dispatch(Action::SetAllowGrowth(true));
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn refusal(api: &mut Api, app: &mut App, method: &str, params: Value) -> agent_proto::RpcError {
    match api.call(app, method, params.clone()) {
        Ok(v) => panic!("{method} {params} answered {v}"),
        Err(e) => e,
    }
}

fn read(api: &mut Api, app: &mut App, tag: &str) -> Value {
    call(api, app, m::EFFECT_TIMELINE, json!({"tag": tag}))
}

fn near(v: &Value, want: f64) {
    let got = v.as_f64().unwrap_or_else(|| panic!("{v} is not a number"));
    assert!((got - want).abs() < 1e-5, "{got}, not {want}");
}

/// Each item's kind and event.
fn items(line: &Value) -> Vec<(String, u64)> {
    let mut out: Vec<_> = line["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["kind"].as_str().unwrap().to_owned(),
                i["id"]["event"].as_u64().unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

fn system(event: usize, index: usize) -> Value {
    json!({"event": event, "list": "particles", "index": index})
}

#[test]
fn effect_sound_length_comes_from_its_tag_header() {
    let t = Temp::new("sound-length");
    let (app, _) = open_map(&t, crate::api::sound::tests::sound_map());
    let sound = effect_edit::Reference { group: "snd!".into(), path: r"objects\test\blaster".into() };
    assert_eq!(app.effect_lasts(&sound), Some(1.741));
}

#[test]
fn an_effect_is_read_as_a_timeline() {
    let t = Temp::new("timeline");
    let (mut app, mut api) = open(&t);
    let r = read(&mut api, &mut app, BURST);
    assert_eq!(r["tag"], BURST);
    let events = r["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    near(&events[1]["start"], TICK);
    near(&events[1]["end"], TICK + SMOKE);
    let kinds: Vec<_> = items(&r);
    let kinds: Vec<_> = kinds.iter().map(|(k, e)| (k.as_str(), *e)).collect();
    assert_eq!(
        kinds,
        [
            ("damage", 0),
            ("decal", 0),
            ("light", 0),
            ("particles", 0),
            ("particles", 0),
            ("particles", 1),
            ("sound", 0),
        ]
    );
    // The templates name no tags, so every item says what is missing.
    assert_eq!(r["notes"].as_array().unwrap().len(), 7, "{}", r["notes"]);
    assert_eq!(r["needs"], json!([]));

    let e = refusal(
        &mut api,
        &mut app,
        m::EFFECT_TIMELINE,
        json!({"tag": "scnr"}),
    );
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("is not an effect"), "{e}");
}

#[test]
fn an_item_has_its_emitters_and_their_curves() {
    let t = Temp::new("item");
    let (mut app, mut api) = open(&t);
    let r = call(
        &mut api,
        &mut app,
        m::EFFECT_ITEM,
        json!({"tag": BURST, "item": system(0, 0)}),
    );
    assert_eq!(
        (&r["kind"], &r["curves"]),
        (&json!("particles"), &json!([]))
    );
    let emitters = r["emitters"].as_array().unwrap();
    assert_eq!(emitters.len(), 1);
    let curves = emitters[0]["curves"].as_array().unwrap();
    assert_eq!(curves.len(), CurveName::EMITTER.len());
    let of = |name: &str| curves.iter().find(|c| c["id"]["curve"] == name).unwrap();
    let line = |name: &str, side: &str| of(name)["line"][side].as_array().unwrap().clone();
    let alpha = line("alpha", "values");
    assert_eq!(alpha.len(), STEPS);
    assert!(
        alpha[0].as_f64().unwrap() > 0.98 && alpha[STEPS - 1].as_f64().unwrap() < 0.02,
        "{alpha:?}"
    );
    assert_eq!(line("tint", "colours").len(), STEPS);
    // A lifespan between two has the other end's line too.
    assert_eq!(line("lifespan", "to").len(), STEPS);
    assert!(of("size")["drive"].is_object());

    let light = json!({"event": 0, "list": "parts", "index": 0});
    let r = call(
        &mut api,
        &mut app,
        m::EFFECT_ITEM,
        json!({"tag": BURST, "item": light}),
    );
    assert_eq!((&r["kind"], &r["emitters"]), (&json!("light"), &json!([])));

    let none = json!({"tag": BURST, "item": system(0, 9)});
    assert_eq!(
        refusal(&mut api, &mut app, m::EFFECT_ITEM, none).code,
        code::REFUSED
    );
}

/// A batch writes numbers, a curve that needs more bytes, a new item and a
/// new event, and one undo takes it all back.
#[test]
fn a_batch_is_one_undo_step_and_saves() {
    let t = Temp::new("batch");
    let (mut app, mut api) = open(&t);
    let was = read(&mut api, &mut app, BURST);
    let steps = app.tags.undo_len();
    let size = json!({"item": system(0, 1), "emitter": 0, "curve": "size"});
    let colours = json!({"keys": [
        {"at": 0.0, "value": [1.0, 1.0, 1.0, 1.0]},
        {"at": 1.0, "value": [0.0, 0.5, 1.0, 1.0]},
    ]});
    let done = call(
        &mut api,
        &mut app,
        m::EFFECT_EDIT,
        json!({"tag": BURST, "edits": [
            {"edit": "event", "event": 1, "length": [1.0, 1.0]},
            {"edit": "curve", "at": size, "shape": {"shape": "number", "value": 0.25}},
            {"edit": "curve", "at": {"item": system(0, 1), "emitter": 0, "curve": "tint"},
             "shape": {"shape": "colour", "value": colours}},
            {"edit": "add_emitter", "item": system(1, 0), "like": 0},
            {"edit": "add", "kind": "sound", "at": {"time": 3.0}},
        ]}),
    );
    assert_eq!(
        done["done"],
        json!([
            "change an event",
            "change the curve size",
            "change the curve colour",
            "add an emitter",
            "add sound"
        ])
    );
    assert_eq!(
        done["items"],
        json!([{"event": 2, "list": "parts", "index": 0}])
    );
    assert_eq!(app.tags.undo_len(), steps + 1);

    let check = |api: &mut Api, app: &mut App| {
        let now = read(api, app, BURST);
        assert_eq!(now["events"].as_array().unwrap().len(), 3);
        near(&now["events"][2]["start"], 3.0);
        assert_eq!(items(&now).len(), 8);
        let r = call(
            api,
            app,
            m::EFFECT_ITEM,
            json!({"tag": BURST, "item": system(0, 1)}),
        );
        let size = &r["emitters"][0]["curves"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"]["curve"] == "size")
            .unwrap()["shape"]["value"];
        near(size, 0.25);
        let r = call(
            api,
            app,
            m::EFFECT_ITEM,
            json!({"tag": BURST, "item": system(1, 0)}),
        );
        assert_eq!(r["emitters"].as_array().unwrap().len(), 2);
        assert_eq!(
            r["emitters"][0]["curves"][0]["shape"],
            r["emitters"][1]["curves"][0]["shape"]
        );
    };
    check(&mut api, &mut app);

    // Saved and opened again, it is the same effect, and the other one is
    // as it was.
    let plume = read(&mut api, &mut app, PLUME);
    let out = t.0.join("saved.map");
    app.dispatch(Action::SaveMapAs(out.clone()));
    let again = Temp::new("batch-again");
    let (mut saved, mut other) = open_map(&again, std::fs::read(&out).unwrap());
    check(&mut other, &mut saved);
    assert_eq!(read(&mut other, &mut saved, PLUME), plume);

    app.dispatch(Action::Undo);
    assert_eq!(read(&mut api, &mut app, BURST), was);
}

#[test]
fn a_batch_with_a_bad_edit_changes_nothing() {
    let t = Temp::new("bad");
    let (mut app, mut api) = open(&t);
    let was = read(&mut api, &mut app, BURST);
    let steps = app.tags.undo_len();
    let e = refusal(
        &mut api,
        &mut app,
        m::EFFECT_EDIT,
        json!({"tag": BURST, "edits": [
            {"edit": "event", "event": 0, "length": [1.0, 1.0]},
            {"edit": "loop_to", "event": 9},
        ]}),
    );
    assert_eq!(
        (e.code, e.message.as_str()),
        (code::REFUSED, "edit 1: the effect has no event 9")
    );
    // A tag the map lacks is found as the edit is written.
    let missing = json!({"edit": "reference", "item": system(0, 0),
        "reference": {"group": "prt3", "path": r"invented\dust"}});
    let e = refusal(
        &mut api,
        &mut app,
        m::EFFECT_EDIT,
        json!({"tag": BURST, "edits": [missing]}),
    );
    assert_eq!(e.code, code::REFUSED);
    assert!(
        e.message.contains(r"this map has no prt3:invented\dust"),
        "{e}"
    );
    for edits in [
        json!([{"edit": "fly"}]),
        json!([{"edit": "loop_to", "events": 1}]),
        json!(3),
    ] {
        let e = refusal(
            &mut api,
            &mut app,
            m::EFFECT_EDIT,
            json!({"tag": BURST, "edits": edits}),
        );
        assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    }
    let none = json!({"tag": BURST, "edits": []});
    assert_eq!(
        refusal(&mut api, &mut app, m::EFFECT_EDIT, none).code,
        code::REFUSED
    );
    assert_eq!(
        (app.tags.undo_len(), read(&mut api, &mut app, BURST)),
        (steps, was)
    );
}

/// Without room to grow, what fits is written and what does not is refused
/// whole.
#[test]
fn a_new_item_needs_map_growth() {
    let t = Temp::new("growth");
    let (mut app, mut api) = open(&t);
    app.dispatch(Action::SetAllowGrowth(false));
    let was = read(&mut api, &mut app, PLUME);
    let add =
        json!({"tag": PLUME, "edits": [{"edit": "add", "kind": "sound", "at": {"time": 1000.0}}]});
    assert_eq!(
        refusal(&mut api, &mut app, m::EFFECT_EDIT, add.clone()).code,
        code::REFUSED
    );
    assert_eq!(read(&mut api, &mut app, PLUME), was);
    let longer =
        json!({"tag": PLUME, "edits": [{"edit": "event", "event": 0, "length": [2.0, 6.0]}]});
    call(&mut api, &mut app, m::EFFECT_EDIT, longer);
    near(
        &read(&mut api, &mut app, PLUME)["events"][0]["length"][1],
        6.0,
    );
    app.dispatch(Action::SetAllowGrowth(true));
    call(&mut api, &mut app, m::EFFECT_EDIT, add);
}

#[test]
fn a_drag_is_one_step_and_starts_where_it_began() {
    let t = Temp::new("drag");
    let (mut app, mut api) = open(&t);
    let was = read(&mut api, &mut app, BURST);
    let steps = app.tags.undo_len();
    let mut drag = |app: &mut App, to: f64, run: u64| {
        let edit = json!({"edit": "move", "items": [{"event": 0, "list": "parts", "index": 1}], "to": {"time": to}});
        call(
            &mut api,
            app,
            m::EFFECT_EDIT,
            json!({"tag": BURST, "edits": [edit], "run": run}),
        )
    };
    for to in [1.0, 1.5, 2.0] {
        let r = drag(&mut app, to, 7);
        assert_eq!(
            r["items"],
            json!([{"event": 2, "list": "parts", "index": 0}])
        );
    }
    assert_eq!(app.tags.undo_len(), steps + 1);
    // Another drag is another step.
    let r = {
        let edit = json!({"edit": "event", "event": 2, "chance": 0.5});
        call(
            &mut api,
            &mut app,
            m::EFFECT_EDIT,
            json!({"tag": BURST, "edits": [edit], "run": 8}),
        )
    };
    assert_eq!(r["done"], json!(["change an event"]));
    assert_eq!(app.tags.undo_len(), steps + 2);
    let now = read(&mut api, &mut app, BURST);
    near(&now["events"][2]["start"], 2.0);
    near(&now["events"][2]["chance"], 0.5);
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(read(&mut api, &mut app, BURST), was);
}

#[test]
fn items_are_copied_to_another_effect() {
    let t = Temp::new("copy");
    let (mut app, mut api) = open(&t);
    let nothing = json!({"tag": PLUME, "at": {"event": 0}});
    let e = refusal(&mut api, &mut app, m::EFFECT_PASTE, nothing);
    assert!(e.message.contains("nothing is copied"), "{e}");

    let fire =
        json!({"tag": BURST, "items": [system(0, 0), {"event": 0, "list": "parts", "index": 1}]});
    assert_eq!(call(&mut api, &mut app, m::EFFECT_COPY, fire)["copied"], 2);
    let r = call(
        &mut api,
        &mut app,
        m::EFFECT_PASTE,
        json!({"tag": PLUME, "at": {"time": 5.0}}),
    );
    assert_eq!(r["items"].as_array().unwrap().len(), 2);
    let now = read(&mut api, &mut app, PLUME);
    near(&now["events"][1]["start"], 5.0);
    assert_eq!(items(&now).len(), 3);
    // The copy is the same curve, in room of its own.
    let from = call(
        &mut api,
        &mut app,
        m::EFFECT_ITEM,
        json!({"tag": BURST, "item": system(0, 0)}),
    );
    let to = call(
        &mut api,
        &mut app,
        m::EFFECT_ITEM,
        json!({"tag": PLUME, "item": system(1, 0)}),
    );
    let shapes = |r: &Value| -> Vec<Value> {
        r["emitters"][0]["curves"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["shape"].clone())
            .collect()
    };
    assert_eq!(shapes(&from), shapes(&to));
    let size = json!({"item": system(1, 0), "emitter": 0, "curve": "size"});
    let edit = json!({"edit": "curve", "at": size, "shape": {"shape": "number", "value": 2.0}});
    call(
        &mut api,
        &mut app,
        m::EFFECT_EDIT,
        json!({"tag": PLUME, "edits": [edit]}),
    );
    let still = call(
        &mut api,
        &mut app,
        m::EFFECT_ITEM,
        json!({"tag": BURST, "item": system(0, 0)}),
    );
    assert_eq!(shapes(&from), shapes(&still));
}

#[test]
fn an_effect_starts_again_from_a_template() {
    let t = Temp::new("start");
    let (mut app, mut api) = open(&t);
    let was = read(&mut api, &mut app, BURST);
    let r = call(
        &mut api,
        &mut app,
        m::EFFECT_START,
        json!({"tag": BURST, "template": "teleport"}),
    );
    assert_eq!(r["wants"].as_array().unwrap().len(), 6);
    let now = read(&mut api, &mut app, BURST);
    assert_eq!(
        (now["events"].as_array().unwrap().len(), items(&now).len()),
        (3, 6)
    );
    let r = call(
        &mut api,
        &mut app,
        m::EFFECT_START,
        json!({"tag": BURST, "template": "blank"}),
    );
    assert_eq!(
        (&r["wants"], items(&read(&mut api, &mut app, BURST)).len()),
        (&json!([]), 0)
    );
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(read(&mut api, &mut app, BURST), was);
}

#[test]
fn an_effect_opens_in_front_and_stays_there_when_made_blank() {
    let t = Temp::new("effect-front");
    let (mut app, mut api) = open(&t);
    let original = read(&mut api, &mut app, BURST);
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"tag": PLUME}));
    let opened = call(&mut api, &mut app, m::TAG_OPEN, json!({"tag": BURST, "tab": "effect"}));
    assert_eq!(opened["tab"], "effect");
    call(&mut api, &mut app, m::EFFECT_START, json!({"tag": BURST, "template": "blank"}));
    call(&mut api, &mut app, m::TAG_VIEW, json!({"tag": BURST, "preview": "local"}));
    call(&mut api, &mut app, m::CHAIN_LAYOUT, json!({"library": {"open": true, "scope": "all"}}));
    app.sync_bench();
    let Some(crate::app::Doc::Tag(id)) = app.front_doc() else {
        panic!("no tag in front");
    };
    assert_eq!(app.doc_id(crate::app::Doc::Tag(id)), BURST);
    assert_eq!(app.tag_tab_shown(id).unwrap().tab, "effect");
    assert!(items(&read(&mut api, &mut app, BURST)).is_empty());
    let undo = call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": BURST}));
    assert_eq!(undo["done"], true);
    assert_eq!(read(&mut api, &mut app, BURST), original);
}

#[test]
fn a_curve_is_fitted_with_nothing_changed() {
    let t = Temp::new("fit");
    let (mut app, mut api) = open(&t);
    let was = read(&mut api, &mut app, BURST);
    let steps = app.tags.undo_len();
    let at = json!({"item": system(0, 0), "emitter": 0, "curve": "size"});
    let keys = json!({"keys": [{"at": 0.0, "value": 0.5}, {"at": 1.0, "value": 2.5}]});
    let shape = json!({"shape": "number", "value": keys});
    let r = call(
        &mut api,
        &mut app,
        m::EFFECT_FIT,
        json!({"tag": BURST, "at": at, "shape": shape}),
    );
    assert!(r["off"].as_f64().unwrap() < 0.01, "{r}");
    let line = r["line"]["values"].as_array().unwrap();
    assert!(
        (line[STEPS / 2].as_f64().unwrap() - 1.5).abs() < 0.02,
        "{line:?}"
    );
    assert_eq!(
        (app.tags.undo_len(), read(&mut api, &mut app, BURST)),
        (steps, was)
    );
}

#[test]
fn an_item_names_a_tag_of_the_map_and_a_marker() {
    let t = Temp::new("names");
    let (mut app, mut api) = open(&t);
    let edit = json!({
        "edit": "add",
        "kind": "object",
        "reference": {"group": "weap", "path": r"invented\rifle"},
        // A name the map has already.
        "marker": "soft_organic_flesh",
        "at": {"event": 0},
    });
    let r = call(
        &mut api,
        &mut app,
        m::EFFECT_EDIT,
        json!({"tag": PLUME, "edits": [edit]}),
    );
    let now = read(&mut api, &mut app, PLUME);
    assert_eq!(
        now["needs"],
        json!([{"tag": r"weap:invented\rifle", "here": true}])
    );
    let item = now["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == r["items"][0])
        .unwrap();
    assert_eq!(
        (&item["kind"], &item["marker"]),
        (&json!("object"), &json!("soft_organic_flesh"))
    );
    assert_eq!(
        item["reference"],
        json!({"group": "weap", "path": r"invented\rifle"})
    );
}

/// A game that takes `effect.play`, ticking on a thread of its own.
struct Game {
    path: PathBuf,
    calls: Arc<Mutex<Vec<Value>>>,
    agent: agent::Agent,
    _server: agent::Server,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct Level;
impl agent::Reader for Level {
    fn status(&mut self) -> agent::GameStatus {
        agent::GameStatus {
            tick: Some(100),
            map: Some("example".into()),
            mode: Some("multiplayer".into()),
            bsp: Some(0),
        }
    }

    fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
        Ok(Vec::new())
    }
}

impl Game {
    fn start(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("h2e-fx-{name}-{}.sock", std::process::id()));
        let agent = agent::Agent::new();
        let calls: Arc<Mutex<Vec<Value>>> = Arc::default();
        let seen = Arc::clone(&calls);
        agent.add_method("effect.play", agent::Access::Act, move |p| {
            seen.lock().unwrap().push(p.clone());
            if p["at"][2] == json!(99.0) {
                return Err(agent_proto::RpcError::new(agent_proto::code::INVALID_PARAMS, "no effe of that name"));
            }
            let forward = p.get("forward").cloned().unwrap_or(json!([0.0, 0.0, 1.0]));
            Ok(json!({"effect": {"name": p["effect"]}, "at": p["at"], "forward": forward}))
        });
        let server = agent::Server::listen(&path, agent.clone()).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (s, a) = (Arc::clone(&stop), agent.clone());
        let thread = std::thread::spawn(move || {
            while !s.load(Ordering::Relaxed) {
                a.on_tick(&mut Level);
                a.between_slices(&mut Level, 0);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });
        Self { path, calls, agent, _server: server, stop, thread: Some(thread) }
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.agent.shutdown();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[test]
fn an_effect_is_played_in_the_connected_game_where_it_was_asked() {
    let t = Temp::new("fire");
    let (mut app, mut api) = open(&t);
    let e = refusal(&mut api, &mut app, m::EFFECT_FIRE, json!({"tag": BURST, "at": [1, 2, 3]}));
    assert_eq!(e.code, code::REFUSED, "no game: {e}");

    let game = Game::start("fire");
    let pair = |app: &mut App, paused: bool| {
        app.pairing.published = Some(json!({"state": "connected", "socket": game.path.display().to_string(), "paused": paused}));
    };
    pair(&mut app, true);
    let e = refusal(&mut api, &mut app, m::EFFECT_FIRE, json!({"tag": BURST, "at": [1, 2, 3]}));
    assert!(e.message.contains("paused"), "{e}");
    assert!(game.calls.lock().unwrap().is_empty());

    pair(&mut app, false);
    let v = api.call(&mut app, m::EFFECT_FIRE, json!({"tag": BURST, "at": [1, 2, 3]})).unwrap();
    assert_eq!(v["at"], json!([1.0, 2.0, 3.0]));
    assert_eq!(*game.calls.lock().unwrap(), [json!({"effect": r"invented\burst", "at": [1.0, 2.0, 3.0]})]);
    let e = refusal(&mut api, &mut app, m::EFFECT_FIRE, json!({"tag": BURST, "at": [1, 2, 99]}));
    assert!(e.message.contains("no effe of that name"), "the game's own words: {e}");
    let e = refusal(&mut api, &mut app, m::EFFECT_FIRE, json!({"tag": BURST}));
    assert_eq!(e.code, code::INVALID_PARAMS, "it is never put somewhere nobody said: {e}");
}
