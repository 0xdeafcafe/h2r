//! The mouth: a character's shapes, a line's audio as shapes over time,
//! the keys a line keeps and the clip they make
//! (docs/tools/anim-edit/animation-documents.md, "The mouth").

use std::path::PathBuf;

use anim_edit::mouth::{Amounts, MouthKeys, Shape};
use map::TagId;
use serde_json::{Value, json};
use sound_edit::lipsync::{self, Class};
use sound_edit::mouth::{Options, hear};
use sound_edit::{Mouth, Wave};
use studio_proto::{code, method as m};

use super::edit::{doc_summary, node_index};
use super::{MethodDef, P, Reply, anim_tag, def, err, failed};
use crate::App;
use crate::app::anim::{ShapeFrom, shape_action};
use crate::app::assets::CopyRefusal;
use crate::app::audition::{SoundError, wave_of};
use crate::app::lipsync::{TOLERANCE, read_wave};
use crate::app::sound_edit::{self as files, Opened};

pub(super) const SHAPES: MethodDef = def(
    m::ANIM_MOUTH_SHAPES,
    "The mouth shapes a character has: closed, open, round, teeth and wide, each frame 0 of an overlay clip of its graph that plays as mouth_<shape> (mode combat, any class and type, each exact then any, as talk is found). A draft of that name stands for it until it is in the map. open without one is the talk overlay, or the jaw bone turned; any other without one shows as open, by jaw. jaw is how far the shape opens the jaw, of open: measured where both are posed and there is a jaw bone, else the usual. With set, what an open document shows at a frame is kept as a shape first, one undo step of the clip that holds it (a new draft when none does; save it with anim.save under the row's action): the bones under the head, or bones. A base clip is compared with model's rest",
    r#"{"tag":"string (a jmad)","set?":{"shape":"closed|open|round|teeth|wide","doc":"integer","frame?":"number (default 0)","bones?":"[string|integer]","model?":"string"}}"#,
    r#"{"tag":"string","set?":"integer (the document the shape is in)","shapes":"[{shape,action,from:draft|clip|talk|jaw|none,what,doc:integer|null,bones:[string],jaw}]"}"#,
    r#"{"tag":"jmad:invented\\stickman"}"#,
);

pub(super) const AUTO: MethodDef = def(
    m::ANIM_MOUTH_AUTO,
    "Mouth shapes over time from a line's audio, as keys to finish by hand; nothing is written (anim.mouth.keys keeps them, anim.mouth.clip makes a clip). A vowel is open, wide or round by its first two resonances and as strong as it is loud, a hiss is teeth or a little wide, and the silent tick before a voice is closed. Ours, not retail's method; audio under 8 kHz gives open alone by loudness (method energy). The line is a sound of the map (tag, range, permutation), a package's (package, source, permutation, through its edits) or a WAV or FLAC file",
    r#"{"tag?":"string (a snd!)","range?":"integer (with tag)","permutation?":"integer","package?":"string (with source)","source?":"string (the sound item's WAV)","file?":"string","gain?":"number (0 to 4, default 1)","smoothing?":"number (0 to 0.95, default 0.3)","tolerance?":"number (0 to 1, default 0.05: how far the lines between keys may pass from a tick)"}"#,
    r#"{"ticks":"integer","hz":30,"mouth":"{closed|open|round|teeth|wide: number|{keys:[{at,value,ease?}]}}","method":"shapes|energy","classes":"{silence,vowel,fricative,closure}"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster"}"#,
);

pub(super) const KEYS: MethodDef = def(
    m::ANIM_MOUTH_KEYS,
    "Read a line's mouth as keys by shape, or write it with mouth. at is in ticks, 30 a second, from the line's first sample, value is 0 to 1, and a shape left out is 0. A package's sound (package, source, permutation) keeps the keys in its .sound.yaml and the build writes the jaw's curve from them; null there makes the line unvoiced. A sound of the open map (tag, range, permutation) keeps the jaw's curve alone, so its keys come back as open: the write is sound.mouth's (one undo step, at the stored length), with each shape opening the jaw by the character's own amount when graph is given",
    r#"{"tag?":"string (a snd!)","range?":"integer (with tag)","permutation?":"integer","package?":"string (with source)","source?":"string (the sound item's WAV)","mouth?":"{closed|open|round|teeth|wide: number|{keys:[{at,value,ease?}]}}|null","graph?":"string (a jmad, with tag and mouth)"}"#,
    r#"{"ticks":"integer","hz":30,"mouth":"{shape: number|{keys}}|null (unvoiced)","keeps":"keys|jaw","changed":"boolean"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster","mouth":{"open":{"keys":[{"at":0,"value":0},{"at":10,"value":0.8}]},"closed":{"keys":[{"at":20,"value":0},{"at":22,"value":1}]}}}"#,
);

pub(super) const CLIP: MethodDef = def(
    m::ANIM_MOUTH_CLIP,
    "Make a draft overlay clip of a line's mouth with the character's own shapes (anim.mouth.shapes), one frame a tick, to lay over what the character does (anim.clip.layers) or save (anim.save)",
    r#"{"tag":"string (a jmad)","name":"string","mouth":"{closed|open|round|teeth|wide: number|{keys:[{at,value,ease?}]}}","ticks?":"integer (default to the last key)"}"#,
    r#"{"doc":"integer","name":"string","frames":"integer","nodes":"integer","revision":"integer"}"#,
    r#"{"tag":"jmad:invented\\stickman","name":"hello","mouth":{"open":{"keys":[{"at":0,"value":0},{"at":5,"value":1},{"at":10,"value":0}]}}}"#,
);

fn invalid(message: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, message)
}

fn sound_failed(e: SoundError) -> agent_proto::RpcError {
    match e {
        SoundError::Refused(m) => err(code::REFUSED, m),
        SoundError::Failed(m) => err(code::FAILED, m),
    }
}

fn package_failed(e: CopyRefusal) -> agent_proto::RpcError {
    match e {
        CopyRefusal::Params(m) => invalid(m),
        CopyRefusal::Refused(m) => err(code::REFUSED, m),
        CopyRefusal::Failed(m) => err(code::FAILED, m),
    }
}

pub(super) fn shapes(app: &mut App, p: &P) -> Reply {
    let tag = anim_tag(app, p)?;
    let set = match p.get("set") {
        Some(set) => Some(keep(app, tag, &P(set))?),
        None => None,
    };
    let shapes = app.anim_mouth_shapes(tag).map_err(failed)?;
    let rows: Vec<Value> = shapes
        .rows
        .iter()
        .map(|row| {
            let doc = match row.from {
                ShapeFrom::Draft(doc) => Some(doc),
                ShapeFrom::Clip(index) => app.anim_opened(tag, index),
                _ => None,
            };
            json!({
                "shape": row.shape,
                "action": shape_action(row.shape),
                "from": row.from.name(),
                "what": row.what,
                "doc": doc,
                "bones": row.bones,
                "jaw": row.jaw,
            })
        })
        .collect();
    let mut out = json!({"tag": p.str("tag")?, "shapes": rows});
    if let Some(doc) = set {
        out["set"] = json!(doc);
    }
    Ok(out)
}

/// `set` of [`SHAPES`].
fn keep(app: &mut App, tag: TagId, p: &P) -> Result<u64, agent_proto::RpcError> {
    let name = p.str("shape")?;
    let shape = Shape::parse(name).ok_or_else(|| {
        let all = Shape::ALL.map(Shape::name).join(", ");
        invalid(format!("shape {name:?}: {all}"))
    })?;
    let doc = p.u64("doc")?;
    let bones = match p.get("bones") {
        None => None,
        Some(list) => {
            let clip = app.anim_doc(doc).map_err(failed)?;
            let list = list
                .as_array()
                .ok_or_else(|| invalid("bones: expected a list of names or indices"))?;
            let bones = list.iter().map(|b| node_index(clip, b));
            Some(bones.collect::<Result<Vec<_>, _>>()?)
        }
    };
    let frame = p.opt_f32("frame")?.unwrap_or(0.0);
    let model = p.opt_str("model")?;
    app.anim_mouth_keep(tag, shape, doc, frame, bones.as_deref(), model)
        .map_err(failed)
}

/// Where a line is.
enum Line {
    Map {
        id: TagId,
        range: usize,
        permutation: usize,
    },
    Package {
        sound: Box<Opened>,
        permutation: Option<usize>,
    },
    File(PathBuf),
}

fn line(app: &mut App, p: &P) -> Result<Line, agent_proto::RpcError> {
    let mut given = ["tag", "source", "file"].into_iter().filter(|k| p.has(k));
    let (Some(one), None) = (given.next(), given.next()) else {
        return Err(invalid(
            "a line is one of tag, package with source, or file",
        ));
    };
    if one != "tag" && p.has("range") {
        return Err(invalid("range belongs with tag"));
    }
    let permutation = p.opt_usize("permutation")?;
    Ok(match one {
        "tag" => Line::Map {
            id: super::super::tag_fields::resolve(app, p)?,
            range: p.opt_usize("range")?.unwrap_or(0),
            permutation: permutation.unwrap_or(0),
        },
        "source" => {
            let sound = files::open(&app.data_root(), p.str("package")?, p.str("source")?);
            Line::Package {
                sound: Box::new(sound.map_err(package_failed)?),
                permutation,
            }
        }
        _ => Line::File(PathBuf::from(p.str("file")?)),
    })
}

/// A line's audio and how many ticks its mouth has.
fn audio(app: &mut App, line: &Line) -> Result<(Wave, usize), agent_proto::RpcError> {
    let length = |w: Wave| {
        let ticks = lipsync::ticks(w.frames(), w.rate);
        (w, ticks)
    };
    Ok(match line {
        Line::Map {
            id,
            range,
            permutation,
        } => {
            let clip = app.sound_clip(*id, *range, *permutation);
            let (wave, ticks) = length(wave_of(&*clip.map_err(sound_failed)?));
            // A voiced line's curve has a length of its own.
            let curve = app.sound_mouth(*id, *range, *permutation);
            let curve = curve.map_err(sound_failed)?;
            (wave, curve.map_or(ticks, |c| c.len()))
        }
        Line::Package { sound, permutation } => {
            length(sound.rendered(*permutation, None).map_err(package_failed)?)
        }
        Line::File(path) => length(read_wave(path).map_err(sound_failed)?),
    })
}

pub(super) fn auto(app: &mut App, p: &P) -> Reply {
    let how = Options::default();
    let how = Options {
        gain: p.opt_f32("gain")?.unwrap_or(how.gain),
        smoothing: p.opt_f32("smoothing")?.unwrap_or(how.smoothing),
        tolerance: p.opt_f32("tolerance")?.map_or(how.tolerance, f64::from),
    };
    let line = line(app, p)?;
    let (wave, ticks) = audio(app, &line)?;
    let heard = hear(&wave, ticks, &how).map_err(invalid)?;
    let count = |class: Class| heard.classes.iter().filter(|c| **c == class).count();
    Ok(json!({
        "ticks": ticks,
        "hz": lipsync::HZ,
        "mouth": heard.keys,
        "method": heard.method,
        "classes": {
            "silence": count(Class::Silence),
            "vowel": count(Class::Vowel),
            "fricative": count(Class::Fricative),
            "closure": count(Class::Closure),
        },
    }))
}

fn mouth_of(value: &Value) -> Result<MouthKeys, agent_proto::RpcError> {
    serde_json::from_value(value.clone()).map_err(|e| invalid(format!("mouth: {e}")))
}

/// The game's bytes as keys to show.
fn shown(curve: &[u8]) -> Result<MouthKeys, agent_proto::RpcError> {
    MouthKeys::from_bytes(curve, f64::from(TOLERANCE)).map_err(|e| err(code::FAILED, e.to_string()))
}

pub(super) fn keys(app: &mut App, p: &P) -> Reply {
    // A null says something here: the line is unvoiced.
    let mouth = match p.0.get("mouth") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(value) => Some(Some(mouth_of(value)?)),
    };
    let line = line(app, p)?;
    if p.has("graph") && !matches!((&line, &mouth), (Line::Map { .. }, Some(Some(_)))) {
        return Err(invalid("graph belongs with tag and mouth"));
    }
    match line {
        Line::File(_) => Err(invalid(
            "a file keeps no mouth: give tag, or package and source",
        )),
        Line::Map {
            id,
            range,
            permutation,
        } => {
            let changed = match mouth {
                None => false,
                Some(None) => {
                    return Err(err(
                        code::REFUSED,
                        "a sound of the map stays voiced: write {} for a closed mouth",
                    ));
                }
                Some(Some(mouth)) => {
                    let jaw = match p.get("graph") {
                        None => Amounts::JAW,
                        Some(graph) => {
                            let graph = anim_tag(app, &P(&json!({ "tag": graph })))?;
                            let shapes = app.anim_mouth_shapes(graph).map_err(failed)?;
                            let mut jaw = Amounts::default();
                            for row in &shapes.rows {
                                jaw.set(row.shape, row.jaw);
                            }
                            jaw
                        }
                    };
                    let ticks = voiced(app, id, range, permutation)?.len();
                    let curve = mouth.bytes(ticks, &jaw);
                    let wrote = app.sound_mouth_write(id, range, permutation, &curve);
                    wrote.map_err(sound_failed)?.changed > 0
                }
            };
            let curve = app
                .sound_mouth(id, range, permutation)
                .map_err(sound_failed)?;
            Ok(json!({
                "ticks": curve.as_ref().map_or(0, |c| c.len()),
                "hz": lipsync::HZ,
                "mouth": curve.map(|c| shown(&c)).transpose()?,
                "keeps": "jaw",
                "changed": changed,
            }))
        }
        Line::Package {
            mut sound,
            permutation,
        } => {
            let wave = sound.rendered(permutation, None).map_err(package_failed)?;
            let kept = sound.doc.mouth_mut(permutation).map_err(invalid)?;
            let was = kept.clone();
            if let Some(mouth) = mouth {
                *kept = mouth.map_or_else(Mouth::default, Mouth::Keys);
            }
            let kept = kept.clone();
            if kept != was {
                sound.save().map_err(package_failed)?;
                app.sound_draft_changed(p.str("package")?, p.str("source")?);
            }
            let (keeps, mouth) = match &kept {
                m if m.is_none() => ("keys", None),
                Mouth::Keys(keys) => ("keys", Some(keys.clone())),
                Mouth::Bytes(curve) => ("jaw", Some(shown(curve)?)),
            };
            Ok(json!({
                "ticks": lipsync::ticks(wave.frames(), wave.rate),
                "hz": lipsync::HZ,
                "mouth": mouth,
                "keeps": keeps,
                "changed": kept != was,
            }))
        }
    }
}

fn voiced(
    app: &mut App,
    id: TagId,
    range: usize,
    permutation: usize,
) -> Result<std::sync::Arc<[u8]>, agent_proto::RpcError> {
    let curve = app
        .sound_mouth(id, range, permutation)
        .map_err(sound_failed)?;
    let none = "this permutation is unvoiced: it has no mouth curve";
    curve.ok_or_else(|| err(code::REFUSED, none))
}

pub(super) fn clip(app: &mut App, p: &P) -> Reply {
    let tag = anim_tag(app, p)?;
    let mouth = mouth_of(p.get("mouth").unwrap_or(&Value::Null))?;
    let last = mouth.end().unwrap_or(0.0).max(0.0).ceil() as usize;
    let ticks = p.opt_usize("ticks")?.unwrap_or(last.saturating_add(1));
    let doc = app.anim_mouth_clip(tag, p.str("name")?, &mouth, ticks);
    doc_summary(app, doc.map_err(failed)?)
}
