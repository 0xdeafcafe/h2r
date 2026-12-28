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
use crate::app::cinematics::seek;
use crate::app::cinematics::set_piece::SetPiece;
use crate::app::cinematics::set_piece::edit::CutStyle;
use crate::app::cinematics::timeline::{self, Target};
use crate::app::cinematics::{Landed, MENU_SCRIPT, NONE, Placed, Refusal, Row};

const LIST: MethodDef = def(
    m::CINEMATIC_LIST,
    "The open map's cutscenes (the scripts whose own source takes the camera or frames a cinematic), each with its length in ticks, how many waits and branches could not be timed, and the camera points, titles and cutscene flags it names; and the map's camera points (as edited), cutscene flags and titles. Without the scripts (no executable) the cutscenes are absent and unavailable says why; the points still read",
    "{}",
    r#"{"cinematics":"[{name,kind,ticks,open,events,camera_points,titles,flags}]","unavailable?":"string","unread?":"[{name,why}]","camera_points":"[{index,name,position,orientation:[yaw,pitch,roll],edited}]","flags":"[{index,name,position,facing}]","titles":"[{index,name_id,ticks}]","selected":"string|null","point":"integer|null","playhead":"integer","look_through":"boolean","note?":"string","authored":"[{name,title,ticks,saved,package}] (package cinematics, listed with the cutscenes too)","authored_issue?":"string"}"#,
    "{}",
);

const READ: MethodDef = def(
    m::CINEMATIC_READ,
    "One cutscene's timeline: each camera, title, fade, recording, control, script and wait call with the tick its sleeps place it at (30 a second), the ticks its effect takes when an argument or the map says (a camera animation's frame count), and its byte span in the script's source (script.source). A sleep is counted when it is a number, a global no script sets, or (camera_time) (what is left of the camera's last move) and sums of those. after_open marks a call an untimed wait or a branch precedes: its tick is a lower bound",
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
    "Put the playhead at a tick of a cutscene (held to its length) and read the camera its timeline has there: at the last camera_set's point, or on the straight line to it from the one before while its ticks run. With look_through, ick's own game draws from that camera through the Game panel's free view (no roll); look_through false gives the view back to the player. Without in_game the game is not seeked. With in_game true the cutscene is also scrubbed in ick's own held game, which runs it unpaced and holds at the tick (the first seek takes a snapshot of the game as it is, and Stop puts it back): exactly one of tick (seek: forward goes on, back loads the nearest checkpoint before it, and a run past 150 ticks leaves checkpoints), pause (true holds, false runs in real time), step (ticks, 1 to 600, a held game runs and holds) or restore (the game back as before the first seek). With a tick, game_camera true also reads the camera the game then draws (render.view.current: eye, yaw, pitch, fov) and how far it is off the timeline's camera at the playhead (off: distance in world units, yaw and pitch in degrees; null where the timeline has no camera there), or error. REFUSED without ick's own game, while it plays (Stop it), while it is paused, or in a co-op session",
    r#"{"name?":"string (default the shown one)","tick?":"integer","look_through?":"boolean","in_game?":"boolean","pause?":"boolean","step?":"integer","restore?":"boolean","game_camera?":"boolean (with in_game and tick)"}"#,
    r#"{"name":"string","tick":"integer","ticks":"integer","camera":"{position,orientation}|null","look_through":"boolean","game?":"{name,tick,held,loaded?,ran,saved,skipped,checkpoints,restored,ended}","game_camera?":"{eye,yaw,pitch,fov,off:{distance,yaw,pitch}|null}|{error}"}"#,
    r#"{"name":"intro","tick":15}"#,
);

const POINT_SET: MethodDef = def(
    m::CINEMATIC_POINT_SET,
    "Move or turn a camera point, as one undo step. The edit is the map's unsaved change (24 bytes of the point's element), and is written into the paired game's scenario when one is paired (live says how that went), so a cutscene played next uses it. A camera point has no field of view: that is the script's camera_set_field_of_view call. With cinematic, or while a package cinematic is shown, it moves that cinematic's own point instead (one undo step of its document, answered as cinematic.point.add is)",
    r#"{"index?":"integer","name?":"string (case-insensitive; one of index or name)","position?":"[x,y,z]","orientation?":"[yaw,pitch,roll] radians","cinematic?":"string (a package cinematic)"}"#,
    r#"{"index":"integer","name":"string","position":"[x,y,z]","orientation":"[yaw,pitch,roll]","edited":"boolean","live":"{ok,message}|null"}"#,
    r#"{"name":"cam_a","position":[1.0,2.0,3.5]}"#,
);

const UNDO: MethodDef = def(
    m::CINEMATIC_UNDO,
    "Undo the last camera point edit, or with redo, redo the last undone one. While a package cinematic is shown, its document's last edit",
    r#"{"redo?":"boolean"}"#,
    r#"{"changed":"boolean (false: nothing to undo or redo)"}"#,
    "{}",
);

const CINE_READ: MethodDef = def(
    m::CINE_READ,
    "One cutscene as a set piece, read from its source as it is now (a pending edit's, else the map's): its shots (each camera_set or camera animation to the next, or to the animation's end, with the camera points, travel ticks, the literal sleep that sets its length, and open when an untimed wait or a branch makes a tick a lower bound), its actors (the objects, units and squads its recording, animation, teleport, create and ai_place calls name, each cue with its tick and what it plays, an animation's frame count or a recording's own length, and where it stands at `tick`: pose is always schematic, at its last teleport's cutscene flag or its placement, since a recording holds control input and not positions), its lines (sounds, dialogue lines and titles) and every call with its tick, track and length (ticks; a counted sleep of an expression is on track sleep). Each shot has its cut style (cut: no travel; ease: the travel ends inside the shot; travel: still moving when the next starts; other). tracks is the timeline the panel draws: Camera, one track an actor, Dialogue, Sound, Points (camera points, cutscene flags) and Calls, each item with its ticks, label, the call as written, whether a drag moves it, and what a pick focuses. studio is the panel's state: the actor possessed in the paired game, the take recording, whether ick's own play runs, follow, the pinned props and the view. pending is a shot edit the map's scripts did not compile, with why. authored is a package cinematic's document (cine.new makes one): its title, source path, package, whether it is saved, its points, flags, titles and shots",
    r#"{"name?":"string (default the shown one)","tick?":"integer (default the playhead)"}"#,
    r#"{"name":"string","kind":"string","ticks":"integer","open":"integer","tick":"integer","shots":"[{index,call,start,ticks,points,travel?,span,open,sleep?:{tick,ticks,span}}]","actors":"[{name,kind,named,start,end,cues:[{tick,call,source?,ticks?,after_open}],pose:schematic,at:flag|placement|null,position:[x,y,z]|null,recording?:{name,ticks,channels:[{name,kind:curve|flag|slot,keys:[{tick,value,interp}]}]}|{name,problem}}]","lines":"[{tick,call,sound?,text?,span,after_open}]","calls":"[{tick,track,call,args,ticks?,span,after_open,top}]","tracks":"[{kind,name,actor?:{kind,possessable},items:[{start,end,label,detail,what,open,span?,movable,target}]}]","studio":"{possessed,take,playing,follow,props,view}","pending?":"{why,source}","authored?":"{name,title,map,source,package,saved,ticks,points,flags,titles,shots}"}"#,
    r#"{"name":"intro"}"#,
);

const CINE_SET: MethodDef = def(
    m::CINE_SET,
    "Edit a cutscene's set piece, one undo step each. shot with ticks retimes a shot by rewriting the literal (sleep N) that sets its length (INVALID_PARAMS for a shot no sleep on the script's own sequence times). add_shot inserts (camera_set point travel)(sleep ticks) after shot `after`; the point must be one the map has (a new camera point grows the block, which ick does not write). Both are source edits compiled into the map's scripts as script.compile does (landed compiled, unsaved); where the scripts do not compile here the edit is held as the cutscene's pending source (landed pending, with why) and the timeline shows it. point moves or turns a camera key as cinematic.point.set does. undo takes back the last shot edit. travel gives a shot's camera_set its travel ticks; style rewrites it to a cut style (cut 0, ease half the shot or less, travel the shot or more); move puts the call at span (a statement on the script's own sequence) at another tick, splitting or merging the sleeps around it so every other tick stays: all three are source edits as shot is. possess has the paired game's player drive the named actor's unit (the game's unit.possess); release gives the player back; record start captures the possessed unit's control from the playhead and record stop saves it as a recording (the actor's retaken one, or one no script plays, renamed <actor>_take) and cues (recording_play actor take) at its tick. preview plays the shown cutscene in ick (true) or stops it; follow has the Scene viewport look through the playhead's camera. menu opens mainmenu.map and shows its flythrough (REFUSED where the map list has no mainmenu). prop pins a placement (block, index) as a track, or with on false unpins it. recording replaces one channel's keys of a recording of the map (name, channel, keys [{tick, value, interp?: step|linear|smooth}]; channels are throttle_x, throttle_y, facing/aiming/looking _yaw and _pitch in degrees, flag_0 to flag_31 as 0 or 1, weapon, second_weapon): the stream is encoded again from every channel and written as a take is, one undo step of the Recordings tool (REFUSED where the block would grow and growth is off; an event the encoder does not write, such as the animation state, is not kept); it needs no cutscene and answers with the recording's channels. One edit a call. On a package cinematic, shot, add_shot, travel and style edit its document (landed document, one undo step of it) and move is REFUSED. Answers with the set piece as cine.read reads it",
    r#"{"name?":"string (default the shown one)","shot?":"integer","ticks?":"integer","add_shot?":"{after,point,ticks,travel?}","point?":"{name,position?,orientation?}","undo?":"boolean","travel?":"{shot,ticks}","style?":"{shot,style:cut|ease|travel}","move?":"{span:[start,end],tick}","possess?":"string (an actor's name)","release?":"boolean","record?":"start|stop","preview?":"boolean","follow?":"boolean","menu?":"boolean","prop?":"{block,index,on?}","recording?":"{name,channel,keys}"}"#,
    r#"{"landed":"compiled|pending|document|point|undo|possess|release|record|preview|follow|menu|prop|recording","recording?":"{name,ticks,index,channels}","why?":"string","changed?":"boolean","game?":"the game's answer","take?":"{actor,recording,index,ticks,tick,samples,reused?,stopped?,cue}","piece?":"cine.read's answer (not for recording)"}"#,
    r#"{"name":"intro","shot":0,"ticks":45}"#,
);

/// The Cinematics panel's provider.
pub struct Cinematics;

impl Provider for Cinematics {
    fn methods(&self) -> Vec<MethodDef> {
        let mut all = vec![LIST, READ, PLAY, STOP, SCRUB, POINT_SET, UNDO, CINE_READ, CINE_SET];
        all.extend(super::cinematic_authored::METHODS);
        all.extend(super::cinematic_marks::METHODS);
        all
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
            m::CINE_READ => Some(cine_read(app, &P(params))),
            m::CINE_SET => Some(cine_set(app, &P(params))),
            _ => super::cinematic_marks::call(app, method, params).or_else(|| super::cinematic_authored::call(app, method, params)),
        }
    }
}

pub(crate) fn refusal(r: Refusal) -> RpcError {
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
    if let Some(why) = &tool.scripts_why {
        out["unavailable"] = json!(why);
    }
    out["authored"] = tool
        .authored
        .docs
        .iter()
        .map(|d| {
            let package = tool.authored.homes.get(&d.script.to_ascii_lowercase());
            json!({"name": d.script, "title": d.title, "ticks": d.ticks(), "saved": !tool.authored.unsaved(d), "package": package})
        })
        .collect();
    if let Some(why) = &tool.authored.issue {
        out["authored_issue"] = json!(why);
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
    call_at_boundary(&endpoint, method, params)
}

/// Game methods that can answer at a paused boundary also use this
/// connection, without the cinematic playback gate.
pub(super) fn call_at_boundary(endpoint: &agent_proto::Endpoint, method: &str, params: Value) -> Reply {
    let refused = |why: String| err(code::REFUSED, why);
    let mut client = Client::connect_with_timeout(endpoint, Some(Duration::from_secs(5)))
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

/// Play cutscene `name` (one of the open map's) in the paired game. A
/// game held at rest, or held by a scrub, would never advance the script:
/// a scrub is put back first (Play restarts the scene from its top), and a
/// held simulation runs for the cutscene until Stop holds it again.
pub(crate) fn play_on(app: &mut App, name: &str) -> Reply {
    open(app)?;
    // The name must be one of this map's: the game reads its own scripts.
    let name = row(app, name)?.name;
    // Seeks asked before this are stale; the one running ends.
    app.cinematic_seek_invalidate();
    if app.cinematics.scrubbing {
        app.cinematic_seek_call(seek::Op::Restore)
            .map_err(|why| err(code::REFUSED, format!("the game was not put back before playing (the start is kept, try again): {why}")))?;
    }
    // Whether the game is held. A read that fails is not "running": the
    // stance the pairing published decides, so a held game is never left
    // held because one read did not answer.
    let held = match game_call(app, crate::play::SIM_MOUNT, json!({})) {
        Ok(v) => v["mounted"] == json!(false),
        Err(_) => app.pairing.held || app.pairing.published.as_ref().is_some_and(|p| p["stance"] == "edit"),
    };
    // The scene's BSP, which the script that calls it switches to first
    // (app::cinematics::bsp): stored before the play, taken by the same
    // ticks that run the scene.
    if let Some(bsp) = app.cinematic_game_bsp() {
        game_call(app, agent_proto::sim::method::BSP_SWITCH, json!({"bsp": bsp, "queue": true})).map_err(|e| {
            err(code::REFUSED, format!("the scene plays in BSP {bsp} and the game did not switch to it, so it was not played: {}", e.message))
        })?;
    }
    let answer = game_call(app, agent_proto::cinematic::PLAY, json!({"name": name}))?;
    app.cinematics.playing = Some(name);
    if held {
        // Through the seek thread when the playhead may drive the game,
        // else the game's own call: either lets the simulation run.
        let released = match app.cinematic_seek_gate() {
            Ok(_) => app.cinematic_seek_call(seek::Op::Pause(false)).map(drop),
            Err(_) => game_call(app, agent_proto::cinematic::PAUSE, json!({"on": false})).map(drop).map_err(|e| e.message),
        };
        released.map_err(|why| {
            err(code::REFUSED, format!("the cutscene was sent, but the game stayed held, so it does not run (Stop the scene and Play in game again): {why}"))
        })?;
        app.cinematics.play_released = true;
    }
    Ok(answer)
}

/// What a stop says after a scrub: the game is as before the first seek.
const RESTORED_NOTE: &str = "the game is back as it was before the first seek: camera, letterbox and objects";

/// Stop `name`, or every played cutscene, in the paired game.
pub(crate) fn stop_on(app: &mut App, name: Option<&str>) -> Reply {
    // A cutscene scrubbed in the game is put back from the snapshot taken
    // before the first seek: its camera, letterbox and objects. A start
    // that will not load is an error and is kept, so a second stop retries.
    if app.cinematics.scrubbing {
        app.cinematic_seek_invalidate();
        match app.cinematic_seek_call(seek::Op::Restore) {
            Ok(report) if report.restored => {
                app.cinematics.playing = None;
                return Ok(json!({
                    "stopped": report.name.into_iter().collect::<Vec<_>>(),
                    "note": RESTORED_NOTE,
                    "restored": true,
                }));
            }
            // No start was taken, or the map changed under it: nothing to
            // put back, the ordinary stop follows.
            Ok(_) => {}
            Err(why) => {
                app.cinematics.game = Some(Err(format!("the game was not put back: {why}")));
                return Err(err(
                    code::REFUSED,
                    format!("the game was not put back; the start is kept, stop again to retry: {why}"),
                ));
            }
        }
    }
    let params = match name {
        Some(name) => json!({"name": name}),
        None => json!({}),
    };
    let answer = game_call(app, agent_proto::cinematic::STOP, params);
    // A held game that ran for the cutscene is held again, stopped or not.
    if app.cinematics.play_released && app.cinematic_seek_call(seek::Op::Pause(true)).is_ok() {
        app.cinematics.play_released = false;
    }
    let answer = answer?;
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

/// The game's report as the API words it.
fn seek_json(r: &seek::Report) -> Value {
    json!({
        "name": r.name, "tick": r.tick, "held": r.held, "loaded": r.loaded,
        "ran": r.ran, "saved": r.saved, "skipped": r.skipped, "checkpoints": r.checkpoints,
        "restored": r.restored, "ended": r.ended,
    })
}

/// `cinematic.scrub {in_game: true}`: one of tick, pause, step or restore,
/// run in Studio's own game.
fn scrub_in_game(app: &mut App, p: &P) -> Reply {
    let tick = p.opt_u64("tick")?;
    let pause = p
        .get("pause")
        .map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "pause is true or false")))
        .transpose()?;
    let step = p.opt_u64("step")?;
    let restore = p.bool("restore")?;
    let camera = p.bool("game_camera")?;
    let given = [tick.is_some(), pause.is_some(), step.is_some(), restore];
    if given.iter().filter(|g| **g).count() != 1 {
        return Err(err(code::INVALID_PARAMS, "in_game takes one of tick, pause, step or restore"));
    }
    if camera && tick.is_none() {
        return Err(err(code::INVALID_PARAMS, "game_camera is read after a seek: give a tick"));
    }
    // Nothing moves before the game can follow.
    app.cinematic_seek_gate().map_err(|why| err(code::REFUSED, why))?;
    let op = if let Some(n) = step {
        let n = u32::try_from(n)
            .ok()
            .filter(|n| (1..=agent_proto::cinematic::MAX_STEP).contains(n))
            .ok_or_else(|| err(code::INVALID_PARAMS, "step: 1 to 600 ticks"))?;
        seek::Op::Step(n)
    } else if let Some(on) = pause {
        seek::Op::Pause(on)
    } else if restore {
        seek::Op::Restore
    } else {
        let tick = u32::try_from(tick.unwrap_or(0))
            .map_err(|_| err(code::INVALID_PARAMS, "tick: past any cutscene's length"))?;
        let name = cine_name(app, p)?;
        if app.cinematics.selected.as_deref() != Some(name.as_str()) {
            app.cinematic_select(&name).map_err(refusal)?;
        }
        // The playhead and its camera go first, held to what is known of
        // the length. The game is asked for the requested tick whatever the
        // static estimate says: it is a lower bound when a wait could not
        // be timed, and the game refuses a run past its own limit.
        app.cinematic_scrub(tick).map_err(refusal)?;
        seek::Op::Seek { name, tick }
    };
    let asked = if let seek::Op::Seek { tick, .. } = &op { Some(*tick) } else { None };
    let report = app.cinematic_seek_call(op).map_err(|why| err(code::REFUSED, why))?;
    if let Some(tick) = asked {
        // What ran past the estimate is now known: the playhead goes there.
        app.cinematic_scrub(tick).map_err(refusal)?;
    }
    let tool = &app.cinematics;
    let mut out = json!({
        "name": tool.selected,
        "tick": tool.playhead,
        "ticks": tool.row().map_or(0, |r| r.timeline.ticks),
        "camera": placed(tool.camera()),
        "look_through": tool.look_through,
    });
    out["game"] = seek_json(&report);
    if camera {
        out["game_camera"] = game_camera(app, app.cinematics.camera());
    }
    Ok(out)
}

/// The camera the paired game draws (`render.view.current`) beside the
/// timeline's at the playhead, for `cinematic.scrub {game_camera}`. A
/// game that does not answer gives `{error}`.
fn game_camera(app: &App, at: Option<Placed>) -> Value {
    let view = super::preview::paired(app).and_then(|(endpoint, _)| {
        call_at_boundary(&endpoint, agent_proto_render::method::RENDER_VIEW_CURRENT, json!({}))
    });
    match view {
        Ok(view) => camera_off(view, at),
        Err(e) => json!({"error": e.message}),
    }
}

/// `view` (`render.view.current`'s answer) with `off`: how far it is from
/// `at`, the distance in world units and the yaw (the short way round) and
/// pitch in degrees; null without a camera at the playhead or a pose in
/// the answer.
pub(crate) fn camera_off(mut view: Value, at: Option<Placed>) -> Value {
    let eye = view["eye"].as_array().and_then(|e| {
        let v: Vec<f32> = e.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect();
        <[f32; 3]>::try_from(v).ok()
    });
    let (yaw, pitch) = (view["yaw"].as_f64(), view["pitch"].as_f64());
    view["off"] = match (at, eye, yaw, pitch) {
        (Some(at), Some(eye), Some(yaw), Some(pitch)) => {
            let distance = (0..3).map(|k| (eye[k] - at.position[k]).powi(2)).sum::<f32>().sqrt();
            let tau = std::f64::consts::TAU;
            let turn = (yaw - f64::from(at.orientation[0])).rem_euclid(tau);
            let turn = if turn > tau / 2.0 { turn - tau } else { turn };
            json!({
                "distance": distance,
                "yaw": turn.to_degrees(),
                "pitch": (pitch - f64::from(at.pose().pitch)).to_degrees(),
            })
        }
        _ => Value::Null,
    };
    view
}

fn scrub(app: &mut App, p: &P) -> Reply {
    if p.bool("in_game")? {
        open(app)?;
        return scrub_in_game(app, p);
    }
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
    open(app)?;
    if let Some(r) = super::cinematic_authored::point_set(app, p) {
        return r;
    }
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
    if let Some(r) = super::cinematic_authored::undo(app, redo) {
        return r;
    }
    let changed = app.cinematic_step(redo).map_err(refusal)?;
    Ok(json!({"changed": changed}))
}

/// The cutscene a `cine.*` call names: `name`, else the shown one.
fn cine_name(app: &mut App, p: &P) -> Result<String, RpcError> {
    let name = p.opt_str("name")?.map(str::to_owned);
    open(app)?;
    match name {
        Some(name) => Ok(row(app, &name)?.name),
        None => {
            // Without a name, the shown one (and the map's scripts must read).
            match app.cinematics.selected.clone() {
                Some(name) => Ok(name),
                None => {
                    if let Some(Err(why)) = app.cinematics.rows.as_ref() {
                        return Err(err(code::REFUSED, why.clone()));
                    }
                    Err(err(code::INVALID_PARAMS, "name: no cutscene is shown"))
                }
            }
        }
    }
}

fn sleep_json(s: &crate::app::cinematics::set_piece::Sleep) -> Value {
    json!({"tick": s.tick, "ticks": s.ticks, "span": [s.span.0, s.span.1]})
}

/// `piece` as `cine.read` answers it, with the actors where they stand at
/// `tick`.
pub(crate) fn piece_json(app: &App, piece: &SetPiece, tick: u32) -> Value {
    let flags = app.cinematics.level().map_or(&[][..], |l| l.flags.as_slice());
    let kind = match app.cinematics.rows.as_ref() {
        Some(Ok(rows)) => rows
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(&piece.name))
            .map(|r| r.kind.clone()),
        _ => None,
    };
    let shots: Vec<Value> = piece
        .shots
        .iter()
        .map(|s| {
            let mut v = json!({
                "index": s.index, "call": s.call, "start": s.start, "ticks": s.ticks,
                "points": s.points, "span": [s.span.0, s.span.1], "open": s.open,
            });
            if let Some(t) = s.travel {
                v["travel"] = json!(t);
            }
            v["style"] = json!(CutStyle::of(s).name());
            if let Some(sl) = &s.sleep {
                v["sleep"] = sleep_json(sl);
            }
            v
        })
        .collect();
    let actors: Vec<Value> = piece
        .actors
        .iter()
        .map(|a| {
            let (start, end) = a.span();
            let stand = a.stand_at(tick, flags);
            let cues: Vec<Value> = a
                .cues
                .iter()
                .map(|c| {
                    let mut v = json!({"tick": c.tick, "call": c.call, "after_open": c.after_open});
                    if let Some(s) = &c.source {
                        v["source"] = json!(s);
                    }
                    if let Some(t) = c.ticks {
                        v["ticks"] = json!(t);
                    }
                    v
                })
                .collect();
            let mut v = json!({
                "name": a.name, "kind": a.kind.name(), "named": a.named,
                "start": start, "end": end, "cues": cues,
                "pose": "schematic",
                "at": stand.map(|s| s.at),
                "position": stand.map(|s| s.position),
            });
            if let Some(r) = super::cinematic_curves::actor_recording(app, a) {
                v["recording"] = r;
            }
            v
        })
        .collect();
    let lines: Vec<Value> = piece
        .lines
        .iter()
        .map(|l| {
            let mut v = json!({
                "tick": l.tick, "call": l.call, "span": [l.span.0, l.span.1], "after_open": l.after_open,
            });
            if let Some(s) = &l.sound {
                v["sound"] = json!(s);
            }
            if let Some(t) = &l.text {
                v["text"] = json!(t);
            }
            v
        })
        .collect();
    let calls: Vec<Value> = piece
        .calls
        .iter()
        .map(|c| {
            let mut v = json!({
                "tick": c.tick, "track": c.track, "call": c.call, "args": c.args,
                "span": [c.span.0, c.span.1], "after_open": c.after_open, "top": c.top,
            });
            if let Some(t) = c.ticks {
                v["ticks"] = json!(t);
            }
            v
        })
        .collect();
    let mut out = json!({
        "name": piece.name,
        "kind": kind,
        "ticks": piece.ticks,
        "open": piece.open,
        "tick": tick,
        "shots": shots,
        "actors": actors,
        "lines": lines,
        "calls": calls,
    });
    let source = app.cinematic_source(&piece.name).ok();
    out["tracks"] = timeline::tracks(piece, flags, source.as_deref()).iter().map(track_json).collect();
    out["studio"] = studio_json(app);
    if let Some(p) = app.cinematics.pending_of(&piece.name) {
        out["pending"] = json!({"why": p.why, "source": p.source});
    }
    out
}

pub(crate) fn target_json(t: &Target) -> Value {
    match t {
        Target::Shot(i, point) => json!({"shot": i, "point": point}),
        Target::Point(n) => json!({"point": n}),
        Target::Flag(n) => json!({"flag": n}),
        Target::Actor(n) => json!({"actor": n}),
        Target::Call(span) => json!({"call": [span.0, span.1]}),
    }
}

fn track_json(t: &timeline::Track) -> Value {
    let items: Vec<Value> = t
        .items
        .iter()
        .map(|i| {
            let mut v = json!({
                "start": i.start, "end": i.end, "label": i.label, "detail": i.detail,
                "what": i.what, "open": i.open, "movable": i.movable, "target": target_json(&i.target),
            });
            if let Some(span) = i.span {
                v["span"] = json!([span.0, span.1]);
            }
            v
        })
        .collect();
    let mut v = json!({"kind": t.kind.name(), "name": t.name, "items": items});
    if let Some((kind, possessable)) = t.actor {
        v["actor"] = json!({"kind": kind, "possessable": possessable});
    }
    v
}

/// The panel's timeline state.
fn studio_json(app: &App) -> Value {
    let c = &app.cinematics;
    let props: Vec<Value> = c
        .props
        .iter()
        .map(|(block, index)| json!({"block": block.name(), "index": index}))
        .collect();
    json!({
        "possessed": c.possessed.as_ref().map(|p| json!({"actor": p.actor, "unit": p.unit, "ai": p.ai})),
        "take": c.take.as_ref().map(|t| json!({"actor": t.actor, "tick": t.tick, "recording": t.recording})),
        "playing": c.preview.is_some(),
        "follow": c.follow,
        "props": props,
        "picked": c.picked.as_ref().map(target_json),
        "view": {"sight": c.view.sight, "snap": c.view.snap, "range": c.view.range.map(|(a, z)| [a, z]), "speed": c.view.speed},
    })
}

fn cine_read(app: &mut App, p: &P) -> Reply {
    let tick = p.opt_u64("tick")?;
    let name = cine_name(app, p)?;
    let piece = app.cinematic_piece(&name).map_err(refusal)?;
    let tick = tick.map_or(app.cinematics.playhead, |t| u32::try_from(t).unwrap_or(u32::MAX));
    let mut out = piece_json(app, &piece, tick);
    let a = &app.cinematics.authored;
    if let Some(doc) = a.doc(&name) {
        out["authored"] = crate::app::cinematics::authored::doc_json(a, doc);
    }
    Ok(out)
}

fn landed(l: Landed) -> Value {
    match l {
        Landed::Compiled => json!({"landed": "compiled"}),
        Landed::Pending(why) => json!({"landed": "pending", "why": why}),
        Landed::Document => json!({"landed": "document"}),
    }
}

/// `cine.set`'s edits, one a call.
const SET_OPS: [&str; 15] = [
    "shot", "add_shot", "point", "undo", "travel", "style", "move", "possess", "release", "record", "preview",
    "follow", "menu", "prop", "recording",
];

fn cine_set(app: &mut App, p: &P) -> Reply {
    let mut asked = Vec::new();
    for k in SET_OPS {
        // undo, release and menu are asked by true; the rest by being there.
        let on = match k {
            "undo" | "release" | "menu" => p.bool(k)?,
            _ => p.has(k),
        };
        if on {
            asked.push(k);
        }
    }
    let &[op] = asked.as_slice() else {
        return Err(err(
            code::INVALID_PARAMS,
            "one of shot (with ticks), add_shot, point, undo, travel, style, move, possess, release, record, preview, follow, menu, prop or recording",
        ));
    };
    if op == "recording" {
        return super::cinematic_curves::recording_set(app, p);
    }
    if !matches!(op, "shot" | "add_shot" | "point" | "undo") {
        return cine_set_timeline(app, p, op);
    }
    let shot = p.opt_usize("shot")?;
    let ticks = p.opt_u64("ticks")?;
    let add = p.get("add_shot").cloned();
    let point = p.get("point").cloned();
    let name = cine_name(app, p)?;
    let tick32 = |k: &str, v: Option<u64>| -> Result<u32, RpcError> {
        let v = v.ok_or_else(|| err(code::INVALID_PARAMS, format!("{k} is required")))?;
        u32::try_from(v)
            .ok()
            .filter(|&t| t <= 1_000_000)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("{k}: {v} ticks is past any cutscene")))
    };
    let mut out = if let Some(shot) = shot {
        let ticks = tick32("ticks", ticks)?;
        landed(app.cinematic_retime(&name, shot, ticks).map_err(refusal)?)
    } else if let Some(add) = add {
        let a = P(&add);
        let after = a.usize("after")?;
        let point = a.str("point")?.to_owned();
        let ticks = tick32("add_shot.ticks", a.opt_u64("ticks")?)?;
        let travel = tick32("add_shot.travel", Some(a.opt_u64("travel")?.unwrap_or(0)))?;
        landed(
            app.cinematic_add_shot(&name, after, &point, ticks, travel)
                .map_err(refusal)?,
        )
    } else if let Some(point) = point {
        let a = P(&point);
        let key = a.str("name")?.to_owned();
        let (position, orientation) = (a.opt_vec3("position")?, a.opt_vec3("orientation")?);
        if position.is_none() && orientation.is_none() {
            return Err(err(code::INVALID_PARAMS, "point: position or orientation: nothing to set"));
        }
        let index = app
            .cinematics
            .level()
            .and_then(|l| l.point(&key))
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("point: no camera point {key:?}")))?;
        app.cinematic_point_set(index, position, orientation, false)
            .map_err(refusal)?;
        app.cinematic_push_live(index);
        json!({"landed": "point"})
    } else {
        let changed = app.cinematic_shot_undo().map_err(refusal)?;
        json!({"landed": "undo", "changed": changed})
    };
    let piece = app.cinematic_piece(&name).map_err(refusal)?;
    out["piece"] = piece_json(app, &piece, app.cinematics.playhead);
    Ok(out)
}

fn tick32(k: &str, v: u64) -> Result<u32, RpcError> {
    u32::try_from(v)
        .ok()
        .filter(|&t| t <= 1_000_000)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("{k}: {v} ticks is past any cutscene")))
}

/// `cine.set`'s timeline edits and the panel's verbs: travel, style,
/// move, possess, release, record, preview, follow, menu and prop.
fn cine_set_timeline(app: &mut App, p: &P, op: &str) -> Reply {
    let name = if op == "menu" {
        app.cinematic_open_menu().map_err(refusal)?;
        MENU_SCRIPT.to_owned()
    } else {
        let name = cine_name(app, p)?;
        if app.cinematics.selected.as_deref().is_none_or(|s| !s.eq_ignore_ascii_case(&name)) {
            app.cinematic_select(&name).map_err(refusal)?;
        }
        name
    };
    let mut out = match op {
        "travel" => {
            let a = P(p.get(op).unwrap_or(&Value::Null));
            let ticks = tick32("travel.ticks", a.u64("ticks")?)?;
            landed(app.cinematic_set_travel(&name, a.usize("shot")?, ticks).map_err(refusal)?)
        }
        "style" => {
            let a = P(p.get(op).unwrap_or(&Value::Null));
            let style = a.str("style")?;
            let style = CutStyle::parse(style)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("style.style: {style:?} is not cut, ease or travel")))?;
            landed(app.cinematic_set_style(&name, a.usize("shot")?, style).map_err(refusal)?)
        }
        "move" => {
            let a = P(p.get(op).unwrap_or(&Value::Null));
            let span = a
                .get("span")
                .and_then(Value::as_array)
                .filter(|s| s.len() == 2)
                .and_then(|s| Some((s[0].as_u64()? as usize, s[1].as_u64()? as usize)))
                .ok_or_else(|| err(code::INVALID_PARAMS, "move.span: [start, end] (a call's span)"))?;
            let tick = tick32("move.tick", a.u64("tick")?)?;
            landed(app.cinematic_move_call(&name, span, tick).map_err(refusal)?)
        }
        "possess" => {
            let actor = p.str("possess")?.to_owned();
            let game = app.cinematic_possess(&actor).map_err(refusal)?;
            json!({"landed": "possess", "game": game})
        }
        "release" => {
            let mut v = app.cinematic_release().map_err(refusal)?;
            v["landed"] = json!("release");
            v
        }
        "record" => match p.str("record")? {
            "start" => {
                let v = app.cinematic_record_start().map_err(refusal)?;
                json!({"landed": "record", "take": v})
            }
            "stop" => {
                let v = app.cinematic_record_stop().map_err(refusal)?;
                json!({"landed": "record", "take": v})
            }
            other => return Err(err(code::INVALID_PARAMS, format!("record: {other:?} is not start or stop"))),
        },
        "preview" => {
            let on = p.bool("preview")?;
            app.cinematic_preview(on).map_err(refusal)?;
            json!({"landed": "preview"})
        }
        "follow" => {
            app.cinematics.follow = p.bool("follow")?;
            app.cinematic_show();
            json!({"landed": "follow"})
        }
        "menu" => json!({"landed": "menu"}),
        "prop" => {
            let a = P(p.get(op).unwrap_or(&Value::Null));
            let (block, index) = (a.block()?, a.usize("index")?);
            let on = a.get("on").map_or(Ok(true), |_| a.bool("on"))?;
            app.cinematic_prop(block, index, on).map_err(refusal)?;
            json!({"landed": "prop"})
        }
        _ => return Err(err(code::INVALID_PARAMS, format!("{op}: not an edit"))),
    };
    let piece = app.cinematic_piece(&name).map_err(refusal)?;
    out["piece"] = piece_json(app, &piece, app.cinematics.playhead);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cinematic.scrub {game_camera}`: the game's drawn pose beside the
    /// timeline's, off by its distance and its turn the short way round.
    #[test]
    fn the_games_camera_is_measured_against_the_playheads() {
        let at = Placed { position: [1.0, 2.0, 3.0], orientation: [0.1, 0.2, 0.0] };
        let tau = std::f64::consts::TAU;
        let view = json!({"eye": [1.0, 2.0, 5.0], "yaw": 0.1 + tau - 0.05, "pitch": 0.2, "fov": 70.0});
        let v = camera_off(view, Some(at));
        assert_eq!(v["fov"], 70.0);
        let off = &v["off"];
        assert!((off["distance"].as_f64().unwrap() - 2.0).abs() < 1e-5, "{off}");
        assert!((off["yaw"].as_f64().unwrap() + 0.05f64.to_degrees()).abs() < 1e-3, "{off}");
        assert!(off["pitch"].as_f64().unwrap().abs() < 1e-3, "{off}");
        // No camera at the playhead (a camera animation's shot), or no pose.
        assert_eq!(camera_off(json!({"eye": [0.0, 0.0, 0.0], "yaw": 0.0, "pitch": 0.0}), None)["off"], Value::Null);
        assert_eq!(camera_off(json!({"error": "x"}), Some(at))["off"], Value::Null);
    }
}
