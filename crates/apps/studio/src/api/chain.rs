//! `chain.*` (docs/apps/studio/frame.md, "Chain"): the path walked from Here
//! outward, one link per hop, and back along it. Chips come from the Index
//! when it is built (`app::frame`); `chain.get` answers without it, with no
//! reach.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::nodes::index_of;
use super::{P, Reply, err};
use crate::app::App;
use crate::app::frame::{self, Link};
use crate::app::places;
use crate::app::graph::{Address, Index};

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::CHAIN_GET => Ok(get(app)),
        m::CHAIN_OPEN => open(app, p),
        m::CHAIN_BACK => back(app, p),
        m::CHAIN_FORWARD => forward(app),
        m::CHAIN_LAYOUT => layout(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// One link as the API shows it.
pub(super) fn link_json(i: usize, l: &Link, ix: Option<&Index>) -> Value {
    json!({
        "index": i,
        "address": l.address.to_string(),
        "chip": frame::chip(&l.address, ix),
        "lens": l.lens,
        "selection": l.selection,
        "scope": l.scope.json(),
    })
}

/// The bench in front: its link and its edit strip.
fn bench_json(app: &mut App, ix: Option<&Index>) -> Value {
    let (Some(i), Some(l)) = (app.frame.chain.cursor, app.frame.chain.current().cloned()) else {
        return Value::Null;
    };
    let package = app.patch_package(None);
    let edited = match &l.address {
        Address::Tag { key, .. } => app.edited_for(&::workspace::edits::key_text(key), &package),
        _ => frame::Edited::default(),
    };
    let mut v = link_json(i, &l, ix);
    v["chip"] = frame::chip_with(&l.address, ix, edited.changed_by(&package));
    v["edit_strip"] =
        frame::edit_strip_with(&l.address, ix, &l.scope, Some(&package), &edited).unwrap_or(Value::Null);
    v
}

/// The Index when it is ready; never starts a wait.
fn ready(app: &mut App) -> Option<std::sync::Arc<Index>> {
    app.index().ok()
}

fn get(app: &mut App) -> Value {
    let ix = ready(app);
    let ix = ix.as_deref();
    let chain = &app.frame.chain;
    let links: Vec<Value> = chain
        .links
        .iter()
        .enumerate()
        .map(|(i, l)| link_json(i, l, ix))
        .collect();
    let (cursor, can_back, can_forward) = (chain.cursor, chain.can_back(), chain.can_forward());
    let bench = bench_json(app, ix);
    json!({
        "here": {"map": app.loaded_map()},
        "links": links,
        "cursor": cursor,
        "bench": bench,
        "can_back": can_back,
        "can_forward": can_forward,
        "global": {
            "edit_target": app.edit_target(),
            // Edits with no package chosen go to `scratch`.
            "package_default": "scratch",
            // The package edits go to now, `scratch` named when none is chosen.
            "write_target": app.patch_package(None),
            "waiting": app.waiting_count(),
            "game": app.pairing.link.as_ref().map(|l| l.text.clone()),
        },
        "layout": layout_json(app),
    })
}

fn open(app: &mut App, p: &P) -> Reply {
    let address = Address::parse(p.str("address")?).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let ix = index_of(app)?;
    // A placement, a cutscene and a live object are the open level's and the
    // game's; a kind nothing holds yet is taken as it is.
    let there = match places::exists(app, &address) {
        Some(e) => e,
        None => matches!(address, Address::Other { .. }) || ix.exists(&address),
    };
    if !there {
        return Err(err(
            code::REFUSED,
            format!("{address} is not in the tree (node.resolve says whether a node exists)"),
        ));
    }
    let lens = p.opt_str("lens")?.unwrap_or("primary");
    if !frame::lens_ok(&address, lens) {
        return Err(err(
            code::INVALID_PARAMS,
            format!(
                "lens: {lens:?} is not primary, or fields, bytes, live, patches on a tag, or one of the type's own ({})",
                frame::own_lenses(&address).join(", ")
            ),
        ));
    }
    let ask = p.opt_str("scope")?;
    if let Some(s) = ask
        && !matches!(s, "level" | "repository")
    {
        return Err(err(
            code::INVALID_PARAMS,
            format!("scope: {s:?} is not level or repository"),
        ));
    }
    let scope = frame::scope_for(
        &app.frame.chain,
        app.loaded_map(),
        ask.or_else(|| app.frame.repository.then_some("repository")),
    );
    let link = Link {
        address,
        lens: lens.to_owned(),
        selection: p.opt_str("selection")?.map(str::to_owned),
        scope,
    };
    // A fresh open starts the chain at the link; `follow` keeps the chain
    // and hops from the bench in front.
    let hopped = if p.bool("follow")? {
        app.frame.chain.hop(link)
    } else {
        app.frame.chain.open(link)
    };
    app.frame.home = false;
    let i = app.frame.chain.cursor.unwrap_or(0);
    let l = &app.frame.chain.links[i];
    Ok(json!({"hopped": hopped, "cursor": i, "link": link_json(i, l, Some(&*ix))}))
}

fn back(app: &mut App, p: &P) -> Reply {
    let to = match p.get("to") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_i64() {
            Some(n) if n < 0 => Some(None),
            Some(n) => Some(Some(n as usize)),
            None => return Err(err(code::INVALID_PARAMS, "to: wants an integer")),
        },
    };
    app.frame.chain.back(to).map_err(|e| err(code::REFUSED, e))?;
    let ix = ready(app);
    Ok(json!({"cursor": app.frame.chain.cursor, "bench": bench_json(app, ix.as_deref())}))
}

fn forward(app: &mut App) -> Reply {
    app.frame.chain.forward().map_err(|e| err(code::REFUSED, e))?;
    let ix = ready(app);
    Ok(json!({"cursor": app.frame.chain.cursor, "bench": bench_json(app, ix.as_deref())}))
}

/// The frame's divider and drawer.
fn layout_json(app: &App) -> Value {
    json!({
        "here": crate::app::bench_share::split(app).percent(),
        "level_tab": app.level_tab().map(|tab| tab.label()),
        "here_by": crate::app::bench_share::by(app),
        "drawer": app.frame.drawer.map(frame::Drawer::id),
    })
}

/// `chain.layout`: set Here's share (75, 50 or 20) and the drawer's tab
/// (`""` closes it); answers the layout.
fn layout(app: &mut App, p: &P) -> Reply {
    if let Some(label) = p.opt_str("level_tab")? {
        let tab = crate::app::level_tab::LevelTab::parse(label)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("unknown level tab {label:?}")))?;
        if !app.choose_level_tab(tab) {
            return Err(err(code::REFUSED, "open a level to select its editor tab"));
        }
    }
    if let Some(v) = p.get("here").filter(|v| !v.is_null()) {
        let split = v.as_u64().and_then(frame::Split::from_percent).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("here: {v} is not 75, 50 or 20"))
        })?;
        crate::app::bench_share::set_user(app, split);
    }
    if let Some(d) = p.opt_str("drawer")? {
        app.frame.drawer = match d {
            "" => None,
            _ => Some(frame::Drawer::parse(d).ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    format!("drawer: {d:?} is not library, map-tags, patches, problems, generate, console or \"\""),
                )
            })?),
        };
    }
    Ok(layout_json(app))
}
