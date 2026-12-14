//! The Console's Director view (docs/apps/studio/director.md): the run
//! drawn from what `director.status` reports (`Handle::status`, the run's
//! `Snapshot` and its shared reads), never from a call to the game.
//!
//! [`Model`] is the whole view as text and numbers, built from that answer;
//! [`Panel::draw`] only lays it out and turns a click into a call on the
//! run's `Handle` or `director.rate`'s own function.

use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, Ui, WindowFlags};
use serde_json::{Value, json};

use crate::ai::keys::KeyStore;
use crate::app::App;
use crate::director::brain::KEY_SERVICE;
use crate::director::obs::{Obs, PlayerObs, ZoneObs};
use crate::director::run::{Mode, Snapshot, StartOpts, State};
use crate::director::trace::{self, Feel};
use crate::theme;
use crate::ui::controls;

/// Seconds of the pace line.
const PACE_SPAN: f32 = 120.0;
/// Decisions listed.
const SHOWN: usize = 8;
const NOT_BUILT: &str = "The Haiku source is not built yet";

/// One decision row as the table shows it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DecisionView {
    pub id: u64,
    pub verb: String,
    pub verdict: String,
    pub reason: String,
    pub why: String,
}

/// The meter's numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct MeterView {
    pub calls: u64,
    pub usd: f64,
    pub usd_cap: f64,
    pub tokens_in: u64,
    pub cache_read: u64,
    pub p50: u64,
    pub p95: u64,
    pub stale: u64,
    pub refused: u64,
    pub fallbacks: u64,
}

impl MeterView {
    fn from(v: &Value) -> Self {
        let n = |k: &str| v[k].as_u64().unwrap_or_default();
        let f = |k: &str| v[k].as_f64().unwrap_or_default();
        MeterView {
            calls: n("calls"),
            usd: f("usd"),
            usd_cap: f("usd_cap"),
            tokens_in: n("tokens_in"),
            cache_read: n("cache_read"),
            p50: n("latency_ms_p50"),
            p95: n("latency_ms_p95"),
            stale: n("stale"),
            refused: n("refused"),
            fallbacks: n("fallbacks"),
        }
    }

    pub fn over_cap(&self) -> bool {
        self.usd_cap > 0.0 && self.usd >= self.usd_cap
    }

    /// Whole percent of input tokens read from the cache.
    pub fn cache_share(&self) -> Option<u64> {
        (self.tokens_in > 0).then(|| self.cache_read * 100 / self.tokens_in)
    }

    pub fn dollars(&self) -> String {
        format!("${:.4} of ${:.2}", self.usd, self.usd_cap)
    }

    pub fn calls_line(&self) -> String {
        let share = self
            .cache_share()
            .map_or("no input yet".to_owned(), |p| format!("{p}% cache read"));
        format!("{} calls · {} · {share}", self.calls, self.dollars())
    }

    pub fn latency_line(&self) -> String {
        format!("latency p50 {} ms · p95 {} ms", self.p50, self.p95)
    }

    pub fn trouble_line(&self) -> String {
        format!(
            "stale {} · refused {} · fallbacks {}",
            self.stale, self.refused, self.fallbacks
        )
    }
}

/// Everything the view shows, read from one `director.status` answer.
#[derive(Clone, Debug)]
pub(super) struct Model {
    pub snap: Snapshot,
    pub paired: bool,
    pub key: bool,
    pub obs: Option<Obs>,
    pub pace: Vec<[f32; 3]>,
    pub decisions: Vec<DecisionView>,
    pub meter: MeterView,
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
    /// From `Handle::status` (with or without the API's `game` and
    /// `key_present`, which the caller passes).
    pub fn from_status(v: &Value, paired: bool, key: bool, last_run: Option<String>) -> Model {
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
            key,
            obs: serde_json::from_value(v["obs"].clone()).ok(),
            pace,
            decisions: rows[from..].iter().rev().map(decision).collect(),
            meter: MeterView::from(&v["meter"]),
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

    /// The game's side: paired or not, and the key.
    pub fn link_line(&self) -> String {
        let game = if self.paired {
            "game paired"
        } else {
            "no game paired"
        };
        let key = if self.key {
            "key in the Keychain"
        } else {
            "no key in the Keychain (service anthropic)"
        };
        format!("{game} · {key}")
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

    pub fn zones(&self) -> &[ZoneObs] {
        self.obs.as_ref().map_or(&[], |o| o.zones.as_slice())
    }

    /// Why Start is off for a source, or `None` when it can start.
    pub fn start_off(&self, source: Source) -> Option<&'static str> {
        if source == Source::Haiku {
            return Some(NOT_BUILT);
        }
        if self.snap.state != State::Idle {
            return Some("A run is on; stop it first");
        }
        if !self.paired {
            return Some("Pair with a game first (game.connect)");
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
    Haiku,
}

impl Source {
    const ALL: [Source; 3] = [Source::Watch, Source::Policy, Source::Haiku];

    fn label(self) -> &'static str {
        match self {
            Source::Watch => "Watch",
            Source::Policy => "Policy",
            Source::Haiku => "Haiku",
        }
    }

    fn mode(self) -> Option<Mode> {
        match self {
            Source::Watch => Some(Mode::Off),
            Source::Policy => Some(Mode::Policy),
            Source::Haiku => None,
        }
    }
}

/// What a click asks the panel to do after the frame is drawn.
enum Intent {
    Start(Source),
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
    /// The run already rated.
    rated: Option<String>,
}

fn runs_dir(app: &App) -> std::path::PathBuf {
    app.data_root().join("director").join("runs")
}

impl Panel {
    pub fn draw(&mut self, ui: &Ui, app: &mut App) {
        let paired = app
            .pairing
            .published
            .as_ref()
            .is_some_and(|v| v["state"] == "connected");
        let key = app.ai.keys().present(KEY_SERVICE);
        let model =
            Model::from_status(&app.director.status(), paired, key, app.director.last_run());
        let mut intent = None;
        theme::panel_pane(ui, "##console-director", 0.0, WindowFlags::empty(), || {
            intent = self.body(ui, &model);
        });
        match intent {
            Some(Intent::Start(source)) => self.note = start(app, source).err(),
            Some(Intent::Stop) => self.note = app.director.stop().err(),
            Some(Intent::Rate(good)) => self.rate(app, &model, good),
            None => {}
        }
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

    fn body(&mut self, ui: &Ui, m: &Model) -> Option<Intent> {
        let mut intent = None;
        ui.text(m.header());
        ui.text_disabled(m.link_line());
        if let Some(why) = &m.ended {
            ui.text_colored(theme::WARN, format!("Ended: {why}"));
        }
        if let Some(note) = &self.note {
            ui.text_colored(theme::ERROR, note);
        }

        controls::action_group(ui, |row| {
            for source in Source::ALL {
                let off = m.start_off(source);
                if row.action_off(
                    &format!("Start {}", source.label()),
                    &format!("director-start-{}", source.label()),
                    off,
                ) {
                    intent = Some(Intent::Start(source));
                }
            }
            let off = (m.snap.state == State::Idle).then_some("No run is on");
            if row.action_off("Stop", "director-stop", off) {
                intent = Some(Intent::Stop);
            }
        });

        if m.snap.state == State::Idle {
            self.rating(ui, m, &mut intent);
            if m.obs.is_none() && m.decisions.is_empty() {
                ui.text_disabled(
                    "Start Watch to follow a run, or Policy to let the plan's rules nudge it.",
                );
                return intent;
            }
        }

        theme::group_header(ui, "Pace");
        ui.text(m.pace_line());
        pace_line(ui, &m.pace_span());

        theme::group_header(ui, "Players and zones");
        match m.player_line() {
            Some(line) => ui.text(line),
            None => ui.text_disabled("No player read yet"),
        }
        zone_table(ui, m.zones());

        theme::group_header(ui, "Decisions");
        decision_table(ui, &m.decisions);

        theme::group_header(ui, "Meter");
        let meter = &m.meter;
        let colour = if meter.over_cap() {
            theme::ERROR
        } else {
            theme::TEXT
        };
        ui.text_colored(colour, meter.calls_line());
        if meter.over_cap() {
            ui.text_colored(
                theme::ERROR,
                "Over the cap: the plan's rules carry on, the model is not asked",
            );
        }
        ui.text_disabled(meter.latency_line());
        ui.text_disabled(meter.trouble_line());
        intent
    }

    fn rating(&mut self, ui: &Ui, m: &Model, intent: &mut Option<Intent>) {
        let Some(run) = m.rate_target() else { return };
        theme::group_header(ui, &format!("Rate {run}"));
        if self.rated.as_deref() == Some(run) {
            ui.text_disabled("Rated. Rate again to replace it.");
        }
        let labels: Vec<&str> = FEELS.iter().map(|f| f.0).collect();
        if let Some(i) = controls::segmented(
            ui,
            &labels,
            "director-feel",
            self.feel.unwrap_or(usize::MAX),
        ) {
            self.feel = Some(i);
        }
        controls::action_group(ui, |row| {
            if row.action_off("Good", "director-good", None) {
                *intent = Some(Intent::Rate(true));
            }
            if row.action_off("Not good", "director-not-good", None) {
                *intent = Some(Intent::Rate(false));
            }
        });
    }
}

fn start(app: &mut App, source: Source) -> Result<(), String> {
    let mode = source.mode().ok_or(NOT_BUILT)?;
    let (endpoint, _) = crate::api::preview::paired(app).map_err(|e| e.message)?;
    let opts = StartOpts {
        mode,
        ..StartOpts::default()
    };
    let dir = runs_dir(app);
    app.director.start(&endpoint, opts, None, dir).map(|_| ())
}

/// The pace line over its target, [`PACE_SPAN`] seconds wide.
fn pace_line(ui: &Ui, points: &[[f32; 3]]) {
    let width = ui.content_region_avail()[0].max(1.0);
    let height = 56.0;
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([width, height]);
    let dl = ui.get_window_draw_list();
    dl.add_rect([x, y], [x + width, y + height], theme::INPUT)
        .filled(true)
        .build();
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    let top = points.iter().fold(1.0_f32, |m, p| m.max(p[1]).max(p[2]));
    let end = last[0].max(first[0] + 1.0);
    let at = |t: f32, v: f32| {
        [
            x + width * ((t - (end - PACE_SPAN)) / PACE_SPAN).clamp(0.0, 1.0),
            y + height - 3.0 - (height - 6.0) * (v / top),
        ]
    };
    dl.add_polyline(points.iter().map(|p| at(p[0], p[2])).collect(), theme::DIM)
        .thickness(1.0)
        .build();
    dl.add_polyline(
        points.iter().map(|p| at(p[0], p[1])).collect(),
        theme::ACCENT,
    )
    .thickness(1.5)
    .build();
}

fn zone_table(ui: &Ui, zones: &[ZoneObs]) {
    if zones.is_empty() {
        return;
    }
    if let Some(_t) = ui.begin_table_with_flags("##director-zones", 5, theme::table_flags()) {
        ui.table_setup_column(
            "Zone",
            TableColumnFlags::NONE,
            Some(TableColumnWidth::Stretch(1.0)),
        );
        for head in ["Distance wu", "Reach s", "Actors", "Seen"] {
            ui.table_setup_column(
                head,
                TableColumnFlags::NONE,
                Some(TableColumnWidth::Stretch(1.0)),
            );
        }
        theme::table_head(ui, &[1, 2, 3]);
        for z in zones {
            ui.table_next_row();
            ui.table_next_column();
            ui.text(z.id.to_string());
            for v in [
                format!("{:.0}", z.player_wu),
                format!("{:.0}", z.reach_s),
                z.actors.to_string(),
            ] {
                ui.table_next_column();
                theme::cell_right(ui, &v);
            }
            ui.table_next_column();
            ui.text(if z.looked_30s {
                "looked"
            } else if z.visited {
                "visited"
            } else {
                "-"
            });
        }
    }
}

fn decision_table(ui: &Ui, rows: &[DecisionView]) {
    if rows.is_empty() {
        ui.text_disabled("No decisions yet");
        return;
    }
    if let Some(_t) = ui.begin_table_with_flags("##director-decisions", 4, theme::table_flags()) {
        ui.table_setup_column(
            "Verb",
            TableColumnFlags::NONE,
            Some(TableColumnWidth::Stretch(1.2)),
        );
        ui.table_setup_column(
            "Verdict",
            TableColumnFlags::NONE,
            Some(TableColumnWidth::Stretch(1.0)),
        );
        ui.table_setup_column(
            "Reason",
            TableColumnFlags::NONE,
            Some(TableColumnWidth::Stretch(2.0)),
        );
        ui.table_setup_column(
            "Why",
            TableColumnFlags::NONE,
            Some(TableColumnWidth::Stretch(3.0)),
        );
        theme::table_head(ui, &[]);
        for r in rows {
            ui.table_next_row();
            ui.table_next_column();
            ui.text(&r.verb);
            ui.table_next_column();
            let colour = match r.verdict.split(' ').next() {
                Some("ok") => theme::OK,
                Some("refused") => theme::ERROR,
                Some("stale" | "clipped") => theme::WARN,
                _ => theme::DIM,
            };
            ui.text_colored(colour, &r.verdict);
            ui.table_next_column();
            ui.text_disabled(&r.reason);
            ui.table_next_column();
            ui.text(&r.why);
        }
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
        v["pace"] = json!([[0.0, 0.1, 0.5], [60.0, 0.4, 0.5], [125.0, 0.62, 0.7]]);
        v["decisions"] = json!([{
            "decision": { "id": 3, "reply": { "actions": [{ "verb": "spawn_squad" }], "why": "quiet for 20 s" } },
            "gate": [{ "kind": "clipped", "reason": "count cut to 4" }],
            "dry": true
        }]);
        v["meter"] = json!({
            "calls": 4, "usd": 0.0123, "usd_cap": 0.25, "tokens_in": 1000, "cache_read": 620,
            "latency_ms_p50": 800, "latency_ms_p95": 1900, "stale": 1, "refused": 2, "fallbacks": 0
        });
        v
    }

    #[test]
    fn idle_names_the_state_and_offers_watch_and_policy() {
        let m = Model::from_status(&status("idle", json!({})), true, true, None);
        assert_eq!(m.header(), "Idle");
        assert_eq!(m.pace_line(), "no pace yet");
        assert_eq!(m.start_off(Source::Watch), None);
        assert_eq!(m.start_off(Source::Policy), None);
        assert_eq!(m.start_off(Source::Haiku), Some(NOT_BUILT));
        assert_eq!(m.rate_target(), None);
    }

    #[test]
    fn an_unpaired_game_turns_start_off() {
        let m = Model::from_status(&status("idle", json!({})), false, true, None);
        assert!(m.start_off(Source::Watch).unwrap().contains("Pair"));
        assert_eq!(m.link_line(), "no game paired · key in the Keychain");
    }

    #[test]
    fn watching_shows_the_source_and_the_clock_and_blocks_a_second_start() {
        let v = status(
            "watching",
            json!({ "source": "off", "t": 61, "plan": "open-field-1" }),
        );
        let m = Model::from_status(&v, true, true, Some("r1".into()));
        assert_eq!(m.header(), "Watching · Watch · open-field-1 · 1:01");
        assert!(m.start_off(Source::Policy).unwrap().contains("run is on"));
        assert_eq!(m.rate_target(), None);
    }

    #[test]
    fn running_reads_the_meter_the_pace_and_the_decision() {
        let m = Model::from_status(&running(), true, true, Some("r1".into()));
        assert_eq!(m.header(), "Running · Policy · open-field-1 · 2:05");
        assert_eq!(m.pace_line(), "pace 0.62 against target 0.70");
        assert_eq!(m.pace_span().len(), 3);
        assert_eq!(
            m.meter.calls_line(),
            "4 calls · $0.0123 of $0.25 · 62% cache read"
        );
        assert_eq!(m.meter.latency_line(), "latency p50 800 ms · p95 1900 ms");
        assert_eq!(m.meter.trouble_line(), "stale 1 · refused 2 · fallbacks 0");
        assert!(!m.meter.over_cap());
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
        let m = Model::from_status(&v, true, true, None);
        assert_eq!(m.pace_span(), vec![[200.0, 0.3, 0.5]]);
    }

    #[test]
    fn spending_up_to_the_cap_is_over_cap() {
        let mut v = running();
        v["meter"]["usd"] = json!(0.25);
        let m = Model::from_status(&v, true, true, None);
        assert!(m.meter.over_cap());
        assert_eq!(m.meter.dollars(), "$0.2500 of $0.25");
    }

    #[test]
    fn no_key_is_said_with_its_service() {
        let m = Model::from_status(&status("idle", json!({})), true, false, None);
        assert_eq!(
            m.link_line(),
            "game paired · no key in the Keychain (service anthropic)"
        );
    }

    #[test]
    fn after_a_stop_the_last_run_is_the_one_to_rate() {
        let m = Model::from_status(&status("idle", json!({})), true, true, Some("r9".into()));
        assert_eq!(m.rate_target(), Some("r9"));
    }

    #[test]
    fn only_the_last_eight_decisions_show_newest_first() {
        let rows: Vec<Value> = (1..=10)
            .map(|i| json!({ "decision": { "id": i, "reply": { "actions": [], "why": "" } }, "gate": [], "dry": false }))
            .collect();
        let v = status("running", json!({ "decisions": rows }));
        let m = Model::from_status(&v, true, true, None);
        assert_eq!(m.decisions.len(), 8);
        assert_eq!((m.decisions[0].id, m.decisions[7].id), (10, 3));
        assert_eq!(m.decisions[0].verb, "wait");
        assert_eq!(m.decisions[0].verdict, "none");
    }
}
