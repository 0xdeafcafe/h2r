//! A render model's mesh methods (docs/apps/studio/model-editor.md, "Agent
//! API"): open a render model by name, select by mode, ids, a world box or
//! a grow, apply the editor's ops by name, read the live counts and save
//! into the edit target. Each edit is one `ModelAction::Apply`, so it is
//! one undo step of the map document, as the window's are.

use geometry_edit::mesh_edit::{DeleteWhat, MergeAt, MeshOp, SelectHow, SelectMode};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Reply, apply, def, err, mode_name, open_target, run, summary};
use crate::App;
use crate::app::mesh_tool;
use crate::app::model_edit::MeshSaveRefusal;
use crate::app::modeling::ModelAction;

pub(super) const OPEN: MethodDef = def(
    m::MESH_OPEN,
    "Open a render model (`mode`) of the open map for editing: `tag` is its id, its path or a unique part of the path (`warthog`); `section` picks a section, else the one with the most triangles. Enters edit mode on it (as geometry.open) and lists the model's sections",
    r#"{"tag":"string","section?":"integer"}"#,
    r#"{"target":"string","geometry":"render|collision|both","model":"string","name":"string","sections":"[{target,index,vertices,triangles,local,open}]","stats":"{verts,edges,faces,triangles,selected_verts,selected_edges,selected_faces}"}"#,
    r#"{"tag":"warthog"}"#,
);
pub(super) const OP: MethodDef = def(
    m::MESH_OP,
    "One edit of the selection by name, one undo step: move {by:[x,y,z]}; rotate {axis:x|y|z|[x,y,z], degrees, pivot?}; scale {by:number|[x,y,z], pivot?} (the pivot defaults to the selection's centre); extrude {distance?|offset?} (along the selection's normal, default the tool panel's distance; faces in face mode, else edges); delete {what?:verts|edges|faces|only_faces} (default the mode's kind); merge {at?:center|first|last, cursor?:[x,y,z]}; flip; normals (recalculate outward)",
    r#"{"op":"move|rotate|scale|extrude|delete|merge|flip|normals","by?":"[x,y,z]|number","axis?":"x|y|z|[x,y,z]","degrees?":"number","pivot?":"[x,y,z]","distance?":"number","offset?":"[x,y,z]","what?":"string","at?":"string","cursor?":"[x,y,z]","target?":"string"}"#,
    r#"{"target":"string","geometry":"render|collision|both","class":"string","moved":"integer","stats":"{verts,edges,faces,triangles,selected_verts,selected_edges,selected_faces}"}"#,
    r#"{"op":"move","by":[0,0,0.25]}"#,
);
pub(super) const STATS: MethodDef = def(
    m::MESH_STATS,
    "The open mesh's live counts (triangles as the export draws them) and its selection's by kind, the select mode, the write class, and why a save would be refused now",
    r#"{"target?":"string"}"#,
    r#"{"target":"string","geometry":"render|collision|both","mode":"vert|edge|face","verts":"integer","edges":"integer","faces":"integer","triangles":"integer","selected_verts":"integer","selected_edges":"integer","selected_faces":"integer","class":"string","moved":"integer","save_refusal":"string|null","allow_unverified":"boolean (the person's switch Allow unverified geometry writes)"}"#,
    r#"{}"#,
);
pub(super) const SAVE: MethodDef = def(
    m::MESH_SAVE,
    "Save the geometry edits into `package` (default the edit target) as a `map-patch` item: a BPS patch from the disc map to the map with the geometry edits alone, as the map's save writes them (sections re-encoded, bounds, grown raw blocks), and its base file. Saving again replaces the item's files. With no package and no edit target it goes to Unsorted (`scratch`). NO_DOCUMENT with no map or nothing edited; REFUSED, with the reason, when the map's save would refuse the edits (a format it cannot hold yet, Allow unverified geometry writes off) or the open map is a map package",
    r#"{"package?":"string"}"#,
    r#"{"package":"string","map":"string","item":"integer","patch":"string","base":"string","bytes":"integer","base_len":"integer","edited_len":"integer","changed":"boolean"}"#,
    r#"{}"#,
);

fn stats_json(app: &App, t: geometry_edit::Target) -> Value {
    let s = app.modeling.session.mesh(t).map(|m| m.stats()).unwrap_or_default();
    serde_json::to_value(s).unwrap_or(Value::Null)
}

fn invalid(msg: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, msg.into())
}

/// `mode` as a select mode.
pub(super) fn parse_mode(name: &str) -> Result<SelectMode, agent_proto::RpcError> {
    match name {
        "vert" => Ok(SelectMode::Vert),
        "edge" => Ok(SelectMode::Edge),
        "face" => Ok(SelectMode::Face),
        other => Err(invalid(format!("mode: {other:?} is not vert, edge or face"))),
    }
}

/// `mesh.select`: the mode first when given, then one of `all`, `none`,
/// `invert`, `ids`, `box` or `grow`, as one undo step.
pub(super) fn select(app: &mut App, p: &P) -> Reply {
    let t = open_target(app, p)?;
    let mesh = app.modeling.session.mesh(t).expect("open");
    let mode = match p.opt_str("mode")? {
        Some(name) => Some(parse_mode(name)?),
        None => None,
    };
    let mut ops: Vec<MeshOp> = mode.map(|mode| MeshOp::Mode { mode }).into_iter().collect();
    let how = match p.opt_str("op")?.unwrap_or("set") {
        "set" => SelectHow::Set,
        "add" => SelectHow::Add,
        "remove" => SelectHow::Remove,
        "toggle" => SelectHow::Toggle,
        other => return Err(invalid(format!("op: {other:?} is not set, add, remove or toggle"))),
    };
    let op = if p.bool("all")? {
        Some(MeshOp::SelectAll)
    } else if p.bool("none")? {
        Some(MeshOp::SelectNone)
    } else if p.bool("invert")? {
        Some(MeshOp::SelectInvert)
    } else if let Some(v) = p.get("ids") {
        let ids: Vec<u32> = serde_json::from_value(v.clone()).map_err(|e| invalid(format!("ids: {e}")))?;
        Some(MeshOp::Select { ids, how })
    } else if let Some(v) = p.get("box") {
        let (lo, hi) = match v {
            Value::Object(o) => (o.get("min").cloned(), o.get("max").cloned()),
            Value::Array(a) if a.len() == 2 => (Some(a[0].clone()), Some(a[1].clone())),
            _ => (None, None),
        };
        let corner = |c: Option<Value>| -> Result<[f32; 3], agent_proto::RpcError> {
            serde_json::from_value(c.unwrap_or(Value::Null))
                .map_err(|_| invalid("box: give {min:[x,y,z], max:[x,y,z]} or [[x,y,z],[x,y,z]]"))
        };
        let (lo, hi) = (corner(lo)?, corner(hi)?);
        let ids = mesh.ids_in_box(mode.unwrap_or(mesh.selection().mode()), lo, hi);
        Some(MeshOp::Select { ids, how })
    } else if let Some(grow) = p.opt_str("grow")? {
        Some(match grow {
            "more" => MeshOp::SelectMore,
            "less" => MeshOp::SelectLess,
            "linked" => MeshOp::SelectLinked,
            other => return Err(invalid(format!("grow: {other:?} is not more, less or linked"))),
        })
    } else {
        None
    };
    match op {
        Some(op) => ops.push(op),
        None if ops.is_empty() => return Err(invalid("give mode, ids, box, grow, all, none or invert")),
        None => {}
    }
    apply(app, t, ops, None)?;
    let mesh = app.modeling.session.mesh(t).expect("open");
    Ok(json!({
        "target": t.id(),
        "geometry": app.desk().geometry_kind(t).name(),
        "mode": mode_name(mesh.selection().mode()),
        "selected": mesh.selection().len(),
        "stats": stats_json(app, t),
    }))
}

/// `axis` as a direction: a letter or a vector.
fn axis(v: &Value) -> Result<[f32; 3], agent_proto::RpcError> {
    match v.as_str() {
        Some("x") => Ok([1.0, 0.0, 0.0]),
        Some("y") => Ok([0.0, 1.0, 0.0]),
        Some("z") => Ok([0.0, 0.0, 1.0]),
        _ => serde_json::from_value::<[f32; 3]>(v.clone())
            .ok()
            .filter(|a| a.iter().any(|c| *c != 0.0) && a.iter().all(|c| c.is_finite()))
            .ok_or_else(|| invalid(format!("axis: {v} is not x, y, z or a direction"))),
    }
}

/// `mesh.op`'s params as the op they name.
fn named_op(app: &App, t: geometry_edit::Target, p: &P) -> Result<MeshOp, agent_proto::RpcError> {
    use geometry_edit::mesh_edit::Affine;
    let mesh = app.modeling.session.mesh(t).expect("open");
    let pivot = p.opt_vec3("pivot")?;
    Ok(match p.str("op")? {
        "move" => MeshOp::Transform {
            matrix: Affine::translate(p.vec3("by")?).rows,
            pivot,
        },
        "rotate" => {
            let a = axis(p.get("axis").ok_or_else(|| invalid("axis is required"))?)?;
            let degrees = p.opt_f32("degrees")?.ok_or_else(|| invalid("degrees is required"))?;
            MeshOp::Transform {
                matrix: Affine::rotate(a, degrees.to_radians()).rows,
                pivot,
            }
        }
        "scale" => {
            let s = match p.get("by") {
                Some(v) if v.is_number() => [v.as_f64().unwrap_or(1.0) as f32; 3],
                Some(_) => p.vec3("by")?,
                None => return Err(invalid("by is required")),
            };
            MeshOp::Transform {
                matrix: Affine::scale(s).rows,
                pivot,
            }
        }
        "extrude" => {
            let offset = match (p.opt_vec3("offset")?, p.opt_f32("distance")?) {
                (Some(o), None) => o,
                (None, d) => mesh_tool::extrude_offset(mesh, d.unwrap_or(app.modeling.tool.params.extrude)),
                (Some(_), Some(_)) => return Err(invalid("give distance or offset, not both")),
            };
            if mesh.selection().mode() == SelectMode::Face {
                MeshOp::ExtrudeFaces { offset }
            } else {
                MeshOp::ExtrudeEdges { offset }
            }
        }
        "delete" => {
            let what = match p.opt_str("what")? {
                Some(w) => serde_json::from_value::<DeleteWhat>(json!(w))
                    .map_err(|_| invalid(format!("what: {w:?} is not verts, edges, faces or only_faces")))?,
                None => match mesh.selection().mode() {
                    SelectMode::Vert => DeleteWhat::Verts,
                    SelectMode::Edge => DeleteWhat::Edges,
                    SelectMode::Face => DeleteWhat::Faces,
                },
            };
            MeshOp::Delete { what }
        }
        "merge" => {
            let at = match (p.opt_str("at")?, p.opt_vec3("cursor")?) {
                (_, Some(c)) => MergeAt::Cursor(c),
                (None | Some("center"), None) => MergeAt::Center,
                (Some("first"), None) => MergeAt::First,
                (Some("last"), None) => MergeAt::Last,
                (Some(other), None) => return Err(invalid(format!("at: {other:?} is not center, first or last"))),
            };
            MeshOp::Merge { at }
        }
        "flip" => MeshOp::Flip,
        "normals" => MeshOp::RecalcNormals,
        other => {
            return Err(invalid(format!(
                "op: {other:?} is not move, rotate, scale, extrude, delete, merge, flip or normals"
            )));
        }
    })
}

pub(super) fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::MESH_OPEN => {
            if app.session.source().is_none() {
                return Err(err(code::NO_DOCUMENT, "no map is open (source.open)"));
            }
            let section = p.opt_u64("section")?.map(|s| s as u32);
            let model = app.find_model(p.str("tag")?).map_err(invalid)?;
            let (t, list) = app.model_section(model, section).map_err(|e| err(code::REFUSED, e))?;
            run(app, ModelAction::Open(t))?;
            let g = &app.modeling.session;
            let sections: Vec<Value> = list
                .iter()
                .map(|s| {
                    json!({
                        "target": s.target.id(),
                        "index": s.target.index,
                        "vertices": s.vertices,
                        "triangles": s.triangles,
                        "local": s.local,
                        "open": g.is_open(s.target),
                    })
                })
                .collect();
            let name = list.first().map_or_else(String::new, |s| s.tag_name.clone());
            Ok(json!({
                "target": t.id(),
                "geometry": app.desk().geometry_kind(t).name(),
                "model": format!("{:#010x}", model.0),
                "name": name,
                "sections": sections,
                "stats": stats_json(app, t),
            }))
        }
        m::MESH_OP => {
            let t = open_target(app, p)?;
            let op = named_op(app, t, p)?;
            apply(app, t, vec![op], None)?;
            let mut v = summary(app, t);
            v["stats"] = stats_json(app, t);
            Ok(v)
        }
        m::MESH_STATS => {
            let t = open_target(app, p)?;
            let mut v = stats_json(app, t);
            let mode = app.modeling.session.mesh(t).map_or(SelectMode::Vert, |m| m.selection().mode());
            let s = summary(app, t);
            v["target"] = s["target"].clone();
            v["geometry"] = s["geometry"].clone();
            v["mode"] = json!(mode_name(mode));
            v["class"] = s["class"].clone();
            v["moved"] = s["moved"].clone();
            v["save_refusal"] = json!(app.geometry_save_refusal());
            v["allow_unverified"] = json!(app.modeling.allow_unverified);
            Ok(v)
        }
        m::MESH_SAVE => {
            let saved = app.save_mesh_edits(p.opt_str("package")?).map_err(|e| match e {
                MeshSaveRefusal::NoDocument(m) => err(code::NO_DOCUMENT, m),
                MeshSaveRefusal::Refused(m) => err(code::REFUSED, m),
            })?;
            Ok(json!({
                "package": saved.package,
                "map": saved.map,
                "item": saved.item,
                "patch": saved.patch,
                "base": saved.base,
                "bytes": saved.bytes,
                "base_len": saved.base_len,
                "edited_len": saved.edited_len,
                "changed": saved.changed,
            }))
        }
        _ => unreachable!("routed by geometry::call"),
    }
}
