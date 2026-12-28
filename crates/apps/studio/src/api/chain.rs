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

/// Whether `address` is a tag of the open level.
fn in_level(app: &mut App, address: &Address) -> bool {
    let Address::Tag { key, map: None, part: None } = address else {
        return false;
    };
    if app.loaded_map().is_none() {
        return false;
    }
    app.sync_tags();
    app.tags.tags().iter().any(|t| t.group == key.group && t.name.eq_ignore_ascii_case(&key.path))
}

fn open(app: &mut App, p: &P) -> Reply {
    let address = Address::parse(p.str("address")?).map_err(|e| err(code::INVALID_PARAMS, e))?;
    // A placement, a cutscene and a live object are the open level's and the
    // game's; a kind nothing holds yet is taken as it is. A tag of the open
    // level is there before the Index is.
    let known = places::exists(app, &address)
        .or_else(|| (matches!(address, Address::Other { .. }) || in_level(app, &address)).then_some(true));
    let there = match known {
        Some(e) => e,
        None => index_of(app)?.exists(&address),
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
    let ix = ready(app);
    let i = app.frame.chain.cursor.unwrap_or(0);
    let l = &app.frame.chain.links[i];
    Ok(json!({"hopped": hopped, "cursor": i, "link": link_json(i, l, ix.as_deref())}))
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

/// What `library: {open?, width?, scope?}` asks: the Library opened or
/// closed on the page in front, its width there, and what it lists.
struct LibraryAsk {
    scope: Option<frame::LibraryScope>,
    width: Option<Option<f32>>,
    open: Option<bool>,
}

impl LibraryAsk {
    fn apply(self, app: &mut App) {
        if let Some(scope) = self.scope {
            app.set_library_scope(scope);
        }
        if let Some(width) = self.width {
            app.set_library_width(width);
        }
        match self.open {
            Some(true) => app.open_library(),
            Some(false) => app.close_library(),
            None => {}
        }
    }
}

fn read_library(app: &App, v: &Value) -> Result<LibraryAsk, RpcError> {
    let fields = v.as_object().ok_or_else(|| err(code::INVALID_PARAMS, "library: an object {open?, width?, scope?}"))?;
    if let Some(key) = fields.keys().find(|k| !matches!(k.as_str(), "open" | "width" | "scope")) {
        return Err(err(code::INVALID_PARAMS, format!("library: unknown field {key:?}")));
    }
    let scope = fields.get("scope").map(|value| {
        value.as_str().and_then(frame::LibraryScope::parse)
            .ok_or_else(|| err(code::INVALID_PARAMS, "library.scope: scenario, all, changed or favourites"))
    }).transpose()?;
    if scope == Some(frame::LibraryScope::Scenario) && !app.session.is_open() {
        return Err(err(code::REFUSED, "library.scope: open a scenario first"));
    }
    let width = super::layout::size(&P(v), "width")?;
    if width.is_some() && app.frame.panel.locked {
        return Err(err(code::REFUSED, "the layout is locked: unlock it in View → Layout first"));
    }
    let open = fields.get("open").map(|value| {
        value.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "library.open: true or false"))
    }).transpose()?;
    Ok(LibraryAsk { scope, width, open })
}

/// The Library on the page in front: whether it shows, the width it was
/// given (null for its usual one) and what it lists.
pub(super) fn library_json(app: &App) -> Value {
    json!({"open": app.library_open(), "width": app.library_width(), "scope": app.library_scope().id()})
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
        "tags": tags_json(app),
    })
}

/// The filters `tags` set on the open map's tags, and the groups they
/// leave when its tags are read (`app::map_tags`).
fn tags_json(app: &App) -> Value {
    let mut v = groups_json(app);
    // How the Library arranges and narrows its tags, the same state its controls use.
    let home = &app.frame.tags_home;
    v["maps"] = json!(home.maps);
    v["mode"] = json!(if home.shared { "shared_by" } else { "only_in" });
    v["group_by"] = json!(if home.objects { "objects" } else if home.by_type { "type" } else { "folders" });
    v["results"] = json!(if home.search_tree { "tree" } else { "list" });
    v["found"] = app.frame.library_found.as_ref().map_or(Value::Null, |f| json!({"words": f.words, "shown": f.shown, "total": f.total, "first": f.first, "ms": f.took}));
    v
}

fn groups_json(app: &App) -> Value {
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
            .ok_or_else(|| err(code::INVALID_PARAMS, if matches!(label.to_ascii_lowercase().as_str(), "tags" | "scenario tags") { format!("level_tab {label:?}: the scenario tags are what the Library lists; set library: {{scope: \"scenario\"}}") } else { format!("unknown level tab {label:?}: outliner, environment, geometry, playtest, scripts or cinematics") }))
    }).transpose()?;
    let split = p.get("here").filter(|v| !v.is_null()).map(|v| {
        v.as_u64().and_then(frame::Split::from_percent)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("here: {v} is not 75, 50 or 20")))
    }).transpose()?;
    let drawer = p.opt_str("drawer")?.map(|name| match name {
        "" => Ok(None),
        "imports" => Err(err(code::INVALID_PARAMS, "imports is on the Games page, not in a drawer: imports.view or shell.open {page: \"games\"} opens it")),
        _ => frame::Drawer::parse(name).map(Some).ok_or_else(||
            err(code::INVALID_PARAMS, format!("unknown drawer {name:?}"))),
    }).transpose()?;
    let library = p.0.get("library").map(|v| read_library(app, v)).transpose()?;
    let mut tags = app.frame.map_tags.clone();
    let mut home_tags = app.frame.tags_home.clone();
    let mut find = None;
    if let Some(filter) = p.get("tags") {
        let filter = P(filter);
        if !filter.0.is_object() {
            return Err(err(code::INVALID_PARAMS, "tags: an object {types?, text?, uses?, maps?, mode?, group_by?, results?, find?}"));
        }
        if let Some(types) = filter.get("types") {
            let ids = types.as_array().and_then(|a| a.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                .ok_or_else(|| err(code::INVALID_PARAMS, "tags.types: an array of type ids"))?;
            tags.set_classes(ids).map_err(|e| err(code::INVALID_PARAMS, format!("tags.types: {e}")))?;
        }
        // How the Library arranges and narrows its tags.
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
            home_tags.show_object = None;
            (home_tags.by_type, home_tags.objects) = match by {
                "folders" => (false, false),
                "type" => (true, false),
                "objects" => (false, true),
                _ => return Err(err(code::INVALID_PARAMS, format!("tags.group_by: {by:?} is not folders, type or objects"))),
            };
        }
        if let Some(results) = filter.opt_str("results")? {
            home_tags.search_tree = match results {
                "list" => false,
                "tree" => true,
                _ => return Err(err(code::INVALID_PARAMS, format!("tags.results: {results:?} is not list or tree"))),
            };
        }
        find = filter.opt_str("find")?.map(str::to_owned);
        if let Some(text) = filter.opt_str("text")? {
            text.clone_into(&mut tags.text);
        }
        // A tag of the open map, or null to show every tag again.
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
        app.frame.drawer = drawer;
    }
    if let Some(ask) = library {
        if ask.open == Some(true) && home_tags.objects {
            app.frame.library.focus = true;
        }
        ask.apply(app);
    }
    // `uses` outlines the placements that reach the tag.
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
    if find.is_some() {
        app.frame.library_find = find;
        app.frame.library_found = None;
    }
    if app.session.is_open() {
        app.sync_tags();
    }
    Ok(layout_json(app))
}
