//! Whole-clip edits and layers on an open animation document
//! (docs/tools/anim-edit/animation-documents.md, "Clips").

use anim_edit::{ClipEdit, How, Layer};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::edit::node_index;
use super::{MethodDef, P, Reply, def, err, failed, find_animation};
use crate::App;

pub(super) const EDIT: MethodDef = def(
    m::ANIM_CLIP_EDIT,
    "Edit an open animation document as a whole, as one undo step: every edit or none. Frames count from 0 and a stretch takes in both its ends. Each edit has do: insert {at, frames}, which holds the pose at a frame for that many more; cut {from, to}; trim {from, to}, which keeps those; retime {frames, from?, to?}, which plays the clip or a stretch in that many frames; warp {map: {keys: [{at, value, ease?}]}}, a curve that says at each new frame which old one to show; reverse {}; loop {over, travel?}, which brings the last frames round to the first pose and with travel leaves how far the root walks; mirror {}, left for right; foot_lock {planted?: [{foot, from, to}], feet?, travel?: [x,y,z] a frame, ease?}, which holds feet still and bends the legs, over the frames given or else those where a foot is low and still while the game moves the model by travel; reach {bone, start?, at?: [x,y,z], on?, pole?: [x,y,z], weight?, from?, to?, ease?}, which turns the bones from start (a hand's or a foot's whole limb without one) to bring bone to a point in the model, or one that rides on the bone on, bent toward pole; follow {bone, of, from, to, ease?}, which holds a bone to another as they are at from, whatever its own parent does; limit {bone, limit: {kind: cone, swing, twist: [from, to]} | {kind: hinge, axis, range: [from, to]} | null}, in degrees from rest, which a reach and a foot lock stay inside; keep_limits {from?, to?}, which brings the joints past theirs back. mirror, foot_lock, reach, follow and keep_limits need a model that uses the graph. graph_edits brings the clip's events and repeat frame along: pass it to anim.graph.edit before the next clip edit",
    r#"{"doc":"integer","edits":"[{do,...}]","model?":"string (a model user by name or 0x... id; default its only one)"}"#,
    r#"{"doc":"integer","revision":"integer","changed":"boolean","frames":"integer","done":"[string] (what each edit did)","contacts":"[{foot,name,from,to}] (the footfalls held)","graph_edits":"[{do,...}] (for anim.graph.edit)","notes":"[string]"}"#,
    r#"{"doc":1,"edits":[{"do":"retime","frames":45},{"do":"loop","over":6}]}"#,
);

pub(super) const LAYERS: MethodDef = def(
    m::ANIM_CLIP_LAYERS,
    "The clips laid over an open animation document, the lowest first, or one change to them as one undo step. Without op they are listed. op add lays from_doc (an open document) or animation (a clip of the same graph) on top: how add puts its changes on what is there, as the game plays an overlay, and replace takes its place; weight is a number from 0 to 1 or a curve over the document's frames; at is the frame its first falls on; nodes are the bones it works on, all it has keys for when absent. set changes those of layer, and on turns it off or on; remove {layer}; move {layer, to}; flatten puts them all into the document's own keys. anim.pose, a build and anim.save play the layers; anim.key, anim.keys and anim.read are of the keys under them",
    r#"{"doc":"integer","op?":"add|set|remove|move|flatten","from_doc?":"integer (add)","animation?":"string|integer (add, instead of from_doc)","layer?":"string|integer (its name or place)","name?":"string","how?":"add|replace (add; default by the clip's type)","weight?":"number|{keys:[{at,value,ease?}]}","at?":"integer","nodes?":"[string|integer]|null (null for all)","on?":"boolean (set)","to?":"integer (move)","model?":"string (whose rest goes under a bone with no keys)"}"#,
    r#"{"doc":"integer","revision":"integer","changed":"boolean","layers":"[{index,name,how,weight,at,frames,nodes:[integer]|null,on,channels:[{node,name,kind}]}]"}"#,
    r#"{"doc":1}"#,
);

fn invalid(message: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, message)
}

pub(super) fn edit(app: &mut App, p: &P) -> Reply {
    let id = p.u64("doc")?;
    let edits: Vec<ClipEdit> =
        serde_json::from_value(p.get("edits").cloned().unwrap_or(Value::Null))
            .map_err(|e| invalid(format!("edits: {e}")))?;
    if edits.is_empty() {
        return Err(invalid("edits: none was given"));
    }
    let done = app
        .anim_edit_clip(id, &edits, p.opt_str("model")?)
        .map_err(failed)?;
    // What it did stands whether or not its graph can be read.
    let (graph_edits, notes) = match app.anim_clip_followers(id, &done) {
        Ok(f) => (f.edits, f.notes),
        Err(e) => (
            Vec::new(),
            vec![format!("the graph's events were not looked at: {e}")],
        ),
    };
    let doc = app.anim_doc(id).map_err(failed)?;
    let contacts: Vec<Value> = done
        .contacts
        .iter()
        .map(|c| json!({"foot": c.foot, "name": doc.nodes()[c.foot].name, "from": c.from, "to": c.to}))
        .collect();
    Ok(json!({
        "doc": id,
        "revision": doc.revision(),
        "changed": done.changed,
        "frames": doc.frames(),
        "done": done.words,
        "contacts": contacts,
        "graph_edits": graph_edits,
        "notes": notes,
    }))
}

/// The `layer` param's place among `layers`.
fn layer_index(layers: &[Layer], p: &P) -> Result<usize, agent_proto::RpcError> {
    let found = match p.get("layer") {
        Some(Value::String(name)) => layers.iter().position(|l| &l.name == name),
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .filter(|i| *i < layers.len()),
        _ => return Err(invalid("layer: expected a layer's name or place")),
    };
    let names = || {
        layers
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    found.ok_or_else(|| {
        invalid(format!(
            "layer: the document has {} ({})",
            layers.len(),
            names()
        ))
    })
}

/// What of a layer the params say.
fn describe(app: &App, doc: u64, layer: &mut Layer, p: &P) -> Result<(), agent_proto::RpcError> {
    if let Some(name) = p.opt_str("name")? {
        layer.name = name.to_owned();
    }
    if let Some(weight) = p.get("weight") {
        layer.weight =
            serde_json::from_value(weight.clone()).map_err(|e| invalid(format!("weight: {e}")))?;
    }
    if let Some(at) = p.opt_usize("at")? {
        layer.at = at;
    }
    // A null here says something: every bone.
    match p.0.get("nodes") {
        None => {}
        Some(Value::Null) => layer.nodes = None,
        Some(Value::Array(list)) => {
            let clip = app.anim_doc(doc).map_err(failed)?;
            let mut nodes = list
                .iter()
                .map(|n| node_index(clip, n))
                .collect::<Result<Vec<_>, _>>()?;
            nodes.sort_unstable();
            nodes.dedup();
            layer.nodes = Some(nodes);
        }
        Some(_) => {
            return Err(invalid(
                "nodes: expected a list of bone names or indices, or null",
            ));
        }
    }
    Ok(())
}

pub(super) fn layers(app: &mut App, p: &P) -> Reply {
    let id = p.u64("doc")?;
    let model = p.opt_str("model")?;
    let changed = match p.opt_str("op")? {
        None => false,
        Some("add") => {
            let from = match (p.opt_u64("from_doc")?, p.get("animation")) {
                (Some(from), None) => from,
                (None, Some(want)) => {
                    let tag = app.anim_doc_tag(id).map_err(failed)?;
                    let info = app.anim_info(tag).map_err(failed)?;
                    let animation = find_animation(&info, want)?;
                    app.anim_open(tag, animation).map_err(failed)?
                }
                _ => return Err(invalid("give one of from_doc and animation")),
            };
            let add = match p.opt_str("how")? {
                None => None,
                Some("add") => Some(true),
                Some("replace") => Some(false),
                Some(_) => return Err(invalid("how: expected add or replace")),
            };
            let mut layer = app.anim_layer_of(id, from, add).map_err(failed)?;
            describe(app, id, &mut layer, p)?;
            let label = format!("Layer {}", layer.name);
            app.anim_edit_layers(id, &label, model, |all| {
                all.push(layer);
                Ok(())
            })
            .map_err(failed)?
        }
        Some("set") => {
            let all = app.anim_doc(id).map_err(failed)?.layers();
            let i = layer_index(all, p)?;
            let mut layer = all[i].clone();
            if p.has("how") {
                return Err(invalid(
                    "how is given when a layer is added: remove it and add it again",
                ));
            }
            describe(app, id, &mut layer, p)?;
            if p.has("on") {
                layer.on = p.bool("on")?;
            }
            let label = format!("Change layer {}", layer.name);
            app.anim_edit_layers(id, &label, model, |all| {
                all[i] = layer;
                Ok(())
            })
            .map_err(failed)?
        }
        Some("remove") => {
            let all = app.anim_doc(id).map_err(failed)?.layers();
            let i = layer_index(all, p)?;
            let label = format!("Remove layer {}", all[i].name);
            app.anim_edit_layers(id, &label, model, |all| {
                all.remove(i);
                Ok(())
            })
            .map_err(failed)?
        }
        Some("move") => {
            let to = p.usize("to")?;
            let all = app.anim_doc(id).map_err(failed)?.layers();
            let i = layer_index(all, p)?;
            if to >= all.len() {
                return Err(invalid(format!(
                    "to: the document has {} layers",
                    all.len()
                )));
            }
            let label = format!("Move layer {}", all[i].name);
            app.anim_edit_layers(id, &label, model, |all| {
                let layer = all.remove(i);
                all.insert(to, layer);
                Ok(())
            })
            .map_err(failed)?
        }
        Some("flatten") => app.anim_doc_mut(id).map_err(failed)?.flatten(),
        Some(_) => return Err(invalid("op: expected add, set, remove, move or flatten")),
    };
    let doc = app.anim_doc(id).map_err(failed)?;
    let layer_json = |(index, layer): (usize, &Layer)| {
        let channels: Vec<Value> = layer
            .channels()
            .map(|(node, kind)| json!({"node": node, "name": doc.nodes()[node].name, "kind": kind.name()}))
            .collect();
        json!({
            "index": index,
            "name": layer.name,
            "how": match layer.how { How::Add => "add", How::Replace => "replace" },
            "weight": layer.weight,
            "at": layer.at,
            "frames": layer.frames(),
            "nodes": layer.nodes,
            "on": layer.on,
            "channels": channels,
        })
    };
    Ok(json!({
        "doc": id,
        "revision": doc.revision(),
        "changed": changed,
        "layers": doc.layers().iter().enumerate().map(layer_json).collect::<Vec<_>>(),
    }))
}
