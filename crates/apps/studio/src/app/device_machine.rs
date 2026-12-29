//! What finds the person's devices, plays on them and follows the game there
//! ([`device_play::machine`]), as the app's [`Machine`]: it gives it the level
//! that is open, and connects this app to the game that then runs, so that
//! edits show there (docs/apps/device-play/device-play.md, "In ick").

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use agent_proto::Endpoint;
use device_play::build::DISC;
use device_play::machine::{Config, Machine as Does};
use device_play::run::What;

use super::App;
use super::device_hub::{Machine, Walk};
use crate::devices::{Ask, Board, Kind, Play, Run, Sends};
use crate::play::launch;
use crate::play::pair::Request;
use crate::play::presence::PlayerMove;
use crate::play::warm::PlayState;

/// How long the game there may take to accept edits after it answers.
const TAKES_EDITS: Duration = Duration::from_secs(60);
/// Between two frames of a window that only shows how far a run is.
const BEAT: Duration = Duration::from_millis(250);

/// The page draws the game's picture at least this often while it is in
/// front of somebody.
const LOOKED: Duration = Duration::from_secs(1);

/// Has `app` reach the person's devices. `joins` has it connect by itself to a
/// game that runs on one already: the window does, and a server beside it does
/// not take the game's one socket here from it.
pub fn begin(app: &mut App, joins: bool) {
    let data = app.data_root();
    // Without the project's sources a run says so, with where they are.
    let root = crate::device_build::checkout().unwrap_or_else(|_| data.clone());
    let config = Config::here(root, data, Arc::new(crate::api::server::wake));
    let mut reaches = Reaches::with(config);
    if joins {
        reaches.does.joins();
    }
    app.devices.set_machine(Box::new(reaches));
    // Play goes to a device: whether it is here is known before it is pressed.
    if app.devices.goes().device.is_some()
        && let Err(why) = app.ask_device(&Ask::Look)
    {
        app.error(format!("Looking for your devices: {why}"));
    }
}

struct Reaches {
    does: Does,
    edits: Edits,
    pulse: Option<Pulse>,
}

impl Reaches {
    fn with(config: Config) -> Self {
        let pulse = Pulse::new(Arc::clone(&config.wake));
        Self {
            does: Does::new(config),
            edits: Edits::default(),
            pulse: pulse.inspect_err(|e| eprintln!("devices: the window does not follow a run by itself: {e}")).ok(),
        }
    }

    fn beats(&self, on: bool) {
        if let Some(pulse) = &self.pulse {
            pulse.beats(on);
        }
    }

    /// The tag in front is shown by the game that runs there: the edits that
    /// wait go to it.
    fn shows(&self, app: &mut App, device: &str) -> Result<(), String> {
        let there = self.does.socket(device);
        if there.is_none() || there != connected_to(app) {
            return Err("ick is not connected to the game that runs there. Play the level there first".to_owned());
        }
        app.pairing.requests.push(Request::Edit(true));
        Ok(())
    }
}

/// What goes to a device of a kind. A disc that was not chosen is the usual
/// one, or else the one that is open here.
fn sends(app: &App, root: PathBuf) -> impl Fn(Kind) -> Sends {
    move |kind| {
        let mut sends = app.devices.sends(kind);
        if sends.iso.trim().is_empty()
            && !root.join(DISC).is_file()
            && let Some(disc) = app.play_disc().filter(|d| d.is_file())
        {
            sends.iso = disc.display().to_string();
        }
        sends
    }
}

/// The folder a device's copy of the open level is written to.
fn folder(device: &str) -> PathBuf {
    let plain = device.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' });
    launch::scratch().join(format!("device-{}", plain.collect::<String>()))
}

impl Machine for Reaches {
    fn ask(&mut self, app: &mut App, ask: &Ask) -> Result<(), String> {
        let mut what = None;
        if let Ask::Play { device, play } = ask {
            what = Some(match play {
                Play::Tag(_) => return self.shows(app, device),
                Play::Game => What::Game,
                Play::Front => {
                    if app.devices.board.device(device).is_some_and(|d| d.kind == Kind::Xbox) {
                        return Err("A single level can't be sent to an Xbox. Play the game itself there".to_owned());
                    }
                    let mission = app.mission_on(device).cloned();
                    What::Front(crate::play::Play::front_for(app, &folder(device), mission.as_ref())?)
                }
            });
        }
        let edits = matches!(what, Some(What::Front(_)));
        let root = self.does.places().root.clone();
        self.does.ask(ask, what, &sends(app, root))?;
        if let (Ask::Play { device, .. }, true) = (ask, edits) {
            self.edits.wants = Some(Want::of(device));
        }
        self.beats(true);
        Ok(())
    }

    fn poll(&mut self, app: &mut App, board: &mut Board) {
        // A picture is work for the device: the page says when it draws one,
        // which a covered window does not.
        let looked = app.devices.looked.as_ref().filter(|(_, at)| at.elapsed() < LOOKED);
        self.does.pictures(looked.map(|(device, _)| device.as_str()));
        let root = self.does.places().root.clone();
        self.does.poll(board, &sends(app, root));

        let there: Vec<(String, Option<PathBuf>)> =
            board.live.iter().map(|l| (l.device.clone(), self.does.socket(&l.device))).collect();
        let now = Now::of(app);
        if let Some(request) = self.edits.next(&now, &there, |id| board.run(id).is_some_and(|r| !r.failed())) {
            app.pairing.requests.push(request);
        }
        if let Some(walk) = app.devices.walk.take() {
            app.devices.walk = walked(app, board, &now, &there, walk);
        }
        for (live, (_, socket)) in board.live.iter_mut().zip(&there) {
            live.edits = now.edits && socket.is_some() && *socket == now.with;
        }
        let runs = board.runs.iter().any(|r: &Run| !r.failed());
        self.beats(runs || !board.live.is_empty() || board.looks || board.set_up.is_some());
    }
}

/// Puts the player where the camera was, once the level that was sent to a
/// device runs there and takes edits. The walk, while it is still waited for.
fn walked(app: &mut App, board: &Board, now: &Now, there: &[(String, Option<PathBuf>)], mut walk: Walk) -> Option<Walk> {
    if board.run(&walk.device).is_some_and(|run| !run.failed()) {
        (walk.begun, walk.since) = (true, Instant::now());
        return Some(walk);
    }
    // The run failed or was stopped, or the game there ended.
    if walk.begun && board.live(&walk.device).is_none() {
        return None;
    }
    if walk.since.elapsed() > TAKES_EDITS {
        if walk.begun {
            app.info("The level runs there, and you are at one of its own starts: the game did not take your place");
        }
        return None;
    }
    let socket = there.iter().find(|(id, _)| *id == walk.device).and_then(|(_, socket)| socket.as_ref());
    if !walk.begun || !now.edits || socket.is_none() || socket != now.with.as_ref() {
        return Some(walk);
    }
    // Nobody is in the level yet: it is asked again in a moment.
    let Ok(to) = PlayerMove::capture(app, walk.at, true) else { return Some(walk) };
    app.pairing.requests.push(Request::MovePlayer(to));
    None
}

/// The socket of the game this app is connected to.
fn connected_to(app: &App) -> Option<PathBuf> {
    match &app.pairing.resolver.current()?.endpoint {
        Endpoint::Unix(path) => Some(path.clone()),
        _ => None,
    }
}

/// How this app stands to a game, as far as a device's matters.
#[derive(Clone, Debug, Default, PartialEq)]
struct Now {
    /// The game it is connected to, or is connecting to.
    with: Option<PathBuf>,
    /// Another game is here, or on its way.
    busy: bool,
    /// The one it is connected to would take edits.
    takes: bool,
    /// Edits go to it.
    edits: bool,
}

impl Now {
    fn of(app: &App) -> Self {
        let with = connected_to(app);
        let said = app.pairing.published.as_ref();
        let answers = said.is_some_and(|p| p["state"] == "connected");
        Self {
            busy: with.is_none() && (app.pairing.resolver.current().is_some() || app.pairing.play_state != PlayState::Idle),
            takes: answers && said.is_some_and(|p| p["edit_refusal"].is_null()),
            edits: answers && said.is_some_and(|p| p["live_edits"] == true),
            with,
        }
    }
}

/// A device whose game is to take the edits made here.
#[derive(Clone, Debug)]
struct Want {
    device: String,
    /// It was asked to connect.
    asked: bool,
    /// When the game there first answered.
    since: Option<Instant>,
}

impl Want {
    fn of(device: &str) -> Self {
        Self { device: device.to_owned(), asked: false, since: None }
    }
}

/// Which game on a device the edits made here go to. A level that was played
/// there from here takes them; a game this app is connected to already is
/// never left for it.
#[derive(Debug, Default)]
struct Edits {
    wants: Option<Want>,
    /// The device's game it was connected to.
    with: Option<PathBuf>,
}

impl Edits {
    /// What this app's connection to a game is to do next. `there` are the
    /// games that run on devices, each with its socket here.
    fn next(&mut self, now: &Now, there: &[(String, Option<PathBuf>)], runs: impl Fn(&str) -> bool) -> Option<Request> {
        let is_there = |socket: &Path| there.iter().any(|(_, s)| s.as_deref() == Some(socket));
        if let Some(with) = self.with.take_if(|with| !is_there(with))
            && now.with.as_ref() == Some(&with)
        {
            return Some(Request::Unpair);
        }
        if let Some(with) = now.with.as_ref().filter(|with| is_there(with)) {
            self.with = Some(with.clone());
        }
        let want = self.wants.as_mut()?;
        if runs(&want.device) {
            return None;
        }
        let socket = there.iter().find(|(id, _)| *id == want.device).and_then(|(_, s)| s.as_ref());
        let late = want.since.get_or_insert_with(Instant::now).elapsed() > TAKES_EDITS;
        // The run failed, or was stopped; or somebody plays another game here.
        let Some(socket) = socket.filter(|s| !late && !now.busy && now.with.as_ref().is_none_or(|with| with == *s)) else {
            self.wants = None;
            return None;
        };
        if now.with.is_none() {
            let first = !std::mem::replace(&mut want.asked, true);
            return first.then(|| Request::PairSocket(Endpoint::Unix(socket.clone())));
        }
        if now.edits || now.takes {
            self.wants = None;
        }
        (!now.edits && now.takes).then_some(Request::Edit(true))
    }
}

const RESTS: u8 = 0;
const BEATS: u8 = 1;
const ENDS: u8 = 2;

/// Has the window draw now and then while there is something to follow. What a
/// device says comes on threads, and an idle window draws nothing.
struct Pulse {
    state: Arc<AtomicU8>,
    thread: Thread,
}

impl Pulse {
    fn new(wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        let state = Arc::new(AtomicU8::new(RESTS));
        let of = Arc::clone(&state);
        let beat = move || {
            loop {
                match of.load(Ordering::Acquire) {
                    ENDS => return,
                    BEATS => {
                        wake();
                        thread::sleep(BEAT);
                    }
                    _ => thread::park(),
                }
            }
        };
        let does = thread::Builder::new().name("devices-pulse".to_owned()).spawn(beat)?;
        Ok(Self { state, thread: does.thread().clone() })
    }

    fn beats(&self, on: bool) {
        let to = if on { BEATS } else { RESTS };
        if self.state.swap(to, Ordering::AcqRel) != to && on {
            self.thread.unpark();
        }
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        self.state.store(ENDS, Ordering::Release);
        self.thread.unpark();
    }
}

#[cfg(test)]
#[path = "device_machine_tests.rs"]
mod tests;
