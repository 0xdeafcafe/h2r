//! The lipsync editor as the agent API ([`super::Provider`], registered in
//! [`super::seams`]): `lipsync.read`, `lipsync.set` and `lipsync.auto` over
//! `app::lipsync`, the same path as the Sound window's keys track.
//! docs/apps/studio/rich-editors.md, "Lipsync".

use std::path::PathBuf;

use map::TagId;
use serde_json::{Value, json};
use sound_edit::lipsync::{self, AutoOptions, Key};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::audition::SoundError;
use crate::app::lipsync::AutoSource;

/// The provider.
#[derive(Default)]
pub struct Lipsync;

const READ: MethodDef = def(
    m::LIPSYNC_READ,
    "A voiced permutation's mouth curve (sound.mouth's) as keys: the fewest (tick, value) points whose straight lines redraw the curve within `tolerance` of full scale (default 0.02), the shape each tick draws as (closed under 0.08, narrow under 0.33, mid under 0.66, open), and whether it is redrawn and not saved. One tick is 1/30 s. An unvoiced permutation is refused by name",
    r#"{"tag":"string","range?":"integer","permutation?":"integer","tolerance?":"number (0 to 1)"}"#,
    r#"{"ticks":"integer","hz":30,"keys":"[{tick,value}]","shapes":"string[]","edited":"boolean"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster"}"#,
);
const SET: MethodDef = def(
    m::LIPSYNC_SET,
    "Redraw a voiced permutation's mouth curve from keys: `keys` (the whole list, ticks rising, values 0 to 1, straight lines between them and flat past the ends), or one edit of lipsync.read's keys at `tolerance`: `add` {tick, value} (replacing a key at that tick), `remove` (an index) or `move` {index, tick, value} (kept between its neighbours). The curve keeps its stored length; the write is sound.mouth's (one undo step, saved with the map, refused where it refuses). Then reads back as lipsync.read, with `written` {ticks, changed, edited}",
    r#"{"tag":"string","range?":"integer","permutation?":"integer","tolerance?":"number","keys?":"[{tick,value}]","add?":"{tick,value}","remove?":"integer","move?":"{index,tick,value}"}"#,
    r#"{"ticks":"integer","hz":30,"keys":"[{tick,value}]","shapes":"string[]","edited":"boolean","written":"{ticks,changed,edited}"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster","add":{"tick":10,"value":0.5}}"#,
);
const AUTO: MethodDef = def(
    m::LIPSYNC_AUTO,
    "Draw a voiced permutation's mouth curve from audio (our own method, not retail's): each 30 Hz tick classed silence, vowel, fricative or closure from its loudness, zero-crossing rate and high-band share (`phonemes`, default true, 8 kHz audio or more), or from loudness alone (the energy fallback, also when the audio is under 8 kHz). `gain` (0 to 4, default 1) scales loudness to aperture and `smoothing` (0 to 0.95, default 0.3) keeps that much of the last tick. The audio is the permutation's own (default), a WAV or FLAC `file`, or a `line` of the Voices batch said for this sound (voice.batch), so a cloned line comes with a curve. The curve keeps its stored length; one sound.mouth write. Then reads back as lipsync.read, with `written`, `method` (phonemes or energy) and how many ticks fell in each class",
    r#"{"tag":"string","range?":"integer","permutation?":"integer","file?":"string","line?":"integer","gain?":"number","smoothing?":"number","phonemes?":"boolean"}"#,
    r#"{"ticks":"integer","hz":30,"keys":"[{tick,value}]","shapes":"string[]","edited":"boolean","written":"{ticks,changed,edited}","method":"phonemes|energy","classes":"{silence,vowel,fricative,closure}"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster","gain":1.5}"#,
);

fn failed(e: SoundError) -> agent_proto::RpcError {
    match e {
        SoundError::Refused(m) => err(code::REFUSED, m),
        SoundError::Failed(m) => err(code::FAILED, m),
    }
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
    }))
}

fn key_of(v: &Value, what: &str) -> Result<Key, agent_proto::RpcError> {
    serde_json::from_value::<Key>(v.clone())
        .map_err(|e| err(code::INVALID_PARAMS, format!("{what}: {{tick, value}}: {e}")))
}

fn set(app: &mut App, p: &P) -> Reply {
    let s = slot(app, p)?;
    let given = ["keys", "add", "remove", "move"].iter().filter(|k| p.has(k)).count();
    if given != 1 {
        return Err(err(code::INVALID_PARAMS, "give one of keys, add, remove and move"));
    }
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

impl Provider for Lipsync {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, SET, AUTO]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::LIPSYNC_READ => {
                slot(app, &p).and_then(|s| reply(app, &s))
            }
            m::LIPSYNC_SET => set(app, &p),
            m::LIPSYNC_AUTO => auto(app, &p),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests;
