//! The game that plays in Studio's page, as Studio knows it
//! (docs/apps/studio-web/web-play.md): what a press of Play, Pause, Stop and
//! Walk here asks, and what the page's host answers. The host runs the game
//! in a worker of its own; what goes to it is an [`Ask`], and what comes back
//! is one of [`Game`]'s `heard_*`. Nothing here draws, reads a clock or waits.

mod calls;
mod trial;
mod ways;

use serde_json::{Value, json};

pub use calls::{Eye, Place};
pub use trial::{Tag, Trial, TrialOp, Trying};
pub use ways::{Bots, GameType, Skill, Spawn, Way};

use calls::{Kind, Sent, Walk};
use try_range::Kind as TryKind;
use trial::Went;

/// What the page's host is to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// End the game that runs, if one does, and start this.
    Start(Start),
    Stop,
    /// The keys, the mouse and the pads go to the game, or come back.
    Focus(bool),
    /// The picture's size, in pixels.
    Size([u32; 2]),
    /// A call of the game's agent API, answered by [`Game::heard_answer`].
    Call { id: u32, method: &'static str, params: Value },
}

/// The level that is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    /// Its map file's name with no folder or ending.
    pub stem: String,
    pub mission: bool,
    /// A Forge map of it is open, and plays in its place.
    pub forge: bool,
}

/// A game to start.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub level: Level,
    pub way: Way,
    /// The game type of a round, and none on a mission.
    pub variant: Option<&'static str>,
    /// Who else plays the round: it is hosted as a lobby they join.
    pub bots: Option<Bots>,
    /// The round never ends: nobody plays it.
    pub endless: bool,
    /// The grid room is played, made over the level for what is tried.
    pub range: Option<Value>,
    pub size: [u32; 2],
}

impl Start {
    /// The game's own Forge is started, on the map that is open: the way that
    /// needs no game type.
    pub fn in_forge(&self) -> bool {
        self.level.forge && self.way == Way::Walk && self.range.is_none()
    }

    /// The setup the host's `playOptions` takes (web/src/halo2/studioPlay.ts).
    pub fn setup(&self) -> Value {
        let stem = if self.range.is_some() { try_range::LEVEL } else { &self.level.stem };
        let mut setup = json!({"stem": stem});
        if let Some(variant) = self.variant {
            setup["variant"] = json!(variant);
        }
        if let Some(bots) = self.bots {
            setup["bots"] = json!(bots.count);
            setup["skill"] = json!(bots.skill.name());
        }
        if self.in_forge() {
            setup["forge"] = json!(true);
        }
        if self.endless {
            setup["timeLimit"] = json!(0);
            setup["score"] = json!(0);
        }
        setup
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Off,
    /// On its way: the step it is at, and how much of that is done where that
    /// is known.
    Starting { words: String, share: Option<f32> },
    Running,
}

/// The game made ready from the disc, ahead of the first Play.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Ready {
    /// No disc is open.
    #[default]
    None,
    Making { words: String, share: Option<f32> },
    Done(String),
    Failed(String),
    /// This browser, or what is open, cannot play, and why.
    Off(String),
}

/// How the game is seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// Through the Spartan's eyes, who has the keys once the picture is
    /// clicked.
    #[default]
    Spartan,
    /// From Studio's own camera, with the tools over the picture.
    Free,
}

/// Something to tell the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Info(String),
    Bad(String),
}

/// The wait between the menu and the round the bots join.
#[derive(Clone, Copy, Debug, Default)]
struct Lobby {
    /// The World was in front as the first picture came.
    in_view: bool,
    next: f64,
    /// None before the first picture.
    until: Option<f64>,
}

#[derive(Debug, Default)]
pub struct Game {
    phase: Phase,
    ready: Ready,
    /// What a press of Play does.
    pub way: Way,
    pub game_type: GameType,
    /// The bots of the next round; none of them is no bots.
    pub bots: Bots,
    /// Where the next round or mission starts you.
    pub spawn: Spawn,
    view: View,
    paused: bool,
    focused: bool,
    /// How it was started last, for Restart.
    last: Option<Way>,
    size: Option<[u32; 2]>,
    walk: Option<Walk>,
    /// The Spartan is out of the level: it runs with nobody in it.
    nobody: bool,
    /// The first picture came, and it is the menu's: the bots are still to
    /// join the round it starts.
    lobby: Option<Lobby>,
    /// What is tried in the grid room, which is the game that runs then.
    trial: Option<Trial>,
    /// Why the last one ended by itself.
    ended: Option<(TryKind, Tag, String)>,
    /// The answers to calls somebody else made ([`Self::call_apart`]).
    apart: Vec<(u32, Result<Value, String>)>,
    calls: calls::Calls,
    asks: Vec<Ask>,
    said: Vec<Said>,
    /// How many games have ended or been replaced, so each has a number of
    /// its own.
    run: u32,
    /// The map the last one was started on.
    map: String,
}

const NOT_RUNNING: &str = "No game is running";

impl Game {
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn ready(&self) -> &Ready {
        &self.ready
    }

    pub fn running(&self) -> bool {
        self.phase == Phase::Running
    }

    pub fn starting(&self) -> bool {
        matches!(self.phase, Phase::Starting { .. })
    }

    pub fn paused(&self) -> bool {
        self.running() && self.paused
    }

    /// The keys and the mouse are the game's.
    pub fn focused(&self) -> bool {
        self.running() && self.focused
    }

    pub fn view(&self) -> View {
        self.view
    }

    /// The level runs with nobody in it.
    pub fn nobody(&self) -> bool {
        self.running() && self.nobody
    }

    /// Whether the game's picture stands where the level's does.
    pub fn shows(&self) -> bool {
        self.running()
    }

    /// Which game this is: another once one is started or has ended.
    pub fn run(&self) -> u32 {
        self.run
    }

    /// The map it was started on, by its file's name.
    pub fn map(&self) -> &str {
        &self.map
    }

    /// Why Play cannot be pressed.
    pub fn play_off(&self, level: Option<&Level>) -> Option<String> {
        self.ready_off().or_else(|| level.is_none().then(|| "Open a level first".to_owned()))
    }

    /// Why no game can be started at all.
    pub fn ready_off(&self) -> Option<String> {
        if let Ready::Off(why) = &self.ready {
            return Some(why.clone());
        }
        if self.ready == Ready::None {
            return Some("Open a disc image first".to_owned());
        }
        None
    }

    pub fn stop_off(&self) -> Option<&'static str> {
        (self.phase == Phase::Off).then_some(NOT_RUNNING)
    }

    pub fn running_off(&self) -> Option<&'static str> {
        (!self.running()).then_some(NOT_RUNNING)
    }

    /// The step the start is at, for the button and the status bar.
    pub fn step(&self) -> Option<(&str, Option<f32>)> {
        match (&self.phase, &self.ready) {
            (Phase::Starting { words, share }, _) | (Phase::Off, Ready::Making { words, share }) => Some((words.as_str(), *share)),
            _ => None,
        }
    }

    /// Start `level` the way that is picked; `place` is where the camera
    /// is, or for a round what [`Self::spawn`] says.
    pub fn play(&mut self, level: Level, place: Place, now: f64) {
        self.begin(self.way, level, place, now);
    }

    /// Where the next start, or a Restart (`again`), wants its place.
    pub fn starts_at(&self, again: bool) -> Spawn {
        let way = self.last.filter(|_| again).unwrap_or(self.way);
        if way == Way::Round { self.spawn } else { Spawn::Camera }
    }

    /// The way it was started last, over what the level is now.
    pub fn restart(&mut self, level: Level, place: Place, now: f64) {
        if let Some(trying) = self.trial.as_ref().map(|trial| trial.trying.clone()) {
            return self.try_it(level, trying, now);
        }
        self.begin(self.last.unwrap_or(self.way), level, place, now);
    }

    fn begin(&mut self, way: Way, level: Level, place: Place, now: f64) {
        let variant = (!level.mission && way != Way::Walk).then(|| self.game_type.name());
        let endless = !level.mission && way == Way::Free;
        let bots = (!level.mission && way == Way::Round && self.bots.count > 0).then_some(self.bots);
        self.start(Start { level, way, variant, bots, endless, range: None, size: self.pixels() }, place, now);
        self.last = Some(way);
    }

    fn pixels(&self) -> [u32; 2] {
        self.size.unwrap_or([1280, 720])
    }

    /// Try a tag in the grid room, over what `level` is now. The room is a
    /// game of its own: the one that runs ends.
    pub fn try_it(&mut self, level: Level, trying: Trying, now: f64) {
        let start = Start { endless: !level.mission, level, way: Way::Walk, variant: None, bots: None, range: Some(trying.room()), size: self.pixels() };
        self.start(start, Place::default(), now);
        self.walk = None;
        self.ended = None;
        self.trial = Some(Trial::new(trying));
    }

    pub fn trial(&self) -> Option<&Trial> {
        self.trial.as_ref()
    }

    /// The pane that shows the trial draws it this frame.
    pub fn trial_seen(&mut self) {
        if let Some(trial) = &mut self.trial {
            trial.seen();
        }
    }

    pub fn trial_does(&mut self, op: TrialOp) {
        if let Some(trial) = &mut self.trial {
            trial.does(op);
        }
    }

    /// Why the trial of `tag` as `kind` ended or did not start.
    pub fn trial_ended(&self, kind: TryKind, tag: &Tag) -> Option<&str> {
        self.ended.as_ref().filter(|(k, t, _)| *k == kind && t == tag).map(|(.., why)| why.as_str())
    }

    fn trial_ends(&mut self, why: String) {
        if let Some(Trial { trying, .. }) = self.trial.take() {
            self.ended = Some((trying.kind, trying.tag, why));
        }
        self.stop();
    }

    /// What `start` is made of is still on its way from the disc: it is asked
    /// for again.
    pub fn not_yet(&mut self, start: Start) {
        if self.starting() {
            self.asks.push(Ask::Start(start));
        }
    }

    fn start(&mut self, start: Start, place: Place, now: f64) {
        self.over();
        self.view = if start.way == Way::Free { View::Free } else { View::Spartan };
        self.walk = match start.way {
            Way::Walk => Some(Walk::to(place, now)),
            Way::Free => Some(Walk::away(place, now)),
            Way::Round if self.spawn == Spawn::Level => None,
            Way::Round => Some(Walk::to(place, now)),
        };
        self.map.clone_from(&start.level.stem);
        self.lobby = start.bots.map(|_| Lobby::default());
        self.phase = Phase::Starting { words: "Starting the game".to_owned(), share: None };
        self.asks.push(Ask::Start(start));
    }

    pub fn stop(&mut self) {
        if self.phase != Phase::Off {
            self.over();
            self.asks.push(Ask::Stop);
        }
    }

    /// Nothing of a game is left.
    fn over(&mut self) {
        self.run += 1;
        self.phase = Phase::Off;
        self.paused = false;
        self.focused = false;
        self.walk = None;
        self.nobody = false;
        self.lobby = None;
        self.trial = None;
        self.calls = calls::Calls::default();
        self.apart.clear();
        // What was still to be asked of it goes with it.
        self.asks.clear();
    }

    /// The simulation stands still, or goes on; its picture stays.
    pub fn pause(&mut self, on: bool) {
        if self.running() && on != self.paused {
            self.call(Kind::Pause(on), "sim.mount", json!({"mounted": !on}));
        }
    }

    /// Put the Spartan where the camera is, and look through his eyes.
    pub fn walk_here(&mut self, place: Place, now: f64) {
        if self.running() && self.trial.is_none() {
            self.walk = Some(Walk::to(place, now));
            self.see(View::Spartan);
        }
    }

    /// Nobody meets the Spartan and nothing can hurt him, and he stays where
    /// he was put; or he is as any other again.
    fn unseen(&mut self, on: bool) {
        for name in calls::UNSEEN {
            self.call(Kind::Other("The empty level"), "cheat.set", json!({"name": name, "value": on}));
        }
    }

    /// The Spartan's eyes, or Studio's camera. A level with nobody in it has
    /// no eyes to look through: [`Self::walk_here`] puts him in first.
    pub fn see(&mut self, view: View) {
        if !self.running() || self.trial.is_some() || view == self.view || (view == View::Spartan && self.nobody && self.walk.is_none()) {
            return;
        }
        self.view = view;
        match view {
            View::Free => self.focus(false),
            View::Spartan => {
                self.calls.eye = None;
                self.call(Kind::Other("The view"), "render.view", json!({"reset": true}));
            }
        }
    }

    /// Give the game the keys and the mouse, or take them back. The host says
    /// when it has ([`Self::heard_focus`]).
    pub fn focus(&mut self, on: bool) {
        if self.running() && on != self.focused {
            self.asks.push(Ask::Focus(on));
        }
    }

    /// The room the picture has, in pixels.
    pub fn room(&mut self, size: [u32; 2]) {
        let size = size.map(|v| v.max(1));
        if self.size.replace(size) != Some(size) && self.phase != Phase::Off {
            self.asks.push(Ask::Size(size));
        }
    }

    /// Studio's camera, each frame: the game is seen from it in a free view.
    pub fn look(&mut self, eye: Eye, now: f64) {
        if !self.running() || self.view != View::Free || self.calls.looks_away(now) || self.calls.eye == Some(eye) {
            return;
        }
        // The first places the view, and each after it moves it.
        let method = if self.calls.eye.is_some() { "render.view.live" } else { "render.view" };
        self.call(Kind::Look(eye), method, eye.params());
    }

    /// The hour the level's picture stands at: the game's sun goes with it.
    pub fn hour(&mut self, hour: Option<f32>) {
        if !self.running() || self.trial.is_some() || self.calls.hour == hour || self.calls.waits(|kind| matches!(kind, Kind::Hour(_))) {
            return;
        }
        let params = hour.map_or_else(|| json!({"reset": true}), |time| json!({"time": time}));
        self.call(Kind::Hour(hour), "render.sun", params);
    }

    /// Once a frame: a Spartan who was not there yet is asked for again.
    pub fn tick(&mut self, now: f64) {
        if let Some(trial) = &mut self.trial {
            if trial.left() {
                return self.stop();
            }
            if self.phase == Phase::Running
                && let Some((method, params)) = trial.call(now)
            {
                self.call(Kind::Trial, method, params);
            }
            return;
        }
        if self.lobby.is_some_and(|lobby| lobby.until.is_some() && now >= lobby.next) && !self.calls.waits(|kind| *kind == Kind::Lobby) {
            self.call(Kind::Lobby, "session.status", json!({}));
        }
        if !self.running() || self.calls.waits(|kind| matches!(kind, Kind::Walk(_))) {
            return;
        }
        let Some(walk) = self.walk.filter(|walk| now >= walk.next) else { return };
        let params = walk.params();
        self.call(Kind::Walk(walk), "sim.state.set", params);
    }

    fn call(&mut self, kind: Kind, method: &'static str, params: Value) -> u32 {
        let id = self.calls.send(kind);
        self.asks.push(Ask::Call { id, method, params });
        id
    }

    /// A call this knows nothing of, and its number: [`Self::answer`] has what
    /// came back. None is made while no game runs.
    pub fn call_apart(&mut self, method: &'static str, params: Value) -> Option<u32> {
        self.running().then(|| self.call(Kind::Apart, method, params))
    }

    /// The answer to the call `id` of [`Self::call_apart`], once it is here;
    /// taken once.
    pub fn answer(&mut self, id: u32) -> Option<Result<Value, String>> {
        let at = self.apart.iter().position(|(asked, _)| *asked == id)?;
        Some(self.apart.swap_remove(at).1)
    }

    /// What the page is to do, in order; taken once.
    pub fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// What to tell the person; taken once.
    pub fn take_said(&mut self) -> Vec<Said> {
        std::mem::take(&mut self.said)
    }

    pub fn heard_ready(&mut self, state: &str, words: String, share: Option<f32>) {
        self.ready = match state {
            "making" => Ready::Making { words, share },
            "ready" => Ready::Done(words),
            "failed" => {
                self.said.push(Said::Bad(format!("The game was not made ready: {words}. Play tries again")));
                Ready::Failed(words)
            }
            _ => Ready::Off(words),
        };
    }

    pub fn heard_step(&mut self, words: String, share: Option<f32>) {
        if self.starting() {
            self.phase = Phase::Starting { words, share };
        }
    }

    pub fn heard_note(&mut self, text: String) {
        self.said.push(Said::Info(text));
    }

    /// The first picture came. `in_view`: the World is in front, so the
    /// Spartan has the keys at once.
    pub fn heard_started(&mut self, in_view: bool, now: f64) {
        if !self.starting() {
            return;
        }
        // A round with bots starts at the menu: its lobby is made there.
        if let Some(lobby) = &mut self.lobby {
            *lobby = Lobby { in_view, next: now, until: Some(now + calls::LOBBY) };
            self.phase = Phase::Starting { words: "The bots join".to_owned(), share: None };
            return;
        }
        self.runs(in_view, now);
    }

    fn runs(&mut self, in_view: bool, now: f64) {
        self.phase = Phase::Running;
        if let Some(walk) = &mut self.walk {
            walk.from(now);
        }
        if in_view && self.view == View::Spartan && self.trial.is_none() {
            self.focus(true);
        }
    }

    /// Whether the round the bots joined has begun.
    fn heard_lobby(&mut self, got: &Result<Value, String>, now: f64) {
        let Some(lobby) = &mut self.lobby else { return };
        if got.as_ref().is_ok_and(|status| status["phase"] == "gameplay") {
            let in_view = lobby.in_view;
            self.lobby = None;
            return self.runs(in_view, now);
        }
        lobby.next = now + calls::RETRY;
        if lobby.until.is_some_and(|until| now > until) {
            self.said.push(Said::Bad("The round with bots did not start. Play it without them, or try again".to_owned()));
            self.stop();
        }
    }

    /// It ended by itself, with why when it did not mean to.
    pub fn heard_ended(&mut self, why: Option<String>) {
        if self.phase == Phase::Off {
            return;
        }
        if let Some(why) = why {
            if self.trial.is_some() {
                return self.trial_ends(why);
            }
            self.said.push(Said::Bad(why));
        }
        self.over();
    }

    pub fn heard_focus(&mut self, on: bool) {
        self.focused = on;
    }

    /// The answer to a call, or why there is none. One of a game before this
    /// is nobody's.
    pub fn heard_answer(&mut self, id: u32, got: Result<Value, String>, now: f64) {
        let Some(Sent { kind, .. }) = self.calls.landed(id) else { return };
        match (kind, got) {
            (Kind::Pause(on), Ok(_)) => self.paused = on,
            (Kind::Look(eye), Ok(_)) => self.calls.eye = Some(eye),
            // A view refused is placed again a moment later.
            (Kind::Look(_), Err(_)) => {
                self.calls.eye = None;
                self.calls.look_after = now + calls::RETRY;
            }
            (Kind::Hour(hour), got) => {
                self.calls.hour = hour;
                if let Err(why) = got {
                    self.said.push(Said::Bad(format!("The game's sun stays where it was: {why}")));
                }
            }
            (Kind::Walk(sent), Ok(_)) => {
                let away = sent.away;
                // One asked for since is still on its way.
                if self.walk.is_some_and(|walk| walk.goes_as(&sent)) {
                    self.walk = None;
                }
                // He is held out there before the next tick, and let go only
                // once he stands in the level again.
                if away != self.nobody {
                    self.nobody = away;
                    self.unseen(away);
                }
            }
            (Kind::Walk(_), Err(why)) => {
                // The Spartan is made some ticks into the level.
                if self.walk.as_mut().is_some_and(|walk| !walk.again(now)) {
                    let away = self.walk.take().is_some_and(|walk| walk.away);
                    let what = if away { "taken out of the level" } else { "put there" };
                    self.said.push(Said::Bad(format!("The Spartan could not be {what}: {why}")));
                }
            }
            (Kind::Pause(on), Err(why)) => {
                let what = if on { "pause" } else { "go on" };
                self.said.push(Said::Bad(format!("The game would not {what}: {why}")));
            }
            (Kind::Apart, got) => self.apart.push((id, got)),
            (Kind::Lobby, got) => self.heard_lobby(&got, now),
            (Kind::Trial, got) => {
                let Some(trial) = &mut self.trial else { return };
                let was = trial.live();
                if let Went::Ends(why) = trial.heard(got, now) {
                    return self.trial_ends(why);
                }
                // The Spartan has it: the keys go with it.
                if trial.live() && !was {
                    self.focus(true);
                }
            }
            (Kind::Other(what), Err(why)) => self.said.push(Said::Bad(format!("{what} could not be changed: {why}"))),
            (Kind::Other(_), Ok(_)) => {}
        }
    }
}

#[cfg(test)]
mod tests;
