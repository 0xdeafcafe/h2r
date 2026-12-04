//! `node.*` (docs/apps/studio/agent-api/agent-api-workspace.md, "The graph"):
//! a node's address, its edges both ways and the maps that hold it, read
//! from the Index over the tags tree (`app::graph`).
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use std::sync::Arc;

use super::{P, Reply, RpcError, err};
use crate::app::App;
use crate::app::frame;
use crate::app::places;
use crate::app::graph::{Address, DEFAULT_LIMIT, Index};

/// The Index, or the NOT_YET that says how far its build is.
pub(super) fn index_of(app: &mut App) -> Result<Arc<Index>, RpcError> {
    app.index().map_err(|n| {
        let mut e = err(
            code::NOT_YET,
            match n.0["state"].as_str() {
                Some("building") => format!(
                    "the Index is building: {} of {} maps read (workspace.status has it under `index`)",
                    n.0["maps_done"], n.0["maps_total"]
                ),
                Some("failed") => format!("the Index failed: {}", n.0["error"]),
                _ => "there is no tags tree to index; workspace.extract makes one".to_owned(),
            },
        );
        e.data = Some(json!({"index": n.0}));
        e
    })
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    let address = Address::parse(p.str("address")?).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let index = index_of(app)?;
    match method {
        m::NODE_RESOLVE => Ok(resolve(app, &index, &address)),
        m::NODE_LINKS => links(&index, &address, p),
        m::NODE_REACH => Ok(reach(&index, &address)),
        m::NODE_PEEK => peek(app, &index, &address, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

fn resolve(app: &mut App, ix: &Index, a: &Address) -> Value {
    // A placement, a cutscene or a live object is read from the open level
    // and the paired game (`app::places`), not from the Index.
    let held = places::exists(app, a);
    let mut v = json!({
        "address": a.to_string(),
        "kind": a.kind(),
        "exists": held.unwrap_or_else(|| ix.exists(a)),
        "indexed": !matches!(a, Address::Other { .. }),
    });
    let o = v.as_object_mut().expect("an object");
    match a {
        Address::Map(name) => {
            if let Some(e) = ix.maps.get(name) {
                o.insert("tags".into(), json!(e.tags.len()));
                o.insert("set".into(), json!(e.set));
                o.insert(
                    "scenario".into(),
                    json!(e.scenario.as_ref().map(|k| Address::tag(k).to_string())),
                );
            }
        }
        Address::Tag { key, map, part } => {
            o.insert("group".into(), json!(::tags::defs::fourcc_text(key.group)));
            o.insert("path".into(), json!(key.path));
            if let Some(m) = map {
                o.insert("map".into(), json!(m));
                o.insert("in_map".into(), json!(ix.exists(a)));
            }
            if let Some(p) = part {
                // The part is named, not looked up: the Index holds no
                // resource of a tag below the tag.
                o.insert("part".into(), json!(p));
                o.insert("part_checked".into(), json!(false));
            }
            if ix.has_tag(key) {
                o.insert("variants".into(), variants(ix, key));
                o.insert(
                    "reach".into(),
                    json!(ix.reach(&Address::tag(key)).map_or(0, |m| m.len())),
                );
            }
        }
        Address::Raw(_) => {
            if let Some((_, inn)) = ix.links(a, 0) {
                let held = inn.json(Some("holds"));
                let n: u64 = held["holds"]
                    .as_object()
                    .map(|t| t.values().filter_map(|c| c["count"].as_u64()).sum())
                    .unwrap_or(0);
                o.insert("held_by".into(), json!(n));
            }
        }
        Address::Other { .. } if held.is_some() => {
            o.insert(
                "note".into(),
                json!("read from the open level and the paired game, not the Index"),
            );
        }
        Address::Other { .. } => {
            o.insert(
                "note".into(),
                json!("this kind of node is not in the Index yet"),
            );
        }
    }
    v
}

fn variants(ix: &Index, key: &::tags::repo::TagKey) -> Value {
    Value::Array(
        ix.copies(key)
            .into_iter()
            .map(|c| json!({"variant": c.variant, "hash": c.hash, "count": c.maps.len(), "maps": c.maps}))
            .collect(),
    )
}

fn links(ix: &Index, a: &Address, p: &P) -> Reply {
    let limit = p.opt_usize("limit")?.unwrap_or(DEFAULT_LIMIT);
    let direction = p.opt_str("direction")?.unwrap_or("both");
    if !matches!(direction, "uses" | "used_by" | "both") {
        return Err(err(
            code::INVALID_PARAMS,
            format!("direction: {direction:?} is not uses, used_by or both"),
        ));
    }
    let edge = p.opt_str("edge")?;
    if let Some(e) = edge
        && !matches!(e, "uses" | "holds" | "in")
    {
        return Err(err(
            code::INVALID_PARAMS,
            format!("edge: {e:?} is not uses, holds or in"),
        ));
    }
    let Some((out, inn)) = ix.links(a, limit) else {
        return Err(err(
            code::REFUSED,
            format!("{a} is not in the Index (node.resolve says whether a node exists)"),
        ));
    };
    let mut v = json!({"address": a.to_string()});
    let o = v.as_object_mut().expect("an object");
    if direction != "used_by" {
        o.insert("uses".into(), out.json(edge));
    }
    if direction != "uses" {
        o.insert("used_by".into(), inn.json(edge));
    }
    Ok(v)
}

fn reach(ix: &Index, a: &Address) -> Value {
    let maps = ix.reach(a);
    let mut v = json!({
        "address": a.to_string(),
        "exists": maps.is_some(),
        "maps": maps.clone().unwrap_or_default(),
        "count": maps.as_ref().map_or(0, Vec::len),
        "total": ix.maps.len(),
    });
    if let (Address::Tag { key, map: None, .. }, Some(_)) = (a, &maps) {
        v["variants"] = variants(ix, key);
    }
    v
}

/// `node.peek`: what a click would open, with the edit scope the chain (or
/// `from`) gives it. The chain does not move.
fn peek(app: &mut App, ix: &Index, a: &Address, p: &P) -> Reply {
    let from = p.opt_str("from")?;
    if let Some(f) = from
        && !matches!(f, "level" | "repository")
    {
        return Err(err(
            code::INVALID_PARAMS,
            format!("from: {f:?} is not level or repository"),
        ));
    }
    let level = app.loaded_map().map(str::to_owned);
    let scope = frame::scope_for(&app.frame.chain, level.as_deref(), from);
    let package = app.patch_package(None);
    let edited = match a {
        Address::Tag { key, .. } => app.edited_for(&::workspace::edits::key_text(key), &package),
        _ => frame::Edited::default(),
    };
    Ok(frame::peek_with(a, Some(ix), &scope, Some(&package), level.as_deref(), &edited))
}
