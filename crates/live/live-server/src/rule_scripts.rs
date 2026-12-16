//! Game types: the rules workbench and published `.rules` files
//! (docs/live/live-server/api/live-api-rules.md "Game types",
//! docs/formats/rules/rules-presets.md, docs/formats/rules/rules-engine.md
//! "Workbench").
//!
//! `check` and `run` compile and run a script with the `rules` crate on
//! the server, so the web app needs no wasm toolchain: `check` measures a
//! script (`rules::workbench::check`) and `run` steps a scenario over
//! `rules::fake::FakeGame` (`rules::workbench::run`). `simulate` plays
//! generated matches of a script, one or a batch with a summary
//! (`rules::sim`). All three are public and rate-limited per client
//! address. `ide` answers the web editor's
//! completion, hover, signature, definition, references, tokens, outline,
//! format and diagnostics requests from `rules::ide`, in LSP's shapes, at
//! the same rate in a bucket of its own.
//!
//! A signed-in account publishes a game type that verifies: a `.rules`
//! file, its `use` modules and its presets, held by a server-signed
//! `RulesSaved` event on `rules-<hash>`. The presets are not in the IR,
//! so the hash is the script's; its first publisher publishes it again
//! with other presets or another visibility (a newer event on the same
//! stream), and anyone else's publish of the hash keeps theirs. Its author
//! or an admin deletes it with a `RulesDeleted` tombstone on the same
//! stream. Each preset is a variant the server derives on read
//! (`variants::game_type::from_preset`); a preset's visibility and delete
//! are its game type's. The
//! projection below is rebuilt from the log on both homes; `GET
//! /v1/game-types/{hash}/ir` compiles the source again, which gives the
//! same bytes the hash names.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};

use axum::Extension;
use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use live_proto::rules::{
    self as wire, Deleted, KINDS, MAX_PER_AUTHOR, MAX_SOURCE, PresetVariant, RULES_DELETED, RULES_SAVED,
    Saved, Script, ScriptList, ScriptSummary, Visibility,
};
use live_proto::{Author, ErrorCode, Gamertag, Xuid, lxm};
use rules::vm::Input;
use rules::sim;
use rules::workbench::{self, Limit, Problem, RunError, Scenario, Seat, Step};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::app::{ApiError, Live, conflict, forbidden, invalid, not_found};
use crate::dispatch::Subscriber;
use crate::http::{ClientIp, bearer, body_bytes};
use crate::store::{RecordedEvent, StoreError};

type ApiResult<T> = Result<T, ApiError>;

/// A request body: the source (at most [`MAX_SOURCE`] bytes) as JSON text,
/// whose escapes may double it, plus a scenario.
pub const MAX_BODY: usize = 2 * MAX_SOURCE + 256 * 1024;

/// Check and run requests per client address: a burst of 20, then two a
/// second (typing with a debounce stays under it).
pub const RATE: (f64, u32) = (2.0, 20);

// ---------- the projection ----------

/// The name a game type's root file has in its own compile: a module
/// `use`s it only as a cycle.
pub const ROOT: &str = "game_type.rules";

#[derive(Debug, Clone)]
struct Kept {
    saved: Saved,
    saved_at: String,
    position: u64,
    /// Its presets' names, in the file's order.
    presets: Vec<String>,
}

/// A game type's source and modules compiled: its IR (when it compiles)
/// and its presets (`rules::lang::diagnose_files`).
pub fn compile_game_type(source: &str, modules: &BTreeMap<String, String>) -> rules::lang::Compiled {
    let read = |name: &str| modules.get(name).cloned();
    rules::lang::diagnose_files(ROOT, source, &read)
}

/// Every published game type, by hash.
#[derive(Debug, Default)]
pub struct RulesState {
    by_hash: BTreeMap<String, Kept>,
    /// Each author's hashes, oldest first.
    by_author: HashMap<Xuid, Vec<String>>,
    /// Events on each game type's stream: the version the next append
    /// expects.
    versions: HashMap<String, u64>,
}

impl RulesState {
    /// The saved hashes that start with `prefix` (lowercase hex), in order.
    pub fn hashes_with_prefix(&self, prefix: &str) -> Vec<String> {
        self.by_hash
            .range(prefix.to_string()..)
            .take_while(|(h, _)| h.starts_with(prefix))
            .map(|(h, _)| h.clone())
            .collect()
    }

    pub fn has(&self, hash: &str) -> bool {
        self.by_hash.contains_key(hash)
    }

    pub fn count_by(&self, author: Xuid) -> usize {
        self.by_author.get(&author).map_or(0, Vec::len)
    }

    fn next_version(&self, hash: &str) -> u64 {
        self.versions.get(&wire::stream(hash)).copied().unwrap_or(0)
    }

    fn apply(&mut self, e: &RecordedEvent) {
        if !KINDS.contains(&e.body.kind.as_str()) {
            return;
        }
        *self.versions.entry(e.body.stream.clone()).or_default() += 1;
        if e.body.kind == RULES_DELETED {
            let Ok(d) = serde_json::from_value::<Deleted>(e.body.data.clone()) else {
                return;
            };
            // Gone from every route; anyone may publish the hash again.
            if let Some(k) = self.by_hash.remove(&d.hash)
                && let Some(hashes) = self.by_author.get_mut(&k.saved.author)
            {
                hashes.retain(|h| *h != d.hash);
            }
            return;
        }
        let Ok(saved) = serde_json::from_value::<Saved>(e.body.data.clone()) else {
            return;
        };
        // Its first publisher's newer file replaces it; nobody else's does.
        if self.by_hash.get(&saved.hash).is_some_and(|k| k.saved.author != saved.author) {
            return;
        }
        if !self.by_hash.contains_key(&saved.hash) {
            self.by_author
                .entry(saved.author)
                .or_default()
                .push(saved.hash.clone());
        }
        let presets = compile_game_type(&saved.source, &saved.modules)
            .presets
            .into_iter()
            .map(|p| p.name)
            .collect();
        self.by_hash.insert(
            saved.hash.clone(),
            Kept {
                saved,
                saved_at: e.body.at.clone(),
                position: e.position,
                presets,
            },
        );
    }
}

/// The game types' projection.
#[derive(Default)]
pub struct Rules {
    state: RwLock<RulesState>,
}

impl Rules {
    pub fn read(&self) -> std::sync::RwLockReadGuard<'_, RulesState> {
        self.state.read().unwrap()
    }
}

impl Subscriber for Rules {
    fn name(&self) -> &str {
        "rules"
    }

    fn apply(&self, event: &RecordedEvent) {
        if KINDS.contains(&event.body.kind.as_str()) {
            self.state.write().unwrap().apply(event);
        }
    }
}

// ---------- wire shapes ----------

#[derive(Debug, Serialize)]
pub struct WireProblem {
    pub line: u32,
    pub col: u32,
    pub message: String,
}

impl From<Problem> for WireProblem {
    fn from(p: Problem) -> Self {
        WireProblem {
            line: p.line,
            col: p.col,
            message: p.message,
        }
    }
}

#[derive(Debug, Serialize)]
struct WireHandler {
    event: String,
    worst_ops: u64,
}

#[derive(Debug, Serialize)]
struct WireSlots {
    scope: &'static str,
    used: usize,
    limit: usize,
}

#[derive(Debug, Serialize)]
struct WireCap {
    name: String,
    words: &'static str,
    grantable: bool,
    known: bool,
}

#[derive(Debug, Serialize)]
struct WireReport {
    worst_tick_ops: u64,
    budget: u64,
    fits: bool,
    costliest: Option<String>,
    handlers: Vec<WireHandler>,
    slots: Vec<WireSlots>,
    ir_bytes: usize,
    ir_limit: usize,
    capabilities: Vec<WireCap>,
    unhostable: Vec<&'static str>,
    /// What a map needs: the labels the script declares.
    labels: Vec<workbench::LabelLine>,
    /// The smallest map that passes, as a scenario's `map` lists things.
    minimal: Vec<rules::scenario::ScenarioLabel>,
}

/// `POST /v1/game-types/check`'s answer.
#[derive(Debug, Serialize)]
pub struct CheckView {
    ok: bool,
    hash: Option<String>,
    name: Option<String>,
    version: Option<u16>,
    errors: Vec<WireProblem>,
    /// The compile's warnings; the script still checks `ok`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<WireProblem>,
    report: Option<WireReport>,
    /// The options the script declares, when it checks clean
    /// ([`crate::game_variants::option_views`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    options: Vec<crate::game_variants::OptionView>,
    /// Who scores the game, `script` or `carrier`, when it checks clean.
    #[serde(skip_serializing_if = "Option::is_none")]
    scoring: Option<&'static str>,
    /// The script's `about` text, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    about: Option<String>,
    /// The `settings` block in words: name, label, value text.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    settings: Vec<crate::game_variants::ScriptSetting>,
    /// The Quick Options marks, in the script's order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    quick: Vec<crate::game_variants::QuickView>,
}

fn check_view(c: workbench::Check) -> CheckView {
    CheckView {
        ok: c.ok,
        hash: c.hash,
        name: c.name,
        version: c.version,
        errors: c.errors.into_iter().map(Into::into).collect(),
        warnings: c.warnings.into_iter().map(Into::into).collect(),
        options: Vec::new(),
        scoring: None,
        about: None,
        settings: Vec::new(),
        quick: Vec::new(),
        report: c.report.map(|r| WireReport {
            worst_tick_ops: r.worst_tick_ops,
            budget: r.budget,
            fits: r.fits,
            costliest: r.costliest,
            handlers: r
                .handlers
                .into_iter()
                .map(|h| WireHandler {
                    event: h.event,
                    worst_ops: h.worst_ops,
                })
                .collect(),
            slots: r
                .slots
                .into_iter()
                .map(|s| WireSlots {
                    scope: s.scope,
                    used: s.used,
                    limit: s.limit,
                })
                .collect(),
            ir_bytes: r.ir_bytes,
            ir_limit: r.ir_limit,
            capabilities: r
                .capabilities
                .into_iter()
                .map(|c| WireCap {
                    name: c.name,
                    words: c.words,
                    grantable: c.grantable,
                    known: c.known,
                })
                .collect(),
            unhostable: r.unhostable,
            labels: r.labels,
            minimal: r.minimal,
        }),
    }
}

#[derive(Debug, Deserialize)]
struct SourceBody {
    source: String,
}

/// `POST /v1/game-types`: the root file and the files it `use`s, by name.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishBody {
    source: String,
    #[serde(default)]
    modules: BTreeMap<String, String>,
    #[serde(default)]
    visibility: Visibility,
}

/// `POST /v1/game-types/h2variant`: a game type not published, and the
/// preset whose file to make (none: the script's own variant).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileBody {
    source: String,
    #[serde(default)]
    modules: BTreeMap<String, String>,
    #[serde(default)]
    preset: Option<String>,
}

/// A seat of `POST /v1/game-types/run`'s scenario.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WireSeat {
    slot: u8,
    #[serde(default)]
    team: u8,
    #[serde(default)]
    lives: i32,
    /// The unit the player drives, for `enter`/`leave` events that name it.
    #[serde(default)]
    unit: Option<u32>,
}

/// One event of a scenario. `type` is the handler's event name.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum WireEvent {
    Init,
    RoundStart,
    RoundEnd,
    Kill {
        victim: u8,
        #[serde(default)]
        killer: Option<u8>,
    },
    Spawn {
        player: u8,
    },
    Death {
        player: u8,
    },
    Join {
        player: u8,
    },
    Quit {
        player: u8,
    },
    Pickup {
        player: u8,
        object: u32,
    },
    Drop {
        player: u8,
        object: u32,
    },
    Press {
        player: u8,
        object: u32,
    },
    /// `chain` is the bounce's place in its chain, 1 when absent.
    Bounce {
        player: u8,
        object: u32,
        #[serde(default = "one")]
        chain: u32,
        #[serde(default)]
        monster: bool,
    },
    Bounced {
        player: u8,
    },
    Edit {
        player: u8,
        object: u32,
    },
    Enter {
        zone: u32,
        object: u32,
    },
    Leave {
        zone: u32,
        object: u32,
    },
    SquadDead {
        squad: u8,
    },
    ActorKill {
        #[serde(default)]
        killer: Option<u8>,
        class: String,
    },
    ActorAssist {
        #[serde(default)]
        killer: Option<u8>,
        #[serde(default)]
        assist: Option<u8>,
        class: String,
    },
    Damage {
        object: u32,
        #[serde(default)]
        by: Option<u8>,
        amount: i32,
    },
    Touchdown {
        player: u8,
        down: i32,
        up: i32,
    },
    Launch {
        player: u8,
        #[serde(default)]
        spot: Option<u32>,
        speed: i32,
    },
    Grounded {
        player: u8,
    },
}

impl From<WireEvent> for Input {
    fn from(e: WireEvent) -> Input {
        match e {
            WireEvent::Init => Input::Init,
            WireEvent::RoundStart => Input::RoundStart,
            WireEvent::RoundEnd => Input::RoundEnd,
            WireEvent::Kill { victim, killer } => Input::Kill { victim, killer },
            WireEvent::Spawn { player } => Input::Spawn(player),
            WireEvent::Death { player } => Input::Death(player),
            WireEvent::Join { player } => Input::Join(player),
            WireEvent::Quit { player } => Input::Quit(player),
            WireEvent::Pickup { player, object } => Input::Pickup(player, object),
            WireEvent::Drop { player, object } => Input::Drop(player, object),
            WireEvent::Press { player, object } => Input::Press(player, object),
            WireEvent::Bounce {
                player,
                object,
                chain,
                monster,
            } => Input::Bounce {
                player,
                spot: object,
                chain,
                monster,
            },
            WireEvent::Bounced { player } => Input::Bounced(player),
            WireEvent::Edit { player, object } => Input::Edit(player, object),
            WireEvent::Enter { zone, object } => Input::Enter { zone, object },
            WireEvent::Leave { zone, object } => Input::Leave { zone, object },
            WireEvent::SquadDead { squad } => Input::SquadDead(squad),
            WireEvent::ActorKill { killer, class } => Input::ActorKill { killer, class },
            WireEvent::ActorAssist { killer, assist, class } => {
                Input::ActorAssist { killer, assist, class }
            }
            WireEvent::Damage { object, by, amount } => Input::Damage { object, by, amount },
            WireEvent::Touchdown { player, down, up } => Input::Touchdown { player, down, up },
            WireEvent::Launch { player, spot, speed } => Input::Launch { player, spot, speed },
            WireEvent::Grounded { player } => Input::Grounded(player),
        }
    }
}

impl From<&Input> for WireEvent {
    fn from(i: &Input) -> WireEvent {
        match i.clone() {
            Input::Init => WireEvent::Init,
            Input::RoundStart => WireEvent::RoundStart,
            Input::RoundEnd => WireEvent::RoundEnd,
            Input::Kill { victim, killer } => WireEvent::Kill { victim, killer },
            Input::Spawn(player) => WireEvent::Spawn { player },
            Input::Death(player) => WireEvent::Death { player },
            Input::Join(player) => WireEvent::Join { player },
            Input::Quit(player) => WireEvent::Quit { player },
            Input::Pickup(player, object) => WireEvent::Pickup { player, object },
            Input::Drop(player, object) => WireEvent::Drop { player, object },
            Input::Press(player, object) => WireEvent::Press { player, object },
            Input::Bounce { player, spot, chain, monster } => {
                WireEvent::Bounce { player, object: spot, chain, monster }
            }
            Input::Bounced(player) => WireEvent::Bounced { player },
            Input::Edit(player, object) => WireEvent::Edit { player, object },
            Input::Enter { zone, object } => WireEvent::Enter { zone, object },
            Input::Leave { zone, object } => WireEvent::Leave { zone, object },
            Input::SquadDead(squad) => WireEvent::SquadDead { squad },
            Input::ActorKill { killer, class } => WireEvent::ActorKill { killer, class },
            Input::ActorAssist {
                killer,
                assist,
                class,
            } => WireEvent::ActorAssist {
                killer,
                assist,
                class,
            },
            Input::Damage { object, by, amount } => WireEvent::Damage { object, by, amount },
            Input::Touchdown { player, down, up } => WireEvent::Touchdown { player, down, up },
            Input::Launch { player, spot, speed } => WireEvent::Launch { player, spot, speed },
            Input::Grounded(player) => WireEvent::Grounded { player },
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WireTick {
    tick: u32,
    #[serde(default)]
    events: Vec<WireEvent>,
}

fn yes() -> bool {
    true
}

fn one() -> u32 {
    1
}

/// `POST /v1/game-types/run`'s scenario, and a generated match's.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WireScenario {
    #[serde(default)]
    players: Vec<WireSeat>,
    #[serde(default)]
    teams: Vec<u8>,
    #[serde(default)]
    variant: BTreeMap<String, i32>,
    #[serde(default)]
    options: Option<u32>,
    #[serde(default)]
    seed: u64,
    #[serde(default)]
    round_time: i32,
    /// The last tick run; the last listed tick when absent.
    #[serde(default)]
    ticks: Option<u32>,
    #[serde(default = "yes")]
    start: bool,
    #[serde(default)]
    timeline: Vec<WireTick>,
    /// The map: what `objects labelled` visits, `o.number` reads and, with
    /// a `team`, `o.team` reads. Absent, the script's minimal map; present,
    /// it must pass the script's labels. `labelled` is the older name.
    #[serde(default, alias = "labelled", skip_serializing_if = "Option::is_none")]
    map: Option<Vec<rules::scenario::ScenarioLabel>>,
}

impl WireScenario {
    fn into_scenario(self) -> Scenario {
        let last = self.timeline.iter().map(|t| t.tick).max().unwrap_or(0);
        let steps = self
            .timeline
            .into_iter()
            .flat_map(|t| {
                let tick = t.tick;
                t.events.into_iter().map(move |e| Step {
                    tick,
                    input: e.into(),
                })
            })
            .collect();
        Scenario {
            players: self
                .players
                .into_iter()
                .map(|s| Seat {
                    slot: s.slot,
                    team: s.team,
                    lives: s.lives,
                    unit: s.unit,
                })
                .collect(),
            map: self.map,
            teams: self.teams,
            variant: self.variant,
            options: self.options,
            seed: self.seed,
            round_time: self.round_time,
            ticks: self.ticks.unwrap_or(last),
            start: self.start,
            steps,
        }
    }

    /// A scenario as the route reads one: its events grouped by tick.
    fn of(s: &Scenario) -> WireScenario {
        let mut timeline: Vec<WireTick> = Vec::new();
        let mut steps: Vec<&Step> = s.steps.iter().collect();
        steps.sort_by_key(|step| step.tick);
        for step in steps {
            match timeline.last_mut() {
                Some(t) if t.tick == step.tick => t.events.push((&step.input).into()),
                _ => timeline.push(WireTick {
                    tick: step.tick,
                    events: vec![(&step.input).into()],
                }),
            }
        }
        WireScenario {
            players: s
                .players
                .iter()
                .map(|p| WireSeat {
                    slot: p.slot,
                    team: p.team,
                    lives: p.lives,
                    unit: p.unit,
                })
                .collect(),
            map: s.map.clone(),
            teams: s.teams.clone(),
            variant: s.variant.clone(),
            options: s.options,
            seed: s.seed,
            round_time: s.round_time,
            ticks: Some(s.ticks),
            start: s.start,
            timeline,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RunBody {
    source: String,
    scenario: WireScenario,
}

#[derive(Debug, Serialize)]
struct WireCall {
    entry: &'static str,
    args: Vec<String>,
}

#[derive(Debug, Serialize)]
struct WireVar {
    name: String,
    value: String,
}

fn vars(v: Vec<(String, String)>) -> Vec<WireVar> {
    v.into_iter()
        .map(|(name, value)| WireVar { name, value })
        .collect()
}

#[derive(Debug, Serialize)]
struct WirePlayer {
    slot: u8,
    team: u8,
    alive: bool,
    score: i32,
    lives: i32,
    vars: Vec<WireVar>,
}

#[derive(Debug, Serialize)]
struct WireTickTrace {
    tick: u32,
    ran: Vec<String>,
    calls: Vec<WireCall>,
    ops: u32,
    warnings: Vec<String>,
    globals: Vec<WireVar>,
    players: Vec<WirePlayer>,
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct WireScore {
    slot: u8,
    score: i32,
}

/// `POST /v1/game-types/run`'s answer.
#[derive(Debug, Serialize)]
pub struct TraceView {
    ok: bool,
    hash: String,
    options: u32,
    ticks: Vec<WireTickTrace>,
    last_tick: u32,
    error: Option<String>,
    round_ended: Option<u32>,
    /// Who `end_round` named.
    round_winner: Option<String>,
    /// `score` or `time`: the record's limit the run stopped on.
    limit: Option<&'static str>,
    cut: Option<String>,
    ops: u64,
    worst_tick_ops: u32,
    handlers_ran: Vec<String>,
    scores: Vec<WireScore>,
}

fn trace_view(t: workbench::Trace) -> TraceView {
    TraceView {
        ok: t.error.is_none(),
        hash: t.hash,
        options: t.options,
        ticks: t
            .ticks
            .into_iter()
            .map(|k| WireTickTrace {
                tick: k.tick,
                ran: k.ran,
                calls: k
                    .calls
                    .into_iter()
                    .map(|c| WireCall {
                        entry: c.entry,
                        args: c.args,
                    })
                    .collect(),
                ops: k.ops,
                warnings: k.warnings,
                globals: vars(k.globals),
                players: k
                    .players
                    .into_iter()
                    .map(|p| WirePlayer {
                        slot: p.slot,
                        team: p.team,
                        alive: p.alive,
                        score: p.score,
                        lives: p.lives,
                        vars: vars(p.vars),
                    })
                    .collect(),
                error: k.error,
            })
            .collect(),
        last_tick: t.last_tick,
        error: t.error,
        round_ended: t.round_ended,
        round_winner: t.round_winner,
        limit: t.limit.map(|l| match l {
            Limit::Score => "score",
            Limit::Time => "time",
        }),
        cut: t.cut,
        ops: t.ops,
        worst_tick_ops: t.worst_tick_ops,
        handlers_ran: t.handlers_ran,
        scores: t
            .scores
            .into_iter()
            .map(|(slot, score)| WireScore { slot, score })
            .collect(),
    }
}

fn eight() -> u8 {
    8
}

fn one_seed() -> u64 {
    1
}

fn one_match() -> u32 {
    1
}

/// `POST /v1/game-types/simulate`'s body: the source and what to play.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimBody {
    source: String,
    #[serde(default = "eight")]
    players: u8,
    /// 0 or 1 is free for all.
    #[serde(default)]
    teams: u8,
    #[serde(default = "one_seed")]
    seed: u64,
    /// Matches to play and sum up, seeds `seed` upwards; the answer's
    /// `match` is `seed`'s.
    #[serde(default = "one_match")]
    matches: u32,
    /// Seconds a match lasts at most.
    #[serde(default)]
    length: Option<u32>,
    #[serde(default)]
    score_limit: Option<i32>,
}

/// A generated match in full.
#[derive(Debug, Serialize)]
struct MatchView {
    seed: u64,
    end: sim::End,
    why: Option<String>,
    winner: sim::Winner,
    top_score: i32,
    scenario: WireScenario,
    trace: TraceView,
}

/// `POST /v1/game-types/simulate`'s answer.
#[derive(Debug, Serialize)]
struct SimView {
    ok: bool,
    /// The teams played with; 0 is free for all.
    teams: u8,
    /// Present for a batch of more than one match.
    summary: Option<sim::Summary>,
    rows: Vec<sim::Row>,
    #[serde(rename = "match")]
    shown: MatchView,
}

/// Bucket tokens a simulate request costs: one for a match, two for a
/// batch, and one more for each further 25 matches.
fn sim_cost(matches: u32) -> u32 {
    if matches <= 1 {
        1
    } else {
        2 + (matches - 1) / 25
    }
}

fn simulate(b: &SimBody) -> Result<SimView, RunError> {
    let setup = sim::Setup {
        players: b.players,
        teams: b.teams,
        seed: b.seed,
        length: b.length,
        score_limit: b.score_limit,
    };
    let (summary, rows) = if b.matches == 1 {
        (None, Vec::new())
    } else {
        let batch = sim::batch(&b.source, &setup, b.matches)?;
        (Some(batch.summary), batch.rows)
    };
    let m = sim::simulate(&b.source, &setup)?;
    Ok(SimView {
        ok: true,
        teams: m.teams,
        summary,
        rows,
        shown: MatchView {
            seed: m.seed,
            end: m.end,
            why: m.why,
            winner: m.winner,
            top_score: m.top_score,
            scenario: WireScenario::of(&m.scenario),
            trace: trace_view(m.trace),
        },
    })
}

/// `POST /v1/game-types/ide`'s body: the source, the operation, and the place
/// (0-based line, UTF-16 character) for the operations that take one.
/// `actions` takes a range: the place, to `end_line` and `end_character`
/// (the place itself when absent). `rename` takes `new_name`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IdeBody {
    source: String,
    op: String,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    character: Option<u32>,
    #[serde(default)]
    end_line: Option<u32>,
    #[serde(default)]
    end_character: Option<u32>,
    #[serde(default)]
    new_name: Option<String>,
}

/// One editor operation over `rules::ide`, answered in LSP's shapes.
fn ide_answer(b: &IdeBody) -> ApiResult<serde_json::Value> {
    use rules::ide;
    let at = || match (b.line, b.character) {
        (Some(line), Some(character)) => Ok(ide::Position::new(line, character)),
        _ => Err(invalid(format!("op {} needs line and character", b.op))),
    };
    let src = b.source.as_str();
    Ok(match b.op.as_str() {
        "complete" => json!(ide::complete(src, at()?)),
        "hover" => json!(ide::hover(src, at()?)),
        "signature" => json!(ide::signature_help(src, at()?)),
        "definition" => json!(ide::definition(src, at()?)),
        "references" => json!(ide::references(src, at()?)),
        "tokens" => json!({"legend": ide::LEGEND, "data": ide::semantic_tokens(src)}),
        "symbols" => json!(ide::symbols(src)),
        "diagnostics" => json!(ide::diagnostics(src)),
        "actions" => {
            let start = at()?;
            let end = match (b.end_line, b.end_character) {
                (Some(line), Some(character)) => ide::Position::new(line, character),
                (None, None) => start,
                _ => return Err(invalid("op actions needs both end_line and end_character, or neither")),
            };
            json!(ide::actions(src, ide::Range { start, end }))
        }
        "rename" => {
            let name = b.new_name.as_deref().ok_or_else(|| invalid("op rename needs new_name"))?;
            let edits = ide::rename(src, at()?, name).map_err(invalid)?;
            json!({ "edits": edits })
        }
        "format" => match ide::format(src) {
            Ok(text) => json!({ "text": text }),
            Err(e) => json!({"error": e.to_string(), "line": e.line, "col": e.col}),
        },
        other => {
            return Err(invalid(format!(
                "unknown op {other:?}: complete, hover, signature, definition, references, tokens, symbols, format, diagnostics, actions or rename"
            )));
        }
    })
}

// ---------- the service ----------

fn source_of(body: Result<Bytes, BytesRejection>) -> ApiResult<SourceBody> {
    let bytes = body_bytes(body)?;
    let b: SourceBody =
        serde_json::from_slice(&bytes).map_err(|e| invalid(format!("body: {e}")))?;
    capped(&b.source)?;
    Ok(b)
}

fn capped(source: &str) -> ApiResult<()> {
    if source.len() > MAX_SOURCE {
        return Err(ApiError::new(
            ErrorCode::TooLarge,
            format!("a script's source is at most {MAX_SOURCE} bytes"),
        ));
    }
    Ok(())
}

fn summary(live: &Live, k: &Kept) -> ScriptSummary {
    ScriptSummary {
        hash: k.saved.hash.clone(),
        name: k.saved.name.clone(),
        version: k.saved.version,
        author: k.saved.author,
        gamertag: live.who_is(k.saved.author).gamertag,
        saved_at: k.saved_at.clone(),
        position: k.position,
        presets: k.presets.clone(),
        visibility: k.saved.visibility,
    }
}

/// A preset's variant in words: its record's settings (none when the
/// record does not build, which a publish refuses) and its file's path.
fn preset_variant(hash: &str, ir: &rules::Ir, p: &rules::preset::Preset) -> PresetVariant {
    let record = variants::game_type::record_for_preset(ir, p).ok();
    PresetVariant {
        name: p.name.clone(),
        description: p.about.clone().unwrap_or_else(|| ir.header.about.clone()),
        settings: record.as_ref().map(crate::game_variants::settings).unwrap_or_default(),
        bundle_url: wire::preset_path(hash, &p.name),
    }
}

/// What a publish did: made the game type, made a newer file of it, or
/// kept what was there (the same file, or another author's hash).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Publish {
    New,
    Updated,
    Kept,
}

impl Live {
    /// Charges a public workbench request to the client's bucket.
    pub(crate) fn limit_workbench(&self, ip: &str) -> ApiResult<()> {
        if self.rules_rate.allow(ip) {
            Ok(())
        } else {
            Err(ApiError::new(
                ErrorCode::RateLimited,
                "too many checks; try again shortly",
            ))
        }
    }

    /// Charges an editor request to the client's own bucket, at the
    /// workbench's rate.
    fn limit_ide(&self, ip: &str) -> ApiResult<()> {
        if self.rules_ide_rate.allow(ip) {
            Ok(())
        } else {
            Err(ApiError::new(
                ErrorCode::RateLimited,
                "too many editor requests; try again shortly",
            ))
        }
    }

    /// `POST /v1/game-types`: an account publishes a game type that
    /// verifies and fits its budget, whose every preset makes a record the
    /// game keeps. Its first publisher publishes the hash again with other
    /// presets, modules or visibility; anyone else's publish of it keeps the
    /// first. A deleted hash is anyone's to publish again.
    pub async fn save_rules(
        &self,
        bearer: Option<&str>,
        source: &str,
        modules: &BTreeMap<String, String>,
        visibility: Visibility,
    ) -> ApiResult<(Script, Publish)> {
        let author = self.authenticate(bearer, lxm::CONTENT_WRITE)?;
        let xuid = match &author {
            Author::Account { xuid, .. } => *xuid,
            _ => return Err(crate::app::forbidden("only an account publishes a game type")),
        };
        self.rate_limit(&author, lxm::CONTENT_WRITE)?;
        let total = source.len() + modules.values().map(String::len).sum::<usize>();
        if total > MAX_SOURCE {
            return Err(ApiError::new(
                ErrorCode::TooLarge,
                format!("a game type's source and modules are at most {MAX_SOURCE} bytes"),
            ));
        }
        let read = |name: &str| modules.get(name).cloned();
        let (ir, _) = rules::ship_files(ROOT, source, &read)
            .map_err(|e| invalid(format!("the script does not verify: {e}")))?;
        for p in &compile_game_type(source, modules).presets {
            variants::game_type::record_for_preset(&ir, p)
                .map_err(|e| invalid(format!("preset {:?}: {e}", p.name)))?;
        }
        let hash = ir.id().to_string();
        let _guard = self.rules_writes.lock().await;
        let (expect, new) = {
            let s = self.rules.read();
            match s.by_hash.get(&hash) {
                Some(k) if k.saved.author != xuid => (None, false),
                Some(k)
                    if k.saved.source == source
                        && k.saved.modules == *modules
                        && k.saved.visibility == visibility =>
                {
                    (None, false)
                }
                Some(_) => (Some(s.next_version(&hash)), false),
                None if s.count_by(xuid) >= MAX_PER_AUTHOR => {
                    return Err(conflict(format!(
                        "an account keeps at most {MAX_PER_AUTHOR} game types"
                    )));
                }
                None => (Some(s.next_version(&hash)), true),
            }
        };
        let Some(expect) = expect else {
            let s = self.saved_rules(&hash).expect("a kept game type reads");
            return Ok((s, Publish::Kept));
        };
        let data = Saved {
            hash: hash.clone(),
            name: ir.header.name.clone(),
            version: ir.header.version,
            author: xuid,
            source: source.to_string(),
            modules: modules.clone(),
            visibility,
        };
        let stream = wire::stream(&hash);
        let event = self.server_event(
            stream.clone(),
            RULES_SAVED,
            serde_json::to_value(data).expect("serializes"),
        );
        match self.store.append(vec![event], &[(stream, expect)]).await {
            Ok(recorded) => self.wait_applied(recorded[0].position).await?,
            // Another server on the log published it first.
            Err(StoreError::Conflict { .. }) if new => {}
            Err(StoreError::Conflict { .. }) => {
                return Err(conflict("the game type changed; try again"));
            }
            Err(e) => return Err(e.into()),
        }
        let made = if new { Publish::New } else { Publish::Updated };
        self.saved_rules(&hash)
            .map(|s| (s, made))
            .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "the game type is not yet readable"))
    }

    /// `GET /v1/game-types/{hash}`: a published game type that is not
    /// deleted, whatever its visibility, with where its variants may play
    /// and each preset's variant in words.
    pub fn saved_rules(&self, hash: &str) -> Option<Script> {
        let (summary, source, modules) = {
            let s = self.rules.read();
            let k = s.by_hash.get(hash)?;
            (summary(self, k), k.saved.source.clone(), k.saved.modules.clone())
        };
        let compiled = compile_game_type(&source, &modules);
        let (eligible, variants) = match &compiled.ir {
            Some(ir) => (
                rules::policy::eligible(&ir.header.requires, ir.header.api_version)
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
                compiled.presets.iter().map(|p| preset_variant(hash, ir, p)).collect(),
            ),
            None => (Vec::new(), Vec::new()),
        };
        Some(Script { summary, source, modules, eligible, variants })
    }

    /// `DELETE /v1/game-types/{hash}`: its author, or an admin, takes a
    /// game type down with a `RulesDeleted` tombstone. Its presets' files
    /// go with it; a built-in of the same hash stays.
    pub async fn delete_rules(&self, bearer: Option<&str>, hash: &str) -> ApiResult<()> {
        let author = self.authenticate(bearer, lxm::CONTENT_WRITE)?;
        let xuid = match &author {
            Author::Account { xuid, .. } => *xuid,
            _ => return Err(forbidden("only an account deletes a game type")),
        };
        self.rate_limit(&author, lxm::CONTENT_WRITE)?;
        let _guard = self.rules_writes.lock().await;
        let expect = {
            let s = self.rules.read();
            let k = s.by_hash.get(hash).ok_or_else(|| not_found("no such game type"))?;
            if k.saved.author != xuid && crate::admin::require_admin(self, &author).is_err() {
                return Err(forbidden("only its author deletes a game type"));
            }
            s.next_version(hash)
        };
        let stream = wire::stream(hash);
        let data = Deleted { hash: hash.to_string(), by: xuid };
        let event = self.server_event(
            stream.clone(),
            RULES_DELETED,
            serde_json::to_value(data).expect("serializes"),
        );
        match self.store.append(vec![event], &[(stream, expect)]).await {
            Ok(recorded) => self.wait_applied(recorded[0].position).await,
            Err(StoreError::Conflict { .. }) => Err(conflict("the game type changed; try again")),
            Err(e) => Err(e.into()),
        }
    }

    /// `POST /v1/game-types/h2variant`: the `.h2variant` of a game type
    /// that need not be published: its preset named `preset` (any case),
    /// else the script's own variant, its source and modules attached.
    /// The script must ship (`rules::ship_files`).
    pub fn draft_file(
        &self,
        source: &str,
        modules: BTreeMap<String, String>,
        preset: Option<&str>,
    ) -> ApiResult<variants::portable::Bundle> {
        let total = source.len() + modules.values().map(String::len).sum::<usize>();
        if total > MAX_SOURCE {
            return Err(ApiError::new(
                ErrorCode::TooLarge,
                format!("a game type's source and modules are at most {MAX_SOURCE} bytes"),
            ));
        }
        let read = |name: &str| modules.get(name).cloned();
        let (ir, _) = rules::ship_files(ROOT, source, &read)
            .map_err(|e| invalid(format!("the script does not verify: {e}")))?;
        let b = match preset {
            Some(name) => {
                let presets = compile_game_type(source, &modules).presets;
                let p = presets
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
                    .ok_or_else(|| invalid(format!("the game type has no preset {name:?}")))?;
                variants::game_type::from_preset(&ir, Some(source), p)
                    .map_err(|e| invalid(format!("preset {:?}: {e}", p.name)))?
            }
            None => variants::portable::from_script(&ir, Some(source), &[])
                .map_err(|e| invalid(format!("the game type's own variant: {e}")))?,
        };
        if modules.is_empty() {
            Ok(b)
        } else {
            b.with_modules(modules).map_err(|e| invalid(format!("the modules: {e}")))
        }
    }

    /// The source and modules of a published game type that is not deleted.
    pub(crate) fn published_source(&self, hash: &str) -> Option<(String, BTreeMap<String, String>)> {
        let s = self.rules.read();
        s.by_hash.get(hash).map(|k| (k.saved.source.clone(), k.saved.modules.clone()))
    }

    /// The source, modules and author of a published game type, else of a
    /// built-in (no modules, no author), by hash.
    pub(crate) fn game_type_source(&self, hash: &str) -> Option<(String, BTreeMap<String, String>, Option<Xuid>)> {
        if let Some(s) = self.rules.read().by_hash.get(hash) {
            return Some((s.saved.source.clone(), s.saved.modules.clone(), Some(s.saved.author)));
        }
        crate::game_variants::builtins()
            .get(hash)
            .map(|s| (s.to_string(), BTreeMap::new(), None))
    }

    /// `GET /v1/game-types/{hash}/presets/{name}/h2variant`: the variant of
    /// a preset (`variants::game_type::from_preset`), its source and
    /// modules attached and its game type's author written in, as its
    /// file name and canonical text. `name` matches regardless of case, as
    /// preset names are unique.
    pub fn preset_file(&self, hash: &str, name: &str) -> ApiResult<(String, String)> {
        let (source, modules, author) = self
            .game_type_source(hash)
            .ok_or_else(|| not_found("no such game type"))?;
        let compiled = compile_game_type(&source, &modules);
        let ir = compiled
            .ir
            .filter(|ir| ir.id().to_string() == hash)
            .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "this build compiles the game type to another blob"))?;
        let p = compiled
            .presets
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| not_found("the game type has no such preset"))?;
        let refused = |e: variants::portable::PortableError| invalid(format!("preset {:?}: {e}", p.name));
        let mut b = variants::game_type::from_preset(&ir, Some(&source), p).map_err(refused)?;
        if !modules.is_empty() {
            b = b.with_modules(modules).map_err(refused)?;
        }
        if let Some(x) = author {
            b.author = Some(variants::portable::Author {
                xuid: x.to_string(),
                gamertag: self.who_is(x).gamertag,
            });
        }
        Ok((b.name.clone(), b.canonical()))
    }

    /// `GET /v1/game-types?author=`: an author's game types (gamertag or
    /// xuid), newest first; unlisted ones only when `caller` is the author.
    pub fn rules_by(&self, author: &str, caller: Option<Xuid>) -> ApiResult<ScriptList> {
        let xuid = match Xuid::parse(author) {
            Ok(x) if author.len() == 16 => x,
            _ => {
                let tag = Gamertag::new(author).map_err(|_| not_found("no such account"))?;
                self.model
                    .read()
                    .account_by_tag(&tag)
                    .map(|a| a.xuid)
                    .ok_or_else(|| not_found("no such account"))?
            }
        };
        let s = self.rules.read();
        let items = s
            .by_author
            .get(&xuid)
            .into_iter()
            .flatten()
            .rev()
            .filter_map(|h| s.by_hash.get(h))
            .filter(|k| caller == Some(xuid) || k.saved.visibility == Visibility::Public)
            .map(|k| summary(self, k))
            .collect();
        Ok(ScriptList { items })
    }
}

// ---------- route handlers ----------

type Shared = State<Arc<Live>>;

async fn post_check(
    State(live): Shared,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    live.limit_workbench(&ip)?;
    let b = source_of(body)?;
    let mut view = check_view(workbench::check(&b.source));
    if view.ok
        && let Ok(ir) = rules::compile(&b.source)
    {
        view.options = crate::game_variants::option_views(&ir);
        view.scoring = Some(crate::game_variants::scoring_word(&ir));
        view.about = Some(ir.header.about.clone()).filter(|a| !a.is_empty());
        view.settings = crate::game_variants::script_settings(&ir);
        view.quick = crate::game_variants::quick_views(&ir);
    }
    Ok(crate::http::json(StatusCode::OK, &view))
}

async fn post_run(
    State(live): Shared,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    live.limit_workbench(&ip)?;
    let bytes = body_bytes(body)?;
    let b: RunBody = serde_json::from_slice(&bytes).map_err(|e| invalid(format!("body: {e}")))?;
    capped(&b.source)?;
    match workbench::run(&b.source, &b.scenario.into_scenario()) {
        Ok(t) => Ok(crate::http::json(StatusCode::OK, &trace_view(t))),
        // A script that does not build answers like a check.
        Err(RunError::Script(errors)) => Ok(crate::http::json(
            StatusCode::OK,
            &json!({
                "ok": false,
                "errors": errors.into_iter().map(WireProblem::from).collect::<Vec<_>>(),
            }),
        )),
        Err(RunError::Scenario(m)) => Err(invalid(format!("scenario: {m}"))),
        // A map the script's labels refuse answers like a check, and
        // nothing runs.
        Err(RunError::Map(problems)) => Ok(crate::http::json(
            StatusCode::OK,
            &json!({ "ok": false, "errors": [], "map": problems }),
        )),
    }
}

/// A script that does not build answers like a check.
fn not_built(errors: Vec<Problem>) -> Response {
    crate::http::json(
        StatusCode::OK,
        &json!({
            "ok": false,
            "errors": errors.into_iter().map(WireProblem::from).collect::<Vec<_>>(),
        }),
    )
}

async fn post_simulate(
    State(live): Shared,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    live.limit_workbench(&ip)?;
    let bytes = body_bytes(body)?;
    let b: SimBody = serde_json::from_slice(&bytes).map_err(|e| invalid(format!("body: {e}")))?;
    capped(&b.source)?;
    // A batch is charged for before it is played.
    for _ in 1..sim_cost(b.matches.min(sim::MAX_MATCHES)) {
        live.limit_workbench(&ip)?;
    }
    match simulate(&b) {
        Ok(view) => Ok(crate::http::json(StatusCode::OK, &view)),
        Err(RunError::Script(errors)) => Ok(not_built(errors)),
        Err(RunError::Scenario(m)) => Err(invalid(format!("setup: {m}"))),
        // A generated match plays on the script's minimal map, which the
        // check accepts; a script no map can satisfy has none to play.
        Err(RunError::Map(problems)) => Err(invalid(format!("setup: {}", problems.join("; ")))),
    }
}

async fn post_ide(
    State(live): Shared,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    live.limit_ide(&ip)?;
    let bytes = body_bytes(body)?;
    let b: IdeBody = serde_json::from_slice(&bytes).map_err(|e| invalid(format!("body: {e}")))?;
    capped(&b.source)?;
    Ok(crate::http::json(StatusCode::OK, &ide_answer(&b)?))
}

async fn get_ide_legend() -> Response {
    crate::http::json(StatusCode::OK, &json!({ "legend": rules::ide::LEGEND }))
}

async fn get_builtin(State(live): Shared, headers: HeaderMap) -> ApiResult<Response> {
    live.authorize_read(bearer(&headers))?;
    // The engine ports, then the examples: "Start from..." offers both.
    let mut items: Vec<_> = rules::builtin::ALL
        .iter()
        .map(|b| {
            json!({
                "name": b.name,
                "engine": b.engine,
                "source": b.source,
                "hash": rules::compile(b.source).ok().map(|ir| ir.id().to_string()),
                "example": false,
            })
        })
        .collect();
    for (key, source) in rules::builtin::examples() {
        let ir = rules::compile(source).ok();
        items.push(json!({
            "name": ir.as_ref().map_or(*key, |ir| ir.header.name.as_str()),
            "key": key,
            "engine": ir.as_ref().map(|ir| ir.header.engine()),
            "source": source,
            "hash": ir.as_ref().map(|ir| ir.id().to_string()),
            "example": true,
        }));
    }
    Ok(crate::http::json(StatusCode::OK, &json!({ "items": items })))
}

async fn post_save(
    State(live): Shared,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    let bytes = body_bytes(body)?;
    let b: PublishBody = serde_json::from_slice(&bytes).map_err(|e| invalid(format!("body: {e}")))?;
    let (script, made) = live.save_rules(bearer(&headers), &b.source, &b.modules, b.visibility).await?;
    let status = if made == Publish::New { StatusCode::CREATED } else { StatusCode::OK };
    Ok(crate::http::json(
        status,
        &json!({"ok": true, "saved": made != Publish::Kept, "script": script}),
    ))
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    author: Option<String>,
}

async fn get_list(
    State(live): Shared,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    let caller = live.read_caller(bearer(&headers))?;
    let author = q
        .author
        .filter(|a| !a.trim().is_empty())
        .ok_or_else(|| invalid("?author= (a gamertag or xuid) is required"))?;
    Ok(crate::http::json(StatusCode::OK, &live.rules_by(author.trim(), caller)?))
}

fn hash_param(hash: &str) -> ApiResult<&str> {
    if wire::valid_hash(hash) {
        Ok(hash)
    } else {
        Err(not_found("no such game type"))
    }
}

async fn get_script(
    State(live): Shared,
    headers: HeaderMap,
    Path(hash): Path<String>,
) -> ApiResult<Response> {
    live.authorize_read(bearer(&headers))?;
    let s = live
        .saved_rules(hash_param(&hash)?)
        .ok_or_else(|| not_found("no such game type"))?;
    Ok(crate::http::json(StatusCode::OK, &s))
}

async fn delete_script(
    State(live): Shared,
    headers: HeaderMap,
    Path(hash): Path<String>,
) -> ApiResult<Response> {
    let hash = hash_param(&hash)?;
    live.delete_rules(bearer(&headers), hash).await?;
    Ok(crate::http::json(StatusCode::OK, &json!({"ok": true, "hash": hash})))
}

/// A file of a game type with no account: the workbench's download.
async fn post_file(
    State(live): Shared,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    live.limit_workbench(&ip)?;
    let bytes = body_bytes(body)?;
    let b: FileBody = serde_json::from_slice(&bytes).map_err(|e| invalid(format!("body: {e}")))?;
    let bundle = live.draft_file(&b.source, b.modules, b.preset.as_deref())?;
    Ok(crate::http::json(
        StatusCode::OK,
        &json!({
            "id": bundle.id(),
            "file_name": variants::portable::file_name(&bundle.name),
            "bundle": bundle,
        }),
    ))
}

/// The IR blob, compiled again from the saved source.
async fn get_ir(
    State(live): Shared,
    headers: HeaderMap,
    Path(hash): Path<String>,
) -> ApiResult<Response> {
    live.authorize_read(bearer(&headers))?;
    let (source, modules) = live
        .published_source(hash_param(&hash)?)
        .ok_or_else(|| not_found("no such game type"))?;
    let read = |name: &str| modules.get(name).cloned();
    let ir = rules::lang::compile_files(ROOT, &source, &read)
        .map_err(|e| ApiError::new(ErrorCode::Unavailable, format!("the saved source: {e}")))?;
    if ir.id().to_string() != hash {
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "this build compiles the saved source to another blob",
        ));
    }
    let mut resp = ir.encode().into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    Ok(resp)
}

/// A preset's `.h2variant`, derived from its game type on each read (its
/// author may publish the game type again with other presets), so not
/// kept by shared caches.
async fn get_preset_file(
    State(live): Shared,
    headers: HeaderMap,
    Path((hash, name)): Path<(String, String)>,
) -> ApiResult<Response> {
    live.authorize_read(bearer(&headers))?;
    let (file, text) = live.preset_file(hash_param(&hash)?, &name)?;
    let mut resp = text.into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    h.insert(header::CONTENT_DISPOSITION, crate::game_variants::disposition(&file));
    Ok(resp)
}

/// The game type routes (the workbench's tools under them), with their
/// own body cap.
pub(crate) fn routes() -> Router<Arc<Live>> {
    Router::new()
        .route("/v1/game-types", get(get_list).post(post_save))
        .route("/v1/game-types/check", post(post_check))
        .route("/v1/game-types/run", post(post_run))
        .route("/v1/game-types/simulate", post(post_simulate))
        .route("/v1/game-types/ide", post(post_ide))
        .route("/v1/game-types/ide/legend", get(get_ide_legend))
        .route("/v1/game-types/builtin", get(get_builtin))
        .route("/v1/game-types/h2variant", post(post_file))
        .route("/v1/game-types/{hash}", get(get_script).delete(delete_script))
        .route("/v1/game-types/{hash}/ir", get(get_ir))
        .route("/v1/game-types/{hash}/presets/{name}/h2variant", get(get_preset_file))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}
