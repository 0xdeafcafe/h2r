//! Test helpers: the scenario crate's invented map (no game data) in a
//! scratch directory.

use std::path::PathBuf;

use scenario_edit::{MapSource, Session, fixture};
use serde_json::{Value, json};

use crate::app::{Action, App};

/// A scratch directory, removed on drop.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("h2e-play-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    /// The invented map, written as `<name>.map`.
    pub fn map(&self, name: &str) -> PathBuf {
        let p = self.0.join(format!("{name}.map"));
        std::fs::write(&p, fixture::fixture()).unwrap();
        p
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A session with the invented map open.
pub fn session(tag: &str) -> (Temp, Session) {
    let t = Temp::new(tag);
    let mut s = Session::new();
    s.open(MapSource::file(t.map("example"))).unwrap();
    (t, s)
}

/// An invented game for `play::stage`: it answers the calls the stage
/// makes (`maps.load`, `session.*`, `settings.*`, `render.view`,
/// `render.capture`, `audio.meter`) by name and keeps every call, in order.
/// A capture is of a frame the game shows: it takes no params but `tick`,
/// refuses a tick that has ended as the game does, writes `picture` as a
/// PNG under `dir` (a 1280 by 720 PNG header with none) and answers its
/// path. `audio.meter {play}` answers a clip at -20 LUFS raised by
/// `gain_db`.
pub(crate) struct StageGame {
    pub calls: Vec<(String, Value)>,
    dir: PathBuf,
    /// The method that answers an error.
    pub fail: Option<&'static str>,
    /// The map `session.status` says is loaded.
    pub map: &'static str,
    /// What every capture shows.
    pub picture: Option<crate::api::stage_checks::Picture>,
    /// How much louder than the invented clip every played cue is, dB.
    pub gain_db: f64,
    /// The tags the invented map holds, `(group, name)`.
    pub tags: Vec<(&'static str, &'static str)>,
    /// Whether the player holds a weapon `sim.give` made.
    pub holds: bool,
    /// Whether a spawned object is found by a world query.
    pub finds: bool,
    /// The clips the invented object's graph has.
    pub clips: Vec<&'static str>,
    /// The tick the invented game is at after steps, waits and captures.
    pub ticks: u64,
    /// The Lighting setting's value.
    pub lighting: Value,
    captures: u64,
}

impl StageGame {
    pub fn new(dir: &std::path::Path) -> Self {
        Self {
            calls: Vec::new(),
            dir: dir.to_owned(),
            fail: None,
            map: "stage",
            picture: None,
            gain_db: 0.0,
            tags: vec![
                ("weap", r"objects\weapons\multiplayer\pogo\unsc\pogo_unsc"),
                ("scen", r"objects\scenery\crate\crate"),
            ],
            holds: true,
            finds: true,
            clips: vec!["idle", "open"],
            ticks: 91,
            lighting: json!(2),
            captures: 0,
        }
    }

    /// The methods called, in order.
    pub fn names(&self) -> Vec<&str> {
        self.calls.iter().map(|(m, _)| m.as_str()).collect()
    }

    /// The params of each call of `method`.
    pub fn params(&self, method: &str) -> Vec<&Value> {
        self.calls.iter().filter(|(m, _)| m == method).map(|(_, p)| p).collect()
    }
}

impl crate::play::stage::Link for StageGame {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls.push((method.to_owned(), params.clone()));
        if self.fail == Some(method) {
            return Err(format!("{method}: refused by the invented game"));
        }
        Ok(match method {
            "session.status" => json!({"at": {"map": self.map, "tick": 120, "activation": 7}}),
            "maps.load" => json!({
                "name": "stage",
                "map": {"id": params["map_id"], "path": "/maps/stage.map"},
                "check": "ok", "queued": true, "expect": [],
            }),
            "session.wait" => {
                self.ticks += params["until"]["ticks"].as_u64().unwrap_or(0);
                self.ticks = self.ticks.max(params["until"]["tick"].as_u64().unwrap_or(0));
                json!({"at": {"tick": self.ticks, "activation": 7, "map_ticks": self.ticks}, "ticks": self.ticks})
            }
            "session.pause" => json!({"at": {"tick": 91, "activation": 7, "map_ticks": 91, "paused": true}}),
            "session.resume" => json!({"at": {"tick": 91, "paused": false}}),
            "render.view" | "render.view.live" => json!({"applied": true}),
            "debug.view" => json!({"views": [], "range": 48, "trace_ticks": 30}),
            "render.mode" => json!({"mode": params["name"]}),
            "render.toggle" => json!({"name": params["name"], "on": params["on"]}),
            "render.environment" => json!({"sky": params["sky"], "bodies": 0, "clouds": !params["clouds"].is_null()}),
            "settings.list" => json!({"settings": [{"key": "graphics.lighting", "value": self.lighting}]}),
            "settings.set" => {
                if params["key"] == "graphics.lighting" {
                    self.lighting = params["value"].clone();
                }
                json!({"key": params["key"], "value": params["value"]})
            }
            "render.capture" => {
                if let Some(name) = params.as_object().into_iter().flatten().map(|(k, _)| k).find(|k| *k != "tick") {
                    return Err(format!("render.capture: unknown field `{name}`"));
                }
                let tick = params["tick"].as_u64().unwrap_or(self.ticks + 1);
                if tick <= self.ticks {
                    return Err(format!("render.capture: tick {tick} has ended (the last was {})", self.ticks));
                }
                self.ticks = tick;
                self.captures += 1;
                let path = self.dir.join(format!("capture-{}.png", self.captures));
                if let Some(picture) = &self.picture {
                    picture.write(&path).unwrap();
                } else {
                    let mut head = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
                    head.extend_from_slice(b"IHDR");
                    head.extend_from_slice(&1280u32.to_be_bytes());
                    head.extend_from_slice(&720u32.to_be_bytes());
                    std::fs::write(&path, head).unwrap();
                }
                json!({
                    "at": {"tick": self.ticks}, "path": path, "tick": tick,
                    "present": self.captures, "scene_hash": null,
                })
            }
            "edit.tags" => {
                let group = params["group"].as_str().unwrap_or_default();
                let tags: Vec<Value> = self
                    .tags
                    .iter()
                    .filter(|(g, _)| *g == group)
                    .map(|(g, n)| json!({"tag": "0xe1000001", "group": g, "name": n}))
                    .collect();
                json!({"total": tags.len(), "tags": tags})
            }
            "sim.spawn" => {
                let tag = params["tag"].as_str().unwrap_or_default();
                if !self.tags.iter().any(|(g, n)| tag == format!("{g}:{n}")) {
                    return Err(format!("sim.spawn: no tag {tag}"));
                }
                json!({"object": "e1230045", "pos": params["pos"], "tag": tag})
            }
            "world.query" => {
                let total = u64::from(self.finds);
                json!({"total": total, "objects": vec![json!({"pos": params["near"]["point"]}); total as usize]})
            }
            "sim.give" => json!({"held": self.holds, "mode": 2}),
            "session.step" => {
                self.ticks += params["ticks"].as_u64().unwrap_or(1);
                json!({"at": {"tick": self.ticks, "paused": true}})
            }
            "world.object.animate" => {
                let name = params["animation"].as_str().unwrap_or_default();
                if !self.clips.contains(&name) {
                    return Err(format!("world.object.animate: no animation {name} in the graph"));
                }
                json!({"object": params["id"], "graph": "0xe1000003", "animation": name,
                       "index": 4, "frames": 30, "frame": 0, "session": 1})
            }
            "probe.weapon" => json!({"rows": params["ticks"], "shots": 3}),
            "world.object" => {
                json!({"at": {"tick": self.ticks}, "object": {
                    "pos": [3.0, 0.0, 0.1 * self.ticks as f64],
                    "velocity": [0.0, 0.0, 0.1],
                    "functions": {"open": 0.5},
                    "nodes": [{"name": "root"}, {"name": "door", "rot": [0, 0, 1, 0]}],
                }})
            }
            "audio.meter" => match params["play"].as_str() {
                Some(clip) => {
                    let peak = -9.0 + self.gain_db;
                    let clipped: u64 = if peak > 0.0 { 1200 } else { 0 };
                    json!({
                        "window_ms": 400, "frames": 19200, "rate": 48000, "channels": 2,
                        "peak_dbfs": peak, "rms_dbfs": -21.0 + self.gain_db,
                        "lufs": -20.0 + self.gain_db, "max_momentary_lufs": -18.0 + self.gain_db,
                        "clipped": clipped,
                        "play": {"clip": clip, "duration_ms": 400},
                    })
                }
                None => json!({
                    "window_ms": 1000, "frames": 48000, "rate": 48000, "channels": 2,
                    "peak_dbfs": -120.0, "rms_dbfs": -120.0, "lufs": -120.0,
                    "max_momentary_lufs": -120.0, "clipped": 0,
                }),
            },
            other => return Err(format!("{other}: not a method of the invented game")),
        })
    }
}

/// The editor with the invented map open as `example`.
pub(crate) fn editor(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(t.map("example")));
    assert_eq!(app.loaded_map(), Some("example"));
    app
}

/// A game behind the agent crate's own server and socket, which Windows has
/// too (`agent_proto::local_socket`).
pub(crate) mod fake {
    mod object_game;

    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use agent::{Access, Agent, GameStatus, Reader, Server};
    use agent_proto::sim::SessionKind;
    use agent_proto::{Object, RpcError, code, live};
    use serde_json::{Value, json};

    use crate::app::App;
    use crate::play::Play;

    pub(crate) const PLAYER_AT: [f32; 3] = [10.0, -4.0, 2.0];
    pub(crate) const VEHICLE: u32 = 0x0010_0002;
    pub(crate) const UNIT: u32 = 0x0010_0001;
    pub(crate) const SCNR: &str = "0xe1780003";

    // The fixture starts at BSP 0 (epoch 1) and can advance to BSP 1.
    fn fixture_epoch(ctx: &agent::GameCtx<'_>) -> u64 {
        1 + u64::from(ctx.at.bsp.unwrap_or_default())
    }

    struct World {
        map: String,
        tick: u64,
        edits: Arc<Mutex<FakeEdits>>,
        moved: Arc<AtomicBool>,
        bsp: Arc<AtomicU32>,
        /// `world.query` answers no objects instead of tripping the guard
        /// ([`Game::allow_world_query`]).
        query: Arc<AtomicBool>,
    }

    impl Reader for World {
        fn status(&mut self) -> GameStatus {
            GameStatus {
                tick: Some(self.tick),
                map: Some(self.edits.lock().unwrap().map.clone().unwrap_or_else(|| self.map.clone())),
                mode: Some("multiplayer".into()),
                bsp: Some(self.bsp.load(Ordering::Relaxed)),
            }
        }

        fn live_metadata(&mut self) -> (u16, Option<u32>) {
            (30, Some(self.edits.lock().unwrap().checksum))
        }

        fn objects(&mut self) -> Result<Vec<Object>, String> {
            assert!(self.query.load(Ordering::Relaxed), "the editor must read the mirror, not poll world.query");
            Ok(Vec::new())
        }

        fn live_capture(&mut self, layers: live::Layers, world: &mut live::World) -> bool {
            world.objects.clear();
            world.players.clear();
            let local_unit = self.edits.lock().unwrap().replacement_unit.unwrap_or(UNIT);
            if layers.objects {
                let unit = live::Object {
                    id: local_unit,
                    tag: Some(0x1234),
                    kind: 0,
                    position: PLAYER_AT,
                    scale: 1.0,
                    forward: [0.0, 1.0, 0.0],
                    up: [0.0, 0.0, 1.0],
                    ..Default::default()
                };
                world.objects.push(unit);
                world.objects.push(live::Object {
                    id: VEHICLE,
                    kind: 1,
                    position: if self.moved.load(Ordering::Relaxed) {
                        [5.0, 2.0, 3.0]
                    } else {
                        [1.0, 2.0, 3.0]
                    },
                    ..unit
                });
                self.edits.lock().unwrap().objects.capture(world);
            }
            if layers.objects && let Some(object) = self.edits.lock().unwrap().extra_object {
                world.objects.push(object);
            }
            if layers.players {
                world.players.push(live::Player {
                    index: 0,
                    name: "Tester".into(),
                    unit: Some(local_unit),
                    local_user: Some(0),
                    aim: [0.0, 1.0, 0.0],
                    ..Default::default()
                });
            }
            true
        }
    }

    /// The invented game: what the host methods were sent.
    #[derive(Default)]
    pub(crate) struct FakeEdits {
        objects: object_game::Objects,
        pub(crate) checksum: u32,
        pub(crate) extra_object: Option<live::Object>,
        pub(crate) replacement_unit: Option<u32>,
        map: Option<String>,
        // While the new tag index loads, edit.map is unavailable, then can still
        // report the former checksum at the new epoch for one poll.
        pub(crate) loading: bool,
        former_checksum: Option<u32>,
        pub(crate) hold_reload_reply: bool,
        pub(crate) release_batch_reply: Option<Arc<AtomicBool>>,
        pub(crate) batch_error: Option<RpcError>,
        pub(crate) indicator_failure: Option<&'static str>,
        pub(crate) mark_replies: std::collections::VecDeque<Result<Value, RpcError>>,
        pub(crate) teleport_map_ticks: u64,
        pub(crate) external_live: bool,
        pub(crate) peers: Option<u32>,
        pub(crate) people: Option<u32>,
        pub(crate) bytes: std::collections::HashMap<String, String>,
        // The epoch the edited bytes belong to: a new map load starts from its file.
        bytes_epoch: Option<u64>,
        pub(crate) placements: std::collections::HashMap<String, u32>,
        pub(crate) journal: Vec<Value>,
        /// The sealed scene's views, once [`Game::scene`] gave the game one.
        pub(crate) views: Vec<live::View>,
    }
    /// The agent server and the state observed at its synthetic game boundaries.
    pub(crate) struct Game {
        kind: SessionKind,
        pub(crate) edits: Arc<Mutex<FakeEdits>>,
        pub(crate) path: std::path::PathBuf,
        pub(crate) agent: Agent,
        _server: Server,
        /// Hold this lock to keep a queued request from reaching the next boundary.
        pub(crate) boundary: Arc<Mutex<()>>,
        pub(crate) bsp: Arc<AtomicU32>,
        stop: Arc<AtomicBool>,
        pub(crate) moved: Arc<AtomicBool>,
        thread: Option<thread::JoinHandle<()>>,
        /// Shared with the game's `World`: see [`Game::allow_world_query`].
        query: Arc<AtomicBool>,
        calls: Arc<Mutex<Vec<(String, Value)>>>,
        /// The map load the game says it is inside ([`Game::loading`]).
        load: Arc<Mutex<Option<agent_proto::LoadState>>>,
        reloads: Arc<Mutex<Result<Value, String>>>,
    }

    impl Game {
        pub(crate) fn start(tag: &str, map: &str, kind: SessionKind) -> Game {
            let path = std::env::temp_dir().join(format!("h2e-{}-{tag}.sock", std::process::id()));
            let agent = Agent::new();
            let load: Arc<Mutex<Option<agent_proto::LoadState>>> = Arc::default();
            let probe = Arc::clone(&load);
            agent.set_load_probe(move || probe.lock().unwrap().clone());
            let calls: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
            let rec = |name: &'static str| {
                let calls = Arc::clone(&calls);
                move |v: Value| {
                    calls.lock().unwrap().push((name.to_owned(), v.clone()));
                    v
                }
            };
            let reload = rec(agent_proto::rules::method::RELOAD);
            let in_place = json!({"mode":"in_place","hash":"invented","reasons":[],"tick":20});
            let reloads = Arc::new(Mutex::new(Ok(in_place)));
            let answers = Arc::clone(&reloads);
            agent.add_game_method(agent_proto::rules::method::RELOAD, Access::Act, move |params, _| {
                reload(params);
                answers.lock().unwrap().clone().map_err(|why| RpcError::new(code::INVALID_REQUEST, why))
            });
            // The game's sim gate (`game_core::sim_mount`): mounted until
            // told otherwise, the agent told each change.
            let mount = rec(crate::play::SIM_MOUNT);
            let mounted = Arc::new(AtomicBool::new(true));
            let told = agent.clone();
            agent.add_method(crate::play::SIM_MOUNT, Access::Act, move |params| {
                let params = mount(params);
                if let Some(on) = params["mounted"].as_bool() {
                    mounted.store(on, Ordering::Relaxed);
                    told.set_unmounted(!on);
                }
                Ok(json!({"mounted": mounted.load(Ordering::Relaxed)}))
            });
            // The player's Spartan, as `sim.objects` reads it: a biped a
            // player controls, in an animation, holding a weapon.
            let objects = rec(crate::play::figure::OBJECTS);
            agent.add_method(crate::play::figure::OBJECTS, Access::Read, move |params| {
                objects(params);
                let object = |id: &str, kind: &str, definition: &str| {
                    json!({
                        "id": id, "kind": kind, "definition": definition, "flags": ["active"], "parent": null,
                        "position": [10.0, -4.0, 2.0], "forward": [0.0, 1.0, 0.0], "up": [0.0, 0.0, 1.0],
                        "scale": 1.0, "velocity": [0.0, 0.0, 0.0],
                        "sphere": {"center": [10.0, -4.0, 2.5], "radius": 1.0},
                        "vitality": {"body": 1.0, "shield": 1.0, "depleted": false}, "nodes": 3,
                    })
                };
                let mut spartan = object("0xe3d00002", "bipd", "0xe3d10002");
                spartan["unit"] = json!({"player": "0xe3d00010", "actor": null, "team": 0, "seat": null,
                    "weapons": ["0xe3d00003", null, null, null], "held": "0xe3d00003"});
                spartan["animation"] = json!({"graph": "0xe3d20001", "channels": [
                    {"graph": "0xe3d20001", "index": 14, "frame": 7.5},
                    {"graph": null, "index": null, "frame": 0.0},
                    {"graph": null, "index": null, "frame": 0.0},
                ]});
                Ok(json!({"objects": [spartan, object("0xe3d00003", "weap", "0xe3d10003")], "truncated": false}))
            });
            // The Superbounce mode's override: Walk here with Superbounce.
            let set = rec(crate::play::SUPERBOUNCE_SET);
            agent.add_method(crate::play::SUPERBOUNCE_SET, Access::Act, move |params| {
                let params = set(params);
                Ok(json!({"mode": match params["on"].as_bool() { Some(true) => "on", Some(false) => "off", None => "game" }}))
            });
            let rescan = rec(agent_proto::method::MAPS_RESCAN);
            agent.add_method(agent_proto::method::MAPS_RESCAN, Access::Act, move |params| {
                rescan(params);
                Ok(json!({"generation": 2, "categories": [
                    {"category": "custom", "label": "Custom Maps", "maps": [{"id": 0x2_0001, "name": "Yard"}]},
                ]}))
            });
            let edits = Arc::new(Mutex::new(FakeEdits {
                peers: (kind == SessionKind::MpHost).then_some(1),
                ..Default::default()
            }));
            let loaded = map.to_owned();
            let state = edits.clone();
            agent.add_game_method("edit.map", Access::Read, move |_, ctx| {
                let mut state = state.lock().unwrap();
                if state.loading {
                    state.loading = false;
                    return Err(RpcError::new(code::UNAVAILABLE, "tag index is loading"));
                }
                let checksum = state.former_checksum.take().unwrap_or(state.checksum);
                let mut session = agent_proto::sim::SessionView {
                    kind,
                    peers: state.peers,
                    people: state.people,
                    ..Default::default()
                }
                .settle();
                if kind == SessionKind::MpHost && state.peers.is_none() {
                    session.writes = false;
                    session.why = Some("multiplayer host peer count is unknown".into());
                }
                if state.external_live {
                    session.writes = false;
                    session.why = Some("external Live session".into());
                }
                Ok(
                    json!({"name":state.map.as_ref().unwrap_or(&loaded),"file":"invented.map","checksum":checksum,"epoch":fixture_epoch(ctx),
                    "scenario":SCNR,"session":session,"bsp":0}),
                )
            });
            let state = edits.clone();
            agent.add_method("edit.changes", Access::Read, move |_| {
                Ok(json!({"changes":state.lock().unwrap().journal}))
            });
            let r = rec("edit.read");
            let state = Arc::clone(&edits);
            agent.add_game_method("edit.read", Access::Read, move |params, ctx| {
                let params = r(params);
                if params["epoch"] != fixture_epoch(ctx) {
                    return Err(RpcError::new(code::INVALID_REQUEST, "map epoch changed"));
                }
                let at = params["at"].as_u64().unwrap();
                let state = state.lock().unwrap();
                let bytes = state.bytes.get(&at.to_string()).unwrap();
                assert_eq!(params["len"], (bytes.len() / 2) as u64);
                Ok(json!({"at":at, "holds_bytes":bytes}))
            });
            let r = rec("edit.get");
            let state = Arc::clone(&edits);
            agent.add_game_method("edit.get", Access::Read, move |params, ctx| {
                let params = r(params);
                if params["epoch"] != fixture_epoch(ctx) {
                    return Err(RpcError::new(code::INVALID_REQUEST, "map epoch changed"));
                }
                let state = state.lock().unwrap();
                let key = params["path"].to_string();
                let at = state.placements[&key];
                Ok(json!({"addr":format!("{at:#010x}"), "value":state.bytes[&key]}))
            });
            let r = rec("edit.revert");
            let state = Arc::clone(&edits);
            agent.add_method("edit.revert", Access::Act, move |v| {
                kind.writes()
                    .map_err(|e| RpcError::new(code::INVALID_REQUEST, e))?;
                r(v);
                let mut state = state.lock().unwrap();
                let mut dropped = Vec::new();
                let mut reverted = Vec::new();
                for field in std::mem::take(&mut state.journal).into_iter().rev() {
                    let key = field["at"].to_string();
                    let holds = state.bytes.get_mut(&key).unwrap();
                    if Some(holds.as_str()) == field["new_bytes"].as_str() {
                        *holds = field["was_bytes"].as_str().unwrap().into();
                        reverted.push(json!({"at":field["at"], "holds_bytes":holds}));
                    } else {
                        dropped.push(json!({
                            "id":field["id"], "at":field["at"], "holds_bytes":holds,
                            "why":"the game changed the field"
                        }));
                    }
                }
                Ok(json!({"reverted":reverted, "dropped":dropped}))
            });
            let r = rec("edit.batch");
            let state = Arc::clone(&edits);
            agent.add_game_method("edit.batch", Access::Act, move |params, ctx| {
                kind.writes()
                    .map_err(|e| RpcError::new(code::INVALID_REQUEST, e))?;
                let params = r(params);
                if params["epoch"] != fixture_epoch(ctx) {
                    return Err(RpcError::new(code::INVALID_REQUEST, "map epoch changed"));
                }
                let writes = params["writes"].as_array().unwrap();
                let mut state = state.lock().unwrap();
                if let Some(error) = state.batch_error.take() {
                    return Err(error);
                }
                // A map change loads the file again: the old epoch's edits are gone.
                if state.bytes_epoch.is_some_and(|epoch| epoch != fixture_epoch(ctx)) {
                    state.bytes.clear();
                    state.journal.clear();
                }
                state.bytes_epoch = Some(fixture_epoch(ctx));
                let key = |w: &Value| w.get("at").unwrap_or(&w["path"]).to_string();
                for w in writes {
                    if let Some(holds) = state.bytes.get(&key(w))
                        && w["was"].as_str() != Some(holds.as_str())
                        && w["value"].as_str() != Some(holds.as_str())
                    {
                        let at = w["at"].as_u64().or_else(|| {
                            state.placements.get(&key(w)).copied().map(u64::from)
                        });
                        return Err(RpcError {
                            code: code::MISMATCH,
                            message: "game changed the field".into(),
                            data: Some(json!({"fields":[{
                                "at":at, "path":w["path"], "was":w["was"], "holds_bytes":holds
                            }]})),
                        });
                    }
                }
                for w in writes {
                    state.bytes.insert(key(w), w["value"].as_str().unwrap().into());
                    if let Some(at) = w["at"].as_u64() {
                        state.journal.push(json!({
                            "id":1, "at":at, "addr":format!("{at:#010x}"), "holds":w["value"],
                            "new_bytes":w["value"], "was_bytes":w["was"],
                            "path":"fixture field", "stale":false
                        }));
                    }
                }
                let mut reply = json!({"id":1,"applied":writes.len(),"changes":writes});
                if let Some(moves) = params["moves"].as_array() {
                    // Each moved block lands in a place of its own.
                    reply["moves"] = json!(moves.iter().enumerate().map(|(i, m)| json!({
                        "root": m["root"], "count": m["count"],
                        "address": 0xe200_0000u32 + 0x1000 * i as u32,
                    })).collect::<Vec<_>>());
                }
                if let Some(release) = state.release_batch_reply.take() {
                    let held = reply.clone();
                    ctx.defer(600, Box::new(move |_| {
                        release.load(Ordering::Acquire).then(|| Ok(held.clone()))
                    }));
                }
                Ok(reply)
            });
            let r = rec("sim.state.set");
            let state = Arc::clone(&edits);
            agent.add_game_method(agent_proto::sim::method::STATE_SET, Access::Act, move |v, ctx| {
                state.lock().unwrap().teleport_map_ticks = ctx.at.map_ticks;
                // The game's own refusal (boot's sim glue).
                kind.writes()
                    .map_err(|m| RpcError::new(code::INVALID_REQUEST, m))?;
                r(v);
                Ok(json!({"wrote": ["pos"]}))
            });
            let bsp = Arc::new(AtomicU32::new(0));
            let reload_bsp = Arc::clone(&bsp);
            let state = Arc::clone(&edits);
            let r = rec(agent_proto::sim::method::MAP_RELOAD);
            agent.add_game_method(agent_proto::sim::method::MAP_RELOAD, Access::Act, move |v, ctx| {
                let params = r(v);
                let file = params["file"].as_str().unwrap();
                let map = scenario_edit::MapSource::file(file).open().unwrap();
                let checksum = map.header().checksum;
                let mut state = state.lock().unwrap();
                state.former_checksum = Some(state.checksum);
                state.map = Some(map.header().name.clone());
                state.loading = true;
                state.checksum = checksum;
                state.journal.clear();
                reload_bsp.fetch_add(1, Ordering::Relaxed);
                let reply = json!({"queued": true, "map": state.map, "file": file, "checksum": checksum});
                if state.hold_reload_reply {
                    ctx.defer(300, Box::new(|_| None));
                }
                Ok(reply)
            });
            let r = rec(agent_proto::editor::method::FOCUS);
            agent.add_method(agent_proto::editor::method::FOCUS, Access::Act, move |params| {
                r(params);
                Ok(json!({}))
            });
            let server = Server::listen(&path, agent.clone()).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let (s, a) = (Arc::clone(&stop), agent.clone());
            let map = map.to_owned();
            let moved = Arc::new(AtomicBool::new(false));
            let game_moved = Arc::clone(&moved);
            let boundary = Arc::new(Mutex::new(()));
            let game_boundary = Arc::clone(&boundary);
            let game_bsp = Arc::clone(&bsp);
            let world_edits = Arc::clone(&edits);
            let query = Arc::new(AtomicBool::new(false));
            let world_query = Arc::clone(&query);
            let thread = thread::spawn(move || {
                let mut w = World {
                    map,
                    tick: 100,
                    edits: world_edits,
                    moved: game_moved,
                    bsp: game_bsp,
                    query: world_query,
                };
                while !s.load(Ordering::Relaxed) {
                    let boundary = game_boundary.lock().unwrap();
                    w.tick += 1;
                    a.on_tick(&mut w);
                    a.between_slices(&mut w, 0);
                    drop(boundary);
                    thread::sleep(Duration::from_millis(5));
                }
            });
            Game {
                kind,
                edits,
                path,
                agent,
                _server: server,
                boundary,
                bsp,
                stop,
                moved,
                thread: Some(thread),
                query,
                calls,
                load,
                reloads,
            }
        }

        /// What the game answers the next `rules.reload`s with: its result,
        /// or why it refuses. It takes each in place until told otherwise.
        pub(crate) fn reloads(&self, answer: Result<Value, &str>) {
            *self.reloads.lock().unwrap() = answer.map_err(str::to_owned);
        }

        /// Let `world.query` answer, with no objects: for a page that reads the
        /// game's players by it (the Engine Session page). Off, a query trips
        /// the guard that the World reads the live mirror instead.
        pub(crate) fn allow_world_query(&self) {
            self.query.store(true, Ordering::Relaxed);
        }

        /// The game is inside a map load at `stage` (`None`: none runs), as
        /// the real game's `render_bridge::load_progress` says. Hold
        /// [`Game::boundary`] too for a load's thread that answers nothing.
        pub(crate) fn loading(&self, stage: Option<&str>) {
            *self.load.lock().unwrap() = stage.map(|stage| agent_proto::LoadState {
                stage: stage.to_owned(),
                fraction: 0.45,
                elapsed_ms: 1200,
            });
        }

        /// Register presentation on this game before the editor asks for its methods.
        pub(crate) fn presentation(&self, window: bool) {
            use agent_proto::editor::{LinkParams, MarksParams, method};

            let calls = self.calls.clone();
            let edits = self.edits.clone();
            self.agent.add_method(method::LINK, Access::Read, move |params| {
                let link: LinkParams = serde_json::from_value(params.clone()).unwrap();
                calls.lock().unwrap().push((method::LINK.into(), params));
                if let Some(why) = edits.lock().unwrap().indicator_failure {
                    return Err(RpcError::new(code::UNAVAILABLE, why));
                }
                let shown = window && link.clear != Some(true);
                Ok(json!({"shown":shown, "expires_ms":if shown { 3000 } else { 0 },
                    "why":(!window).then_some("this host has no window")}))
            });
            let calls = self.calls.clone();
            let edits = self.edits.clone();
            self.agent.add_method(method::MARKS, Access::Read, move |params| {
                let marks: MarksParams = serde_json::from_value(params.clone()).unwrap();
                calls.lock().unwrap().push((method::MARKS.into(), params));
                if let Some(reply) = edits.lock().unwrap().mark_replies.pop_front() {
                    return reply;
                }
                Ok(json!({"held":marks.marks.len(), "drawn":window && !marks.marks.is_empty(),
                    "why":(!window).then_some("this host has no window"), "refused":[]}))
            });
        }

        /// A scene source with these views, as the native renderer's scene
        /// glue registers one. Call before pairing: the subscription
        /// negotiates the `camera` layer.
        pub(crate) fn scene(&self, views: Vec<live::View>) {
            self.edits.lock().unwrap().views = views;
            let edits = Arc::clone(&self.edits);
            self.agent
                .set_camera_source(Arc::new(move |out: &mut Vec<live::View>| {
                    out.extend(edits.lock().unwrap().views.iter().cloned());
                    Ok::<(), String>(())
                }));
        }

        pub(crate) fn calls(&self, name: &str) -> Vec<Value> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
                .collect()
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

    /// Runs the editor's frames until `done` holds (or fails after 25 s; a call to a game that
    /// stopped answering times out after 10).
    pub(crate) fn until(
        play: &mut Play,
        app: &mut App,
        what: &str,
        mut done: impl FnMut(&Play, &App) -> bool,
    ) {
        let end = Instant::now() + Duration::from_secs(25);
        while Instant::now() < end {
            play.update(app);
            if done(play, app) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!(
            "timed out waiting for {what}; log: {:?}",
            app.log().iter().map(|l| &l.status).collect::<Vec<_>>()
        );
    }

    /// Advance just the presentation clock. The ordered control reply proves that
    /// every replacement issued at this instant has reached the fake game.
    pub(crate) fn presence_at(play: &mut Play, app: &mut App, now: timeline::host_clock::Instant) {
        use crate::play::link::{Event, Purpose};

        play.update_presence(app, now);
        play.call(agent_proto::method::STATUS, Value::Null, Purpose::Other);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            let event = play.link.as_ref().unwrap().next(wait)
                .expect("the fake game's ordered control reply");
            if matches!(&event, Event::Answer { purpose: Purpose::Other, method, result: Ok(_) }
                if method == agent_proto::method::STATUS)
            {
                break;
            }
            play.on_event(app, event);
        }
        play.publish(app);
    }

    pub(crate) fn batch_pending(play: &Play) -> bool {
        play.edits.sent.is_some()
    }

    /// The game stopped answering: the link is reconnecting, as the window
    /// shows it before the game is back or given up on.
    pub(crate) fn lose_link(play: &mut Play, app: &mut App) {
        play.on_event(app, crate::play::link::Event::Lost("the game stopped answering".into()));
        play.publish(app);
    }

    pub(crate) fn pair_for_view(play: &mut Play, app: &mut App, game: &Game) {
        play.pair(app, agent_proto::Endpoint::Unix(game.path.clone()));
        until(play, app, "the loaded map and its journal", |p, a| {
            p.edits.journal_ready && p.edit_refusal(a).is_none()
        });
    }

    /// The open map's game at rest, Studio's own, paired to `play` as the
    /// World's game: it answers `render.view`, so its picture is drawn from
    /// the editor camera's pose (`Play::drive_camera`, `Sync::drawn`) and
    /// the World edits over it (docs/apps/studio/frame.md, "One World").
    /// It reports the open map's checksum when Studio checks its tag index.
    pub(crate) fn own_at_rest(play: &mut Play, app: &mut App, tag: &str) -> Game {
        let map = app.session.map_name().expect("an open map").to_owned();
        let checksum = app.session.source_checksum().expect("the open map's checksum");
        let game = Game::start(tag, &map, SessionKind::Local);
        game.edits.lock().unwrap().checksum = checksum;
        game.agent.add_method("render.view", Access::Act, |_| Ok(json!({})));
        pair_for_view(play, app, &game);
        play.child_endpoint = Some(agent_proto::Endpoint::Unix(game.path.clone()));
        play.own_game = Some((map, true));
        app.pairing.held = true;
        app.frame.world.asked = crate::app::world::Source::Game;
        until(play, app, "the editor camera's pose sent", |_, a| a.pairing.view.drawn().is_some());
        game
    }
}
