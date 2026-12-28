//! `game.*`, the link half: finding a game, connecting to it, playing,
//! edit access and control, for agents ([`super::Provider`], registered in
//! [`super::seams`]). Launching and the picture are [`super::game`].
//!
//! The session lives with the window ([`crate::play::Play`], resolved by
//! [`crate::play::session::Resolver`]); these methods leave requests on the
//! app's [`crate::play::pair::Bridge`] and read what the window published
//! there. The controls answer before the window acts. Read `game.status`
//! for the result. `game.list` looks for games itself and works headless.
//! docs/apps/studio/agent-api/agent-api-pairing.md, docs/apps/studio/game-view.md.

use agent_proto::discover::{self, MapMatch};
use agent_proto::{Endpoint, RpcError};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::play::{LinkView, Spawn};
use crate::play::pair::Request;

/// The game session link provider.
#[derive(Default)]
pub struct GameLink;

const fn def(
    name: &'static str,
    summary: &'static str,
    params: &'static str,
    result: &'static str,
    example: &'static str,
) -> MethodDef {
    MethodDef {
        name,
        summary,
        params,
        result,
        example,
        planned: None,
    }
}

const METHODS: &[MethodDef] = &[
    def(
        m::GAME_LIST,
        "The games running now (each one's default socket in the agents directory, and the sockets Play and h2 serve use): map, phase, whether its map is the one open here, and which one is the session. A batch playtest worker is never listed. Leftover sockets nothing answers on are removed",
        "{}",
        r#"{"open_map":"string|null","games":"[{socket,pid,map,phase,paused,tick,matches:same|different|unknown,session,note}]","dir":"string"}"#,
        "null",
    ),
    def(
        m::GAME_CONNECT,
        "Connect to a game in View mode: the socket given (a path, tcp://HOST:PORT, lab://HOST/JOB or lab://HOST/player[/PID][?act=1]), else the one game running. ick holds one session: refused while another is live (game.disconnect, or game.stop for ick's own) and for a batch playtest worker. Answers at once; poll game.status for connected. Needs the window or --serve",
        r#"{"socket?":"string"}"#,
        r#"{"requested":"string"}"#,
        r#"{"socket":"/tmp/h2-pair-example.sock"}"#,
    ),
    def(
        m::GAME_DISCONNECT,
        "End the session's link, leaving the game running (game.stop ends a game ick launched). Choose keep or restore, or open the leave prompt",
        r#"{"leave?":"keep|restore"}"#,
        r#"{"requested":"boolean"}"#,
        "null",
    ),
    def(
        m::GAME_PLAY,
        "Play the open level. mode walk is Walk here: the Spartan in the game at rest at at (default the camera's position), facing the camera, the simulation mounted; superbounce true turns the Superbounce mode on there (assist, readout, guide), false off, default as the Play bar's Superbounce switch is; Stop returns to the editor camera behind him. mode launch is Launch: a fresh start of the level as a normal game, a campaign mission from its start, any other level in variant (a game type's or script's key or a .h2variant path, superbounce for the Superbounce game type; default the last chosen, else Slayer). With no mode: F5, focus or resume the session, or start this document's game; a confirmation answers the current playtest prompt. While the level's game is still starting, Play and walk are kept and made when it is ready (step wait; game.status' play_waits). What the package in front gives the level (the one last saved to, else the one saves go to) is built in first, which takes seconds the first time (game.status' package); package false plays without it from here on, true with it again. Needs the window or --serve",
        r#"{"mode?":"walk|launch","at?":"[x,y,z] (walk)","superbounce?":"boolean (walk)","variant?":"string (launch)","confirm?":"send|cancel|load|open","prompt?":"integer","package?":"boolean, kept for the level"}"#,
        r#"{"mode?":"walk|launch","at?":"[x,y,z]|null","superbounce?":"boolean (walk)","variant?":"string|null (the mode id launched)","requested?":"boolean","step?":"launch|pair|resume|reload|ask|wait|xbox (its file is made, then played)","ask?":"send|load","prompt?":"integer","place?":"{pos,yaw,pitch}","why?":"string","answer?":"cancel|open","package?":"string, the one that goes in"}"#,
        "null",
    ),
    def(
        m::GAME_SETTINGS,
        "Read or set the sandbox ID (Map native, an installed preset or a mixed ID) and multiplayer loadout for this level in Play and Playtest. `physics` is the one game whose physics moves everything in the match (players, AI, vehicles, grenades, loose objects), `native` for the level's own. A changed setup restarts the held editor game. Stop playing before changing setup. A null loadout or slot restores game mode defaults. Also controls the playtest spawn, pause on editor focus, whether Stop keeps the game loaded for the next Play (default true), when the game starts (game_start: auto, when something needs it, gone again after minutes unused, the default, game.need lists the needs; background, at rest behind the level's picture as soon as a level opens, so Play drops in at once; play, when Play is asked for; never; live_world is its background as a switch), whether auto also gets it ready early when the machine is quiet and has room (warm_up, default true), and whether the game plays its sound (game_audio, default false; a game at rest starts again with it).",
        r#"{"sandbox?":"native|halo1|halo2|halo3|installed ID|mix:…","physics?":"native|halo1|halo2|halo3","loadout?":"{primary?,secondary?,grenades?}|null","spawn?":"auto|level|resume|camera|selection","pause_while_editing?":"boolean","keep_game_loaded?":"boolean","game_start?":"auto|background|play|never","warm_up?":"boolean","live_world?":"boolean","game_audio?":"boolean"}"#,
        r#"{"sandbox":"string","physics":"string","sandbox_sources":"[{id,label,campaign_player,multiplayer_player,axes}]","loadout":"{primary,secondary,grenades}","loadout_choices":"object","spawn":"auto|level|resume|camera|selection","pause_while_editing":"boolean","keep_game_loaded":"boolean","game_start":"auto|background|play|never","warm_up":"boolean","live_world":"boolean","game_audio":"boolean"}"#,
        r#"{"keep_game_loaded":false}"#,
    ),
    def(
        m::GAME_NEED,
        "The game when something needs it (game_start auto). With for: brings up ick's own game at rest on the open level, for that need, and answers at once; ready is true when it is there already, else read game.status until starting is null. It is not played, and goes again after minutes unused: ask again to keep it. With no params: what can need it, each with which programs it runs (picture: the renderer alone; simulation: matches with no picture; both), what it starts for now, and why it is or is not kept or made ready early",
        r#"{"for?":"play|walk|simulate|drive|fire|damage|get_in|script|values|warm_up"}"#,
        r#"{"ready?":"boolean (for)","starting":"{id,runs,why}|null","needs?":"[{id,runs,why}]","own?":"{warm_up,warm_up_why,warmed,unused_s,kept}"}"#,
        "null",
    ),
    def(
        m::GAME_COST,
        "What the open level's renderer (level-view), its game and ick itself cost: each one's memory in bytes as the system counts it, and how long each took to its first picture of the level and to its whole one. The renderer's clock starts when the level opens, the game's when its process does. A number that was not taken is null: a game nobody has looked at has no first picture. Also the machine's load, free memory and pressure, and why the game is or is not made ready early",
        "{}",
        r#"{"renderer":"{pid,memory,first_picture_ms,whole_picture_ms}","game":"{pid,memory,first_picture_ms,whole_picture_ms}","studio":"{pid,memory}","kept_levels":"integer (decoded, to open again quickly)","machine":"{cores,load,memory_total,memory_free,short_of_memory}","own":"{warm_up,warm_up_why,warmed,unused_s,kept}"}"#,
        "null",
    ),
    def(
        m::PLAY_STATE,
        "Where ick's own game is around Play: idle (none), booting (starting on the open level), playing (its picture fills the World) or warm (kept loaded and paused after Stop; the World shows ick's own render and the next Play unpauses it). A game ick did not start is always idle. Works without a window",
        "{}",
        r#"{"state":"idle|booting|playing|warm","keep_game_loaded":"boolean","paused":"boolean","figure":"{tick,unit,definition,position,forward,up,scale,animation:{graph,index,frame}|null,weapon}|null (the Spartan Stop or Pause left standing)"}"#,
        "null",
    ),
    def(
        m::GAME_EDIT,
        "Grant or release the solo edit lease on the session's game (a connected game opens read-only). REFUSED includes the current reason",
        r#"{"enabled":"boolean"}"#,
        r#"{"requested":"boolean","mode":"edit|view"}"#,
        r#"{"enabled":true}"#,
    ),
    def(
        m::GAME_GRIP,
        "The grip inspector: open a `vr-grip` file, drag its contact through the one game session (vr.grip.set; only in Edit, never equips, never flushes Pending), undo (vr.grip.reset at the stock contact), save the package file. `status` answers the inspector's state: contact, generation and what the game last answered",
        r#"{"op":"open|begin|drag|end|undo|save|status","path?":"string","contact_cm?":"[number, number, number]"}"#,
        r#"{"requested":"boolean","state?":"object, the inspector's state for status"}"#,
        r#"{"op":"status"}"#,
    ),
    def(
        m::GAME_VR,
        "Enable or disable VR on the session's one game (vr.stream.start/stop: the headset service and stereo eyes open in the running process, no restart; the first USB pairing runs adb reverse, refused by name without adb). `pose` posts a synthetic rig (vr.pose.set, optional hands), `capture` shows the eyes in the Game panel (vr.capture); `capture {view: wide}` shows one wide picture from the head's centre eye instead, a fisheye by default, with `fov_deg` (90 to 200, default 150), `projection` (fisheye|stereographic|panini|rectilinear), `size` ([width, height], default [2560, 1440]), `level` (default true) and `hud` (default false), `recordings` lists the game's saved headset recordings (vr.recordings), `replay {file}` feeds one through the game's pose path (vr.replay), `replay_stop` ends it and reads the aim error (vr.replay.stop), `check_quest` requests a read-only check of the local USB headset without a game (unavailable over lab), `status` answers the section's state including quest {state, age_s?, viewer?, standalone?, files?, last_launch?, next?, command?, error?}, `perf` the Performance view's rolling 60 s window (series per metric, stats, the newest perf block and timing, the bottleneck, the record's path; keeps sampling for 30 s, vr.editor.perf reads saved recordings)",
        r#"{"op":"enable|disable|status|check_quest|perf|pose|capture|recordings|replay|replay_stop","file?":"string, a recording's name","lan?":"boolean","yaw_deg?":"number","pitch_deg?":"number","head?":"[x, y, z] metres","hands?":"boolean","view?":"eyes|left|right|wide","fov_deg?":"number","projection?":"fisheye|stereographic|panini|rectilinear","size?":"[width, height]","level?":"boolean","hud?":"boolean"}"#,
        r#"{"requested":"boolean","state?":"object, the section's state for status"}"#,
        r#"{"op":"enable"}"#,
    ),
    def(
        m::GAME_PAUSE,
        "Pause while playing (the Play bar's Pause, F6): the own game's simulation freezes in place (no ticks, the picture held live), the Spartan stays where he stands, and the World's camera leaves his head for the free editor camera. game.resume carries on from the same tick; play.state and game.status report paused. Refused unless the game ick started is playing. Needs the window or --serve",
        "{}",
        r#"{"requested":"boolean"}"#,
        "null",
    ),
    def(
        m::GAME_RESUME,
        "Resume a game paused with game.pause: the simulation runs on from the same tick and the World shows the player's view again",
        "{}",
        r#"{"requested":"boolean"}"#,
        "null",
    ),
    def(
        m::GAME_MODE,
        "The Edit/Play switch (the Play bar's button, F6). `edit` freezes the Spartan in place (the pause path: simulation unmounted, free editor camera); `play` carries on from the same tick when he is frozen, else stands him at the camera's ground point (Walk here). `here: true` is Spartan to camera: Walk here again, replacing him. With play, free_camera runs the held level at its current tick and keeps the editor camera. It excludes here. Answers the mode asked for. game.stop still ends the game. Refused with no game of ick's at rest or playing. Needs the window or --serve",
        r#"{"mode":"edit|play","here?":"boolean","free_camera?":"boolean"}"#,
        r#"{"mode":"edit|play","requested":"boolean"}"#,
        r#"{"mode":"play"}"#,
    ),
    def(
        m::GAME_POSSESSION,
        "Get in or take over. refresh asks the running level for nearby AI units and the current body's abilities. status reads ick's answer without contacting the game. possess takes a live unit by its eight-digit hex handle: a character becomes the player's body, and the player's body sits in a vehicle (vehicle, once it does). get_in puts the player in a vehicle the level places, by its block and index: with no game running it is started for it, and the player walks there first. release gets out of the vehicle, else restores the original player, and ability uses a listed id. The other actions require Play in ick's own solo game. Wait for busy to clear and check error after each request",
        r#"{"op":"status|refresh|possess|get_in|release|ability","unit?":"string (possess)","block?":"vehicles (get_in)","index?":"integer (get_in)","id?":"string (ability)"}"#,
        r#"{"busy":"boolean","error":"string|null","snapshot":"{targets:[{unit,name,team,distance,abilities}],possessed:{player,unit,own,actor?}|null,abilities:[{id,label}]}|null","vehicle":"{unit,name}|null"}"#,
        r#"{"op":"status"}"#,
    ),
    def(
        m::GAME_CONTROL,
        "Pause without moving the camera, step or resume through the editor's game link. Step (1 to 600 ticks) runs the own game at rest without a pause (cinematic.step), else a game paused with pause (session.step). Needs the window or --serve",
        r#"{"action":"pause|resume|step","ticks?":"integer 1..600 (step)"}"#,
        r#"{"requested":"boolean","via?":"cinematic.step|session.step","ticks?":"integer"}"#,
        r#"{"action":"step","ticks":1}"#,
    ),
];

impl Provider for GameLink {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !METHODS.iter().any(|d| d.name == method) {
            return None;
        }
        Some(call(app, method, &P(params)))
    }
}

pub(super) fn need_window(app: &App) -> Result<(&Value, &LinkView), RpcError> {
    app.pairing.published.as_ref().zip(app.pairing.link.as_deref()).ok_or_else(|| {
        err(
            code::REFUSED,
            "pairing runs in the editor window or h2studio --serve: this editor has neither (or has not run its game link yet)",
        )
    })
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::GAME_LIST => Ok(list(app)),
        m::GAME_POSSESSION => {
            use crate::play::possession::{Op, find, request};
            let op = match p.str("op")? {
                "status" => return Ok(app.pairing.possession.status()),
                "refresh" => Op::Refresh,
                "possess" => {
                    let unit = p.str("unit")?;
                    if unit.len() != 8 || !unit.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err(err(code::INVALID_PARAMS, "unit must be an eight-digit hex handle"));
                    }
                    Op::Take(find(app, &unit.to_ascii_lowercase()).map_err(|why| err(code::REFUSED, why))?)
                }
                "get_in" => {
                    let entry = p.entry(app)?;
                    if entry.0 != scenario_edit::BlockKind::Vehicles {
                        return Err(err(code::INVALID_PARAMS, "block: only vehicles are got into"));
                    }
                    crate::play::possession::get_in(app, entry).map_err(|why| err(code::REFUSED, why))?;
                    return Ok(app.pairing.possession.status());
                }
                "release" => Op::Release,
                "ability" => Op::Ability(p.str("id")?.to_owned()),
                _ => return Err(err(code::INVALID_PARAMS, "choose status, refresh, possess, get_in, release or ability")),
            };
            request(app, op).map_err(|why| err(code::REFUSED, why))?;
            Ok(app.pairing.possession.status())
        }
        m::PLAY_STATE => Ok(json!({
            "state": if app.pairing.held && app.pairing.play_state == crate::play::warm::PlayState::Playing {
                "warm"
            } else {
                app.pairing.play_state.name()
            },
            "keep_game_loaded": app.pairing.keep_game_loaded,
            "paused": app.pairing.published.as_ref().is_some_and(|v| v["paused"] == true),
            "figure": app.pairing.figure.as_ref().map(|f| f.wire()),
        })),
        m::GAME_CONNECT => {
            need_window(app)?;
            let socket = p.opt_str("socket")?;
            let endpoint = match socket {
                Some(s) => Endpoint::parse(s).map_err(|e| err(code::INVALID_PARAMS, e))?,
                None => {
                    let games = running(app);
                    match games.as_slice() {
                        [one] => Endpoint::Unix(std::path::PathBuf::from(one["socket"].as_str().unwrap_or_default())),
                        [] => {
                            return Err(err(
                                code::REFUSED,
                                "no game is running (game.list); start one, or name its socket",
                            ));
                        }
                        many => {
                            return Err(err(
                                code::REFUSED,
                                format!("{} games are running: name one's socket (game.list)", many.len()),
                            ));
                        }
                    }
                }
            };
            let pid = match &endpoint {
                Endpoint::Unix(path) => discover::pid_of(path),
                _ => None,
            };
            app.pairing
                .resolver
                .check(crate::play::session::Origin::Connected, &endpoint, pid)
                .map_err(|why| err(code::REFUSED, why.to_string()))?;
            let requested = endpoint.to_string();
            app.pairing.requests.push(if socket.is_some() {
                Request::PairSocket(endpoint)
            } else {
                Request::Pair(endpoint)
            });
            Ok(json!({ "requested": requested }))
        }
        m::GAME_PAUSE | m::GAME_RESUME => {
            let pause = method == m::GAME_PAUSE;
            need_window(app)?;
            let paused = app.pairing.published.as_ref().is_some_and(|v| v["paused"] == true);
            if app.pairing.play_state != crate::play::warm::PlayState::Playing {
                return Err(err(code::REFUSED, "no game of ick's is playing"));
            }
            if pause == paused {
                return Err(err(code::REFUSED, if pause { "the game is already paused" } else { "the game is not paused" }));
            }
            enqueue(app, if pause { Request::Pause } else { Request::Resume })
        }
        m::GAME_MODE => {
            let want_play = match p.opt_str("mode")? {
                Some("play") => true,
                Some("edit") => false,
                _ => return Err(err(code::INVALID_PARAMS, "mode is edit or play")),
            };
            let here = match p.get("here") {
                None => false,
                Some(v) => v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "here is true or false"))?,
            };
            let free = match p.get("free_camera") {
                None => false,
                Some(v) => v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "free_camera is true or false"))?,
            };
            if free && (!want_play || here) {
                return Err(err(code::INVALID_PARAMS, "free_camera needs play without here"));
            }
            let request = if free { Request::Simulate } else { Request::Mode { play: want_play, here } };
            let waits = need_window(app).is_ok_and(|(_, link)| link.waits(&request));
            if want_play && !waits {
                // Preflight what the switch will do (`play::mode_switch`): a
                // Walk (explicit `here`, or no Spartan to resume) needs the
                // level's live view; a paired game that is not Studio's own,
                // current and writable takes no mode change at all.
                let view = app.pairing.published.as_ref();
                let flag = |key: &str| view.is_some_and(|v| v[key] == true);
                let stance = view.and_then(|v| v["stance"].as_str());
                if free && stance != Some("edit") {
                    return Err(err(code::REFUSED, "Simulate needs the open level held in the live view"));
                }
                let walks = free || here || !(flag("resumable") || matches!(stance, Some("playing" | "session_paused")));
                if walks && !matches!(app.game_at(), crate::app::world::GameAt::Here) {
                    return Err(err(code::REFUSED, "wait until the live view of the level is ready"));
                }
                if stance == Some("foreign") && view.is_some_and(|v| v["state"] == "connected") {
                    let why = view.and_then(|v| v["stance_why"].as_str()).unwrap_or("not ick's own game");
                    return Err(err(code::REFUSED, why));
                }
            }
            enqueue(app, request)?;
            Ok(json!({"mode": if want_play { "play" } else { "edit" }, "requested": true}))
        }
        m::GAME_DISCONNECT => {
            need_window(app)?;
            let request = match p.opt_str("leave")? {
                None => Request::Unpair,
                Some("keep") => Request::Apply(crate::play::Apply::Keep),
                Some("restore") => Request::Apply(crate::play::Apply::Restore),
                _ => return Err(err(code::INVALID_PARAMS, "leave must be keep or restore")),
            };
            app.pairing.requests.push(request);
            Ok(json!({ "requested": true }))
        }
        m::GAME_PLAY => with_or_without(app, p, |app| {
            match p.opt_str("mode")? {
                Some("walk") => return walk(app, p),
                Some("launch") => return launch(app, p),
                Some(other) => {
                    return Err(err(code::INVALID_PARAMS, format!("mode is walk or launch, not {other}")));
                }
                None => {}
            }
            let (_, link) = need_window(app)?;
            if let Some(why) = Request::Play.refusal(link) {
                return Err(err(code::REFUSED, why));
            }
            // The World's switch is on the original Xbox: its file is made,
            // then played (`play::as_xbox`).
            if app.plays_as() == crate::app::xbox::PlayAs::Xbox {
                app.pairing.requests.push(Request::Play);
                return Ok(json!({"step": "xbox", "requested": true}));
            }
            // Kept until the game starting behind the picture is ready
            // (`Play::play_when_ready`).
            if link.play_waits && p.get("confirm").is_none() {
                app.pairing.requests.push(Request::Play);
                return Ok(json!({"step": "wait", "requested": true}));
            }
            let offer = app.pairing.playtest.as_ref()
                .ok_or_else(|| err(code::REFUSED, "waiting for the editor window"))?;
            if !offer.current_document(app) {
                return Err(err(code::REFUSED, "the document changed; wait for the next editor frame"));
            }
            offer.check_setup(app).map_err(|why| err(code::REFUSED, why))?;
            let mut report = offer.step.report(offer.place)
                .map_err(|why| err(code::REFUSED, why))?;
            let prompt_id = p.opt_u64("prompt")?;
            let (request, reply) = match p.opt_str("confirm")? {
                None => {
                    if prompt_id.is_some() {
                        return Err(err(code::INVALID_PARAMS, "prompt needs a confirm action"));
                    }
                    let prompt = offer.prompt.clone();
                    if let Some(p) = &prompt {
                        report["prompt"] = json!(p.id);
                    }
                    app.pairing.show_prompt(prompt);
                    (Request::Play, report)
                }
                Some(choice) => {
                    let prompt = app.pairing.prompt.clone()
                        .ok_or_else(|| err(code::REFUSED, "there is no playtest prompt to answer"))?;
                    if prompt_id.is_some_and(|id| id != prompt.id)
                        || offer.prompt.as_ref() != Some(&prompt)
                    {
                        return Err(err(
                            code::REFUSED,
                            "the game or pending edits changed; press Play again",
                        ));
                    }
                    let reply = if choice == prompt.ask.name() {
                        prompt.confirmed.report(offer.place)
                            .map_err(|why| err(code::REFUSED, why))?
                    } else if choice == "cancel" || (choice == "open" && prompt.ask.name() == "load") {
                        json!({"step": "ask", "answer": choice})
                    } else {
                        return Err(err(code::INVALID_PARAMS, "choose an action offered by the prompt"));
                    };
                    (Request::PlayAnswer(prompt, choice.into()), reply)
                }
            };
            app.pairing.requests.push(request);
            Ok(reply)
        }),
        m::GAME_SETTINGS => {
            use crate::play::pair::GameStart;
            use crate::play::setup;
            let current = setup::current(app);
            let selected = current.clone().patch(p.0).map_err(|why| err(code::INVALID_PARAMS, why))?;
            let spawn = match p.opt_str("spawn")? {
                None => app.pairing.spawn,
                Some("auto") => None,
                Some("level") => Some(Spawn::Level),
                Some("resume") => Some(Spawn::Resume),
                Some("camera") => Some(Spawn::Camera),
                Some("selection") => Some(Spawn::Selection),
                Some(_) => return Err(err(code::INVALID_PARAMS, "unknown spawn choice")),
            };
            let game_start = p.opt_str("game_start")?
                .map(|id| GameStart::from_id(id).ok_or_else(|| err(code::INVALID_PARAMS, "game_start is auto, background, play or never")))
                .transpose()?;
            for field in ["pause_while_editing","keep_game_loaded","live_world","game_audio","warm_up"] {
                if p.get(field).is_some() { p.bool(field)?; }
            }
            if p.0.get("sandbox").is_some() {
                setup::check_sources(app, &selected.sandbox).map_err(|why| err(code::INVALID_PARAMS, why))?;
            }
            if ["sandbox", "physics", "loadout"].iter().any(|field| p.0.get(*field).is_some()) {
                if app.pairing.play_state == crate::play::warm::PlayState::Playing
                    && !app.pairing.held
                    && selected != current
                {
                    return Err(err(code::REFUSED, "Stop playing before changing Play setup"));
                }
                setup::set(app, selected.clone()).map_err(|why| err(code::REFUSED, why))?;
            }
            if p.get("pause_while_editing").is_some() {
                app.pairing.pause_while_editing = p.bool("pause_while_editing")?;
            }
            if p.get("keep_game_loaded").is_some() {
                app.pairing.keep_game_loaded = p.bool("keep_game_loaded")?;
            }
            if p.get("live_world").is_some() {
                let start = match (p.bool("live_world")?, app.pairing.game_start()) {
                    (true, _) => GameStart::Background,
                    (false, GameStart::Background) => GameStart::Play,
                    (false, kept) => kept,
                };
                app.pairing.set_game_start(start);
            }
            if let Some(start) = game_start {
                app.pairing.set_game_start(start);
            }
            if p.get("warm_up").is_some() {
                app.pairing.game_warms = p.bool("warm_up")?;
            }
            let mut game_audio = app.pairing.game_audio;
            if p.get("game_audio").is_some() {
                game_audio = p.bool("game_audio")?;
                app.pairing.requests.push(Request::GameAudio(game_audio));
            }
            app.pairing.spawn = spawn;
            let name = match spawn {
                None => "auto",
                Some(Spawn::Level) => "level",
                Some(Spawn::Resume) => "resume",
                Some(Spawn::Camera) => "camera",
                Some(Spawn::Selection) => "selection",
            };
            Ok(json!({
                "spawn": name,
                "sandbox": selected.sandbox.id(),
                "physics": selected.sandbox.physics(),
                "sandbox_sources": setup::sources(app).into_iter().map(|source| json!({
                    "id": source.id,
                    "label": setup::source_label(&source.id),
                    "campaign_player": source.campaign_player,
                    "multiplayer_player": source.multiplayer_player,
                    "axes": vfs::level_map::Mix::AXES.into_iter()
                        .filter(|axis| setup::supports_axis(&source.id, axis))
                        .collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "loadout": selected.json(),
                "loadout_choices": {
                    "primary":setup::loadout::choices("primary"),
                    "secondary":setup::loadout::choices("secondary"),
                    "grenades":setup::loadout::choices("grenades"),
                },
                "pause_while_editing": app.pairing.pause_while_editing,
                "keep_game_loaded": app.pairing.keep_game_loaded,
                "live_world": app.pairing.live_world,
                "game_start": app.pairing.game_start().id(),
                "warm_up": app.pairing.game_warms,
                "game_audio": game_audio,
                }))
        }
        m::GAME_NEED => {
            use crate::play::need::{self, Need};
            let starting = |app: &App| need::waiting(app).map(Need::json);
            let Some(id) = p.opt_str("for")? else {
                return Ok(json!({
                    "needs": Need::ALL.map(Need::json),
                    "starting": starting(app),
                    "own": app.pairing.game_own.json(),
                }));
            };
            let need = Need::from_id(id)
                .filter(|n| n.is_asked())
                .ok_or_else(|| err(code::INVALID_PARAMS, "for: play, walk, simulate, drive, fire, damage, get_in, script, values or warm_up"))?;
            let (view, _) = need_window(app)?;
            let ready = view["state"] == "connected";
            if ready {
                app.pairing.reads_game(std::time::Instant::now());
            }
            need::ask(app, need).map_err(|why| err(code::REFUSED, why))?;
            Ok(json!({"ready": ready, "starting": (!ready).then(|| need.json())}))
        }
        m::GAME_COST => {
            let machine = host_shell::machine();
            app.pairing.cost.read(std::time::Instant::now());
            let mut out = app.pairing.cost.json();
            out["kept_levels"] = json!(app.pairing.level_view.kept_levels());
            out["machine"] = json!({
                "cores": machine.cores,
                "load": machine.load,
                "memory_total": machine.memory.total,
                "memory_free": machine.memory.free,
                "short_of_memory": machine.short_of_memory(),
            });
            out["own"] = app.pairing.game_own.json();
            Ok(out)
        }
        m::GAME_EDIT => {
            let enabled = p.bool("enabled")?;
            if enabled && let Some(why) = need_window(app)?.0["edit_refusal"].as_str() {
                return Err(err(code::REFUSED, why));
            }
            let mut result = enqueue(app, Request::Edit(enabled))?;
            result["mode"] = json!(if enabled { "edit" } else { "view" });
            Ok(result)
        }
        m::GAME_GRIP => {
            use crate::play::grip::CM_PER_UNIT;
            use crate::play::pair::GripOp;
            let op = match p.str("op")? {
                "status" => {
                    return Ok(need_window(app)?.0["grip"].clone());
                }
                "open" => GripOp::Open(p.opt_str("path")?.map(std::path::PathBuf::from)),
                "begin" => GripOp::Begin,
                "drag" => {
                    let cm = p
                        .get("contact_cm")
                        .and_then(Value::as_array)
                        .filter(|a| a.len() == 3)
                        .and_then(|a| a.iter().map(Value::as_f64).collect::<Option<Vec<_>>>())
                        .filter(|a| a.iter().all(|c| c.is_finite()))
                        .ok_or_else(|| err(code::INVALID_PARAMS, "contact_cm must be three finite numbers"))?;
                    GripOp::Drag([0, 1, 2].map(|i| cm[i] as f32 / CM_PER_UNIT))
                }
                "end" => GripOp::End,
                "undo" => GripOp::Undo,
                "save" => GripOp::Save,
                _ => return Err(err(code::INVALID_PARAMS, "op must be open, begin, drag, end, undo, save or status")),
            };
            enqueue(app, Request::Grip(op))
        }
        m::GAME_VR => {
            use crate::play::vr::VrOp;
            let op = match p.str("op")? {
                "status" => return Ok(need_window(app)?.0["vr"].clone()),
                // Studio's rolling 60 s of `vr.stream.status` samples (the
                // Performance view's), read from the published state.
                // The read also arms the window for 30 s, so the next one has data.
                "perf" => {
                    let view = need_window(app)?.0["vr"]["perf"].clone();
                    enqueue(app, Request::Vr(VrOp::PerfWatch))?;
                    return Ok(view);
                }
                "check_quest" => VrOp::CheckQuest,
                "enable" => VrOp::Enable { lan: p.get("lan").is_some_and(|v| v == &Value::Bool(true)) },
                "disable" => VrOp::Disable,
                "pose" => {
                    let num = |k: &str, d: f64| p.get(k).map_or(Some(d), Value::as_f64).filter(|v| v.is_finite());
                    let head = match p.get("head") {
                        None => Some([0.0, 1.6, 0.0]),
                        Some(v) => v
                            .as_array()
                            .filter(|a| a.len() == 3)
                            .and_then(|a| a.iter().map(|x| x.as_f64().filter(|x| x.is_finite()).map(|x| x as f32)).collect::<Option<Vec<_>>>())
                            .map(|a| [a[0], a[1], a[2]]),
                    };
                    match (num("yaw_deg", 0.0), num("pitch_deg", 0.0), head) {
                        (Some(yaw), Some(pitch), Some(head)) => VrOp::Pose {
                            yaw_deg: yaw as f32,
                            pitch_deg: pitch as f32,
                            head,
                            hands: p.get("hands").is_none_or(|v| v != &Value::Bool(false)),
                        },
                        _ => return Err(err(code::INVALID_PARAMS, "yaw_deg and pitch_deg are finite numbers, head is [x, y, z] metres")),
                    }
                }
                "capture" => match p.opt_str("view")?.unwrap_or("eyes") {
                    v @ ("eyes" | "left" | "right") => VrOp::Capture(v.to_owned()),
                    // A setting left out is the wide shot's default, whatever the
                    // Screenshot menu holds, so a call means the same everywhere.
                    "wide" => VrOp::CaptureWide(
                        crate::play::vr::WideSettings::default().with_args(p.0).map_err(|why| err(code::INVALID_PARAMS, why))?,
                    ),
                    _ => return Err(err(code::INVALID_PARAMS, "view is eyes, left, right or wide")),
                },
                "recordings" => VrOp::Recordings,
                "replay" => VrOp::Replay(p.str("file")?.to_owned()),
                "replay_stop" => VrOp::ReplayStop,
                _ => return Err(err(code::INVALID_PARAMS, "op must be enable, disable, status, check_quest, perf, pose, capture, recordings, replay or replay_stop")),
            };
            enqueue(app, Request::Vr(op))
        }
        m::GAME_CONTROL => {
            let req = match (p.str("action")?, p.get("ticks")) {
                ("pause", None) => Request::PauseTicks,
                ("resume", None) => Request::Resume,
                ("step", _) => {
                    let ticks = p.opt_u64("ticks")?.unwrap_or(1);
                    return step(app, ticks);
                }
                _ => {
                    return Err(err(
                        code::INVALID_PARAMS,
                        "use pause, resume, or step (with optional ticks)",
                    ));
                }
            };
            enqueue(app, req)
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// The link half of `game.status`: the published state, edit permissions,
/// the playtest prompt and the link pill.
pub(super) fn link_status(app: &App) -> Result<Value, RpcError> {
    let mut status = app.pairing.published.clone().ok_or_else(|| {
        err(
            code::REFUSED,
            "the session runs in the editor window or h2studio --serve: this editor has neither (or has not run its game link yet)",
        )
    })?;
    let prompt = app.pairing.playtest.as_ref()
        .filter(|offer| offer.current_document(app))
        .and(app.pairing.prompt.as_ref());
    status["ask"] = json!(prompt.map(|p| p.ask.name()));
    status["prompt"] = json!(prompt.map(|p| p.id));
    let Some(link) = app.pairing.link.as_deref() else { return Ok(status) };
    status["link"] = json!({
        "state": link.state.name(),
        "lab_read_only": link.lab_read_only,
        "text": link.text,
        "why": link.why,
        "issues": link.issues.iter().map(|issue| issue.wire()).collect::<Vec<_>>(),
    });
    if !link.unavailable.is_empty() {
        status["link"]["unavailable"] = json!(link.unavailable);
    }
    if let crate::play::LinkState::Reconnecting { since } | crate::play::LinkState::Waiting { since } = &link.state {
        status["link"]["elapsed_ms"] = json!(since.elapsed().as_millis());
    }
    Ok(status)
}

/// `game.play {mode: "walk", at?, superbounce?}`: **Walk here**, the Spartan
/// in the game at rest at `at` (else the camera's ground point), facing the
/// camera, with the Superbounce mode on in the game when `superbounce` (else
/// as the Play bar's switch is).
fn walk(app: &mut App, p: &P) -> Reply {
    let at = p.opt_vec3("at")?;
    // `superbounce` sets the Play bar's switch, which the walk reads: the
    // Superbounce mode on in the game, its assist, readout and guide.
    let superbounce = p
        .get("superbounce")
        .map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "superbounce is true or false")))
        .transpose()?;
    let waits = need_window(app).is_ok_and(|(_, link)| link.play_waits);
    if !waits && !matches!(app.game_at(), crate::app::world::GameAt::Here) {
        return Err(err(code::REFUSED, "wait until the live view of the level is ready"));
    }
    let before = app.pairing.superbounce;
    if let Some(on) = superbounce {
        app.pairing.superbounce = on;
    }
    if let Err(refusal) = enqueue(app, Request::WalkHere(at)) {
        app.pairing.superbounce = before;
        return Err(refusal);
    }
    Ok(json!({"mode": "walk", "at": at, "superbounce": app.pairing.superbounce, "requested": true}))
}

/// `start`, with the package in front or without as `package` says
/// (`app::play_package`): kept for the level, unless the start is refused.
/// The answer says which goes in, and has no `package` when none does.
pub(super) fn with_or_without(app: &mut App, p: &P, start: impl FnOnce(&mut App) -> Reply) -> Reply {
    let package = p
        .get("package")
        .map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "package is true or false")))
        .transpose()?;
    let before = app.play_without();
    if let Some(on) = package {
        app.set_play_with(on).map_err(|why| err(code::REFUSED, why))?;
    }
    let mut reply = match start(app) {
        Ok(reply) => reply,
        Err(refusal) => {
            app.put_play_without(before);
            return Err(refusal);
        }
    };
    app.read_play_package();
    if let Some(with) = app.play_with() {
        reply["package"] = json!(with.name);
    }
    Ok(reply)
}

/// The level's kind, from its header: campaign, multiplayer or neither.
pub(super) fn level_kind(app: &App) -> Option<map::CacheType> {
    app.session.source().and_then(|source| source.open().ok()).map(|map| map.header().cache_type)
}

/// `game.play {mode: "launch", variant?}`: **Launch**, a fresh start of the
/// level as a normal game. A campaign mission starts from its start and
/// takes no variant; any other level starts in `variant` (a game type's or
/// script's key, or a `.h2variant` path), else the last one chosen, else
/// Slayer, which the document keeps.
fn launch(app: &mut App, p: &P) -> Reply {
    launch_variant(app, p.opt_str("variant")?)
}

/// [`launch`] with the variant already read: the World's Playtest
/// panel's Play buttons call it too.
pub(crate) fn launch_variant(app: &mut App, variant: Option<&str>) -> Reply {
    use crate::play::mode::Mode;
    // Consume both before any refusal. Only a simulation supplies seats.
    let seats = app.pairing.bots_next.take();
    let speed = app.pairing.sim_speed_next.take().unwrap_or(1);
    let document = app.session.map_name().map(str::to_owned)
        .ok_or_else(|| err(code::REFUSED, "open a scenario first"))?;
    if level_kind(app) == Some(map::CacheType::Campaign) {
        if variant.is_some() {
            return Err(err(code::INVALID_PARAMS, "a campaign mission starts from its start and takes no variant"));
        }
        enqueue(app, Request::Launch(None))?;
        return Ok(json!({"mode": "launch", "variant": null, "requested": true}));
    }
    let mode = match variant {
        Some(v) if v.to_ascii_lowercase().ends_with(".h2variant") => Mode::Variant(v.into()),
        Some(v) => Mode::from_params(None, Some(v), None)
            .map_err(|why| err(code::INVALID_PARAMS, why))?
            .unwrap_or_default(),
        None => app.pairing.modes.launch_mode(&document),
    };
    let text = mode.variant_text().map_err(|why| err(code::REFUSED, why))?;
    let request = if let Some(count) = seats {
        let bots = boot::editor_bots::Request::new(count, Default::default())
            .map_err(|why| err(code::INVALID_PARAMS, why))?;
        if !matches!(speed, 1 | 2 | 4) {
            return Err(err(code::INVALID_PARAMS, "simulation speed must be 1, 2 or 4"));
        }
        Request::LaunchSimulation { variant: text, bots, speed }
    } else {
        Request::Launch(text)
    };
    enqueue(app, request)?;
    app.pairing.modes.set(&document, mode.clone());
    Ok(json!({"mode": "launch", "variant": mode.id(), "requested": true}))
}

/// `game.control {action: "step", ticks}` (`play::step`): the own game at
/// rest steps its unmounted simulation (`cinematic.step`) with no pause
/// first; a game paused with `session.pause` steps with `session.step`.
/// Answers the way it goes (`via`) before the window sends it; the ticks
/// run show in `game.status`'s `step`.
fn step(app: &mut App, ticks: u64) -> Reply {
    use crate::play::step::{MAX_STEP, Route};
    if !(1..=MAX_STEP).contains(&ticks) {
        return Err(err(code::INVALID_PARAMS, "ticks must be between 1 and 600"));
    }
    let (_, link) = need_window(app)?;
    let via = match link.step {
        Route::Rest => crate::play::step::REST_STEP,
        Route::Session => agent_proto::method::STEP,
        Route::Refused(why) => return Err(err(code::REFUSED, why)),
    };
    app.pairing.requests.push(Request::Step(ticks));
    Ok(json!({"requested": true, "via": via, "ticks": ticks}))
}

pub(super) fn enqueue(app: &mut App, req: Request) -> Reply {
    let (_, link) = need_window(app)?;
    if let Some(why) = req.refusal(link) {
        return Err(err(code::REFUSED, why));
    }
    app.pairing.requests.push(req);
    Ok(json!({ "requested": true }))
}

/// The games found now, as `game.list` lists them.
fn games(app: &App) -> Vec<Value> {
    let paired = app
        .pairing
        .published
        .as_ref()
        .filter(|v| v["state"] == "connected" || v["state"] == "connecting")
        .and_then(|v| v["socket"].as_str().map(str::to_owned));
    crate::play::pair::default_scan()
        .into_iter()
        .filter(|g| !app.pairing.resolver.is_worker(&g.endpoint(), g.pid))
        .map(|g| {
            let at = g.status.as_ref().map(|s| &s.at);
            let m = match crate::play::pair::map_match(app, g.map()) {
                MapMatch::Same => "same",
                MapMatch::Different => "different",
                MapMatch::Unknown => "unknown",
            };
            let socket = g.path.display().to_string();
            json!({
                "session": paired.as_deref() == Some(socket.as_str()),
                "socket": socket,
                "pid": g.pid,
                "map": g.map(),
                "phase": at.map(|a| format!("{:?}", a.phase).to_lowercase()),
                "paused": at.map(|a| a.paused),
                "tick": at.map(|a| a.tick.unwrap_or(a.ticks)),
                "matches": m,
                "note": g.note,
            })
        })
        .collect()
}

/// Games that answered.
fn running(app: &App) -> Vec<Value> {
    games(app).into_iter().filter(|g| g["note"].is_null()).collect()
}

fn list(app: &App) -> Value {
    json!({ "open_map": app.loaded_map(), "games": games(app), "dir": crate::play::pair::agents_dir().display().to_string() })
}

#[cfg(test)]
mod step_tests {
    use super::*;
    use crate::play::step::Route;

    fn with_route(app: &mut App, route: Route) {
        let mut view = crate::play::Play::new().link_view(app);
        view.step = route;
        app.pairing.published = Some(json!({"state": "connected"}));
        app.pairing.link = Some(std::sync::Arc::new(view));
    }

    fn step(app: &mut App, params: Value) -> Reply {
        call(app, m::GAME_CONTROL, &P(&params))
    }

    /// The own game at rest steps with no pause first, through the gate.
    #[test]
    fn a_step_at_rest_needs_no_pause() {
        let mut app = App::new();
        with_route(&mut app, Route::Rest);
        let r = step(&mut app, json!({"action": "step", "ticks": 3})).unwrap();
        assert_eq!(r, json!({"requested": true, "via": "cinematic.step", "ticks": 3}));
        assert_eq!(app.pairing.requests, vec![Request::Step(3)]);
        let r = step(&mut app, json!({"action": "step"})).unwrap();
        assert_eq!(r["ticks"], 1, "one tick when not given");
    }

    #[test]
    fn a_paused_game_steps_with_session_step() {
        let mut app = App::new();
        with_route(&mut app, Route::Session);
        let r = step(&mut app, json!({"action": "step", "ticks": 600})).unwrap();
        assert_eq!(r["via"], "session.step");
    }

    #[test]
    fn a_step_out_of_bounds_or_refused_sends_nothing() {
        let mut app = App::new();
        with_route(&mut app, Route::Rest);
        for ticks in [0, 601] {
            let e = step(&mut app, json!({"action": "step", "ticks": ticks})).unwrap_err();
            assert_eq!(e.code, code::INVALID_PARAMS);
        }
        with_route(&mut app, Route::Refused("pause the game before stepping"));
        let e = step(&mut app, json!({"action": "step", "ticks": 1})).unwrap_err();
        assert_eq!(e.code, code::REFUSED);
        assert!(e.message.contains("pause the game"), "{}", e.message);
        assert!(app.pairing.requests.is_empty());
    }

    /// A fresh session (not paired) refuses: no game is stepped by chance.
    #[test]
    fn an_unpaired_editor_steps_nothing() {
        let mut app = App::new();
        let view = crate::play::Play::new().link_view(&app);
        assert_eq!(view.step, Route::Refused("pair with a game first"));
        with_route(&mut app, view.step);
        assert!(step(&mut app, json!({"action": "step"})).is_err());
        assert!(app.pairing.requests.is_empty());
    }
}

#[cfg(test)]
mod sandbox_tests {
    use super::*;

    #[test]
    fn settings_returns_the_canonical_mix_and_preserves_it_after_refusal() {
        let (temp, session) = crate::play::testing::session("settings-mix");
        let mut app = App::new();
        *app.session = session;
        app.set_data_root(temp.0.clone());
        crate::app::package_doc::new(&temp.0, "arena", "Arena").unwrap();
        crate::app::package_doc::edit_target(&temp.0, Some("arena"), false).unwrap();
        app.packages_changed();

        let id = "mix:campaign=native,gameplay=native,bipeds=native,vehicles=native,weapons=native,hud=halo1";
        crate::sandbox_library::save(&mut app, "Bound", id).unwrap();
        crate::sandbox_library::bind(&mut app, "package:arena", Some("Bound")).unwrap();
        let read = |app: &mut App| call(app, m::GAME_SETTINGS, &P(&json!({}))).unwrap();
        let setup = read(&mut app);
        assert_eq!(setup["sandbox"], "mix:hud=halo1,weapons=native,vehicles=native,bipeds=native,gameplay=native,campaign=native");
        assert_eq!(setup["sandbox_sources"][0]["id"], "native");

        let bad = json!({"sandbox": "not-installed", "game_audio": true});
        assert_eq!(call(&mut app, m::GAME_SETTINGS, &P(&bad)).unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(read(&mut app), setup);
    }
}
