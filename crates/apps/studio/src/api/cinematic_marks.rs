//! The Cinematics timeline's skim, markers and stage for agents
//! (docs/apps/studio/cinematics.md, "Skim", "Markers" and "Live in a
//! frame"): what the pointer does over the timeline and the stage's
//! switch, as calls. The state is `app::cinematics`'s
//! (`CinematicsTool::skim`, `markers`, `step_out`); the panel pushes the
//! same actions.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::cinematics::refusal;
use super::{MethodDef, P, Reply, def, err};
use crate::App;
use crate::app::cinematics::lanes;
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
    "The Cinematics stage: whether it looks through the shot camera or has stepped out to a free camera over every camera setup (step_out), and how the timeline writes times (time: timecode, frames or seconds); with either given, set it first. setups is each camera setup (a camera_set the map has the point of) with its tick, end, point and lens; active the one at the shown tick (the skim's, else the playhead's)",
    r#"{"step_out?":"boolean","time?":"timecode|frames|seconds"}"#,
    r#"{"step_out":"boolean","time":"string","tick":"integer","setups":"[{index,tick,end,point,lens}]","active":"integer|null"}"#,
    r#"{"step_out":true}"#,
);

const VIEW: MethodDef = def(
    m::CINEMATIC_VIEW,
    "The timeline's zoom and pan: zoom in points a tick (at most 40), pan the tick at the left edge or \"start\" or \"end\". With either given, set it first; the panel holds the view to the cutscene on its next frame (never before 0 s nor past the end), so the answer's pan is what was asked until a frame draws. A pan before the panel first fits the view needs zoom with it",
    r#"{"zoom?":"number (points a tick)","pan?":"number (tick) | start | end"}"#,
    r#"{"zoom":"number (0: not fitted yet)","pan":"number","ticks":"integer"}"#,
    r#"{"pan":"end"}"#,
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

/// The timeline's zoom and pan, set first when given. The panel clamps
/// the pan on its next frame (`View::clamped`), so `"end"` asks for the
/// cutscene's length and lands with its last tick at the right edge.
fn view(app: &mut App, p: &P) -> Reply {
    let zoom = match p.get("zoom") {
        None => None,
        Some(v) => match v.as_f64() {
            Some(z) if z > 0.0 && z.is_finite() => Some((z as f32).min(timeline::ZOOM_MAX)),
            _ => return Err(err(code::INVALID_PARAMS, "zoom is a number of points a tick above 0")),
        },
    };
    let pan = p.get("pan").cloned();
    shown(app)?;
    let tool = &app.cinematics;
    let ticks = tool.row().map_or(0, |r| r.timeline.ticks).max(tool.piece().map_or(0, |p| p.ticks)).max(1);
    let pan = match pan {
        None => None,
        Some(Value::String(s)) if s == "start" => Some(0.0),
        Some(Value::String(s)) if s == "end" => Some(ticks as f32),
        Some(v) => match v.as_f64() {
            Some(t) if t.is_finite() => Some(t as f32),
            _ => return Err(err(code::INVALID_PARAMS, "pan is a tick, \"start\" or \"end\"")),
        },
    };
    if pan.is_some() && zoom.is_none() && !app.cinematics.view.ready() {
        return Err(err(code::REFUSED, "the timeline has not been drawn, so it has no zoom to pan at: give zoom with pan, or draw a frame first"));
    }
    let mut view = app.cinematics.view;
    if let Some(z) = zoom {
        view.zoom = z;
    }
    if let Some(t) = pan {
        view.pan = t;
    }
    // As the panel's CinematicAction::View does.
    app.cinematics.view = view;
    let v = app.cinematics.view;
    Ok(json!({"zoom": v.zoom, "pan": v.pan, "ticks": ticks}))
}

fn stage(app: &mut App, p: &P) -> Reply {
    let step_out = p.get("step_out").map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "step_out is true or false"))).transpose()?;
    let time = p
        .opt_str("time")?
        .map(|s| TimeDisplay::parse(s).ok_or_else(|| err(code::INVALID_PARAMS, format!("time: {s:?} is not timecode, frames or seconds"))))
        .transpose()?;
    shown(app)?;
    if let Some(on) = step_out {
        app.cinematics.step_out = on;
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
        "step_out": tool.step_out,
        "time": tool.view.time.name(),
        "tick": tick,
        "shown_time": timeline::time_in(tick, tool.view.time),
        "setups": list,
        "active": lanes::active(&setups, tick),
    }))
}
