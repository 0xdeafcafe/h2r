//! `tune.*` against an invented game: the agent's real server and
//! executor with invented `edit.*`, `world.object.respawn` and
//! `render.settled` host methods over a table of field values (no game
//! data), paired as the window publishes a pairing.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use agent::{Access, Agent, GameStatus, Reader, Server};
use agent_proto::{RpcError, code as game_code};
use serde_json::{Value, json};
use studio_proto::method as m;

use crate::App;
use crate::api::Api;

const LAMP: &str = "0xe0010001";
const CRATE: &str = "0xe0020002";

/// The invented game's tags: datum, group, name.
const TAGS: [(&str, &str, &str); 2] = [
    (LAMP, "ligh", "fx\\lights\\lamp"),
    (CRATE, "scen", "scenery\\crate\\crate"),
];

/// What the invented game holds and was asked.
#[derive(Default)]
struct World {
    calls: Vec<(String, Value)>,
    /// Field values by (datum, path).
    values: BTreeMap<(String, String), Value>,
    /// Batches, as `edit.changes` lists them.
    journal: Vec<Value>,
    next: u64,
}

impl World {
    fn tag(&self, sel: &Value) -> Result<(&'static str, &'static str, &'static str), RpcError> {
        let s = sel.as_str().unwrap_or_default();
        TAGS.iter()
            .copied()
            .find(|(d, _, n)| *d == s || *n == s)
            .ok_or_else(|| RpcError::new(game_code::INVALID_PARAMS, format!("no tag {s}")))
    }
}

struct Level(u64);

impl Reader for Level {
    fn status(&mut self) -> GameStatus {
        GameStatus {
            tick: Some(self.0),
            map: Some("example".into()),
            mode: Some("multiplayer".into()),
            bsp: Some(0),
        }
    }

    fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
        Ok(Vec::new())
    }
}

struct Game {
    path: PathBuf,
    dir: PathBuf,
    world: Arc<Mutex<World>>,
    agent: Agent,
    _server: Server,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

fn epoch_ok(p: &Value) -> Result<(), RpcError> {
    if p["epoch"] == 1 {
        Ok(())
    } else {
        Err(RpcError::new(game_code::INVALID_REQUEST, "map epoch changed"))
    }
}

impl Game {
    fn start(tag: &str) -> Game {
        let dir = std::env::temp_dir().join(format!("h2e-tune-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = std::env::temp_dir().join(format!("h2e-tune-{tag}-{}.sock", std::process::id()));
        let agent = Agent::new();
        let world: Arc<Mutex<World>> = Arc::default();
        {
            let mut w = world.lock().unwrap();
            let mut put = |d: &str, p: &str, v: Value| w.values.insert((d.to_owned(), p.to_owned()), v);
            put(LAMP, "duration", json!(1.0));
            put(CRATE, "object_type", json!("scen"));
            put(CRATE, "bounding_radius", json!(0.5));
            put(CRATE, "functions", json!(null));
        }
        type F = fn(&mut World, &Value, &agent::GameCtx<'_>) -> Result<Value, RpcError>;
        let host = |name: &'static str, access: Access, f: F| {
            let world = Arc::clone(&world);
            agent.add_game_method(name, access, move |params, ctx| {
                let mut w = world.lock().unwrap();
                w.calls.push((name.to_owned(), params.clone()));
                f(&mut w, &params, ctx)
            });
        };
        host("edit.map", Access::Read, |_, _, _| Ok(json!({"epoch": 1, "session": {"writes": true}})));
        host("edit.get", Access::Read, |w, p, _| {
            epoch_ok(p)?;
            let (datum, group, name) = w.tag(&p["tag"])?;
            let path = p["path"].as_str().unwrap_or_default().to_owned();
            let value = w
                .values
                .get(&(datum.to_owned(), path.clone()))
                .cloned()
                .ok_or_else(|| RpcError::new(game_code::INVALID_PARAMS, format!("{group}: no field {path:?}")))?;
            Ok(json!({"tag": datum, "group": group, "name": name, "path": path, "value": value}))
        });
        host("edit.batch", Access::Act, |w, p, _| {
            epoch_ok(p)?;
            let writes = p["writes"].as_array().unwrap().clone();
            let mut wrong = Vec::new();
            for x in &writes {
                let key = (x["tag"].as_str().unwrap().to_owned(), x["path"].as_str().unwrap().to_owned());
                let holds = &w.values[&key];
                if let Some(was) = x.get("was")
                    && was != holds
                    && x["value"] != *holds
                {
                    wrong.push(json!({"tag": key.0, "path": key.1, "was": was, "holds": holds}));
                }
            }
            if !wrong.is_empty() {
                let mut e = RpcError::new(game_code::MISMATCH, "a field holds another value");
                e.data = Some(json!({"fields": wrong}));
                return Err(e);
            }
            w.next += 1;
            let id = w.next;
            let mut fields = Vec::new();
            for x in &writes {
                let key = (x["tag"].as_str().unwrap().to_owned(), x["path"].as_str().unwrap().to_owned());
                let (_, group, name) = w.tag(&x["tag"])?;
                let old = w.values.insert(key.clone(), x["value"].clone()).unwrap();
                fields.push(json!({
                    "id": id, "tag": key.0, "group": group, "name": name, "path": key.1,
                    "old": old, "new": x["value"], "live": true, "stale": false,
                }));
            }
            w.journal.push(json!({"id": id, "label": p["label"], "fields": fields}));
            Ok(json!({"id": id, "applied": writes.len(), "changes": []}))
        });
        host("edit.changes", Access::Read, |w, _, _| Ok(json!({"changes": w.journal})));
        host("edit.revert", Access::Act, |w, p, _| {
            epoch_ok(p)?;
            let mut reverted = Vec::new();
            let journal = std::mem::take(&mut w.journal);
            for batch in journal.into_iter().rev() {
                if p.get("id").is_some_and(|id| *id != batch["id"]) {
                    w.journal.insert(0, batch);
                    continue;
                }
                for f in batch["fields"].as_array().unwrap().iter().rev() {
                    let key = (f["tag"].as_str().unwrap().to_owned(), f["path"].as_str().unwrap().to_owned());
                    w.values.insert(key, f["old"].clone());
                    reverted.push(json!({"id": f["id"], "tag": f["tag"], "path": f["path"], "value": f["old"]}));
                }
            }
            Ok(json!({"reverted": reverted, "dropped": []}))
        });
        host("world.object.respawn", Access::Act, |_, p, _| {
            epoch_ok(p)?;
            Ok(json!({
                "definition": p["definition"],
                "respawned": [{"placement": {"block": "scenery", "index": 0}, "old": "scenery.00010004", "object": "scenery.00020004", "linked": true}],
                "skipped": [],
            }))
        });
        host("render.settled", Access::Read, |_, p, ctx| {
            let since = p["since_tick"].as_u64().unwrap();
            let reply = agent_proto_render::SettledReply::of(since, ctx.at.tick, None, Vec::new());
            Ok(serde_json::to_value(reply).unwrap())
        });
        let server = Server::listen(&path, agent.clone()).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (s, a) = (Arc::clone(&stop), agent.clone());
        let thread = thread::spawn(move || {
            let mut level = Level(100);
            while !s.load(Ordering::Relaxed) {
                level.0 += 1;
                a.on_tick(&mut level);
                a.between_slices(&mut level, 0);
                thread::sleep(Duration::from_millis(2));
            }
        });
        Game { path, dir, world, agent, _server: server, stop, thread: Some(thread) }
    }

    fn calls(&self, name: &str) -> Vec<Value> {
        let w = self.world.lock().unwrap();
        w.calls.iter().filter(|(n, _)| n == name).map(|(_, v)| v.clone()).collect()
    }

    fn holds(&self, datum: &str, path: &str) -> Value {
        self.world.lock().unwrap().values[&(datum.to_owned(), path.to_owned())].clone()
    }

    /// An app paired with this game, as the window publishes it, its data
    /// root in the game's scratch directory.
    fn app(&self) -> App {
        let mut app = App::new();
        app.set_data_root(self.dir.join("data"));
        app.pairing.published = Some(json!({
            "state": "connected", "socket": self.path.display().to_string(),
            "live_edits": false, "paused": false, "edit_refusal": null,
        }));
        app
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.agent.shutdown();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = std::fs::remove_file(&self.path);
    }
}

fn lamp(value: f64) -> Value {
    json!({"tag": "fx\\lights\\lamp", "path": "duration", "value": value})
}

#[test]
fn a_plan_reads_each_field_and_names_its_rung_writing_nothing() {
    let game = Game::start("plan");
    let mut app = game.app();
    let mut api = Api::new();
    let r = api
        .call(&mut app, m::TUNE_PLAN, json!({"edits": [
            lamp(2.5),
            {"tag": CRATE, "path": "object_type", "value": "mach"},
            {"tag": CRATE, "path": "bounding_radius", "value": 0.7},
            {"tag": CRATE, "path": "functions", "value": null},
        ]}))
        .unwrap();
    let rows = r["rows"].as_array().unwrap();
    let got: Vec<(&str, &str, Value)> = rows
        .iter()
        .map(|r| (r["state"].as_str().unwrap(), r["effect"].as_str().unwrap_or("-"), r["rung"].clone()))
        .collect();
    assert_eq!(
        got,
        [
            ("planned", "now", json!(0)),
            ("planned", "next_spawn", json!(2)),
            ("planned", "not_known", json!(5)),
            ("refused", "not_known", json!(5)),
        ],
        "{r}"
    );
    assert_eq!(rows[0]["holds"], 1.0);
    assert_eq!(rows[0]["tag"], LAMP);
    assert_eq!(rows[1]["file_path"], "object.object_type");
    assert_eq!(r["rung"], 5);
    assert!(game.calls("edit.batch").is_empty());
}

#[test]
fn a_now_field_applies_in_place_and_waits_for_the_game_to_settle() {
    let game = Game::start("now");
    let mut app = game.app();
    let mut api = Api::new();
    let r = api
        .call(&mut app, m::TUNE_APPLY, json!({"edits": [lamp(2.5), {"tag": CRATE, "path": "functions", "value": null}]}))
        .unwrap();
    let rows = r["rows"].as_array().unwrap();
    assert_eq!(rows[0]["state"], "applied", "{r}");
    assert_eq!(rows[0]["rung"], 0);
    assert_eq!(rows[1]["state"], "refused", "a block is not a value: {r}");
    assert_eq!((r["rung_taken"].clone(), r["refused"].clone()), (json!(0), json!(1)));
    assert_eq!(game.holds(LAMP, "duration"), 2.5);
    // One batch, the refused row left out, each write with the value the
    // game held as was.
    let batches = game.calls("edit.batch");
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0]["writes"], json!([{"tag": LAMP, "group": "ligh", "path": "duration", "value": 2.5, "was": 1.0}]));
    assert_eq!(batches[0]["label"], "tune.apply");
    assert!(game.calls("world.object.respawn").is_empty());
    // Waited until a tick past the batch's.
    assert_eq!(r["settled"], true, "{r}");
    let since = game.calls("render.settled")[0]["since_tick"].as_u64().unwrap();
    assert!(r["settled_tick"].as_u64().unwrap() > since, "{r}");
    assert_eq!(r["id"], 1);
}

#[test]
fn a_next_spawn_field_respawns_the_tags_objects_unless_refresh_says_none() {
    let game = Game::start("spawn");
    let mut app = game.app();
    let mut api = Api::new();
    let edit = |v: &str| json!({"edits": [{"tag": CRATE, "path": "object_type", "value": v}], "refresh": "none"});
    let r = api.call(&mut app, m::TUNE_APPLY, edit("mach")).unwrap();
    assert_eq!(r["rows"][0]["state"], "written", "{r}");
    assert_eq!(r["rung_taken"], 1, "{r}");
    assert!(game.calls("world.object.respawn").is_empty(), "refresh none respawns nothing");
    let mut auto = edit("crea");
    auto["refresh"] = json!("auto");
    let r = api.call(&mut app, m::TUNE_APPLY, auto).unwrap();
    assert_eq!(r["rows"][0]["state"], "applied", "{r}");
    assert_eq!(r["rows"][0]["respawn"]["respawned"], 1);
    assert_eq!(r["rung_taken"], 2);
    assert_eq!(game.calls("world.object.respawn"), [json!({"definition": CRATE, "epoch": 1})]);
    assert_eq!(game.holds(CRATE, "object_type"), "crea");
    // A field read at no known time is written, and says a reload makes sure.
    let polled = game.calls("render.settled").len();
    let r = api
        .call(&mut app, m::TUNE_APPLY, json!({"edits": [{"tag": CRATE, "path": "bounding_radius", "value": 0.7}], "wait": false}))
        .unwrap();
    assert_eq!(r["rows"][0]["state"], "written", "{r}");
    assert!(r["rows"][0]["why"].as_str().unwrap().contains("not reloaded"), "{r}");
    assert_eq!(game.calls("render.settled").len(), polled, "wait false polls nothing");
}

#[test]
fn a_mismatch_is_a_row_and_nothing_is_written() {
    let game = Game::start("mismatch");
    let mut app = game.app();
    let mut api = Api::new();
    let mut stale = lamp(2.5);
    stale["was"] = json!(4.0);
    let r = api
        .call(&mut app, m::TUNE_APPLY, json!({"edits": [stale, {"tag": CRATE, "path": "object_type", "value": "mach"}]}))
        .unwrap();
    assert_eq!(r["rows"][0]["state"], "mismatch", "{r}");
    assert_eq!(r["rows"][0]["holds"], 1.0);
    assert_eq!(r["rows"][1]["state"], "refused", "the batch is whole or nothing: {r}");
    assert_eq!((r["id"].clone(), r["refused"].clone(), r["rung_taken"].clone()), (Value::Null, json!(2), Value::Null));
    assert_eq!(game.holds(LAMP, "duration"), 1.0);
    assert_eq!(game.holds(CRATE, "object_type"), "scen");
    assert!(game.world.lock().unwrap().journal.is_empty());
    assert!(game.calls("world.object.respawn").is_empty() && game.calls("render.settled").is_empty());
}

#[test]
fn keep_writes_edit_lines_and_drop_reverts_and_respawns_again() {
    let game = Game::start("keep");
    let mut app = game.app();
    let mut api = Api::new();
    let r = api.call(&mut app, m::TUNE_APPLY, json!({"edits": [lamp(2.5)], "label": "Lamp"})).unwrap();
    let id = r["id"].as_u64().unwrap();
    let spawn = api
        .call(&mut app, m::TUNE_APPLY, json!({"edits": [{"tag": CRATE, "path": "object_type", "value": "mach"}]}))
        .unwrap();
    let kept = api.call(&mut app, m::TUNE_KEEP, json!({"id": id, "file": "tuning"})).unwrap();
    assert_eq!(kept["kept"], 1, "{kept}");
    assert_eq!(kept["rows"][0]["state"], "kept");
    let file = kept["file"].as_str().unwrap();
    assert!(file.starts_with(game.dir.join("data").to_str().unwrap()), "{file}");
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains("fx") && text.contains("lamp") && text.contains("duration") && text.contains("2.5"), "{text}");
    // Keep all: the crate's edit names its embedded struct.
    let all = api.call(&mut app, m::TUNE_KEEP, json!({"all": true, "file": "tuning"})).unwrap();
    assert_eq!(all["kept"], 2, "{all}");
    assert_eq!(all["rows"][1]["file_path"], "object.object_type");
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains("object_type") && text.contains("mach"), "{text}");
    assert!(api.call(&mut app, m::TUNE_KEEP, json!({"file": "tuning"})).is_err(), "id or all");
    // Drop the lamp: the game reverts it; the crate stays.
    let dropped = api.call(&mut app, m::TUNE_DROP, json!({"id": id})).unwrap();
    assert_eq!(dropped["reverted"][0]["path"], "duration", "{dropped}");
    assert_eq!(dropped["respawned"], json!([]));
    assert_eq!(game.holds(LAMP, "duration"), 1.0);
    assert_eq!(game.holds(CRATE, "object_type"), "mach");
    // Drop the crate's edit: its objects are made again with the old value.
    let dropped = api.call(&mut app, m::TUNE_DROP, json!({"id": spawn["id"]})).unwrap();
    assert_eq!(dropped["respawned"], json!([CRATE]), "{dropped}");
    assert_eq!(game.holds(CRATE, "object_type"), "scen");
    assert_eq!(game.calls("world.object.respawn").len(), 2);
}

#[test]
fn reload_needs_a_project_and_no_pairing_is_refused() {
    let game = Game::start("reload");
    let mut app = game.app();
    let mut api = Api::new();
    let e = api.call(&mut app, m::TUNE_APPLY, json!({"edits": [lamp(2.5)], "refresh": "reload"})).unwrap_err();
    assert_eq!(e.code, studio_proto::code::INVALID_PARAMS, "{e:?}");
    assert!(game.calls("edit.batch").is_empty());
    let mut alone = App::new();
    let e = api.call(&mut alone, m::TUNE_APPLY, json!({"edits": [lamp(2.5)]})).unwrap_err();
    assert_eq!(e.code, studio_proto::code::REFUSED);
}
