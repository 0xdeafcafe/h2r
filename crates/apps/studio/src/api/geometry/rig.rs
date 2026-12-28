//! `rig.*`: a render model's bones, its markers and how much each vertex
//! follows each bone (docs/tools/anim-edit/animation-documents.md, "The
//! rig"). Weights are edited on the section in edit mode, one undo step of
//! the map each, as any mesh edit is; bones and markers are the tags'.

use geometry_edit::mesh_edit::{Bind, Falloff, VertId, WeightBrush, WeightStroke, WeightsOn};
use geometry_edit::{Bone, RigEdit, Target, TargetKind};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Reply, def, err, open_target, refused, run, summary};
use crate::App;
use crate::app::modeling::ModelAction;
use crate::app::rig::bones::BoneEdit;
use crate::app::rig::{MarkerEdit, bone_name, nodes};
use crate::app::{Action, Refused};

pub(super) const READ: MethodDef = def(
    m::RIG_READ,
    "A render model's bones at rest, its markers with their unsaved edits, and, for a section open in edit mode, how much of it follows each bone. tag names the model; without one it is the model of target, or of the section in edit mode. A marker's at and turn are from its bone; a name may have several places (index), each for any region and permutation (-1) or one",
    r#"{"tag?":"string (a mode)","target?":"string"}"#,
    r#"{"tag":"string","bones":"[{index,name,parent:integer|null,joint:[x,y,z]}]","markers":"[{name,index,bone,bone_name,at:[x,y,z],turn:[x,y,z,w],scale,region,permutation}]","weights":"{target,vertices,most,rigid:integer|null,bones:[{bone,name,vertices,weight}]}|null"}"#,
    r#"{"tag":"mode:invented\\stickman"}"#,
);

pub(super) const BONES: MethodDef = def(
    m::RIG_BONES,
    "Edit a character's bones, as one undo step: every edit or none. The body, the model, its clips, collision, physics and damage each keep the skeleton, and all are written, with every other model that shares one (models). Each edit has do: add {name, parent, at?, turn?}, last in the list, so no clip or vertex changes; rename {bone, name}; move {bone, at?, turn?}, where it rests, with what is under it and without moving the skin; link {bone, parent}, leaving it where it stands (a clip that turns it turns it from its new parent); follow {section, bone}, for a section with no weights; remove {bone}, the last one this project added and once no clip, marker, part or weight has it. at and turn are from the parent. Refused past 255 bones, for a body with mixes of bones, and where the clips have no bit free for one more (every 32). A list grows past its room only with map growth on",
    r#"{"tag":"string (a mode, hlmt or object)","edits":"[{do,...}]"}"#,
    r#"{"tag":"string (the mode)","done":"[string] (what each edit did)","bones":"[{index,name,parent:integer|null,at:[x,y,z],turn:[x,y,z,w],joint:[x,y,z]}]","models":"[string] (the hlmts that change with it)"}"#,
    r#"{"tag":"mode:invented\\stickman","edits":[{"do":"add","name":"hand","parent":"arm","at":[1,0,0]}]}"#,
);

pub(super) const BIND: MethodDef = def(
    m::RIG_BIND,
    "Weight the open model section to its bones, as one undo step. Each vertex starts on the nearest bone behind the surface and every other bone's distance is measured along the surface, so a hand by a hip does not follow the leg. bones are the ones to use: the ones it follows now when absent, or every bone of the model when it follows only one. sharpness is how quickly a bone lets go, 1 (wide bends) to 16; influences the most bones a vertex follows. on is all, selected, unweighted or a list of vertex ids. Up to 40 bones a section. A section that had no room for the bones is written again; one that followed a single bone whole shows in a running game after a reload",
    r#"{"target?":"string","bones?":"[string|integer]","sharpness?":"number (default 4)","influences?":"integer 1 to 4 (default 4)","on?":"all|selected|unweighted|[integer] (default all)"}"#,
    r#"{"target":"string","geometry":"string","class":"string","moved":"integer (vertices that stand elsewhere than saved: none by a weight)","weighed":"integer (vertices whose weights are not the saved ones)","weights":"{target,vertices,most,rigid,bones:[{bone,name,vertices,weight}]}"}"#,
    r#"{"bones":["body","arm"]}"#,
);

pub(super) const PAINT: MethodDef = def(
    m::RIG_PAINT,
    "One brush stroke of one bone's weight on the open model section, as one undo step (or merged with the strokes before it that give the same merge). brush is add or take (by strength at the centre), smooth (toward the neighbours' mean, by that fraction) or set (toward strength). centre is one dab, points a stroke's path, radius is in world units. What the bone gains the vertex's others give in their shares, and what it loses they take; rest names the bone that takes it where there is no other (default the bone's parent). A stroke stays on the surface joined to the point under it unless through is true",
    r#"{"target?":"string","bone":"string|integer","brush":"add|take|smooth|set","centre?":"[x,y,z]","points?":"[[x,y,z]]","radius":"number","strength?":"number 0 to 1 (default 0.5)","falloff?":"smooth|linear|sphere|constant","rest?":"string|integer","through?":"boolean","on?":"all|selected|unweighted|[integer]","merge?":"integer"}"#,
    r#"{"target":"string","geometry":"string","class":"string","moved":"integer (vertices that stand elsewhere than saved: none by a weight)","weighed":"integer (vertices whose weights are not the saved ones)","weights":"{target,vertices,most,rigid,bones:[{bone,name,vertices,weight}]}"}"#,
    r#"{"bone":"arm","brush":"add","centre":[0.1,0.1,0.1],"radius":0.2}"#,
);

pub(super) const WEIGHTS: MethodDef = def(
    m::RIG_WEIGHTS,
    "The bones that vertices of the open model section follow, strongest first; or with set, give them these weights exactly, as one undo step. set shares are of their sum. on is selected (the default), all, unweighted or a list of vertex ids; a read lists at most 256 of them",
    r#"{"target?":"string","on?":"all|selected|unweighted|[integer]","set?":"[{bone:string|integer,weight:number}] (up to 4)"}"#,
    r#"{"target":"string","class":"string","vertices":"[{id,weights:[{bone,name,weight}]}]","more":"integer (vertices past those listed)"}"#,
    r#"{"on":[0,1]}"#,
);

pub(super) const MARKERS: MethodDef = def(
    m::RIG_MARKERS,
    "Edit a render model's markers, as one undo step of the tag: every edit or none. Each edit has do: add {name, bone, at?, turn?, scale?, region?, permutation?}, one more place when the model has the name; set {name, index?, and any of those}; rename {name, to}, every place of it (string_id.rename also changes what asks for it); remove {name, index?}, all its places without an index. at and turn are from the bone; region and permutation are places in the model's lists, -1 for any. A list grows past its room only with map growth on",
    r#"{"tag":"string (a mode)","edits":"[{do,...}]"}"#,
    r#"{"tag":"string","done":"[string] (what each edit did)","markers":"[{name,index,bone,bone_name,at,turn,scale,region,permutation}]"}"#,
    r#"{"tag":"mode:invented\\stickman","edits":[{"do":"add","name":"badge","bone":"arm","at":[0.1,0,0]}]}"#,
);

/// Vertices one read lists.
const LISTED: usize = 256;

fn invalid(message: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, message)
}

pub(super) fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::RIG_READ => read(app, p),
        m::RIG_BONES => edit_bones(app, p),
        m::RIG_BIND => {
            let (t, bones) = section(app, p)?;
            let picked: Vec<Value> = match p.get("bones") {
                None => Vec::new(),
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| invalid(format!("bones: {e}")))?,
            };
            let edit = RigEdit::Bind {
                bones: picked.iter().map(|b| bone(&bones, "bones", b)).collect::<Result<_, _>>()?,
                sharpness: p.opt_f32("sharpness")?.unwrap_or(Bind::SHARPNESS),
                influences: match p.opt_u64("influences")? {
                    None => Bind::INFLUENCES,
                    Some(n) => u8::try_from(n).map_err(|_| invalid("influences: 1 to 4"))?,
                },
                on: on(p)?.unwrap_or_default(),
            };
            apply(app, t, edit, None)
        }
        m::RIG_PAINT => {
            let (t, bones) = section(app, p)?;
            let edit = RigEdit::Paint(stroke(p, &bones)?);
            apply(app, t, edit, p.opt_u64("merge")?)
        }
        m::RIG_WEIGHTS => weights(app, p),
        m::RIG_MARKERS => markers(app, p),
        _ => unreachable!("listed in METHODS"),
    }
}

/// The open model section `target` names, and its model's bones.
fn section(app: &mut App, p: &P) -> Result<(Target, Vec<Bone>), agent_proto::RpcError> {
    let t = open_target(app, p)?;
    app.weights_follow(t.tag);
    let bones = app.modeling.session.skeleton(t).map_err(|e| err(code::REFUSED, e.to_string()))?;
    Ok((t, bones.to_vec()))
}

/// A bone by name or number.
fn bone(bones: &[Bone], param: &str, want: &Value) -> Result<u8, agent_proto::RpcError> {
    let named: anim_edit::Bone = serde_json::from_value(want.clone())
        .map_err(|_| invalid(format!("{param}: {want} is not a bone's name or number")))?;
    let at = named.find(&nodes(bones)).map_err(|e| invalid(format!("{param}: {e}")))?;
    u8::try_from(at).map_err(|_| invalid(format!("{param}: a vertex cannot follow bone {at}")))
}

/// The `on` param: which vertices.
fn on(p: &P) -> Result<Option<WeightsOn>, agent_proto::RpcError> {
    let bad = || invalid("on: expected all, selected, unweighted or a list of vertex ids");
    Ok(match p.get("on") {
        None => None,
        Some(Value::String(s)) => Some(match s.as_str() {
            "all" => WeightsOn::All,
            "selected" => WeightsOn::Selected,
            "unweighted" => WeightsOn::Unweighted,
            _ => return Err(bad()),
        }),
        Some(v) => Some(WeightsOn::Verts(serde_json::from_value(v.clone()).map_err(|_| bad())?)),
    })
}

fn stroke(p: &P, bones: &[Bone]) -> Result<WeightStroke, agent_proto::RpcError> {
    let name = p.str("brush")?;
    let brush = WeightBrush::parse(name)
        .ok_or_else(|| invalid(format!("brush: {name:?} is not add, take, smooth or set")))?;
    let points = match (p.opt_vec3("centre")?, p.get("points")) {
        (Some(c), None) => vec![c],
        (None, Some(v)) => serde_json::from_value(v.clone()).map_err(|e| invalid(format!("points: {e}")))?,
        _ => return Err(invalid("give centre or points, not both")),
    };
    let falloff = match p.opt_str("falloff")? {
        None => Falloff::default(),
        Some(f) => Falloff::parse(f)
            .ok_or_else(|| invalid(format!("falloff: {f:?} is not smooth, linear, sphere or constant")))?,
    };
    Ok(WeightStroke {
        node: bone(bones, "bone", p.get("bone").unwrap_or(&Value::Null))?,
        brush,
        points,
        radius: p.opt_f32("radius")?.ok_or_else(|| invalid("radius: give a number"))?,
        strength: p.opt_f32("strength")?.unwrap_or(0.5),
        falloff,
        rest: p.get("rest").map(|r| bone(bones, "rest", r)).transpose()?,
        through: p.has("through") && p.bool("through")?,
        on: on(p)?.unwrap_or_default(),
    })
}

/// Run `edit` as one undo step: what the section's weights are after it.
fn apply(app: &mut App, t: Target, edit: RigEdit, merge: Option<u64>) -> Reply {
    if merge.is_none() {
        run(app, ModelAction::Seal)?;
    }
    app.perform(Action::Model(ModelAction::Rig { target: t, edit, merge }), false).map_err(|failure| {
        match failure {
            Refused::Failed(reason) => err(code::REFUSED, reason),
            other => refused(other),
        }
    })?;
    let mut v = summary(app, t);
    let check = app.modeling.session.check(Some(t));
    v["weighed"] = json!(check.first().map_or(0, |c| c.weighed));
    v["weights"] = weights_json(app, t)?;
    Ok(v)
}

fn weights_json(app: &App, t: Target) -> Reply {
    let failed = |e: geometry_edit::Error| err(code::REFUSED, e.to_string());
    let session = &app.modeling.session;
    let (bones, read) = (session.skeleton(t).map_err(failed)?, session.rig_read(t).map_err(failed)?);
    let by_bone: Vec<Value> = read
        .bones
        .iter()
        .map(|b| {
            let name = bone_name(bones, usize::from(b.bone));
            json!({ "bone": b.bone, "name": name, "vertices": b.vertices, "weight": b.weight })
        })
        .collect();
    Ok(json!({
        "target": t.id(),
        "vertices": read.vertices,
        "most": read.most,
        "rigid": read.rigid,
        "bones": by_bone,
    }))
}

fn weights(app: &mut App, p: &P) -> Reply {
    let (t, bones) = section(app, p)?;
    let on = on(p)?.unwrap_or(WeightsOn::Selected);
    if let Some(set) = p.get("set") {
        let list = set.as_array().ok_or_else(|| invalid("set: expected [{bone, weight}]"))?;
        let one = |w: &Value| -> Result<(u8, f32), agent_proto::RpcError> {
            let much = w["weight"].as_f64().ok_or_else(|| invalid("set: each needs a weight"))?;
            Ok((bone(&bones, "set", &w["bone"])?, much as f32))
        };
        let weights = list.iter().map(one).collect::<Result<Vec<_>, _>>()?;
        apply(app, t, RigEdit::Set { weights, on: on.clone() }, None)?;
    }
    let session = &app.modeling.session;
    let mesh = session.mesh(t).ok_or_else(|| err(code::NO_DOCUMENT, format!("{t} is not open")))?;
    let ids: Vec<VertId> = match on {
        WeightsOn::All => mesh.vert_ids().collect(),
        WeightsOn::Selected => mesh.selection().verts().filter(|&v| mesh.is_vert(v)).collect(),
        WeightsOn::Unweighted => mesh.vert_ids().filter(|&v| mesh.skin(v).is_none()).collect(),
        WeightsOn::Verts(ids) => ids.into_iter().map(VertId).collect(),
    };
    if let Some(v) = ids.iter().find(|&&v| !mesh.is_vert(v)) {
        return Err(invalid(format!("on: the mesh has no vertex {}", v.0)));
    }
    let mut out = Vec::new();
    for &v in ids.iter().take(LISTED) {
        let held = session.vertex_weights(t, v).map_err(|e| err(code::REFUSED, e.to_string()))?;
        let held: Vec<Value> = held
            .iter()
            .map(|&(b, w)| json!({ "bone": b, "name": bone_name(&bones, usize::from(b)), "weight": w }))
            .collect();
        out.push(json!({ "id": v.0, "weights": held }));
    }
    let class = summary(app, t)["class"].clone();
    Ok(json!({
        "target": t.id(),
        "class": class,
        "more": ids.len() - out.len(),
        "vertices": out,
    }))
}

fn markers_json(app: &App, tag: map::TagId, bones: &[Bone]) -> Reply {
    let list = app.model_markers(tag).map_err(|e| err(code::REFUSED, e))?;
    let one = |m: &crate::app::rig::Marker| {
        let mut v = serde_json::to_value(m).unwrap_or(Value::Null);
        v["bone_name"] = json!(bone_name(bones, usize::from(m.bone)));
        v
    };
    Ok(Value::Array(list.iter().map(one).collect()))
}

fn tag_key(app: &App, tag: map::TagId) -> String {
    let named = app.shown_tags().tag(tag).map(|t| format!("{}:{}", t.group, t.name));
    named.unwrap_or_else(|| format!("{:#010x}", tag.0))
}

fn read(app: &mut App, p: &P) -> Reply {
    let active = match p.opt_str("target")? {
        Some(_) => Some(open_target(app, p)?),
        None => app.modeling.session.active,
    }
    .filter(|t| t.kind == TargetKind::ModeSection && app.modeling.session.is_open(*t));
    let tag = if p.has("tag") {
        super::super::tag_fields::resolve(app, p)?
    } else {
        let none = || err(code::NO_DOCUMENT, "give tag, or open a model's section (mesh.open)");
        // The tags are read when a method first asks for one.
        let tag = active.ok_or_else(none)?.tag;
        let by_id = json!({ "tag": format!("{:#010x}", tag.0) });
        super::super::tag_fields::resolve(app, &P(&by_id))?
    };
    let refuse = |e: String| err(code::REFUSED, e);
    let bones = app.model_bones(tag).map_err(refuse)?;
    let listed: Vec<Value> = bones
        .iter()
        .enumerate()
        .map(|(i, b)| json!({ "index": i, "name": b.name, "parent": b.parent, "joint": b.joint() }))
        .collect();
    let weights = match active.filter(|t| t.tag == tag) {
        Some(t) => weights_json(app, t)?,
        None => Value::Null,
    };
    Ok(json!({
        "tag": tag_key(app, tag),
        "bones": listed,
        "markers": markers_json(app, tag, &bones)?,
        "weights": weights,
    }))
}

fn edit_bones(app: &mut App, p: &P) -> Reply {
    let given = super::super::tag_fields::resolve(app, p)?;
    let edits: Vec<BoneEdit> = serde_json::from_value(p.get("edits").cloned().unwrap_or(Value::Null))
        .map_err(|e| invalid(format!("edits: {e}")))?;
    let refuse = |e: String| err(code::REFUSED, e);
    let tag = app.body_named(given).map_err(refuse)?;
    let done = app.edit_bones(tag, &edits, None).map_err(refuse)?;
    let rest = app.rest_bones(tag).map_err(refuse)?;
    let stands = app.model_bones(tag).map_err(refuse)?;
    let bones: Vec<Value> = rest
        .iter()
        .zip(&stands)
        .enumerate()
        .map(|(i, (b, s))| {
            json!({ "index": i, "name": b.name, "parent": s.parent, "at": b.at, "turn": b.turn, "joint": s.joint() })
        })
        .collect();
    Ok(json!({
        "tag": tag_key(app, tag),
        "done": done,
        "bones": bones,
        "models": app.bone_sharers(tag).map_err(refuse)?,
    }))
}

fn markers(app: &mut App, p: &P) -> Reply {
    let tag = super::super::tag_fields::resolve(app, p)?;
    let edits: Vec<MarkerEdit> = serde_json::from_value(p.get("edits").cloned().unwrap_or(Value::Null))
        .map_err(|e| invalid(format!("edits: {e}")))?;
    let refuse = |e: String| err(code::REFUSED, e);
    let done = app.edit_model_markers(tag, &edits).map_err(refuse)?;
    let bones = app.model_bones(tag).map_err(refuse)?;
    Ok(json!({
        "tag": tag_key(app, tag),
        "done": done,
        "markers": markers_json(app, tag, &bones)?,
    }))
}

#[cfg(test)]
#[path = "rig_tests.rs"]
mod tests;
