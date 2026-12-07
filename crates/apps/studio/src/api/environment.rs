//! `env.get` and `env.set` (docs/apps/studio/light-lens.md, "Time of day"):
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
    "The Light lens's Environment section (docs/apps/studio/light-lens.md, \"Environment\") for the map (the paired game's, else the level Here): `draft` (what the section shows and the game has: `cycle` static|cycle|scripted, `hour` (static; null: the sky's own sun), `period_minutes`, `start_hour`, `strength`), `saved` (null when nothing is saved) and `dirty`, `place` (where the store keeps it), the `hour` the sun stands at now with its `clock` and `sun` pose (`yaw`, `pitch` degrees, `light` 0 to 1), the map's `world` (planet|ring|fixed) and `day_sun` (where the sun stands on it: `yaw`, `pitch`, `on_path`, the `moon` when it casts, the viewport preview's `light` and `ambient` ratios; null with no sky sun), `custom_sun` (a sun dragged off the day's path), `playing`, `cloud_cover` (0 to 1, null: the map's layer), the `presets` and cycle `speeds`, `cycle_declared` (the game lists `sun.time.speed`), each sub-panel's game dials by name (`panels`) and the count of live `lights`. `map` is null with no level open and no game paired",
    "{}",
    r#"{"map":"string|null","place":"string|null","paired":"boolean","cycle_declared":"boolean","world":"string","day_sun":"{yaw,pitch,on_path,moon,light,ambient}|null","custom_sun":"{yaw,pitch}|null","playing":"boolean","cloud_cover":"number|null","speeds":"[{name,period_minutes}]","lighting":"string|null","saved":"object|null","draft":"{cycle,hour,period_minutes,start_hour,strength}","dirty":"boolean","hour":"number","clock":"string","sun":"{yaw,pitch,light}","presets":"[{name,hour}]","panels":"[{panel,params}]","lights":"integer|null","said":"string|null"}"#,
    "{}",
);

const SET: MethodDef = def(
    m::ENV_SET,
    "Changes the map's environment (docs/apps/studio/light-lens.md, \"Environment\"): `time` (hours 0 to 24, a clock such as \"18:30\" or \"6pm\", or a word: dawn 6, sunrise 6.5, morning 9, noon 12, afternoon 15, sunset 17.5, evening 18.5, dusk 19.5, night 22, midnight 0; a static sun stands there, a cycle starts there), `cycle` (static|cycle|scripted), `period_minutes` (above 0, at most 1440), `start_hour`, `strength` (0 to 2), `cloud_cover` (0 clear to 1 overcast; null: the map's layer), `own_sun` (true: a static map draws the sky's own sun; drops a custom sun), `revert` (back to what is saved, first) and `save` (keep it for the map through the store, last). Studio's viewport previews the change at once; on a paired game it goes out at the next frame and `sent` says what: the `sun.time`, `sun.time.speed` and `clouds.coverage` params, the Sun strip's `render.sun` and Lighting Dynamic when it was chosen (null with no game). REFUSED with no level open and no game paired, for `time` on a scripted map, and for `cycle: cycle` when the game lists no `sun.time.speed`; INVALID_PARAMS for a value out of range",
    r#"{"time?":"hours (0 to 24), a clock (18:30, 6pm) or a word (dawn, noon, evening, night)","cycle?":"static|cycle|scripted","period_minutes?":"number","start_hour?":"number","strength?":"number","cloud_cover?":"number|null","own_sun?":"boolean","revert?":"boolean","save?":"boolean"}"#,
    r#"{"...":"env.get's answer","sent":"{params:[{name,value}],sun,lighting}|null","saved_to":"string|null"}"#,
    r#"{"time":17.5,"cycle":"static"}"#,
);

const SUN: MethodDef = def(
    m::ENV_SUN,
    "Moves the sun as dragging its handle in the viewport does (docs/apps/studio/light-lens.md, \"Time of day\"): `yaw` (degrees about z from +x) and `pitch` (-90 to 90). On the map's day path (within 3 degrees) the time bar takes the hour there (`path_hour`); off it the sun stands there as a custom sun, the cycle paused, until `env.set {own_sun: true}` or `{time}`. Studio's viewport previews it; a paired game gets the `sun.time` or the Sun strip's yaw and pitch (`sent`). REFUSED with no level open and no game paired, and on a scripted map; INVALID_PARAMS without both angles",
    r#"{"yaw":"number","pitch":"number"}"#,
    r#"{"...":"env.get's answer","path_hour":"number|null (on the path)","sent":"{params,sun,lighting}|null"}"#,
    r#"{"yaw":200.0,"pitch":15.0}"#,
);

pub struct EnvApi;

impl Provider for EnvApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![GET, SET, SUN]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::ENV_GET => Some(Ok(env::json(app, Instant::now()))),
            m::ENV_SET => Some(set(app, &P(params))),
            m::ENV_SUN => Some(sun(app, &P(params))),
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
        doc.sun = None;
    }
    // `cloud_cover: null` gives the map's layer back.
    if p.0.get("cloud_cover").is_some() {
        match p.opt_f32("cloud_cover")? {
            None => doc.clouds.remove(crate::app::clouds::COVERAGE),
            Some(c) => doc.clouds.insert(crate::app::clouds::COVERAGE.to_owned(), c),
        };
    }
    let time = time_of(p)?;
    if let Some(t) = time {
        match doc.kind {
            CycleKind::Scripted => return Err(refused("this map's sun is its script's (cycle scripted): no time to set")),
            CycleKind::Cycle => doc.start_hour = t,
            CycleKind::Static => doc.hour = Some(t),
        }
        doc.sun = None;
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
    if state.draft.clouds != doc.clouds {
        state.cloud_undo.push(state.draft.clouds.clone());
    }
    state.cycle_from = (doc.kind == CycleKind::Cycle).then(|| (Instant::now(), state.hour));
    state.draft = doc;
    let sent = if paired { Some(env::apply(app).map_err(refused)?) } else { None };
    let saved_to = if save { Some(env::save(app).map_err(refused)?) } else { None };
    let mut v = env::json(app, Instant::now());
    v["sent"] = sent.map_or(Value::Null, |s| s.json());
    v["saved_to"] = json!(saved_to);
    Ok(v)
}


fn sun(app: &mut App, p: &P) -> Reply {
    env::ensure(app).map_err(refused)?;
    let (Some(yaw), Some(pitch)) = (p.opt_f32("yaw")?, p.opt_f32("pitch")?) else {
        return Err(err(code::INVALID_PARAMS, "yaw and pitch are degrees"));
    };
    if !(-90.0..=90.0).contains(&pitch) {
        return Err(err(code::INVALID_PARAMS, "pitch is -90 to 90 degrees"));
    }
    let dragged = env::set_sun(app, yaw, pitch).map_err(refused)?;
    let mut v = env::json(app, Instant::now());
    v["path_hour"] = json!(dragged.hour);
    v["sent"] = dragged.sent.map_or(Value::Null, |s| s.json());
    Ok(v)
}
