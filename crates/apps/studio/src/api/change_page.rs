//! `change.page` and `change.disc` (docs/apps/studio/agent-api/agent-api-workspace.md,
//! "Changes"), routed from `api/changes.rs`: what a package page and its
//! saved entries show and have picked, read and set, and a package against the
//! disc, level by level.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{P, Reply, err};
use crate::app::App;
use crate::app::changes_disc::MapDiff;
use crate::app::changes_rows::RowKey;
use crate::app::changes_view::{By, Line, Saved, View};
use crate::app::past::{Drawing, Hold, Sides, Way};

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::CHANGE_PAGE => page(app, p),
        m::CHANGE_TIMELINE => timeline(app, p),
        m::CHANGE_DISC => disc(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

fn bad(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why.into())
}

fn comparison(p: &P) -> Result<Option<Way>, agent_proto::RpcError> {
    let comparison = match p.opt_str("comparison")? {
        None => None,
        Some("line") => Some(Way::Line),
        Some("beside") => Some(Way::Beside),
        Some("blink") => Some(Way::Blink),
        Some(_) => return Err(bad("comparison takes line, beside or blink")),
    };
    Ok(comparison)
}

fn comparison_name(way: Way) -> &'static str {
    match way {
        Way::Line => "line",
        Way::Beside => "beside",
        Way::Blink => "blink",
    }
}

/// Navigation only. Keep, discard and Send remain explicit owner actions.
fn timeline(app: &mut App, p: &P) -> Reply {
    let way = comparison(p)?;
    let pick = p.opt_str("pick")?;
    let find = p.opt_str("find")?;
    app.past_follow();
    let book = app.past.book.clone().unwrap_or_default();
    if let Some(key) = pick {
        if book.entry(key).is_none() {
            return Err(bad("Pick an entry from change.timeline"));
        }
        app.past.look(None);
        app.past.page.saves_open = false;
        app.past.page.package_id = None;
        app.past.page.choosing = false;
        app.past.page.filter = Default::default();
        app.past.pick(Some(key.to_owned()));
        app.past.page.review_details = Some(false);
        app.past_detail(key);
    }
    if let Some(find) = find {
        app.past.page.filter.find = find.to_owned();
    }
    let page = &mut app.past.page;
    if let Some(way) = way {
        page.way = way;
    }
    let entries: Vec<_> = book.entries().iter().filter(|e| page.filter.takes(e)).map(|e| {
        json!({"key":e.key, "title":e.words, "when":e.at, "package":e.package,
            "waiting":e.stands == crate::app::past::Stands::Waiting, "save_point":e.is_point()})
    }).collect();
    Ok(json!({"entries": entries, "picked":page.picked, "comparison":comparison_name(page.way), "find":page.filter.find}))
}

/// `change.page {package?, view?, list?, find?, by?, pick?, thing?, entry?, comparison?}`.
fn page(app: &mut App, p: &P) -> Reply {
    // Everything given is read before anything is set.
    let view = p.opt_str("view")?.map(|w| View::parse(w).ok_or_else(|| bad(format!("view {w:?}: changes, history, levels, files or sharing")))).transpose()?;
    let comparison = comparison(p)?;
    let by = p.opt_str("by")?.map(|w| By::parse(w).ok_or_else(|| bad(format!("by {w:?}: anyone, you or agents")))).transpose()?;
    if let Some(id) = p.opt_str("package")? {
        app.changes_show(id).map_err(bad)?;
    }
    if let Some(find) = p.opt_str("find")? {
        app.changes_page.find = find.to_owned();
    }
    if let Some(by) = by {
        app.changes_page.by = by;
    }
    if p.has("list") {
        app.changes_page.list = p.bool("list")?;
    }
    app.holds_follow();
    let held = app.changes_held();
    if let Some(pick) = p.get("pick").filter(|v| !v.is_null()) {
        let words = pick.as_array().ok_or_else(|| bad("pick: a list of row ids (p-0001, item:<source>)"))?;
        let there = held.keys();
        let mut keys = Vec::new();
        for word in words {
            let key = word.as_str().map(RowKey::parse).ok_or_else(|| bad("pick: each a string"))?;
            if !there.contains(&key) {
                return Err(bad(format!("the package has no row {}", key.word())));
            }
            keys.push(key);
        }
        app.changes_page.pick(None);
        for key in keys {
            if !app.changes_page.is_picked(&key) {
                app.changes_page.pick_also(key);
            }
        }
        app.changes_page.sought += 1;
    }
    if let Some(id) = p.opt_str("thing")? {
        let hold = app.past.holds.things().iter().find(|h| h.thing.id == id).cloned();
        match hold {
            Some(hold) => app.changes_page.pick_set(&hold.keys),
            None if id.is_empty() => app.changes_page.pick(None),
            None => return Err(bad(format!("the package changes no {id:?}"))),
        }
        app.changes_page.thing = (!id.is_empty()).then(|| id.to_owned());
        app.changes_page.sought += 1;
    }
    if let Some(id) = p.opt_str("entry")? {
        if id.is_empty() {
            app.changes_page.entry = None;
        } else if app.changes_history().iter().flatten().any(|e| e.change.id == id) {
            app.changes_enter(id);
        } else {
            return Err(bad(format!("the package has no change {id:?}")));
        }
    }
    if let Some(view) = view {
        app.changes_page.view = view;
    }
    if let Some(way) = comparison {
        app.past.page.way = way;
    }
    let comparison = comparison_name(app.past.page.way);
    let pkg = app.changes_package();
    if view == Some(View::History) || p.opt_str("entry")?.is_some_and(|id| !id.is_empty()) {
        app.open_package_saves(&pkg);
    }
    let shown = held.found(&app.changes_page.find);
    let rows = |app: &App, s: &Saved| {
        json!({
            "row": s.row.id,
            "on": s.row.on,
            "levels": s.levels,
            "sets": s.lines.iter().map(line).collect::<Vec<_>>(),
            "over": s.over.iter().map(|o| json!({"field": o.field, "package": o.package, "wins": o.wins})).collect::<Vec<_>>(),
            "skipped": s.skipped.iter().map(|(level, why)| json!({"level": level, "why": why})).collect::<Vec<_>>(),
            "waits": app.changes_waits(&pkg, &s.key()),
        })
    };
    let tags: Vec<Value> = shown
        .parts
        .iter()
        .map(|g| json!({"tag": g.tag, "name": g.name, "rows": g.saved.iter().map(|s| rows(app, s)).collect::<Vec<_>>()}))
        .collect();
    let items: Vec<Value> = shown.items.iter().map(|i| json!({"row": i.key.word(), "kind": i.kind, "name": i.name})).collect();
    let page = &app.changes_page;
    let mut out = json!({
        "package": pkg,
        "name": app.changes_name(&pkg),
        "saves_here": app.working_summary().id == pkg,
        "unsaved": app.unsaved_count(),
        "view": page.view.word(),
        "list": page.list,
        "comparison": comparison,
        "find": page.find,
        "by": page.by.word(),
        "picked": page.picked().iter().map(RowKey::word).collect::<Vec<_>>(),
        "entry": page.entry,
        "count": held.keys().len(),
        "tags": tags,
        "items": items,
        "thing": app.changes_front().map(|n| &app.past.holds.things()[n].thing.id),
        "things": app.past.holds.things().iter().map(|h| thing(h)).collect::<Vec<_>>(),
        "error": held.error,
    });
    let entries = app.changes_entries();
    let all = app.changes_history();
    out["entries"] = all.iter().flatten().enumerate().filter(|(n, _)| entries.contains(n)).map(|(_, e)| json!({"id": e.change.id, "name": e.change.name, "by": e.change.by, "at": e.change.at, "levels": e.levels})).collect();
    Ok(out)
}

/// A thing the package changes, as its card and the comparison have it.
fn thing(hold: &Hold) -> Value {
    let thing = &hold.thing;
    let picture = match (&thing.drawing, &thing.sides) {
        (Drawing::Failed(why), _) => why.as_str(),
        (Drawing::Coming, _) => "coming",
        (Drawing::Same, _) => "same",
        (_, Sides::None) => "none",
        _ => "ready",
    };
    let value = |v: &crate::app::past::Value| json!({"value": v.id, "name": v.name, "game": v.was, "package": v.is, "fixed": v.off});
    json!({
        "thing": thing.id,
        "name": thing.name,
        "kind": thing.kind.words(),
        "rows": hold.keys.iter().map(RowKey::word).collect::<Vec<_>>(),
        "values": thing.values.iter().map(value).collect::<Vec<_>>(),
        "picture": picture,
    })
}

fn line(l: &Line) -> Value {
    json!({"words": l.words, "path": l.path, "game": l.game, "package": l.package})
}

/// `change.disc {package?, level?}`.
fn disc(app: &mut App, p: &P) -> Reply {
    let pkg = app.patch_package(p.opt_str("package")?);
    let level = p.opt_str("level")?;
    let view = app.package_against_disc(&pkg).map_err(|e| err(code::REFUSED, e))?;
    let levels: Vec<Value> = view.maps.iter().filter(|m| level.is_none_or(|l| m.map.eq_ignore_ascii_case(l))).map(level_json).collect();
    Ok(json!({"package": pkg, "tree": view.tree, "off": view.off, "errors": view.errors, "levels": levels}))
}

fn level_json(m: &MapDiff) -> Value {
    json!({
        "level": m.map,
        "fields": m.fields.iter().map(|f| json!({"row": f.patch, "tag": f.tag, "name": f.name, "path": f.path, "disc": f.disc, "package": f.package})).collect::<Vec<_>>(),
        "others": m.others.iter().map(|o| json!({"row": o.patch, "name": o.name, "what": o.what})).collect::<Vec<_>>(),
        "skipped": m.skipped.iter().map(|s| json!({"row": s.patch, "name": s.name, "what": s.what, "why": s.why})).collect::<Vec<_>>(),
    })
}
