//! `cinematic.*`: the open map's cutscenes listed and read, played and
//! stopped in the paired game, scrubbed in Studio, and its camera points
//! edited (docs/apps/studio/cinematics.md). The document is `app::cinematics`;
//! the game's side is its own `cinematic.*` (`agent::cinematic`).

use std::time::Duration;

use agent_proto::{CallError, Client, RpcError};
use hs::cinematic::Event;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::cinematics::{NONE, Placed, Refusal, Row};

const LIST: MethodDef = def(
    m::CINEMATIC_LIST,
    "The open map's cutscenes (the scripts whose own source takes the camera or frames a cinematic), each with its length in ticks, how many waits and branches could not be timed, and the camera points, titles and cutscene flags it names; and the map's camera points (as edited), cutscene flags and titles. Without the scripts (no executable) the cutscenes are absent and unavailable says why; the points still read",
    "{}",
    r#"{"cinematics":"[{name,kind,ticks,open,events,camera_points,titles,flags}]","unavailable?":"string","unread?":"[{name,why}]","camera_points":"[{index,name,position,orientation:[yaw,pitch,roll],edited}]","flags":"[{index,name,position,facing}]","titles":"[{index,name_id,ticks}]","selected":"string|null","point":"integer|null","playhead":"integer","look_through":"boolean","note?":"string"}"#,
    "{}",
);

const READ: MethodDef = def(
    m::CINEMATIC_READ,
    "One cutscene's timeline: each camera, title, fade, recording, control, script and wait call with the tick its literal sleeps place it at (30 a second), the ticks its effect takes when an argument says, and its byte span in the script's source (script.source). after_open marks a call an untimed wait or a branch precedes: its tick is a lower bound",
    r#"{"name":"string (case-insensitive)"}"#,
    r#"{"name":"string","kind":"string","ticks":"integer","open":"integer","events":"[{tick,track:control|camera|title|fade|recording|script|wait,call,args,ticks?,span:[start,end],after_open}]"}"#,
    r#"{"name":"intro"}"#,
);

const PLAY: MethodDef = def(
    m::CINEMATIC_PLAY,
    "Play one of the open map's cutscenes in the paired game (the game's cinematic.play: the script runs from its top on a thread of its own at the next tick). REFUSED without a paired, running (not paused) game that lists cinematic.play, or in a session whose scripts another machine runs",
    r#"{"name":"string (case-insensitive)"}"#,
    r#"{"name":"string","script":"integer","kind":"string","slot":"integer","tick?":"integer"}"#,
    r#"{"name":"intro"}"#,
);

const STOP: MethodDef = def(
    m::CINEMATIC_STOP,
    "Stop a played cutscene in the paired game, or every played one (the game's cinematic.stop). The script ends where it stands: the camera and letterbox are left as it set them (note says so)",
    r#"{"name?":"string"}"#,
    r#"{"stopped":"[string]","note":"string"}"#,
    "{}",
);

const SCRUB: MethodDef = def(
    m::CINEMATIC_SCRUB,
    "Put the playhead at a tick of a cutscene (held to its length) and read the camera its timeline has there: at the last camera_set's point, or on the straight line to it from the one before while its ticks run. With look_through, Studio's own game draws from that camera through the Game panel's free view (no roll); look_through false gives the view back to the player. The game is not seeked: its own play runs from the top",
    r#"{"name?":"string (default the shown one)","tick":"integer","look_through?":"boolean"}"#,
    r#"{"name":"string","tick":"integer","ticks":"integer","camera":"{position,orientation}|null","look_through":"boolean"}"#,
    r#"{"name":"intro","tick":15}"#,
);

const POINT_SET: MethodDef = def(
    m::CINEMATIC_POINT_SET,
    "Move or turn a camera point, as one undo step. The edit is the map's unsaved change (24 bytes of the point's element), and is written into the paired game's scenario when one is paired (live says how that went), so a cutscene played next uses it. A camera point has no field of view: that is the script's camera_set_field_of_view call",
    r#"{"index?":"integer","name?":"string (case-insensitive; one of index or name)","position?":"[x,y,z]","orientation?":"[yaw,pitch,roll] radians"}"#,
    r#"{"index":"integer","name":"string","position":"[x,y,z]","orientation":"[yaw,pitch,roll]","edited":"boolean","live":"{ok,message}|null"}"#,
    r#"{"name":"cam_a","position":[1.0,2.0,3.5]}"#,
);

const UNDO: MethodDef = def(
    m::CINEMATIC_UNDO,
    "Undo the last camera point edit, or with redo, redo the last undone one",
    r#"{"redo?":"boolean"}"#,
    r#"{"changed":"boolean (false: nothing to undo or redo)"}"#,
    "{}",
);

/// The Cinematics panel's provider.
pub struct Cinematics;

impl Provider for Cinematics {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, READ, PLAY, STOP, SCRUB, POINT_SET, UNDO]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::CINEMATIC_LIST => Some(list(app)),
            m::CINEMATIC_READ => Some(read(app, &P(params))),
            m::CINEMATIC_PLAY => Some(play(app, &P(params))),
            m::CINEMATIC_STOP => Some(stop(app, &P(params))),
            m::CINEMATIC_SCRUB => Some(scrub(app, &P(params))),
            m::CINEMATIC_POINT_SET => Some(point_set(app, &P(params))),
            m::CINEMATIC_UNDO => Some(undo(app, &P(params))),
            _ => None,
        }
    }
}

fn refusal(r: Refusal) -> RpcError {
    match r {
        Refusal::Params(why) => err(code::INVALID_PARAMS, why),
        Refusal::Refused(why) => err(code::REFUSED, why),
    }
}

fn open(app: &mut App) -> Result<(), RpcError> {
    app.sync_cinematics();
    if app.session.is_open() {
        Ok(())
    } else {
        Err(err(code::NO_DOCUMENT, "open a map to see its cutscenes"))
    }
}

fn row(app: &App, name: &str) -> Result<Row, RpcError> {
    match app.cinematics.rows.as_ref() {
        Some(Ok(rows)) => rows
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(name))
            .cloned()
            .ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    format!("no cutscene {name:?} (cinematic.list names them)"),
                )
            }),
        Some(Err(why)) => Err(err(code::REFUSED, why.clone())),
        None => Err(err(code::NO_DOCUMENT, "open a map to see its cutscenes")),
    }
}

fn event(e: &Event) -> Value {
    let mut v = json!({
        "tick": e.tick,
        "track": e.track.name(),
        "call": e.call,
        "args": e.args,
        "span": [e.span.0, e.span.1],
        "after_open": e.after_open,
    });
    if let Some(t) = e.ticks {
        v["ticks"] = json!(t);
    }
    v
}

fn placed(p: Option<Placed>) -> Value {
    p.map_or(
        Value::Null,
        |p| json!({"position": p.position, "orientation": p.orientation}),
    )
}

fn list(app: &mut App) -> Reply {
    open(app)?;
    let tool = &app.cinematics;
    let mut out = json!({
        "cinematics": [],
        "camera_points": [],
        "flags": [],
        "titles": [],
        "selected": tool.selected,
        "point": tool.point,
        "playhead": tool.playhead,
        "look_through": tool.look_through,
    });
    match tool.rows.as_ref() {
        Some(Ok(rows)) => {
            out["cinematics"] = rows
                .iter()
                .map(|r| {
                    json!({
                        "name": r.name,
                        "kind": r.kind,
                        "ticks": r.timeline.ticks,
                        "open": r.timeline.open,
                        "events": r.timeline.events.len(),
                        "camera_points": r.timeline.camera_points(),
                        "titles": r.timeline.titles(),
                        "flags": r.flags,
                    })
                })
                .collect();
            if rows.is_empty() {
                out["note"] = json!(NONE);
            }
        }
        Some(Err(why)) => out["unavailable"] = json!(why),
        None => {}
    }
    if !tool.unread.is_empty() {
        out["unread"] = tool
            .unread
            .iter()
            .map(|(name, why)| json!({"name": name, "why": why}))
            .collect();
    }
    match tool.level.as_ref() {
        Some(Ok(level)) => {
            out["camera_points"] = level
                .points
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    json!({
                        "index": i, "name": p.name, "position": p.position,
                        "orientation": p.orientation, "edited": level.edited(i),
                    })
                })
                .collect();
            out["flags"] = level
                .flags
                .iter()
                .enumerate()
                .map(|(i, f)| json!({"index": i, "name": f.name, "position": f.position, "facing": f.facing}))
                .collect();
            out["titles"] = level
                .titles
                .iter()
                .enumerate()
                .map(|(i, t)| json!({"index": i, "name_id": t.name_id, "ticks": t.ticks()}))
                .collect();
        }
        Some(Err(why)) => {
            return Err(err(
                code::FAILED,
                format!("the cutscene blocks do not read: {why}"),
            ));
        }
        None => {}
    }
    Ok(out)
}

fn read(app: &mut App, p: &P) -> Reply {
    let name = p.str("name")?;
    open(app)?;
    let r = row(app, name)?;
    Ok(json!({
        "name": r.name,
        "kind": r.kind,
        "ticks": r.timeline.ticks,
        "open": r.timeline.open,
        "events": r.timeline.events.iter().map(event).collect::<Vec<_>>(),
    }))
}

/// Call `method` on the paired game. REFUSED without one, while it is
/// paused, when it does not list the method, and with the game's own
/// refusal.
pub(crate) fn game_call(app: &mut App, method: &str, params: Value) -> Reply {
    let (endpoint, paused) = super::preview::paired(app)?;
    if paused {
        return Err(err(
            code::REFUSED,
            "the game is paused: the call answers on its next tick (resume or step it)",
        ));
    }
    let refused = |why: String| err(code::REFUSED, why);
    let mut client = Client::connect_with_timeout(&endpoint, Some(Duration::from_secs(5)))
        .map_err(|e| refused(format!("connecting to the paired game at {endpoint}: {e}")))?;
    client
        .set_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| refused(format!("{endpoint}: {e}")))?;
    let methods = client
        .call(agent_proto::method::METHODS, Value::Null)
        .map_err(|e| refused(format!("session.methods: {e}")))?;
    if !methods
        .as_array()
        .is_some_and(|l| l.iter().any(|name| name == method))
    {
        return Err(refused(format!(
            "the paired game does not list {method} (a build before it)"
        )));
    }
    client.call(method, params).map_err(|e| match e {
        CallError::Rpc(e) => refused(format!("{method}: {}", e.message)),
        e => refused(format!("{method}: {e}")),
    })
}

/// Play cutscene `name` (one of the open map's) in the paired game.
pub(crate) fn play_on(app: &mut App, name: &str) -> Reply {
    open(app)?;
    // The name must be one of this map's: the game reads its own scripts.
    let name = row(app, name)?.name;
    let answer = game_call(app, agent_proto::cinematic::PLAY, json!({"name": name}))?;
    app.cinematics.playing = Some(name);
    Ok(answer)
}

/// Stop `name`, or every played cutscene, in the paired game.
pub(crate) fn stop_on(app: &mut App, name: Option<&str>) -> Reply {
    let params = match name {
        Some(name) => json!({"name": name}),
        None => json!({}),
    };
    let answer = game_call(app, agent_proto::cinematic::STOP, params)?;
    app.cinematics.playing = None;
    Ok(answer)
}

fn play(app: &mut App, p: &P) -> Reply {
    let name = p.str("name")?;
    play_on(app, name)
}

fn stop(app: &mut App, p: &P) -> Reply {
    let name = p.opt_str("name")?;
    stop_on(app, name)
}

fn scrub(app: &mut App, p: &P) -> Reply {
    let tick = u32::try_from(p.u64("tick")?)
        .map_err(|_| err(code::INVALID_PARAMS, "tick: past any cutscene's length"))?;
    let name = p.opt_str("name")?;
    let look = p
        .get("look_through")
        .is_some()
        .then(|| p.bool("look_through"))
        .transpose()?;
    open(app)?;
    if let Some(name) = name {
        let name = row(app, name)?.name;
        if app.cinematics.selected.as_deref() != Some(name.as_str()) {
            app.cinematic_select(&name).map_err(refusal)?;
        }
    }
    if let Some(on) = look {
        app.cinematic_look(on).map_err(refusal)?;
    }
    let camera = app.cinematic_scrub(tick).map_err(refusal)?;
    let tool = &app.cinematics;
    Ok(json!({
        "name": tool.selected,
        "tick": tool.playhead,
        "ticks": tool.row().map_or(0, |r| r.timeline.ticks),
        "camera": placed(camera),
        "look_through": tool.look_through,
    }))
}

fn point_set(app: &mut App, p: &P) -> Reply {
    let (index, name) = (p.opt_usize("index")?, p.opt_str("name")?);
    let (position, orientation) = (p.opt_vec3("position")?, p.opt_vec3("orientation")?);
    open(app)?;
    let level = match app.cinematics.level.as_ref() {
        Some(Ok(level)) => level,
        Some(Err(why)) => {
            return Err(err(
                code::FAILED,
                format!("the camera points do not read: {why}"),
            ));
        }
        None => {
            return Err(err(
                code::NO_DOCUMENT,
                "open a map to edit its camera points",
            ));
        }
    };
    let index = match (index, name) {
        (Some(i), None) => i,
        (None, Some(name)) => level.point(name).ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                format!("no camera point {name:?} (cinematic.list names them)"),
            )
        })?,
        _ => return Err(err(code::INVALID_PARAMS, "one of index or name")),
    };
    if position.is_none() && orientation.is_none() {
        return Err(err(
            code::INVALID_PARAMS,
            "position or orientation: nothing to set",
        ));
    }
    app.cinematic_point_set(index, position, orientation, false)
        .map_err(refusal)?;
    app.cinematics.game = None;
    app.cinematic_push_live(index);
    let live = match app.cinematics.game.as_ref() {
        Some(Ok(message)) => json!({"ok": true, "message": message}),
        Some(Err(message)) => json!({"ok": false, "message": message}),
        None => Value::Null,
    };
    let level = app.cinematics.level().expect("the edit went through it");
    let p = &level.points[index];
    Ok(json!({
        "index": index,
        "name": p.name,
        "position": p.position,
        "orientation": p.orientation,
        "edited": level.edited(index),
        "live": live,
    }))
}

fn undo(app: &mut App, p: &P) -> Reply {
    let redo = p.bool("redo")?;
    open(app)?;
    let changed = app.cinematic_step(redo).map_err(refusal)?;
    Ok(json!({"changed": changed}))
}
