//! Sound audition as the agent API ([`super::Provider`], registered in
//! [`super::seams`]): `sound.read`, `sound.play`, `sound.stop`,
//! `sound.mouth` and `sound.replace`, over the Tags tool's own audition
//! (`app::audition`, `app::sound_replace`), so the window and the API are
//! one path. docs/apps/studio/agent-api/agent-api.md,
//! docs/apps/studio/rich-editors.md.

use std::sync::Arc;

use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::audition::{PlayState, SoundError};

/// Most waveform columns `sound.read` returns.
const MAX_BINS: usize = 4096;

/// The provider.
#[derive(Default)]
pub struct Sound;

const READ: MethodDef = def(
    m::SOUND_READ,
    "A snd! tag of the map the Tags tool shows: its header (flags, class and its name, and the playback row's gain, gain spread, pitch bounds and distances when the gestalt has one), every pitch range and permutation (with its import name, gain and skip fraction), and for one permutation (range 0, permutation 0 by default) its decoded format, length and waveform peaks, or why it is not decoded (a codec stream needs the game's executable from the source), and its mouth curve: one aperture value 0 to 1 per 30 Hz tick, null when the permutation is unvoiced (the curve is read even when the audio is not). Also what plays now. Nothing plays",
    r#"{"tag":"string","range?":"integer","permutation?":"integer","bins?":"integer (waveform columns, default 64, at most 4096)"}"#,
    r#"{"tag":"string","sample_rate":"integer|null","encoding":"string","compression":"string","max_play_time_ms":"integer","flags":"integer","class":"integer","class_name":"string|null","fields":"{gain_db,gain_range_db,pitch_cents:[low,high],distance:[min,max]}|null","ranges":"[{name,permutations:[{name,encoded_bytes,chunks,gain_db,skip_fraction}]}]","selected":"{range,permutation,channels,rate,frames,duration_ms,peaks:[[low,high]],mouth:{ticks,curve}|null}|{range,permutation,refusal,mouth}|{range,permutation,error,mouth}","playback":"{playing,tag?,range,permutation,position_ms,output?}"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster","bins":32}"#,
);
const MOUTH: MethodDef = def(
    m::SOUND_MOUTH,
    "A permutation's mouth curve, read from the sound's extra-info resource in the map's ugh!: {ticks, curve} with one aperture value, 0 to 1, per 30 Hz tick. A permutation that came without one (the sound has no extra info, its descriptor index is negative, or the mouth entry is zero-length) has the curve the package Studio saves to gives it, else a null one. The Sound window draws the same curve under the waveform. Give one of `curve` (a redraw: one value 0 to 1 per tick, exactly the stored count, or 30 a second of the sound, rounded up, for one that came without; each rounds to a byte of 255), `from_sound` (the curve of the sound's own loudness, our own generator: the RMS of each tick scaled so the loudest is `gain`, default 1, 0 to 4, then smoothed by `smoothing`, default 0.3, 0 to 0.95), `revert` (the file's curve again, or the package's) or `undo` (the last redraw of the shown map, any permutation; no tag needed) to write. A write is one undo step and shows in every read at once. Over the file's curve it saves with the map as a patch of its own bytes in the raw data (the checksum aside, nothing else changes); one given to a permutation that came without goes into the package Studio saves to, which gives it to the sound as the level is built (all zeros: none), and so does one over a curve that is in a shared cache, in a copy of all the sound's mouths. It is refused by name for a curve of another length and a browsed map; and, for one that goes into the package, when the game would move no mouth to it: the sound's class (only unit_dialog, cortana_mission, cortana_cinematic, mission_dialog and cinematic_dialog do, unless the level's own sound classes say others), dont_use_lipsync_data among its flags, more than 128 takes, over 18 minutes, or audio the package replaces. The reply adds `written` {ticks, changed (ticks whose byte differs from what was shown), edited (differs from the file or the package)} and `edited` for every read",
    r#"{"tag?":"string (required but for undo)","range?":"integer","permutation?":"integer","curve?":"number[] (0 to 1 per tick)","from_sound?":"{gain?: number, smoothing?: number}","revert?":"boolean","undo?":"boolean"}"#,
    r#"{"ticks":"integer","curve":"number[]|null","edited":"boolean","written?":"{ticks,changed,edited}","undone?":"{tag,range,permutation}|null"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster"}"#,
);
const PLAY: MethodDef = def(
    m::SOUND_PLAY,
    "Play a map snd! permutation, or the current edited package WAV with `package` and `source`, through the host output. `loop` repeats until sound.stop; map sounds also accept [start_ms, end_ms]. A draft loop refreshes on sound.edit or sound.permutation, and a draft one-shot stops on change. Package drafts play from the start; permutation selects an additional package permutation. A codec stream without the game's executable is refused by name. Returns at once",
    r#"{"tag?":"string","package?":"string","source?":"string","range?":"integer","permutation?":"integer","from_ms?":"integer","loop?":"boolean|[start_ms,end_ms]","replacement?":"boolean"}"#,
    r#"{"playing":"boolean","frames":"integer","rate":"integer","channels":"integer","duration_ms":"integer","from_ms":"integer","output":"device|headless"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster","from_ms":500}"#,
);
const REPLACE: MethodDef = def(
    m::SOUND_REPLACE,
    "Replace a permutation of a snd! tag, of pitch range `range` (the number after its last adds one), with a WAV or FLAC file (16-bit, one or two channels), kept from `start_ms` to `end_ms` (the whole file by default), as a package patch: the package (`package`, else the write target, else scratch) gets each permutation as a WAV (the others decoded from the map, so a codec stream needs the source's executable), a sidecar with `replace: true` and the trim, and one `raw` patch of the tag. The package build writes every permutation of every pitch range over the map's sound in place as Xbox ADPCM at one rate and channel count, keeping the tag's datum, flags, class and playback row and the pitches each range plays. A voiced permutation's mouth curve is kept; the replaced one, if voiced, gets a new curve from lipsync.auto's method at its new length. A later replace of the same tag replaces the patch. sound.play with `replacement` hears it here at once; a paired game hears it once the package is built (game.preview with what: sound)",
    r#"{"tag":"string","range?":"integer (0)","permutation?":"integer","file":"string (a WAV or FLAC path)","start_ms?":"number","end_ms?":"number","package?":"string"}"#,
    r#"{"package":"string","patch":"string","files":"string[]","permutations":"integer","duration_ms":"integer","mouth_ticks":"integer|null"}"#,
    r#"{"tag":"snd!:objects\\test\\blaster","file":"$OUT/line.wav","start_ms":100}"#,
);
const STOP: MethodDef = def(
    m::SOUND_STOP,
    "Stop what sound.play started; whether anything was playing. Audio already queued in the output (under 60 ms) plays out",
    "{}",
    r#"{"stopped":"boolean"}"#,
    "null",
);

fn failed(e: SoundError) -> agent_proto::RpcError {
    match e {
        SoundError::Refused(m) => err(code::REFUSED, m),
        SoundError::Failed(m) => err(code::FAILED, m),
    }
}

fn playback(s: &PlayState) -> Value {
    json!({
        "playing": s.playing,
        "tag": s.tag.map(|t| format!("{:#010x}", t.0)),
        "range": s.range,
        "permutation": s.permutation,
        "position_ms": s.position_ms,
        "output": s.output,
    })
}

/// One mouth curve as the API gives it: the tick count and one aperture
/// value 0 to 1 per 30 Hz tick, `null` when unvoiced, `error` when it
/// could not be read.
fn mouth(r: &Result<Option<Arc<[u8]>>, SoundError>) -> Value {
    match r {
        Ok(Some(curve)) => json!({
            "ticks": curve.len(),
            "curve": curve.iter().map(|&b| f32::from(b) / 255.0).collect::<Vec<_>>(),
        }),
        Ok(None) => json!({"ticks": 0, "curve": null}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// The `tag` param as a sound of the document the Tags tool shows.
fn sound_tag(app: &mut App, p: &P) -> Result<TagId, agent_proto::RpcError> {
    super::tag_fields::resolve(app, p)
}

fn read(app: &mut App, p: &P) -> Reply {
    let id = sound_tag(app, p)?;
    let range = p.opt_usize("range")?.unwrap_or(0);
    let permutation = p.opt_usize("permutation")?.unwrap_or(0);
    let bins = p.opt_usize("bins")?.unwrap_or(64);
    if bins == 0 || bins > MAX_BINS {
        return Err(err(code::INVALID_PARAMS, format!("bins: 1 to {MAX_BINS}")));
    }
    let info = app.sound_info(id).map_err(failed)?;
    let selected = match app.sound_clip(id, range, permutation) {
        Ok(clip) => json!({
            "range": range,
            "permutation": permutation,
            "channels": clip.channels,
            "rate": clip.rate,
            "frames": clip.frames(),
            "duration_ms": clip.duration_ms(),
            "peaks": clip.peaks(bins),
            "mouth": mouth(&app.sound_mouth(id, range, permutation)),
        }),
        Err(SoundError::Refused(why)) => json!({
            "range": range,
            "permutation": permutation,
            "refusal": why,
            "mouth": mouth(&app.sound_mouth(id, range, permutation)),
        }),
        Err(SoundError::Failed(why)) => json!({
            "range": range,
            "permutation": permutation,
            "error": why,
            "mouth": mouth(&app.sound_mouth(id, range, permutation)),
        }),
    };
    let name = app
        .shown_tags()
        .tag(id)
        .map(|t| t.name.clone())
        .unwrap_or_default();
    Ok(json!({
        "tag": name,
        "sample_rate": info.sample_rate,
        "encoding": info.encoding,
        "compression": info.compression,
        "max_play_time_ms": info.max_play_time_ms,
        "flags": info.flags,
        "class": info.class,
        "class_name": ::workspace::import::class_name(info.class),
        "fields": info.playback.map(|b| json!({
            "gain_db": b.gain_db,
            "gain_range_db": b.gain_range_db,
            "pitch_cents": b.pitch_cents,
            "distance": b.distance,
        })),
        "ranges": info.ranges.iter().zip(&info.range_names).map(|(r, name)| json!({
            "name": name,
            "permutations": r.iter().map(|p| json!({
                "name": p.name,
                "encoded_bytes": p.encoded_bytes,
                "chunks": p.chunks,
                "gain_db": p.gain_db,
                "skip_fraction": p.skip_fraction,
            })).collect::<Vec<_>>()
        })).collect::<Vec<_>>(),
        "selected": selected,
        "playback": playback(&app.sound_state()),
    }))
}

fn play(app: &mut App, p: &P) -> Reply {
    if let Some(package) = p.opt_str("package")? {
        for key in ["tag", "range", "from_ms", "replacement"] {
            if p.get(key).is_some() {
                return Err(err(code::INVALID_PARAMS, format!("{key} is not supported for a package draft")));
            }
        }
        let source = p.str("source")?;
        let looping = p.bool("loop")?;
        let permutation = p.opt_usize("permutation")?;
        let s = app.sound_play_draft(package, source, permutation, looping).map_err(failed)?;
        return Ok(json!({"playing": true, "frames": s.frames, "rate": s.rate,
            "channels": s.channels, "duration_ms": s.duration_ms, "from_ms": 0,
            "output": s.output, "draft": true}));
    }
    let id = sound_tag(app, p)?;
    let range = p.opt_usize("range")?.unwrap_or(0);
    let permutation = p.opt_usize("permutation")?.unwrap_or(0);
    let from_ms = p.opt_u64("from_ms")?.unwrap_or(0);
    let region = match p.get("loop") {
        None | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some((0, u64::MAX)),
        Some(v) => {
            let bad = || err(code::INVALID_PARAMS, "loop: true, or [start_ms, end_ms] with end after start");
            let pair = v.as_array().filter(|a| a.len() == 2).ok_or_else(bad)?;
            let (s, e) = (pair[0].as_u64().ok_or_else(bad)?, pair[1].as_u64().ok_or_else(bad)?);
            if e <= s {
                return Err(bad());
            }
            Some((s, e))
        }
    };
    if p.bool("replacement")? {
        let wave = app.sound_replacement(id, range, permutation).ok_or_else(|| {
            err(code::REFUSED, "this permutation has no replacement here: sound.replace it first")
        })?;
        let clip = crate::app::audition::Clip {
            rate: wave.rate,
            channels: wave.channels,
            pcm: wave.pcm.clone().into(),
        };
        let s = app.sound_play_clip(&clip).map_err(failed)?;
        return Ok(json!({
            "playing": true,
            "frames": s.frames,
            "rate": s.rate,
            "channels": s.channels,
            "duration_ms": s.duration_ms,
            "from_ms": 0,
            "output": s.output,
            "replacement": true,
        }));
    }
    let s = match region {
        None => app.sound_play(id, range, permutation, from_ms),
        Some(region) => app.sound_play_region(id, range, permutation, from_ms, Some(region)),
    }
    .map_err(failed)?;
    Ok(json!({
        "playing": true,
        "frames": s.frames,
        "rate": s.rate,
        "channels": s.channels,
        "duration_ms": s.duration_ms,
        "from_ms": s.from_ms,
        "output": s.output,
    }))
}

/// `curve` as the bytes it stores: each value 0 to 1 times 255, rounded.
fn curve_bytes(p: &P) -> Result<Option<Vec<u8>>, agent_proto::RpcError> {
    let Some(v) = p.get("curve") else {
        return Ok(None);
    };
    let bad = || err(code::INVALID_PARAMS, "curve: expected numbers from 0 to 1");
    v.as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|n| match n.as_f64() {
            Some(x) if (0.0..=1.0).contains(&x) => Ok((x * 255.0).round() as u8),
            _ => Err(bad()),
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn mouth_op(app: &mut App, p: &P) -> Reply {
    if p.bool("undo").unwrap_or(false) {
        let undone = app.sound_mouth_undo();
        return Ok(json!({
            "undone": undone.map(|(t, range, permutation)| json!({
                "tag": app.shown_tags().tag(t).map(|t| t.name.clone()),
                "range": range,
                "permutation": permutation,
            })),
        }));
    }
    let id = sound_tag(app, p)?;
    let range = p.opt_usize("range")?.unwrap_or(0);
    let permutation = p.opt_usize("permutation")?.unwrap_or(0);
    let curve = curve_bytes(p)?;
    let from = p.get("from_sound");
    let revert = p.bool("revert")?;
    if usize::from(curve.is_some()) + usize::from(from.is_some()) + usize::from(revert) > 1 {
        return Err(err(
            code::INVALID_PARAMS,
            "give one of curve, from_sound and revert",
        ));
    }
    let mut written = None;
    if let Some(curve) = curve {
        written = Some(app.sound_mouth_write(id, range, permutation, &curve).map_err(failed)?);
    } else if let Some(f) = from {
        let q = P(f);
        let gain = q.opt_f32("gain")?.unwrap_or(1.0);
        let smoothing = q.opt_f32("smoothing")?.unwrap_or(0.3);
        if !(0.0..=4.0).contains(&gain) || !(0.0..=0.95).contains(&smoothing) {
            return Err(err(
                code::INVALID_PARAMS,
                "from_sound: gain 0 to 4, smoothing 0 to 0.95",
            ));
        }
        written = Some(
            app.sound_mouth_from_sound(id, range, permutation, gain, smoothing)
                .map_err(failed)?,
        );
    } else if revert {
        app.sound_mouth_revert(id, range, permutation).map_err(failed)?;
    }
    let m = app.sound_mouth(id, range, permutation).map_err(failed)?;
    let mut out = mouth(&Ok(m));
    out["edited"] = json!(app.sound_mouth_is_edited(id, range, permutation));
    if let Some(w) = written {
        out["written"] = json!({"ticks": w.ticks, "changed": w.changed, "edited": w.edited});
    }
    Ok(out)
}

fn replace(app: &mut App, p: &P) -> Reply {
    let id = sound_tag(app, p)?;
    let range = p.opt_usize("range")?.unwrap_or(0);
    let permutation = p.opt_usize("permutation")?.unwrap_or(0);
    let file = std::path::PathBuf::from(p.str("file")?);
    let start_ms = p.opt_f32("start_ms")?.map_or(0.0, f64::from);
    let end_ms = p.opt_f32("end_ms")?.map(f64::from);
    let package = p.opt_str("package")?;
    let r = app
        .sound_replace(id, range, permutation, &file, start_ms, end_ms, package)
        .map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({
        "package": r.package,
        "patch": r.patch,
        "files": r.files,
        "permutations": r.permutations,
        "duration_ms": r.duration_ms,
        "mouth_ticks": r.mouth_ticks,
    }))
}

impl Provider for Sound {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, PLAY, STOP, MOUTH, REPLACE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::SOUND_READ => read(app, &p),
            m::SOUND_PLAY => play(app, &p),
            m::SOUND_STOP => Ok(json!({ "stopped": app.sound_stop() })),
            m::SOUND_MOUTH => mouth_op(app, &p),
            m::SOUND_REPLACE => replace(app, &p),
            _ => return None,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
