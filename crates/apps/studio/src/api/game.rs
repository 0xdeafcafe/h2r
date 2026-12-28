//! `game.*`, the session half: the one game Studio acts on and the Game
//! panel's picture of it, for agents ([`super::Provider`], registered in
//! [`super::seams`]).
//!
//! The picture is `render.picture` read through the ring (`play::picture`).
//! `game.status` and `game.snapshot` look at it; `game.status` answers the
//! one session (`play::session`). `game.start` and `game.stop` start and
//! end the game Studio launched (`h2 play --editor`) as a request the
//! window or `h2studio --serve` takes once a frame; `game.stop` is refused
//! for a game Studio did not start. `game.camera` places the launched
//! game's camera (`play::camera`). The link half (list, connect, play, edit,
//! control, settings) is [`super::game_link`].
//! docs/apps/studio/game-view.md, docs/apps/studio/agent-api/agent-api.md.

use std::path::PathBuf;
use std::time::Instant;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use agent_proto_render::ViewParams;

use crate::app::game_window::Placement;
use crate::play::camera::{self, Mode, Pose};
use crate::play::launch;
use crate::play::mode::Mode as StartMode;
use crate::play::pair::Request;
use crate::play::picture::State;
use crate::play::start::Seats;

/// The game picture provider.
#[derive(Default)]
pub struct Game;

const METHODS_DEFS: [MethodDef; 9] = [
    def(
        m::GAME_STATUS,
        "The one game session: instance, origin (launched by ick, or connected), lifecycle rights, access (edit or view), endpoint, map, tick and placement, with the link's state, edit permissions and issues, the picture's state, size, rate, age, dropped frames and tick lag, and how the own game last exited with the restarts after it, and what the World draws over itself (recovery: starting, restarting, reconnecting, lost, crashed or failed). Reading it takes the newest frame. Needs the window or --serve for the link fields",
        "{}",
        r#"{"session":"{instance,origin:launched|connected,endpoint,pid,rights:{stop,replace_map,edit_at_start},access:edit|view,state,map,tick,placement}|null","state":"off|connecting|reconnecting|connected|lost","why":"string|null","socket":"string|null","map":"string|null","phase":"string|null","paused":"boolean|null","tick":"integer|null","matches":"same|different|unknown","open_map":"string|null","live_edits":"boolean","edits_blocked":"string|null","games":"integer","ask":"send|load|null","prompt":"integer|null","playtest_busy":"boolean","package":"{id,name,on (Play takes it along),in_game (the running game has it as it is),due (a reload or Play brings what it has not),building_ms,failed (why it cannot be built in)}","link":"{state,text,why,issues,unavailable?,elapsed_ms?}|null","camera":"player|free|editor","controller":"camera|game|null (who has the controller while the Free cam is over the game that is played; null: it does not go to and fro)","placement":"docked|window","launched":"{state,map?,socket?,editor?,forge?,walkthrough?}","h2":"{path,skipped:[string]}|null (the h2 ick runs for jobs, and the dangling h2 links it passed over)","picture":"{state,why?,transport:surface|ring,fell_back,size,asked_fps,frames,dropped,dropped_per_s,measuring,fps,age_ms,tick,tick_lag,events,stream,input_to_frame_ms,hitches,hitch_max_ms,gap_ms}|null","level_view":"{state:off|none|starting|opening|ready|failed,why,pid,log,stage,size,frames,settled,gaps:[string],edits:{state:shown|waiting|failed,why},refused} (the open level drawn by the renderer's own process, shown until the game's picture)","play_waits":"boolean (what needs the game is kept until it is ready)","plays_as":"{as:this|xbox,runs (the game plays the original Xbox file),screen (its picture at 640 by 480)} (the World switch, game.preview)","starting":"{id,runs,why}|null (what the game is starting for, game.need)","live":"{camera:{connection:own|placing|reopening|link,sent?,superseded?,refused?,timeouts?,rtt_ms?,rtt_max_ms?,failed?},link:{waiting,answer_age_ms,reconnects,waits,given_up,picture_reopens}} (the editor camera's own connection and the link's timing: docs/apps/studio/game-view.md, Live camera and latency)","exited":"{code,signal,why,log,restarts,pid,report:{path,frames,exception}|null}|null (how ick's own game last ended when ick did not end it)","restarts":"integer (times in a row the game at rest was started again on its own)","recovery":"{state:none|building|starting|retrying|restarting|reconnecting|waiting|lost|crashed|failed|load_failed|stopped,...} (what the World draws over itself: building {package,level,elapsed_ms}; starting {level,step,steps,elapsed_ms,slow,load}; retrying {why,elapsed_ms,slow}; restarting {why,restarts,max_restarts,backoff_ms,due_in_ms}; reconnecting {why,elapsed_ms,gives_up_in_ms}; waiting {why,elapsed_ms,load}; lost, failed and load_failed {why}; stopped {}; crashed {why,code,signal,restarts,max_restarts,gave_up,log,tail,report})","world":"{phase:idle|starting|stalled|waiting_for_map|live|reconnecting|lost|exited|load_failed|retry_due|stopped,drawn_by:ick|game (whose picture the World shows),camera_age_ms:number|null (how old the camera of the picture is; 0 when ick draws it),level_frame_ms:number|null (how long drawing the level held the last frame),map,attempt,host,reason,stopped,run:{id,host,pid,build,map,log,attempt}|null,first_failure:{run,why,tail,log}|null} (the World as separate facts of process, link and picture: a dropped link is reconnecting, never exited; a deliberate stop stays stopped; the first failure and its log tail are kept across retries)"}"#,
        "null",
    ),
    def(
        m::GAME_POGO,
        "Inspect the paired game's Pogo rider, camera and tricks. While running, give a trick id to preview it on ick's own local rider without awarding a bounce. Use game.control to step and game.snapshot to inspect the corresponding frames.",
        r#"{"trick?":"id from tricks"}"#,
        r#"{"at":"object","active?":"boolean","riders?":"[rider]","camera?":"object","tricks?":"[string]","player?":"integer","trick?":"string","name?":"string"}"#,
        "{}",
    ),
    def(
        m::GAME_SNAPSHOT,
        "The panel's newest frame as a PNG, at the size the game published. Refused with no picture or no frame yet, and inside a Git checkout",
        r#"{"out?":"string"}"#,
        r#"{"path":"string","width":"integer","height":"integer","frame":"integer","tick":"integer|null"}"#,
        r#"{"out":"$OUT/game.png"}"#,
    ),
    def(
        m::GAME_START,
        "Start the editor's own game on the open document: h2 play --editor, no window, no menu, the session shown in the Game panel. Replaces the game this editor started before; refused while ick is connected to a game it did not start (game.disconnect first). With no params it starts in the mode the Game panel's picker holds for the document (the game's default until one is chosen). variant (a .h2variant file path), script (a built-in script's key such as siege, a game type's key such as slayer, or a .rules file path) or mode (default or firefight) start in that mode instead, and the document keeps it: give one of them, or none. forge starts the level in Forge, with the open Forge document when it is a map variant of this map, and takes none of the three. bots (1 to 15, 0 for none) seats that many bots beside the player in a System Link lobby only this Mac sees, at bot_difficulty (normal when left out); every later start keeps them until bots is given again, and a campaign map refuses them. Refused with no map open, with no h2 or disc to start, with a script or variant that does not build, and in a window-less editor with no game link. What the package in front gives the level (the one last saved to, else the one saves go to) is built in first, which takes seconds the first time (game.status' package); package false starts without it from here on, true with it again. The game is up once game.status says launched.state running",
        r#"{"variant?":"path of a .h2variant file","script?":"script key, game type key or .rules path","mode?":"default|firefight","forge?":"boolean","bots?":"integer, 0 to 15","bot_difficulty?":"easy|normal|heroic|legendary|mixed","walkthrough?":"boolean","package?":"boolean, kept for the level"}"#,
        r#"{"requested":"boolean","package?":"string, the one that goes in"}"#,
        r#"{"script":"siege"}"#,
    ),
    def(
        m::GAME_STOP,
        "Stop the game this editor launched. Refused when this editor started none: a connected game is left running (game.disconnect)",
        "{}",
        r#"{"requested":"boolean"}"#,
        "null",
    ),
    def(
        m::GAME_DEBUG_DROP_LINK,
        "A fault for gate tests: end the link to the connected game as if its socket broke, leaving the game running. ick reconnects on its own; game.status shows world.phase reconnecting and then live (or lost when the game is gone). Refused with no connected link. Needs the window or --serve",
        "{}",
        r#"{"requested":"boolean"}"#,
        "null",
    ),
    def(
        m::GAME_CAMERA,
        "The launched game's camera in the Game panel: player (the game's own first-person view, render.view reset), free (a private world view placed once, at the viewport's eye or at eye with yaw and pitch, then left) or editor (the free view driven by the viewport's eye, sent when it changes, at most once a frame). Refused while the session is not a game ick launched",
        r#"{"mode":"player|free|editor","eye?":"[x, y, z], free only","yaw?":"radians","pitch?":"radians"}"#,
        r#"{"mode":"player|free|editor"}"#,
        r#"{"mode":"player"}"#,
    ),
    def(
        m::GAME_PLACEMENT,
        "Where the Game panel's picture shows: docked in the level's surface, or popped out into ick's Game window (its own OS window: the picture, Snap back, camera, pause and Take control). The window does the move at its next frame and game.status's placement reports it; the session, camera, pause, picture subscription and input capture stay as they are. Closing the window snaps back. Refused in a window-less editor (h2studio --serve), which has no window to pop out into",
        r#"{"to":"docked|window"}"#,
        r#"{"placement":"docked|window","requested":"docked|window"}"#,
        r#"{"to":"window"}"#,
    ),
    def(
        m::GAME_WAIT_FRAME,
        "With level true wait for the open scenario past its loading frames. Wait for the game picture's first frame, or with after_frames (frames of an earlier answer) for a frame taken after that many; with min_tick, one the game drew at that tick or later. From the socket the call is held and answered between frames (each settle shows and polls the picture), so the window and --serve stay live; a direct call answers at once. ready is false when timeout_ms (at most 120000) passes first. frames counts the frames taken from this picture: a new picture (a new session, a reopened picture) counts from 0 again",
        r#"{"timeout_ms":"integer, at most 120000","after_frames?":"integer (exclusive)","min_tick?":"integer","level?":"boolean"}"#,
        r#"{"ready":"boolean","frames":"integer","frame":"integer|null, game.snapshot frame number","present":"integer|null, game present count","tick":"integer|null","state":"none|connecting|open|stalled|closed|failed","elapsed_ms":"integer"}"#,
        r#"{"timeout_ms":0}"#,
    ),
];

impl Provider for Game {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS_DEFS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::GAME_STATUS => Some(Ok(status(app))),
            m::GAME_POGO => Some(pogo(app, &P(params))),
            m::GAME_SNAPSHOT => Some(snapshot(app, &P(params))),
            m::GAME_START => Some(super::game_link::with_or_without(app, &P(params), |app| start(app, &P(params)))),
            m::GAME_STOP => Some(stop(app)),
            m::GAME_DEBUG_DROP_LINK => Some(drop_link(app)),
            m::GAME_CAMERA => Some(camera(app, &P(params))),
            m::GAME_PLACEMENT => Some(placement(app, &P(params))),
            m::GAME_WAIT_FRAME => Some(super::game_wait::ask(&P(params)).map(|ask| ask.answer(app, std::time::Duration::ZERO))),
            _ => None,
        }
    }
}

/// `game.start`: in Forge with `forge`; else with a mode asked for, the
/// variant it makes is the request's, and the document keeps the mode
/// (`play::mode`); with none, the request starts the mode the document holds.
/// `bots` sets the bots it and every later start seat (`play::start`).
fn start(app: &mut App, p: &P) -> Reply {
    app.pairing.resolver.may_launch().map_err(|why| err(code::REFUSED, why.to_string()))?;
    let seats = Seats::from_params(p.opt_u64("bots")?, p.opt_str("bot_difficulty")?)
        .map_err(|why| err(code::INVALID_PARAMS, why))?;
    let in_a_mode = ["variant", "script", "mode"].into_iter().any(|name| p.has(name));
    if p.bool("walkthrough")? {
        if p.bool("forge")? || in_a_mode || seats != Seats::Kept {
            return Err(err(code::INVALID_PARAMS, "walkthrough is a campaign preset and takes no variant, bots or Forge options"));
        }
        if !crate::play::Play::walkthrough_available(app) {
            return Err(err(code::REFUSED, "Open a Halo 2 campaign scenario to start a walkthrough"));
        }
        return super::game_link::enqueue(app, Request::StartWalkthrough);
    }
    if seats.any() && super::game_link::level_kind(app) == Some(map::CacheType::Campaign) {
        return Err(err(code::REFUSED, "bots play multiplayer maps: the open map is a campaign level"));
    }
    if p.bool("forge")? {
        if in_a_mode {
            return Err(err(code::INVALID_PARAMS, "forge starts a Forge session, which takes no variant, script or mode"));
        }
        return enqueue_seated(app, Request::StartOwnForge, seats);
    }
    let asked = StartMode::from_params(p.opt_str("variant")?, p.opt_str("script")?, p.opt_str("mode")?)
        .map_err(|why| err(code::INVALID_PARAMS, why))?;
    let Some(mode) = asked else {
        return enqueue_seated(app, Request::StartOwn, seats);
    };
    let request = match mode.variant_text().map_err(|why| err(code::REFUSED, why))? {
        Some(text) => Request::StartOwnVariant(text),
        None => Request::StartOwn,
    };
    let document = app.session.map_name().map(str::to_owned);
    let reply = enqueue_seated(app, request, seats)?;
    if let Some(document) = document {
        app.pairing.modes.set(&document, mode);
    }
    Ok(reply)
}

/// Queues `start` with its bots chosen just before it. A refused start
/// leaves the choice as it was.
fn enqueue_seated(app: &mut App, start: Request, seats: Seats) -> Reply {
    let reply = super::game_link::enqueue(app, start)?;
    if let Seats::Set(bots) = seats {
        let at = app.pairing.requests.len() - 1;
        app.pairing.requests.insert(at, Request::Bots(bots));
    }
    Ok(reply)
}

/// `game.debug.drop_link`: the link breaks, the game runs on
/// (`Play::drop_link`, taken once a frame).
fn drop_link(app: &mut App) -> Reply {
    let connected = app.pairing.published.as_ref().is_some_and(|v| v["state"] == "connected");
    if !connected {
        return Err(err(code::REFUSED, "no connected game link to drop"));
    }
    app.pairing.run.drop_link = true;
    Ok(json!({ "requested": true }))
}

/// `game.stop`: ends the game Studio launched; a connected game is not
/// Studio's to stop.
fn stop(app: &mut App) -> Reply {
    // A child can fail before its agent socket establishes a session. The
    // window still owns that process and publishes can_stop from its handle.
    // An established foreign session retains its independent lifecycle guard.
    if app.pairing.resolver.current().is_some() {
        app.pairing.resolver.may_stop().map_err(|why| err(code::REFUSED, why))?;
    }
    super::game_link::enqueue(app, Request::EndGame)
}

/// `game.status`.
fn status(app: &mut App) -> Value {
    let now = Instant::now();
    let published = app.pairing.published.clone();
    let game_tick = published.as_ref().and_then(|p| p["tick"].as_u64());
    let picture = app.pairing.picture.as_mut().map(|picture| {
        picture.poll(now);
        let s = picture.stats(now);
        let why = match &s.state {
            State::Failed(why) => Some(why.clone()),
            _ => None,
        };
        json!({
            "state": s.state.name(),
            "why": why,
            "transport": s.transport.map(|t| t.name()),
            "fell_back": s.fell_back,
            "size": s.size,
            "asked_fps": s.asked_fps,
            "frames": s.frames,
            "dropped": s.dropped,
            "dropped_per_s": s.dropped_per_s,
            "measuring": s.measuring,
            "fps": s.fps,
            "age_ms": s.age.map(|a| a.as_millis() as u64),
            "tick": s.tick,
            // Ticks the game had run past the newest frame at its last poll.
            "tick_lag": game_tick.zip(s.tick).map(|(game, frame)| game.saturating_sub(frame)),
            "events": s.events,
            "stream": picture.stream(),
            // The newest camera or input send to the first frame drawn
            // after it (`play::picture`, docs/apps/studio/game-view.md,
            // "Live camera and latency").
            "input_to_frame_ms": s.input_to_photon_ms,
            "hitches": s.hitches,
            "hitch_max_ms": s.hitch_max_ms,
            "gap_ms": s.gap_ms,
        })
    });
    let mut out = super::game_link::link_status(app).unwrap_or_else(|_| json!({"session": null}));
    out["camera"] = json!(app.pairing.view.mode().name());
    out["controller"] = json!(crate::pads::shared(app).map(|game| if game { "game" } else { "camera" }));
    out["placement"] = json!(app.game_window.placement().name());
    out["launched"] = launched(app);
    out["h2"] = match launch::locate_h2_from(None, std::env::current_exe().ok().as_deref()) {
        Some(f) => json!({"path": f.path, "skipped": f.skipped}),
        None => Value::Null,
    };
    out["picture"] = json!(picture);
    out["level_view"] = app.pairing.level_view.json(app.session.world_rev());
    out["plays_as"] = json!({"as": app.plays_as().id(), "runs": app.xbox_plays(), "screen": app.xbox_screen()});
    out["play_waits"] = json!(app.pairing.play_due.is_some());
    out["starting"] = json!(crate::play::need::waiting(app).map(crate::play::need::Need::json));
    out["live"] = live(app, now);
    out["exited"] = app.pairing.exited.as_ref().map_or(Value::Null, |e| e.json(app.pairing.restarts));
    out["restarts"] = json!(app.pairing.restarts);
    out["recovery"] = app.pairing.recovery.json();
    out["world"] = crate::play::recovery::world_json(
        app.pairing.phase,
        &app.pairing.recovery,
        &app.pairing.run,
        app.session.map_name(),
    );
    out["world"]["busy"] = app.pairing.busy.as_ref().map_or(Value::Null, crate::play::recovery::Busy::json);
    let view = &app.pairing.level_view;
    let game = !view.has_world();
    out["world"]["drawn_by"] = json!(if game { "game" } else { "ick" });
    // ick draws each frame from the camera it shows it with. The game's is as
    // old as what it was last sent: input_to_frame_ms.
    out["world"]["camera_age_ms"] = if game {
        app.pairing.picture.as_ref().map_or(Value::Null, |p| json!(p.stats(now).input_to_photon_ms))
    } else if view.is_here() {
        json!(0)
    } else {
        view.picture().map_or(Value::Null, |p| json!(p.stats(now).input_to_photon_ms))
    };
    out["world"]["level_frame_ms"] = json!(view.drawn_ms());
    out
}

/// `game.status`' `live`: the editor camera's own connection and the link's
/// answers, reconnects and waits (`play::camera_link`, `play::link_watch`).
fn live(app: &App, now: Instant) -> Value {
    let l = &app.pairing.live_link;
    json!({
        "camera": app.pairing.live_camera.json(),
        "link": {
            "waiting": app.pairing.link.as_deref().is_some_and(|v| v.state.name() == "waiting"),
            "answer_age_ms": l.answered.map(|t| now.saturating_duration_since(t).as_millis() as u64),
            "reconnects": l.reconnects,
            "waits": l.waits,
            "given_up": l.given_up,
            "picture_reopens": l.picture_reopens,
        },
    })
}

/// `game.placement`: pop the picture out into the Game window or snap it
/// back to the dock. The window does it at its next frame
/// (`app::game_window`).
fn placement(app: &mut App, p: &P) -> Reply {
    let to = Placement::parse(p.str("to")?)
        .ok_or_else(|| err(code::INVALID_PARAMS, "to is docked or window"))?;
    app.game_window.request(to).map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({"placement": app.game_window.placement().name(), "requested": to.name()}))
}

/// `status`'s `launched`: the game this editor started.
fn launched(app: &App) -> Value {
    match app.pairing.link.as_deref().and_then(|l| l.own.as_ref()) {
        None => json!({"state": "none"}),
        Some(o) => json!({
            "state": if o.running { "running" } else { "starting" },
            "map": o.level,
            "socket": o.socket,
            "editor": o.editor,
            "forge": o.forge,
            "walkthrough": app.pairing.walkthrough,
        }),
    }
}

/// `game.camera`: the choice is read at once; the window sends it to the
/// game at its next frame (`play::camera`).
fn camera(app: &mut App, p: &P) -> Reply {
    let mode = Mode::parse(p.str("mode")?)
        .ok_or_else(|| err(code::INVALID_PARAMS, "mode is player, free or editor"))?;
    let eye = p.opt_vec3("eye")?;
    let (yaw, pitch) = (p.opt_f32("yaw")?, p.opt_f32("pitch")?);
    if (eye.is_some() || yaw.is_some() || pitch.is_some()) && mode != Mode::Free {
        return Err(err(code::INVALID_PARAMS, "eye, yaw and pitch place a free view only"));
    }
    if pitch.is_some_and(|v| v.abs() > ViewParams::PITCH_LIMIT) {
        return Err(err(
            code::INVALID_PARAMS,
            format!("pitch must be within -{0}..={0} radians", ViewParams::PITCH_LIMIT),
        ));
    }
    if app.pairing.link.as_deref().is_none_or(|l| l.own.is_none()) {
        return Err(err(
            code::REFUSED,
            "the session is not a game ick launched: game.start starts one",
        ));
    }
    let place = eye.map(|eye| {
        let seen = Pose::of(app.session.camera(), camera::picture_aspect(app));
        Pose {
            eye,
            yaw: yaw.or(seen.map(|s| s.yaw)).unwrap_or(0.0),
            pitch: pitch.or(seen.map(|s| s.pitch)).unwrap_or(0.0),
            fov: seen.map_or(camera::DEFAULT_FOV, |s| s.fov),
        }
    });
    app.pairing.view.choose(mode, place);
    Ok(json!({"mode": mode.name()}))
}

/// The procedural rider is composed in the live frame. A sampled
/// animation graph alone cannot show the pose, pegs and chase camera.
fn pogo(app: &mut App, p: &P) -> Reply {
    let trick = p.opt_str("trick")?;
    let (endpoint, paused) = super::preview::paired(app)?;
    let (method, params) = if let Some(trick) = trick {
        if !app.pairing.resolver.current().is_some_and(|s|
            s.origin == crate::play::session::Origin::Launched && s.endpoint == endpoint
        ) {
            return Err(err(code::REFUSED, "preview tricks only in a game ick started"));
        }
        if paused {
            return Err(err(code::REFUSED, "resume the game before previewing a trick"));
        }
        (agent_proto::pogo::TEST, json!({"trick": trick}))
    } else {
        (agent_proto::pogo::STATE, Value::Null)
    };
    super::cinematics::call_at_boundary(&endpoint, method, params)
}

/// `game.snapshot`.
pub(super) fn snapshot(app: &mut App, p: &P) -> Reply {
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => studio_proto::output_dir()
            .join("game")
            .join(format!("{}.png", app.pairing.published.as_ref().and_then(|s| s["map"].as_str()).unwrap_or("game"))),
    };
    super::docs::outside_git(&out)?;
    let picture = app.pairing.picture.as_mut().ok_or_else(|| {
        err(
            code::REFUSED,
            "no picture: start or connect a game (game.start, game.connect) that offers render.picture",
        )
    })?;
    let now = Instant::now();
    let state = picture.state(now);
    let frame = picture.snapshot(now).ok_or_else(|| {
        err(
            code::REFUSED,
            match &state {
                State::Failed(why) => format!("the game's picture failed: {why}"),
                State::Closed => "the game closed its picture".to_owned(),
                _ => "the game has published no frame yet; ask again".to_owned(),
            },
        )
    })?;
    crate::headless::write_png(&out, &frame.rgba, frame.width, frame.height)
        .map_err(|e| err(code::FAILED, format!("{e:#}")))?;
    Ok(json!({
        "path": out.display().to_string(),
        "width": frame.width,
        "height": frame.height,
        "frame": frame.number,
        "tick": frame.tick,
    }))
}
