//! `blockout.mode`, `.add`, `.set` and `.remove` (docs/apps/studio/blockout.md,
//! "Interfaces"): a level's brushes edited as block-out mode edits them. Each
//! edit is one step of the window's undo, writes the package's
//! `blockout.yaml` before it counts, and rebuilds the Draft preview
//! (`app::blockout`); none needs a game, and none rebuilds the map: the
//! answer's `waits` names what does (`blockout.build`).

use std::collections::BTreeMap;

use agent_proto::RpcError;
use blockout_build::Form;
use forge_shapes::Shape;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::blockout::{self as edit, Change, Spec};
use crate::app::blockout_tools as tools;

/// The block-out editing methods.
pub struct BlockoutEdit;

impl Provider for BlockoutEdit {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::BLOCKOUT_MODE,
                "Block-out mode of the World, and what it holds. With `on`, turns the mode on (it follows the package's blockout.yaml and reads the gauges from the base when it can) or off. Answers the mode, the package, the brush count, the picked brush, the grid, whether the gauges are read (and why not) and the Draft preview of the document as last built: `ok` (the merged level passes its check), faces, triangles, buried faces and problems, or `error` when it does not build. While the mode is on the window's Undo and Redo take this document's steps. NO_DOCUMENT when `on` is true and the package has no document",
                r#"{"on?":"boolean","map?":"string (a package; default the open one)","select?":"string (a brush id; \"\" clears)","tool?":"box|floor|wall|ramp|wedge|stairs|platform|cover|pillar|arch|rock|bridge|water","cut?":"boolean (new brushes cut)","snap?":"{face?: boolean, gauge?: boolean}"}"#,
                r#"{"on":"boolean","map":"string|null","brushes":"integer","selected":"string|null","grid":"integer|null","gauges":"boolean","gauges_error":"string|null","can_undo":"boolean","can_redo":"boolean","tool":"string","cut":"boolean","snap":"{face,gauge}","groups":"[{group,members}]","preview":"{ok,faces,triangles,buried,problems}|{ok,error}|null"}"#,
                "{}",
            ),
            def(
                m::BLOCKOUT_ADD,
                "Adds a brush to the package's block-out document, at the end of its list (a cut takes from the brushes before it), as one undo step. Give a `kind` (a tool: box, floor, wall, ramp, stairs, platform, cover, pillar, arch, rock, water; it supplies the shape, size and param not given) or a `shape` and `size` (units, a hundredth of a world unit); `at` is the brush's lowest corner in world units, not snapped; `id` defaults to <kind>-<n>; `form` is structure (default), piece, clip or cut; `faces` the brush's own materials by role; `group` ties brushes together for one remove. The document is written and the Draft preview rebuilt; the map is not (`waits`). INVALID_PARAMS when the document would not take the brush, naming it; NO_DOCUMENT when the package has none",
                r#"{"kind?":"string","shape?":"string","size?":"[x,y,z] units","param?":"integer","at":"[x,y,z] world units","yaw?":"degrees","form?":"structure|piece|clip|cut|water","faces?":"{floor?,wall?,ceiling?,trim?,water?}","group?":"string","id?":"string","map?":"string (a package; default the open one)"}"#,
                r#"{"id":"string","name":"string (the piece's canonical name)","brush":"{id,shape,size,at,...}","verdicts":"[{row,ok}] ([] while the gauges are unread)","preview":"object","waits":"[string]"}"#,
                r#"{"kind":"cover","at":[1,1,0]}"#,
            ),
            def(
                m::BLOCKOUT_SET,
                "Changes a brush of the document by `id`: any of kind, shape, size, param, at, yaw, form, faces (replaces the brush's own materials; {} clears) and group (null clears), as one undo step. The document is written and the Draft preview rebuilt; the map is not (`waits`). INVALID_PARAMS for an unknown brush or a change the document would not take; NO_DOCUMENT when the package has none",
                r#"{"id":"string","kind?":"string|null","shape?":"string","size?":"[x,y,z] units","param?":"integer","at?":"[x,y,z] world units","yaw?":"degrees","form?":"structure|piece|clip|cut|water","faces?":"{floor?,wall?,ceiling?,trim?,water?}","group?":"string|null","map?":"string (a package; default the open one)"}"#,
                r#"{"brush":"{id,shape,size,at,...}","name":"string","verdicts":"[{row,ok}]","preview":"object","waits":"[string]"}"#,
                r#"{"id":"ramp","size":[512,256,64]}"#,
            ),
            def(
                m::BLOCKOUT_REMOVE,
                "Removes a brush by `id`, or every brush of a `group`, as one undo step. The document is written and the Draft preview rebuilt; the map is not (`waits`). INVALID_PARAMS for neither or both of id and group, or one that names nothing; NO_DOCUMENT when the package has none",
                r#"{"id?":"string","group?":"string","map?":"string (a package; default the open one)"}"#,
                r#"{"removed":"[string]","preview":"object","waits":"[string]"}"#,
                r#"{"id":"ramp"}"#,
            ),
            def(
                m::BLOCKOUT_PLACE,
                "Makes what a brush tool of the World makes from a gesture, as one undo step: the same function the pointer calls. `tool` is box, floor, platform, water (a rectangle from `from` to `to`, on the ground, world units), wall, ramp, wedge, stairs or bridge (a line from `from` to `to`: a wall's length, a ramp's foot to its top, a bridge's two ends; the turn snaps to 15 degrees, the length to the grid) or cover, pillar, arch or rock (a click at `from`). With the gauge snap on (`blockout.mode`) a height or length stops on a gauge within a grid step (stand, crouch, the step and its multiples, the jump, a vehicle's width) and `notes` names which; stairs take their riser from the step gauge; a ramp is as wide as the widest vehicle; a bridge is a deck and two rails in one group. A cut when `blockout.mode` has `cut`. The first brush made is picked. INVALID_PARAMS for an unknown tool or a brush the document would not take; NO_DOCUMENT when the package has none",
                r#"{"tool":"string","from":"[x,y] world units","to?":"[x,y] world units (default from)","map?":"string (a package; default the open one)"}"#,
                r#"{"ids":"[string]","brushes":"[{id,shape,size,at,...}]","notes":"[string]","preview":"object","waits":"[string]"}"#,
                r#"{"tool":"ramp","from":[0,0],"to":[5.12,0]}"#,
            ),
            def(
                m::BLOCKOUT_GROUP,
                "Puts brushes `ids` in one group `group` (default a new `group-<n>`), or takes them out of any with `group` null, as one undo step. A group is picked and moved as one, removed by `blockout.remove {group}`, and a node of its own in the Outline. INVALID_PARAMS for no ids, an unknown brush or an empty group name; NO_DOCUMENT when the package has none",
                r#"{"ids":"[string]","group?":"string|null","map?":"string (a package; default the open one)"}"#,
                r#"{"group":"string|null","members":"[string]","groups":"[{group,members}]","preview":"object","waits":"[string]"}"#,
                r#"{"ids":["b12","b13"],"group":"red-base"}"#,
            ),
            def(
                m::BLOCKOUT_MOVE,
                "Moves a brush `id`, or every brush of its group when it has one and `whole` is true (default), or every brush of `group`, by `by` world units, as one undo step. INVALID_PARAMS for neither or both of id and group, one that names nothing, or a move the document would not take; NO_DOCUMENT when the package has none",
                r#"{"id?":"string","group?":"string","by":"[x,y,z] world units","whole?":"boolean (default true)","map?":"string (a package; default the open one)"}"#,
                r#"{"moved":"[string]","preview":"object","waits":"[string]"}"#,
                r#"{"id":"b12","by":[1,0,0]}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::BLOCKOUT_MODE => Some(mode(app, &p)),
            m::BLOCKOUT_ADD => Some(add(app, &p)),
            m::BLOCKOUT_SET => Some(set(app, &p)),
            m::BLOCKOUT_REMOVE => Some(remove(app, &p)),
            m::BLOCKOUT_PLACE => Some(place(app, &p)),
            m::BLOCKOUT_GROUP => Some(group(app, &p)),
            m::BLOCKOUT_MOVE => Some(move_(app, &p)),
            _ => None,
        }
    }
}

fn invalid(msg: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, msg)
}

/// What the preview and the next step wait on.
fn waits() -> Value {
    json!(["blockout.build"])
}

fn mode_json(app: &App) -> Value {
    let b = &app.blockout;
    json!({
        "on": b.on,
        "map": b.map(),
        "brushes": b.doc().map_or(0, |d| d.brushes.len()),
        "selected": b.selected,
        "grid": b.doc().map(|d| d.grid),
        "gauges": b.gauges.is_some(),
        "gauges_error": b.gauges_error,
        "can_undo": b.can_undo(),
        "can_redo": b.can_redo(),
        "tool": b.tool,
        "cut": b.new_cut,
        "snap": {"face": b.snaps.face, "gauge": b.snaps.gauge},
        "groups": b.doc().map(|d| tools::groups(d).into_iter().map(|(g, m)| json!({"group": g, "members": m})).collect::<Vec<_>>()),
        "preview": b.preview_json(),
    })
}

fn mode(app: &mut App, p: &P) -> Reply {
    let map = p.opt_str("map")?;
    match p.get("on") {
        Some(_) if p.bool("on")? => {
            app.blockout_set_mode(true, map)?;
        }
        Some(_) => app.blockout_set_mode(false, None)?,
        None if map.is_some() => app.blockout_follow(map)?,
        None => {}
    }
    if let Some(tool) = p.opt_str("tool")? {
        if tools::gesture(tool).is_none() {
            return Err(invalid(format!("tool: one of {}, not {tool:?}", tools::TOOLS.join(", "))));
        }
        app.blockout.tool = tool.to_owned();
    }
    if p.has("cut") {
        app.blockout.new_cut = p.bool("cut")?;
    }
    if let Some(snap) = p.get("snap") {
        for (key, slot) in [("face", &mut app.blockout.snaps.face), ("gauge", &mut app.blockout.snaps.gauge)] {
            match snap.get(key) {
                None => {}
                Some(Value::Bool(on)) => *slot = *on,
                Some(v) => return Err(invalid(format!("snap.{key}: true or false, not {v}"))),
            }
        }
    }
    if let Some(id) = p.opt_str("select")? {
        if id.is_empty() {
            app.blockout.selected = None;
        } else if app.blockout.doc().is_some_and(|d| d.brush(id).is_some()) {
            app.blockout.selected = Some(id.to_owned());
        } else {
            return Err(invalid(format!("select: no brush {id:?} in the document")));
        }
    }
    Ok(mode_json(app))
}

fn units(p: &P, key: &str) -> Result<Option<[u16; 3]>, RpcError> {
    let Some(v) = p.get(key) else { return Ok(None) };
    let a = v
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| invalid(format!("{key}: [x, y, z] in units, not {v}")))?;
    let mut out = [0u16; 3];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| invalid(format!("{key}: whole units from 0 to 65535, not {x}")))?;
    }
    Ok(Some(out))
}

fn param_of(p: &P) -> Result<Option<u16>, RpcError> {
    match p.opt_u64("param")? {
        None => Ok(None),
        Some(n) => u16::try_from(n)
            .map(Some)
            .map_err(|_| invalid(format!("param: a whole number from 0 to 65535, not {n}"))),
    }
}

fn shape_of(p: &P) -> Result<Option<Shape>, RpcError> {
    match p.opt_str("shape")? {
        None => Ok(None),
        Some(name) => Shape::from_name(name)
            .map(Some)
            .ok_or_else(|| invalid(format!("shape: no such shape {name:?}"))),
    }
}

fn form_of(p: &P) -> Result<Option<Form>, RpcError> {
    match p.opt_str("form")? {
        None => Ok(None),
        Some(name) => serde_json::from_value::<Form>(json!(name))
            .map(Some)
            .map_err(|_| invalid(format!("form: structure, piece, clip, cut or water, not {name:?}"))),
    }
}

fn faces_of(p: &P) -> Result<Option<BTreeMap<String, String>>, RpcError> {
    match p.get("faces") {
        None => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|e| invalid(format!("faces: a material name by role: {e}"))),
    }
}

/// A string param that may be given as null to clear it: `None` when it is
/// absent, `Some(None)` when null.
fn clearable(params: &Value, key: &str) -> Result<Option<Option<String>>, RpcError> {
    match params.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) => Ok(Some(Some(s.clone()))),
        Some(v) => Err(invalid(format!("{key}: a string or null, not {v}"))),
    }
}

/// Follows the package's document and reads the gauges once.
fn open(app: &mut App, p: &P) -> Result<(), RpcError> {
    app.blockout_follow(p.opt_str("map")?)?;
    app.blockout_read_gauges();
    Ok(())
}

fn add(app: &mut App, p: &P) -> Reply {
    let spec = Spec {
        id: p.opt_str("id")?.map(str::to_owned),
        kind: p.opt_str("kind")?.map(str::to_owned),
        shape: shape_of(p)?,
        size: units(p, "size")?,
        param: param_of(p)?,
        at: p.vec3("at")?,
        yaw: p.opt_f32("yaw")?.unwrap_or(0.0),
        form: form_of(p)?.unwrap_or_default(),
        faces: faces_of(p)?.unwrap_or_default(),
        group: p.opt_str("group")?.map(str::to_owned),
    };
    open(app, p)?;
    let id = app
        .blockout
        .edit(&app.tool_store(), |d| edit::add(d, spec).map(|(n, id)| (n, format!("add {id}"), id)))
        .map_err(invalid)?;
    answer(app, &id, "id")
}

fn set(app: &mut App, p: &P) -> Reply {
    let id = p.str("id")?.to_owned();
    let change = Change {
        kind: clearable(p.0, "kind")?,
        shape: shape_of(p)?,
        size: units(p, "size")?,
        param: param_of(p)?,
        at: p.opt_vec3("at")?,
        yaw: p.opt_f32("yaw")?,
        form: form_of(p)?,
        faces: faces_of(p)?,
        group: clearable(p.0, "group")?,
    };
    open(app, p)?;
    let name = id.clone();
    app.blockout.edit(&app.tool_store(), |d| edit::set(d, &name, change).map(|(n, b)| (n, format!("set {name}"), b)))
        .map_err(invalid)?;
    answer(app, &id, "brush")
}

/// The reply of an edit that left brush `id` in the document.
fn answer(app: &App, id: &str, lead: &str) -> Reply {
    let b = app
        .blockout
        .doc()
        .and_then(|d| d.brush(id))
        .ok_or_else(|| err(code::FAILED, format!("brush {id}: not in the document after the edit")))?;
    let mut out = json!({
        "name": b.def().name(),
        "brush": b,
        "verdicts": app.blockout.verdicts(b.shape, b.size),
        "preview": app.blockout.preview_json(),
        "waits": waits(),
    });
    if lead == "id" {
        out["id"] = json!(id);
    }
    Ok(out)
}

fn remove(app: &mut App, p: &P) -> Reply {
    let id = p.opt_str("id")?.map(str::to_owned);
    let group = p.opt_str("group")?.map(str::to_owned);
    open(app, p)?;
    let removed = app
        .blockout
        .edit(&app.tool_store(), |d| {
            let what = id.clone().or_else(|| group.clone()).unwrap_or_default();
            edit::remove(d, id.as_deref(), group.as_deref()).map(|(n, gone)| (n, format!("remove {what}"), gone))
        })
        .map_err(invalid)?;
    if app.blockout.selected.as_ref().is_some_and(|s| removed.contains(s)) {
        app.blockout.selected = None;
    }
    Ok(json!({
        "removed": removed,
        "preview": app.blockout.preview_json(),
        "waits": waits(),
    }))
}

/// `[x, y]` world units under `key`.
fn point(p: &P, key: &str) -> Result<Option<[f32; 2]>, RpcError> {
    let Some(v) = p.get(key) else { return Ok(None) };
    let a = v
        .as_array()
        .filter(|a| a.len() == 2)
        .ok_or_else(|| invalid(format!("{key}: [x, y] in world units, not {v}")))?;
    let mut out = [0.0f32; 2];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_f64().ok_or_else(|| invalid(format!("{key}: numbers, not {x}")))? as f32;
    }
    Ok(Some(out))
}

fn place(app: &mut App, p: &P) -> Reply {
    let tool = p.str("tool")?.to_owned();
    if tools::gesture(&tool).is_none() {
        return Err(invalid(format!("tool: one of {}, not {tool:?}", tools::TOOLS.join(", "))));
    }
    let from = point(p, "from")?.ok_or_else(|| invalid("from: [x, y] in world units is required"))?;
    let to = point(p, "to")?.unwrap_or(from);
    open(app, p)?;
    let (ids, notes) = app.blockout.place(&app.tool_store(), &tool, from, to).map_err(invalid)?;
    let doc = app.blockout.doc();
    let brushes: Vec<_> = ids.iter().filter_map(|id| doc.and_then(|d| d.brush(id))).collect();
    Ok(json!({
        "ids": ids,
        "brushes": brushes,
        "notes": notes,
        "preview": app.blockout.preview_json(),
        "waits": waits(),
    }))
}

fn group(app: &mut App, p: &P) -> Reply {
    let ids: Vec<String> = match p.get("ids") {
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(|| invalid(format!("ids: brush ids, not {v}"))))
            .collect::<Result<_, _>>()?,
        _ => return Err(invalid("ids: a list of brush ids is required")),
    };
    open(app, p)?;
    let name = match clearable(p.0, "group")? {
        Some(g) => g,
        None => app.blockout.doc().map(|d| tools::new_group(d, "group")),
    };
    app.blockout.group(&app.tool_store(), &ids, name.as_deref()).map_err(invalid)?;
    let doc = app.blockout.doc();
    Ok(json!({
        "group": name,
        "members": name.as_deref().zip(doc).map(|(g, d)| d.brushes.iter().filter(|b| b.group.as_deref() == Some(g)).map(|b| b.id.clone()).collect::<Vec<_>>()),
        "groups": doc.map(|d| tools::groups(d).into_iter().map(|(g, m)| json!({"group": g, "members": m})).collect::<Vec<_>>()),
        "preview": app.blockout.preview_json(),
        "waits": waits(),
    }))
}

fn move_(app: &mut App, p: &P) -> Reply {
    let id = p.opt_str("id")?.map(str::to_owned);
    let group = p.opt_str("group")?.map(str::to_owned);
    let by = p.vec3("by")?;
    let whole = if p.has("whole") { p.bool("whole")? } else { true };
    open(app, p)?;
    let ids = {
        let doc = app.blockout.doc().ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        match (&id, &group) {
            (Some(_), Some(_)) | (None, None) => return Err(invalid("give an id or a group, not both and not neither")),
            (Some(i), None) if whole => tools::picked(doc, i),
            (Some(i), None) => doc.brush(i).map(|b| vec![b.id.clone()]).unwrap_or_default(),
            (None, Some(g)) => doc.brushes.iter().filter(|b| b.group.as_deref() == Some(g.as_str())).map(|b| b.id.clone()).collect(),
        }
    };
    if ids.is_empty() {
        return Err(invalid(format!("{}: names no brush", id.or(group).unwrap_or_default())));
    }
    app.blockout.move_by(&app.tool_store(), &ids, by).map_err(invalid)?;
    Ok(json!({ "moved": ids, "preview": app.blockout.preview_json(), "waits": waits() }))
}
