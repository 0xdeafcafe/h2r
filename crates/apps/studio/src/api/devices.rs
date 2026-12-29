//! `device.*` over the person's devices (docs/apps/studio/design/devices.md):
//! where Play goes, playing there, the game that runs there and what is on
//! the device. The Devices page and the toolbar read the same board and ask
//! the same things (`App::ask_device`). What only the device's owner may say
//! yes to, its set-up, is read here and done in the window. An Apple TV is
//! paired from here too, with the code its owner reads on it.

use std::path::PathBuf;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::Action;
use crate::app::device_hub::told;
use crate::app::shell::LinkPage;
use crate::devices::{Ask, Beside, Code, Kind, Level, Met, Need, Play, Sort, Still};

pub struct Devices;

/// The most lines `device.log` answers at once.
const LINES: usize = 500;

/// The param every method here takes.
const WHICH: &str = "the id of a device of devices.list (`yours`); left out, the one Play goes to";

impl Provider for Devices {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::DEVICE_TARGET,
                "Where Play goes from now on, in the window too: a device of devices.list (`yours`), or `here` for this computer. Without `device` it says where that is. With view, opens that device in Game or Performance without changing the Play destination. Nothing is started. REFUSED for a device that can't be played on from this computer, with why",
                r#"{"device?":"string: a device's id, or here","view?":"game|performance (inspect only)"}"#,
                r#"{"device":"string|null (null: this computer)","name":"string"}"#,
                r#"{"device":"tv"}"#,
            ),
            def(
                m::DEVICE_PLAY,
                "Play on a device: builds what changed, sends the maps and packages it lacks, installs, starts and connects, in one go. It answers when that has begun; devices.list has how far it is (`runs`), and its `trouble` with what to do when it stopped. `what` is `front` for the level that is open with its edits (what Play sends), or `game` for the game from its own start; `tag` shows one open tag, a menu or a HUD, in the game that runs there already. REFUSED while one is on its way there, or when the device is not here or not set up",
                r#"{"device?":"string","what?":"front|game (default: what Play in the window would send)","tag?":"integer: a tag's id"}"#,
                r#"{"device":"string","plays":"front|game|tag"}"#,
                r#"{"device":"phone","what":"game"}"#,
            ),
            def(
                m::DEVICE_OPEN,
                "Bring the game to a device's screen as it is there, and connect to it: for one whose `joins` in devices.list is `background`. Nothing is built, sent or ended. It answers when that has begun; devices.list then has it in `live`, or in `joins` with why not. REFUSED while a game is on its way there or connected already",
                r#"{"device?":"string"}"#,
                r#"{"device":"string"}"#,
                r#"{"device":"tv"}"#,
            ),
            def(
                m::DEVICE_STOP,
                "End the game that runs on a device, or a run on its way there. What was built and sent is kept",
                r#"{"device?":"string"}"#,
                r#"{"device":"string"}"#,
                r#"{"device":"tv"}"#,
            ),
            def(
                m::DEVICE_PAUSE,
                "Hold the game on a device still, or let it go on. REFUSED with no game there, or one that can't be paused from here, with why",
                r#"{"device?":"string","paused?":"boolean (default true)"}"#,
                r#"{"device":"string","paused":"boolean"}"#,
                r#"{"device":"tv","paused":true}"#,
            ),
            def(
                m::DEVICE_STEP,
                "Let one tick of the paused game on a device pass. REFUSED while it is not paused",
                r#"{"device?":"string"}"#,
                r#"{"device":"string"}"#,
                r#"{"device":"tv"}"#,
            ),
            def(
                m::DEVICE_DEBUGGER,
                "Open the debugger on the game that runs on a device, on this computer's screen. REFUSED where there is none for it, with why",
                r#"{"device?":"string"}"#,
                r#"{"device":"string"}"#,
                r#"{"device":"tv"}"#,
            ),
            def(
                m::DEVICE_LOG,
                "The log of the game on a device, oldest first, 500 lines at most. Each line has a number `n` that stays its own: ask again `after` the last one read. `level` is the least serious that is answered, `find` words that must all be in it. `kept_from` is the oldest line still there",
                r#"{"device?":"string","after?":"integer","level?":"debug|info|warning|error (default debug)","find?":"string"}"#,
                r#"{"device":"string","kept_from":"integer","lines":"[{n,seconds,level,from,words}]","more":"boolean"}"#,
                r#"{"device":"tv","level":"warning"}"#,
            ),
            def(
                m::DEVICE_PICTURE,
                "Have the game on a device take one picture, as large as it draws, and write it to `path` as a PNG. NOT_YET while it is on its way: ask again in a moment. Each picture is given out once, so the next call takes a new one. REFUSED when none came, with why. The Devices page has small pictures as the game draws them",
                r#"{"device?":"string","path":"string (the .png)"}"#,
                r#"{"device":"string","path":"string","size":"[w,h]"}"#,
                r#"{"device":"tv","path":"$OUT/device.png"}"#,
            ),
            def(
                m::DEVICE_CRASHES,
                "The times the game ended by itself on a device, newest first, in words. With `id`, that one with its call stack: `ours` marks the game's own functions",
                r#"{"device?":"string","id?":"string"}"#,
                r#"{"device":"string","crashes":"[{id,at,what,said,commit,unnamed,frames?:[{name,place,ours}]}]"}"#,
                r#"{"device":"tv","id":"c1"}"#,
            ),
            def(
                m::DEVICE_FILES,
                "The maps, packages and saves on a device beside those here, and the room left. `send` puts items there, `remove` takes them off, `bring` copies saves to this computer; each answers when it has begun, and `list` shows how it went. REFUSED for a save to remove that this computer has no copy of as new, unless `sure`",
                r#"{"device?":"string","op?":"list (default)|send|remove|bring","items?":"[string]: ids of list, for the others","sure?":"boolean"}"#,
                r#"{"device":"string","items?":"[{id,sort:map|package|save,name,bytes,at,beside:same|behind|ahead|there|here,moves,off}]","free?":"integer|null","whole?":"integer|null","reads?":"boolean","trouble?":"object|null","asked?":"integer"}"#,
                r#"{"device":"tv"}"#,
            ),
            def(
                m::DEVICE_SETUP,
                "What a kind of device needs before the game can be played on it, a step at a time, and which are seen to be done. `open` brings that set-up to the front of the Devices page, where the person does it: nothing is installed or trusted from here, and only an Apple TV is paired from here (device.pair)",
                r#"{"kind?":"iphone|ipad|apple-tv|quest|xbox (needed by open)","op?":"status (default)|open"}"#,
                r#"{"set_up":"{kind,needs:[{need,state:looking|no|doing|asks|unseen|yes|never,words,title,how,typed}],next,about,device,trouble}|null"}"#,
                r#"{"op":"status"}"#,
            ),
            def(
                m::DEVICE_PAIR,
                "Pair an Apple TV that no computer paired before, in three calls. `start` asks it to pair: `device` is one of devices.list (`yours`) with kind apple-tv and reach untrusted, and may be left out when there is only one. It is listed only while Settings > Remotes and Devices > Remote App and Devices is open on it. Once `status` has the need pair-code in state `asks`, the television shows a code: `code` sends the one a person reads there. After a wrong one it is in `asks` again, or `trouble` says why it ended. `stop` ends it; by itself it ends after three minutes. The code is in no answer, log or error. REFUSED while another pairing is under way, for a device that is paired or shows no code, and for a code nothing asked for",
                r#"{"op?":"status (default)|start|code|stop","device?":"string: for start","code?":"string: for code"}"#,
                r#"{"pairing":"boolean","asks":"boolean: it waits for the code","set_up":"object|null: as device.setup has it"}"#,
                r#"{"op":"status"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::DEVICE_TARGET => target(app, &p),
            m::DEVICE_PLAY => play(app, &p),
            m::DEVICE_OPEN => asked(app, &p, |device| Ask::Open { device }),
            m::DEVICE_STOP => asked(app, &p, |device| Ask::Stop { device }),
            m::DEVICE_PAUSE => pause(app, &p),
            m::DEVICE_STEP => step(app, &p),
            m::DEVICE_DEBUGGER => debugger(app, &p),
            m::DEVICE_LOG => log(app, &p),
            m::DEVICE_PICTURE => picture(app, &p),
            m::DEVICE_CRASHES => crashes(app, &p),
            m::DEVICE_FILES => files(app, &p),
            m::DEVICE_SETUP => set_up(app, &p),
            m::DEVICE_PAIR => pair(app, &p),
            _ => return None,
        })
    }
}

fn refused(why: impl Into<String>) -> RpcError {
    err(code::REFUSED, why)
}

fn wrong(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

/// The board as `devices.list` answers it, beside what `device.build` picks
/// from.
pub(super) fn board(app: &App) -> Value {
    let (hub, goes) = (&app.devices, app.devices.goes().device.as_deref());
    let board = &hub.board;
    let runs = board.runs.iter().map(|r| (r.device.clone(), told::run_json(r)));
    let live = board.live.iter().map(|l| (l.device.clone(), told::live_json(l)));
    let blind = board.blind.iter().map(|(kind, t)| json!({"kind": kind.key(), "what": t.what, "todo": t.todo}));
    json!({
        "yours": board.devices.iter().map(|d| told::device_json(board, d, goes == Some(d.id.as_str()))).collect::<Vec<_>>(),
        "looks": board.looks,
        "runs": runs.collect::<serde_json::Map<_, _>>(),
        "live": live.collect::<serde_json::Map<_, _>>(),
        "not_found": blind.collect::<Vec<_>>(),
    })
}

/// The device a call is about.
fn which(app: &App, p: &P) -> Result<String, RpcError> {
    let hub = &app.devices;
    let id = p.opt_str("device")?.map(str::to_owned).or_else(|| hub.goes().device.clone());
    let id = id.ok_or_else(|| wrong(format!("device is needed while Play goes to {}: {WHICH}", host_shell::words::this_computer())))?;
    hub.board.device(&id).map(|d| d.id.clone()).ok_or_else(|| refused(format!("No device is called {id}. devices.list has them, by id")))
}

fn asked(app: &mut App, p: &P, ask: impl FnOnce(String) -> Ask) -> Reply {
    let device = which(app, p)?;
    app.ask_device(&ask(device.clone())).map_err(refused)?;
    Ok(json!({ "device": device }))
}

fn target(app: &mut App, p: &P) -> Reply {
    if let Some(view) = p.opt_str("view")? {
        let device = which(app, p)?;
        app.devices.performance = match view {
            "game" => None,
            "performance" => Some(device.clone()),
            _ => return Err(wrong("view is game or performance")),
        };
        app.devices.picked = Some(device.clone());
        app.devices.inspect = Some(device);
        app.devices.adds = false;
        app.dispatch(Action::Go(crate::app::shell::Dest::Key(LinkPage::Devices.key().into())));
    } else if let Some(device) = p.opt_str("device")? {
        app.play_on(Some(device).filter(|d| *d != "here")).map_err(refused)?;
    }
    let name = app.devices.target_name().map_or_else(told::here, str::to_owned);
    Ok(json!({ "device": app.devices.goes().device, "name": name }))
}

fn play(app: &mut App, p: &P) -> Reply {
    let device = which(app, p)?;
    let tag = p.opt_u64("tag")?;
    let play = match (p.opt_str("what")?, tag) {
        (Some(_), Some(_)) => return Err(wrong("Give what or tag, not both")),
        (_, Some(tag)) => Play::Tag(u32::try_from(tag).map_err(|_| wrong("tag is a tag's id"))?),
        (None, None) => app.what_plays(&device),
        (Some("front"), _) if app.session.map_name().is_none() => return Err(err(code::NO_DOCUMENT, "Open a level first, or play `game`")),
        (Some("front"), _) => Play::Front,
        (Some("game"), _) => Play::Game,
        _ => return Err(wrong("what is front or game")),
    };
    if matches!(play, Play::Tag(_)) && !app.devices.board.live(&device).is_some_and(|l| l.edits) {
        return Err(refused("A tag is shown by the game that runs there. Play the level or the game first"));
    }
    let plays = match play {
        Play::Front => "front",
        Play::Game => "game",
        Play::Tag(_) => "tag",
    };
    app.ask_device(&Ask::Play { device: device.clone(), play }).map_err(refused)?;
    Ok(json!({ "device": device, "plays": plays }))
}

/// The game on the device a call is about.
fn live<'a>(app: &'a App, device: &str) -> Result<&'a crate::devices::Live, RpcError> {
    app.devices.board.live(device).ok_or_else(|| refused("No game runs there"))
}

fn pause(app: &mut App, p: &P) -> Reply {
    let device = which(app, p)?;
    let paused = !p.has("paused") || p.bool("paused")?;
    let now = live(app, &device)?;
    if let Some(why) = &now.steps_off {
        return Err(refused(why.clone()));
    }
    if now.paused != paused {
        let of = device.clone();
        app.ask_device(&if paused { Ask::Pause { device: of } } else { Ask::Resume { device: of } }).map_err(refused)?;
    }
    Ok(json!({ "device": device, "paused": paused }))
}

fn step(app: &mut App, p: &P) -> Reply {
    let device = which(app, p)?;
    let now = live(app, &device)?;
    if let Some(why) = &now.steps_off {
        return Err(refused(why.clone()));
    }
    if !now.paused {
        return Err(refused("The game is not paused. Pause it first with device.pause"));
    }
    asked(app, p, |device| Ask::Step { device })
}

fn debugger(app: &mut App, p: &P) -> Reply {
    let device = which(app, p)?;
    if let Some(why) = &live(app, &device)?.debugger_off {
        return Err(refused(why.clone()));
    }
    asked(app, p, |device| Ask::Debugger { device })
}

fn log(app: &mut App, p: &P) -> Reply {
    let device = which(app, p)?;
    let level = match p.opt_str("level")? {
        None => Level::Debug,
        Some(key) => Level::ALL.into_iter().find(|l| l.key() == key).ok_or_else(|| wrong("level is debug, info, warning or error"))?,
    };
    let find = p.opt_str("find")?.unwrap_or_default();
    let now = live(app, &device)?;
    let from = p.opt_u64("after")?.map_or(now.first, |n| n + 1);
    let mut lines = told::found(&now.log, level, find).into_iter().map(|at| (now.first + at as u64, &now.log[at])).filter(|(n, _)| *n >= from);
    let shown: Vec<Value> = lines.by_ref().take(LINES).map(|(n, line)| told::line_json(n, line)).collect();
    Ok(json!({ "device": device, "kept_from": now.first, "lines": shown, "more": lines.next().is_some() }))
}

fn picture(app: &mut App, p: &P) -> Reply {
    let device = which(app, p)?;
    let path = PathBuf::from(p.str("path")?);
    let now = live(app, &device)?.still.clone();
    let shot = match now {
        Still::Here(shot) => shot,
        Still::Not(why) => {
            leaves(app, &device, Still::Unasked);
            return Err(refused(why));
        }
        now => {
            if now == Still::Unasked {
                app.ask_device(&Ask::Picture { device: device.clone() }).map_err(refused)?;
                leaves(app, &device, Still::Waits);
            }
            return Err(err(code::NOT_YET, "The picture is on its way. Ask again in a moment"));
        }
    };
    let png = crate::app::plan_draft::encode_png(&shot.rgba, shot.size).map_err(|why| err(code::FAILED, why))?;
    std::fs::write(&path, png).map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
    leaves(app, &device, Still::Unasked);
    Ok(json!({ "device": device, "path": path.display().to_string(), "size": shot.size }))
}

/// What is known of the whole picture of the game on `device`.
fn leaves(app: &mut App, device: &str, still: Still) {
    if let Some(live) = app.devices.board.live.iter_mut().find(|l| l.device == device) {
        live.still = still;
    }
}

fn crashes(app: &mut App, p: &P) -> Reply {
    let device = which(app, p)?;
    let all = app.devices.board.crashes(&device);
    let told: Vec<Value> = match p.opt_str("id")? {
        None => all.iter().map(|c| told::crash_json(c, false)).collect(),
        Some(id) => vec![told::crash_json(all.iter().find(|c| c.id == id).ok_or_else(|| refused(format!("There is no crash {id}")))?, true)],
    };
    Ok(json!({ "device": device, "crashes": told }))
}

fn files(app: &mut App, p: &P) -> Reply {
    let device = which(app, p)?;
    let op = p.opt_str("op")?.unwrap_or("list");
    let store = app.devices.board.store(&device).cloned();
    if op == "list" {
        let Some(store) = store else {
            app.ask_device(&Ask::Read { device }).map_err(refused)?;
            return Err(err(code::NOT_YET, "What is on it is being read. Ask again in a moment"));
        };
        let mut reply = told::store_json(&store);
        reply["device"] = json!(device);
        return Ok(reply);
    }
    let items: Option<Vec<String>> = p.get("items").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect());
    let items = items.filter(|i| !i.is_empty()).ok_or_else(|| wrong("items is a list of ids of device.files list"))?;
    let store = store.ok_or_else(|| refused("What is on it was not read yet. Ask for the list first"))?;
    for id in &items {
        let item = store.items.iter().find(|i| i.id == *id).ok_or_else(|| refused(format!("Nothing there is called {id}")))?;
        let save = item.sort == Sort::Save;
        let why = match op {
            _ if item.moves => Some("is on its way already".to_owned()),
            _ if item.off.is_some() => item.off.clone(),
            "send" if save => Some("is a save, which goes from the device and not to it".to_owned()),
            "remove" if item.beside == Beside::Here => Some("is not on the device".to_owned()),
            "remove" if save && matches!(item.beside, Beside::There | Beside::Ahead) && !p.bool("sure")? => {
                Some("is a save this computer has no copy of as new. Bring it first, or say sure".to_owned())
            }
            "bring" if !save || item.beside == Beside::Here => Some("is no save of the device's".to_owned()),
            _ => None,
        };
        if let Some(why) = why {
            return Err(refused(format!("{}: {why}", item.name)));
        }
    }
    let asked = items.len();
    let of = device.clone();
    let ask = match op {
        "send" => Ask::Send { device: of, items },
        "remove" => Ask::Remove { device: of, items },
        "bring" => Ask::Bring { device: of, items },
        _ => return Err(wrong("op is list, send, remove or bring")),
    };
    app.ask_device(&ask).map_err(refused)?;
    Ok(json!({ "device": device, "asked": asked }))
}

fn set_up(app: &mut App, p: &P) -> Reply {
    let kind = p.opt_str("kind")?.map(|key| Kind::of_key(key).ok_or_else(|| wrong("kind is iphone, ipad, apple-tv, quest or xbox"))).transpose()?;
    match p.opt_str("op")?.unwrap_or("status") {
        "status" => {}
        "open" => {
            let kind = kind.ok_or_else(|| wrong("open takes the kind to set up"))?;
            if let Some(why) = told::kind_off(kind, host_shell::host()) {
                return Err(refused(why));
            }
            app.ask_device(&Ask::SetUp { kind }).map_err(refused)?;
            app.devices.adds = true;
            app.dispatch(Action::Go(crate::app::shell::Dest::Key(LinkPage::Devices.key().into())));
        }
        _ => return Err(wrong("op is status or open")),
    }
    let now = app.devices.board.set_up.as_ref().filter(|s| kind.is_none_or(|k| k == s.kind));
    Ok(json!({ "set_up": now.map(told::set_up_json) }))
}

fn pair(app: &mut App, p: &P) -> Reply {
    let ask = match p.opt_str("op")?.unwrap_or("status") {
        "status" => None,
        "start" => Some(match p.opt_str("device")? {
            Some(device) => Ask::Pair { device: device.to_owned() },
            None => Ask::Need { kind: Kind::AppleTv, need: Need::PairCode, typed: String::new() },
        }),
        "code" => Some(Ask::Code { code: Code::typed(p.str("code")?).map_err(wrong)? }),
        "stop" => Some(Ask::StopPair),
        _ => return Err(wrong("op is status, start, code or stop")),
    };
    if let Some(why) = told::kind_off(Kind::AppleTv, host_shell::host()).filter(|_| ask.is_some()) {
        return Err(refused(why));
    }
    if let Some(ask) = &ask {
        app.ask_device(ask).map_err(refused)?;
    }
    let now = app.devices.board.set_up.as_ref().filter(|s| s.kind == Kind::AppleTv);
    Ok(json!({
        "pairing": now.is_some_and(crate::devices::SetUp::pairs),
        "asks": now.is_some_and(|s| matches!(s.met(Need::PairCode), Some(Met::Asks(_)))),
        "set_up": now.map(told::set_up_json),
    }))
}
