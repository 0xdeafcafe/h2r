//! `env.get` and `env.set` (docs/apps/studio/light-lens.md, "Environment"):
//! the Light lens's Environment section as socket calls, the same functions
//! its rows call (`app::environment`). A change goes on the paired game at
//! the next frame (the Sun strip's `render.sun`, the `sun.time` and `sun.time.speed` params)
//! and `save` keeps it for the map through the section's one store.
use std::time::Instant;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::environment::{self as env, CycleKind};

const GET: MethodDef = def(
    m::ENV_GET,
    "The Light lens's Environment section (docs/apps/studio/light-lens.md, \"Environment\") for the map (the paired game's, else the level Here): `draft` (what the section shows and the game has: `cycle` static|cycle|scripted, `hour` (static; null: the sky's own sun), `period_minutes`, `start_hour`, `strength`), `saved` (null when nothing is saved) and `dirty`, `place` (where the store keeps it), the `hour` the sun stands at now with its `clock` and `sun` pose (`yaw`, `pitch` degrees, `light` 0 to 1), the `presets`, `cycle_declared` (the game lists `sun.time.speed`), each sub-panel's game dials by name (`panels`) and the count of live `lights`. `map` is null with no level open and no game paired",
    "{}",
    r#"{"map":"string|null","place":"string|null","paired":"boolean","cycle_declared":"boolean","lighting":"string|null","saved":"object|null","draft":"{cycle,hour,period_minutes,start_hour,strength}","dirty":"boolean","hour":"number","clock":"string","sun":"{yaw,pitch,light}","presets":"[{name,hour}]","panels":"[{panel,params}]","lights":"integer|null","said":"string|null"}"#,
    "{}",
);

const SET: MethodDef = def(
    m::ENV_SET,
    "Changes the map's environment (docs/apps/studio/light-lens.md, \"Environment\"): `time` (hours 0 to 24, a clock such as \"18:30\" or \"6pm\", or a word: dawn 6, sunrise 6.5, morning 9, noon 12, afternoon 15, sunset 17.5, evening 18.5, dusk 19.5, night 22, midnight 0; a static sun stands there, a cycle starts there), `cycle` (static|cycle|scripted), `period_minutes` (above 0, at most 1440), `start_hour`, `strength` (0 to 2), `own_sun` (true: a static map draws the sky's own sun), `revert` (back to what is saved, first) and `save` (keep it for the map through the store, last). The change goes on the paired game at the next frame and `sent` says what: the `sun.time` and `sun.time.speed` params, the Sun strip's `render.sun` and Lighting Dynamic when it was chosen. REFUSED with no level open and no game paired, with no game paired unless `save` (then it is only saved), for `time` on a scripted map, and for `cycle: cycle` when the game lists no `sun.time.speed`; INVALID_PARAMS for a value out of range",
    r#"{"time?":"hours (0 to 24), a clock (18:30, 6pm) or a word (dawn, noon, evening, night)","cycle?":"static|cycle|scripted","period_minutes?":"number","start_hour?":"number","strength?":"number","own_sun?":"boolean","revert?":"boolean","save?":"boolean"}"#,
    r#"{"...":"env.get's answer","sent":"{params:[{name,value}],sun,lighting}|null","saved_to":"string|null"}"#,
    r#"{"time":17.5,"cycle":"static"}"#,
);

pub struct EnvApi;

impl Provider for EnvApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![GET, SET]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::ENV_GET => Some(Ok(env::json(app, Instant::now()))),
            m::ENV_SET => Some(set(app, &P(params))),
            _ => None,
        }
    }
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

/// `time`: hours, or a word or clock `env::hour_of` reads ("evening" is
/// 18.5, "6pm" 18).
fn time_of(p: &P) -> Result<Option<f32>, agent_proto::RpcError> {
    match p.get("time") {
        None => Ok(None),
        Some(Value::String(text)) => env::hour_of(text).map(Some).ok_or_else(|| {
            let words: Vec<&str> = env::TIME_WORDS.iter().map(|(w, _)| *w).collect();
            err(
                code::INVALID_PARAMS,
                format!("time: hours 0 to 24, a clock (18:30, 6pm) or one of {}, not {text:?}", words.join(", ")),
            )
        }),
        Some(_) => p.opt_f32("time"),
    }
}

fn set(app: &mut App, p: &P) -> Reply {
    env::ensure(app).map_err(refused)?;
    let save = p.bool("save")?;
    let paired = app.pairing.published.is_some();
    let changes = ["time", "cycle", "period_minutes", "start_hour", "strength", "own_sun", "revert"];
    if !paired && !save && changes.iter().any(|k| p.has(k)) {
        return Err(refused("no game is paired (game.status says why); add save: true to only save it"));
    }

    // The new draft, checked whole before anything changes.
    let state = &app.pairing.environment;
    let mut doc = if p.bool("revert")? { state.saved.clone().unwrap_or_default() } else { state.draft.clone() };
    if let Some(text) = p.opt_str("cycle")? {
        doc.kind = CycleKind::parse(text)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("cycle is static, cycle or scripted, not {text:?}")))?;
    }
    if let Some(v) = p.opt_f32("period_minutes")? {
        doc.period_minutes = v;
    }
    if let Some(v) = p.opt_f32("start_hour")? {
        doc.start_hour = v;
    }
    if let Some(v) = p.opt_f32("strength")? {
        doc.strength = v;
    }
    if p.bool("own_sun")? {
        doc.hour = None;
    }
    let time = time_of(p)?;
    if let Some(t) = time {
        match doc.kind {
            CycleKind::Scripted => return Err(refused("this map's sun is its script's (cycle scripted): no time to set")),
            CycleKind::Cycle => doc.start_hour = t,
            CycleKind::Static => doc.hour = Some(t),
        }
    }
    doc.check().map_err(|why| err(code::INVALID_PARAMS, why))?;
    if paired && doc.kind == CycleKind::Cycle && !env::cycle_declared(app) {
        return Err(refused("this game lists no sun.time.speed: it has no day/night cycle"));
    }

    let state = &mut app.pairing.environment;
    state.hour = match doc.kind {
        CycleKind::Cycle => doc.start_hour,
        _ => doc.hour.unwrap_or(state.hour),
    };
    state.draft = doc;
    let sent = if paired { Some(env::apply(app).map_err(refused)?) } else { None };
    let saved_to = if save { Some(env::save(app).map_err(refused)?) } else { None };
    let mut v = env::json(app, Instant::now());
    v["sent"] = sent.map_or(Value::Null, |s| s.json());
    v["saved_to"] = json!(saved_to);
    Ok(v)
}

