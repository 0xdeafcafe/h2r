//! `vr.editor.*`: the VR editor page for agents ([`super::Provider`],
//! registered in [`super::seams`]): the player's Video settings, the headset
//! stream, the orbit of the body view, the weapon and its grip, the key map
//! and the headset recording (docs/apps/studio/vr-editor.md;
//! docs/apps/studio/agent-api/agent-api-pairing.md).
//!
//! The controls leave a request for the window and answer
//! `{requested: true}`, as `vr.bench.*` does; read `vr.editor.status` for the
//! result. The key map is a file, so its `bind`, `reset`, `save` and
//! `cancel` need no game; every other control does and is `REFUSED` with none.
//! `perf` reads saved Performance records and needs no game or window.

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::game_link::{enqueue, need_window};
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::play::pair::Request;
use crate::play::vr_bench::{BenchOp, OrbitPatch};
use crate::play::vr_editor::{EditorOp, KeysOp, RecordOp};
use crate::play::vr_perf;

/// The VR editor provider.
#[derive(Default)]
pub struct VrEditor;

const fn def(
    name: &'static str,
    summary: &'static str,
    params: &'static str,
    result: &'static str,
    example: &'static str,
) -> MethodDef {
    MethodDef { name, summary, params, result, example, planned: None }
}

const METHODS: &[MethodDef] = &[
    def(
        m::VR_EDITOR_STATUS,
        "The VR editor's state: the Video settings read from the game (graphics), the headset stream (on, fps, frames drawn), the body view's orbit and mirror, the weapons and the one equipped with its grip, the key map's rows (slot, input, whether it moved, the slot listening), the headset recording (the game's ring, the last file saved) and the last line. Needs the window or --serve",
        "{}",
        r#"{"graphics":"{read,reading,rows:[{key,label,help,kind,value,shown,apply,pending,locked}]}","stream":"{on,fps,frames}","orbit":"{azimuth_deg,distance_m,height_m}","mirror":"boolean","weapons":"[{name,tag,class}]","equipped":"{name,tag,class}|null","grip":"the game.grip state","keys":"{rows:[{slot,name,does,input,input_name,factory,changed}],listening,dirty,path,applied}","record":"{status,last}","vr":"{on,recordings,picked,replay,shot,quest}","line":"string","error":"boolean"}"#,
        "{}",
    ),
    def(
        m::VR_EDITOR_GRAPHICS,
        "Read the game's Video settings (no params: `settings.list {screen: video}`, the rows Settings > Video is made of), or set one: `key` and `value` (a bool, a number, or a choice's number or name) go through `settings.set`, which saves and applies it as the setting applies. A row `pending` waits for a restart or the next map; a `locked` row was set by a flag or the environment and does not change",
        r#"{"key?":"string","value?":"boolean|number|string"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"key":"graphics.fov","value":90}"#,
    ),
    def(
        m::VR_EDITOR_STREAM,
        "Turn the headset stream on or off and set its rate: while it is on, both eyes are captured (`vr.capture`) at `fps` frames a second (1 to 10) into the editor's headset pane, as long as the game's headset service is on (game.vr enable). `status` reads the frames drawn",
        r#"{"on?":"boolean","fps?":"number, 1 to 10"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"on":true,"fps":4}"#,
    ),
    def(
        m::VR_EDITOR_ORBIT,
        "Turn the third-person body view on or off (the mirror camera) and move its orbit round the player: `azimuth_deg` (left of where the player faces, wraps to -180..180), `distance_m` along the ground (0.8 to 8) and `height_m` of the eye (0.2 to 3). It looks at the chest. The picture is the game's, in the editor's body pane and the Game panel",
        r#"{"on?":"boolean","azimuth_deg?":"number","distance_m?":"number","height_m?":"number"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"on":true,"azimuth_deg":90}"#,
    ),
    def(
        m::VR_EDITOR_WEAPON,
        "Pick the weapon to see held: `weapon` is a name of `vr.bench.weapons` or a `weap` tag path. It is given to player.0 (`sim.give`), and its `content/vr/grips` file opens in the grip inspector, so `game.grip` (drag, undo, save) edits how it is held and the save writes that same grip tag",
        r#"{"weapon":"string"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"weapon":"shotgun"}"#,
    ),
    def(
        m::VR_EDITOR_KEYS,
        "Edit the key map: which Touch input drives each action. `listen {slot}` waits for the next press on the controller (the game's pad, `vr.hands`) and puts the slot on it; `cancel` stops listening; `bind {slot, input}` puts a slot on a named input, the slot that held it taking the one it leaves; `reset {slot?}` puts one slot, or all, back on the headset's own; `save` writes `content/vr/bindings.yaml`. Slots: jump, crouch, fire, reload, melee, grenade, switch_weapon, flashlight, switch_grenades, crouch_alt. Inputs: a, b, x, y, left_grip, right_grip, left_stick, right_stick, left_trigger, right_trigger. A change is sent to the game as `vr.bindings.set` when the game offers it (`keys.applied` says whether it did); bind, reset, cancel and save need no game",
        r#"{"op":"listen|cancel|bind|reset|save","slot?":"string","input?":"string"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"op":"bind","slot":"jump","input":"x"}"#,
    ),
    def(
        m::VR_EDITOR_RECORD,
        "Record and replay the headset's pose stream. The game keeps the last minutes of what the headset posted; `save {name?}` writes that ring to a file (`vr.record.save`) and lists it, `status` reads the ring (`vr.record.status`), `replay {file?, speed?}` feeds a file back through the game's pose path (`vr.replay`: the headset pane, the body view and the hold all follow it) and `stop` ends it and reads the aim error. A replay with no file takes the one just saved or picked",
        r#"{"op":"status|save|replay|stop","name?":"string","file?":"string","speed?":"number, 0.1 to 8"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"op":"save","name":"walk-and-shoot"}"#,
    ),
    def(
        m::VR_EDITOR_PAUSE_MENU,
        "Open the game's own pause menu on the running game (`editor.pause_menu`): the headset has no debug menu and a game Studio holds hides Start from its guest, so this is the one Start press the game's pad gate lets through. The menu opens on the headset's picture as it does on a pad; open it again (or press B on a controller) to close it. `status.line` says what the game answered",
        "{}",
        r#"{"requested":"boolean"}"#,
        "{}",
    ),
    def(
        m::VR_EDITOR_PERF,
        "Read saved VR Performance records (`<data root>/studio/vr-perf/*.jsonl`, written by the Performance view's Record); needs no game. With no `file`, list them, newest first. With `file` (a name from the list, not a path), analyze the whole record: `view` is shaped as `game.vr {op: perf}` answers it (`latest`, `latency` and `bottleneck` are the record's last sample) and `summary` is the Copy button's text",
        r#"{"file?":"string"}"#,
        r#"{"dir?":"string","recordings?":"[{file,bytes}]","truncated?":"boolean","file?":"string","partial_last_line?":"boolean","view?":"object","summary?":"string"}"#,
        "{}",
    ),
];

impl Provider for VrEditor {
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

/// What the window published, shaped for this page.
fn status(app: &App) -> Reply {
    let (w, _) = need_window(app)?;
    let mut v = w["vr_editor"].clone();
    let bench = &w["vr_bench"];
    for k in ["orbit", "mirror", "weapons", "equipped", "source"] {
        v[k] = bench[k].clone();
    }
    v["grip"] = w["grip"].clone();
    let vr = &w["vr"];
    v["vr"] = json!({
        "on": vr["on"], "recordings": vr["recordings"], "picked": vr["picked"],
        "replay": vr["replay"], "shot": vr["shot"], "quest": vr["quest"],
    });
    Ok(v)
}

fn opt_bool(p: &P, k: &str) -> Result<Option<bool>, RpcError> {
    p.get(k)
        .map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, format!("{k} is true or false"))))
        .transpose()
}

/// The saved Performance records, or one of them analyzed.
fn perf(app: &App, p: &P) -> Reply {
    let root = app.data_root();
    let failed = |why: String| err(code::FAILED, why);
    let Some(file) = p.opt_str("file")? else {
        let (found, truncated) = vr_perf::recordings(&root).map_err(failed)?;
        return Ok(json!({
            "dir": vr_perf::recordings_dir(&root).display().to_string(),
            "recordings": found.into_iter().map(|(file, bytes)| json!({"file": file, "bytes": bytes})).collect::<Vec<_>>(),
            "truncated": truncated,
        }));
    };
    if !vr_perf::is_record_name(file) {
        return Err(err(code::INVALID_PARAMS, "file is a record's name from the list (*.jsonl), not a path"));
    }
    let loaded = vr_perf::load(&root, file).map_err(failed)?;
    Ok(json!({
        "file": file,
        "partial_last_line": loaded.partial,
        "view": loaded.perf.view(),
        "summary": loaded.perf.summary(),
    }))
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    if method == m::VR_EDITOR_STATUS {
        return status(app);
    }
    if method == m::VR_EDITOR_PERF {
        return perf(app, p);
    }
    // The key map is a file; the rest act on the game.
    let needs_game = |app: &App| -> Result<(), RpcError> {
        if need_window(app)?.0["state"] == "connected" {
            Ok(())
        } else {
            Err(err(code::REFUSED, "no game session: start or connect a game first"))
        }
    };
    let invalid = |why: &str| err(code::INVALID_PARAMS, why.to_owned());
    let slot = |p: &P| p.str("slot").map(str::to_owned);
    let requests: Vec<Request> = match method {
        m::VR_EDITOR_GRAPHICS => {
            needs_game(app)?;
            let change = match (p.opt_str("key")?, p.get("value")) {
                (None, None) => None,
                (Some(key), Some(value)) => Some((key.to_owned(), value.clone())),
                _ => return Err(invalid("key and value go together: both to set a row, neither to read")),
            };
            vec![Request::VrEditor(EditorOp::Graphics(change))]
        }
        m::VR_EDITOR_PAUSE_MENU => {
            needs_game(app)?;
            vec![Request::VrEditor(EditorOp::PauseMenu)]
        }
        m::VR_EDITOR_STREAM => {
            needs_game(app)?;
            let (on, fps) = (opt_bool(p, "on")?, p.opt_f32("fps")?);
            if on.is_none() && fps.is_none() {
                return Err(invalid("name on or fps"));
            }
            vec![Request::VrEditor(EditorOp::Stream { on, fps })]
        }
        m::VR_EDITOR_ORBIT => {
            needs_game(app)?;
            let patch = OrbitPatch {
                azimuth_deg: p.opt_f32("azimuth_deg")?,
                distance_m: p.opt_f32("distance_m")?,
                height_m: p.opt_f32("height_m")?,
            };
            let on = opt_bool(p, "on")?;
            if on.is_none() && patch == OrbitPatch::default() {
                return Err(invalid("name on, azimuth_deg, distance_m or height_m"));
            }
            let mut v = Vec::new();
            if patch != OrbitPatch::default() {
                v.push(Request::Bench(BenchOp::Orbit(patch)));
            }
            if let Some(on) = on {
                v.push(Request::Bench(BenchOp::Mirror(on)));
            }
            v
        }
        m::VR_EDITOR_WEAPON => {
            needs_game(app)?;
            vec![Request::VrEditor(EditorOp::Weapon(p.str("weapon")?.to_owned()))]
        }
        m::VR_EDITOR_KEYS => {
            let op = match p.str("op")? {
                "listen" => {
                    needs_game(app)?;
                    KeysOp::Listen(slot(p)?)
                }
                "cancel" => KeysOp::Cancel,
                "bind" => KeysOp::Bind { slot: slot(p)?, input: p.str("input")?.to_owned() },
                "reset" => KeysOp::Reset(p.opt_str("slot")?.map(str::to_owned)),
                "save" => KeysOp::Save,
                _ => return Err(invalid("op is listen, cancel, bind, reset or save")),
            };
            vec![Request::VrEditor(EditorOp::Keys(op))]
        }
        m::VR_EDITOR_RECORD => {
            needs_game(app)?;
            let speed = p.opt_f32("speed")?.map(f64::from);
            let file = p.opt_str("file")?.map(str::to_owned);
            match p.str("op")? {
                "status" => vec![Request::VrEditor(EditorOp::Record(RecordOp::Status))],
                "save" => vec![Request::VrEditor(EditorOp::Record(RecordOp::Save(p.opt_str("name")?.map(str::to_owned))))],
                "replay" => vec![Request::Bench(BenchOp::Play { file, speed })],
                "stop" => vec![Request::Bench(BenchOp::Stop)],
                _ => return Err(invalid("op is status, save, replay or stop")),
            }
        }
        _ => return Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    };
    let mut reply = Ok(json!({"requested": true}));
    for r in requests {
        reply = enqueue(app, r);
        if reply.is_err() {
            break;
        }
    }
    reply
}
