//! The music editor as the agent API ([`super::Provider`], registered in
//! [`super::seams`]): `lsnd.read`, `lsnd.set`, `lsnd.play` and
//! `lsnd.save` over `app::music`, the same path as the Music window.
//! docs/apps/studio/rich-editors.md, "Music: looping sounds";
//! docs/apps/studio/agent-api/agent-api-methods-assets.md.

use std::path::PathBuf;

use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::music::{self, PIECES, Plan, Swap, TRACK_FLAGS};

/// The rate `lsnd.read` decodes its pieces at to time them; a play mixes
/// at the output's.
const READ_RATE: u32 = 48_000;

/// The provider.
#[derive(Default)]
pub struct Lsnd;

/// `lsnd.read`'s reply, which `lsnd.set` returns too.
const READ_RESULT: &str = r#"{"tag":"string","flags":"integer","tracks":"[{index,name,flags,flag_names,gain_db,fade_in,fade_out,crossfade,alt_fade_out,muted,soloed,pieces:[{piece,field,sound,length_ms,source,why?,swap?}]}]","details":"[{index,name,sound,period,gain_db,flags}]","plan":"{alternate_at_ms,stop_at_ms}","spans":"[{track,piece,start_ms,length_ms,overlay,fade:[at_ms,over_ms]|null}]","length_ms":"number"}"#;

const READ: MethodDef = def(
    m::LSND_READ,
    "A looping sound (lsnd) of the map the Tags tool shows, as the music editor draws it: its tracks (name, flags, gain, fades, alternate crossfade) with their seven pieces in the engine's segment order (in, loop, out, alt_trans_in, alt_loop, alt_trans_out, alt_out), each its snd!, its length and where that comes from (`decoded`: permutation 0 of its first pitch range; `swap`: an imported file in its place; `schematic`: not decoded, timed by the header's max_play_time and silent in a play, with why), the detail sounds, the remix (swaps, mute, solo, plan), and the timeline: every sound the engine would start under the plan (when the alternate is asked for, when the loop stops), from the engine's own segment successors, overlay flags and out choice. Offsets follow defs/lsnd.txt (D: Halo 1's converter and two retail loops). Nothing plays",
    r#"{"tag":"string","alternate_at_ms?":"number","stop_at_ms?":"number"}"#,
    READ_RESULT,
    r#"{"tag":"lsnd:sound\\music\\test_loop","stop_at_ms":5000}"#,
);
const SET: MethodDef = def(
    m::LSND_SET,
    "Change a looping sound or its remix, then read it back (lsnd.read's reply). A tag field: `track`, `field` and `value`: flags, gain (dB), fade_in, fade_out, alternate_crossfade, alternate_fade_out (seconds), or a piece by name (in, loop, ...) set to a snd! path or null. A field write is one undo step of the map, as tag.set's, and lsnd.save keeps it as a set patch. The remix: `swap` puts a WAV or FLAC file in a piece's place {track, piece, file, start_ms?, end_ms?, crossfade_ms? (a loop piece's tail folded over its head), snap? (start and end to the nearest beat of the tempo found in the file)}; `unswap` {track, piece} takes it back; `mute` and `solo` are one boolean per track; `plan` {alternate_at_ms?, stop_at_ms?} is what reads and plays use",
    r#"{"tag":"string","track?":"integer","field?":"string","value?":"number|string|null","swap?":"{track,piece,file,start_ms?,end_ms?,crossfade_ms?,snap?}","unswap?":"{track,piece}","mute?":"boolean[]","solo?":"boolean[]","plan?":"{alternate_at_ms?,stop_at_ms?}"}"#,
    READ_RESULT,
    r#"{"tag":"lsnd:sound\\music\\test_loop","track":0,"field":"gain","value":-3}"#,
);
const PLAY: MethodDef = def(
    m::LSND_PLAY,
    "Play a looping sound the way the engine sequences it, under its remix's plan (or the one given), through the host's audio output, from `from_ms`: every piece at its time, each track at its gain with mute and solo, fades and the alternate crossfade linear, swapped pieces as imported. A piece that is not decoded (a codec stream without the source's executable) keeps its time and is silent; `silent` names them. Replaces what plays; sound.stop stops it. The engine's random draws (permutation, gain and pitch spread, detail sounds) are not made",
    r#"{"tag":"string","from_ms?":"number","alternate_at_ms?":"number","stop_at_ms?":"number"}"#,
    r#"{"playing":"boolean","output":"device|headless","rate":"integer","length_ms":"number","sounds":"integer","silent":"[{track,piece,why}]"}"#,
    r#"{"tag":"lsnd:sound\\music\\test_loop","stop_at_ms":3000}"#,
);
const SAVE: MethodDef = def(
    m::LSND_SAVE,
    "Save a looping sound's remix as patches of a package (`package`, else the write target, else scratch): each swapped piece as its file (a WAV), a sidecar of its trim and crossfade with replace: true, and a raw patch of the piece's snd! (written over in place by the package build, so every user of that sound hears it); each changed field of the lsnd as a set patch. The remix's earlier patches are replaced. A paired game hears it once the package is built",
    r#"{"tag":"string","package?":"string"}"#,
    r#"{"package":"string","patches":"string[]","files":"string[]"}"#,
    r#"{"tag":"lsnd:sound\\music\\test_loop"}"#,
);

fn refused(e: String) -> agent_proto::RpcError {
    err(code::REFUSED, e)
}

/// The `tag` param as a looping sound of the document the Tags tool shows.
fn lsnd_tag(app: &mut App, p: &P) -> Result<TagId, agent_proto::RpcError> {
    super::tag_fields::resolve(app, p)
}

fn piece_of(q: &P) -> Result<usize, agent_proto::RpcError> {
    let name = q.str("piece")?;
    music::piece_index(name).ok_or_else(|| {
        let names: Vec<&str> = PIECES.iter().map(|p| p.name).collect();
        err(code::INVALID_PARAMS, format!("piece {name:?}: one of {}", names.join(", ")))
    })
}

/// The plan of `p` over `base`.
fn plan_of(p: &P, base: Plan) -> Result<Plan, agent_proto::RpcError> {
    let mut plan = base;
    if p.has("alternate_at_ms") {
        plan.alternate_at_ms = p.opt_f32("alternate_at_ms")?.map(f64::from);
    }
    if let Some(s) = p.opt_f32("stop_at_ms")? {
        plan.stop_at_ms = f64::from(s);
    }
    if !(0.0..=music::MAX_PLAN_MS).contains(&plan.stop_at_ms) {
        return Err(err(code::INVALID_PARAMS, format!("stop_at_ms: 0 to {}", music::MAX_PLAN_MS)));
    }
    Ok(plan)
}

fn swap_json(s: &Swap) -> Value {
    let (start_ms, end_ms) = s.bounds();
    json!({
        "file": s.file.display().to_string(),
        "start_ms": s.start_ms,
        "end_ms": s.end_ms,
        "crossfade_ms": s.crossfade_ms,
        "snap": s.snap,
        "tempo": s.tempo,
        "bounds": [start_ms, end_ms],
    })
}

fn tag_name(app: &App, id: TagId) -> Value {
    if id == TagId::NULL {
        return Value::Null;
    }
    app.shown_tags()
        .tag(id)
        .map_or(Value::Null, |t| json!(t.name))
}

/// `lsnd.read`'s reply.
fn read_reply(app: &mut App, id: TagId, plan: Option<Plan>) -> Reply {
    let s = app.lsnd_sequence(id, plan, READ_RATE).map_err(refused)?;
    let remix = app.lsnd_remix(id).cloned().unwrap_or_default();
    let plan = plan.unwrap_or(remix.plan);
    let tracks: Vec<Value> = s
        .looping
        .tracks
        .iter()
        .map(|t| {
            let pieces: Vec<Value> = PIECES
                .iter()
                .enumerate()
                .map(|(i, piece)| {
                    let mut v = json!({
                        "piece": piece.name,
                        "field": piece.field,
                        "sound": tag_name(app, t.pieces[i]),
                        "length_ms": s.timings[t.index].lengths[i],
                    });
                    match s.sources.get(&(t.index, i)) {
                        Some(Ok(source)) => v["source"] = json!(source),
                        Some(Err(why)) => {
                            v["source"] = json!("schematic");
                            v["why"] = json!(why);
                        }
                        None => v["source"] = Value::Null,
                    }
                    if let Some(sw) = remix.swaps.get(&(t.index, i)) {
                        v["swap"] = swap_json(sw);
                    }
                    v
                })
                .collect();
            json!({
                "index": t.index,
                "name": t.name,
                "flags": t.flags,
                "flag_names": TRACK_FLAGS.iter().filter(|(b, _)| t.flags & b != 0).map(|(_, n)| *n).collect::<Vec<_>>(),
                "gain_db": t.gain_db,
                "fade_in": t.fade_in,
                "fade_out": t.fade_out,
                "crossfade": t.crossfade,
                "alt_fade_out": t.alt_fade_out,
                "muted": remix.mute.get(t.index).copied().unwrap_or(false),
                "soloed": remix.solo.get(t.index).copied().unwrap_or(false),
                "pieces": pieces,
            })
        })
        .collect();
    let details: Vec<Value> = s
        .looping
        .details
        .iter()
        .map(|d| {
            json!({
                "index": d.index,
                "name": d.name,
                "sound": tag_name(app, d.sound),
                "period": d.period,
                "gain_db": d.gain_db,
                "flags": d.flags,
            })
        })
        .collect();
    let spans: Vec<Value> = s
        .spans
        .iter()
        .map(|sp| {
            json!({
                "track": sp.track,
                "piece": PIECES[sp.piece].name,
                "start_ms": sp.start_ms,
                "length_ms": sp.length_ms,
                "overlay": sp.overlay,
                "fade": sp.fade.map(|(a, o)| [a, o]),
            })
        })
        .collect();
    let length_ms = s.spans.iter().map(|sp| sp.end_ms()).fold(0.0, f64::max);
    Ok(json!({
        "tag": tag_name(app, id),
        "flags": s.looping.flags,
        "tracks": tracks,
        "details": details,
        "plan": {"alternate_at_ms": plan.alternate_at_ms, "stop_at_ms": plan.stop_at_ms},
        "spans": spans,
        "length_ms": length_ms,
    }))
}

fn read(app: &mut App, p: &P) -> Reply {
    let id = lsnd_tag(app, p)?;
    let base = app.lsnd_remix(id).map(|r| r.plan).unwrap_or_default();
    let plan = plan_of(p, base)?;
    read_reply(app, id, Some(plan))
}

fn bools(p: &P, k: &str) -> Result<Option<Vec<bool>>, agent_proto::RpcError> {
    let Some(v) = p.get(k) else { return Ok(None) };
    let bad = || err(code::INVALID_PARAMS, format!("{k}: one boolean per track"));
    v.as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|b| b.as_bool().ok_or_else(bad))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn set(app: &mut App, p: &P) -> Reply {
    let id = lsnd_tag(app, p)?;
    app.lsnd_read(id).map_err(refused)?;
    if let Some(field) = p.opt_str("field")? {
        let track = p.usize("track")?;
        let value = p.get("value").cloned().unwrap_or(Value::Null);
        let action = music::set_track_field(app.shown_tags(), id, track, field, &value)
            .map_err(|e| err(code::INVALID_PARAMS, e))?;
        super::tag_fields::perform(app, action)?;
    }
    if let Some(v) = p.get("swap") {
        let q = P(v);
        let track = q.usize("track")?;
        let piece = piece_of(&q)?;
        let file = PathBuf::from(q.str("file")?);
        let start_ms = q.opt_f32("start_ms")?.map_or(0.0, f64::from);
        let end_ms = q.opt_f32("end_ms")?.map(f64::from);
        let crossfade_ms = q.opt_f32("crossfade_ms")?.map_or(0.0, f64::from);
        let snap = q.bool("snap")?;
        app.lsnd_swap(id, track, piece, &file, start_ms, end_ms, crossfade_ms, snap)
            .map_err(refused)?;
    }
    if let Some(v) = p.get("unswap") {
        let q = P(v);
        let track = q.usize("track")?;
        let piece = piece_of(&q)?;
        app.lsnd_unswap(id, track, piece);
    }
    if let Some(m) = bools(p, "mute")? {
        app.lsnd_remix_mut(id).mute = m;
    }
    if let Some(s) = bools(p, "solo")? {
        app.lsnd_remix_mut(id).solo = s;
    }
    if let Some(v) = p.get("plan") {
        let base = app.lsnd_remix(id).map(|r| r.plan).unwrap_or_default();
        let plan = plan_of(&P(v), base)?;
        app.lsnd_remix_mut(id).plan = plan;
    }
    read_reply(app, id, None)
}

fn play(app: &mut App, p: &P) -> Reply {
    let id = lsnd_tag(app, p)?;
    let base = app.lsnd_remix(id).map(|r| r.plan).unwrap_or_default();
    let plan = plan_of(p, base)?;
    let from_ms = p.opt_f32("from_ms")?.map_or(0.0, f64::from);
    let mixed = app.lsnd_mix(id, Some(plan), Some(from_ms)).map_err(refused)?;
    let silent: Vec<Value> = mixed
        .sequenced
        .sources
        .iter()
        .filter_map(|(&(track, piece), s)| {
            s.as_ref().err().map(|why| json!({"track": track, "piece": PIECES[piece].name, "why": why}))
        })
        .collect();
    Ok(json!({
        "playing": mixed.output.is_some(),
        "output": mixed.output,
        "rate": mixed.rate,
        "length_ms": mixed.length_ms,
        "sounds": mixed.sequenced.spans.len(),
        "silent": silent,
    }))
}

fn save(app: &mut App, p: &P) -> Reply {
    let id = lsnd_tag(app, p)?;
    let package = p.opt_str("package")?.map(str::to_owned);
    let s = app.lsnd_save(id, package.as_deref()).map_err(refused)?;
    Ok(json!({"package": s.package, "patches": s.patches, "files": s.files}))
}

impl Provider for Lsnd {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, SET, PLAY, SAVE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::LSND_READ => read(app, &p),
            m::LSND_SET => set(app, &p),
            m::LSND_PLAY => play(app, &p),
            m::LSND_SAVE => save(app, &p),
            _ => return None,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
