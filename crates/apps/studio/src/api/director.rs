//! `director.*`: watch the paired Firefight game, then nudge it
//! (`crate::director`; docs/apps/studio/director.md).
//!
//! `status` and `plans` answer now (an idle Director, no plans); the rest
//! are planned rows that answer NOT_YET with the slice that builds them.
//! `start`, `act` and `rate` are the owner's (`scope::OWNER_ONLY`): the
//! first can spend the owner's key, the second changes the owner's game,
//! the third is the owner's verdict.

use serde_json::{Value, json};
use studio_proto::method as m;

use super::{MethodDef, Provider, Reply, def, planned};
use crate::App;
use crate::director::brain::KEY_SERVICE;
use crate::director::run::State;

/// The `director.*` provider.
pub struct DirectorApi;

const METHODS: &[MethodDef] = &[
    def(
        m::DIRECTOR_STATUS,
        "The Director's state: idle, watching, running or stopping, the run and its source, the paired game (paired, firefight), whether the `anthropic` Keychain key is there (a boolean, never the key) and, in a run, the latest observation, the pace, the last decisions, the meter and the trace",
        "{}",
        r#"{"state":"idle|watching|running|stopping","source?":"off|policy|haiku","run?":"string","t?":"integer","plan?":"string","game":"{paired,firefight,role?,refused?}","key_present":"boolean","obs?":"obs/1","pace":"[[t,now,target]]","decisions":"[..8]","meter":"{calls,usd,usd_cap,tokens_in,tokens_out,cache_read,latency_ms_p50,latency_ms_p95,stale,refused,fallbacks}","trace?":"string"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_PLANS,
        "The room plans a run may name: id, mood note, pace target a wave, threat points, the verbs the model may use, the skulls and the local rules",
        "{}",
        r#"{"plans":"[{id,note,pace_target,threat_points,verbs,skulls,rules}]"}"#,
        "null",
    ),
    planned(
        m::DIRECTOR_START,
        "Owner only. Start a run: {source: off|policy|haiku, plan?, usd_cap? (0.01..2, default 0.25), cadence_s? (3..30, default 8), dry_run?}",
        r#"{"source":"off|policy|haiku","plan?":"string","usd_cap?":"number","cadence_s?":"integer","dry_run?":"boolean"}"#,
        "director loop",
    ),
    planned(
        m::DIRECTOR_STOP,
        "Stop the run: {run, seconds, decisions, applied, usd, score}",
        "{}",
        "director loop",
    ),
    planned(
        m::DIRECTOR_OBS,
        "The latest observation (obs/1); REFUSED when idle",
        "{}",
        "director watch",
    ),
    planned(
        m::DIRECTOR_DECISIONS,
        "The run's decisions with their gate rows, applies and outcomes: {since?, limit? (1..100, default 20)}",
        r#"{"since?":"integer","limit?":"integer"}"#,
        "director trace",
    ),
    planned(
        m::DIRECTOR_ACT,
        "Owner only. Send actions through the same gate as a decision (source manual); needs a run that is on: {actions, why?}",
        r#"{"actions":"[Action]","why?":"string"}"#,
        "director gate",
    ),
    planned(
        m::DIRECTOR_RATE,
        "Owner only. The owner's verdict on a run: {run?, good, feel? (easy|right|hard), note?}",
        r#"{"run?":"string","good":"boolean","feel?":"easy|right|hard","note?":"string"}"#,
        "director trace",
    ),
    planned(
        m::DIRECTOR_RUNS,
        "The runs on disk: {limit?}",
        r#"{"limit?":"integer"}"#,
        "director trace",
    ),
];

impl Provider for DirectorApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, _params: &Value) -> Option<Reply> {
        if !method.starts_with("director.") {
            return None;
        }
        Some(match method {
            m::DIRECTOR_STATUS => Ok(status(app)),
            m::DIRECTOR_PLANS => Ok(json!({ "plans": [] })),
            _ => return None,
        })
    }
}

fn status(app: &App) -> Value {
    let snap = app.director.snapshot();
    let paired = app
        .pairing
        .published
        .as_ref()
        .is_some_and(|v| v["state"] == "connected");
    let mut v = serde_json::to_value(snap).unwrap_or_else(|_| json!({ "state": State::Idle }));
    v["game"] = json!({ "paired": paired, "firefight": false });
    v["key_present"] = json!(app.ai.keys().present(KEY_SERVICE));
    v["pace"] = json!([]);
    v["decisions"] = json!([]);
    v["meter"] = json!({
        "calls": 0, "usd": 0.0, "usd_cap": 0.0, "tokens_in": 0, "tokens_out": 0, "cache_read": 0,
        "latency_ms_p50": 0, "latency_ms_p95": 0, "stale": 0, "refused": 0, "fallbacks": 0,
    });
    v
}
