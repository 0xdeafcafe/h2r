//! A campaign level run by the simulation alone
//! (docs/apps/studio/playtest.md, "A campaign level with no picture"):
//! `h2 serve --campaign-light`, with no window, no drawing and no sound, in a
//! process of Studio's own beside the game in the World.
//!
//! Its state is looked at only when somebody asks, once or for as long as the
//! World shows its level: a `live.snapshot`, which the renderer's process
//! draws ([`super::bodies`]). The calls are the port session's side of
//! docs/engine/sim-bridge/sim-render-split.md. An `h2` or a game without them
//! is refused in the words of [`crate::app::sim_work::Lack`].
//!
//! Squads, objects and shots are put into it over the same line, through the
//! calls every game has ([`Set`]). A match of a playtest answers on a
//! [`Line`] too.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client, Endpoint, method};
use serde::Deserialize;
use serde_json::{Value, json};

use ::level_view::wire::{BODIES_OVER, Body};
use agent_proto::sim::{AI_PLACE_MAX, AiPlaceParams, SpawnParams, SquadRef};

use super::bodies::{self, NONE, bodies};
use super::launch::{self, OwnedChild};
use crate::App;
use crate::app::sim_work::Lack;

const SNAPSHOT: &str = "live.snapshot";
const PACE: &str = "match.pace";
/// How often it is asked how far it is.
const EVERY: Duration = Duration::from_secs(1);
/// How long one answer may take: a level loads between two of them.
const ANSWER: Duration = Duration::from_secs(60);
/// Ticks of the game to a second of its clock.
const HZ: f64 = 30.0;
/// How long after a look the next one is asked for, while it is followed.
const REST: Duration = Duration::from_millis(50);
/// How long the World may not have been on screen before nothing more is
/// asked for.
const AWAY: Duration = Duration::from_secs(1);
/// How long a shot may be on its way, ticks.
const FLIES: u64 = 90;

type V3 = [f32; 3];

/// The paces offered, as the game takes them and in words.
pub const PACES: [(&str, &str); 5] =
    [("realtime", "Real time"), ("x2", "2 times"), ("x4", "4 times"), ("x8", "8 times"), ("unpaced", "As fast as it goes")];

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// The open level, or the one named.
    Start(Option<String>),
    Pace(String),
    /// One look at where everything is.
    Look,
    /// Looks one after another while the World shows the level, or no more.
    Follow(bool),
    /// Something set up in it, then a look.
    Set(Set),
    /// Has the squads of the level named.
    Squads,
    /// Puts the last look away.
    Forget,
    Stop,
}

/// What can be set up in a level that runs with no picture.
#[derive(Clone, Debug, PartialEq)]
pub enum Set {
    /// `count` of a squad's characters round `at`, for `team` or the squad's
    /// own. Two squads of two teams near each other fight.
    Squad { squad: String, count: u16, at: V3, team: Option<u16> },
    /// An object made at `at` and let go.
    Object { tag: String, at: V3, yaw: Option<f64> },
    /// A shot from one place to another at a character or a vehicle.
    Shot { projectile: String, target: u32, from: V3, to: V3 },
}

impl Set {
    fn call(&self) -> (&'static str, Value) {
        let wide = |v: V3| v.map(f64::from);
        match self {
            Set::Squad { squad, count, at, team } => {
                let squad = squad.parse().map_or_else(|_| SquadRef::Name(squad.clone()), SquadRef::Index);
                let params = AiPlaceParams { squad, count: (*count).clamp(1, AI_PLACE_MAX), pos: wide(*at), spread: None, team: *team };
                (agent_proto::sim::method::AI_PLACE, json!(params))
            }
            Set::Object { tag, at, yaw } => {
                (agent_proto::sim::method::SPAWN, json!(SpawnParams { tag: tag.clone(), pos: wide(*at), yaw: *yaw }))
            }
            Set::Shot { projectile, target, from, to } => {
                let hit = agent_proto::probe::Hit {
                    projectile: projectile.clone(),
                    target: format!("{target:08x}"),
                    node: None,
                    shield: None,
                    from: *from,
                    to: *to,
                    ticks: FLIES,
                };
                (agent_proto::probe::method::HIT, json!(hit))
            }
        }
    }
}

/// A squad of the level that runs.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Squad {
    pub index: u64,
    pub name: String,
    pub character: Option<String>,
    /// The team it is on by itself.
    pub team: u64,
    /// Those of it that are alive.
    pub actors: u64,
}

impl Squad {
    fn read(v: &Value) -> Option<Squad> {
        let character = v["character_name"].as_str().map(|n| n.rsplit(['\\', '/']).next().unwrap_or(n).to_owned());
        Some(Squad {
            index: v["index"].as_u64()?,
            name: v["name"].as_str().unwrap_or_default().to_owned(),
            character,
            team: v["team"].as_u64().unwrap_or(0),
            actors: v["actors"].as_u64().unwrap_or(0),
        })
    }
}

/// Something alive or lying about at the tick that was looked at.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub id: u32,
    /// The type table's order: 0 is a character, 1 a vehicle.
    pub kind: u8,
    pub team: Option<i16>,
    pub player: bool,
    /// The middle of the sphere round it, and how far that reaches.
    pub at: V3,
    pub round: f32,
    /// The way a character or a vehicle's driver aims.
    pub aim: Option<V3>,
    /// Where the joints of its pose are.
    pub joints: Vec<V3>,
}

impl Thing {
    /// A character or a vehicle.
    pub fn is_unit(&self) -> bool {
        self.kind <= 1
    }
}

/// One look.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub tick: u32,
    pub map: Option<String>,
    pub things: Vec<Thing>,
    /// What of them the renderer draws, with its own model.
    pub bodies: Vec<Body>,
    pub players: usize,
    /// Things with more joints than a look carries.
    pub clipped: u64,
    /// Which look of its run it is, and how long after the one before it
    /// came: things take as long to get here.
    pub count: u64,
    pub over: Duration,
}

#[derive(Deserialize)]
struct WireUnit {
    #[serde(default)]
    player: Option<u32>,
    #[serde(default)]
    team: Option<i16>,
    #[serde(default)]
    weapon: Option<u32>,
    #[serde(default)]
    aim: V3,
}

#[derive(Deserialize)]
struct WirePlace {
    position: V3,
    forward: V3,
    up: V3,
    scale: f32,
}

fn none() -> u32 {
    NONE
}

#[derive(Deserialize)]
struct WireThing {
    id: u32,
    kind: u8,
    #[serde(default = "none")]
    tag: u32,
    #[serde(default = "none")]
    parent: u32,
    #[serde(default)]
    transform: Option<WirePlace>,
    sphere: [f32; 4],
    /// Scale, forward, left, up and place of each.
    #[serde(default)]
    nodes: Vec<[f32; 13]>,
    #[serde(default)]
    unit: Option<WireUnit>,
}

#[derive(Deserialize)]
struct WireLook {
    tick: u32,
    #[serde(default)]
    map: Option<String>,
    objects: Vec<WireThing>,
    #[serde(default)]
    players: Vec<Value>,
    #[serde(default)]
    clipped_nodes: u64,
}

impl Look {
    fn read(v: Value) -> Result<Look, String> {
        let wire: WireLook = serde_json::from_value(v).map_err(|e| format!("the look can't be read: {e}"))?;
        let drawn = wire.objects.iter().filter_map(|o| {
            let at = o.transform.as_ref().map(|t| bodies::matrix(t.position, t.forward, t.up, t.scale));
            Some(bodies::Thing {
                id: o.id,
                kind: o.kind,
                tag: o.tag,
                parent: o.parent,
                at: at.or(o.nodes.first().copied())?,
                nodes: o.nodes.clone(),
                weapon: o.unit.as_ref().and_then(|u| u.weapon),
            })
        });
        let drawn = bodies(drawn.collect());
        let things = wire.objects.into_iter().map(|o| Thing {
            id: o.id,
            kind: o.kind,
            team: o.unit.as_ref().and_then(|u| u.team).filter(|t| *t >= 0),
            player: o.unit.as_ref().and_then(|u| u.player).is_some_and(|p| p != NONE),
            at: [o.sphere[0], o.sphere[1], o.sphere[2]],
            round: o.sphere[3],
            aim: o.unit.map(|u| u.aim).filter(|a| *a != [0.0; 3]),
            joints: o.nodes.iter().map(|n| [n[10], n[11], n[12]]).collect(),
        });
        Ok(Look {
            tick: wire.tick,
            map: wire.map,
            things: things.collect(),
            bodies: drawn,
            players: wire.players.len(),
            clipped: wire.clipped_nodes,
            count: 0,
            over: Duration::ZERO,
        })
    }
}

/// What the process said last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    /// It answers: the level is up or on its way.
    pub answers: bool,
    pub map: Option<String>,
    pub tick: Option<u64>,
    /// Times real time over the last while, once measured.
    pub speed: Option<f64>,
    /// The pace it was last given.
    pub pace: Option<String>,
    /// Why the last thing that was asked was not done.
    pub refused: Option<String>,
    pub ended: Option<String>,
    /// The squads of the level, once they were asked for.
    pub squads: Vec<Squad>,
    /// What came of the last thing that was set up in it.
    pub came: Option<Value>,
    look: Option<Look>,
    /// Looks that were answered, whatever with.
    answered: u64,
    /// What was refused last is a look.
    by_look: bool,
    /// Its calls: `None` until it named them.
    calls: Option<Vec<String>>,
}

impl Said {
    /// What it lacks for `call`, once it has named its calls.
    fn lacks(&self, call: &str) -> Option<Lack> {
        let calls = self.calls.as_ref()?;
        let lack = match call {
            PACE => Lack::Pace,
            SNAPSHOT => Lack::Snapshots,
            _ => Lack::Setup,
        };
        (!calls.iter().any(|c| c == call)).then_some(lack)
    }

    fn told(&mut self, status: &Value, last: &mut Option<(u64, Instant)>, now: Instant) {
        let at = &status["at"];
        self.answers = true;
        self.map = at["map"].as_str().map(str::to_owned).or(self.map.take());
        self.tick = at["tick"].as_u64();
        // A tick that went back is another start of the level.
        let was = last.take().filter(|(was, _)| self.tick.is_some_and(|t| t >= *was));
        self.speed = was.and_then(|(was, at)| {
            let took = now.saturating_duration_since(at).as_secs_f64();
            (took > 0.0).then(|| (self.tick.unwrap_or(was) - was) as f64 / HZ / took)
        });
        *last = self.tick.map(|t| (t, now));
    }
}

enum Ask {
    Pace(String),
    Look,
    Squads,
    Set(Set),
}

impl Ask {
    fn call(&self) -> (&'static str, Value) {
        match self {
            Ask::Pace(pace) => (PACE, json!({"pace": pace})),
            Ask::Look => (SNAPSHOT, json!({})),
            Ask::Squads => (agent_proto::sim::method::AI_SQUADS, json!({})),
            Ask::Set(set) => set.call(),
        }
    }
}

/// A game with no picture that answers on a socket, and the thread that
/// talks to it. Dropping it ends the thread.
pub struct Line {
    asks: Sender<Ask>,
    said: Arc<Mutex<Said>>,
}

impl Line {
    pub fn open(endpoint: Endpoint, name: &str) -> Result<Line, String> {
        let said = Arc::new(Mutex::new(Said::default()));
        let (asks, asked) = channel();
        let shared = Arc::clone(&said);
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                if let Some(ended) = talk(&endpoint, &shared, &asked) {
                    held(&shared).ended = Some(ended);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Line { asks, said })
    }

    pub fn said(&self) -> Said {
        Said { look: None, ..held(&self.said).clone() }
    }

    pub fn pace(&self, pace: &str) -> Result<(), String> {
        self.ask(Ask::Pace(pace.to_owned()))
    }

    fn ask(&self, ask: Ask) -> Result<(), String> {
        let lack = held(&self.said).lacks(ask.call().0);
        if let Some(lack) = lack {
            return Err(lack.says().to_owned());
        }
        self.asks.send(ask).map_err(|_| "it has ended".to_owned())
    }
}

/// The process ends before its files go: the fields drop in this order.
struct Running {
    level: String,
    child: OwnedChild,
    _files: tempfile::TempDir,
    log: PathBuf,
    line: Line,
    /// Looks that were asked for.
    asked: u64,
}

/// The level that runs apart, if one does, and the last look at it.
#[derive(Default)]
pub struct Apart {
    running: Option<Running>,
    /// Why the last one is over.
    over: Option<String>,
    pub look: Option<Look>,
    /// Looks are asked for one after another.
    pub follows: bool,
    looks: u64,
    looked: Option<Instant>,
}

fn held(said: &Mutex<Said>) -> MutexGuard<'_, Said> {
    said.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Why it ended, out of its log: what an `h2` without the switch says of it
/// is not for the user.
fn why(log: &str) -> String {
    let unknown = |l: &str| l.contains("--campaign-light") && l.to_ascii_lowercase().contains("unknown");
    if log.lines().any(unknown) {
        return Lack::LightStart.says().to_owned();
    }
    log.lines().rev().map(str::trim).find(|l| !l.is_empty()).map_or_else(|| "It ended and said nothing".to_owned(), str::to_owned)
}

/// The arguments of `h2`.
fn arguments(disc: &Path, level: &str, socket: &Path, data: &Path) -> Vec<std::ffi::OsString> {
    let words: [&std::ffi::OsStr; 8] =
        ["serve".as_ref(), disc.as_ref(), "--campaign-light".as_ref(), level.as_ref(), "--socket".as_ref(), socket.as_ref(), "--data".as_ref(), data.as_ref()];
    words.map(Into::into).into()
}

/// A data folder of its own, so that the player's saves and the caches of the
/// game in the World are not written by two at once. What both only read is
/// linked, as `h2 sim` does for its matches.
fn data_of(shared: &Path, own: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(own)?;
    for name in ["bots", "tags", "campaigns"] {
        let (from, link) = (shared.join(name), own.join(name));
        if from.is_dir() && link.symlink_metadata().is_err() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&from, &link)?;
        }
    }
    Ok(())
}

impl Running {
    fn start(app: &App, level: &str) -> Result<Running, String> {
        let h2 = launch::find_h2(None).ok_or("no h2 binary: build it beside ick, or install it")?;
        let disc = app.play_disc().ok_or("it needs the disc: open its image or its extracted maps folder")?;
        let pid = std::process::id();
        let files = tempfile::Builder::new()
            .prefix(&format!("h2studio-apart-{pid}-"))
            .tempdir()
            .map_err(|e| format!("a folder for its files: {e}"))?;
        let data = files.path().join("data");
        data_of(&app.data_root(), &data).map_err(|e| format!("{}: {e}", data.display()))?;
        // Not beside the games' sockets, which are offered for pairing.
        let sockets = agent_proto::cache_dir().join("apart");
        std::fs::create_dir_all(&sockets).map_err(|e| format!("{}: {e}", sockets.display()))?;
        let socket = sockets.join(format!("{pid}.sock"));
        let _ = std::fs::remove_file(&socket);
        let log = files.path().join("log.txt");
        let out = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let mut cmd = std::process::Command::new(super::running_copy::of(&h2).map_err(|e| e.to_string())?);
        cmd.args(arguments(&disc, level, &socket, &data)).stdin(std::process::Stdio::null()).stdout(out).stderr(err);
        // It refuses to start beside these.
        for name in ["H2_SIM", "H2_LEVEL", "H2_HOST_MODULE", "H2_BOOT_GFX", "H2_MAP_DIR"] {
            cmd.env_remove(name);
        }
        super::room::politely(&mut cmd);
        let child = cmd.spawn().map_err(|e| format!("starting {}: {e}", h2.display()))?.into();
        let line = Line::open(Endpoint::Unix(socket), "h2studio-apart")?;
        Ok(Running { level: level.to_owned(), child, _files: files, log, line, asked: 0 })
    }
}

/// The connection's thread: `None` once nobody holds the other end.
fn talk(endpoint: &Endpoint, said: &Mutex<Said>, asked: &Receiver<Ask>) -> Option<String> {
    let mut early = Vec::new();
    let mut client = loop {
        match asked.recv_timeout(EVERY / 2) {
            Ok(ask) => early.push(ask),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if let Ok(client) = Client::connect_to(endpoint) {
            break client;
        }
    };
    let _ = client.set_timeout(Some(ANSWER));
    let mut call = |name: &str, params: Value| client.call(name, params);
    let calls = call(method::METHODS, Value::Null).ok().and_then(|v| serde_json::from_value(v).ok());
    held(said).calls = calls;
    let mut last = None;
    for ask in early {
        if let Err(over) = answer(ask, said, &mut call) {
            return Some(over);
        }
    }
    loop {
        match asked.recv_timeout(EVERY) {
            Ok(ask) => {
                if let Err(over) = answer(ask, said, &mut call) {
                    return Some(over);
                }
            }
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => match call(method::STATUS, Value::Null) {
                Ok(v) => held(said).told(&v, &mut last, Instant::now()),
                Err(CallError::Rpc(e)) => held(said).refused = Some(e.message),
                Err(e) => return Some(e.to_string()),
            },
        }
    }
}

/// Makes the call `ask` is, unless the game has no such call. An error is the
/// connection's end.
fn answer(ask: Ask, said: &Mutex<Said>, call: &mut impl FnMut(&str, Value) -> Result<Value, CallError>) -> Result<(), String> {
    let (name, params) = ask.call();
    let looks = u64::from(matches!(ask, Ask::Look));
    let lacks = held(said).lacks(name);
    if let Some(lack) = lacks {
        let mut said = held(said);
        said.refused = Some(lack.says().to_owned());
        said.answered += looks;
        said.by_look = looks > 0;
        return Ok(());
    }
    // Not under the lock: a level that loads answers when it is up.
    let got = call(name, params);
    let mut said = held(said);
    said.answered += looks;
    // A look that comes after something that was refused leaves its reason.
    if looks == 0 || said.by_look {
        said.refused = None;
    }
    said.by_look = looks > 0 && got.is_err();
    match (ask, got) {
        (_, Err(CallError::Rpc(e))) => said.refused = Some(e.message),
        (_, Err(e)) => return Err(e.to_string()),
        (Ask::Pace(pace), Ok(v)) => said.pace = Some(v["pace"].as_str().map_or(pace, str::to_owned)),
        (Ask::Look, Ok(v)) => match Look::read(v) {
            Ok(look) => said.look = Some(look),
            Err(why) => said.refused = Some(why),
        },
        (Ask::Squads, Ok(v)) => {
            said.squads = v["squads"].as_array().into_iter().flatten().filter_map(Squad::read).collect();
        }
        (Ask::Set(_), Ok(v)) => said.came = Some(v),
    }
    Ok(())
}

impl Apart {
    pub fn runs(&self) -> bool {
        self.running.is_some()
    }

    /// The level that runs.
    pub fn level(&self) -> Option<&str> {
        self.running.as_ref().map(|r| r.level.as_str())
    }

    /// The process, for what it holds.
    pub fn pid(&self) -> Option<u32> {
        self.running.as_ref().map(|r| r.child.id())
    }

    pub fn said(&self) -> Said {
        self.running.as_ref().map(|r| r.line.said()).unwrap_or_default()
    }

    /// Why nothing runs any more, after one ended by itself.
    pub fn over(&self) -> Option<&str> {
        self.over.as_deref()
    }

    /// The last look, over the level it is of.
    pub fn look_at(&self, loaded: Option<&str>) -> Option<&Look> {
        let level = self.look.as_ref()?.map.as_deref().or(self.level())?;
        self.look.as_ref().filter(|_| loaded.is_some_and(|l| l.eq_ignore_ascii_case(level)))
    }

    /// Takes what the process said since the last time.
    pub fn poll(&mut self) {
        let Some(r) = &mut self.running else { return };
        let (look, ended) = {
            let mut said = held(&r.line.said);
            (said.look.take(), said.ended.clone())
        };
        if let Some(look) = look {
            self.take(look, Instant::now());
        }
        let Some(r) = &mut self.running else { return };
        if matches!(r.child.try_wait(), Ok(None)) && ended.is_none() {
            return;
        }
        self.over = Some(why(&std::fs::read_to_string(&r.log).unwrap_or_default()));
        (self.running, self.follows) = (None, false);
    }

    fn take(&mut self, look: Look, now: Instant) {
        self.looks += 1;
        let since = self.looked.replace(now).map_or(Duration::ZERO, |was| now.saturating_duration_since(was));
        let over = since.min(Duration::from_millis(BODIES_OVER.into()));
        self.look = Some(Look { count: self.looks, over, ..look });
    }

    fn ask(&mut self, ask: Ask) -> Result<(), String> {
        let r = self.running.as_mut().ok_or("no level runs with no picture")?;
        let looks = u64::from(matches!(ask, Ask::Look));
        r.line.ask(ask)?;
        r.asked += looks;
        Ok(())
    }

    /// Asks for the next look, when the last one is in and a while ago.
    fn follow(&mut self, now: Instant) {
        let Some(r) = self.running.as_ref().filter(|_| self.follows) else { return };
        let (refused, answered) = {
            let said = held(&r.line.said);
            (said.by_look, said.answered)
        };
        if answered < r.asked || self.looked.is_some_and(|at| now.saturating_duration_since(at) < REST) {
            return;
        }
        // One that is refused is not asked for again and again.
        self.follows = !refused && self.ask(Ask::Look).is_ok();
    }

    /// As `playtest.level` gives it.
    pub fn json(&self) -> Value {
        let said = self.said();
        json!({
            "level": self.level(),
            "state": if !self.runs() { "none" } else if said.answers { "running" } else { "starting" },
            "tick": said.tick,
            "speed": said.speed,
            "pace": said.pace,
            "memory": self.pid().and_then(mem_watch::footprint),
            "refused": said.refused,
            "ended": self.over,
            "follows": self.follows,
            "squads": said.squads,
            "came": said.came,
            "look": self.look.as_ref().map(|l| json!({
                "tick": l.tick, "map": l.map, "players": l.players, "clipped_nodes": l.clipped, "things": l.things.len(),
                "drawn": l.bodies.len(),
                "units": l.things.iter().filter(|t| t.is_unit()).map(|t| json!({
                    "id": t.id, "vehicle": t.kind == 1, "team": t.team, "player": t.player, "at": t.at,
                })).collect::<Vec<_>>(),
            })),
        })
    }
}

/// How high over the ground an object is let go, world units.
const LETS_GO: f32 = 2.0;
/// How far from the middle of the view what is shot at may be, world units.
const NEAR: f32 = 3.0;

/// Where the World looks: the ground in the middle of its picture.
pub fn looked_at(app: &App) -> V3 {
    super::ground(app, app.session.camera().target)
}

/// The object that is picked, let go over where the World looks.
pub fn drop_picked(app: &App) -> Result<Set, String> {
    let picked = app.session.selected();
    let marker = app.session.markers().iter().find(|m| Some((m.block, m.index)) == picked);
    let tag = marker.and_then(|m| m.object).ok_or("Pick an object of the level first")?;
    let [x, y, z] = looked_at(app);
    Ok(Set::Object { tag: format!("{:08x}", tag.0), at: [x, y, z + LETS_GO], yaw: None })
}

/// The character or vehicle of `look` nearest to the middle of the view, shot
/// at with `projectile` from there.
pub fn shot_from(look: &Look, eye: V3, forward: V3, projectile: String) -> Result<Set, String> {
    let along = |t: &Thing| -> f32 { (0..3).map(|i| (t.at[i] - eye[i]) * forward[i]).sum() };
    let off = |t: &Thing| -> f32 {
        let far = along(t);
        (0..3).map(|i| (t.at[i] - eye[i] - forward[i] * far).powi(2)).sum::<f32>().sqrt()
    };
    let ahead = look.things.iter().filter(|t| t.is_unit() && along(t) > 0.0 && off(t) <= NEAR);
    let target = ahead.min_by(|a, b| off(a).total_cmp(&off(b))).ok_or("Look at a character or a vehicle of the last look first")?;
    Ok(Set::Shot { projectile, target: target.id, from: eye, to: target.at })
}

/// What the game answered to something that was set up, in a line.
pub fn came_to(came: &Value) -> String {
    let words = |v: &Value| v.as_array().map(|v| v.iter().filter_map(Value::as_f64).map(|n| format!("{:.0}%", n * 100.0)).collect::<Vec<_>>());
    if let (Some(placed), Some(asked)) = (came["placed"].as_u64(), came["asked"].as_u64()) {
        return format!("{placed} of {asked} were put down");
    }
    let hit = &came["hit"];
    if let (Some(before), Some(after)) = (words(&hit["before"]), words(&hit["after"])) {
        return format!("It hit. Health and shield were {}, and are {}", before.join(" and "), after.join(" and "));
    }
    if hit.is_object() {
        return if hit["object"].is_null() { "It hit the level".to_owned() } else { "It hit".to_owned() };
    }
    "It was done".to_owned()
}

/// Why the open level can't be run with no picture now.
pub fn off(app: &App) -> Option<&'static str> {
    if app.loaded_map().is_none() {
        Some("Open a level first")
    } else if app.session.is_dirty() {
        Some("Save the level first: it is run as it is saved")
    } else {
        None
    }
}

impl App {
    /// The level in the World is the one that runs with no picture: only
    /// there does a look show.
    fn shows_apart(&self) -> bool {
        self.loaded_map().zip(self.apart.level()).is_some_and(|(open, runs)| open.eq_ignore_ascii_case(runs))
    }

    /// Once a frame.
    pub fn apart_tick(&mut self, now: Instant) {
        self.apart.poll();
        if self.apart.follows && self.shows_apart() && self.pairing.level_view.placed_since(now.checked_sub(AWAY).unwrap_or(now)) {
            crate::perf::keep_drawing("apart");
            self.apart.follow(now);
        }
    }

    pub fn apart_act(&mut self, op: Op) -> Result<(), String> {
        self.apart.poll();
        match op {
            Op::Start(level) => {
                if let (None, Some(why)) = (&level, off(self)) {
                    return Err(why.into());
                }
                if self.apart.runs() {
                    return Err("a level runs with no picture already: stop it first".into());
                }
                let level = level.or_else(|| self.loaded_map().map(str::to_owned)).unwrap_or_default();
                let running = Running::start(self, &level)?;
                self.apart = Apart { running: Some(running), ..Apart::default() };
                Ok(())
            }
            Op::Pace(pace) => self.apart.ask(Ask::Pace(pace)),
            // Nothing would show it.
            Op::Look | Op::Follow(true) if self.apart.runs() && !self.shows_apart() => Err("open the level that runs, to see it there".into()),
            Op::Look => self.apart.ask(Ask::Look),
            Op::Follow(on) => {
                self.apart.follows = false;
                if on {
                    self.apart.ask(Ask::Look)?;
                    self.apart.follows = true;
                }
                Ok(())
            }
            Op::Squads => self.apart.ask(Ask::Squads),
            Op::Set(set) => {
                self.apart.ask(Ask::Set(set))?;
                // What came of it is seen, where a look is to be had.
                if self.shows_apart() && !self.apart.follows {
                    let _ = self.apart.ask(Ask::Look);
                }
                Ok(())
            }
            Op::Forget => {
                (self.apart.look, self.apart.follows) = (None, false);
                Ok(())
            }
            Op::Stop => {
                self.apart.follows = false;
                self.apart.running.take().map(drop).ok_or_else(|| "no level runs with no picture".into())
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use agent_proto::RpcError;

    /// A character of red at 1, 2, 3 with two joints, and a crate.
    pub(crate) fn frame() -> Value {
        let node = |x: f32| json!([1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, x, 2.0, 3.0]);
        json!({
            "tick": 90, "map": "03a_oldmombasa", "epoch": 2, "clipped_nodes": 1,
            "objects": [
                {"id": 7, "kind": 0, "tag": 1, "parent": NONE, "flags": 0, "sphere": [1.0, 2.0, 3.0, 0.5],
                 "transform": {"position": [1.0, 2.0, 2.5], "forward": [1.0, 0.0, 0.0], "up": [0.0, 0.0, 1.0], "scale": 1.0},
                 "nodes": [node(1.0), node(1.25)],
                 "unit": {"player": NONE, "actor": 3, "team": 0, "seat": -1, "weapon": NONE, "aim": [0.0, 1.0, 0.0]}},
                {"id": 9, "kind": 11, "sphere": [4.0, 0.0, 0.0, 1.0], "nodes": [], "unit": null},
            ],
            "players": [], "events": [], "effects": [], "sounds": [],
        })
    }

    pub(crate) fn look() -> Look {
        Look::read(frame()).unwrap()
    }

    #[test]
    fn a_look_says_where_everything_is() {
        let l = look();
        assert_eq!((l.tick, l.map.as_deref(), l.clipped, l.things.len()), (90, Some("03a_oldmombasa"), 1, 2));
        let one = &l.things[0];
        assert_eq!((one.at, one.team, one.player, one.is_unit()), ([1.0, 2.0, 3.0], Some(0), false, true));
        assert_eq!(one.joints, [[1.0, 2.0, 3.0], [1.25, 2.0, 3.0]]);
        assert!(!l.things[1].is_unit() && l.things[1].aim.is_none());
        assert_eq!(l.bodies.len(), 1, "the crate has no tag and no place");
        assert_eq!((l.bodies[0].id, l.bodies[0].object, l.bodies[0].nodes.len(), l.bodies[0].place()), (7, 1, 2, [1.0, 2.0, 2.5]));
        assert!(Look::read(json!({"tick": 1})).is_err());
    }

    #[test]
    fn things_take_from_look_to_look_as_long_as_the_looks_were_apart() {
        let (mut apart, t0) = (Apart::default(), Instant::now());
        apart.take(look(), t0);
        assert_eq!(apart.look.as_ref().map(|l| (l.count, l.over)), Some((1, Duration::ZERO)));
        apart.take(look(), t0 + Duration::from_millis(120));
        assert_eq!(apart.look.as_ref().map(|l| (l.count, l.over)), Some((2, Duration::from_millis(120))));
        apart.take(look(), t0 + Duration::from_secs(60));
        assert_eq!(apart.look.as_ref().map(|l| l.over), Some(Duration::from_secs(1)), "no longer than the renderer takes");
    }

    #[test]
    fn what_is_set_up_is_a_call_every_game_has() {
        let squad = Set::Squad { squad: "flood_ambush".into(), count: 900, at: [1.0, 2.0, 3.0], team: Some(2) };
        assert_eq!(squad.call(), ("sim.ai.place", json!({"squad": "flood_ambush", "count": 64, "pos": [1.0, 2.0, 3.0], "team": 2})));
        let numbered = Set::Squad { squad: "4".into(), count: 1, at: [0.0; 3], team: None };
        assert_eq!(numbered.call().1["squad"], 4);
        let object = Set::Object { tag: "e1230042".into(), at: [0.0, 0.0, 9.0], yaw: None };
        assert_eq!(object.call(), ("sim.spawn", json!({"tag": "e1230042", "pos": [0.0, 0.0, 9.0]})));
        let (name, shot) = Set::Shot { projectile: "p".into(), target: 0xe123_0043, from: [0.0; 3], to: [1.0, 0.0, 0.0] }.call();
        assert_eq!((name, &shot["target"], &shot["ticks"]), ("probe.hit", &json!("e1230043"), &json!(90)));
    }

    #[test]
    fn a_shot_is_at_the_one_the_view_is_on() {
        let at = |eye: V3, forward: V3| shot_from(&look(), eye, forward, "p".into());
        let Ok(Set::Shot { target, from, to, .. }) = at([1.0, -5.0, 3.0], [0.0, 1.0, 0.0]) else { panic!("it is ahead") };
        assert_eq!((target, from, to), (7, [1.0, -5.0, 3.0], [1.0, 2.0, 3.0]));
        assert!(at([1.0, -5.0, 3.0], [0.0, -1.0, 0.0]).is_err(), "it is behind");
        assert!(at([40.0, -5.0, 3.0], [0.0, 1.0, 0.0]).is_err(), "it is far off");
    }

    #[test]
    fn what_came_of_it_is_kept_and_a_game_without_the_call_is_never_asked() {
        let said = Mutex::new(Said { calls: Some(vec!["sim.ai.squads".into(), "sim.spawn".into()]), ..Said::default() });
        let mut names = Vec::new();
        let mut call = |name: &str, _: Value| {
            names.push(name.to_owned());
            Ok(match name {
                "sim.spawn" => json!({"object": "e1230042"}),
                _ => json!({"squads": [{"index": 3, "name": "ambush", "team": 1, "character_name": "characters\\flood\\flood", "actors": 0}]}),
            })
        };
        answer(Ask::Squads, &said, &mut call).unwrap();
        answer(Ask::Set(Set::Object { tag: "t".into(), at: [0.0; 3], yaw: None }), &said, &mut call).unwrap();
        answer(Ask::Set(Set::Shot { projectile: "p".into(), target: 1, from: [0.0; 3], to: [0.0; 3] }), &said, &mut call).unwrap();
        let s = held(&said);
        assert_eq!(s.squads, [Squad { index: 3, name: "ambush".into(), character: Some("flood".into()), team: 1, actors: 0 }]);
        assert_eq!(s.came, Some(json!({"object": "e1230042"})));
        assert_eq!(s.refused.as_deref(), Some(Lack::Setup.says()));
        assert_eq!(names, ["sim.ai.squads", "sim.spawn"]);
    }

    #[test]
    fn what_came_of_it_is_said_in_a_line() {
        assert_eq!(came_to(&json!({"asked": 4, "placed": 3})), "3 of 4 were put down");
        let hit = json!({"hit": {"object": 7, "before": [1.0, 1.0], "after": [1.0, 0.25]}});
        assert_eq!(came_to(&hit), "It hit. Health and shield were 100% and 100%, and are 100% and 25%");
        assert_eq!(came_to(&json!({"hit": {"object": null}})), "It hit the level");
        assert_eq!(came_to(&json!({"object": "e1230042"})), "It was done");
    }

    #[test]
    fn a_game_without_the_calls_is_refused_in_plain_words_and_never_asked() {
        let said = Mutex::new(Said { calls: Some(vec![method::STATUS.to_owned()]), ..Said::default() });
        let mut asked = 0;
        let mut call = |_: &str, _: Value| {
            asked += 1;
            Ok(Value::Null)
        };
        answer(Ask::Look, &said, &mut call).unwrap();
        assert_eq!(held(&said).refused.as_deref(), Some(Lack::Snapshots.says()));
        answer(Ask::Pace("x2".into()), &said, &mut call).unwrap();
        assert_eq!(held(&said).refused.as_deref(), Some(Lack::Pace.says()));
        assert_eq!(asked, 0);
    }

    #[test]
    fn a_look_is_one_call_and_a_refusal_is_kept_until_the_next() {
        let said = Mutex::new(Said { calls: Some(vec![SNAPSHOT.into(), PACE.into()]), ..Said::default() });
        let mut names = Vec::new();
        let mut call = |name: &str, params: Value| {
            names.push(name.to_owned());
            match name {
                PACE if params["pace"] == "never" => Err(CallError::Rpc(RpcError::new(-32602, "no such pace"))),
                PACE => Ok(json!({"pace": "x2", "ticks_per_second": 20_000_000})),
                _ => Ok(frame()),
            }
        };
        answer(Ask::Pace("never".into()), &said, &mut call).unwrap();
        assert_eq!(held(&said).refused.as_deref(), Some("no such pace"));
        answer(Ask::Pace("2x".into()), &said, &mut call).unwrap();
        answer(Ask::Look, &said, &mut call).unwrap();
        let s = held(&said);
        assert_eq!((s.refused.as_deref(), s.pace.as_deref()), (None, Some("x2")));
        assert_eq!(s.look.as_ref().map(|l| l.tick), Some(90));
        assert_eq!(names, [PACE, PACE, SNAPSHOT]);
    }

    #[test]
    fn its_speed_is_what_the_ticks_say() {
        let (mut said, mut last, t0) = (Said::default(), None, Instant::now());
        let status = |tick: u64| json!({"at": {"tick": tick, "map": "03a_oldmombasa"}});
        said.told(&status(300), &mut last, t0);
        assert_eq!((said.tick, said.speed), (Some(300), None), "one reading is no speed");
        said.told(&status(420), &mut last, t0 + Duration::from_secs(1));
        assert_eq!(said.speed, Some(4.0));
        said.told(&status(30), &mut last, t0 + Duration::from_secs(2));
        assert_eq!(said.speed, None, "the level began again");
    }

    #[test]
    fn an_older_h2_is_said_in_plain_words() {
        assert_eq!(why("h2 serve: unknown option --campaign-light\nrun h2 serve --help"), Lack::LightStart.says());
        assert_eq!(why("booting\nlockout is no campaign level\n\n"), "lockout is no campaign level");
        assert!(!why("").is_empty());
    }

    #[test]
    fn it_has_a_data_folder_of_its_own() {
        let t = tempfile::tempdir().unwrap();
        let (shared, own) = (t.path().join("shared"), t.path().join("own"));
        std::fs::create_dir_all(shared.join("bots")).unwrap();
        std::fs::create_dir_all(shared.join("disk")).unwrap();
        data_of(&shared, &own).unwrap();
        data_of(&shared, &own).unwrap();
        assert_eq!(own.join("bots").exists(), cfg!(unix));
        assert!(!own.join("disk").exists(), "saves and caches are not shared");
        let args = arguments(Path::new("/d.iso"), "03a_oldmombasa", Path::new("/s"), &own);
        assert_eq!(args[..4], ["serve", "/d.iso", "--campaign-light", "03a_oldmombasa"].map(std::ffi::OsString::from));
    }

    #[test]
    fn a_look_is_of_its_own_level_alone() {
        let apart = Apart { look: Some(look()), ..Apart::default() };
        assert!(apart.look_at(Some("03A_OldMombasa")).is_some());
        assert!(apart.look_at(Some("lockout")).is_none() && apart.look_at(None).is_none());
        assert_eq!(apart.json()["state"], "none");
        assert_eq!(apart.json()["look"]["units"].as_array().unwrap().len(), 1);
    }
}
