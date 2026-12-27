//! The Cinematics timeline's skim, markers and stage for agents
//! (docs/apps/studio/cinematics.md, "Skim", "Markers" and "Live in a
//! frame"): what the pointer does over the timeline and the stage's
//! switch, as calls. The state is `app::cinematics`'s
//! (`CinematicsTool::skim`, `markers`, `see`); the panel pushes the
//! same actions.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::cinematics::refusal;
use super::{MethodDef, P, Reply, def, err};
use crate::App;
use crate::app::cinematics::{See, lanes};
use crate::app::cinematics::markers::Marker;
use crate::app::cinematics::timeline::{self, TimeDisplay};

const SKIM: MethodDef = def(
    m::CINEMATIC_SKIM,
    "Skim the shown cutscene at a tick, as the pointer over the timeline does: the viewport and the stage's shot camera show that instant while the playhead stays. Studio's own game seeks to it only with Skim the game on (game: true, kept for the session; off by default), at the drag's rate of about three seeks a second, and lands back on the playhead when the skim ends. No tick ends the skim, unless only game is given (that sets the switch alone). A cinematic.scrub commits a tick and seeks the game as always",
    r#"{"tick?":"integer (none ends the skim)","game?":"boolean (Skim the game)"}"#,
    r#"{"skim":"integer|null","game":"boolean","playhead":"integer","camera":"{position,orientation}|null (at the skim, else the playhead)"}"#,
    r#"{"tick":45}"#,
);

const MARKERS: MethodDef = def(
    m::CINEMATIC_MARKERS,
    "The shown cutscene's timeline markers in tick order: Studio's own named ticks (M on the timeline), kept for the session and never written to the script",
    "{}",
    r#"{"name":"string","markers":"[{index,tick,name}]"}"#,
    "{}",
);

const MARKER_ADD: MethodDef = def(
    m::CINEMATIC_MARKER_ADD,
    "Add a marker to the shown cutscene at a tick (default the playhead, held to its length), named name or the next free 'Marker N'. A marker already at that tick is renamed instead when a name is given",
    r#"{"tick?":"integer","name?":"string"}"#,
    r#"{"index":"integer","marker":"{tick,name}","markers":"[{index,tick,name}]"}"#,
    r#"{"tick":90,"name":"door opens"}"#,
);

const MARKER_SET: MethodDef = def(
    m::CINEMATIC_MARKER_SET,
    "Move or rename marker index of the shown cutscene. The list stays in tick order: index is where it is after",
    r#"{"index":"integer","tick?":"integer","name?":"string (not empty)"}"#,
    r#"{"index":"integer","markers":"[{index,tick,name}]"}"#,
    r#"{"index":0,"name":"beat"}"#,
);

const MARKER_REMOVE: MethodDef = def(
    m::CINEMATIC_MARKER_REMOVE,
    "Take marker index of the shown cutscene away",
    r#"{"index":"integer"}"#,
    r#"{"removed":"{tick,name}","markers":"[{index,tick,name}]"}"#,
    r#"{"index":0}"#,
);

const STAGE: MethodDef = def(
    m::CINEMATIC_STAGE,
    "The Cinematic screen's stage. see is what it shows: shot (through the camera at the shown tick), level (from anywhere, with every camera, its path and each mark) or both (the level, with the shot's framing in a corner). steer is whether moving the view through a shot moves its camera. time is how the timeline writes times: timecode, frames or seconds. Any given is set first. setups is each camera setup (a camera_set the map has the point of) with its tick, end, point and lens; active the one at the shown tick (the skim's, else the playhead's)",
    r#"{"see?":"shot|level|both","steer?":"boolean","time?":"timecode|frames|seconds"}"#,
    r#"{"see":"string","steer":"boolean","time":"string","tick":"integer","setups":"[{index,tick,end,point,lens}]","active":"integer|null"}"#,
    r#"{"see":"level"}"#,
);

const VIEW: MethodDef = def(
    m::CINEMATIC_VIEW,
    "What the timeline has in sight, in ticks, and how it plays. from and to are the first and the last tick in sight, all: true is all of it. range is the part that repeats, null for all of it. snap is whether what is dragged catches on the ends of the others. speed is how fast it plays here, 0.1 to 4: the game plays at its own. curves shows every curve, tall enough to work on, and guides draws the thirds and the safe areas over the shot. Any given is set first",
    r#"{"from?":"number (tick)","to?":"number (tick)","all?":"boolean","range?":"[from, to] in ticks | null","snap?":"boolean","speed?":"number","curves?":"boolean","guides?":"boolean"}"#,
    r#"{"from":"number","to":"number","all":"boolean","snap":"boolean","range":"[integer, integer]|null","speed":"number","curves":"boolean","guides":"boolean","ticks":"integer"}"#,
    r#"{"from":0,"to":120}"#,
);

pub(super) const METHODS: [MethodDef; 7] = [SKIM, MARKERS, MARKER_ADD, MARKER_SET, MARKER_REMOVE, STAGE, VIEW];

pub(super) fn call(app: &mut App, method: &str, params: &Value) -> Option<Reply> {
    let p = &P(params);
    Some(match method {
        m::CINEMATIC_SKIM => skim(app, p),
        m::CINEMATIC_MARKERS => markers(app),
        m::CINEMATIC_MARKER_ADD => marker_add(app, p),
        m::CINEMATIC_MARKER_SET => marker_set(app, p),
        m::CINEMATIC_MARKER_REMOVE => marker_remove(app, p),
        m::CINEMATIC_STAGE => stage(app, p),
        m::CINEMATIC_VIEW => view(app, p),
        _ => return None,
    })
}

/// The shown cutscene's name, or why there is none.
fn shown(app: &mut App) -> Result<String, agent_proto::RpcError> {
    app.sync_cinematics();
    if !app.session.is_open() {
        return Err(err(code::NO_DOCUMENT, "open a map to see its cutscenes"));
    }
    app.cinematics.row().map(|r| r.name.clone()).ok_or_else(|| err(code::REFUSED, "no cutscene is shown: cinematic.scrub or cine.read with a name shows one"))
}

fn tick_of(p: &P, k: &str) -> Result<Option<u32>, agent_proto::RpcError> {
    p.opt_u64(k)?
        .map(|t| u32::try_from(t).map_err(|_| err(code::INVALID_PARAMS, format!("{k}: past any cutscene's length"))))
        .transpose()
}

fn listed(list: &[Marker]) -> Value {
    Value::Array(list.iter().enumerate().map(|(i, m)| json!({"index": i, "tick": m.tick, "name": m.name})).collect())
}

fn skim(app: &mut App, p: &P) -> Reply {
    let tick = tick_of(p, "tick")?;
    let game = p.get("game").map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "game is true or false"))).transpose()?;
    shown(app)?;
    if let Some(on) = game {
        app.cinematics.skim_game = on;
    }
    // Only the switch given: the skim stays as it is.
    if tick.is_some() || game.is_none() {
        app.cinematic_skim(tick);
    }
    let tool = &app.cinematics;
    let camera = tool.camera_at_tick(tool.shown_tick());
    Ok(json!({
        "skim": tool.skim,
        "game": tool.skim_game,
        "playhead": tool.playhead,
        "camera": camera.map(|c| json!({"position": c.position, "orientation": c.orientation})),
    }))
}

fn markers(app: &mut App) -> Reply {
    let name = shown(app)?;
    Ok(json!({"name": name, "markers": listed(app.cinematics.markers_shown())}))
}

fn marker_add(app: &mut App, p: &P) -> Reply {
    let tick = tick_of(p, "tick")?;
    let name = p.opt_str("name")?.map(str::to_owned);
    shown(app)?;
    let at = tick.unwrap_or(app.cinematics.playhead);
    let (index, marker) = app.cinematic_marker_add(at, name.as_deref()).map_err(refusal)?;
    Ok(json!({
        "index": index,
        "marker": {"tick": marker.tick, "name": marker.name},
        "markers": listed(app.cinematics.markers_shown()),
    }))
}

fn marker_set(app: &mut App, p: &P) -> Reply {
    let index = p.usize("index")?;
    let tick = tick_of(p, "tick")?;
    let name = p.opt_str("name")?.map(str::to_owned);
    if tick.is_none() && name.is_none() {
        return Err(err(code::INVALID_PARAMS, "give a tick or a name"));
    }
    shown(app)?;
    let index = app.cinematic_marker_set(index, tick, name.as_deref()).map_err(refusal)?;
    Ok(json!({"index": index, "markers": listed(app.cinematics.markers_shown())}))
}

fn marker_remove(app: &mut App, p: &P) -> Reply {
    let index = p.usize("index")?;
    shown(app)?;
    let gone = app.cinematic_marker_remove(index).map_err(refusal)?;
    Ok(json!({"removed": {"tick": gone.tick, "name": gone.name}, "markers": listed(app.cinematics.markers_shown())}))
}

/// What the timeline has in sight, its in and out range, its snap and how
/// fast Studio plays, set first when given.
fn view(app: &mut App, p: &P) -> Reply {
    let tick = |k: &str| -> Result<Option<f32>, agent_proto::RpcError> {
        match p.get(k) {
            None => Ok(None),
            Some(v) => match v.as_f64() {
                Some(t) if t.is_finite() && t >= 0.0 => Ok(Some(t as f32)),
                _ => Err(err(code::INVALID_PARAMS, format!("{k} is a tick, 0 or more"))),
            },
        }
    };
    let (from, to) = (tick("from")?, tick("to")?);
    let all = p.get("all").map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "all is true or false"))).transpose()?;
    let snap = p.get("snap").map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "snap is true or false"))).transpose()?;
    let one = |k: &str| p.get(k).map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, format!("{k} is true or false")))).transpose();
    let (curves, guides) = (one("curves")?, one("guides")?);
    let speed = match p.get("speed") {
        None => None,
        Some(v) => {
            let [slow, fast] = timeline::SPEEDS;
            match v.as_f64() {
                Some(s) if (f64::from(slow)..=f64::from(fast)).contains(&s) => Some(s as f32),
                _ => return Err(err(code::INVALID_PARAMS, format!("speed is a number from {slow} to {fast}: 1 is the game's own"))),
            }
        }
    };
    // `get` takes null for nothing said, and here it says all of it.
    let range = match p.0.get("range") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => match v.as_array().map(Vec::as_slice) {
            Some([a, z]) if a.as_u64().is_some() && z.as_u64().is_some() => {
                Some(Some([a, z].map(|t| t.as_u64().and_then(|t| u32::try_from(t).ok()).unwrap_or(u32::MAX))))
            }
            _ => return Err(err(code::INVALID_PARAMS, "range is [from, to] in ticks, or null for all of it")),
        },
    };
    shown(app)?;
    let ticks = app.cinematics.length().max(1);
    let mut view = app.cinematics.view;
    if all == Some(true) {
        view.sight = None;
    }
    if from.is_some() || to.is_some() {
        let [a, z] = view.sight.unwrap_or([0.0, ticks as f32]);
        let (a, z) = (from.unwrap_or(a), to.unwrap_or(z));
        if z <= a {
            return Err(err(code::INVALID_PARAMS, format!("{a} to {z} shows nothing: to comes after from")));
        }
        view.sight = Some([a, z]);
    }
    if let Some(on) = snap {
        view.snap = on;
    }
    view.curves = curves.unwrap_or(view.curves);
    view.guides = guides.unwrap_or(view.guides);
    if let Some(range) = range {
        view.range = match range {
            None => None,
            Some([a, z]) => Some(timeline::clamp_range((a, z), ticks).ok_or_else(|| {
                err(code::INVALID_PARAMS, format!("{a} to {z} is no part of its {ticks} ticks"))
            })?),
        };
    }
    app.cinematics.view = view;
    if let Some(speed) = speed {
        app.cinematic_speed(speed);
    }
    let v = app.cinematics.view;
    Ok(json!({
        "from": v.sight.map_or(0.0, |s| s[0]),
        "to": v.sight.map_or(ticks as f32, |s| s[1]),
        "all": v.sight.is_none(),
        "snap": v.snap,
        "range": v.range.map(|(a, z)| [a, z]),
        "speed": v.speed,
        "curves": v.curves,
        "guides": v.guides,
        "ticks": ticks,
    }))
}

fn stage(app: &mut App, p: &P) -> Reply {
    let see = p
        .opt_str("see")?
        .map(|s| See::parse(s).ok_or_else(|| err(code::INVALID_PARAMS, format!("see: {s:?} is not shot, level or both"))))
        .transpose()?;
    let steer = p.get("steer").map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "steer is true or false"))).transpose()?;
    let time = p
        .opt_str("time")?
        .map(|s| TimeDisplay::parse(s).ok_or_else(|| err(code::INVALID_PARAMS, format!("time: {s:?} is not timecode, frames or seconds"))))
        .transpose()?;
    shown(app)?;
    if let Some(see) = see {
        app.cinematics.see = see;
    }
    if let Some(on) = steer {
        app.cinematics.held = !on;
    }
    if let Some(t) = time {
        app.cinematics.view.time = t;
    }
    let tool = &app.cinematics;
    let tick = tool.shown_tick();
    let setups = tool.row().map(|r| lanes::setups(&r.timeline, &tool.shown_points())).unwrap_or_default();
    let list: Vec<Value> = setups
        .iter()
        .enumerate()
        .map(|(i, s)| json!({"index": i, "tick": s.tick, "end": s.end, "point": s.name, "lens": s.lens}))
        .collect();
    Ok(json!({
        "see": tool.see.id(),
        "steer": !tool.held,
        "time": tool.view.time.name(),
        "tick": tick,
        "shown_time": timeline::time_in(tick, tool.view.time),
        "setups": list,
        "active": lanes::active(&setups, tick),
    }))
}
