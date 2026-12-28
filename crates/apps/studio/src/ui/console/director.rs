//! The Console's Director view (docs/apps/studio/director.md): the run
//! drawn from what `director.status` reports (`Handle::status`, the run's
//! `Snapshot` and its shared reads), never from a call to the game.
//!
//! [`Model`] is the whole view as text and numbers, built from that answer;
//! [`Panel::draw`] only lays it out and turns a click into a call on the
//! run's `Handle` or `director.rate`'s own function.

use dear_imgui_rs::Ui;
use serde_json::{Value, json};

use crate::app::App;
use crate::app::rush_session::INSTALL_URL;
use crate::app::rush_run::{Probe, system_runner};
use crate::director::obs::{Obs, PlayerObs, ZoneObs};
use crate::director::run::{Mode, Snapshot, StartOpts, State};
use crate::director::trace::{self, Feel};
use crate::theme;
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::plot::{Canvas, Stroke};
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{scroll, tight};
use crate::ui::kit::layout::{self, Area};
use crate::ui::kit::words::paragraph;
use crate::ui::kit::{form, pane};

const AGENT_W: f32 = size::FORM_INLINE_MIN;
/// Seconds of the pace line.
const PACE_SPAN: f32 = 120.0;
/// Decisions listed.
const SHOWN: usize = 8;

/// One decision row as the table shows it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DecisionView {
    pub id: u64,
    pub verb: String,
    pub verdict: String,
    pub reason: String,
    pub why: String,
}

/// The meter's numbers: no dollars and no tokens, the Rush session reports
/// neither.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct MeterView {
    pub pushes: u64,
    pub mid_turn: u64,
    pub skipped: u64,
    pub turns: u64,
    pub acts: u64,
    pub ok: u64,
    pub clipped: u64,
    pub refused: u64,
    pub stale: u64,
    pub waits: u64,
    pub interrupts: u64,
    pub fallbacks: u64,
    pub act_p50: u64,
    pub act_p95: u64,
    pub turn_p50: u64,
    pub turn_p95: u64,
    pub cadence_s: u64,
    pub slow: bool,
    pub turns_left: u64,
}

impl MeterView {
    fn from(v: &Value) -> Self {
        let n = |k: &str| v[k].as_u64().unwrap_or_default();
        MeterView {
            pushes: n("pushes"),
            mid_turn: n("mid_turn"),
            skipped: n("skipped"),
            turns: n("turns"),
            acts: n("acts"),
            ok: n("ok"),
            clipped: n("clipped"),
            refused: n("refused"),
            stale: n("stale"),
            waits: n("waits"),
            interrupts: n("interrupts"),
            fallbacks: n("fallbacks"),
            act_p50: n("act_ms_p50"),
            act_p95: n("act_ms_p95"),
            turn_p50: n("turn_ms_p50"),
            turn_p95: n("turn_ms_p95"),
            cadence_s: n("cadence_s"),
            slow: v["slow"].as_bool().unwrap_or(false),
            turns_left: n("turns_left"),
        }
    }

    /// Every turn of the run is used.
    pub fn out_of_turns(&self) -> bool {
        self.pushes > 0 && self.turns_left == 0
    }

    pub fn turns_line(&self) -> String {
        format!(
            "{} pushes · {} turns · {} left",
            self.pushes, self.turns, self.turns_left
        )
    }

    /// The calls by verdict.
    pub fn acts_line(&self) -> String {
        format!(
            "{} calls · ok {} · clipped {} · refused {} · stale {}",
            self.acts, self.ok, self.clipped, self.refused, self.stale
        )
    }

    /// What became of the pushes that did not start a turn.
    pub fn pushes_line(&self) -> String {
        format!(
            "waits {} · skipped {} · mid-turn {} · interrupts {} · fallbacks {}",
            self.waits, self.skipped, self.mid_turn, self.interrupts, self.fallbacks
        )
    }

    pub fn latency_line(&self) -> String {
        format!(
            "push to first call p50 {} ms · p95 {} ms · turn p50 {} ms · p95 {} ms",
            self.act_p50, self.act_p95, self.turn_p50, self.turn_p95
        )
    }

    pub fn cadence_line(&self) -> String {
        format!("cadence {} s", self.cadence_s)
    }

    /// The session answers slowly: the first call lands over half the stale
    /// window after a push, so calls are often judged against a moved fight.
    pub fn slow_line(&self) -> Option<&'static str> {
        self.slow.then_some(
            "Slow: the first call lands late, so the pushes are spaced further apart",
        )
    }

    /// The meter's line when the run is out of turns.
    pub fn out_of_turns_line(&self) -> Option<&'static str> {
        self.out_of_turns()
            .then_some("Out of turns: the plan's rules carry on, the model is not pushed to")
    }
}

/// The Rush account check's state, as `director.status`'s `account` names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum AccountState {
    #[default]
    Checking,
    NoRush,
    OldRush,
    SignedOut,
    Ready,
}

/// `director.status`'s `account`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct AccountView {
    pub state: AccountState,
    pub claude: bool,
    pub codex: bool,
    pub version: Option<String>,
    pub why: Option<String>,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub session: Option<String>,
}

impl AccountView {
    fn from(v: &Value) -> Self {
        let text = |k: &str| v[k].as_str().map(str::to_owned);
        AccountView {
            state: match v["state"].as_str() {
                Some("no_rush") => AccountState::NoRush,
                Some("old_rush") => AccountState::OldRush,
                Some("signed_out") => AccountState::SignedOut,
                Some("ready") => AccountState::Ready,
                _ => AccountState::Checking,
            },
            claude: v["claude"].as_bool().unwrap_or(false),
            codex: v["codex"].as_bool().unwrap_or(false),
            version: text("version"),
            why: text("why"),
            agent: text("agent"),
            model: text("model"),
            session: text("session"),
        }
    }

    /// The account row's text.
    pub fn line(&self) -> String {
        match self.state {
            AccountState::Checking => "Checking your Rush account".to_owned(),
            AccountState::NoRush => format!(
                "Rush is not installed ({})",
                self.why.as_deref().unwrap_or("not found")
            ),
            AccountState::OldRush => format!(
                "Rush {} is too old for the Director: brew upgrade rush",
                self.version.as_deref().unwrap_or("(version unreadable)")
            ),
            AccountState::SignedOut => {
                "Rush has no Claude or Codex signed in".to_owned()
            }
            AccountState::Ready => {
                let mut line = format!("Rush ready · {}", self.agents().join(" and "));
                if let Some(agent) = &self.agent {
                    line.push_str(&format!(" · running {agent}"));
                    if let Some(model) = &self.model {
                        line.push_str(&format!(" {model}"));
                    }
                }
                if let Some(id) = &self.session {
                    line.push_str(&format!(" · session {}", &id[..id.len().min(8)]));
                }
                line
            }
        }
    }

    /// The agents signed in, Codex first (the one a run takes by default).
    pub fn agents(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.codex {
            v.push("codex");
        }
        if self.claude {
            v.push("claude");
        }
        v
    }

    /// The agent a Director start names: the picked one when both are
    /// signed in, else the one that is.
    pub fn pick(&self, picked: usize) -> Option<&'static str> {
        let agents = self.agents();
        agents.get(picked).or(agents.first()).copied()
    }

    /// Why the Director button is off, or `None` when the account is ready.
    pub fn off(&self) -> Option<&'static str> {
        match self.state {
            AccountState::Ready => None,
            AccountState::Checking => Some("Checking the Rush account"),
            AccountState::NoRush => Some("Install Rush first"),
            AccountState::OldRush => Some("Update Rush (brew upgrade rush)"),
            AccountState::SignedOut => Some("Sign in to Claude or Codex in Rush"),
        }
    }
}

/// The `account` object the status gives, from the account check's answer
/// and the run's agent, model and session (the same shape as
/// `api/director.rs`'s `account`).
fn account_json(probe: Option<&Probe>, run: (Option<String>, Option<String>, Option<String>)) -> Value {
    let Some(p) = probe else {
        return json!({ "state": "checking", "claude": false, "codex": false });
    };
    let state = match (&p.rush, p.current, p.accounts.claude || p.accounts.codex) {
        (Err(_), _, _) => "no_rush",
        (Ok(_), false, _) => "old_rush",
        (Ok(_), true, true) => "ready",
        (Ok(_), true, false) => "signed_out",
    };
    let mut v = json!({ "state": state, "claude": p.accounts.claude, "codex": p.accounts.codex });
    if let Err(why) = &p.rush {
        v["why"] = json!(why);
    }
    if let Some(version) = &p.version {
        v["version"] = json!(version.show());
    }
    for (k, x) in [("agent", run.0), ("model", run.1), ("session", run.2)] {
        if let Some(x) = x {
            v[k] = json!(x);
        }
    }
    v
}

/// Everything the view shows, read from one `director.status` answer.
#[derive(Clone, Debug)]
pub(super) struct Model {
    pub snap: Snapshot,
    pub paired: bool,
    pub obs: Option<Obs>,
    pub pace: Vec<[f32; 3]>,
    pub decisions: Vec<DecisionView>,
    pub meter: MeterView,
    pub account: AccountView,
    pub ended: Option<String>,
    pub last_run: Option<String>,
}

fn clock(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn mode_word(m: Mode) -> &'static str {
    match m {
        Mode::Off => "Watch",
        Mode::Policy => "Policy",
        Mode::Rush => "Director",
        Mode::Scripted => "Scripted",
    }
}

fn state_word(s: State) -> &'static str {
    match s {
        State::Idle => "Idle",
        State::Watching => "Watching",
        State::Running => "Running",
        State::Stopping => "Stopping",
    }
}

fn decision(e: &Value) -> DecisionView {
    let d = &e["decision"];
    let verbs: Vec<&str> = d["reply"]["actions"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x["verb"].as_str()).collect())
        .unwrap_or_default();
    let kinds: Vec<&str> = e["gate"]
        .as_array()
        .map(|g| g.iter().filter_map(|v| v["kind"].as_str()).collect())
        .unwrap_or_default();
    // The worst verdict names the decision.
    let worst = ["refused", "stale", "clipped", "ok"]
        .into_iter()
        .find(|w| kinds.contains(w))
        .unwrap_or("none");
    let verdict = if e["dry"] == true {
        format!("{worst} (dry)")
    } else {
        worst.to_owned()
    };
    let reason = e["gate"]
        .as_array()
        .and_then(|g| {
            g.iter()
                .filter_map(|v| v["reason"].as_str())
                .find(|r| !r.is_empty())
        })
        .unwrap_or_default()
        .to_owned();
    DecisionView {
        id: d["id"].as_u64().unwrap_or_default(),
        verb: if verbs.is_empty() {
            "wait".to_owned()
        } else {
            verbs.join(", ")
        },
        verdict,
        reason,
        why: d["reply"]["why"].as_str().unwrap_or_default().to_owned(),
    }
}

impl Model {
    /// From `Handle::status` (with or without the API's `game`, which the
    /// caller passes).
    pub fn from_status(v: &Value, paired: bool, last_run: Option<String>) -> Model {
        let snap: Snapshot = serde_json::from_value(v.clone()).unwrap_or_default();
        let pace = v["pace"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| {
                        Some([
                            p[0].as_f64()? as f32,
                            p[1].as_f64()? as f32,
                            p[2].as_f64()? as f32,
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default();
        let rows = v["decisions"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let from = rows.len().saturating_sub(SHOWN);
        Model {
            snap,
            paired,
            obs: serde_json::from_value(v["obs"].clone()).ok(),
            pace,
            decisions: rows[from..].iter().rev().map(decision).collect(),
            meter: MeterView::from(&v["meter"]),
            account: AccountView::from(&v["account"]),
            ended: v["ended"].as_str().map(str::to_owned),
            last_run,
        }
    }

    /// "Running · Policy · open-field-1 · 2:05".
    pub fn header(&self) -> String {
        let mut parts = vec![state_word(self.snap.state).to_owned()];
        if let Some(m) = self.snap.source {
            parts.push(mode_word(m).to_owned());
        }
        if let Some(p) = &self.snap.plan {
            parts.push(p.clone());
        }
        if let Some(t) = self.snap.t {
            parts.push(clock(t));
        }
        parts.join(" · ")
    }

    /// The game's side: paired or not.
    pub fn link_line(&self) -> String {
        if self.paired {
            "game paired".to_owned()
        } else {
            "no game paired".to_owned()
        }
    }

    /// The latest pace against its target, with the points in the span.
    pub fn pace_line(&self) -> String {
        match (&self.obs, self.pace.last()) {
            (Some(o), _) => format!("pace {:.2} against target {:.2}", o.pace.now, o.pace.target),
            (None, Some(p)) => format!("pace {:.2} against target {:.2}", p[1], p[2]),
            _ => "no pace yet".to_owned(),
        }
    }

    /// The points of the last [`PACE_SPAN`] seconds.
    pub fn pace_span(&self) -> Vec<[f32; 3]> {
        let end = self.pace.last().map_or(0.0, |p| p[0]);
        self.pace
            .iter()
            .copied()
            .filter(|p| p[0] >= end - PACE_SPAN)
            .collect()
    }

    /// The first player: "player 0 · zone 2 (140 wu) · on foot · shield 80% · hp 100%".
    pub fn player_line(&self) -> Option<String> {
        let p: &PlayerObs = self.obs.as_ref()?.players.first()?;
        let pct = |v: Option<f32>| v.map_or("-".to_owned(), |x| format!("{:.0}%", x * 100.0));
        let ride = p.vehicle.clone().unwrap_or_else(|| "on foot".to_owned());
        let life = if p.alive { "" } else { " · down" };
        Some(format!(
            "player {} · zone {} ({:.0} wu) · {ride} · shield {} · hp {}{life}",
            p.id,
            p.zone,
            p.zone_wu,
            pct(p.shield),
            pct(p.hp)
        ))
    }

    /// Nothing was read of a run and nothing decided.
    fn nothing_yet(&self) -> bool {
        self.obs.is_none() && self.decisions.is_empty()
    }

    pub fn zones(&self) -> &[ZoneObs] {
        self.obs.as_ref().map_or(&[], |o| o.zones.as_slice())
    }

    /// Why Start is off for a source, or `None` when it can start.
    pub fn start_off(&self, source: Source) -> Option<&'static str> {
        if self.snap.state != State::Idle {
            return Some("A run is on; stop it first");
        }
        if !self.paired {
            return Some("Pair with a game first (game.connect)");
        }
        if source == Source::Rush {
            return self.account.off();
        }
        None
    }

    /// The run to rate: the last one, once nothing is on.
    pub fn rate_target(&self) -> Option<&str> {
        (self.snap.state == State::Idle)
            .then_some(self.last_run.as_deref())
            .flatten()
    }
}

/// What a Start button asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Watch,
    Policy,
    Rush,
}

impl Source {
    const ALL: [Source; 3] = [Source::Watch, Source::Policy, Source::Rush];

    fn label(self) -> &'static str {
        match self {
            Source::Watch => "Watch",
            Source::Policy => "Policy",
            Source::Rush => "Director",
        }
    }

    /// What starting it does.
    fn does(self) -> &'static str {
        match self {
            Source::Watch => "Follows the run and changes nothing",
            Source::Policy => "The plan's rules nudge the run",
            Source::Rush => "An agent directs the run, through Rush",
        }
    }

    fn mode(self) -> Mode {
        match self {
            Source::Watch => Mode::Off,
            Source::Policy => Mode::Policy,
            Source::Rush => Mode::Rush,
        }
    }
}

/// What a click asks the panel to do after the frame is drawn.
enum Intent {
    Start(Source),
    Incursion(Value),
    Expedition(&'static str),
    SignIn,
    Stop,
    Rate(bool),
}

const FEELS: [(&str, Feel); 3] = [
    ("Too easy", Feel::Easy),
    ("Right", Feel::Right),
    ("Too hard", Feel::Hard),
];

/// What the view keeps between frames.
#[derive(Default)]
pub(super) struct Panel {
    /// The feel picked for the next rating.
    feel: Option<usize>,
    /// The last refusal or the last rating's answer.
    note: Option<String>,
    /// A start refusal before the expedition worker could run.
    expedition_note: Option<String>,
    incursion_note: Option<String>,
    /// The run already rated.
    rated: Option<String>,
    /// The agent picked when both are signed in (an index into
    /// [`AccountView::agents`]).
    agent: usize,
    /// **Sign in** was pressed: the assistant's connections come in front.
    sign_in: bool,
    /// The parts folded, in their order.
    shut: [bool; 7],
    /// The column the zones are sorted by, and whether from the top down.
    sorted: Option<(usize, bool)>,
}

fn runs_dir(app: &App) -> std::path::PathBuf {
    app.data_root().join("director").join("runs")
}

/// The game clock advances at 30 ticks per second. Round a countdown up so
/// the last fractional second stays visible.
fn order_line(j: &Value) -> Option<String> {
    let n = j["retries"].as_u64()?;
    let retries = if n == 1 { "retry" } else { "retries" };
    let mut line = format!("{} · {n} {retries} left", j["order"].as_str()?);
    if j["phase"] == "respawn" {
        line.push_str(" · Returning to checkpoint");
    } else if j["phase"] == "active" {
        if let Some(left) = j["race"]["remaining_ticks"].as_u64() {
            line.push_str(&format!(" · {} s left", left.div_ceil(30)));
        } else if let Some(needed) = j["hold"]["required_ticks"].as_u64() {
            if j["hold"]["activated"] == true {
                line.push_str(" · Activated, head to the exit");
            } else {
                let held = j["hold"]["held_ticks"].as_u64().unwrap_or(0);
                line.push_str(&format!(" · Optional hold on foot {}/{} s", held / 30, needed / 30));
            }
        }
    }
    Some(line)
}

fn incursion_off(m: &Model, blockout: bool) -> Option<&'static str> {
    if blockout {
        return Some("Stop Falls Road before starting Incursion");
    }
    if !m.paired {
        return Some("Pair with a game on Incursion first");
    }
    m.account.off().or_else(|| (!m.account.codex).then_some("Sign in to Codex in Rush"))
}

/// Buttons side by side, on another line where `w` ends. The one pressed.
fn buttons(ui: &Ui, w: f32, all: &[Button<'_>]) -> Option<usize> {
    let sizes: Vec<_> = all.iter().map(|button| [button.natural(ui), size::button()]).collect();
    let mut hit = None;
    layout::column_wide(ui, w, |column| {
        column.put(|w| layout::flow(ui, w, [space::ICON; 2], &sizes, |n, cell| {
            if all[n].width(cell.width()).show(ui) { hit = Some(n); }
        }));
        column.space(space::ICON);
    });
    hit
}

fn says(ui: &Ui, w: f32, words: &str) {
    paragraph(ui, words, t::TEXT, w);
}

fn quiet(ui: &Ui, w: f32, words: &str) {
    paragraph(ui, words, t::DIM, w);
}

fn wrong(ui: &Ui, w: f32, words: Option<&str>) {
    if let Some(words) = words {
        feedback::explain(ui, Level::Error, words, w);
    }
}

fn incursion(ui: &Ui, status: &Value, off: Option<&str>, w: f32) -> Option<Intent> {
    let state = status["state"].as_str().unwrap_or("idle");
    let mut intent = None;
    if matches!(state, "starting" | "observing" | "playing" | "stopping") {
        let closing = (state == "stopping").then_some("The run is closing");
        if buttons(ui, w, &[Button::new("incursion-stop", "Stop", "Ends the pilot's run").off(closing)]).is_some() {
            intent = Some(Intent::Incursion(json!({"action":"stop"})));
        }
    } else {
        quiet(ui, w, "The game starts its own Director: Incursion plays without anything here. This is a separate test on a fresh Incursion pad, with Codex through Rush.");
        let start = Button::new("incursion-start", "Start", "Lets Codex direct the run").off(off);
        let watch = Button::new("incursion-watch", "Only watch", "Follows the run and changes nothing in the game").off(off);
        if let Some(n) = buttons(ui, w, &[start, watch]) {
            intent = Some(Intent::Incursion(json!({"action":"start","source":"rush","observe_only":n == 1})));
        }
    }
    if state != "idle" {
        let source = status["source"].as_str().unwrap_or("unknown");
        let session = status["session"].as_str().unwrap_or("no session");
        quiet(ui, w, &format!("{state} · {source} · {session}"));
        if let Some(revision) = status["revision"].as_u64() {
            let place = status["place"].as_str().or_else(|| status["place"]["kind"].as_str()).unwrap_or("Incursion");
            says(ui, w, &format!("{place} · revision {revision}"));
        }
        if let Some(reason) = status["recent"].as_array().and_then(|r| r.last()).and_then(|d| d["reason"].as_str()) {
            says(ui, w, reason);
        }
        for name in ["error", "brain_error", "trace_error"] {
            wrong(ui, w, status[name].as_str());
        }
    }
    intent
}

fn falls_road(ui: &Ui, status: &Value, paired: bool, live: bool, w: f32) -> Option<Intent> {
    let state = status["state"].as_str().unwrap_or("idle");
    let active = matches!(state, "building" | "driving");
    if state == "idle" {
        quiet(ui, w, "Drive all five places with placeholder scenery and no combat. It starts on the Incursion pad.");
    }
    let (button, action) = if active {
        (Button::new("director-expedition", "Stop", "Takes the places out of the game"), "stop")
    } else {
        let off = if live { Some("Stop the Incursion pilot first") } else { (!paired).then_some("Pair with a game on Incursion first") };
        (Button::new("director-expedition", "Start", "Builds the places in the paired game").off(off), "start")
    };
    let clicked = buttons(ui, w, &[button]).is_some();
    if state != "idle" {
        quiet(ui, w, &format!("{state} · {} patches · {} instances", status["patches"], status["instances"]));
        if active && let Some(order) = order_line(&status["journey"]) {
            says(ui, w, &order);
        }
        wrong(ui, w, status["error"].as_str());
    }
    clicked.then_some(Intent::Expedition(action))
}

impl Panel {
    /// Draw the view over `[w, h]`.
    pub fn draw(&mut self, ui: &Ui, app: &mut App, room: [f32; 2]) {
        let paired = app
            .pairing
            .published
            .as_ref()
            .is_some_and(|v| v["state"] == "connected");
        if app.director_socket().is_some() || app.incursion_door.is_some() {
            app.director.check_account(system_runner());
        }
        let mut status = app.director.status();
        status["account"] = account_json(app.director.account().as_ref(), app.director.brain_info());
        let model = Model::from_status(&status, paired, app.director.last_run());
        let expedition = app.expedition.status();
        let live = app.incursion.status();
        let blockout = matches!(expedition["state"].as_str(), Some("building" | "driving"));
        let running = app.incursion.running();
        let mut intent = None;
        scroll(ui, "##director", room, || {
            let w = ui.content_region_avail()[0];
            if self.band(ui, 0, "director-firefight", "Firefight", &model.header()) {
                pane::inset(ui, w, |w| intent = self.firefight(ui, &model, w));
                self.run(ui, &model, w);
            }
            if self.band(ui, 1, "director-pilot", "Incursion, a test run", "") {
                pane::inset(ui, w, |w| {
                    let hit = incursion(ui, &live, incursion_off(&model, blockout), w);
                    wrong(ui, w, self.incursion_note.as_deref());
                    intent = hit.or(intent.take());
                });
            }
            if self.band(ui, 2, "director-falls-road", "Incursion, Falls Road", "") {
                pane::inset(ui, w, |w| {
                    let hit = falls_road(ui, &expedition, paired, running, w);
                    wrong(ui, w, self.expedition_note.as_deref());
                    intent = hit.or(intent.take());
                });
            }
        });
        match intent {
            Some(Intent::Incursion(params)) => {
                self.incursion_note = crate::api::Api::new()
                    .call(app, studio_proto::method::DIRECTOR_INCURSION, params)
                    .err()
                    .map(|e| e.message);
            }
            Some(Intent::Expedition(action)) => {
                self.expedition_note = crate::api::Api::new()
                    .call(app, studio_proto::method::DIRECTOR_EXPEDITION, json!({"action": action}))
                    .err()
                    .map(|e| e.message);
            }
            Some(Intent::Start(source)) => {
                let agent = (source == Source::Rush)
                    .then(|| model.account.pick(self.agent))
                    .flatten();
                self.note = start(app, source, agent).err();
            }
            Some(Intent::SignIn) => self.sign_in = true,
            Some(Intent::Stop) => self.note = app.director.stop().err(),
            Some(Intent::Rate(good)) => self.rate(app, &model, good),
            None => {}
        }
    }

    /// **Sign in** was pressed since the last call: the Console answers it by
    /// showing the assistant's connections, where the sign-ins are.
    pub fn take_sign_in(&mut self) -> bool {
        std::mem::take(&mut self.sign_in)
    }

    fn rate(&mut self, app: &App, model: &Model, good: bool) {
        let Some(run) = model.rate_target() else {
            return;
        };
        let mut params = json!({ "run": run, "good": good });
        if let Some(i) = self.feel {
            params["feel"] = json!(FEELS[i].1);
        }
        self.note = match trace::rate(&runs_dir(app), &params) {
            Ok(_) => {
                self.rated = Some(run.to_owned());
                None
            }
            Err(e) => Some(e),
        };
    }

    /// A part of the view, the `n`th, under a band that folds it. Whether
    /// it is open.
    fn band(&mut self, ui: &Ui, n: usize, id: &str, words: &str, note: &str) -> bool {
        let mut open = !self.shut[n];
        form::band(ui, id, words, note, &mut open);
        self.shut[n] = !open;
        open
    }

    /// The run's account, its commands and, once it is over, its rating.
    fn firefight(&mut self, ui: &Ui, m: &Model, w: f32) -> Option<Intent> {
        let mut intent = self.account_row(ui, &m.account, w);
        quiet(ui, w, &m.link_line());
        if let Some(why) = &m.ended {
            feedback::explain(ui, Level::Warning, &format!("Ended: {why}"), w);
        }
        wrong(ui, w, self.note.as_deref());

        let idle = m.snap.state == State::Idle;
        if idle && m.account.agents().len() > 1 {
            let labels = ["Codex", "Claude"];
            let on = self.agent.min(1);
            let tip = Tip::new("Agent", "Who directs the run that Director starts");
            if let Some(i) = Combo::new("director-agent", tip, labels[on], AGENT_W).choose(ui, &labels, on) {
                self.agent = i;
            }
        }
        let ids = Source::ALL.map(|s| format!("director-start-{}", s.label()));
        let mut all: Vec<Button<'_>> = Source::ALL.iter().zip(&ids).map(|(s, id)| Button::new(id, s.label(), s.does()).off(m.start_off(*s))).collect();
        all.push(Button::new("director-stop", "Stop", "Ends the run").off(idle.then_some("No run is on")));
        match buttons(ui, w, &all) {
            Some(n) if n < Source::ALL.len() => intent = Some(Intent::Start(Source::ALL[n])),
            Some(_) => intent = Some(Intent::Stop),
            None => {}
        }
        if idle {
            intent = self.rating(ui, m, w).or(intent);
            if m.nothing_yet() {
                quiet(ui, w, "Watch follows a run. Policy lets the plan's rules nudge it.");
            }
        }
        intent
    }

    /// What the run did: its pace, who plays, what was decided and what it
    /// cost in calls.
    fn run(&mut self, ui: &Ui, m: &Model, w: f32) {
        if m.snap.state == State::Idle && m.nothing_yet() {
            return;
        }
        if self.band(ui, 3, "director-pace", "Pace", &m.pace_line()) {
            pane::inset(ui, w, |w| pace_line(ui, &m.pace_span(), w));
        }
        if self.band(ui, 4, "director-players", "Players and zones", "") {
            pane::inset(ui, w, |w| match m.player_line() {
                Some(line) => says(ui, w, &line),
                None => quiet(ui, w, "No player read yet"),
            });
            self.zones(ui, m.zones());
        }
        if self.band(ui, 5, "director-decisions", "Decisions", "") {
            pane::inset(ui, w, |w| decisions(ui, &m.decisions, w));
        }
        if self.band(ui, 6, "director-meter", "Calls", "") {
            pane::inset(ui, w, |w| meter(ui, &m.meter, w));
        }
    }

    /// The account, by state. It runs no `rush`: the check runs on a
    /// thread (`Handle::check_account`).
    fn account_row(&self, ui: &Ui, a: &AccountView, w: f32) -> Option<Intent> {
        match a.state {
            AccountState::Ready | AccountState::Checking => quiet(ui, w, &a.line()),
            _ => feedback::explain(ui, Level::Warning, &a.line(), w),
        }
        match a.state {
            AccountState::NoRush => {
                button::web_link(ui, "director-install", "Install Rush", INSTALL_URL);
                quiet(ui, w, "or brew install 0xdeafcafe/tap/rush");
                None
            }
            AccountState::SignedOut => {
                let sign_in = Button::new("director-sign-in", "Sign in", "Shows the assistant's connections, where you sign in to Claude or Codex");
                buttons(ui, w, &[sign_in]).map(|_| Intent::SignIn)
            }
            _ => None,
        }
    }

    fn rating(&mut self, ui: &Ui, m: &Model, w: f32) -> Option<Intent> {
        let run = m.rate_target()?;
        says(ui, w, &format!("How was {run}?"));
        if self.rated.as_deref() == Some(run) {
            quiet(ui, w, "Rated. Rate it again to replace that");
        }
        crate::ui::kit::bar::action_group_spaced(ui, space::edge(), |row| {
            for (i, (name, _)) in FEELS.iter().enumerate() {
                let width = (size::CHECK + space::tab() + ui.calc_text_size(name)[0]).ceil();
                let id = format!("director-feel-{i}");
                let tip = Tip::new(name, "How hard the run was");
                if row.item(width, |ui| button::radio(ui, &id, &tip, self.feel == Some(i), false, None)) {
                    self.feel = Some(i);
                }
            }
        });
        let good = Button::new("director-good", "Good", "Keeps the run as a good one, with how hard it was");
        let bad = Button::new("director-not-good", "Not good", "Keeps the run as a bad one, with how hard it was");
        buttons(ui, w, &[good, bad]).map(|n| Intent::Rate(n == 0))
    }

    /// The zones, by the column pressed.
    fn zones(&mut self, ui: &Ui, zones: &[ZoneObs]) {
        if zones.is_empty() {
            return;
        }
        let number = |title| Column { title, width: 0.0, right: true };
        let columns = [Column { title: "Zone", width: 0.0, right: false }, number("Distance"), number("Reach, s"), number("Actors"), Column { title: "Seen", width: 0.0, right: false }];
        if let Some(by) = row::table_head(ui, "director-zones", &columns, self.sorted) {
            self.sorted = Some((by, self.sorted != Some((by, true))));
        }
        let mut rows: Vec<&ZoneObs> = zones.iter().collect();
        if let Some((by, down)) = self.sorted {
            rows.sort_by(|a, b| {
                let order = match by {
                    1 => a.player_wu.total_cmp(&b.player_wu),
                    2 => a.reach_s.total_cmp(&b.reach_s),
                    3 => a.actors.cmp(&b.actors),
                    4 => seen(b).0.cmp(&seen(a).0),
                    _ => a.id.cmp(&b.id),
                };
                if down { order } else { order.reverse() }
            });
        }
        tight(ui, || {
            for z in rows {
                let cells = [z.id.to_string(), format!("{:.0}", z.player_wu), format!("{:.0}", z.reach_s), z.actors.to_string(), seen(z).1.to_owned()];
                row::table_row(ui, &format!("director-zone-{}", z.id), &columns, &cells.each_ref().map(String::as_str), false, false, None);
            }
        });
    }
}

/// How much of a zone the player saw, to sort by and in words.
fn seen(z: &ZoneObs) -> (u8, &'static str) {
    match (z.looked_30s, z.visited) {
        (true, _) => (2, "looked"),
        (_, true) => (1, "visited"),
        _ => (0, ""),
    }
}

fn start(app: &mut App, source: Source, agent: Option<&str>) -> Result<(), String> {
    if source == Source::Rush {
        // The Rush start builds the session on a thread and checks the
        // account: it is `director.start`'s own path.
        let mut params = json!({ "source": "rush" });
        if let Some(agent) = agent {
            params["agent"] = json!(agent);
        }
        return crate::api::Api::new()
            .call(app, "director.start", params)
            .map(|_| ())
            .map_err(|e| e.message);
    }
    let mode = source.mode();
    let (endpoint, _) = crate::api::preview::paired(app).map_err(|e| e.message)?;
    let opts = StartOpts {
        mode,
        ..StartOpts::default()
    };
    let dir = runs_dir(app);
    app.director.start(&endpoint, opts, None, dir).map(|_| ())
}

/// The pace line over its target, [`PACE_SPAN`] seconds wide.
fn pace_line(ui: &Ui, points: &[[f32; 3]], width: f32) {
    let height = size::PANE_TOOLS * 2.0;
    Area::here(ui, [width, height]).draw(ui, |area| {
        let ([x, y], _) = area.corners();
        let dl = theme::paint();
        Canvas { origin: [x, y], size: [width, height] }.ground(&dl, theme::ink(t::DOCUMENT));
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return;
        };
        let top = points.iter().fold(1.0_f32, |m, p| m.max(p[1]).max(p[2]));
        let end = last[0].max(first[0] + 1.0);
        let trace = Canvas { origin: [x, y + 3.0], size: [width, height - 6.0] };
        for (n, ink, thick) in [(2, t::DIM, 1.0), (1, t::ACCENT, 1.5)] {
            let samples: Vec<_> = points
                .iter()
                .map(|p| {
                    let t = ((p[0] - (end - PACE_SPAN)) / PACE_SPAN).clamp(0.0, 1.0);
                    trace.point([t, p[n] / top])
                })
                .collect();
            Stroke::Joined.draw(&dl, &samples, theme::ink(ink), thick);
        }
    });
}

/// Each decision: what it did, what the gate said and why.
fn decisions(ui: &Ui, all: &[DecisionView], w: f32) {
    if all.is_empty() {
        quiet(ui, w, "No decisions yet");
    }
    for d in all {
        let level = match d.verdict.split(' ').next() {
            Some("ok") => Level::Done,
            Some("refused") => Level::Error,
            Some("stale" | "clipped") => Level::Warning,
            _ => Level::Info,
        };
        let said: Vec<&str> = [d.verdict.as_str(), d.reason.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
        let mut words = format!("{}: {}", d.verb, said.join(", "));
        if !d.why.is_empty() {
            words.push_str(&format!(". {}", d.why));
        }
        feedback::explain(ui, level, &words, w);
    }
}

fn meter(ui: &Ui, meter: &MeterView, w: f32) {
    says(ui, w, &meter.turns_line());
    wrong(ui, w, meter.out_of_turns_line());
    if let Some(line) = meter.slow_line() {
        feedback::explain(ui, Level::Warning, line, w);
    }
    for line in [meter.acts_line(), meter.pushes_line(), meter.latency_line(), meter.cadence_line()] {
        quiet(ui, w, &line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: &str, extra: Value) -> Value {
        let mut v = json!({ "state": state });
        for (k, x) in extra.as_object().cloned().unwrap_or_default() {
            v[k] = x;
        }
        v
    }

    fn running() -> Value {
        let snap = Snapshot {
            state: State::Running,
            source: Some(Mode::Policy),
            run: Some("r1".into()),
            t: Some(125),
            plan: Some("open-field-1".into()),
        };
        let mut v = serde_json::to_value(&snap).unwrap();
        v["pace"] = json!([[10.0, 0.1, 0.5], [60.0, 0.4, 0.5], [125.0, 0.62, 0.7]]);
        v["decisions"] = json!([{
            "decision": { "id": 3, "reply": { "actions": [{ "verb": "spawn_squad" }], "why": "quiet for 20 s" } },
            "gate": [{ "kind": "clipped", "reason": "count cut to 4" }],
            "dry": true
        }]);
        v["meter"] = json!({
            "pushes": 4, "turns": 3, "turns_left": 146,
            "turn_ms_p50": 800, "turn_ms_p95": 1900, "act_ms_p50": 300, "act_ms_p95": 700,
            "acts": 6, "ok": 2, "clipped": 1, "stale": 1, "refused": 2, "waits": 1,
            "skipped": 0, "mid_turn": 0, "interrupts": 0, "fallbacks": 0,
            "cadence_s": 15, "slow": false
        });
        v
    }

    #[test]
    fn expedition_orders_show_the_clock_or_hold_progress() {
        let mut j = json!({"order":"BEAT THE DROP", "phase":"active", "retries":2,
            "race":{"remaining_ticks":31}});
        assert_eq!(order_line(&j).unwrap(), "BEAT THE DROP · 2 retries left · 2 s left");
        j["race"] = Value::Null;
        j["hold"] = json!({"required_ticks":600,"held_ticks":299});
        assert!(order_line(&j).unwrap().contains("9/20 s"));
        j["hold"]["activated"] = json!(true);
        assert!(order_line(&j).unwrap().contains("exit"));
        j["phase"] = json!("respawn");
        assert!(order_line(&j).unwrap().contains("checkpoint"));
    }

    #[test]
    fn idle_names_the_state_and_offers_watch_and_policy() {
        let m = Model::from_status(&status("idle", json!({})), true, None);
        assert_eq!(m.header(), "Idle");
        assert_eq!(m.pace_line(), "no pace yet");
        assert_eq!(m.start_off(Source::Watch), None);
        assert_eq!(m.start_off(Source::Policy), None);
        assert_eq!(m.start_off(Source::Rush), Some("Checking the Rush account"));
        assert_eq!(m.rate_target(), None);
    }

    #[test]
    fn an_unpaired_game_turns_start_off() {
        let m = Model::from_status(&status("idle", json!({})), false, None);
        assert!(m.start_off(Source::Watch).unwrap().contains("Pair"));
        assert_eq!(m.link_line(), "no game paired");
    }

    #[test]
    fn watching_shows_the_source_and_the_clock_and_blocks_a_second_start() {
        let v = status(
            "watching",
            json!({ "source": "off", "t": 61, "plan": "open-field-1" }),
        );
        let m = Model::from_status(&v, true, Some("r1".into()));
        assert_eq!(m.header(), "Watching · Watch · open-field-1 · 1:01");
        assert!(m.start_off(Source::Policy).unwrap().contains("run is on"));
        assert_eq!(m.rate_target(), None);
    }

    #[test]
    fn running_reads_the_meter_the_pace_and_the_decision() {
        let m = Model::from_status(&running(), true, Some("r1".into()));
        assert_eq!(m.header(), "Running · Policy · open-field-1 · 2:05");
        assert_eq!(m.pace_line(), "pace 0.62 against target 0.70");
        assert_eq!(m.pace_span().len(), 3);
        assert_eq!(m.meter.turns_line(), "4 pushes · 3 turns · 146 left");
        assert_eq!(
            m.meter.latency_line(),
            "push to first call p50 300 ms · p95 700 ms · turn p50 800 ms · p95 1900 ms"
        );
        assert_eq!(
            m.meter.acts_line(),
            "6 calls · ok 2 · clipped 1 · refused 2 · stale 1"
        );
        assert_eq!(
            m.meter.pushes_line(),
            "waits 1 · skipped 0 · mid-turn 0 · interrupts 0 · fallbacks 0"
        );
        assert_eq!(m.meter.cadence_line(), "cadence 15 s");
        assert_eq!(m.meter.slow_line(), None);
        assert!(!m.meter.out_of_turns());
        assert_eq!(
            m.decisions,
            vec![DecisionView {
                id: 3,
                verb: "spawn_squad".into(),
                verdict: "clipped (dry)".into(),
                reason: "count cut to 4".into(),
                why: "quiet for 20 s".into(),
            }]
        );
    }

    #[test]
    fn the_pace_line_keeps_the_last_two_minutes() {
        let mut v = running();
        v["pace"] = json!([[0.0, 0.1, 0.5], [30.0, 0.2, 0.5], [200.0, 0.3, 0.5]]);
        let m = Model::from_status(&v, true, None);
        assert_eq!(m.pace_span(), vec![[200.0, 0.3, 0.5]]);
    }

    #[test]
    fn using_the_last_turn_is_out_of_turns() {
        let mut v = running();
        v["meter"]["turns_left"] = json!(0);
        let m = Model::from_status(&v, true, None);
        assert!(m.meter.out_of_turns());
        assert_eq!(m.meter.turns_line(), "4 pushes · 3 turns · 0 left");
        assert!(m.meter.out_of_turns_line().unwrap().starts_with("Out of turns"));
    }

    fn with_account(account: Value) -> Model {
        let mut v = status("idle", json!({}));
        v["account"] = account;
        Model::from_status(&v, true, None)
    }

    #[test]
    fn adaptive_start_requires_codex_and_excludes_the_blockout() {
        let mut m = with_account(json!({"state":"ready","claude":true}));
        assert!(incursion_off(&m, false).unwrap().contains("Codex"));
        m.account.codex = true;
        assert_eq!(incursion_off(&m, false), None);
        assert!(incursion_off(&m, true).unwrap().contains("Falls Road"));
        m.paired = false;
        assert!(incursion_off(&m, false).unwrap().contains("Pair"));
    }

    #[test]
    fn a_slow_session_is_called_slow() {
        let mut v = running();
        v["meter"]["slow"] = json!(true);
        v["meter"]["cadence_s"] = json!(30);
        let m = Model::from_status(&v, true, None);
        assert!(m.meter.slow_line().unwrap().starts_with("Slow"));
        assert_eq!(m.meter.cadence_line(), "cadence 30 s");
    }

    #[test]
    fn the_meter_names_no_money_and_no_tokens() {
        let m = Model::from_status(&running(), true, None).meter;
        let all = [
            m.turns_line(),
            m.acts_line(),
            m.pushes_line(),
            m.latency_line(),
            m.cadence_line(),
        ]
        .join(" ")
        .to_lowercase();
        assert!(!all.contains('$') && !all.contains("token") && !all.contains("cost"));
    }

    #[test]
    fn no_account_answer_yet_is_checking() {
        let m = Model::from_status(&status("idle", json!({})), true, None);
        assert_eq!(m.account.state, AccountState::Checking);
        assert_eq!(m.account.line(), "Checking your Rush account");
        assert_eq!(m.start_off(Source::Rush), Some("Checking the Rush account"));
    }

    #[test]
    fn no_rush_names_why_and_keeps_the_director_off() {
        let m = with_account(json!({ "state": "no_rush", "why": "not on PATH", "claude": false, "codex": false }));
        assert_eq!(m.account.line(), "Rush is not installed (not on PATH)");
        assert_eq!(m.start_off(Source::Rush), Some("Install Rush first"));
        assert_eq!(m.start_off(Source::Policy), None);
    }

    #[test]
    fn an_old_rush_names_its_version_and_the_upgrade() {
        let m = with_account(json!({ "state": "old_rush", "version": "0.1.0-beta.40", "claude": false, "codex": false }));
        assert_eq!(
            m.account.line(),
            "Rush 0.1.0-beta.40 is too old for the Director: brew upgrade rush"
        );
        assert_eq!(m.start_off(Source::Rush), Some("Update Rush (brew upgrade rush)"));
        let unread = with_account(json!({ "state": "old_rush", "claude": false, "codex": false }));
        assert!(unread.account.line().contains("version unreadable"));
    }

    #[test]
    fn a_signed_out_rush_offers_sign_in_and_keeps_the_director_off() {
        let m = with_account(json!({ "state": "signed_out", "version": "0.1.0-beta.48", "claude": false, "codex": false }));
        assert_eq!(m.account.line(), "Rush has no Claude or Codex signed in");
        assert_eq!(
            m.start_off(Source::Rush),
            Some("Sign in to Claude or Codex in Rush")
        );
        assert!(m.account.agents().is_empty());
    }

    #[test]
    fn a_ready_rush_turns_the_director_on_and_picks_between_both_agents() {
        let both = with_account(json!({ "state": "ready", "claude": true, "codex": true }));
        assert_eq!(both.start_off(Source::Rush), None);
        assert_eq!(both.account.line(), "Rush ready · codex and claude");
        assert_eq!(both.account.agents(), vec!["codex", "claude"]);
        assert_eq!(both.account.pick(0), Some("codex"));
        assert_eq!(both.account.pick(1), Some("claude"));
        let only = with_account(json!({ "state": "ready", "claude": true, "codex": false }));
        assert_eq!(only.account.agents(), vec!["claude"]);
        assert_eq!(only.account.pick(1), Some("claude"));
    }

    #[test]
    fn a_ready_account_in_a_run_shows_the_agent_model_and_short_session() {
        let m = with_account(json!({
            "state": "ready", "claude": false, "codex": true,
            "agent": "codex", "model": "gpt-6-luna", "session": "c4d2269b-1111-2222"
        }));
        assert_eq!(
            m.account.line(),
            "Rush ready · codex · running codex gpt-6-luna · session c4d2269b"
        );
    }

    #[test]
    fn the_director_button_needs_a_paired_game_and_no_run_on() {
        let mut v = status("running", json!({}));
        v["account"] = json!({ "state": "ready", "claude": false, "codex": true });
        let m = Model::from_status(&v, true, None);
        assert!(m.start_off(Source::Rush).unwrap().contains("run is on"));
        let mut v = status("idle", json!({}));
        v["account"] = json!({ "state": "ready", "claude": false, "codex": true });
        let m = Model::from_status(&v, false, None);
        assert!(m.start_off(Source::Rush).unwrap().contains("Pair"));
    }

    #[test]
    fn the_director_source_is_named_director() {
        assert_eq!(Source::Rush.label(), "Director");
        assert_eq!(mode_word(Mode::Rush), "Director");
    }

    #[test]
    fn after_a_stop_the_last_run_is_the_one_to_rate() {
        let m = Model::from_status(&status("idle", json!({})), true, Some("r9".into()));
        assert_eq!(m.rate_target(), Some("r9"));
    }

    #[test]
    fn only_the_last_eight_decisions_show_newest_first() {
        let rows: Vec<Value> = (1..=10)
            .map(|i| json!({ "decision": { "id": i, "reply": { "actions": [], "why": "" } }, "gate": [], "dry": false }))
            .collect();
        let v = status("running", json!({ "decisions": rows }));
        let m = Model::from_status(&v, true, None);
        assert_eq!(m.decisions.len(), 8);
        assert_eq!((m.decisions[0].id, m.decisions[7].id), (10, 3));
        assert_eq!(m.decisions[0].verb, "wait");
        assert_eq!(m.decisions[0].verdict, "none");
    }
}
