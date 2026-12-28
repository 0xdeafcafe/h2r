//! `pose.match` (docs/apps/studio/agent-api/agent-api-pose.md): the Rig
//! screen's Match, through the `app::rig::matching` functions its table and
//! its Properties call.

use std::path::Path;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::{MethodDef, P, Reply, def, err};
use crate::app::anim::node_label;
use crate::app::assets::CopyRefusal;
use crate::app::pose_clip::SavedClip;
use crate::app::rig::matching::{Opened, because};

pub(super) const MATCH: MethodDef = def(
    m::POSE_MATCH,
    "Match a clip made on another skeleton to the character, as the Rig screen's Match does, and make a clip of his of it. `file` opens a .glb or .gltf there and `clip` picks one of its clips by name or index; without `file` it goes on with the one open. Every bone the clip moves is a row: found by name, by its place in the body, or by `pairs`, which say it (`to` null leaves the bone out, no `to` takes back what was said). `select` picks a moving source bone by name or index and shows its Properties. What is said is kept by the bones' names for the next file that has them (studio/rig-matches.json), and is on no undo stack; `again` forgets it for this clip's bones. `fits` the character's height or the clip's own size, `feet` keep a standing foot from sliding, `hands` keep the hands' reach, `walks` false keeps him on the spot. `frame` is the one the picture shows. `name` is what the clip is called and may say its mode, class and weapon type before the action (posing:wave). `make` writes it into `package` (else the edit target, else Unsorted) as a new animation of his graph; the same name again writes the same clip again. REFUSED with no character or no clip open, for a clip that moves no bone, and for a name an animation of the graph has",
    r#"{"file?":"string (local .gltf or .glb path)","clip?":"string|integer (name or index)","pairs?":"[{from:string|integer,to?:string|integer|null}]","select?":"string|integer (moving source bone's name or index)","again?":"boolean","fits?":"height|own","feet?":"boolean","hands?":"boolean","walks?":"boolean","frame?":"number","name?":"string","make?":"boolean","package?":"string (defaults to the edit target)"}"#,
    r#"{"file":"string","clips":"[string]","clip":"integer","frames":"integer","frame":"number","fits":"height|own","feet":"boolean","hands":"boolean","walks":"boolean","name":"string","matched":"integer","selected":"string|null (source bone name)","rows":"[{index:integer,from:string,to:string|null,why:name|place|choice|null (nothing found),because:string,follow:string|null (what it might follow)}]","notes":"[string]","refused":"string|null (why no clip can be made of it)","made":"{doc,package,tag,map,source,item,action,frames,bones}|null"}"#,
    r#"{"file":"$OUT/wave.gltf","name":"wave across"}"#,
);

fn refused(why: String) -> RpcError {
    err(code::REFUSED, why)
}

fn bad(what: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, what)
}

/// The one of `names` that `want` says, by name or index.
fn one_of(key: &str, names: &[String], want: &Value) -> Result<usize, RpcError> {
    let at = match want {
        Value::String(s) => names.iter().position(|n| n == s).or_else(|| names.iter().position(|n| n.eq_ignore_ascii_case(s))),
        v => v.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|&n| n < names.len()),
    };
    at.ok_or_else(|| bad(format!("{key}: none of the {} is {want}", names.len())))
}

/// The bones said, each found before any is written.
fn pairs(app: &App, open: &Opened, p: &P) -> Result<Vec<(usize, Option<Option<usize>>)>, RpcError> {
    let Some(v) = p.get("pairs") else { return Ok(Vec::new()) };
    let rows = v.as_array().ok_or_else(|| bad("pairs: expected [{from, to}]"))?;
    let nodes = app.pose_nodes().map_err(super::failed)?;
    let his: Vec<String> = (0..nodes.len()).map(|n| node_label(nodes, n)).collect();
    rows.iter()
        .map(|row| {
            let from = row.get("from").ok_or_else(|| bad("pairs: from is required"))?;
            let to = match row.get("to") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(v) => Some(Some(one_of("to", &his, v)?)),
            };
            let from = one_of("from", &open.labels, from)?;
            if !open.asked.contains(&from) {
                return Err(bad(format!("from: the clip does not move {}", open.labels[from])));
            }
            Ok((from, to))
        })
        .collect()
}

/// `key`, true or false, when it is given.
fn said(p: &P, key: &str, into: &mut bool) -> Result<(), RpcError> {
    if p.has(key) {
        *into = p.bool(key)?;
    }
    Ok(())
}

pub(super) fn matching(app: &mut App, p: &P) -> Reply {
    app.pose_character().map_err(super::failed)?;
    if let Some(file) = p.opt_str("file")? {
        app.match_open(Path::new(file)).map_err(refused)?;
    }
    let opened = |app: &App| app.pose.matching.open().cloned().ok_or_else(|| refused("no clip is open to match: give a file".to_owned()));
    let open = opened(app)?;
    if let Some(clip) = p.get("clip") {
        app.match_clip(one_of("clip", &open.clips, clip)?).map_err(refused)?;
    }
    let open = opened(app)?;
    let pairs = pairs(app, &open, p)?;
    let selected = p.get("select").map(|which| {
        let bone = one_of("select", &open.labels, which)?;
        if !open.asked.contains(&bone) {
            return Err(bad(format!("select: the clip does not move {}", open.labels[bone])));
        }
        Ok(bone)
    }).transpose()?;
    let mut fit = app.pose.matching.fit();
    match p.opt_str("fits")? {
        None => {}
        Some("height") => fit.size = None,
        Some("own") => fit.size = Some(App::match_own_size()),
        Some(v) => return Err(bad(format!("fits: height or own, not {v}"))),
    }
    said(p, "feet", &mut fit.feet)?;
    said(p, "hands", &mut fit.hands)?;
    said(p, "walks", &mut fit.walks)?;
    let (frame, make) = (p.opt_f32("frame")?, p.bool("make")?);
    app.pose.matching.set_fit(fit);
    if p.bool("again")? {
        app.match_again().map_err(refused)?;
    }
    for (from, to) in pairs {
        app.match_choose(from, to).map_err(refused)?;
    }
    if let Some(bone) = selected {
        app.match_pick(bone);
    }
    if let Some(frame) = frame {
        app.pose.matching.play.scrub(frame, open.frames());
    }
    if let Some(name) = p.opt_str("name")? {
        name.clone_into(&mut app.pose.matching.name);
    }
    let made = if make {
        let package = crate::api::packages::save_target(app, p.opt_str("package")?)?;
        Some(app.match_make(&package).map_err(|e| match e {
            CopyRefusal::Params(why) => err(code::INVALID_PARAMS, why),
            CopyRefusal::Refused(why) => refused(why),
            CopyRefusal::Failed(why) => err(code::FAILED, why),
        })?)
    } else {
        None
    };
    json_of(app, &open, made.as_ref())
}

fn json_of(app: &mut App, open: &Opened, made: Option<&SavedClip>) -> Reply {
    let worked = app.match_worked().map_err(refused)?;
    let nodes = app.pose_nodes().map_err(super::failed)?;
    let rows: Vec<Value> = worked
        .matched
        .rows
        .iter()
        .map(|row| {
            let label = &open.labels[row.source];
            json!({
                "index": row.source,
                "from": label,
                "to": row.target.map(|t| node_label(nodes, t)),
                "why": row.why.map(anim_edit::Why::id),
                "because": because(row, label),
                "follow": worked.follow.get(&row.source).map(|&t| node_label(nodes, t)),
            })
        })
        .collect();
    let m = &app.pose.matching;
    let fit = m.fit();
    Ok(json!({
        "file": open.path.display().to_string(),
        "clips": open.clips,
        "clip": open.clip,
        "frames": open.frames(),
        "frame": m.play.frame,
        "fits": if fit.size.is_none() { "height" } else { "own" },
        "feet": fit.feet,
        "hands": fit.hands,
        "walks": fit.walks,
        "name": m.name,
        "matched": worked.found(),
        "selected": m.picked.map(|bone| &open.labels[bone]),
        "rows": rows,
        "notes": worked.made.as_ref().map(|c| c.notes.clone()).unwrap_or_default(),
        "refused": worked.made.as_ref().err(),
        "made": made.map(|clip| json!({
            "doc": clip.doc,
            "package": clip.saved.package,
            "tag": clip.saved.tag,
            "map": clip.saved.map,
            "source": clip.saved.source,
            "item": clip.saved.item,
            "action": clip.action,
            "frames": clip.frames,
            "bones": clip.bones,
        })),
    }))
}
