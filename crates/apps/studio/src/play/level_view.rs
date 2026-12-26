//! The open level drawn by the renderer's own process
//! (docs/apps/studio/level-view.md): Studio starts `level-view` when a
//! level opens and shows its picture until the game's, and again when the
//! game goes. A thread of its own talks to the process, so a level being
//! read never holds the window: it takes the newest of each thing Studio
//! wants ([`Wanted`]) and keeps the process's last answers ([`Said`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client, Endpoint};
use ::level_view::wire::{self, Bakes, LookParams, OpenParams, PlaceParams, Placement, State, Status, StoreAt, SunAt};
use scenario_edit::geometry::Camera;
use scenario_edit::layers::LayerId;
use serde_json::{Value, json};

use super::camera::{DEFAULT_ASPECT, Pose};
use super::launch::{self, OwnedChild};
use super::pair::{GameStart, Request};
use super::picture::Picture;
use super::playtest::Waiting;
use super::warm::PlayState;
use super::{MapMatch, Play};
use crate::app::App;

/// How long the process has to open its socket.
const CONNECT_FOR: Duration = Duration::from_secs(20);
const CONNECT_EVERY: Duration = Duration::from_millis(25);
/// How long one call may take: the process answers without drawing.
const CALL: Duration = Duration::from_secs(5);
/// How often the process says where it is, while it works and at rest.
const ASK_BUSY: Duration = Duration::from_millis(100);
const ASK_REST: Duration = Duration::from_millis(500);
/// A new pane size is sent once it has held this long.
const SIZE_SETTLE: Duration = Duration::from_millis(150);
/// Before a process that ended is started again.
const BACKOFF: Duration = Duration::from_secs(1);
/// Ends in a row before it is left alone until another level opens. One
/// that ran [`STEADY`] owes them all again.
const MAX_ENDS: u32 = 3;
const STEADY: Duration = Duration::from_secs(60);

/// A level to open, and its bytes when only Studio's memory has them.
struct Job {
    params: OpenParams,
    bytes: Option<Arc<[u8]>>,
}

impl Job {
    fn of(app: &App) -> Option<Self> {
        let source = app.session.source()?;
        let store = source.store_name().zip(source.store_hash()).map(|(map, hash)| StoreAt {
            root: content::store::tags_root(&app.data_root()),
            map: map.to_owned(),
            hash: hash.to_owned(),
        });
        let bytes = source.bytes.clone();
        // The shared maps are looked for beside the map. The file written
        // for bytes in memory has none beside it, so their place is named.
        let shared = match (&source.shared, &bytes, source.region) {
            (Some(shared), _, _) => Some(shared.clone()),
            (None, Some(_), Some(_)) => Some(source.path.clone()),
            (None, Some(_), None) => source.path.parent().map(Path::to_owned),
            (None, None, _) => None,
        };
        Some(Self {
            params: OpenParams {
                name: app.session.map_name()?.to_owned(),
                map: source.path.clone(),
                region: source.region.filter(|_| bytes.is_none()),
                store,
                shared,
                discs: app.halo2_sources(),
                bakes: app.bake_roots().map(|r| Bakes { checkout: r.checkout, data: r.data }),
            },
            bytes,
        })
    }

    /// The params, with the bytes of a level in memory written to a new
    /// file in `dir`: the last one may still be open in the process.
    fn ready(self, dir: &Path, world: u64) -> Result<OpenParams, String> {
        let Self { mut params, bytes } = self;
        if let Some(bytes) = bytes {
            let map = dir.join(format!("{world}.map"));
            std::fs::write(&map, &bytes[..]).map_err(|e| format!("writing {}: {e}", map.display()))?;
            params.map = map;
        }
        Ok(params)
    }
}

/// What Studio wants of the process and has not sent, the newest of each.
#[derive(Default)]
struct Wanted {
    open: Option<(u64, Job)>,
    look: Option<LookParams>,
    size: Option<[u32; 2]>,
    /// The placements of the level that opened at this `world_rev`.
    place: Option<(u64, Vec<Placement>)>,
    pose: Option<Value>,
    closed: bool,
}

impl Wanted {
    fn any(&self) -> bool {
        self.open.is_some() || self.look.is_some() || self.size.is_some() || self.place.is_some() || self.pose.is_some()
    }

    /// Takes in `newer`. An open leaves nothing of the level before it.
    fn merge(&mut self, newer: Wanted) {
        if newer.open.is_some() {
            self.open = newer.open;
            (self.place, self.pose) = (None, None);
        }
        self.look = newer.look.or(self.look.take());
        self.size = newer.size.or(self.size.take());
        self.place = newer.place.or(self.place.take());
        self.pose = newer.pose.or(self.pose.take());
    }
}

/// What the process has said.
#[derive(Clone, Debug, Default)]
struct Said {
    connected: bool,
    /// Studio's `world_rev` of the level asked for, and the open's serial
    /// or why it was refused.
    opened: Option<(u64, Result<u64, String>)>,
    status: Status,
    /// The last call it refused.
    refused: Option<String>,
    /// The conversation is over, and why.
    ended: Option<String>,
}

#[derive(Default)]
struct Control {
    wanted: Mutex<Wanted>,
    changed: Condvar,
    said: Mutex<Said>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Control {
    fn put(&self, wanted: Wanted) {
        lock(&self.wanted).merge(wanted);
        self.changed.notify_one();
    }

    /// Everything waiting, once something is or `wait` is over. `None` when
    /// Studio is done with the process.
    fn take(&self, wait: Duration) -> Option<Wanted> {
        let (mut wanted, _) = self
            .changed
            .wait_timeout_while(lock(&self.wanted), wait, |w| !w.any() && !w.closed)
            .unwrap_or_else(|e| e.into_inner());
        (!wanted.closed).then(|| std::mem::take(&mut *wanted))
    }

    fn close(&self) {
        lock(&self.wanted).closed = true;
        self.changed.notify_all();
    }

    fn closed(&self) -> bool {
        lock(&self.wanted).closed
    }

    fn said(&self) -> MutexGuard<'_, Said> {
        lock(&self.said)
    }
}

/// One call: its answer, or why the process refused it or was too slow,
/// which the next call may do better at. The outer error is a connection
/// that is gone.
fn call(client: &mut Client, control: &Control, method: &str, params: Value) -> Result<Result<Value, String>, String> {
    let why = match client.call(method, params) {
        Ok(answer) => return Ok(Ok(answer)),
        Err(e) if e.is_timeout() => format!("{method}: no answer in {CALL:?}"),
        Err(CallError::Rpc(e)) => format!("{method}: {e}"),
        Err(e) => return Err(e.to_string()),
    };
    control.said().refused = Some(why.clone());
    Ok(Err(why))
}

/// The thread's work, until Studio closes the process or it goes.
fn talk(endpoint: &Endpoint, control: &Control, files: &Path) -> Result<(), String> {
    let end = Instant::now() + CONNECT_FOR;
    let mut client = loop {
        if control.closed() {
            return Ok(());
        }
        match Client::connect_to(endpoint) {
            Ok(client) => break client,
            Err(e) if Instant::now() >= end => return Err(format!("it opened no socket in {CONNECT_FOR:?}: {e}")),
            Err(_) => thread::sleep(CONNECT_EVERY),
        }
    };
    client.set_timeout(Some(CALL)).map_err(|e| e.to_string())?;
    control.said().connected = true;
    // The level the process is on: Studio's revision and the open's serial.
    let mut on: Option<(u64, u64)> = None;
    let mut asked: Option<Instant> = None;
    loop {
        let rest = {
            let said = control.said();
            said.status.settled || matches!(said.status.state, State::Empty | State::Failed)
        };
        let every = if rest { ASK_REST } else { ASK_BUSY };
        let left = asked.map_or(Duration::ZERO, |at| every.saturating_sub(at.elapsed()));
        let Some(wanted) = control.take(left) else { return Ok(()) };
        // Only a camera on the move: the picture says it arrived.
        let told = wanted.open.is_some() || wanted.look.is_some() || wanted.size.is_some() || wanted.place.is_some();
        // The open first: it clears the camera and the placements the
        // process has, and what waits beside it is for the new level.
        if let Some((world, job)) = wanted.open {
            let answer = match job.ready(files, world) {
                Err(why) => Err(why),
                Ok(params) => call(&mut client, control, wire::method::OPEN, json!(params))?,
            };
            let serial = answer
                .and_then(|v| serde_json::from_value::<wire::Opened>(v).map_err(|e| e.to_string()))
                .map(|opened| opened.serial);
            on = serial.as_ref().ok().map(|serial| (world, *serial));
            control.said().opened = Some((world, serial));
        }
        if let Some(look) = wanted.look {
            let _ = call(&mut client, control, wire::method::LOOK, json!(look))?;
        }
        if let Some([width, height]) = wanted.size {
            let _ = call(&mut client, control, agent_proto::host_window::method::RESIZE, json!({"width": width, "height": height}))?;
        }
        if let Some((world, placements)) = wanted.place
            && let Some((_, serial)) = on.filter(|(w, _)| *w == world)
        {
            let _ = call(&mut client, control, wire::method::PLACE, json!(PlaceParams { serial, placements }))?;
        }
        if let Some(pose) = wanted.pose {
            let _ = call(&mut client, control, agent_proto_render::method::RENDER_VIEW, pose)?;
        }
        if told || asked.is_none_or(|at| at.elapsed() >= every) {
            asked = Some(Instant::now());
            if let Ok(answer) = call(&mut client, control, wire::method::STATUS, Value::Null)? {
                let status = serde_json::from_value::<Status>(answer).map_err(|e| format!("{}: {e}", wire::method::STATUS))?;
                control.said().status = status;
            }
        }
    }
}

/// The running process and its picture. Dropping it ends both.
struct Process {
    child: OwnedChild,
    socket: PathBuf,
    control: Arc<Control>,
    picture: Option<Picture>,
    /// Another picture is opened no sooner than this.
    reopen: Option<Instant>,
    started: Instant,
    log: PathBuf,
    /// The map files written for the process.
    _files: tempfile::TempDir,
}

impl std::fmt::Debug for Process {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Process").field("pid", &self.child.id()).field("socket", &self.socket).finish_non_exhaustive()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.control.close();
        let _ = self.child.kill();
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// The renderer's program: beside Studio's own (the file a link resolves to
/// first, as `launch::find_h2` looks), then beside the `h2` in use.
pub fn find_beside(exe: Option<&Path>, h2: Option<&Path>) -> Option<PathBuf> {
    let name = format!("{}{}", ::level_view::BIN, std::env::consts::EXE_SUFFIX);
    [exe, h2]
        .into_iter()
        .flatten()
        .flat_map(|p| [std::fs::canonicalize(p).ok(), Some(p.to_owned())])
        .flatten()
        .filter_map(|p| Some(p.parent()?.join(&name)))
        .find(|p| p.is_file())
}

impl Process {
    fn start(program: &Path, data: &Path, n: u32) -> Result<Self, String> {
        let pid = std::process::id();
        // Not beside the games' sockets: `launch::discover` takes every one
        // there for a game.
        let dir = agent_proto::cache_dir().join(::level_view::BIN);
        std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        let socket = dir.join(format!("{pid}-{n}.sock"));
        let _ = std::fs::remove_file(&socket);
        let logs = launch::log_dir(data);
        std::fs::create_dir_all(&logs).map_err(|e| format!("creating {}: {e}", logs.display()))?;
        let log = logs.join(format!("{}-{pid}-{n}.log", ::level_view::BIN));
        let out = std::fs::File::create(&log).map_err(|e| format!("creating {}: {e}", log.display()))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let files = tempfile::Builder::new()
            .prefix("h2studio-level-")
            .tempdir()
            .map_err(|e| format!("a folder for its maps: {e}"))?;
        let child: OwnedChild = std::process::Command::new(program)
            .arg("--socket")
            .arg(&socket)
            .env(agent_proto::editor::PARENT_ENV, pid.to_string())
            .stdin(std::process::Stdio::null())
            .stdout(out)
            .stderr(err)
            .spawn()
            .map_err(|e| format!("starting {}: {e}", program.display()))?
            .into();
        let control = Arc::new(Control::default());
        let thread = thread::Builder::new().name("h2studio-level".into()).spawn({
            let (control, endpoint, files) = (Arc::clone(&control), Endpoint::Unix(socket.clone()), files.path().to_owned());
            move || {
                let ended = talk(&endpoint, &control, &files).err().unwrap_or_else(|| "ick closed it".into());
                control.said().ended = Some(ended);
            }
        });
        // Dropping the child ends the process.
        thread.map_err(|e| e.to_string())?;
        Ok(Self { child, socket, control, picture: None, reopen: None, started: Instant::now(), log, _files: files })
    }

    /// Why it is over, once it is.
    fn ended(&mut self) -> Option<String> {
        if let Ok(Some(status)) = self.child.try_wait() {
            return Some(status.to_string());
        }
        self.control.said().ended.clone()
    }

    /// The picture is opened once the process answers, and again after it
    /// closed or broke.
    fn keep_picture(&mut self, now: Instant) {
        if self.picture.as_ref().is_some_and(Picture::dead) {
            self.picture = None;
            self.reopen = Some(now + BACKOFF);
        }
        if self.picture.is_none() && self.reopen.is_none_or(|at| now >= at) {
            self.picture = Some(Picture::open(Endpoint::Unix(self.socket.clone())));
        }
    }
}

/// What the process was last told of the open level.
#[derive(Debug, Default)]
struct Sent {
    /// `Session::world_rev`: another level opened.
    world: Option<u64>,
    placements: Option<u64>,
    look: Option<LookParams>,
    size: Option<[u32; 2]>,
    pose: Option<Pose>,
}

/// The renderer's process as Studio keeps it.
#[derive(Debug)]
pub struct LevelView {
    /// Studio may start the process. Off under tests.
    pub enabled: bool,
    process: Option<Process>,
    sent: Sent,
    /// A pane size not yet sent, and since when it has held.
    sizing: Option<([u32; 2], Instant)>,
    /// The process's last answers.
    said: Said,
    /// Ends in a row, and when it may start again.
    ends: u32,
    due: Option<Instant>,
    /// Why no process runs, and the level (`world_rev`) nothing more is
    /// tried on.
    gave_up: Option<(u64, String)>,
    starts: u32,
}

impl Default for LevelView {
    fn default() -> Self {
        Self {
            enabled: !cfg!(test),
            process: None,
            sent: Sent::default(),
            sizing: None,
            said: Said::default(),
            ends: 0,
            due: None,
            gave_up: None,
            starts: 0,
        }
    }
}

impl LevelView {
    pub fn picture(&self) -> Option<&Picture> {
        self.process.as_ref()?.picture.as_ref()
    }

    pub fn picture_mut(&mut self) -> Option<&mut Picture> {
        self.process.as_mut()?.picture.as_mut()
    }

    /// The frame in hand is of the level that opened at `world`: a frame's
    /// tick is the serial of its open.
    pub fn shows(&self, world: u64) -> bool {
        let serial = self.said.opened.as_ref().filter(|(on, _)| *on == world).and_then(|(_, serial)| serial.as_ref().ok());
        serial.is_some_and(|serial| self.picture().and_then(Picture::frame).is_some_and(|f| f.tick == Some(*serial)))
    }

    /// A first picture of the level at `world` is on its way.
    pub fn coming(&self, world: u64) -> bool {
        self.process.is_some() && self.sent.world == Some(world) && !self.shows(world) && self.failure().is_none()
    }

    /// Why the process has no picture of the level.
    pub fn failure(&self) -> Option<&str> {
        if let Some((_, why)) = &self.gave_up {
            return Some(why);
        }
        if let Some((_, Err(why))) = &self.said.opened {
            return Some(why);
        }
        (self.said.status.state == State::Failed).then(|| self.said.status.why.as_deref().unwrap_or("the level did not open"))
    }

    /// `game.status`' `level_view`.
    pub fn json(&self, world: u64) -> Value {
        let status = &self.said.status;
        let state = if !self.enabled {
            "off"
        } else if self.failure().is_some() {
            "failed"
        } else if self.process.is_none() {
            "none"
        } else if !self.said.connected {
            "starting"
        } else if self.shows(world) {
            "ready"
        } else {
            "opening"
        };
        json!({
            "state": state,
            "why": self.failure(),
            "pid": self.process.as_ref().map(|p| p.child.id()),
            "log": self.process.as_ref().map(|p| &p.log),
            "stage": status.stage,
            "size": status.size,
            "frames": status.frames,
            "settled": status.settled,
            "gaps": status.gaps,
            "refused": self.said.refused,
        })
    }

    /// The camera the picture is drawn from, sent at once when it moved.
    pub fn look_from(&mut self, camera: &Camera, now: Instant) {
        // Before the level is asked for there is nothing to look at.
        if self.sent.world.is_none() {
            return;
        }
        let aspect = self.sent.size.filter(|[_, h]| *h > 0).map_or(DEFAULT_ASPECT, |[w, h]| w as f32 / h as f32);
        let Some(pose) = Pose::of(camera, aspect).filter(|p| self.sent.pose != Some(*p)) else { return };
        let Some(process) = &mut self.process else { return };
        self.sent.pose = Some(pose);
        process.control.put(Wanted { pose: Some(pose.params()), ..Default::default() });
        if let Some(picture) = &mut process.picture {
            picture.note_input(now);
        }
    }

    /// Ends the process.
    fn stop(&mut self) {
        self.process = None;
        self.sent = Sent::default();
        self.said = Said::default();
        self.sizing = None;
    }

    /// Once a frame: the process follows the open level. `size` is the
    /// World's pane in pixels and `h2` the game's program.
    fn step(&mut self, app: &mut App, size: Option<[u32; 2]>, h2: impl FnOnce() -> Option<PathBuf>, now: Instant) {
        if !self.enabled {
            return;
        }
        if app.session.source().is_none() || app.session.map_name().is_none() {
            // The level is closed: its textures go with the process.
            self.stop();
            (self.gave_up, self.ends, self.due) = (None, 0, None);
            return;
        }
        let world = app.session.world_rev();
        if self.gave_up.as_ref().is_some_and(|(on, _)| *on != world) {
            (self.gave_up, self.ends, self.due) = (None, 0, None);
        }
        if let Some(why) = self.process.as_mut().and_then(Process::ended) {
            self.ended(app, world, &why, now);
        }
        if self.process.is_none() {
            if self.gave_up.is_some() || self.due.is_some_and(|at| now < at) {
                return;
            }
            let exe = std::env::current_exe().ok();
            let started = find_beside(exe.as_deref(), h2().as_deref())
                .ok_or_else(|| format!("no {} beside ick or the h2 in use", ::level_view::BIN))
                .and_then(|program| {
                    self.starts += 1;
                    Process::start(&program, &app.data_root(), self.starts)
                });
            match started {
                Ok(process) => self.process = Some(process),
                Err(why) => {
                    app.log_only(format!("The level's picture without the game: {why}"));
                    self.gave_up = Some((world, why));
                    return;
                }
            }
            self.due = None;
        }
        self.said = self.process.as_ref().map(|p| p.control.said().clone()).unwrap_or_default();
        self.tell(app, world, size, now);
        if self.said.connected
            && let Some(process) = &mut self.process
        {
            process.keep_picture(now);
        }
        self.look_from(app.session.camera(), now);
    }

    /// The process ended on its own: again after [`BACKOFF`], up to
    /// [`MAX_ENDS`] in a row.
    fn ended(&mut self, app: &mut App, world: u64, why: &str, now: Instant) {
        let (steady, log) = self.process.as_ref().map_or((false, String::new()), |p| {
            (now.saturating_duration_since(p.started) >= STEADY, p.log.display().to_string())
        });
        self.stop();
        self.ends = if steady { 1 } else { self.ends + 1 };
        let line = format!("The level's renderer ended ({why}); its log: {log}");
        if self.ends >= MAX_ENDS {
            app.log_only(format!("{line}. Left alone until another level opens"));
            self.gave_up = Some((world, format!("the renderer ended {} times: {why}", self.ends)));
        } else {
            app.log_only(format!("{line}. Starting it again"));
            self.due = Some(now + BACKOFF);
        }
    }

    /// What changed since the process was last told, all at once.
    fn tell(&mut self, app: &mut App, world: u64, size: Option<[u32; 2]>, now: Instant) {
        let mut wanted = Wanted::default();
        if self.sent.world != Some(world) {
            let Some(job) = Job::of(app) else { return };
            // The open clears the process's camera and placements.
            (self.sent.placements, self.sent.pose) = (None, None);
            self.sent.world = Some(world);
            wanted.open = Some((world, job));
        }
        let look = look_of(app, now);
        if self.sent.look.as_ref() != Some(&look) {
            wanted.look = Some(look.clone());
            self.sent.look = Some(look);
        }
        let revision = app.session.placement_rev();
        if self.sent.placements != Some(revision) {
            self.sent.placements = Some(revision);
            wanted.place = Some((world, app.session.markers().iter().filter_map(Placement::of).collect()));
        }
        if let Some(size) = size.filter(|s| self.sent.size != Some(*s)) {
            let held = self.sizing.filter(|(s, _)| *s == size).unwrap_or((size, now));
            self.sizing = Some(held);
            if self.sent.size.is_none() || now.saturating_duration_since(held.1) >= SIZE_SETTLE {
                self.sizing = None;
                self.sent.size = Some(size);
                // The lens follows the pane's shape.
                self.sent.pose = None;
                wanted.size = Some(size);
            }
        }
        if wanted.any()
            && let Some(process) = &self.process
        {
            process.control.put(wanted);
        }
    }
}

/// How the World looks, in the process's words: the sun, clouds and
/// Lighting the viewport reads, and the layers shown.
fn look_of(app: &mut App, now: Instant) -> LookParams {
    let inputs = crate::app::environment::level_inputs(app, now);
    LookParams {
        sun: match inputs.sun {
            level_frame::Sun::Own => SunAt::Own,
            level_frame::Sun::Hour(h) => SunAt::Hour(h),
            level_frame::Sun::Angles(a) => SunAt::Angles(a),
        },
        sun_scale: inputs.sun_scale,
        tag_sun: inputs.tag_sun,
        clouds: inputs.clouds,
        dynamic: inputs.lighting == native_render::Lighting::Dynamic,
        view: inputs.look.id().into(),
        world: app.layers.visible(LayerId::Structure),
        transparent: app.layers.transparent_geometry,
        objects: app.layers.visible(LayerId::Objects),
        fog: app.layers.visible(LayerId::Fog),
    }
}

impl Play {
    /// Once a frame: the renderer's process follows the open level, and the
    /// game starting behind its picture is kept out of the way.
    pub(super) fn drive_level_view(&mut self, app: &mut App, now: Instant) {
        let mut view = std::mem::take(&mut app.pairing.level_view);
        let named = Some(self.h2_path.trim()).filter(|p| !p.is_empty()).map(PathBuf::from);
        view.step(app, self.world_size, || launch::find_h2(named.as_deref()), now);
        app.pairing.level_view = view;

        let start = Start {
            idle: app.pairing.held && app.pairing.play_state == PlayState::Idle,
            drawn: app.pairing.level_view.shows(app.session.world_rev()),
            asked: app.pairing.play_due.is_some(),
            // The level is up in the game: its first picture is next.
            loaded: self.is_paired() && self.map().is_some() && self.game_load().is_none(),
            shown: self.picture_shown(app),
        };
        self.priority.keep(self.child.as_ref().map(|c| c.id()), start.quiet());
    }

    /// Whether Play waits for the game at rest instead of refusing or
    /// starting a second one: the renderer shows the level, and the game is
    /// on its way or nothing holds its start.
    pub(super) fn play_waits(&self, app: &App) -> bool {
        let p = &app.pairing;
        if p.game_start() == GameStart::Never
            || !p.level_view.shows(app.session.world_rev())
            || p.play_state != PlayState::Idle
            || self.waiting != Waiting::Idle
            || p.walkthrough
            || p.mission.is_some()
        {
            return false;
        }
        if self.child.is_some() {
            p.held && p.start_failure.is_none() && self.own_document.as_deref() == app.session.map_name() && !self.rest_ready(app)
        } else {
            !self.link_open() && !self.is_paired()
        }
    }

    /// The game at rest shows the open level: Play can mount it.
    fn rest_ready(&self, app: &App) -> bool {
        app.pairing.held && self.is_paired() && self.own_game() && self.map_match(app) == MapMatch::Same && self.picture_shown(app)
    }

    /// Play or Walk here before the game is up: kept, and the game started
    /// where nothing starts it.
    pub(super) fn play_when_ready(&mut self, app: &mut App, request: Request, start_due: bool) {
        let world = app.session.world_rev();
        app.pairing.hold_next = false;
        app.pairing.game_wanted = Some(world);
        if self.child.is_none() && !start_due {
            self.retry_rest(app);
        }
        app.pairing.play_due = Some((world, request));
    }

    /// The Play that waits is made once the game shows the level, and
    /// dropped when the start fails, is stopped or another level opens.
    pub(super) fn drive_play_due(&mut self, app: &mut App, now: Instant) {
        let Some((world, _)) = &app.pairing.play_due else { return };
        if *world != app.session.world_rev()
            || app.pairing.start_failure.is_some()
            || app.pairing.play_state != PlayState::Idle
            || app.pairing.game_start() == GameStart::Never
            || app.pairing.run.is_stopped(app.session.map_name())
        {
            app.pairing.play_due = None;
            return;
        }
        // Whatever page is in front, the game's first picture is what the
        // wait is for.
        if let Some(picture) = app.pairing.picture.as_mut() {
            picture.show(now);
            picture.poll(now);
        }
        if self.rest_ready(app)
            && let Some((_, request)) = app.pairing.play_due.take()
        {
            app.pairing.requests.push(request);
        }
    }
}

/// How far the game at rest is, for whether it may start slowly.
#[derive(Clone, Copy, Debug)]
struct Start {
    /// It is held and nobody plays.
    idle: bool,
    /// The renderer's process shows the level: nobody waits for the game.
    drawn: bool,
    /// Play was asked for.
    asked: bool,
    loaded: bool,
    shown: bool,
}

impl Start {
    fn quiet(&self) -> bool {
        self.idle && self.drawn && !self.asked && !self.loaded && !self.shown
    }
}

/// The own game's priority: the system's background state while it starts
/// behind the renderer's picture, once per process. Only macOS lets it be
/// taken off again without privileges.
#[derive(Debug, Default)]
pub(super) struct Priority {
    game: Option<u32>,
    low: bool,
    /// Taken off, and never put on this process again.
    done: bool,
}

impl Priority {
    fn keep(&mut self, game: Option<u32>, quiet: bool) {
        self.keep_with(game, quiet, set_background);
    }

    fn keep_with(&mut self, game: Option<u32>, quiet: bool, mut set: impl FnMut(u32, bool) -> bool) {
        if self.game != game {
            *self = Self { game, ..Self::default() };
        }
        let Some(pid) = game else { return };
        if quiet && !self.low && !self.done {
            self.low = set(pid, true);
            self.done = !self.low;
        } else if !quiet && self.low {
            set(pid, false);
            (self.low, self.done) = (false, true);
        }
    }
}

/// Whether the system took it.
#[cfg(target_os = "macos")]
fn set_background(pid: u32, on: bool) -> bool {
    let state = if on { libc::PRIO_DARWIN_BG } else { 0 };
    // SAFETY: setpriority takes three numbers and touches no memory; a
    // process that has gone answers ESRCH.
    unsafe { libc::setpriority(libc::PRIO_DARWIN_PROCESS, pid, state) == 0 }
}

#[cfg(not(target_os = "macos"))]
fn set_background(_: u32, _: bool) -> bool {
    false
}

#[cfg(test)]
#[path = "level_view/tests.rs"]
mod tests;
