//! `layout.*` (docs/apps/studio/agent-api/agent-api-workspace.md, "Layout"):
//! the window's three fixed regions (main, side panel, drawer), read and
//! set. View → Layout and Panels, a drag of a divider and these calls all change
//! the same `app::dock::Dock` and frame widths, so a layout an agent sets
//! is the one the window draws.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{P, Reply, err};
use crate::app::App;
use crate::app::dock::{Panel, Region, Side};
use crate::app::frame::Drawer;
use crate::app::level_tab::LevelTab;

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::LAYOUT_GET => Ok(get(app)),
        m::LAYOUT_SET => set(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// The keys `layout.set` takes.
const KEYS: [&str; 9] = ["side", "side_open", "side_width", "drawer", "drawer_height", "world_mode", "world_beside", "library_open", "library_width"];

fn rect(a: crate::app::dock::Area) -> Value {
    json!([a.x, a.y, a.w, a.h])
}

/// The tag library sidebar: showing, width, scope, overlay.
fn library(app: &App) -> Value {
    let l = &app.frame.library;
    json!({"open": l.showing(), "width": l.open_width(), "scope": l.scope.id(), "overlay": l.overlay})
}

fn get(app: &App) -> Value {
    let dock = &app.frame.dock;
    let seen = |panel: Panel| app.frame.dock_seen.iter().find(|(p, _)| *p == panel).map(|(_, r)| *r);
    let regions: Vec<Value> = Region::ALL
        .into_iter()
        .map(|r| {
            let shown = app.frame.dock_seen.iter().find(|(p, _)| p.region() == r);
            json!({
                "id": r.id(),
                "panel": shown.map(|(p, _)| p.id()),
                "rect": shown.map(|(_, a)| rect(*a)),
            })
        })
        .collect();
    let panels: Vec<Value> = Panel::ALL
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id(),
                "label": p.label(),
                "region": p.region().id(),
                "open": app.panel_open(p),
                "shown": seen(p).is_some(),
                "rect": seen(p).map(rect),
            })
        })
        .collect();
    json!({
        "workspace": if app.on_repository() { "repository" } else { "map" },
        "library": library(app),
        "locked": app.frame.panel.locked,
        "side": dock.side.id(),
        "side_open": dock.side_open(),
        "side_width": dock.side_width,
        "drawer": app.frame.drawer.map(Drawer::id),
        "drawer_height": app.frame.widths.drawer,
        "world_mode": app.level_tab().map(LevelTab::id),
        "world_beside": app.frame.world_beside,
        "regions": regions,
        "panels": panels,
    })
}

fn invalid(why: impl Into<String>) -> super::RpcError {
    err(code::INVALID_PARAMS, why.into())
}

/// A size in points: a positive number, or null for the window's own.
fn size(p: &P, key: &str) -> Result<Option<Option<f32>>, super::RpcError> {
    match p.0.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(v) => match v.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && *n > 0.0) {
            Some(n) => Ok(Some(Some(n))),
            None => Err(invalid(format!("{key}: points above 0, or null to follow the window, not {v}"))),
        },
    }
}

fn set(app: &mut App, p: &P) -> Reply {
    let given: Vec<&str> = p.0.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
    if let Some(key) = given.iter().find(|k| !KEYS.contains(k)) {
        return Err(invalid(format!("layout.set has no {key:?}: it takes {}", KEYS.join(", "))));
    }
    if given.is_empty() {
        return Err(invalid(format!("layout.set takes {}", KEYS.join(", "))));
    }
    // Every param read before any is applied: a bad one changes nothing.
    let side = p
        .opt_str("side")?
        .map(|id| Side::parse(id).ok_or_else(|| invalid(format!("side: left or right, not {id:?}"))))
        .transpose()?;
    let side_open = p.has("side_open").then(|| p.bool("side_open")).transpose()?;
    let side_width = size(p, "side_width")?;
    let drawer_height = size(p, "drawer_height")?;
    let drawer = match p.0.get("drawer") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(id)) if id.is_empty() || id == "none" => Some(None),
        Some(Value::String(id)) => Some(Some(Drawer::parse(id).ok_or_else(|| {
            let ids: Vec<&str> = Drawer::ALL.iter().map(|d| d.id()).collect();
            invalid(format!("drawer: one of {} or null, not {id:?}", ids.join(", ")))
        })?)),
        Some(v) => return Err(invalid(format!("drawer: a drawer's id or null, not {v}"))),
    };
    let world_mode = p
        .opt_str("world_mode")?
        .map(|id| {
            LevelTab::parse(id).ok_or_else(|| {
                let ids: Vec<&str> = LevelTab::ALL.iter().map(|t| t.id()).collect();
                invalid(format!("world_mode: one of {}, not {id:?}", ids.join(", ")))
            })
        })
        .transpose()?;
    let world_beside = match p.0.get("world_beside") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::Bool(b)) => Some(Some(*b)),
        Some(v) => return Err(invalid(format!("world_beside: true, false or null, not {v}"))),
    };
    let library_open = p.has("library_open").then(|| p.bool("library_open")).transpose()?;
    let library_width = size(p, "library_width")?;
    let moves = side.is_some() || side_open == Some(false) || side_width.is_some() || drawer_height.is_some();
    if app.frame.panel.locked && moves {
        return Err(err(code::REFUSED, "the layout is locked: unlock it in View → Layout first"));
    }
    if world_mode.is_some() && app.level_tab().is_none() {
        return Err(err(code::REFUSED, "world_mode: open a level first; its tools are the World's"));
    }

    let dock = &mut app.frame.dock;
    if let Some(side) = side {
        dock.side = side;
    }
    if let Some(open) = side_open {
        dock.side_hidden = !open;
    }
    match side_width {
        Some(Some(w)) => dock.set_side_width(w),
        Some(None) => dock.follow_window(),
        None => {}
    }
    if let Some(h) = drawer_height {
        app.frame.widths.drawer = h;
    }
    if let Some(d) = drawer {
        if d.is_some() {
            app.leave_home();
        }
        app.frame.drawer = d;
    }
    if let Some(beside) = world_beside {
        app.frame.world_beside = beside;
    }
    if let Some(tab) = world_mode {
        // A tool chosen brings the World forward and shows the side panel
        // it lives in.
        app.choose_level_tab(tab);
        app.frame.dock.side_hidden = false;
    }
    match library_width {
        Some(Some(w)) => app.frame.library.set_width(w),
        Some(None) => app.frame.library.width = None,
        None => {}
    }
    match library_open {
        Some(true) => app.frame.library.show(),
        Some(false) => app.frame.library.fold(),
        None => {}
    }
    Ok(get(app))
}
