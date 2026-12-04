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

/// The block-out editing methods.
pub struct BlockoutEdit;

impl Provider for BlockoutEdit {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::BLOCKOUT_MODE,
                "Block-out mode of the World, and what it holds. With `on`, turns the mode on (it follows the package's blockout.yaml and reads the gauges from the base when it can) or off. Answers the mode, the package, the brush count, the picked brush, the grid, whether the gauges are read (and why not) and the Draft preview of the document as last built: `ok` (the merged level passes its check), faces, triangles, buried faces and problems, or `error` when it does not build. While the mode is on the window's Undo and Redo take this document's steps. NO_DOCUMENT when `on` is true and the package has no document",
                r#"{"on?":"boolean","map?":"string (a package; default the open one)","select?":"string (a brush id; \"\" clears)"}"#,
                r#"{"on":"boolean","map":"string|null","brushes":"integer","selected":"string|null","grid":"integer|null","gauges":"boolean","gauges_error":"string|null","can_undo":"boolean","can_redo":"boolean","preview":"{ok,faces,triangles,buried,problems}|{ok,error}|null"}"#,
                "{}",
            ),
            def(
                m::BLOCKOUT_ADD,
                "Adds a brush to the package's block-out document, at the end of its list (a cut takes from the brushes before it), as one undo step. Give a `kind` (a tool: box, floor, wall, ramp, stairs, platform, cover, pillar, arch, rock; it supplies the shape, size and param not given) or a `shape` and `size` (units, a hundredth of a world unit); `at` is the brush's lowest corner in world units, not snapped; `id` defaults to <kind>-<n>; `form` is structure (default), piece, clip or cut; `faces` the brush's own materials by role; `group` ties brushes together for one remove. The document is written and the Draft preview rebuilt; the map is not (`waits`). INVALID_PARAMS when the document would not take the brush, naming it; NO_DOCUMENT when the package has none",
                r#"{"kind?":"string","shape?":"string","size?":"[x,y,z] units","param?":"integer","at":"[x,y,z] world units","yaw?":"degrees","form?":"structure|piece|clip|cut","faces?":"{floor?,wall?,ceiling?,trim?}","group?":"string","id?":"string","map?":"string (a package; default the open one)"}"#,
                r#"{"id":"string","name":"string (the piece's canonical name)","brush":"{id,shape,size,at,...}","verdicts":"[{row,ok}] ([] while the gauges are unread)","preview":"object","waits":"[string]"}"#,
                r#"{"kind":"cover","at":[1,1,0]}"#,
            ),
            def(
                m::BLOCKOUT_SET,
                "Changes a brush of the document by `id`: any of kind, shape, size, param, at, yaw, form, faces (replaces the brush's own materials; {} clears) and group (null clears), as one undo step. The document is written and the Draft preview rebuilt; the map is not (`waits`). INVALID_PARAMS for an unknown brush or a change the document would not take; NO_DOCUMENT when the package has none",
                r#"{"id":"string","kind?":"string|null","shape?":"string","size?":"[x,y,z] units","param?":"integer","at?":"[x,y,z] world units","yaw?":"degrees","form?":"structure|piece|clip|cut","faces?":"{floor?,wall?,ceiling?,trim?}","group?":"string|null","map?":"string (a package; default the open one)"}"#,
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
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::BLOCKOUT_MODE => Some(mode(app, &p)),
            m::BLOCKOUT_ADD => Some(add(app, &p)),
            m::BLOCKOUT_SET => Some(set(app, &p)),
            m::BLOCKOUT_REMOVE => Some(remove(app, &p)),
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
            .map_err(|_| invalid(format!("form: structure, piece, clip or cut, not {name:?}"))),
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
        .blockout_edit(|d| edit::add(d, spec).map(|(n, id)| (n, format!("add {id}"), id)))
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
    app.blockout_edit(|d| edit::set(d, &name, change).map(|(n, b)| (n, format!("set {name}"), b)))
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
        .blockout_edit(|d| {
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
