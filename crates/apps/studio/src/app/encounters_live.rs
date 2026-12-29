//! The Encounters editor's live view of the paired game's AI
//! (docs/apps/studio/encounters.md, "Live AI"): what each actor is doing,
//! what it is looking at and where it stands, read from the game's agent
//! socket twice a second on a thread of its own, so the window never waits
//! on the game. The calls are `world.ai` and `world.query`
//! (docs/extensions/agent/agent-api-world.md); nothing is written to the
//! game.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client, Endpoint};
use serde_json::{Value, json};

use scenario_edit::geometry::Vec3;

/// How often the game is read.
pub const POLL: Duration = Duration::from_millis(500);
/// Failed reads in a row before the view stops.
const GIVE_UP: u32 = 6;

/// One actor as the game last reported it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveActor {
    /// The salted AI datum, 8 hex digits.
    pub datum: String,
    /// Its unit's object id (`actor.xxxxxxxx`).
    pub unit: Option<String>,
    /// The scenario squad index.
    pub squad: Option<usize>,
    pub team: Option<i64>,
    pub behavior: Option<String>,
    pub combat_status: Option<i64>,
    pub position: Option<Vec3>,
    /// The object its attention is on, 8 hex digits.
    pub focus: Option<String>,
    pub focus_position: Option<Vec3>,
    pub sector: Option<i64>,
}

/// The last read.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// The game boundary it was read at (`world.ai`'s `at`).
    pub at: Value,
    pub actors: Vec<LiveActor>,
    /// `world.ai`'s `globals`: whether AI runs at all.
    pub globals: Value,
    pub error: Option<String>,
    pub when: Option<Instant>,
}

/// The live view: on or off, its thread and what it last read.
#[derive(Default)]
pub struct Live {
    shared: Arc<Mutex<Snapshot>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Live {
    /// Whether the poll thread runs.
    pub fn is_on(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Start reading the game at `endpoint` (again, if it was on).
    pub fn start(&mut self, endpoint: Endpoint) {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = stop.clone();
        // A fresh snapshot: a thread still ending writes to its own.
        self.shared = Arc::new(Mutex::new(Snapshot::default()));
        let shared = self.shared.clone();
        self.thread = Some(std::thread::spawn(move || run(endpoint, shared, stop)));
    }

    /// Stop reading; the last read stays, its error cleared.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread = None;
        self.shared.lock().expect("live snapshot").error = None;
    }

    /// Whether the view has something to show: it is on, or it stopped
    /// on an error.
    pub fn is_shown(&self) -> bool {
        self.is_on() || (self.thread.is_some() && self.shared.lock().expect("live snapshot").error.is_some())
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared.lock().expect("live snapshot").clone()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(endpoint: Endpoint, shared: Arc<Mutex<Snapshot>>, stop: Arc<AtomicBool>) {
    let mut client: Option<Client> = None;
    let mut failures = 0;
    while !stop.load(Ordering::Relaxed) {
        let read = (|| -> Result<Snapshot, String> {
            if client.is_none() {
                let c = Client::connect_with_timeout(&endpoint, Some(Duration::from_secs(2)))
                    .map_err(|e| format!("connecting to {endpoint}: {e}"))?;
                c.set_timeout(Some(Duration::from_secs(5))).map_err(|e| e.to_string())?;
                client = Some(c);
            }
            let c = client.as_mut().expect("connected");
            let mut call = |method: &str, params: Value| {
                c.call(method, params).map_err(|e| match e {
                    CallError::Rpc(e) => format!("{method}: {}", e.message),
                    e => format!("{method}: {e}"),
                })
            };
            let ai = call("world.ai", json!({}))?;
            let actors = call("world.query", json!({"kind": ["actor"], "fields": ["pos"], "limit": 500}))?;
            let players = call("world.query", json!({"kind": ["player"], "fields": ["pos", "unit"], "limit": 16}))?;
            Ok(join(&ai, &[&actors, &players]))
        })();
        match read {
            Ok(mut s) => {
                failures = 0;
                s.when = Some(Instant::now());
                *shared.lock().expect("live snapshot") = s;
            }
            Err(e) => {
                client = None;
                failures += 1;
                let mut s = shared.lock().expect("live snapshot");
                s.error = Some(e);
                if failures >= GIVE_UP {
                    return;
                }
            }
        }
        std::thread::sleep(POLL);
    }
}

/// The 8 hex digits of an object id or handle (`actor.e1230042`,
/// `0xe1230042`, `e1230042`), lower case.
pub fn datum_of(id: &str) -> Option<String> {
    let hex = id.rsplit(['.', 'x']).next()?;
    (hex.len() == 8 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| hex.to_ascii_lowercase())
}

fn vec3(v: &Value) -> Option<Vec3> {
    let a = v.as_array()?;
    if a.len() < 3 {
        return None;
    }
    Some([a[0].as_f64()? as f32, a[1].as_f64()? as f32, a[2].as_f64()? as f32])
}

fn object_pos(o: &Value) -> Option<Vec3> {
    vec3(&o["pos"]).or_else(|| {
        let p = &o["pos"];
        Some([p["x"].as_f64()? as f32, p["y"].as_f64()? as f32, p["z"].as_f64()? as f32])
    })
}

/// `world.ai`'s actors with their positions and their focus's from
/// `world.query`'s pages.
pub fn join(ai: &Value, pages: &[&Value]) -> Snapshot {
    let mut at = std::collections::HashMap::new();
    for page in pages {
        for o in page["objects"].as_array().into_iter().flatten() {
            let Some(pos) = object_pos(o) else { continue };
            for id in [&o["id"], &o["unit"]] {
                if let Some(d) = id.as_str().and_then(datum_of) {
                    at.insert(d, pos);
                }
            }
        }
    }
    let actors = ai["actors"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let unit = a["unit"].as_str().map(str::to_owned);
            let focus = a["focus_object"].as_str().map(str::to_owned);
            LiveActor {
                datum: a["datum"].as_str().unwrap_or_default().to_owned(),
                position: unit.as_deref().and_then(datum_of).and_then(|d| at.get(&d).copied()),
                focus_position: focus.as_deref().and_then(datum_of).and_then(|d| at.get(&d).copied()),
                unit,
                focus,
                squad: a["squad"].as_u64().map(|s| s as usize),
                team: a["team"].as_i64(),
                behavior: a["behavior_name"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| a["behavior"].as_u64().map(|b| format!("behaviour {b}"))),
                combat_status: a["combat_status"].as_i64(),
                sector: a["sector"].as_i64(),
            }
        })
        .collect();
    Snapshot { at: ai["at"].clone(), actors, globals: ai["globals"].clone(), error: None, when: None }
}

/// Why there is no game to read.
#[cfg(feature = "native")]
const NO_GAME: &str = "pair ick with a game first (Play, or game.connect)";
#[cfg(not(feature = "native"))]
const NO_GAME: &str = "Not in the browser: a page cannot reach a game that runs";

/// The paired game's socket, from what the window published.
pub fn paired_endpoint(published: Option<&Value>) -> Result<Endpoint, String> {
    let s = published.ok_or(NO_GAME)?;
    if s["state"] != "connected" {
        return Err("not paired with a game (Play, or game.list and game.connect)".into());
    }
    let socket = s["socket"].as_str().ok_or("the pairing has no socket")?;
    Endpoint::parse(socket).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datums_come_from_ids_and_handles() {
        assert_eq!(datum_of("actor.E1230042").as_deref(), Some("e1230042"));
        assert_eq!(datum_of("0xe1230042").as_deref(), Some("e1230042"));
        assert_eq!(datum_of("e1230042").as_deref(), Some("e1230042"));
        assert_eq!(datum_of("player.0"), None);
    }

    #[test]
    fn actors_get_their_place_and_their_focus_s() {
        let ai = json!({"at": {"tick": 9}, "globals": {"on": true, "initialised": true}, "actors": [
            {"datum": "00010002", "unit": "actor.e0000001", "squad": 3, "team": 3, "behavior": 17,
             "behavior_name": "fight", "combat_status": 4, "focus_object": "e0000009", "sector": 12},
            {"datum": "00020002", "unit": null, "squad": null, "behavior": 5, "focus_object": null}
        ]});
        let actors = json!({"objects": [{"id": "actor.e0000001", "kind": "actor", "pos": [1.0, 2.0, 3.0]}]});
        let players = json!({"objects": [{"id": "player.0", "kind": "player", "pos": [4.0, 5.0, 6.0], "unit": "0xe0000009"}]});
        let s = join(&ai, &[&actors, &players]);
        assert_eq!(s.at["tick"], 9);
        let a = &s.actors[0];
        assert_eq!((a.squad, a.position, a.focus_position), (Some(3), Some([1.0, 2.0, 3.0]), Some([4.0, 5.0, 6.0])));
        assert_eq!(a.behavior.as_deref(), Some("fight"));
        let b = &s.actors[1];
        assert_eq!((b.position, b.squad, b.behavior.as_deref()), (None, None, Some("behaviour 5")));
    }

    #[test]
    fn no_pairing_is_said() {
        assert!(paired_endpoint(None).is_err());
        assert!(paired_endpoint(Some(&json!({"state": "starting"}))).is_err());
    }
}
