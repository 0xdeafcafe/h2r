//! `chain.*` (docs/apps/studio/frame.md, "Chain"): the path walked from Here
//! outward, one link per hop, and back along it. Chips come from the Index
//! when it is built (`app::frame`); `chain.get` answers without it, with no
//! reach.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::nodes::index_of;
use super::{P, Reply, RpcError, err};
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
        m::CHAIN_CLOSE => close(app, p),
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
        "tab": l.lens,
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
    let lens = p.opt_str("tab")?.unwrap_or("primary");
    if !frame::lens_ok(&address, lens) {
        return Err(err(
            code::INVALID_PARAMS,
            format!(
                "tab: {lens:?} is not primary, or data, bytes, live, changes on a tag, or one of the type's own ({})",
                frame::own_lenses(&address).join(", ")
            ),
        ));
    }
    // A scenario lens that names a tool of the Map home shows the tool.
    let tool = matches!(&address, Address::Tag { key, .. } if key.group.0 == *b"scnr")
        .then(|| crate::app::level_tab::LevelTab::of_lens(lens))
        .flatten();
    let lens = if tool.is_some() { "primary" } else { lens };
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
        ask,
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
    app.leave_home();
    if let Some(tool) = tool {
        app.choose_level_tab(tool);
    }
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

fn close(app: &mut App, p: &P) -> Reply {
    let i = p.usize("index")?;
    app.frame.chain.close(i).map_err(|e| err(code::REFUSED, e))?;
    let ix = ready(app);
    Ok(json!({"cursor": app.frame.chain.cursor, "links": app.frame.chain.links.len(), "bench": bench_json(app, ix.as_deref())}))
}

/// `library: {open?, width?, scope?}`: show or fold the sidebar, size it, set its scope.
fn read_library(app: &App, v: &Value) -> Result<frame::LibraryState, RpcError> {
    let fields = v.as_object().ok_or_else(|| err(code::INVALID_PARAMS, "library: an object {open?, width?, scope?}"))?;
    if let Some(key) = fields.keys().find(|k| !matches!(k.as_str(), "open" | "width" | "scope")) {
        return Err(err(code::INVALID_PARAMS, format!("library: unknown field {key:?}")));
    }
    let mut library = app.frame.library.clone();
    if let Some(value) = fields.get("scope") {
        library.scope = value.as_str().and_then(frame::LibraryScope::parse)
            .ok_or_else(|| err(code::INVALID_PARAMS, "library.scope: scenario or all"))?;
        if library.scope == frame::LibraryScope::Scenario && !app.session.is_open() {
            return Err(err(code::REFUSED, "library.scope: open a scenario first"));
        }
    }
    if let Some(width) = super::layout::size(&P(v), "width")? {
        if app.frame.panel.locked {
            return Err(err(code::REFUSED, "the layout is locked: unlock it in View → Layout first"));
        }
        match width {
            Some(w) => library.set_width(w),
            None => library.width = None,
        }
    }
    match fields.get("open") {
        Some(Value::Bool(true)) => library.show(),
        Some(Value::Bool(false)) => library.fold(),
        Some(_) => return Err(err(code::INVALID_PARAMS, "library.open: true or false")),
        None => {}
    }
    Ok(library)
}

/// The tag library sidebar: whether it shows, its width, scope and overlay.
pub(super) fn library_json(app: &App) -> Value {
    let l = &app.frame.library;
    let scope = if app.session.is_open() { l.scope } else { frame::LibraryScope::Everything };
    json!({"open": l.showing(), "width": l.open_width(), "scope": scope.id(), "overlay": l.narrow() && l.overlay})
}

/// The frame's home, the Map home's tool, the divider, the drawer and the
/// Map tags list.
fn layout_json(app: &App) -> Value {
    json!({
        "library": library_json(app),
        "here": crate::app::bench_share::split(app).percent(),
        "level_tab": app.level_tab().map(|tab| tab.id()),
        "here_by": crate::app::bench_share::by(app),
        "drawer": app.frame.drawer.map(frame::Drawer::id),
        "tags": sidebar_tags_json(app),
    })
}

/// The Map tags list's filters, and its groups when the open map's tags
/// are read: what the list shows (`app::map_tags`).
fn sidebar_tags_json(app: &App) -> Value {
    let mut v = sidebar_groups_json(app);
    // The Tags home's Map filter and View by, the same state its controls use.
    let home = &app.frame.tags_home;
    v["maps"] = json!(home.maps);
    v["mode"] = json!(if home.shared { "shared_by" } else { "only_in" });
    v["group_by"] = json!(if home.by_type { "type" } else { "folders" });
    v["results"] = json!(if home.search_tree { "tree" } else { "list" });
    v
}

fn sidebar_groups_json(app: &App) -> Value {
    use crate::app::map_tags;
    let view = &app.frame.map_tags;
    if !app.session.is_open() || !app.tags.is_open() {
        return map_tags::json(view, None);
    }
    let tags = app.tags.tags();
    let only = view.uses_of.map(|id| {
        crate::app::tag_api::uses(&app.tags, app.session.scenario(), id)
            .tags
            .iter()
            .map(|u| u.tag)
            .collect::<std::collections::HashSet<_>>()
    });
    let label = |g: map::FourCC| crate::fields::row::kind_name(&app.tags, g);
    let groups = map_tags::groups(tags, view, only.as_ref(), label);
    let label: &dyn Fn(map::FourCC) -> String = &label;
    map_tags::json(view, Some((tags, groups.as_slice(), label)))
}

/// Validate the whole layout request before changing the level, divider or drawer.
fn layout(app: &mut App, p: &P) -> Reply {
    let tab = p.opt_str("level_tab")?.map(|label| {
        crate::app::level_tab::LevelTab::parse(label)
            .ok_or_else(|| err(code::INVALID_PARAMS, if matches!(label.to_ascii_lowercase().as_str(), "tags" | "scenario tags") { format!("level_tab {label:?}: the scenario tags are the tag library sidebar; set library: {{scope: \"scenario\"}}") } else { format!("unknown level tab {label:?}: outliner, environment, geometry, playtest, scripts or cinematics") }))
    }).transpose()?;
    let split = p.get("here").filter(|v| !v.is_null()).map(|v| {
        v.as_u64().and_then(frame::Split::from_percent)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("here: {v} is not 75, 50 or 20")))
    }).transpose()?;
    let drawer = p.opt_str("drawer")?.map(|name| match name {
        "" => Ok(None),
        "imports" => Err(err(code::INVALID_PARAMS, "imports is a page of the strip, not a drawer: imports.view or shell.open {page: \"imports\"} opens it")),
        _ => frame::Drawer::parse(name).map(Some).ok_or_else(||
            err(code::INVALID_PARAMS, format!("unknown drawer {name:?}"))),
    }).transpose()?;
    let library = p.0.get("library").map(|v| read_library(app, v)).transpose()?;
    let mut tags = app.frame.map_tags.clone();
    let mut home_tags = app.frame.tags_home.clone();
    if let Some(filter) = p.get("tags") {
        let filter = P(filter);
        if !filter.0.is_object() {
            return Err(err(code::INVALID_PARAMS, "tags: an object {types?, text?, view?, anchor?, uses?, maps?, mode?, group_by?, results?}"));
        }
        if let Some(types) = filter.get("types") {
            let ids = types.as_array().and_then(|a| a.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                .ok_or_else(|| err(code::INVALID_PARAMS, "tags.types: an array of type ids"))?;
            tags.set_classes(ids).map_err(|e| err(code::INVALID_PARAMS, format!("tags.types: {e}")))?;
        }
        // The Tags home's Map filter and View by.
        if let Some(maps) = filter.get("maps") {
            home_tags.maps = maps
                .as_array()
                .and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>())
                .ok_or_else(|| err(code::INVALID_PARAMS, "tags.maps: an array of map names"))?;
        }
        if let Some(mode) = filter.opt_str("mode")? {
            home_tags.shared = match mode {
                "only_in" => false,
                "shared_by" => true,
                _ => return Err(err(code::INVALID_PARAMS, format!("tags.mode: {mode:?} is not only_in or shared_by"))),
            };
        }
        if let Some(by) = filter.opt_str("group_by")? {
            home_tags.by_type = match by {
                "folders" => false,
                "type" => true,
                _ => return Err(err(code::INVALID_PARAMS, format!("tags.group_by: {by:?} is not folders or type"))),
            };
        }
        if let Some(results) = filter.opt_str("results")? {
            home_tags.search_tree = match results {
                "list" => false,
                "tree" => true,
                _ => return Err(err(code::INVALID_PARAMS, format!("tags.results: {results:?} is not list or tree"))),
            };
        }
        if let Some(text) = filter.opt_str("text")? {
            text.clone_into(&mut tags.text);
        }
        if let Some(name) = filter.opt_str("view")? {
            let arrange = crate::app::map_tags::Arrange::ALL.into_iter()
                .find(|a| a.label().eq_ignore_ascii_case(name))
                .ok_or_else(|| err(code::INVALID_PARAMS, "tags.view: type, path, related or similar"))?;
            if arrange.anchored() && !tags.arrange.anchored() {
                tags.anchor = None;
            }
            tags.arrange = arrange;
        }
        match filter.0.get("anchor") {
            None => {}
            Some(Value::Null) => tags.anchor = None,
            Some(want) => {
                if !app.session.is_open() {
                    return Err(err(code::REFUSED, "tags.anchor: open a level first"));
                }
                app.sync_tags();
                let id = crate::app::tag_api::lookup(&app.tags, want)
                    .map_err(|e| err(code::INVALID_PARAMS, format!("tags.anchor: {e}")))?;
                let entry = app.tags.tag(id).ok_or_else(|| err(code::INVALID_PARAMS, "tags.anchor: unknown tag"))?;
                tags.anchor = Some(::tags::repo::TagKey::new(entry.group, &entry.name));
            }
        }
        // Find uses: a tag of the open map, or null to show every tag again.
        match filter.0.get("uses") {
            None => {}
            Some(Value::Null) => tags.uses_of = None,
            Some(want) => {
                if !app.session.is_open() {
                    return Err(err(code::REFUSED, "tags.uses: open a level first"));
                }
                app.sync_tags();
                let id = crate::app::tag_api::lookup(&app.tags, want)
                    .map_err(|e| err(code::INVALID_PARAMS, format!("tags.uses: {e}")))?;
                tags.uses_of = Some(id);
            }
        }
    }

    if let Some(tab) = tab && !app.choose_level_tab(tab) {
        return Err(err(code::REFUSED, "open a level to select its tool"));
    }
    if let Some(split) = split {
        crate::app::bench_share::set_user(app, split);
    }
    if let Some(drawer) = drawer {
        if drawer.is_some() {
            app.leave_home();
        }
        app.frame.drawer = drawer;
    }
    if let Some(l) = library {
        app.frame.library = l;
    }
    // Find uses outlines the placements that reach the tag, as the list does.
    if tags.uses_of != app.frame.map_tags.uses_of {
        let placements = tags.uses_of.map_or_else(Vec::new, |id| {
            crate::app::tag_api::uses(&app.tags, app.session.scenario(), id)
                .placements
                .iter()
                .map(|p| (p.kind, p.index))
                .collect()
        });
        app.set_highlighted_uses(placements);
    }
    app.frame.map_tags = tags;
    app.frame.tags_home = home_tags;
    if app.session.is_open() {
        app.sync_tags();
    }
    Ok(layout_json(app))
}
