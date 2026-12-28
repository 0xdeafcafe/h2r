//! Sound timeline, label and sample tools.
use std::path::Path;

use serde_json::json;
use studio_proto::method as m;
use sound_edit::fx::SampleEdit;
use sound_edit::mixdown::Output;
use sound_edit::project::Edge;

use super::{Edit, MethodDef, P, Reply, clips, def, edit, ids, invalid, mine, named, needed, of, on, refused, ripple, stretch};
use crate::App;
use crate::app::mixes::Editing;

pub(super) const LABELS: MethodDef = def(
    m::MIX_LABELS,
    "Read, add, set, remove or export the labels of a sound. All coordinates are project frames. A label with equal ends is a point. Export writes one WAV per selected label, ending a point label at the next distinct start or the end of the sound. With no labels listed, exports them all. Existing files are kept",
    r#"{"mix?":"integer","revision?":"integer","op?":"list|add|set|remove|export","id?":"integer","from?":"integer","to?":"integer","text?":"string","labels?":"[integer]","folder?":"string","rate?":"integer","channels?":"1|2","dither?":"boolean"}"#,
    r#"{"mix":"integer","revision":"integer","labels?":"[{id,from,to,text}]","changed?":"boolean","id?":"integer","files?":"[{id,path,clipped}]"}"#,
    r#"{"op":"add","from":0,"to":22050,"text":"First take"}"#,
);

pub(super) const EDITING: MethodDef = def(
    m::MIX_EDITING,
    "Repeat audio on its tracks, align or join clips, convert a clip source, split or shorten quiet stretches, snap to a zero crossing, or edit samples. Repeat inserts copies after their selection. Align joins starts or ends at at. Silence uses threshold_db and minimum project frames; shorten leaves up to keep frames. Snap returns the frame nearest at on clip. samples accepts a clip-local spectral_gain rectangle or draw points. read_samples returns the rendered stereo frames of the clip before its fader",
    r#"{"mix?":"integer","revision?":"integer","op":"repeat|align|join|convert|split_silence|shorten_silence|snap_zero|samples|read_samples","clips?":"[integer]","clip?":"integer","from?":"integer","to?":"integer","tracks?":"[integer]","copies?":"integer","ripple?":"off|tracks|all","edge?":"start|end","at?":"integer","reach?":"integer","threshold_db?":"number","minimum?":"integer","keep?":"integer","rate?":"integer","channels?":"1|2","edit?":"{op:spectral_gain,from,to,low_hz,high_hz,db}|{op:draw,channel?,points:[{frame,value}]}"}"#,
    r#"{"mix":"integer","revision":"integer","changed?":"boolean","clips?":"[integer]","frame?":"integer","samples?":"[number]"}"#,
    r#"{"op":"samples","clip":12,"edit":{"op":"spectral_gain","from":4800,"to":9600,"low_hz":5800,"high_hz":9000,"db":-15}}"#,
);

pub(super) fn labels(app: &mut App, p: &P) -> Reply {
    let op = p.opt_str("op")?.unwrap_or("list");
    let id = if op == "list" { named(app, p)? } else { mine(app, p)? };
    let get = |app: &mut App, ids: Vec<u64>| {
        let project = app.mixes.get(id).expect("an open mix").project();
        json!({"labels": project.marks, "id": ids.first()})
    };
    let mix = app.mixes.get(id).map_err(refused)?;
    let op = match op {
        "list" => return Ok(json!({"mix": id, "revision": mix.revision, "labels": mix.project().marks})),
        "export" => {
            let folder = Path::new(p.str("folder")?);
            let labels = ids(p, "labels")?.unwrap_or_default();
            let default = mix.output();
            let rate = p.opt_u64("rate")?.unwrap_or(u64::from(mix.rate()));
            let channels = p.opt_u64("channels")?.unwrap_or(u64::from(default.channels));
            let rate = u32::try_from(rate).map_err(|_| invalid("rate is too large"))?;
            let channels = u16::try_from(channels).map_err(|_| invalid("channels is too large"))?;
            let dither = if p.has("dither") { p.bool("dither")? } else { default.dither };
            let output = Output { rate, channels, dither };
            let files = app.mix_export_labels(id, &labels, output, folder).map_err(refused)?;
            let files: Vec<_> = files.into_iter().map(|(id, path, clipped)| {
                json!({"id": id, "path": path, "clipped": clipped})
            }).collect();
            return Ok(json!({"mix": id, "revision": super::revision(app, id), "files": files}));
        }
        "add" => {
            let from = p.opt_u64("from")?.unwrap_or_else(|| app.mix_head(id));
            Editing::Label {
                id: None,
                from,
                to: p.opt_u64("to")?.unwrap_or(from),
                text: p.opt_str("text")?.unwrap_or("").to_owned(),
            }
        }
        "set" => {
            let label = p.u64("id")?;
            let mark = mix.project().marks.iter().find(|m| m.id == label).ok_or_else(|| refused(format!("no label {label}")))?;
            let from = p.opt_u64("from")?.unwrap_or(mark.from);
            Editing::Label {
                id: Some(label),
                from,
                to: p.opt_u64("to")?.unwrap_or(if mark.from == mark.to { from } else { mark.to }),
                text: p.opt_str("text")?.unwrap_or(&mark.text).to_owned(),
            }
        }
        "remove" => Editing::RemoveLabel(p.u64("id")?),
        op => return Err(invalid(format!("op: {op:?} is not list, add, set, remove or export"))),
    };
    edit(app, id, Edit::Editing(op), get)
}

pub(super) fn editing(app: &mut App, p: &P) -> Reply {
    let id = mine(app, p)?;
    let selected = || -> Result<Vec<u64>, agent_proto::RpcError> {
        let mix = app.mixes.get(id).map_err(refused)?;
        Ok(ids(p, "clips")?.unwrap_or_else(|| mix.picked.clone()))
    };
    let op = match p.str("op")? {
        "repeat" => Editing::Repeat {
            on: on(app, id, p)?,
            copies: p.opt_usize("copies")?.unwrap_or(1),
            ripple: ripple(p, sound_edit::project::Ripple::Tracks)?,
        },
        "align" => Editing::Align {
            clips: selected()?,
            edge: match p.opt_str("edge")?.unwrap_or("start") {
                "start" => Edge::Start,
                "end" => Edge::End,
                _ => return Err(invalid("edge is start or end")),
            },
            at: p.opt_u64("at")?.unwrap_or_else(|| app.mix_head(id)),
        },
        "join" => Editing::Join(selected()?),
        "convert" => {
            let rate = p.opt_u64("rate")?.map(u32::try_from).transpose().map_err(|_| invalid("rate is too large"))?;
            let channels = p.opt_u64("channels")?.map(u16::try_from).transpose().map_err(|_| invalid("channels is too large"))?;
            if rate.is_none() && channels.is_none() {
                return Err(invalid("give a rate or a number of channels"));
            }
            Editing::Convert { clip: p.u64("clip")?, rate, channels }
        }
        op @ ("split_silence" | "shorten_silence") => {
            let mix = app.mixes.get(id).map_err(refused)?;
            let selection = stretch(app, id, p)?.or_else(|| mix.stretch.clone()).ok_or_else(|| invalid("pick a stretch or give from and to"))?;
            Editing::Quiet {
                selection,
                threshold_db: needed(p, "threshold_db")?,
                minimum: p.u64("minimum")?,
                keep: if op == "shorten_silence" { Some(p.u64("keep")?) } else { None },
            }
        }
        "snap_zero" => {
            let mix = app.mixes.get(id).map_err(refused)?;
            let at = p.opt_u64("at")?.unwrap_or_else(|| app.mix_head(id));
            let reach = p.opt_u64("reach")?.unwrap_or_else(|| u64::from(mix.rate()) / 100);
            let frame = mix.zero_at(p.u64("clip")?, at, reach).map_err(refused)?;
            return Ok(json!({"mix": id, "revision": mix.revision, "frame": frame}));
        }
        "read_samples" => {
            let mix = app.mixes.get(id).map_err(refused)?;
            let samples = mix.sample_frames(p.u64("clip")?, p.u64("from")?, p.u64("to")?).map_err(refused)?;
            return Ok(json!({"mix":id,"revision":mix.revision,"samples":samples}));
        }
        "samples" => Editing::Samples {
            clip: p.u64("clip")?,
            edit: of::<SampleEdit>("edit", p.get("edit").ok_or_else(|| invalid("edit is required"))?)?,
        },
        op => return Err(invalid(format!("op: {op:?} is not a timeline or sample edit"))),
    };
    edit(app, id, Edit::Editing(op), clips)
}
