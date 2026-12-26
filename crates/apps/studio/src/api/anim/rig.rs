//! Rig and pose authoring on an open animation document: the skeleton
//! searched as a tree, a pose keyed at a frame, and key edits over a frame
//! range. The Animation window's skeleton list, Key pose and range tools
//! run the same `app::anim` functions (docs/apps/studio/animation-editor.md).

use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::anim_keys::Kind;

use super::edit::node_index;
use super::{MethodDef, P, Reply, def, err, failed};
use crate::App;
use crate::app::anim::{DocStatus, NodeFilter, RangeEdit, edit_range, skeleton_rows, tracks};

pub(super) const NODES: MethodDef = def(
    m::ANIM_NODES,
    "An open animation document's skeleton as a depth-first tree: each node's depth, parent, whether it has children and its key count per channel and how far its joint turns from rest (limit, in degrees; anim.clip.edit sets it). A query (words matched in any case, or #index) and a filter (keyed or moving) list the nodes that pass with their ancestors, which answer matched:false",
    r#"{"doc":"integer","query?":"string","filter?":"all|keyed|moving (default all)"}"#,
    r#"{"doc":"integer","total":"integer","nodes":"[{index,name,label,parent,depth,children,keys:{rotation,translation,scale},limit:{kind:cone,swing,twist:[from,to]}|{kind:hinge,axis,range:[from,to]}|null,matched}]"}"#,
    r#"{"doc":1,"query":"arm"}"#,
);

pub(super) const KEY_POSE: MethodDef = def(
    m::ANIM_KEY_POSE,
    "Key the pose a document holds at a frame, as one undo step: each listed node's listed channels keyed with the value they show there (a keyed channel's interpolated value; an unkeyed one's rest: identity for an overlay, the model's rest for a base clip, identity with rest null when no model uses the graph)",
    r#"{"doc":"integer","frame":"integer","nodes?":"[string|integer] (unique names or indices; default every node)","channels?":"[rotation|translation|scale] (default all three)","model?":"string (a model user by name or 0x... id; default its only one)"}"#,
    r#"{"doc":"integer","frame":"integer","revision":"integer","keys":"integer (keys changed)","rest":"string|null (the model whose rest filled unkeyed base channels)"}"#,
    r#"{"doc":1,"frame":0,"nodes":["arm"],"channels":["translation"]}"#,
);

pub(super) const KEYS: MethodDef = def(
    m::ANIM_KEYS,
    "Edit the keys of frames from..=to on a document's tracks as one undo step: delete them, shift them by a number of frames, or copy them so the range starts at another frame. A shifted or copied key replaces one already on its frame; a key that would leave the clip refuses the whole edit",
    r#"{"doc":"integer","op":"delete|shift|copy","from":"integer","to?":"integer (default from)","by?":"integer (shift; may be negative)","at?":"integer (copy: the frame the range starts at)","nodes?":"[string|integer] (default every node)","channels?":"[rotation|translation|scale] (default all three)"}"#,
    r#"{"doc":"integer","revision":"integer","changed":"integer (keys removed, moved or written)"}"#,
    r#"{"doc":1,"op":"delete","from":0,"to":29}"#,
);

fn invalid(message: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, message)
}

pub(super) fn status_json(status: &DocStatus) -> Value {
    json!({
        "state": status.state(),
        "source_clip": status.source_clip,
        "edited": status.edited,
        "in_package": status.in_package(),
        "saved": status.saved.as_ref().map(|m| json!({
            "package": m.package,
            "source": m.source,
            "revision": m.revision,
        })),
    })
}

fn kind_named(name: &str) -> Option<Kind> {
    Kind::ALL.into_iter().find(|k| k.name() == name)
}

/// The `channels` param: every channel when absent.
fn channels(p: &P) -> Result<Vec<Kind>, agent_proto::RpcError> {
    let Some(value) = p.get("channels") else {
        return Ok(Kind::ALL.to_vec());
    };
    let bad = || invalid("channels: expected a list of rotation, translation or scale");
    let list = value.as_array().filter(|a| !a.is_empty()).ok_or_else(bad)?;
    let mut out = Vec::with_capacity(list.len());
    for v in list {
        let kind = v.as_str().and_then(kind_named).ok_or_else(bad)?;
        if !out.contains(&kind) {
            out.push(kind);
        }
    }
    Ok(out)
}

/// The `nodes` param as indices; `None` (every node) when absent.
fn listed_nodes(app: &App, doc: u64, p: &P) -> Result<Option<Vec<usize>>, agent_proto::RpcError> {
    let Some(value) = p.get("nodes") else {
        return Ok(None);
    };
    let list = value
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or_else(|| invalid("nodes: expected a list of node names or indices"))?;
    let clip = app.anim_doc(doc).map_err(failed)?;
    let mut out = Vec::with_capacity(list.len());
    for want in list {
        let node = node_index(clip, want)?;
        if !out.contains(&node) {
            out.push(node);
        }
    }
    Ok(Some(out))
}

pub(super) fn nodes(app: &mut App, p: &P) -> Reply {
    let id = p.u64("doc")?;
    let filter = match p.opt_str("filter")? {
        None => NodeFilter::All,
        Some(name) => NodeFilter::parse(name)
            .ok_or_else(|| invalid("filter: expected all, keyed or moving"))?,
    };
    let doc = app.anim_doc(id).map_err(failed)?;
    let rows = skeleton_rows(
        doc,
        p.opt_str("query")?.unwrap_or(""),
        filter,
        &Default::default(),
    );
    let nodes: Vec<Value> = rows
        .iter()
        .map(|row| {
            let node = &doc.nodes()[row.node];
            json!({
                "index": row.node,
                "name": node.name,
                "label": row.label,
                "parent": node.parent,
                "depth": row.depth,
                "children": row.children,
                "keys": {
                    "rotation": row.keys[0],
                    "translation": row.keys[1],
                    "scale": row.keys[2],
                },
                "limit": doc.limits().get(&row.node),
                "matched": row.matched,
            })
        })
        .collect();
    Ok(json!({"doc": id, "total": doc.nodes().len(), "nodes": nodes}))
}

pub(super) fn key_pose(app: &mut App, p: &P) -> Reply {
    let id = p.u64("doc")?;
    let frame = p.usize("frame")?;
    let kinds = channels(p)?;
    let listed = listed_nodes(app, id, p)?;
    let keyed = app
        .anim_key_pose(id, frame, listed.as_deref(), &kinds, p.opt_str("model")?)
        .map_err(failed)?;
    Ok(json!({
        "doc": id,
        "frame": frame,
        "revision": keyed.revision,
        "keys": keyed.keys,
        "rest": keyed.rest,
    }))
}

pub(super) fn keys(app: &mut App, p: &P) -> Reply {
    let id = p.u64("doc")?;
    let from = p.usize("from")?;
    let to = p.opt_usize("to")?.unwrap_or(from);
    let only = |allowed: &str| -> Result<(), agent_proto::RpcError> {
        for param in ["by", "at"] {
            if param != allowed && p.has(param) {
                return Err(invalid(format!("{param} does not go with this op")));
            }
        }
        Ok(())
    };
    let edit = match p.str("op")? {
        "delete" => {
            only("")?;
            RangeEdit::Delete
        }
        "shift" => {
            only("by")?;
            RangeEdit::Shift(p.i64("by")?)
        }
        "copy" => {
            only("at")?;
            RangeEdit::Copy { to: p.usize("at")? }
        }
        _ => return Err(invalid("op: expected delete, shift or copy")),
    };
    let kinds = channels(p)?;
    let listed = listed_nodes(app, id, p)?;
    let doc = app.anim_doc_mut(id).map_err(failed)?;
    let wanted = tracks(doc, listed.as_deref(), &kinds);
    let changed = edit_range(doc, &wanted, from, to, edit).map_err(invalid)?;
    Ok(json!({"doc": id, "revision": doc.revision(), "changed": changed}))
}

#[cfg(test)]
#[path = "rig_tests.rs"]
mod tests;
