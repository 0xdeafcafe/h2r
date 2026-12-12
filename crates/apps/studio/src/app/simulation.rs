//! The superbounce simulation of the Playtests and Simulations panel
//! (docs/apps/studio/playtest.md, "The superbounce simulation"): the
//! spots to prove and a Run that has the game seat bots and try each spot
//! with its own Spartan (`superbounce.verify {seats}`,
//! docs/extensions/agent/agent-api-world.md), polled as it runs.
//!
//! Studio picks the spots from the bots' data of the open map
//! ([`choose`]) and names them to the game by where they stand
//! (`near`), because the scan's order is the game's. Each poll of
//! `superbounce.verify_status` becomes the table's rows ([`rows`]) and the
//! posts' colours in the World: a spot a Spartan is trying reads
//! training, one that bounced proven, one that never did failed. Nothing
//! is written until Save (`superbounce.verify_save`).
//!
//! Every call to the game is made on its own thread, so a slow or paused
//! game never stalls the window; [`App::poll_simulation`] runs once a
//! frame and keeps one call in flight.
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use agent_proto::superbounce::{self as wire, VerifyReport};
use agent_proto::{CallError, Client, Endpoint};
use scenario_edit::nav_view::{BotNav, NavPick, SpotKind, SpotState};
use serde_json::{Value, json};

use super::App;

/// The most Spartans a run seats: a game seats 15 bots (`bots.add`).
pub const MAX_SEATS: u32 = 15;
/// The default: as many as the game has room for.
pub const DEFAULT_SEATS: u32 = MAX_SEATS;
/// The most trials the game plans a batch (`superbounce_verify::plan`) and
/// how many each spot gets by default, which cap the spots of a run.
const MAX_TRIALS: usize = wire::VERIFY_MAX_TRIALS;
const TRIALS_CROUCH: usize = 6;
const TRIALS_BOUNCE: usize = 15;
/// How often the status is asked for, and a refused start retried.
const POLL: Duration = Duration::from_millis(400);
const RETRY: Duration = Duration::from_secs(1);
/// How long a start waits for the game: one Run launched, and one meeting
/// a game already running.
const WAIT_LAUNCHED: Duration = Duration::from_secs(240);
const WAIT_RUNNING: Duration = Duration::from_secs(15);
/// How far the camera frames a spot.
const FRAME_RADIUS: f32 = 3.0;
/// Failed polls in a row that end a run.
const LOST: u32 = 6;

/// Which spots a run tries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every spot not proven yet.
    Unproven,
    /// Every spot of the kind.
    All,
    /// The spot selected in the World.
    Selected,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::Unproven, Scope::All, Scope::Selected];

    pub const fn label(self) -> &'static str {
        match self {
            Scope::Unproven => "Unproven spots",
            Scope::All => "All known spots",
            Scope::Selected => "Selected spot",
        }
    }
}

/// What a run tries: a strip fallen onto, or a crouch spot walked into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bounce,
    Chain,
    Monster,
    Crouch,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Bounce, Kind::Chain, Kind::Monster, Kind::Crouch];

    pub const fn label(self) -> &'static str {
        match self {
            Kind::Bounce => "Drops",
            Kind::Chain => "Chains",
            Kind::Monster => "Monster",
            Kind::Crouch => "Crouch",
        }
    }

    /// `superbounce.verify`'s `kind`.
    pub const fn verify(self) -> &'static str {
        match self {
            Kind::Bounce | Kind::Chain | Kind::Monster => "drop",
            Kind::Crouch => "crouch",
        }
    }

    const fn spot_kind(self) -> SpotKind {
        match self {
            Kind::Bounce | Kind::Chain | Kind::Monster => SpotKind::Bounce,
            Kind::Crouch => SpotKind::Crouch,
        }
    }

    pub const fn per_spot(self) -> usize {
        match self {
            Kind::Bounce | Kind::Chain => TRIALS_BOUNCE,
            Kind::Monster => 75,
            Kind::Crouch => TRIALS_CROUCH,
        }
    }

    /// The most spots one run holds.
    pub const fn most(self) -> usize {
        MAX_TRIALS / self.per_spot()
    }
}

/// How a spot stands in the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// No Spartan has tried it.
    Waiting,
    /// A Spartan is trying it, or some tries are in.
    Trying,
    Proven,
    Inconclusive,
    Failed,
}

impl Mark {
    pub const fn label(self) -> &'static str {
        match self {
            Mark::Waiting => "waiting",
            Mark::Trying => "trying",
            Mark::Proven => "proven",
            Mark::Failed => "failed",
            Mark::Inconclusive => "no test",
        }
    }

    /// The state its post takes in the World; none while it waits.
    pub const fn spot_state(self) -> Option<SpotState> {
        match self {
            Mark::Waiting | Mark::Inconclusive => None,
            Mark::Trying => Some(SpotState::Training),
            Mark::Proven => Some(SpotState::Proven),
            Mark::Failed => Some(SpotState::Failed),
        }
    }
}

/// A spot of the run: its place in the bots' data and where it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub spot: usize,
    pub stand: [f32; 3],
}

/// One line of the results table.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Index into the bots' data of the open map.
    pub spot: usize,
    pub stand: [f32; 3],
    pub tries: u32,
    pub planned: u32,
    pub mark: Mark,
    /// The best trial, in words; empty before one landed.
    pub best: String,
    pub stats: wire::VerifySpotResult,
}

/// Where a run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    /// Asking the game to start it, until the game is up and says yes.
    Waiting,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl Phase {
    pub const fn active(self) -> bool {
        matches!(self, Phase::Waiting | Phase::Running)
    }
}

/// One Spartan, as the game reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct Spartan {
    pub name: String,
    pub spot: Option<usize>,
    pub phase: Option<String>,
    pub done: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Start,
    Status,
    Cancel,
    Save,
    /// Turn the game's Superbounce mode on (`superbounce.set {on: true}`),
    /// so the map's spots are scanned.
    Mode,
}

struct Inflight {
    what: What,
    rx: Receiver<Result<Value, String>>,
}

/// The panel's simulation: its choices and the run's state.
pub struct Sim {
    pub kind: Kind,
    pub scope: Scope,
    pub seats: u32,
    pub speed: u8,
    pub chain: u32,
    pub page: usize,
    pub run_kind: Kind,
    pub goal: u32,
    pub highlight: Option<wire::VerifyFlight>,
    pub playing: bool,
    pub cursor: f32,
    pub replay_speed: u8,
    job: Option<u32>,
    original: std::collections::BTreeMap<usize, SpotState>,
    map: String,
    pub phase: Phase,
    /// The line over the table: what the run waits for or has done.
    pub status: String,
    pub targets: Vec<Target>,
    /// Spots the choice left out for the game's trial cap.
    pub left_out: usize,
    pub rows: Vec<Row>,
    pub spartans: Vec<Spartan>,
    pub done: usize,
    pub total: usize,
    pub saved: Option<String>,
    /// The mode was asked for this run (or the game started in it), so the
    /// scan is being waited for and not asked for again.
    mode_asked: bool,
    inflight: Option<Inflight>,
    want: Option<What>,
    started: Option<Instant>,
    deadline: Duration,
    last: Option<Instant>,
    misses: u32,
}

impl Default for Sim {
    fn default() -> Self {
        Sim {
            kind: Kind::Bounce,
            scope: Scope::Unproven,
            seats: DEFAULT_SEATS,
            speed: 1,
            chain: 3,
            page: 0,
            run_kind: Kind::Bounce,
            goal: 1,
            highlight: None,
            playing: false,
            cursor: 0.0,
            replay_speed: 1,
            job: None,
            original: Default::default(),
            map: String::new(),
            phase: Phase::Idle,
            status: String::new(),
            targets: Vec::new(),
            left_out: 0,
            rows: Vec::new(),
            spartans: Vec::new(),
            done: 0,
            total: 0,
            saved: None,
            mode_asked: false,
            inflight: None,
            want: None,
            started: None,
            deadline: WAIT_LAUNCHED,
            last: None,
            misses: 0,
        }
    }
}

impl Sim {
    pub fn busy(&self) -> bool {
        self.phase.active() || self.inflight.is_some() || self.want.is_some()
    }

    /// Whether Save has verdicts to write: a finished run with a proven or
    /// failed spot, not yet written.
    pub fn can_save(&self) -> bool {
        self.phase == Phase::Done
            && self.saved.is_none()
            && !self.busy()
            && self
                .rows
                .iter()
                .any(|r| matches!(r.mark, Mark::Proven | Mark::Failed))
    }

    /// How many spots have proven.
    pub fn proven(&self) -> usize {
        self.rows.iter().filter(|r| r.mark == Mark::Proven).count()
    }

    /// What the game answered to a start that it refused. A game with no
    /// spot scan yet is not a failure: the mode is turned on (once) and the
    /// start retried until the scan is ready. Anything else is shown as the
    /// game said it and retried until the wait ends.
    fn start_refused(&mut self, said: String) {
        if is_no_scan(&said) {
            self.status = SCANNING.into();
            if !self.mode_asked {
                self.mode_asked = true;
                self.want = Some(What::Mode);
            }
        } else {
            self.status = said;
        }
    }

    fn fail(&mut self, why: impl Into<String>) {
        self.want = None;
        self.phase = Phase::Failed;
        self.status = why.into();
        self.spartans.clear();
    }
}

/// The step shown while the map's spots are scanned.
const SCANNING: &str = "Scanning the map for spots...";

/// Whether the game's refusal is that it has not scanned the map yet.
pub fn is_no_scan(said: &str) -> bool {
    said.contains("no spot scan")
}

/// `superbounce.set`'s params for a run: the mode forced on.
pub fn mode_params() -> Value {
    json!({"on": true})
}

/// A refusal or a lost call in plain words, with what to press.
pub fn plain_failure(said: &str) -> String {
    let said = said.trim();
    if said.contains("connecting to the game") || said.contains("the game is not paired") {
        "Studio lost the game. Start the game again, then press Run.".into()
    } else if said.is_empty() {
        "The run stopped. Press Run to try again.".into()
    } else {
        let end = if said.ends_with(['.', '!', '?']) {
            ""
        } else {
            "."
        };
        format!("{said}{end} Press Run to try again.")
    }
}

/// How many spots of the table have all their tries in.
fn tried(rows: &[Row]) -> usize {
    rows.iter()
        .filter(|r| matches!(r.mark, Mark::Proven | Mark::Failed))
        .count()
}

/// The spots of `nav` a run of `kind` over `scope` tries, best score
/// first, as indices into `nav.spots`, and how many more the game's trial
/// cap left out. `selected` is the spot picked in the World.
pub fn choose(
    nav: &BotNav,
    kind: Kind,
    scope: Scope,
    selected: Option<usize>,
) -> (Vec<usize>, usize) {
    choose_page(nav, kind, scope, selected, 0)
}

pub fn choose_page(
    nav: &BotNav,
    kind: Kind,
    scope: Scope,
    selected: Option<usize>,
    page: usize,
) -> (Vec<usize>, usize) {
    let mut all: Vec<usize> = nav
        .spots
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            s.kind() == kind.spot_kind()
                && match scope {
                    Scope::Unproven => s.state() != SpotState::Proven,
                    Scope::All => true,
                    Scope::Selected => selected == Some(*i),
                }
        })
        .map(|(i, _)| i)
        .collect();
    all.sort_by(|a, b| {
        let (a, b) = (&nav.spots[*a], &nav.spots[*b]);
        let rank = if kind == Kind::Monster {
            b.launch.total_cmp(&a.launch)
        } else {
            std::cmp::Ordering::Equal
        };
        rank.then_with(|| b.score.total_cmp(&a.score))
    });
    let most = kind.most();
    let left = all.len().saturating_sub(most);
    let start = page.min(all.len().saturating_sub(1) / most) * most;
    all.drain(..start);
    all.truncate(most);
    (all, left)
}

/// `superbounce.verify`'s params for a run: the spots by where they
/// stand, `seats` Spartans, and nothing written until Save.
pub fn verify_params(kind: Kind, seats: u32, goal: u32, stands: &[[f32; 3]]) -> Value {
    let mut params = json!({
        "kind": kind.verify(), "near": stands, "nearest_only": true,
        "seats": seats.min(stands.len() as u32).clamp(1, MAX_SEATS),
        "brief": true, "save": false,
    });
    if kind != Kind::Crouch {
        params["follow_rise"] = json!(true);
        params["carry"] = json!(0.38);
        params["across"] = json!([-0.08, -0.04, 0.0, 0.04, 0.08]);
        params["heights"] = json!([3.40, 3.45, 3.50]);
        if kind == Kind::Monster {
            // Sample neighbouring contact points along the strip as well.
            params["heights"] = json!([3.36, 3.40, 3.45, 3.50, 3.56]);
            params["along"] = json!([-0.1, 0.0, 0.1]);
        } else if kind == Kind::Chain {
            params["chain"] = json!(goal.clamp(2, wire::VERIFY_MAX_CHAIN));
        }
    }
    params
}

/// How far (world units) a reported spot's stand may be from a target's to
/// be it: the game matches the same way (`plan::NEAR`).
const MATCH: f32 = 0.2;

fn target_for<'a>(
    targets: &'a [Target],
    stand: [f32; 3],
    used: &std::collections::BTreeSet<usize>,
) -> Option<&'a Target> {
    let d = |t: &Target| {
        (0..3)
            .map(|i| (t.stand[i] - stand[i]).powi(2))
            .sum::<f32>()
            .sqrt()
    };
    targets
        .iter()
        .filter(|t| !used.contains(&t.spot))
        .map(|t| (d(t), t))
        .filter(|(d, _)| *d <= MATCH)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, t)| t)
}

/// The best trial of a spot in words: a drop's launch and the height it
/// fell from, a crouch's distance out.
pub fn best_text(kind: Kind, best: Option<&wire::VerifyBest>) -> String {
    let Some(b) = best else {
        return String::new();
    };
    match (kind, b.launch, b.height, b.distance) {
        (Kind::Bounce | Kind::Monster | Kind::Chain, Some(v), Some(h), _) => {
            format!("launch {v:.1} from {h:.1}")
        }
        (Kind::Bounce | Kind::Monster | Kind::Chain, Some(v), None, _) => format!("launch {v:.1}"),
        (Kind::Crouch, _, _, Some(d)) => format!("primed {d:.1} out"),
        _ => format!("trial {}", b.trial),
    }
}

/// The table's rows for a report: one per spot of the run, in the game's
/// order. A spot the report names that is not a target is left out.
pub fn rows(kind: Kind, report: &VerifyReport, targets: &[Target]) -> Vec<Row> {
    let mut used = std::collections::BTreeSet::new();
    report
        .results
        .iter()
        .filter_map(|r| {
            let spot = report.spots.get(r.spot)?;
            let target = targets
                .get(r.spot)
                .filter(|t| t.stand == spot.stand && !used.contains(&t.spot))
                .or_else(|| target_for(targets, spot.stand, &used))?;
            used.insert(target.spot);
            let mark = match r.status.as_str() {
                "proven" => Mark::Proven,
                "failed" => Mark::Failed,
                _ if report.state != "running" || (r.trials > 0 && r.trials == r.planned) => {
                    Mark::Inconclusive
                }
                _ if r.running || r.trials > 0 => Mark::Trying,
                _ => Mark::Waiting,
            };
            Some(Row {
                spot: target.spot,
                stand: spot.stand,
                tries: r.trials,
                planned: r.planned,
                mark,
                best: best_text(kind, r.best.as_ref()),
                stats: r.clone(),
            })
        })
        .collect()
}

/// The posts' new states for the rows: one `(spot, state)` per row that
/// is no longer waiting.
pub fn colours(rows: &[Row]) -> Vec<(usize, SpotState)> {
    rows.iter()
        .filter_map(|r| r.mark.spot_state().map(|s| (r.spot, s)))
        .collect()
}

/// One call to the game on its own thread.
fn spawn_call(
    endpoint: Endpoint,
    method: &'static str,
    params: Value,
) -> Receiver<Result<Value, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let call = || -> Result<Value, String> {
            let mut client = Client::connect_with_timeout(&endpoint, Some(Duration::from_secs(5)))
                .map_err(|e| format!("connecting to the game at {endpoint}: {e}"))?;
            client
                .set_timeout(Some(Duration::from_secs(10)))
                .map_err(|e| format!("{endpoint}: {e}"))?;
            client.call(method, params).map_err(|e| match e {
                CallError::Rpc(e) => e.message,
                e => format!("{method}: {e}"),
            })
        };
        let _ = tx.send(call());
    });
    rx
}

impl App {
    /// Launch the open level in the game type the readiness check calls
    /// `name` (`game.play {mode: "launch", variant}`): a fresh start as a
    /// normal game.
    pub fn launch_game_type(&mut self, name: &str) -> Result<String, String> {
        use crate::play::mode::Mode;
        let key = match Mode::for_game_type(name) {
            Some(Mode::GameType(k) | Mode::Script(k)) => k,
            _ => return Err(format!("no game type named {name} to launch")),
        };
        crate::api::game_link::launch_variant(self, Some(&key))
            .map(|_| key)
            .map_err(|e| e.message)
    }

    /// Start a run: the chosen spots tried by `seats` Spartans. Unless the
    /// game Studio is paired with was already launched with bots seated, the
    /// level is launched in Superbounce with them (replacing the game at
    /// rest in the World), and the run starts when it is up.
    pub fn sim_run(&mut self) -> Result<(), String> {
        if self.sim.busy() {
            return Err("a simulation is running".into());
        }
        if self.session.map_name().is_none() {
            return Err("open a level to simulate it".into());
        }
        let Some(nav) = self.session.bot_nav() else {
            return Err("the bots' data of this level is still loading".into());
        };
        let selected = match self.session.selected_nav() {
            Some(NavPick::Spot(i)) => Some(i),
            _ => None,
        };
        let kind = self.sim.kind;
        let (picked, left) = choose_page(nav, kind, self.sim.scope, selected, self.sim.page);
        if picked.is_empty() {
            return Err(match self.sim.scope {
                Scope::Selected => format!(
                    "select a {} spot in the World first",
                    kind.spot_kind().name()
                ),
                Scope::Unproven => format!("every {} spot is proven", kind.spot_kind().name()),
                Scope::All => format!("the level has no {} spots", kind.spot_kind().name()),
            });
        }
        let targets: Vec<Target> = picked
            .iter()
            .map(|&spot| Target {
                spot,
                stand: nav.spots[spot].stand,
            })
            .collect();
        let sim = &mut self.sim;
        sim.original = targets
            .iter()
            .map(|t| (t.spot, nav.spots[t.spot].state()))
            .collect();
        sim.map = self.session.map_name().unwrap_or_default().to_owned();
        sim.targets = targets;
        sim.run_kind = kind;
        sim.goal = if kind == Kind::Chain {
            sim.chain.clamp(2, wire::VERIFY_MAX_CHAIN)
        } else {
            1
        };
        sim.job = None;
        sim.highlight = None;
        sim.cursor = 0.0;
        sim.playing = false;
        sim.left_out = left;
        sim.rows.clear();
        sim.spartans.clear();
        sim.done = 0;
        sim.total = 0;
        sim.saved = None;
        sim.misses = 0;
        sim.last = None;
        sim.inflight = None;
        sim.want = None;
        sim.mode_asked = false;
        sim.started = Some(Instant::now());
        sim.phase = Phase::Waiting;
        let seats = sim.seats.min(sim.targets.len() as u32).clamp(1, MAX_SEATS);
        // The game at rest, or one launched with no bots, cannot seat
        // Spartans (`bots` need a hosted game): the run launches the
        // level in Superbounce with them seated, in the World's one view.
        // Only a game that was launched with bots is asked at once.
        if crate::api::preview::paired(self).is_ok()
            && self.pairing.bots_seated
            && self.pairing.sim_speed == self.sim.speed
        {
            self.sim.deadline = WAIT_RUNNING;
            self.sim.status = "Asking the game...".into();
        } else {
            self.sim.deadline = WAIT_LAUNCHED;
            self.sim.status = "Starting the game with the Spartans seated...".into();
            // The game type turns the mode on itself.
            self.sim.mode_asked = true;
            self.pairing.bots_next = Some(seats as u8);
            self.pairing.sim_speed_next = Some(self.sim.speed);
            if let Err(e) =
                crate::api::game_link::launch_variant(self, Some(crate::play::mode::SUPERBOUNCE))
            {
                self.pairing.bots_next = None;
                self.sim.fail(e.message);
            }
        }
        Ok(())
    }

    /// Stop the run: the game lets go of every Spartan and writes nothing.
    pub fn sim_cancel(&mut self) {
        match self.sim.phase {
            Phase::Waiting
                if self
                    .sim
                    .inflight
                    .as_ref()
                    .is_some_and(|f| f.what == What::Start) =>
            {
                self.sim.want = Some(What::Cancel);
            }
            Phase::Waiting => {
                self.sim.want = None;
                self.sim.phase = Phase::Cancelled;
                self.sim.status = "Cancelled before the game answered".into();
            }
            Phase::Running => self.sim.want = Some(What::Cancel),
            _ => {}
        }
    }

    /// Write the finished run's verdicts to the bots' files.
    pub fn sim_save(&mut self) {
        if self.sim.can_save() {
            self.sim.want = Some(What::Save);
        }
    }

    /// Frame spot `i` of the bots' data in the World and select it.
    pub fn sim_frame(&mut self, spot: usize) {
        let Some(stand) = self
            .session
            .bot_nav()
            .and_then(|b| b.spots.get(spot))
            .map(|s| s.stand)
        else {
            return;
        };
        self.session.select_nav(Some(NavPick::Spot(spot)));
        let to = crate::camera::frame_sphere(self.session.camera(), stand, FRAME_RADIUS);
        *self.session.camera_mut() = to;
    }

    /// Once a frame: take a finished call's answer, and make the next call
    /// the run is due.
    pub fn poll_simulation(&mut self) {
        let answer = match &self.sim.inflight {
            None => None,
            Some(f) => match f.rx.try_recv() {
                Ok(r) => Some((f.what, r)),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Some((f.what, Err("the call was lost".into()))),
            },
        };
        if let Some((what, result)) = answer {
            self.sim.inflight = None;
            self.sim_answer(what, result);
        }
        if self.sim.inflight.is_some() {
            return;
        }
        let due =
            |last: Option<Instant>, every: Duration| last.is_none_or(|t| t.elapsed() >= every);
        let (what, method, params) = match (self.sim.want, self.sim.phase) {
            (Some(What::Cancel), Phase::Running) => (
                What::Cancel,
                wire::VERIFY_CANCEL,
                json!({"job": self.sim.job, "brief": true}),
            ),
            (Some(What::Save), Phase::Done) => {
                (What::Save, wire::VERIFY_SAVE, json!({"job": self.sim.job}))
            }
            (Some(What::Mode), Phase::Waiting) => {
                (What::Mode, crate::play::SUPERBOUNCE_SET, mode_params())
            }
            (_, Phase::Waiting) if due(self.sim.last, RETRY) => {
                if self
                    .sim
                    .started
                    .is_some_and(|t| t.elapsed() > self.sim.deadline)
                {
                    let why = if self.sim.status == SCANNING {
                        "The map's spots were not scanned in time. Press Run to try again."
                            .to_owned()
                    } else {
                        plain_failure(&format!(
                            "The game did not take the run ({})",
                            self.sim.status
                        ))
                    };
                    self.sim.fail(why);
                    return;
                }
                let stands: Vec<[f32; 3]> = self.sim.targets.iter().map(|t| t.stand).collect();
                let params =
                    verify_params(self.sim.run_kind, self.sim.seats, self.sim.goal, &stands);
                (What::Start, wire::VERIFY, params)
            }
            (_, Phase::Running) if due(self.sim.last, POLL) => {
                (What::Status, wire::VERIFY_STATUS, json!({"brief": true}))
            }
            _ => return,
        };
        self.sim.last = Some(Instant::now());
        match crate::api::preview::paired(self) {
            Ok((endpoint, false)) => {
                self.sim.want = None;
                self.sim.inflight = Some(Inflight {
                    what,
                    rx: spawn_call(endpoint, method, params),
                });
            }
            Ok((_, true)) => {
                if self.sim.phase == Phase::Waiting {
                    self.sim.status = "The game is paused: resume it to start the run".into();
                }
            }
            Err(_) if what == What::Save => {
                self.sim.want = None;
                self.sim.status = "Save needs the game that ran these trials".into();
            }
            Err(_) if self.sim.phase == Phase::Running => self.sim_lost("the game is not paired"),
            // A game being launched is not paired yet.
            Err(_) => {}
        }
    }

    fn sim_lost(&mut self, why: &str) {
        self.sim.misses += 1;
        if self.sim.misses >= LOST {
            self.sim
                .fail(plain_failure(&format!("The run was lost ({why})")));
        }
    }

    fn sim_answer(&mut self, what: What, result: Result<Value, String>) {
        match (what, result) {
            (What::Start, Ok(v)) => {
                let seats = v["seats"].as_array().map_or(0, Vec::len);
                self.sim.phase = Phase::Running;
                self.sim.job = v["job"].as_u64().and_then(|id| id.try_into().ok());
                if self.sim.job.is_none() {
                    return self.sim.fail("The game did not identify this run");
                }
                let verb = if self.sim.run_kind != Kind::Crouch {
                    "Dropping"
                } else {
                    "Sending"
                };
                self.sim.status = format!("{verb} {seats} Spartans...");
                self.sim.total = v["total"].as_u64().unwrap_or_default() as usize;
                self.sim.misses = 0;
                self.sim.last = None;
            }
            (What::Start, Err(e)) => {
                // The game is up but not ready (its bots, its scan): try again
                // until the wait is over, then say what it last said.
                if self.sim.want == Some(What::Cancel) {
                    self.sim.want = None;
                    self.sim.phase = Phase::Cancelled;
                    self.sim.status = "Cancelled before the run started".into();
                } else {
                    self.sim.start_refused(e);
                }
            }
            (What::Mode, Ok(_)) => self.sim.status = SCANNING.into(),
            (What::Mode, Err(e)) => self.sim.fail(plain_failure(&format!(
                "Studio could not turn Superbounce on in the game ({e})"
            ))),
            (What::Status | What::Cancel | What::Save, Ok(v)) => {
                match serde_json::from_value::<VerifyReport>(v) {
                    Ok(report) => self.sim_report(what, &report),
                    Err(e) => self.sim_lost(&format!("an unreadable report: {e}")),
                }
            }
            (What::Save, Err(e)) => self.sim.status = format!("Not saved: {e}"),
            (What::Cancel, Err(e)) => self.sim.status = format!("Not stopped: {e}"),
            (What::Status, Err(e)) => self.sim_lost(&e),
        }
    }

    fn sim_report(&mut self, what: What, report: &VerifyReport) {
        if self.sim.job != report.job || self.session.map_name() != Some(self.sim.map.as_str()) {
            return self
                .sim
                .fail("The game or run changed. Results were left untouched.");
        }
        let mut rows = rows(self.sim.run_kind, report, &self.sim.targets);
        if report.state != "running" {
            self.sim.want = None;
            rows.sort_by(|a, b| {
                b.stats
                    .monsters
                    .cmp(&a.stats.monsters)
                    .then_with(|| b.stats.best_chain.cmp(&a.stats.best_chain))
                    .then_with(|| {
                        b.stats
                            .peak
                            .partial_cmp(&a.stats.peak)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .then_with(|| b.stats.ok.cmp(&a.stats.ok))
            });
        }
        let mut updates = colours(&rows);
        updates.retain(|(i, state)| {
            *state == SpotState::Proven || self.sim.original.get(i) != Some(&SpotState::Proven)
        });
        for row in &rows {
            if (row.mark == Mark::Inconclusive
                || matches!(report.state.as_str(), "cancelled" | "failed"))
                && let Some(&original) = self.sim.original.get(&row.spot)
            {
                updates.push((row.spot, original));
            }
        }
        self.session.set_spot_states(&updates);
        let sim = &mut self.sim;
        sim.misses = 0;
        sim.rows = rows;
        if sim.highlight.as_ref().map(|h| h.trial) != report.highlight.as_ref().map(|h| h.trial) {
            sim.highlight.clone_from(&report.highlight);
            sim.cursor = 0.0;
            sim.playing = sim.highlight.is_some();
        }
        sim.done = report.done;
        sim.total = report.total;
        sim.spartans = report
            .seats
            .iter()
            .map(|s| Spartan {
                name: s.name.clone(),
                spot: s.spot,
                phase: s.phase.clone(),
                done: s.done,
            })
            .collect();
        if what == What::Save {
            match &report.saved {
                Some(path) => {
                    sim.status = format!("Saved {} proven spots to {path}", sim.proven());
                    sim.saved = Some(path.clone());
                }
                None => {
                    sim.status = "Nothing was written (the game has no bots data directory)".into()
                }
            }
            return;
        }
        match report.state.as_str() {
            "running" => {
                sim.status = format!(
                    "{} / {} trials   ·   {} / {} spots judged",
                    sim.done,
                    sim.total,
                    tried(&sim.rows),
                    sim.rows.len()
                );
            }
            "done" => {
                sim.phase = Phase::Done;
                sim.spartans.clear();
                sim.status = format!(
                    "{} of {} spots proven   ·   {} trials",
                    sim.proven(),
                    sim.rows.len(),
                    sim.done
                );
                let skipped = sim.targets.len().saturating_sub(sim.rows.len());
                if skipped > 0 {
                    sim.status.push_str(&format!("   ·   {skipped} unmatched"));
                }
                let setup: u32 = sim
                    .rows
                    .iter()
                    .filter_map(|r| r.stats.why.get("setup"))
                    .sum();
                if setup > 0 {
                    sim.status.push_str(&format!("   ·   {setup} setup errors"));
                }
            }
            "cancelled" => {
                sim.phase = Phase::Cancelled;
                sim.spartans.clear();
                sim.status = "Stopped; nothing was written".into();
            }
            _ => sim.fail(plain_failure(&report.error.clone().unwrap_or_default())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::superbounce::{VerifyBest, VerifySeat, VerifySpot, VerifySpotResult};
    use scenario_edit::nav_view::BotSpot;

    fn spot(kind: SpotKind, state: SpotState, x: f32, score: f32) -> BotSpot {
        BotSpot {
            kind: Some(kind),
            state: Some(state),
            stand: [x, 0.0, 0.0],
            score,
            ..BotSpot::default()
        }
    }

    fn nav() -> BotNav {
        BotNav {
            spots: vec![
                spot(SpotKind::Bounce, SpotState::Likely, 0.0, 1.0),
                spot(SpotKind::Bounce, SpotState::Proven, 1.0, 5.0),
                spot(SpotKind::Crouch, SpotState::Likely, 2.0, 3.0),
                spot(SpotKind::Bounce, SpotState::Failed, 3.0, 9.0),
            ],
            ..BotNav::default()
        }
    }

    /// The kind and the scope pick the spots, best score first.
    #[test]
    fn a_run_picks_the_kind_and_scope_best_first() {
        let n = nav();
        assert_eq!(
            choose(&n, Kind::Bounce, Scope::All, None),
            (vec![3, 1, 0], 0)
        );
        assert_eq!(
            choose(&n, Kind::Bounce, Scope::Unproven, None),
            (vec![3, 0], 0)
        );
        assert_eq!(choose(&n, Kind::Crouch, Scope::All, None), (vec![2], 0));
        assert_eq!(
            choose(&n, Kind::Bounce, Scope::Selected, Some(0)),
            (vec![0], 0)
        );
        assert_eq!(
            choose(&n, Kind::Bounce, Scope::Selected, Some(2)).0,
            Vec::<usize>::new(),
            "a crouch spot is not a strip"
        );
        assert_eq!(
            choose(&n, Kind::Bounce, Scope::Selected, None).0,
            Vec::<usize>::new()
        );
    }

    /// More spots than the game's trial cap leave the worst out, counted.
    #[test]
    fn spots_past_the_trial_cap_are_left_out_and_counted() {
        let many = BotNav {
            spots: (0..Kind::Bounce.most() + 4)
                .map(|i| spot(SpotKind::Bounce, SpotState::Likely, i as f32, i as f32))
                .collect(),
            ..BotNav::default()
        };
        let (picked, left) = choose(&many, Kind::Bounce, Scope::All, None);
        assert_eq!(picked.len(), Kind::Bounce.most());
        assert!(picked.len() > 2000);
        assert_eq!(left, 4);
        assert_eq!(picked[0], Kind::Bounce.most() + 3, "the best first");
        assert_eq!(
            choose_page(&many, Kind::Bounce, Scope::All, None, 1).0,
            vec![3, 2, 1, 0]
        );
        assert_eq!(Kind::Crouch.most(), MAX_TRIALS / 6);
    }

    /// The game is told the spots by where they stand, the Spartans and
    /// that nothing is written yet.
    #[test]
    fn the_start_names_spots_by_place_and_writes_nothing() {
        for kind in Kind::ALL {
            let p = verify_params(kind, 24, 3, &[[1.0, 2.0, 3.0]]);
            assert_eq!(p["seats"], 1);
            assert_eq!(p["save"], false);
            assert_eq!(p["nearest_only"], true);
            assert_eq!(p["brief"], true);
            assert_eq!(p["chain"].as_u64(), (kind == Kind::Chain).then_some(3));
            if kind != Kind::Crouch {
                let n = ["across", "along", "heights"]
                    .iter()
                    .map(|&key| p[key].as_array().map_or(1, Vec::len))
                    .product::<usize>();
                assert_eq!(n, kind.per_spot());
                assert!(p["carry"].as_f64().unwrap() > 0.0);
            }
        }
    }

    fn report() -> VerifyReport {
        let at = |x: f32| VerifySpot {
            index: Some(0),
            kind: "bounce".into(),
            stand: [x, 0.0, 0.0],
            status: "likely".into(),
            score: 0.0,
        };
        let result = |spot, trials, status: &str, running| VerifySpotResult {
            spot,
            trials,
            planned: 15,
            running,
            ok: 0,
            status: status.into(),
            best: None,
            ..Default::default()
        };
        let mut proven = result(0, 4, "proven", false);
        proven.best = Some(VerifyBest {
            trial: 2,
            launch: Some(6.26),
            height: Some(2.5),
            ..VerifyBest::default()
        });
        VerifyReport {
            state: "running".into(),
            done: 30,
            total: 60,
            seats: vec![VerifySeat {
                name: "Clanker".into(),
                spot: Some(1),
                phase: Some("fall".into()),
                done: 3,
                ..VerifySeat::default()
            }],
            spots: vec![at(0.0), at(3.0), at(9.0), at(40.0)],
            results: vec![
                proven,
                result(1, 5, "untried", true),
                result(2, 15, "failed", false),
                result(3, 0, "untried", false),
            ],
            ..VerifyReport::default()
        }
    }

    /// A start the game refuses for want of a spot scan turns the mode on
    /// once and keeps waiting, with the step in plain words; it is no
    /// failure.
    #[test]
    fn no_spot_scan_turns_the_mode_on_and_queues_the_scan() {
        let said = "no spot scan of this map: turn the mode on (play a game whose script requires hud.superbounce)".to_owned();
        assert!(is_no_scan(&said));
        let mut s = Sim {
            phase: Phase::Waiting,
            ..Sim::default()
        };
        s.start_refused(said.clone());
        assert_eq!(s.phase, Phase::Waiting, "not a failure");
        assert_eq!(s.want, Some(What::Mode));
        assert_eq!(s.status, SCANNING);
        s.want = None;
        s.start_refused(said);
        assert_eq!(s.want, None, "asked once");
        assert_eq!(mode_params(), json!({"on": true}));
        s.start_refused("no bots seated".into());
        assert_eq!(s.status, "no bots seated");
    }

    /// A failure says what happened and what to press, with no trailing
    /// clutter.
    #[test]
    fn a_failure_says_what_to_press() {
        assert_eq!(
            plain_failure("the game is not paired"),
            "Studio lost the game. Start the game again, then press Run."
        );
        assert_eq!(plain_failure("No map."), "No map. Press Run to try again.");
        assert_eq!(plain_failure("bad"), "bad. Press Run to try again.");
        assert_eq!(
            plain_failure(""),
            "The run stopped. Press Run to try again."
        );
    }

    /// A report becomes the table: spot, tries, mark and best; a spot that
    /// is no target of the run is left out.
    #[test]
    fn a_report_becomes_rows_with_marks_and_best_words() {
        let targets = [
            Target {
                spot: 7,
                stand: [0.0, 0.0, 0.0],
            },
            Target {
                spot: 8,
                stand: [3.0, 0.0, 0.05],
            },
            Target {
                spot: 9,
                stand: [9.0, 0.0, 0.0],
            },
        ];
        let rows = rows(Kind::Bounce, &report(), &targets);
        let seen: Vec<_> = rows.iter().map(|r| (r.spot, r.tries, r.mark)).collect();
        assert_eq!(
            seen,
            [
                (7, 4, Mark::Proven),
                (8, 5, Mark::Trying),
                (9, 15, Mark::Failed)
            ],
            "the fourth is no target"
        );
        assert_eq!(rows[0].best, "launch 6.3 from 2.5");
        assert_eq!(rows[1].best, "");
        assert_eq!(rows[0].planned, 15);
    }

    /// Posts colour as they are tried: training while a Spartan is on it,
    /// proven or failed at the verdict; a waiting spot keeps its colour.
    #[test]
    fn posts_colour_as_their_trials_pass_or_fail() {
        let targets = [
            Target {
                spot: 7,
                stand: [0.0, 0.0, 0.0],
            },
            Target {
                spot: 8,
                stand: [3.0, 0.0, 0.0],
            },
            Target {
                spot: 9,
                stand: [9.0, 0.0, 0.0],
            },
            Target {
                spot: 10,
                stand: [40.0, 0.0, 0.0],
            },
        ];
        let rows = rows(Kind::Bounce, &report(), &targets);
        assert_eq!(
            colours(&rows),
            [
                (7, SpotState::Proven),
                (8, SpotState::Training),
                (9, SpotState::Failed)
            ]
        );
        assert_eq!(rows[3].mark, Mark::Waiting);
    }

    /// A crouch's best is the distance it primed from.
    #[test]
    fn a_crouch_best_reads_its_distance() {
        let b = VerifyBest {
            trial: 1,
            distance: Some(0.3),
            ..VerifyBest::default()
        };
        assert_eq!(best_text(Kind::Crouch, Some(&b)), "primed 0.3 out");
        assert_eq!(best_text(Kind::Crouch, None), "");
    }

    #[test]
    fn setup_failures_are_inconclusive_and_never_saved() {
        let mut report = report();
        report.state = "done".into();
        report.results[1].trials = 15;
        report.results[1].why.insert("setup".into(), 15);
        let targets = [Target {
            spot: 8,
            stand: [3., 0., 0.],
        }];
        let rows = rows(Kind::Chain, &report, &targets);
        assert_eq!(rows[0].mark, Mark::Inconclusive);
        let sim = Sim {
            rows,
            phase: Phase::Done,
            ..Default::default()
        };
        assert!(!sim.can_save());
        assert!(colours(&sim.rows).is_empty());
    }

    #[test]
    fn a_stop_during_start_is_sent_to_the_acknowledged_job() {
        let mut app = App::new();
        app.sim.phase = Phase::Waiting;
        app.sim.inflight = Some(Inflight {
            what: What::Start,
            rx: mpsc::channel().1,
        });
        app.sim_cancel();
        assert_eq!(app.sim.want, Some(What::Cancel));
        app.sim.inflight = None;
        app.sim_answer(
            What::Start,
            Ok(json!({"job": 7, "total": 15, "seats":["Red"]})),
        );
        assert_eq!(app.sim.job, Some(7));
        assert_eq!(app.sim.want, Some(What::Cancel));
        assert_eq!(app.sim.phase, Phase::Running);
    }

    /// Save is offered once, after a finished run that proved or failed
    /// something.
    #[test]
    fn save_is_offered_after_a_finished_run_with_verdicts() {
        let mut s = Sim::default();
        assert!(!s.can_save());
        s.phase = Phase::Done;
        assert!(!s.can_save(), "no verdicts");
        s.rows.push(Row {
            spot: 0,
            stand: [0.0; 3],
            tries: 3,
            planned: 3,
            mark: Mark::Proven,
            best: String::new(),
            stats: Default::default(),
        });
        assert!(s.can_save());
        s.saved = Some("x.verified".into());
        assert!(!s.can_save(), "written already");
    }
}
