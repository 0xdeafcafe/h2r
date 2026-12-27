//! The lipsync editor as the agent API ([`super::Provider`], registered in
//! [`super::seams`]): `lipsync.read`, `lipsync.set` and `lipsync.auto` over
//! `app::lipsync`, the write the Lips screen (`api::lips`) makes too, and
//! `lipsync.face` over `app::lipsync_face`, the face beside it.
//! docs/apps/studio/rich-editors.md, "Lipsync" and "Lipsync face".

use std::path::PathBuf;

use map::TagId;
use serde_json::{Value, json};
use sound_edit::lipsync::{self, AutoOptions, Key};
use studio_proto::{code, method as m};

use super::view::Gpu;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::anim::{AnimError, mouth_weight};
use crate::app::audition::SoundError;
use crate::app::lipsync::AutoSource;
use crate::app::lipsync_face::{FaceView, PORTRAIT_PX};

/// The provider: a GPU for the face, held between calls.
#[derive(Default)]
pub struct Lipsync {
    gpu: Option<Result<Gpu, String>>,
}

const READ: MethodDef = def(
    m::LIPSYNC_READ,
    "A voiced permutation's mouth curve (sound.mouth's) as keys: the fewest (tick, value) points whose straight lines redraw the curve within `tolerance` of full scale (default 0.02), the shape each tick draws as (closed under 0.08, narrow under 0.33, mid under 0.66, open), and whether it is redrawn and not saved. One tick is 1/30 s. `actor` (a biped) chooses whose face the Lips screen shows for the sound (null or \"\" goes back to the one it implies); the reply names the `actor` and why (`chosen`, `dialogue`: a udlg naming the sound that the biped's dialogue_variants name, `path`: its name in the sound's path), and lists the `actors` (the shown map's bipeds and the characters whose unit is one). An unvoiced permutation is refused by name",
    r#"{"tag":"string","range?":"integer","permutation?":"integer","tolerance?":"number (0 to 1)","actor?":"string|null"}"#,
    r#"{"ticks":"integer","hz":30,"keys":"[{tick,value}]","shapes":"string[]","edited":"boolean","actor":"{tag,source}|null","actors":"[{tag,character}]"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster"}"#,
);
const SET: MethodDef = def(
    m::LIPSYNC_SET,
    "Redraw a voiced permutation's mouth curve from keys: `keys` (the whole list, ticks rising, values 0 to 1, straight lines between them and flat past the ends), or one edit of lipsync.read's keys at `tolerance`: `add` {tick, value} (replacing a key at that tick), `remove` (an index) or `move` {index, tick, value} (kept between its neighbours). The curve keeps its stored length; the write is sound.mouth's (one undo step, saved with the map, refused where it refuses). `actor` chooses the face as lipsync.read's does, with or without an edit. Then reads back as lipsync.read (without `actors`), with `written` {ticks, changed, edited} after an edit",
    r#"{"tag":"string","range?":"integer","permutation?":"integer","tolerance?":"number","keys?":"[{tick,value}]","add?":"{tick,value}","remove?":"integer","move?":"{index,tick,value}","actor?":"string|null"}"#,
    r#"{"ticks":"integer","hz":30,"keys":"[{tick,value}]","shapes":"string[]","edited":"boolean","actor":"{tag,source}|null","written?":"{ticks,changed,edited}"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster","add":{"tick":10,"value":0.5}}"#,
);
const AUTO: MethodDef = def(
    m::LIPSYNC_AUTO,
    "Draw a voiced permutation's mouth curve from audio (our own method, not retail's): each 30 Hz tick classed silence, vowel, fricative or closure from its loudness, zero-crossing rate and high-band share (`phonemes`, default true, 8 kHz audio or more), or from loudness alone (the energy fallback, also when the audio is under 8 kHz). `gain` (0 to 4, default 1) scales loudness to aperture and `smoothing` (0 to 0.95, default 0.3) keeps that much of the last tick. The audio is the permutation's own (default), a WAV or FLAC `file`, or a `line` of the Voices batch said for this sound (voice.batch), so a cloned line comes with a curve. The curve keeps its stored length; one sound.mouth write. Then reads back as lipsync.read, with `written`, `method` (phonemes or energy) and how many ticks fell in each class",
    r#"{"tag":"string","range?":"integer","permutation?":"integer","file?":"string","line?":"integer","gain?":"number","smoothing?":"number","phonemes?":"boolean"}"#,
    r#"{"ticks":"integer","hz":30,"keys":"[{tick,value}]","shapes":"string[]","edited":"boolean","written":"{ticks,changed,edited}","method":"phonemes|energy","classes":"{silence,vowel,fricative,closure}"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster","gain":1.5}"#,
);

const FACE: MethodDef = def(
    m::LIPSYNC_FACE,
    "The lipsync face to a PNG outside Git: the actor's head close up, its mouth at the weight a voiced permutation's curve gives at `tick` (or `at_ms`; default the playhead while that permutation plays, else 0), or at a `weight` given in place of the sound. The actor is `actor` (a biped), else the one the window shows for the sound (lipsync.read's `actor`). The mouth moves as the game moves it: the graph's `talk` overlay, frame zero, by the byte over 255 (`drive.kind` talk); a graph with no `talk` turns a node named like `jaw` (`jaw`, `drive.schematic` true: not known from the game); with neither it is drawn unmoved (`none`). `overlay` names another of the graph's animations in place of `talk`. A sound with no mouth ticks is refused. The model faces forward at rest, with separate headwear hidden when the head has geometry. Each region uses its highest detail level, framed on the vertices the head node weights (`framing.by` head_vertices, else head_node, else top), seen from `yaw` and `pitch` (degrees; 0 0 is the front) and `zoom` (default 1). Drawn at twice `size` (default 1080 by 1080) and filtered down: textured on a GPU with ambient and directional lighting, or grey on the CPU without one or with `cpu`",
    r#"{"tag?":"string (a snd!)","range?":"integer","permutation?":"integer","tick?":"integer","at_ms?":"integer","weight?":"number (0 to 1)","actor?":"string","overlay?":"string|integer","yaw?":"number","pitch?":"number","zoom?":"number","size?":"[w,h]","cpu?":"boolean","out?":"string"}"#,
    r#"{"png":"string","width":"integer","height":"integer","drawn":"[w,h]","renderer":"gpu|cpu","covered":"integer","actor":"{tag,source}","weight":"number","tick":"integer|null","ticks":"integer|null","byte":"integer|null","drive":"{kind,what,schematic}","base":"string|null","framing":"{by,node}","notes":"string[]"}"#,
    r#"{"actor":"bipd:invented\\stickman","weight":0.5,"overlay":"combat:arm_over","cpu":true,"size":[64,64],"out":"$OUT/lipsync-face.png"}"#,
);

fn failed(e: SoundError) -> agent_proto::RpcError {
    match e {
        SoundError::Refused(m) => err(code::REFUSED, m),
        SoundError::Failed(m) => err(code::FAILED, m),
    }
}

fn anim_failed(e: AnimError) -> agent_proto::RpcError {
    match e {
        AnimError::Refused(m) => err(code::REFUSED, m),
        AnimError::Failed(m) => err(code::FAILED, m),
    }
}

/// A tag's `group:path`, as the API names tags.
fn tag_name(app: &App, id: TagId) -> Value {
    app.shown_tags().tag(id).map_or(Value::Null, |t| {
        json!(format!("{}:{}", tags::defs::fourcc_text(t.group), t.name))
    })
}

/// The actor shown for `sound` and why.
fn actor_json(app: &App, sound: TagId) -> Value {
    app.lipsync_actor(sound).map_or(Value::Null, |(id, why)| {
        json!({"tag": tag_name(app, id), "source": why.name()})
    })
}

/// A tag param as a tag of the shown map.
fn tag_param(app: &mut App, v: &Value) -> Result<TagId, agent_proto::RpcError> {
    super::tag_fields::resolve(app, &P(&json!({ "tag": v })))
}

/// `actor`: choose the face for `sound`; null or "" goes back to the one
/// the sound implies. Absent changes nothing.
fn choose(app: &mut App, sound: TagId, p: &P) -> Result<(), agent_proto::RpcError> {
    let Some(v) = p.0.get("actor") else {
        return Ok(());
    };
    let actor = match v {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        v => Some(tag_param(app, v)?),
    };
    app.lipsync_choose_actor(sound, actor)
        .map_err(|e| err(code::REFUSED, e))
}

struct Slot {
    id: TagId,
    range: usize,
    permutation: usize,
    tolerance: Option<f32>,
}

fn slot(app: &mut App, p: &P) -> Result<Slot, agent_proto::RpcError> {
    let id = super::tag_fields::resolve(app, p)?;
    let tolerance = p.opt_f32("tolerance")?;
    if tolerance.is_some_and(|t| !(0.0..=1.0).contains(&t)) {
        return Err(err(code::INVALID_PARAMS, "tolerance: 0 to 1"));
    }
    Ok(Slot {
        id,
        range: p.opt_usize("range")?.unwrap_or(0),
        permutation: p.opt_usize("permutation")?.unwrap_or(0),
        tolerance,
    })
}

fn reply(app: &mut App, s: &Slot) -> Reply {
    let l = app
        .lipsync_read(s.id, s.range, s.permutation, s.tolerance)
        .map_err(failed)?;
    Ok(json!({
        "ticks": l.curve.len(),
        "hz": lipsync::HZ,
        "keys": l.keys,
        "shapes": l.shapes.iter().map(|s| s.name()).collect::<Vec<_>>(),
        "edited": l.edited,
        "actor": actor_json(app, s.id),
    }))
}

fn read(app: &mut App, p: &P) -> Reply {
    let s = slot(app, p)?;
    choose(app, s.id, p)?;
    let mut out = reply(app, &s)?;
    out["actors"] = app
        .lipsync_actors()
        .iter()
        .map(|a| {
            json!({
                "tag": format!("bipd:{}", a.name),
                "character": a.character.as_ref().map(|c| format!("char:{c}")),
            })
        })
        .collect();
    Ok(out)
}

fn key_of(v: &Value, what: &str) -> Result<Key, agent_proto::RpcError> {
    serde_json::from_value::<Key>(v.clone())
        .map_err(|e| err(code::INVALID_PARAMS, format!("{what}: {{tick, value}}: {e}")))
}

fn set(app: &mut App, p: &P) -> Reply {
    let s = slot(app, p)?;
    let given = ["keys", "add", "remove", "move"].iter().filter(|k| p.has(k)).count();
    if given == 0 && p.0.get("actor").is_some() {
        choose(app, s.id, p)?;
        return reply(app, &s);
    }
    if given != 1 {
        return Err(err(code::INVALID_PARAMS, "give one of keys, add, remove and move (or actor alone)"));
    }
    choose(app, s.id, p)?;
    let bad = |e: String| err(code::INVALID_PARAMS, e);
    let keys = if let Some(v) = p.get("keys") {
        v.as_array()
            .ok_or_else(|| bad("keys: a list of {tick, value}".into()))?
            .iter()
            .map(|k| key_of(k, "keys"))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        let mut keys = app
            .lipsync_read(s.id, s.range, s.permutation, s.tolerance)
            .map_err(failed)?
            .keys;
        if let Some(v) = p.get("add") {
            lipsync::add_key(&mut keys, key_of(v, "add")?).map_err(bad)?;
        } else if p.has("remove") {
            lipsync::remove_key(&mut keys, p.usize("remove")?).map_err(bad)?;
        } else if let Some(v) = p.get("move") {
            let q = P(v);
            let index = q.usize("index")?;
            let tick = q.usize("tick")?;
            let value = q.opt_f32("value")?.ok_or_else(|| bad("move: value is required".into()))?;
            lipsync::move_key(&mut keys, index, tick, value).map_err(bad)?;
        }
        keys
    };
    let w = app
        .lipsync_set(s.id, s.range, s.permutation, &keys)
        .map_err(failed)?;
    let mut out = reply(app, &s)?;
    out["written"] = json!({"ticks": w.ticks, "changed": w.changed, "edited": w.edited});
    Ok(out)
}

fn auto(app: &mut App, p: &P) -> Reply {
    let s = slot(app, p)?;
    let source = match (p.opt_str("file")?, p.opt_u64("line")?) {
        (Some(_), Some(_)) => return Err(err(code::INVALID_PARAMS, "give file or line, not both")),
        (Some(f), None) => AutoSource::File(PathBuf::from(f)),
        (None, Some(l)) => AutoSource::Line(l),
        (None, None) => AutoSource::Sound,
    };
    let options = AutoOptions {
        gain: p.opt_f32("gain")?.unwrap_or(1.0),
        smoothing: p.opt_f32("smoothing")?.unwrap_or(0.3),
        phonemes: if p.has("phonemes") { p.bool("phonemes")? } else { true },
    };
    let (w, a) = app
        .lipsync_auto(s.id, s.range, s.permutation, &source, &options)
        .map_err(failed)?;
    let count = |c: lipsync::Class| a.classes.iter().filter(|&&k| k == c).count();
    let mut out = reply(app, &s)?;
    out["written"] = json!({"ticks": w.ticks, "changed": w.changed, "edited": w.edited});
    out["method"] = json!(a.method);
    out["classes"] = json!({
        "silence": count(lipsync::Class::Silence),
        "vowel": count(lipsync::Class::Vowel),
        "fricative": count(lipsync::Class::Fricative),
        "closure": count(lipsync::Class::Closure),
    });
    Ok(out)
}

/// The `overlay` param as an index into `actor`'s graph's animations: a
/// name or the index itself.
fn overlay(app: &mut App, actor: TagId, want: &Value) -> Result<usize, agent_proto::RpcError> {
    let graph = app.face_graph(actor).map_err(anim_failed)?;
    let info = app.anim_info(graph).map_err(anim_failed)?;
    let found = match want {
        Value::String(s) => info.animations.iter().position(|a| &a.name == s),
        Value::Number(n) => n
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .filter(|&i| i < info.animations.len()),
        _ => None,
    };
    found.ok_or_else(|| err(code::REFUSED, format!("overlay: the actor's graph has no animation {want}")))
}

/// `size`: `[w, h]`, default 1080 by 1080.
fn face_size(p: &P) -> Result<[u32; 2], agent_proto::RpcError> {
    if p.has("size") { super::models::size(p) } else { Ok([PORTRAIT_PX; 2]) }
}

impl Lipsync {
    /// `lipsync.face`: the weight (from the sound or given), the actor,
    /// and the face drawn to a PNG.
    fn face(&mut self, app: &mut App, p: &P) -> Reply {
        let given = p.opt_f32("weight")?;
        let (weight, sound, at) = match (p.has("tag"), given) {
            (true, Some(_)) => return Err(err(code::INVALID_PARAMS, "tag and weight cannot be combined")),
            (false, None) => return Err(err(code::INVALID_PARAMS, "tag (a sound) or weight is needed")),
            (false, Some(w)) => {
                if !(0.0..=1.0).contains(&w) {
                    return Err(err(code::INVALID_PARAMS, "weight: a number from 0 to 1"));
                }
                (w, None, None)
            }
            (true, None) => {
                let s = slot(app, p)?;
                let ms = match (p.opt_usize("tick")?, p.opt_u64("at_ms")?) {
                    (Some(_), Some(_)) => return Err(err(code::INVALID_PARAMS, "give tick or at_ms, not both")),
                    // The tick's first millisecond, which samples back to it.
                    (Some(t), None) => (t as u64 * 1000).div_ceil(u64::from(lipsync::HZ)),
                    (None, Some(ms)) => ms,
                    (None, None) => {
                        let st = app.sound_state();
                        let here = st.playing && st.tag == Some(s.id) && (st.range, st.permutation) == (s.range, s.permutation);
                        if here { st.position_ms } else { 0 }
                    }
                };
                let curve = app.sound_mouth(s.id, s.range, s.permutation).map_err(failed)?;
                let curve = curve.filter(|c| !c.is_empty()).ok_or_else(|| {
                    err(code::REFUSED, format!("Range {}, take {} has no mouth track", s.range, s.permutation))
                })?;
                let w = mouth_weight(&curve, ms);
                (w.weight, Some(s.id), Some((ms, w)))
            }
        };
        let (actor, source) = match p.get("actor") {
            Some(v) => (tag_param(app, v)?, json!("given")),
            None => match sound.and_then(|id| app.lipsync_actor(id)) {
                Some((id, why)) => (id, json!(why.name())),
                None => {
                    return Err(err(
                        code::REFUSED,
                        "no actor: give `actor` (a biped), or choose one for the sound (lipsync.set actor)",
                    ));
                }
            },
        };
        let overlay = match p.get("overlay") {
            Some(v) => Some(overlay(app, actor, v)?),
            None => None,
        };
        let view = FaceView {
            yaw: p.opt_f32("yaw")?.map_or(FaceView::default().yaw, f32::to_radians),
            pitch: p.opt_f32("pitch")?.map_or(FaceView::default().pitch, f32::to_radians),
            zoom: p.opt_f32("zoom")?.unwrap_or(1.0),
        };
        if !(view.zoom > 0.0 && view.zoom.is_finite()) {
            return Err(err(code::INVALID_PARAMS, "zoom: a number over 0"));
        }
        let size = face_size(p)?;
        let cpu = p.has("cpu") && p.bool("cpu")?;
        let mut notes = Vec::new();
        let gpu = if cpu {
            None
        } else {
            match self.gpu.get_or_insert_with(|| Gpu::new().map_err(|e| format!("{e:#}"))) {
                Ok(g) => Some((&g.device, &g.queue)),
                Err(e) => {
                    notes.push(format!("no renderer here ({e}): drawn on the CPU"));
                    None
                }
            }
        };
        let shot = app
            .lipsync_face(actor, weight, overlay, &view, size, gpu)
            .map_err(anim_failed)?;
        notes.extend(shot.notes.iter().cloned());
        let png = match p.opt_str("out")? {
            Some(o) => PathBuf::from(o),
            None => {
                let stem = app
                    .shown_tags()
                    .tag(actor)
                    .map_or_else(|| format!("{:08x}", actor.0), |t| crate::app::lipsync_face::leaf(&t.name).to_owned());
                let at = match at {
                    Some((_, w)) => format!("t{}", w.tick),
                    None => format!("w{weight:.3}"),
                };
                studio_proto::output_dir().join("lipsync-face").join(format!("{stem}_{at}.png"))
            }
        };
        super::docs::outside_git(&png)?;
        crate::headless::write_png(&png, &shot.rgba, shot.width, shot.height)
            .map_err(|e| err(code::FAILED, format!("{}: {e:#}", png.display())))?;
        let drive = &shot.face.drive;
        Ok(json!({
            "png": png.display().to_string(),
            "width": shot.width,
            "height": shot.height,
            "drawn": shot.drawn,
            "renderer": if shot.gpu { "gpu" } else { "cpu" },
            "covered": shot.covered(),
            "actor": {"tag": tag_name(app, actor), "source": source},
            "weight": shot.face.weight,
            "at_ms": at.map(|a| a.0),
            "tick": at.map(|a| a.1.tick),
            "ticks": at.map(|a| a.1.ticks),
            "byte": at.and_then(|a| a.1.byte),
            "voiced": true,
            "drive": {"kind": drive.kind(), "what": shot.face.talk, "schematic": drive.schematic()},
            "base": shot.face.base,
            "framing": {"by": shot.framing.kind(), "node": shot.framing.node()},
            "notes": notes,
        }))
    }
}

impl Provider for Lipsync {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, SET, AUTO, FACE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::LIPSYNC_READ => read(app, &p),
            m::LIPSYNC_FACE => self.face(app, &p),
            m::LIPSYNC_SET => set(app, &p),
            m::LIPSYNC_AUTO => auto(app, &p),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests;
