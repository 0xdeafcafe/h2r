//! The superbounce simulation, which the Superbounce view of Bots and
//! training shows (docs/apps/studio/playtest.md, "The superbounce simulation"): the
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

use agent_proto::discover::MapMatch;
use agent_proto::superbounce::{self as wire, VerifyReport};
use agent_proto::{CallError, Client, Endpoint};
use scenario_edit::nav_view::{BotNav, NavPick, SpotKind, SpotState};
use serde_json::{Value, json};

use super::App;
use super::bot_nav::BotNavState;
use crate::play::{
    pair,
    session::{Origin, Stamp},
    warm::PlayState,
};

pub(crate) mod said;
pub use said::{HZ, Offer, failure_details, reasons, spot_label, tries_text};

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
/// A cold collision scan can outlast the remaining launch budget.
const WAIT_SCAN: Duration = Duration::from_secs(120);
/// How far the camera frames a spot.
const FRAME_RADIUS: f32 = 3.0;
/// Failed reports from a connected game. Play owns the reconnect timeout.
const LOST: u32 = 6;
const CHANGED: &str = "The game or run changed. Results were left untouched.";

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
            Kind::Bounce => TRIALS_BOUNCE,
            Kind::Chain => 21,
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

struct SimLink {
    endpoint: Endpoint,
    map: String,
    paused: bool,
}

/// Where the run last was, kept past a failure so a crash names where the
/// game died: the job, the trial the seats ran, the trial's last tick and
/// phase, and how the run ended (docs/apps/studio/playtest.md, "Where a run
/// died").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trail {
    /// The game's job number.
    pub job: Option<u32>,
    /// The newest trial a seat ran.
    pub trial: Option<usize>,
    /// The trial's last tick (`superbounce.verify_status` `trace`), when the
    /// game reported one.
    pub tick: Option<u32>,
    /// The seat or trial phase last seen.
    pub phase: Option<String>,
    /// Trials finished and planned at the last report.
    pub done: usize,
    pub total: usize,
    /// `running`, `done`, `cancelled`, or `failed: <why>`; empty before a
    /// start.
    pub outcome: String,
    /// Seconds from the run's start to the last report.
    pub seen_s: Option<f32>,
}

impl Trail {
    /// The trial and phase a report puts the run at, both from one seat:
    /// the seat on the newest trial (the first of equals), with that seat's
    /// phase, else the report's `current`, else the phase last seen on the
    /// same trial. With no seat on a trial, the last trial and phase stay,
    /// and a phase a seat reports before it has a trial (`joining`) is
    /// taken only when nothing was seen yet.
    fn position(&self, report: &VerifyReport) -> (Option<usize>, Option<String>) {
        let mut lead: Option<(usize, &wire::VerifySeat)> = None;
        for seat in &report.seats {
            if let Some(trial) = seat.trial
                && lead.is_none_or(|(best, _)| trial > best)
            {
                lead = Some((trial, seat));
            }
        }
        if let Some((trial, seat)) = lead {
            let phase = seat
                .phase
                .clone()
                .or_else(|| report.current.clone())
                .or_else(|| self.phase.clone().filter(|_| self.trial == Some(trial)));
            return (Some(trial), phase);
        }
        if self.trial.is_some() {
            return (self.trial, self.phase.clone());
        }
        let phase = report
            .seats
            .iter()
            .find_map(|s| s.phase.clone())
            .or_else(|| report.current.clone())
            .or_else(|| self.phase.clone());
        (None, phase)
    }
}

/// The simulation: its choices and the run's state.
pub struct Sim {
    pub kind: Kind,
    pub scope: Scope,
    pub seats: u32,
    pub speed: u8,
    pub chain: u32,
    pub page: usize,
    pub run_page: usize,
    pub page_size: Option<usize>,
    pub run_capacity: usize,
    sweep: Option<Sweep>,
    pub run_kind: Kind,
    pub goal: u32,
    pub highlight: Option<wire::VerifyFlight>,
    pub playing: bool,
    pub cursor: f32,
    pub replay_speed: u8,
    /// Bound by Run for reuse, or by Play when this launch succeeds.
    /// A job number alone is only unique inside one game process.
    game: Option<Stamp>,
    job: Option<u32>,
    original: std::collections::BTreeMap<usize, SpotState>,
    map: String,
    /// The level a Run was asked of while where its bots can walk is still
    /// being read: it begins once that is there.
    preparing: Option<u64>,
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
    /// Where the run last was; survives a failure.
    pub trail: Trail,
    /// The mode was asked for this run (or the game started in it), so the
    /// scan is being waited for and not asked for again.
    mode_asked: bool,
    scan_started: bool,
    inflight: Option<Inflight>,
    want: Option<What>,
    started: Option<Instant>,
    deadline: Duration,
    last: Option<Instant>,
    /// When the replay last went on.
    replayed: Option<Instant>,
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
            run_page: 0,
            page_size: None,
            run_capacity: Kind::Bounce.most(),
            sweep: None,
            run_kind: Kind::Bounce,
            goal: 1,
            highlight: None,
            playing: false,
            cursor: 0.0,
            replay_speed: 1,
            game: None,
            job: None,
            original: Default::default(),
            map: String::new(),
            preparing: None,
            phase: Phase::Idle,
            status: String::new(),
            targets: Vec::new(),
            left_out: 0,
            rows: Vec::new(),
            spartans: Vec::new(),
            done: 0,
            total: 0,
            saved: None,
            trail: Trail::default(),
            mode_asked: false,
            scan_started: false,
            inflight: None,
            want: None,
            started: None,
            deadline: WAIT_LAUNCHED,
            last: None,
            replayed: None,
            misses: 0,
        }
    }
}

impl Sim {
    pub fn busy(&self) -> bool {
        self.phase.active() || self.inflight.is_some() || self.want.is_some()
    }

    /// What is done before the game is asked for the run; none once it is.
    pub fn preparing(&self) -> Option<&str> {
        self.preparing.map(|_| self.status.as_str())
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
            // Give the first scan its own budget. Subsequent retries must
            // never keep extending a stalled scan.
            if !self.scan_started {
                self.scan_started = true;
                if let Some(start) = self.started {
                    self.deadline = self.deadline.max(start.elapsed() + WAIT_SCAN);
                }
            }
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
        self.inflight = None;
        self.preparing = None;
        let why = why.into();
        self.trail.outcome = format!("failed: {why}");
        self.trail.seen_s = self.started.map(|t| t.elapsed().as_secs_f32());
        self.phase = Phase::Failed;
        self.status = why;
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
        "ick lost the game. Start the game again, then press Run.".into()
    } else if said.is_empty() {
        "The run stopped. Press Run to try again.".into()
    } else {
        let said = crate::plain::said(said);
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

/// An unproven sweep keeps its order when earlier pages turn green.
/// A new scan with different geometry invalidates the stored indices.
struct Sweep {
    map: String,
    kind: Kind,
    geometry: Vec<(SpotKind, [f32; 3], [[f32; 3]; 2])>,
    order: Vec<usize>,
}

impl Sweep {
    fn new(nav: &BotNav, kind: Kind, order: Vec<usize>) -> Self {
        Self {
            map: nav.map.clone(),
            kind,
            geometry: nav
                .spots
                .iter()
                .map(|s| (s.kind(), s.stand, s.edge))
                .collect(),
            order,
        }
    }

    fn matches(&self, nav: &BotNav, kind: Kind) -> bool {
        self.map == nav.map
            && self.kind == kind
            && self
                .geometry
                .iter()
                .copied()
                .eq(nav.spots.iter().map(|s| (s.kind(), s.stand, s.edge)))
    }
}

impl Sim {
    /// The live overlay is a preview until Save. Replacing that preview
    /// must not exclude a spot from the next discovery run.
    fn restore(&self, nav: &BotNav) -> std::collections::BTreeMap<usize, SpotState> {
        if self.saved.is_some() || self.map != nav.map {
            return Default::default();
        }
        self.targets
            .iter()
            .filter_map(|t| {
                let spot = nav.spots.get(t.spot)?;
                let original = *self.original.get(&t.spot)?;
                (spot.stand == t.stand && spot.state() != original).then_some((t.spot, original))
            })
            .collect()
    }

    pub fn capacity(&self) -> usize {
        self.page_size
            .unwrap_or(self.kind.most())
            .clamp(1, self.kind.most())
    }

    pub fn refresh_spots(&mut self) {
        self.sweep = None;
        self.page = 0;
    }

    pub fn candidates(&self, nav: &BotNav, selected: Option<usize>) -> Vec<usize> {
        if self.scope == Scope::Unproven
            && let Some(sweep) = &self.sweep
            && sweep.matches(nav, self.kind)
        {
            return sweep.order.clone();
        }
        ordered(nav, self.kind, self.scope, selected, &self.restore(nav))
    }
}

fn ordered(
    nav: &BotNav,
    kind: Kind,
    scope: Scope,
    selected: Option<usize>,
    original: &std::collections::BTreeMap<usize, SpotState>,
) -> Vec<usize> {
    let mut all: Vec<usize> = nav
        .spots
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            // The game reports both single creases and joints as bounce
            // candidates. Studio draws them using two different kinds.
            let relevant = match s.kind() {
                SpotKind::Strip | SpotKind::Bounce => kind != Kind::Crouch,
                SpotKind::Crouch => kind == Kind::Crouch,
            };
            relevant && match scope {
                    Scope::Unproven => {
                        original.get(i).copied().unwrap_or_else(|| s.state()) != SpotState::Proven
                    }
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
    all
}

fn page_slice(order: &[usize], capacity: usize, page: usize) -> &[usize] {
    let start = page.saturating_mul(capacity);
    let rest = order.get(start..).unwrap_or_default();
    &rest[..rest.len().min(capacity)]
}

/// The run's targets for `picked`, read from the bots' data as it is now.
/// A reload or edit of that data between the pick and Run can leave a
/// picked spot out of range: that is refused, not indexed.
fn targets_for(nav: &BotNav, picked: &[usize]) -> Result<Vec<Target>, String> {
    picked
        .iter()
        .map(|&spot| match nav.spots.get(spot) {
            Some(s) => Ok(Target { spot, stand: s.stand }),
            None => Err(format!(
                "the bots' data changed since spot {spot} was picked ({} spots now); pick again",
                nav.spots.len()
            )),
        })
        .collect()
}

#[cfg(test)]
fn choose(nav: &BotNav, kind: Kind, scope: Scope, selected: Option<usize>) -> (Vec<usize>, usize) {
    let order = ordered(nav, kind, scope, selected, &Default::default());
    (
        page_slice(&order, kind.most(), 0).to_vec(),
        order.len().saturating_sub(kind.most()),
    )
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
            // Keep the wider samples and try the narrow approach on either side.
            params["across"] = json!([-0.024, 0.024, 0.0, -0.04, 0.04, -0.08, 0.08]);
            params["chain"] = json!(goal.clamp(2, wire::VERIFY_MAX_CHAIN));
        }
    }
    params
}

/// How far (world units) a reported spot's stand may be from a target's to
/// be it: the game matches the same way (`plan::NEAR`).
const MATCH: f32 = 0.1;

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
    map: String,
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
            // Play's last published status can precede a map switch. Check
            // again on the very connection that will carry the request.
            let status = client
                .call(agent_proto::method::STATUS, Value::Null)
                .map_err(|e| format!("checking the game's map: {e}"))?;
            if !status["load"].is_null()
                || MapMatch::of(Some(&map), status["at"]["map"].as_str()) != MapMatch::Same
            {
                return Err("the game is no longer on the simulation map".into());
            }
            client.call(method, params).map_err(|e| match e {
                CallError::Rpc(e) => e.message,
                e => format!("{method}: {e}"),
            })
        };
        let _ = tx.send(call());
    });
    rx
}

#[cfg_attr(test, heard_macro::heard)]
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

    /// [`Self::sim_run`], without waiting for where the bots can walk to be
    /// read: the run is there at once, and begins behind it
    /// ([`Self::poll_simulation`]). Why it never does is its `status`.
    pub fn sim_ask(&mut self) -> Result<(), String> {
        if self.sim.busy() || self.session.map_name().is_none() || self.session.bot_nav().is_some() {
            return self.sim_run();
        }
        self.want_bot_nav();
        let world = self.session.world_rev();
        let sim = &mut self.sim;
        (sim.preparing, sim.phase, sim.started) = (Some(world), Phase::Waiting, None);
        sim.status = super::playtest::Step::Mesh.words().to_owned();
        // What the run before it came to is not this one's.
        (sim.done, sim.total, sim.saved, sim.highlight) = (0, 0, None, None);
        sim.rows.clear();
        Ok(())
    }

    /// Begins the run that waits for where the bots can walk, once that is
    /// read.
    fn prepare_simulation(&mut self, world: u64) {
        if self.session.world_rev() != world {
            return self.sim.fail("Another level was opened before the run began");
        }
        self.poll_bot_nav();
        match self.bot_nav_state() {
            BotNavState::Loading => {}
            BotNavState::Ready => {
                (self.sim.preparing, self.sim.phase) = (None, Phase::Idle);
                if let Err(why) = self.sim_run() {
                    self.sim.fail(why);
                }
            }
            _ => {
                let why = self.bot_nav_error().unwrap_or("it is not loaded").to_owned();
                self.sim.fail(format!("Where the bots can walk could not be read: {why}"));
            }
        }
    }

    /// Run the chosen spots with up to `seats` Spartans. Reuse a playing
    /// host on this map at the requested speed, or launch Superbounce.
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
        let order = self.sim.candidates(nav, selected);
        let left = order.len().saturating_sub(self.sim.capacity());
        let picked = page_slice(&order, self.sim.capacity(), self.sim.page);
        if picked.is_empty() && self.sim.page > 0 {
            return Err(format!(
                "No page {} for this selection",
                self.sim.page.saturating_add(1)
            ));
        }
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
        let targets = targets_for(nav, picked)?;
        let sim = &mut self.sim;
        let restore = sim.restore(nav);
        sim.run_page = sim.page;
        sim.run_capacity = sim.capacity();
        sim.sweep =
            (sim.scope == Scope::Unproven && left > 0).then(|| Sweep::new(nav, kind, order));
        sim.original = targets
            .iter()
            .map(|t| {
                (
                    t.spot,
                    restore.get(&t.spot).copied().unwrap_or_else(|| {
                        nav.spots.get(t.spot).map_or(SpotState::Likely, |s| s.state())
                    }),
                )
            })
            .collect();
        sim.map = self.session.map_name().unwrap_or_default().to_owned();
        self.session
            .set_spot_states(&restore.into_iter().collect::<Vec<_>>());
        sim.targets = targets;
        sim.run_kind = kind;
        sim.goal = if kind == Kind::Chain {
            sim.chain.clamp(2, wire::VERIFY_MAX_CHAIN)
        } else {
            1
        };
        sim.game = None;
        sim.job = None;
        sim.highlight = None;
        sim.cursor = 0.0;
        sim.playing = false;
        sim.left_out = left;
        sim.rows.clear();
        sim.spartans.clear();
        sim.done = 0;
        sim.total = 0;
        sim.trail = Trail::default();
        sim.saved = None;
        sim.misses = 0;
        sim.last = None;
        sim.inflight = None;
        sim.want = None;
        sim.mode_asked = false;
        sim.scan_started = false;
        sim.started = Some(Instant::now());
        sim.phase = Phase::Waiting;
        let seats = sim.seats.min(sim.targets.len() as u32).clamp(1, MAX_SEATS);
        // The game at rest, or one launched with no bots, cannot seat
        // Spartans (`bots` need a hosted game): the run launches the
        // level in Superbounce with them seated, in the World's one view.
        // Keep Loaded retains the launch's bots flag even after Stop
        // unmounts the simulation. Only a playing game can be reused.
        if self.pairing.play_state == PlayState::Playing
            && !self.pairing.held
            && self.pairing.bots_seated
            && self.pairing.sim_speed == self.sim.speed
            && let Some(game) = self.pairing.resolver.stamp()
            && matches!(self.sim_link(game), Ok(Some(_)))
        {
            self.sim.game = Some(game);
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

    /// Called at the point Play consumes LaunchSimulation, before another
    /// queued request can replace the game or overwrite its failure.
    pub(crate) fn sim_launch_finished(&mut self) {
        if self.sim.phase != Phase::Waiting || self.sim.game.is_some() {
            return;
        }
        if let Some(why) = &self.pairing.start_failure {
            self.sim.fail(plain_failure(why));
        } else if self.pairing.bots_seated
            && self.pairing.sim_speed == self.sim.speed
            && let Some(game) = self.pairing.resolver.stamp()
        {
            self.sim.game = Some(game);
        } else {
            self.sim
                .fail("The simulation game did not start. Press Run to try again.");
        }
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
                if self.sim.game.is_none() {
                    self.pairing
                        .requests
                        .retain(|r| !matches!(r, pair::Request::LaunchSimulation { .. }));
                }
                self.sim.inflight = None;
                self.sim.want = None;
                self.sim.phase = Phase::Cancelled;
                let prepared = self.sim.preparing.take().is_none();
                self.sim.status = if prepared { "Cancelled before the game answered" } else { "Cancelled before it began" }.into();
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

    /// Check both the resolver and the snapshot Play published. A reconnect
    /// keeps its stamp but clears the map until the first fresh status.
    fn sim_link(&self, game: Stamp) -> Result<Option<SimLink>, &'static str> {
        let Some(session) = self.pairing.resolver.current() else {
            return Err("ick lost the game. Press Run to try again.");
        };
        if session.origin != Origin::Launched
            || !self.pairing.resolver.admits(game)
            || self.session.map_name() != Some(self.sim.map.as_str())
        {
            return Err(CHANGED);
        }
        if self.sim.phase == Phase::Waiting
            && (self.pairing.held || self.pairing.play_state == PlayState::Warm)
        {
            return Err("The game stopped before the run started. Press Run to try again.");
        }
        let status = self.pairing.published.as_ref().ok_or(CHANGED)?;
        if status["session"]["instance"].as_u64() != Some(game.nonce) {
            return Err(CHANGED);
        }
        match status["state"].as_str() {
            Some("reconnecting" | "connecting") => return Ok(None),
            Some("connected") => {}
            _ => return Err("ick lost the game. Press Run to try again."),
        }
        let (endpoint, paused) = crate::api::preview::paired(self).map_err(|_| CHANGED)?;
        if endpoint != session.endpoint {
            return Err(CHANGED);
        }
        if self.sim.phase == Phase::Waiting
            && self.sim.inflight.is_none()
            && status["phase"] == "loading"
        {
            return Ok(None);
        }
        let map = status["map"].as_str();
        if pair::map_match(self, map) != MapMatch::Same {
            // A hosted start can pass through the menu on its way to the
            // level. A running job must never follow a change of map.
            if (self.sim.phase == Phase::Waiting && self.sim.inflight.is_none())
                || (map.is_none() && status["phase"].is_null())
            {
                return Ok(None);
            }
            return Err(CHANGED);
        }
        Ok(Some(SimLink {
            endpoint,
            map: map.ok_or(CHANGED)?.to_owned(),
            paused,
        }))
    }

    /// Once a frame: take a finished call's answer, and make the next call
    /// the run is due.
    pub fn poll_simulation(&mut self) {
        let now = Instant::now();
        let dt = self.sim.replayed.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.sim.replay(dt.min(0.25));
        if !self.sim.busy() {
            return;
        }
        if let Some(world) = self.sim.preparing {
            return self.prepare_simulation(world);
        }
        if self.sim.phase == Phase::Waiting
            && self.sim.inflight.is_none()
            && self
                .sim
                .started
                .is_some_and(|t| t.elapsed() > self.sim.deadline)
        {
            let why = if self.sim.status == SCANNING {
                "The map's spots were not scanned in time. Press Run to try again.".to_owned()
            } else {
                plain_failure(&format!(
                    "The game did not take the run ({})",
                    self.sim.status
                ))
            };
            return self.sim.fail(why);
        }
        // Until Play acknowledges this specific launch, the published
        // socket may still be the previous, perfectly healthy game.
        let Some(game) = self.sim.game else { return };
        let link = match self.sim_link(game) {
            Ok(Some(link)) => link,
            // Play's backoff owns the full retry window. Keep any pending
            // Stop or Save and revalidate even a completed reply on return.
            Ok(None) => {
                // A failed poll from before the drop can still be in the
                // channel. Give the restored connection its own retries.
                self.sim.misses = 0;
                return;
            }
            Err(why) => return self.sim.fail(why),
        };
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
        if matches!(self.sim.phase, Phase::Running | Phase::Done) && self.sim.job.is_none() {
            return self.sim.fail(CHANGED);
        }
        if link.paused {
            if self.sim.phase == Phase::Waiting {
                self.sim.status = "The game is paused: resume it to start the run".into();
            }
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
        self.sim.want = None;
        self.sim.inflight = Some(Inflight {
            what,
            rx: spawn_call(link.endpoint, link.map, method, params),
        });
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
                if pair::map_match(self, v["map"].as_str()) != MapMatch::Same {
                    return self.sim.fail(CHANGED);
                }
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
                "ick could not turn Superbounce on in the game ({e})"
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
        if self.sim.job != report.job || pair::map_match(self, Some(&report.map)) != MapMatch::Same
        {
            return self.sim.fail(CHANGED);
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
        let (trial, phase) = sim.trail.position(report);
        sim.trail = Trail {
            job: report.job,
            trial,
            tick: report.trace.last().map(|t| t.t).or(sim.trail.tick),
            phase,
            done: report.done,
            total: report.total,
            outcome: report.state.clone(),
            seen_s: sim.started.map(|t| t.elapsed().as_secs_f32()),
        };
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

    #[test]
    fn single_creases_are_candidates_in_every_drop_mode() {
        let mut n = nav();
        n.spots.push(spot(SpotKind::Strip, SpotState::Likely, 4.0, 2.0));
        for kind in [Kind::Bounce, Kind::Chain, Kind::Monster] {
            assert!(choose(&n, kind, Scope::Unproven, None).0.contains(&4));
            assert_eq!(choose(&n, kind, Scope::Selected, Some(4)).0, [4]);
        }
        assert_eq!(choose(&n, Kind::Crouch, Scope::All, None).0, [2]);
    }

    #[test]
    fn a_pick_past_reloaded_bots_data_is_refused_not_indexed() {
        let n = nav();
        let targets = targets_for(&n, &[3, 1]).unwrap();
        assert_eq!(targets.iter().map(|t| t.spot).collect::<Vec<_>>(), [3, 1]);
        assert_eq!(targets[0].stand, [3.0, 0.0, 0.0]);
        let mut shrunk = nav();
        shrunk.spots.truncate(2);
        let err = targets_for(&shrunk, &[3, 1]).unwrap_err();
        assert!(err.contains("spot 3"), "{err}");
    }

    #[test]
    fn report_matching_stays_inside_the_verifiers_near_radius() {
        let targets = [Target { spot: 0, stand: [0.0; 3] }];
        let used = Default::default();
        assert!(target_for(&targets, [0.1, 0.0, 0.0], &used).is_some());
        assert!(target_for(&targets, [0.11, 0.0, 0.0], &used).is_none());
    }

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
            page_slice(
                &ordered(&many, Kind::Bounce, Scope::All, None, &Default::default()),
                Kind::Bounce.most(),
                1
            ),
            vec![3, 2, 1, 0]
        );
        assert_eq!(Kind::Crouch.most(), MAX_TRIALS / 6);
    }

    #[test]
    fn a_saved_first_page_cannot_shift_the_rest_of_an_unproven_sweep() {
        let kind = Kind::Monster;
        let mut nav = BotNav {
            spots: (0..kind.most() + 2)
                .map(|i| spot(SpotKind::Bounce, SpotState::Likely, i as f32, 0.0))
                .collect(),
            ..Default::default()
        };
        let mut sim = Sim {
            kind,
            ..Default::default()
        };
        let order = sim.candidates(&nav, None);
        sim.sweep = Some(Sweep::new(&nav, kind, order.clone()));
        nav.spots[0].state = Some(SpotState::Proven);
        sim.page = 1;
        let next = sim.candidates(&nav, None);
        assert_eq!(page_slice(&next, kind.most(), 1), &order[kind.most()..]);
        assert!(page_slice(&next, kind.most(), usize::MAX).is_empty());
        sim.page = 0;
        assert_eq!(sim.candidates(&nav, None), order);
        nav.spots[0].stand[1] += 2.0;
        assert_eq!(sim.candidates(&nav, None).len(), order.len() - 1);
        nav.spots[0].stand[1] -= 2.0;
        sim.refresh_spots();
        assert_eq!(sim.candidates(&nav, None).len(), order.len() - 1);
    }

    #[test]
    fn smaller_pages_cover_every_spot_once() {
        let sim = Sim {
            page_size: Some(2),
            ..Default::default()
        };
        let order = [4, 0, 1, 3, 2];
        let pages = (0..3)
            .map(|page| page_slice(&order, sim.capacity(), page))
            .collect::<Vec<_>>();
        assert_eq!(pages, vec![&order[..2], &order[2..4], &order[4..]]);
        assert!(page_slice(&order, sim.capacity(), 3).is_empty());
    }

    #[test]
    fn replacing_an_unsaved_preview_retries_its_spots() {
        let mut nav = nav();
        let mut sim = Sim::default();
        sim.targets.push(Target {
            spot: 0,
            stand: nav.spots[0].stand,
        });
        sim.original.insert(0, SpotState::Likely);
        nav.spots[0].state = Some(SpotState::Proven);
        assert!(sim.candidates(&nav, None).contains(&0));
        sim.saved = Some("verified".into());
        assert!(!sim.candidates(&nav, None).contains(&0));
        assert!(sim.restore(&nav).is_empty());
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
        s.started = Some(Instant::now() - (WAIT_LAUNCHED - Duration::from_secs(1)));
        s.start_refused(said.clone());
        let deadline = s.deadline;
        assert!(deadline >= WAIT_LAUNCHED + WAIT_SCAN - Duration::from_secs(1));
        assert_eq!(s.phase, Phase::Waiting, "not a failure");
        assert_eq!(s.want, Some(What::Mode));
        assert_eq!(s.status, SCANNING);
        s.want = None;
        s.start_refused(said);
        assert_eq!(s.deadline, deadline);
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
            "ick lost the game. Start the game again, then press Run."
        );
        assert_eq!(plain_failure("No map."), "No map. Press Run to try again.");
        assert_eq!(plain_failure("bad"), "bad. Press Run to try again.");
        assert_eq!(
            plain_failure(""),
            "The run stopped. Press Run to try again."
        );
    }

    fn seat(name: &str, trial: Option<usize>, phase: Option<&str>) -> VerifySeat {
        VerifySeat {
            name: name.into(),
            trial,
            phase: phase.map(str::to_owned),
            ..VerifySeat::default()
        }
    }

    /// The trail's trial and phase come from the one seat on the newest
    /// trial, not the newest trial of one seat and the phase of another.
    #[test]
    fn the_trail_ties_trial_and_phase_to_one_seat() {
        let report = VerifyReport {
            state: "running".into(),
            seats: vec![
                seat("a", Some(3), Some("release")),
                seat("b", Some(9), Some("fall")),
                seat("c", Some(9), Some("after")),
            ],
            ..VerifyReport::default()
        };
        let (trial, phase) = Trail::default().position(&report);
        assert_eq!((trial, phase.as_deref()), (Some(9), Some("fall")));
    }

    /// A lead seat with no phase falls back to the report's `current`, then
    /// to the last phase only on the same trial; another seat's phase is
    /// never borrowed.
    #[test]
    fn the_trail_never_borrows_another_seats_phase() {
        let mut report = VerifyReport {
            state: "running".into(),
            seats: vec![
                seat("a", Some(2), Some("release")),
                seat("b", Some(5), None),
            ],
            ..VerifyReport::default()
        };
        let prior = Trail {
            trial: Some(5),
            phase: Some("in".into()),
            ..Trail::default()
        };
        assert_eq!(prior.position(&report), (Some(5), Some("in".into())));
        assert_eq!(
            Trail::default().position(&report),
            (Some(5), None),
            "release is seat a's"
        );
        report.current = Some("fall".into());
        assert_eq!(prior.position(&report), (Some(5), Some("fall".into())));
    }

    /// With no seat on a trial the last trial and phase stay; a seat phase
    /// before any trial is taken.
    #[test]
    fn the_trail_keeps_its_last_position_when_no_seat_has_a_trial() {
        let report = VerifyReport {
            state: "running".into(),
            seats: vec![seat("a", None, Some("joining"))],
            ..VerifyReport::default()
        };
        let prior = Trail {
            trial: Some(4),
            phase: Some("after".into()),
            ..Trail::default()
        };
        assert_eq!(prior.position(&report), (Some(4), Some("after".into())));
        assert_eq!(
            Trail::default().position(&report),
            (None, Some("joining".into()))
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

    fn hosted(tag: &str) -> (crate::play::testing::Temp, App) {
        let (temp, session) = crate::play::testing::session(tag);
        let mut app = App::new();
        *app.session = session;
        app.loaded = app.session.map_name().map(str::to_owned);
        app.session.set_bot_nav(Some(nav().into()));
        crate::play::Play::new().update(&mut app);
        app.pairing.bots_seated = true;
        app.pairing.play_state = PlayState::Playing;
        let endpoint = Endpoint::Unix(temp.0.join("game.sock"));
        let (game, _) = app
            .pairing
            .resolver
            .begin(Origin::Launched, endpoint, Some(11))
            .unwrap();
        app.pairing.published = Some(json!({
            "state": "connected", "session": {"instance": game.nonce},
            "socket": game.endpoint.to_string(), "phase": "gameplay",
            "map": "fixture", "paused": false
        }));
        (temp, app)
    }

    fn started(app: &mut App) {
        app.sim_answer(
            What::Start,
            Ok(json!({"map": "fixture", "job": 7, "total": 15, "seats":["Red"]})),
        );
        assert_eq!(app.sim.phase, Phase::Running);
        assert_eq!(app.sim.job, Some(7));
    }

    #[test]
    fn keep_loaded_at_normal_speed_relaunches_even_with_bots() {
        let (_temp, mut app) = hosted("sim-warm");
        app.pairing.play_state = PlayState::Warm;
        app.pairing.held = true;
        app.sim_run().unwrap();
        assert!(matches!(
            app.pairing.requests.as_slice(),
            [pair::Request::LaunchSimulation { speed: 1, .. }]
        ));
        app.poll_simulation();
        assert!(app.sim.inflight.is_none() && app.sim.game.is_none());
        app.sim_cancel();
        assert!(app.pairing.requests.is_empty());
    }

    #[test]
    fn refused_relaunch_never_uses_the_previous_game() {
        let (_temp, mut app) = hosted("sim-refused");
        for (bots, speed) in [(false, 1), (true, 4)] {
            app.pairing.bots_seated = bots;
            app.sim.speed = speed;
            app.sim_run().unwrap();
            app.poll_simulation();
            assert!(app.sim.inflight.is_none() && app.sim.game.is_none());
            assert!(matches!(
                app.pairing.requests.pop(),
                Some(pair::Request::LaunchSimulation { .. })
            ));
            app.pairing.start_failure = Some("launch copy failed".into());
            app.sim_launch_finished();
            app.poll_simulation();
            assert_eq!(app.sim.phase, Phase::Failed);
            assert!(app.sim.status.contains("launch copy failed"));
            assert!(!app.sim.busy());
        }
    }

    #[test]
    fn play_reports_a_refusal_when_consuming_the_launch_queue() {
        let (_temp, mut app) = hosted("sim-queue");
        app.sim.speed = 2;
        app.sim_run().unwrap();
        // The document closed after enqueue. Play refuses before spawning.
        app.loaded = None;
        app.session.close();
        crate::play::Play::new().update(&mut app);
        let why = app.pairing.start_failure.as_deref().unwrap();
        assert_eq!(app.sim.status, plain_failure(why));
        assert_eq!(app.sim.phase, Phase::Failed);
        assert!(!app.sim.busy());
    }

    #[test]
    fn successful_relaunch_binds_to_the_new_instance_before_it_connects() {
        let (_temp, mut app) = hosted("sim-launch");
        app.sim.speed = 4;
        app.sim_run().unwrap();
        assert!(matches!(
            app.pairing.requests.pop(),
            Some(pair::Request::LaunchSimulation { speed: 4, .. })
        ));
        let old = app.pairing.resolver.current().unwrap().clone();
        let (new, _) = app
            .pairing
            .resolver
            .begin(old.origin, old.endpoint, Some(12))
            .unwrap();
        app.pairing.sim_speed = 4;
        app.pairing.play_state = PlayState::Booting;
        app.sim_launch_finished();
        assert_eq!(app.sim.game, Some(Stamp { nonce: new.nonce }));
        let status = app.pairing.published.as_mut().unwrap();
        status["session"]["instance"] = json!(new.nonce);
        status["state"] = json!("connecting");
        app.poll_simulation();
        assert_eq!(app.sim.phase, Phase::Waiting);
        assert!(app.sim.inflight.is_none());
    }

    #[test]
    fn reconnect_keeps_the_job_and_revalidates_the_pending_report() {
        let (_temp, mut app) = hosted("sim-retry");
        app.sim_run().unwrap();
        assert!(app.pairing.requests.is_empty());
        started(&mut app);
        app.sim.misses = LOST - 1;
        let (tx, rx) = mpsc::channel();
        app.sim.inflight = Some(Inflight {
            what: What::Status,
            rx,
        });
        let mut done = report();
        done.map = "fixture".into();
        done.job = Some(7);
        done.state = "done".into();
        tx.send(Ok(serde_json::to_value(done).unwrap())).unwrap();
        let connected = app.pairing.published.clone();
        let status = app.pairing.published.as_mut().unwrap();
        status["state"] = json!("reconnecting");
        status["map"] = Value::Null;
        status["phase"] = Value::Null;
        for _ in 0..(Duration::from_secs(30).as_millis() / POLL.as_millis()) {
            app.sim.last = None;
            app.poll_simulation();
            assert_eq!(app.sim.phase, Phase::Running);
            assert_eq!(app.sim.job, Some(7));
            assert_eq!(app.sim.misses, 0);
        }
        app.pairing.published.as_mut().unwrap()["state"] = json!("connected");
        app.poll_simulation();
        assert_eq!(app.sim.phase, Phase::Running, "waiting for the map");
        app.pairing.published = connected;
        app.poll_simulation();
        assert_eq!(app.sim.phase, Phase::Done);
        assert!(app.sim.can_save());
    }

    #[test]
    fn disconnect_ends_retry_and_drops_a_queued_stop() {
        let (_temp, mut app) = hosted("sim-disconnect");
        app.sim_run().unwrap();
        started(&mut app);
        app.pairing.published.as_mut().unwrap()["state"] = json!("reconnecting");
        app.sim_cancel();
        for _ in 0..=LOST {
            app.poll_simulation();
            assert_eq!(app.sim.want, Some(What::Cancel));
            assert!(app.sim.inflight.is_none());
        }
        app.pairing.resolver.end();
        app.poll_simulation();
        assert_eq!(app.sim.phase, Phase::Failed);
        assert!(!app.sim.busy());
    }

    #[test]
    fn poll_cancel_and_save_never_target_a_replacement_game_or_map() {
        for what in [What::Status, What::Cancel, What::Save] {
            for change in ["process", "game map", "document"] {
                let (_temp, mut app) = hosted("sim-replaced");
                app.sim_run().unwrap();
                started(&mut app);
                if what == What::Save {
                    let mut done = report();
                    done.map = "fixture".into();
                    done.job = Some(7);
                    done.state = "done".into();
                    app.sim_report(What::Status, &done);
                    app.sim_save();
                    assert_eq!(app.sim.want, Some(What::Save));
                } else if what == What::Cancel {
                    app.sim_cancel();
                }
                let status = app.pairing.published.as_mut().unwrap();
                match change {
                    "process" => {
                        let resolver = &mut app.pairing.resolver;
                        let old = resolver.current().unwrap().clone();
                        let (new, _) = resolver.begin(old.origin, old.endpoint, Some(12)).unwrap();
                        status["session"]["instance"] = json!(new.nonce);
                    }
                    "game map" => status["map"] = json!("other"),
                    _ => app.session.close(),
                }
                app.poll_simulation();
                assert_eq!(app.sim.phase, Phase::Failed, "{what:?}, {change}");
                assert!(!app.sim.busy());
                assert!(app.sim.saved.is_none());
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_stale_published_map_cannot_send_save_on_the_worker_socket() {
        use crate::play::testing::fake::{Game, until};
        let game = Game::start("sim-map", "current", agent_proto::sim::SessionKind::Local);
        let (tx, rx) = mpsc::channel();
        game.agent
            .add_method(wire::VERIFY_SAVE, agent::Access::Act, move |params| {
                tx.send(params).unwrap();
                Ok(Value::Null)
            });
        let endpoint = Endpoint::Unix(game.path.clone());
        let mut app = App::new();
        let mut play = crate::play::Play::new();
        play.pair(&mut app, endpoint.clone());
        until(&mut play, &mut app, "map status", |p, _| {
            p.map() == Some("current")
        });
        let save = |map: &str| {
            spawn_call(
                endpoint.clone(),
                map.into(),
                wire::VERIFY_SAVE,
                json!({"job":7}),
            )
            .recv_timeout(Duration::from_secs(15))
            .unwrap()
        };
        assert!(save("previous").unwrap_err().contains("simulation map"));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        save("current").unwrap();
        assert_eq!(rx.try_recv().unwrap(), json!({"job":7}));
    }

    #[test]
    fn a_stop_during_start_is_sent_to_the_acknowledged_job() {
        let (_temp, mut app) = hosted("sim-stop-start");
        app.sim_run().unwrap();
        app.sim.inflight = Some(Inflight {
            what: What::Start,
            rx: mpsc::channel().1,
        });
        app.sim_cancel();
        assert_eq!(app.sim.want, Some(What::Cancel));
        app.sim.inflight = None;
        started(&mut app);
        assert_eq!(app.sim.want, Some(What::Cancel));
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
