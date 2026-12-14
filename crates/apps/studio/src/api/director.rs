//! `director.*`: watch the paired Firefight game, then nudge it
//! (`crate::director`; docs/apps/studio/director.md).
//!
//! The run itself is `crate::director::run`; these methods only parse
//! params, lock its shared state and send it a command. `start`, `act` and
//! `rate` are the owner's (`scope::OWNER_ONLY`): the first spends the
//! owner's Rush account, the second changes the owner's game, the third is
//! the owner's verdict. `act` is open to the Director's own actor
//! (`scope::DIRECTOR_ADMITTED`), as is `obs`.

use std::path::PathBuf;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, Provider, Reply, def, err};
use crate::App;
use crate::director::actions::{Action, Reply as ModelReply};
use crate::director::brain::{Brain, BrainEvent, Scripted};
use crate::director::plan::{self, Plan};
use crate::director::run::{Mode, StartOpts, State};
use crate::director::trace;

/// The `director.*` provider.
pub struct DirectorApi;

const METHODS: &[MethodDef] = &[
    def(
        m::DIRECTOR_STATUS,
        "The Director's state: idle, watching, running or stopping, the run and its source, the paired game (paired, firefight), the account the model is reached through (never a key: Studio holds none) and, in a run, the latest observation, the pace, the last decisions, the meter and the trace",
        "{}",
        r#"{"state":"idle|watching|running|stopping","source?":"off|policy|rush|scripted","run?":"string","t?":"integer","plan?":"string","game":"{paired,firefight,role?,refused?}","account":"{state:checking|ready|no_rush|old_rush|signed_out,rush?,version?,claude,codex,agent?,model?,session?,socket}","obs?":"obs/1","pace":"[[t,now,target]]","decisions":"[..8]","meter":"{pushes,mid_turn,skipped,turns,acts,ok,clipped,refused,stale,waits,approvals,denials,interrupts,fallbacks,act_ms_p50,act_ms_p95,turn_ms_p50,turn_ms_p95,cadence_s,slow,turns_left}","trace?":"string"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_PLANS,
        "The room plans a run may name: id, mood note, pace target a wave, threat points, the verbs the model may use, the skulls and the local rules",
        "{}",
        r#"{"plans":"[{id,note,pace_target,threat_points,verbs,skulls,rules}]"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_START,
        "Owner only. Start a run on the paired Firefight host: {source: off|policy|rush|scripted, agent? (claude|codex), model?, effort?, plan?, max_turns? (1..400, default 150), cadence_s? (5..60, default 15), dry_run?, replies?}. off only watches; policy acts from the plan's rules; rush talks to a model through the owner's Rush session; scripted plays `replies` (a list of replies) and needs no account. REFUSED when not paired, the game lists no firefight.state, Firefight is not running, the game is not the host, or a run is on",
        r#"{"source":"off|policy|rush|scripted","agent?":"claude|codex","model?":"string","effort?":"string","plan?":"string","max_turns?":"integer","cadence_s?":"integer","dry_run?":"boolean","replies?":"[Reply]"}"#,
        r#"{"run":"string","trace":"path","source":"off|policy|rush|scripted","plan":"string","agent?":"string","model?":"string","session?":"string","catalogue":"{zones,classes}"}"#,
        r#"{"source":"policy","plan":"open-field-1","dry_run":true}"#,
    ),
    def(
        m::DIRECTOR_STOP,
        "Stop the run and join its threads: {run, seconds, decisions, applied, turns, score}. REFUSED when none is on",
        "{}",
        r#"{"run":"string","seconds":"integer","decisions":"integer","applied":"integer","turns":"integer","score":"object"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_OBS,
        "The latest observation (obs/1). REFUSED when idle",
        "{}",
        r#""obs/1""#,
        "null",
    ),
    def(
        m::DIRECTOR_DECISIONS,
        "The run's decisions with their gate rows, applies and outcomes: {since? (a decision id), limit? (1..100, default 20)}",
        r#"{"since?":"integer","limit?":"integer"}"#,
        r#"{"rows":"[{decision,gate,applies,outcomes,dry}]","next":"integer"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_ACT,
        "Owner and the Director's session. Send actions through the same gate as a decision: source manual from the owner, rush from the Director's socket, where `run` is required. A run id that is not the run on, or no run on, is REFUSED: {run?, actions, why?}",
        r#"{"run?":"string","actions":"[Action]","why?":"string"}"#,
        r#"{"decision":"integer","verdicts":"[Verdict]","now":"obs/1"}"#,
        r#"{"actions":[{"verb":"set_skull","id":"low_gravity","on":true}],"why":"demo"}"#,
    ),
    def(
        m::DIRECTOR_RATE,
        "Owner only. The owner's verdict on a run (default: the last one): {run?, good, feel? (easy|right|hard), note?}",
        r#"{"run?":"string","good":"boolean","feel?":"easy|right|hard","note?":"string"}"#,
        r#"{"run":"string","score":"object"}"#,
        r#"{"good":true,"feel":"right"}"#,
    ),
    def(
        m::DIRECTOR_RUNS,
        "The runs on disk, newest first: {limit?}",
        r#"{"limit?":"integer"}"#,
        r#"{"runs":"[{run,started,seconds,source,agent?,turns,total,rating?}]"}"#,
        "null",
    ),
];

impl Provider for DirectorApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !method.starts_with("director.") {
            return None;
        }
        Some(match method {
            m::DIRECTOR_STATUS => Ok(status(app)),
            m::DIRECTOR_PLANS => Ok(json!({
                "plans": plan::load().iter().map(Plan::to_json).collect::<Vec<_>>(),
            })),
            m::DIRECTOR_START => start(app, params),
            m::DIRECTOR_STOP => app.director.stop().map_err(|e| err(code::REFUSED, e)),
            m::DIRECTOR_OBS => app
                .director
                .obs()
                .and_then(|o| serde_json::to_value(o).ok())
                .ok_or_else(|| err(code::REFUSED, "no run is on")),
            m::DIRECTOR_DECISIONS => decisions(app, params),
            m::DIRECTOR_ACT => act(app, params),
            m::DIRECTOR_RATE => rate(app, params),
            m::DIRECTOR_RUNS => {
                trace::runs(&runs_dir(app), params).map_err(|e| err(code::INVALID_PARAMS, e))
            }
            _ => return None,
        })
    }
}

fn runs_dir(app: &App) -> PathBuf {
    app.data_root().join("director").join("runs")
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

fn start(app: &mut App, p: &Value) -> Reply {
    let source = p
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("source: off, policy, rush or scripted"))?;
    if source == "rush" {
        // slice 10: the Rush brain, the account check and the session.
        return Err(err(
            code::REFUSED,
            "source rush is not built yet (use off, policy or scripted)",
        ));
    }
    let mode = Mode::parse(source)
        .ok_or_else(|| invalid("source: off, policy, rush or scripted"))?;
    let number = |k: &str, lo: f64, hi: f64, default: f64| -> Result<f64, RpcError> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(default),
            Some(v) => v
                .as_f64()
                .filter(|n| (lo..=hi).contains(n))
                .ok_or_else(|| invalid(format!("{k}: a number from {lo} to {hi}"))),
        }
    };
    let text = |k: &str, what: &str| -> Result<Option<String>, RpcError> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_str()
                .map(|s| Some(s.to_owned()))
                .ok_or_else(|| invalid(format!("{k}: {what}"))),
        }
    };
    let max_turns = number("max_turns", 1.0, 400.0, 150.0)?.round() as u16;
    let cadence_s = number("cadence_s", 5.0, 60.0, 15.0)?.round() as u16;
    let agent = text("agent", "claude or codex")?;
    if agent.as_deref().is_some_and(|a| !matches!(a, "claude" | "codex")) {
        return Err(invalid("agent: claude or codex"));
    }
    let model = text("model", "a model name")?;
    let effort = text("effort", "an effort")?;
    let dry_run = match p.get("dry_run") {
        None | Some(Value::Null) => false,
        Some(v) => v
            .as_bool()
            .ok_or_else(|| invalid("dry_run: true or false"))?,
    };
    let plan = text("plan", "a plan id")?;
    let replies: Vec<ModelReply> = match p.get("replies") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) if mode == Mode::Scripted => serde_json::from_value(v.clone())
            .map_err(|e| invalid(format!("replies: a list of replies: {e}")))?,
        Some(_) => return Err(invalid("replies: only a scripted run takes them")),
    };
    let (endpoint, _paused) = super::preview::paired(app)?;
    // slice 10: the replies are played as director.act calls of the run;
    // until then a scripted brain only ends each turn.
    let _ = replies;
    let brain: Option<Box<dyn Brain>> = (mode == Mode::Scripted).then(|| {
        Box::new(Scripted::new(|_| {
            vec![BrainEvent::TurnEnded {
                reply: String::new(),
            }]
        })) as Box<dyn Brain>
    });
    let opts = StartOpts {
        mode,
        plan,
        max_turns,
        cadence_s,
        dry_run,
        agent,
        model,
        effort,
        ..StartOpts::default()
    };
    let dir = runs_dir(app);
    app.director
        .start(&endpoint, opts, brain, dir)
        .map_err(|e| err(code::REFUSED, e))
}

fn decisions(app: &App, p: &Value) -> Reply {
    let since = match p.get("since") {
        None | Some(Value::Null) => 0,
        Some(v) => v.as_u64().ok_or_else(|| invalid("since: a decision id"))?,
    };
    let limit = match p.get("limit") {
        None | Some(Value::Null) => 20,
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=100).contains(n))
            .ok_or_else(|| invalid("limit: 1 to 100"))?,
    };
    Ok(app
        .director
        .decisions(u32::try_from(since).unwrap_or(u32::MAX), limit as usize))
}

fn act(app: &App, p: &Value) -> Reply {
    let on = app.director.snapshot().run;
    match (p.get("run").and_then(Value::as_str), on) {
        (_, None) => return Err(err(code::REFUSED, "no run is on")),
        (Some(asked), Some(on)) if asked != on => {
            return Err(err(
                code::REFUSED,
                format!("run {asked} is not the run on ({on})"),
            ));
        }
        // slice 10: from the Director's socket `run` is required, and the
        // decision's source is rush.
        _ => {}
    }
    let actions: Vec<Action> =
        serde_json::from_value(p.get("actions").cloned().unwrap_or_default())
            .map_err(|e| invalid(format!("actions: a list of actions: {e}")))?;
    let why = p.get("why").and_then(Value::as_str).map(str::to_owned);
    app.director
        .act(actions, why)
        .map_err(|e| err(code::REFUSED, e))
}

fn rate(app: &App, p: &Value) -> Reply {
    let mut params = p.clone();
    if params.get("run").is_none_or(Value::is_null) {
        let run = app
            .director
            .last_run()
            .ok_or_else(|| err(code::REFUSED, "no run to rate (run: a run id)"))?;
        params["run"] = json!(run);
    }
    trace::rate(&runs_dir(app), &params).map_err(invalid)
}

fn status(app: &App) -> Value {
    let paired = app
        .pairing
        .published
        .as_ref()
        .is_some_and(|v| v["state"] == "connected");
    let mut v = app.director.status();
    if v["state"].is_null() {
        v["state"] = json!(State::Idle);
    }
    let on = v["state"] != "idle";
    // The run's own reads say what the game is; with none on, the game is
    // not asked (the API thread never waits on it).
    v["game"] = if on {
        json!({ "paired": paired, "firefight": true, "role": "host" })
    } else {
        json!({ "paired": paired, "firefight": false })
    };
    // slice 10: `rush_run::probe` fills the account's other fields.
    v["account"] = json!({
        "state": "checking",
        "socket": app.director_socket().map(|p| p.display().to_string()),
    });
    v
}
