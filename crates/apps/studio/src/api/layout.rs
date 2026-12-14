//! `layout.*` (docs/apps/studio/agent-api/agent-api-workspace.md, "Layout"):
//! where each panel of the window sits, read and moved. The window's drag
//! of a tab, its Workspace menu and these calls all end in the same
//! `app::dock` moves, so a layout an agent sets is the one the window draws.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{P, Reply, err};
use crate::app::App;
use crate::app::dock::{Area, Dock, Drop, Panel, Preset, Side};

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::LAYOUT_GET => Ok(get(app)),
        m::LAYOUT_SET => set(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

fn panel_param(id: &str) -> Result<Panel, super::RpcError> {
    Panel::parse(id).ok_or_else(|| {
        let all: Vec<&str> = Panel::ALL.iter().map(|p| p.id()).collect();
        err(code::INVALID_PARAMS, format!("unknown panel {id:?}: {}", all.join(", ")))
    })
}

fn get(app: &App) -> Value {
    let index = app.dock_index();
    let dock = &app.frame.docks[index];
    let seen = |panel: Panel| app.frame.dock_seen.iter().find(|(p, _)| *p == panel).map(|(_, r)| *r);
    let panels: Vec<Value> = Panel::ALL
        .into_iter()
        .map(|p| {
            let floating = dock.floats.iter().find(|f| f.panel == p).map(|f| f.rect);
            let rect = floating.or_else(|| seen(p));
            json!({
                "id": p.id(),
                "label": p.label(),
                "state": if floating.is_some() { "floating" } else { "docked" },
                "open": dock.is_open(p),
                "shown": seen(p).is_some(),
                "with": dock.neighbours(p).into_iter().filter(|q| *q != p).map(Panel::id).collect::<Vec<_>>(),
                "rect": rect.map(|r| json!([r.x, r.y, r.w, r.h])),
            })
        })
        .collect();
    let mut v = dock.describe();
    v["workspace"] = json!(if index == 0 { "repository" } else { "map" });
    v["locked"] = json!(app.frame.panels[index].locked);
    v["presets"] = json!(Preset::ALL.map(Preset::id));
    v["panels"] = json!(panels);
    v
}

/// The place a moved panel goes to, from `{tab|left_of|right_of|above|below|window|float}`.
fn target(panel: Panel, to: &P) -> Result<Result<Drop, Area>, super::RpcError> {
    let named = |key: &str| -> Result<Option<Panel>, super::RpcError> {
        to.opt_str(key)?.map(panel_param).transpose()
    };
    let edge = [("left_of", Side::Left), ("right_of", Side::Right), ("above", Side::Top), ("below", Side::Bottom)];
    let mut found: Vec<Result<Drop, Area>> = Vec::new();
    if let Some(p) = named("tab")? {
        found.push(Ok(Drop::Tab(p)));
    }
    for (key, side) in edge {
        if let Some(p) = named(key)? {
            found.push(Ok(Drop::Edge(p, side)));
        }
    }
    if let Some(side) = to.opt_str("window")? {
        let side = Side::parse(side).ok_or_else(|| err(code::INVALID_PARAMS, "window: left, right, top or bottom"))?;
        found.push(Ok(Drop::Window(side)));
    }
    if let Some(rect) = to.get("float").filter(|v| !v.is_null() && **v != json!(false)) {
        let area = match rect.as_array() {
            Some(a) if a.len() == 4 => {
                let n: Option<Vec<f32>> = a.iter().map(|v| v.as_f64().map(|n| n as f32)).collect();
                let n = n.filter(|n| n.iter().all(|x| x.is_finite())).ok_or_else(|| err(code::INVALID_PARAMS, "float: [x, y, w, h] in points"))?;
                Area::new(n[0], n[1], n[2].max(240.0), n[3].max(160.0))
            }
            _ if rect.as_bool() == Some(true) => Area::new(120.0, 120.0, 380.0, 480.0),
            _ => return Err(err(code::INVALID_PARAMS, "float: true or [x, y, w, h] in points")),
        };
        found.push(Err(area));
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(err(code::INVALID_PARAMS, format!("move {}: say where with one of tab, left_of, right_of, above, below, window or float", panel.id()))),
        _ => Err(err(code::INVALID_PARAMS, "move: one place only")),
    }
}

fn set(app: &mut App, p: &P) -> Reply {
    let preset = p
        .opt_str("preset")?
        .map(|id| Preset::parse(id).ok_or_else(|| err(code::INVALID_PARAMS, format!("unknown preset {id:?}: default, mapping or content"))))
        .transpose()?;
    let open = p.opt_str("open")?.map(panel_param).transpose()?;
    let close = p.opt_str("close")?.map(panel_param).transpose()?;
    let moved = match p.get("move").filter(|v| !v.is_null()) {
        Some(v) if v.is_object() => {
            let to = P(v);
            let panel = panel_param(to.str("panel")?)?;
            Some((panel, target(panel, &to)?))
        }
        Some(_) => return Err(err(code::INVALID_PARAMS, "move: {panel, tab|left_of|right_of|above|below|window|float}")),
        None => None,
    };
    if preset.is_none() && open.is_none() && close.is_none() && moved.is_none() {
        return Err(err(code::INVALID_PARAMS, "layout.set takes preset, move, open or close"));
    }
    if close.is_some_and(|panel| !panel.closable()) {
        return Err(err(code::REFUSED, "the World never closes"));
    }
    let index = app.dock_index();
    if app.frame.panels[index].locked && (preset.is_some() || moved.is_some() || close.is_some()) {
        return Err(err(code::REFUSED, "the layout is locked: unlock it in the Workspace menu first"));
    }
    // The whole request on a copy: a move that cannot be made changes nothing.
    let mut dock: Dock = app.frame.docks[index].clone();
    if let Some(preset) = preset {
        dock = Dock::preset(preset);
    }
    if let Some((panel, to)) = moved {
        if panel == Panel::Imports || matches!(to, Ok(Drop::Tab(Panel::Imports) | Drop::Edge(Panel::Imports, _))) {
            return Err(err(code::REFUSED, "Imports stays in the bottom drawer. Use open or close to show or hide it."));
        }
        match to {
            Ok(drop) => {
                if !dock.dock(panel, drop) {
                    return Err(err(code::REFUSED, format!("{} cannot go beside itself or a panel that floats", panel.id())));
                }
            }
            Err(area) => dock.float(panel, area),
        }
        dock.activate(panel);
    }
    if let Some(panel) = close {
        dock.close(panel);
    }
    if let Some(panel) = open {
        dock.open(panel);
    }
    match preset {
        // A preset is the workspace's two layouts at once, as the menu sets it.
        Some(preset) => {
            let other = 1 - index;
            app.frame.docks[other] = Dock::preset(preset);
            app.frame.docks[index] = dock;
            app.frame.widths = Default::default();
            crate::app::bench_share::reset(app);
        }
        None => app.frame.docks[index] = dock,
    }
    if let Some(tab) = open.and_then(Panel::tool) {
        app.choose_level_tab(tab);
    }
    if open.and_then(Panel::drawer).is_some() {
        app.frame.home = false;
    }
    app.dock_changed();
    Ok(get(app))
}
