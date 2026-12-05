//! `vr.bench.*`: the Game panel's VR bench for agents ([`super::Provider`],
//! registered in [`super::seams`]): give a weapon, put the mirror camera on,
//! pick the motion, change and save the hold, swap A and B, and give and read
//! verdicts (docs/apps/studio/game-view.md, "VR bench";
//! docs/apps/studio/agent-api/agent-api-pairing.md).
//!
//! The controls leave a request for the window and answer
//! `{requested: true}`, as `game.vr` does; read `vr.bench.status` for the
//! result. The reads need the window or `--serve`, and `vr.bench.verdicts`
//! reads the file.

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::game_link::{enqueue, need_window};
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::play::pair::Request;
use crate::play::vr_bench::{Ab, BenchOp, Choice, Class, HoldPatch, Slot, SourceMode};

/// The bench provider.
#[derive(Default)]
pub struct VrBench;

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
        m::VR_BENCH_STATUS,
        "The VR bench's state: the weapons, the one equipped, the mirror camera, the motion source and replay, the weapon class and its two hold sets (a, b), which is in force, the verdicts file and the last line the section shows. Needs the window or --serve",
        "{}",
        r#"{"weapons":"[{name,tag,class}]","equipped":"{name,tag,class}|null","mirror":"boolean","source":"{mode,file,speed,playing}","tuning_read":"boolean","class":"one_hand|two_hand|shoulder","active":"a|b|null","a":"hold|null","b":"hold|null","in_force":"hold|null","verdicts":"path|null","line":"string","error":"boolean"}"#,
        "{}",
    ),
    def(
        m::VR_BENCH_WEAPONS,
        "The weapons the bench can give: one per `content/vr/grips` item, with the weapon tag path and its class (one_hand, two_hand, or shoulder when its grip has a shoulder contact). Needs the window or --serve",
        "{}",
        r#"{"weapons":"[{name,tag,class}]"}"#,
        "{}",
    ),
    def(
        m::VR_BENCH_GIVE,
        "Give a weapon to player.0 (sim.give; refused in co-op as sim.give is) and make its class the one the hold applies to. `weapon` is a name from vr.bench.weapons or a `weap` tag path. The hold in force for the class is sent once the weapon is given",
        r#"{"weapon":"string"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"weapon":"shotgun"}"#,
    ),
    def(
        m::VR_BENCH_MIRROR,
        "Put the mirror camera on or off: a third-person render.view that follows the player's unit, 2.5 m away front-left, so the picture shows the body and the hands on the gun. Off sends render.view {reset: true}. While it is on the Game panel's own camera sends nothing",
        r#"{"on":"boolean"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"on":true}"#,
    ),
    def(
        m::VR_BENCH_SOURCE,
        "Pick where the hands' motion comes from: `live` (the headset), `replay` (a recording of vr.recordings; `file` and `speed` are kept for vr.bench.replay) or `none`. Leaving replay stops a running replay",
        r#"{"mode":"live|replay|none","file?":"string","speed?":"number, 0.1 to 8"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"mode":"live"}"#,
    ),
    def(
        m::VR_BENCH_REPLAY,
        "Play or stop the replay (vr.replay with a speed, vr.replay.stop). `play` takes `file` and `speed`, else the ones kept, else the Game panel's pick, and makes replay the source",
        r#"{"op":"play|stop","file?":"string","speed?":"number, 0.1 to 8"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"op":"stop"}"#,
    ),
    def(
        m::VR_BENCH_HOLD,
        "Change the hold of a weapon class and send it at once (vr.tuning.set: the whole tuning, the game's own with these five fields replaced; the first call reads vr.tuning). Fields: support_in_m and support_out_m (the support hand holds fully within in, not at all beyond out), shoulder [forward, out, up] (world units), damping_cutoff_hz and damping_beta (the aim filter). It edits the set in force, or `slot`; `class` defaults to the equipped weapon's. At least one field is required",
        r#"{"class?":"one_hand|two_hand|shoulder","slot?":"a|b","support_in_m?":"number","support_out_m?":"number","shoulder?":"[number, number, number]","damping_cutoff_hz?":"number","damping_beta?":"number"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"support_in_m":0.1}"#,
    ),
    def(
        m::VR_BENCH_SAVE,
        "Write the hold in force for the equipped class into content/vr/tuning.vr.yaml, every other line and comment kept. The item holds one set: saving another class replaces these values",
        "{}",
        r#"{"requested":"boolean"}"#,
        "{}",
    ),
    def(
        m::VR_BENCH_AB,
        "Swap the two hold sets of the equipped class: `toggle` puts the other in force, `show {slot}` a given one, `copy {from, to}` makes one a copy of the other (it is sent only when it is the one in force). The set in force is sent with vr.tuning.set",
        r#"{"op":"toggle|show|copy","slot?":"a|b, for show","from?":"a|b","to?":"a|b"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"op":"toggle"}"#,
    ),
    def(
        m::VR_BENCH_VERDICT,
        "Judge the hold in force against the other set: better, same or worse. One line `{weapon, class, a, b, active, choice, note?, recording, t}` (t in milliseconds since the epoch) is appended to content/vr/bench/verdicts.jsonl",
        r#"{"choice":"better|same|worse","note?":"string"}"#,
        r#"{"requested":"boolean"}"#,
        r#"{"choice":"better"}"#,
    ),
    def(
        m::VR_BENCH_VERDICTS,
        "Read the verdicts file, oldest first: `weapon` keeps one weapon's, `since` keeps those after a `t`, `limit` the newest few",
        r#"{"weapon?":"string","since?":"integer","limit?":"integer"}"#,
        r#"{"path":"string|null","count":"integer","verdicts":"[{weapon,class,a,b,active,choice,note?,recording,t}]"}"#,
        "{}",
    ),
];

impl Provider for VrBench {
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

fn bench(app: &App) -> Result<Value, RpcError> {
    Ok(need_window(app)?.0["vr_bench"].clone())
}

fn slot(p: &P, k: &str) -> Result<Option<Slot>, RpcError> {
    p.opt_str(k)?
        .map(|s| Slot::parse(s).ok_or_else(|| err(code::INVALID_PARAMS, format!("{k} is a or b"))))
        .transpose()
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    // Every control acts on the game: refuse at once with none.
    let connected = |app: &App| -> Result<(), RpcError> {
        if need_window(app)?.0["state"] == "connected" {
            Ok(())
        } else {
            Err(err(code::REFUSED, "no game session: start or connect a game first"))
        }
    };
    let op = match method {
        m::VR_BENCH_STATUS => return bench(app),
        m::VR_BENCH_WEAPONS => return Ok(json!({"weapons": bench(app)?["weapons"]})),
        m::VR_BENCH_VERDICTS => return verdicts(app, p),
        m::VR_BENCH_GIVE => BenchOp::Give(p.str("weapon")?.to_owned()),
        m::VR_BENCH_MIRROR => BenchOp::Mirror(p.bool("on")?),
        m::VR_BENCH_SOURCE => {
            let mode = SourceMode::parse(p.str("mode")?)
                .ok_or_else(|| err(code::INVALID_PARAMS, "mode is live, replay or none"))?;
            BenchOp::Source { mode, file: p.opt_str("file")?.map(str::to_owned), speed: speed(p)? }
        }
        m::VR_BENCH_REPLAY => match p.str("op")? {
            "play" => BenchOp::Play { file: p.opt_str("file")?.map(str::to_owned), speed: speed(p)? },
            "stop" => BenchOp::Stop,
            _ => return Err(err(code::INVALID_PARAMS, "op is play or stop")),
        },
        m::VR_BENCH_HOLD => {
            let class = p
                .opt_str("class")?
                .map(|c| Class::parse(c).ok_or_else(|| err(code::INVALID_PARAMS, "class is one_hand, two_hand or shoulder")))
                .transpose()?;
            let patch = HoldPatch {
                support_in_m: p.opt_f32("support_in_m")?,
                support_out_m: p.opt_f32("support_out_m")?,
                shoulder: p.opt_vec3("shoulder")?,
                damping_cutoff_hz: p.opt_f32("damping_cutoff_hz")?,
                damping_beta: p.opt_f32("damping_beta")?,
            };
            if patch == HoldPatch::default() {
                return Err(err(code::INVALID_PARAMS, "name at least one of support_in_m, support_out_m, shoulder, damping_cutoff_hz, damping_beta"));
            }
            BenchOp::Hold { class, slot: slot(p, "slot")?, patch }
        }
        m::VR_BENCH_SAVE => BenchOp::Save,
        m::VR_BENCH_AB => BenchOp::Ab(match p.str("op")? {
            "toggle" => Ab::Toggle,
            "show" => Ab::Show(slot(p, "slot")?.ok_or_else(|| err(code::INVALID_PARAMS, "show needs slot: a or b"))?),
            "copy" => {
                let (from, to) = (slot(p, "from")?, slot(p, "to")?);
                match (from, to) {
                    (Some(from), Some(to)) if from != to => Ab::Copy { from, to },
                    _ => return Err(err(code::INVALID_PARAMS, "copy needs from and to: a and b, one each")),
                }
            }
            _ => return Err(err(code::INVALID_PARAMS, "op is toggle, show or copy")),
        }),
        m::VR_BENCH_VERDICT => BenchOp::Verdict {
            choice: Choice::parse(p.str("choice")?)
                .ok_or_else(|| err(code::INVALID_PARAMS, "choice is better, same or worse"))?,
            note: p.opt_str("note")?.map(str::to_owned),
        },
        _ => return Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    };
    connected(app)?;
    enqueue(app, Request::Bench(op))
}

fn speed(p: &P) -> Result<Option<f64>, RpcError> {
    p.get("speed")
        .map(|v| {
            v.as_f64()
                .filter(|s| s.is_finite() && *s > 0.0)
                .ok_or_else(|| err(code::INVALID_PARAMS, "speed is a number above 0"))
        })
        .transpose()
}

/// The verdicts file's lines, oldest first.
fn verdicts(app: &App, p: &P) -> Reply {
    let state = bench(app)?;
    let path = state["verdicts"].as_str().map(std::path::PathBuf::from);
    let weapon = p.opt_str("weapon")?;
    let since = p.opt_u64("since")?;
    let limit = p.opt_usize("limit")?;
    let text = path.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    let mut lines: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| weapon.is_none_or(|w| v["weapon"] == w))
        .filter(|v| since.is_none_or(|s| v["t"].as_u64().is_some_and(|t| t > s)))
        .collect();
    if let Some(limit) = limit {
        lines = lines.split_off(lines.len().saturating_sub(limit));
    }
    Ok(json!({"path": path, "count": lines.len(), "verdicts": lines}))
}
