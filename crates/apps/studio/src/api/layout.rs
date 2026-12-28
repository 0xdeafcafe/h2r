//! `layout.*` (docs/apps/studio/agent-api/agent-api-workspace.md, "Layout"):
//! the panes round the page in front (`app::panes`) and the World's fixed
//! regions (main, side panel), read and set. The panes' titles and
//! menus, View → Layout and Panels, a drag of a splitter and these calls all
//! change the same state, so a layout an agent sets is the one the window
//! draws.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{P, Reply, err};
use crate::app::App;
use crate::app::dock::{Area, Panel, Region, Side};
use crate::app::frame::Drawer;
use crate::app::level_tab::LevelTab;
use crate::app::panes::{LIBRARY, Place, Seen, WINDOW, stays};

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::LAYOUT_GET => Ok(get(app)),
        m::LAYOUT_SET => set(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// The keys `layout.set` takes.
const KEYS: [&str; 12] = [
    "side",
    "side_open",
    "side_width",
    "drawer",
    "drawer_height",
    "world_mode",
    "world_beside",
    "library_open",
    "library_width",
    "panes",
    "pane_sizes",
    "put_away",
];

fn rect(a: Area) -> Value {
    json!([a.x, a.y, a.w, a.h])
}

/// The panels the last frame drew: the dock's, and the panes of the page
/// that are panels too (the library, and the window's own).
pub(super) fn drawn(app: &App) -> Vec<(Panel, Area)> {
    let mut out = app.frame.dock_seen.clone();
    for pane in &app.frame.panes.seen {
        let panel = match pane.home {
            None => Some(Panel::of_drawer(Drawer::parse(pane.id).unwrap_or(Drawer::Console))),
            Some(_) => (pane.id == LIBRARY).then_some(Panel::Library),
        };
        if let (Some([x, y, w, h]), Some(panel)) = (pane.rect, panel) {
            out.push((panel, Area::new(x, y, w, h)));
        }
    }
    out
}

fn get(app: &App) -> Value {
    let dock = &app.frame.dock;
    let drawn = drawn(app);
    let seen = |panel: Panel| drawn.iter().find(|(p, _)| *p == panel).map(|(_, r)| *r);
    let regions: Vec<Value> = Region::ALL
        .into_iter()
        .map(|r| {
            let shown = drawn.iter().find(|(p, _)| p.region() == r);
            json!({
                "id": r.id(),
                "panel": shown.map(|(p, _)| p.id()),
                "rect": shown.map(|(_, a)| rect(*a)),
            })
        })
        .collect();
    let panes: Vec<Value> = app
        .frame
        .panes
        .seen
        .iter()
        .map(|p| {
            let owner = if p.home.is_none() { WINDOW } else { app.frame.panes.key() };
            json!({
                "id": p.id,
                "label": p.words,
                "place": p.place.id(),
                "moves": p.home.is_some(),
                "open": p.open,
                "docked": p.docked,
                "shown": p.rect.is_some(),
                "rect": p.rect,
                "size": app.frame.panes.pane_size(owner, p.id, p.place.drawer_size()).flatten(),
            })
        })
        .collect();
    let layout = app.frame.panes.layout(app.frame.panes.screen);
    let drawer_height = app.frame.drawer.and_then(|drawer| app.frame.panes.pane_size(WINDOW, drawer.id(), Place::Foot))
        .unwrap_or(app.frame.widths.drawer);
    let sizes = Place::ALL.map(|place| {
        let current = app.frame.panes.seen.iter().find(|p| p.place == place && p.docked && p.rect.is_some())
            .and_then(|p| app.frame.panes.pane_size(if p.home.is_none() { WINDOW } else { app.frame.panes.key() }, p.id, place));
        let kept = current.unwrap_or_else(|| if place == Place::Foot { drawer_height } else { layout.sizes.get(&place).copied() });
        (place.id().to_owned(), json!(kept))
    });
    let away: Vec<&str> = layout.away.iter().map(|p| p.id()).collect();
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
        "library": super::chain::library_json(app),
        "locked": app.frame.panel.locked,
        "side": dock.side.id(),
        "side_open": dock.side_open(),
        "side_width": dock.side_width,
        "drawer": app.frame.drawer.map(Drawer::id),
        "drawer_height": drawer_height,
        "world_mode": app.level_tab().map(LevelTab::id),
        "world_beside": app.frame.world_beside,
        "regions": regions,
        "panels": panels,
        "screen": app.frame.panes.screen,
        "panes": panes,
        "pane_sizes": serde_json::Map::from_iter(sizes),
        "put_away": away,
    })
}

fn invalid(why: impl Into<String>) -> super::RpcError {
    err(code::INVALID_PARAMS, why.into())
}

/// Resize the named pane and queue the same pin command as its title.
pub(super) fn edit_pane(app: &mut App, id: &str, p: &P) -> Reply {
    if p.has("connections") || p.has("conversation") || p.has("query") {
        return Err(invalid("Set the pane's size or pin independently of its contents"));
    }
    let pinned = p.has("pinned").then(|| p.bool("pinned")).transpose()?;
    let to = size(p, "size")?;
    if to.is_some() && app.frame.panel.locked {
        return Err(err(code::REFUSED, "The layout is locked: unlock it in View, Layout first"));
    }

    let id = match id {
        "review-drawer" => "review",
        "log" => "console",
        id => id,
    };
    let panes = &mut app.frame.panes;
    let found = panes.seen.iter().find(|pane| pane.id == id);
    let (pane, place, owner) = match found {
        Some(pane) => (pane.id, pane.place, if pane.home.is_none() { WINDOW } else { panes.key() }),
        None => {
            let Some(drawer) = Drawer::parse(id) else {
                return Err(invalid(format!("No pane {id:?} on this page. layout.get lists the panes after a frame is drawn")));
            };
            (drawer.id(), Place::Foot, WINDOW)
        }
    };
    let at = place.drawer_size();
    if let Some(to) = to {
        panes.size_pane(owner, pane, at, to);
    }
    if let Some(pinned) = pinned {
        panes.pins.push((pane, pinned));
    }
    Ok(json!({
        "panel": pane,
        "place": place.id(),
        "size": panes.pane_size(owner, pane, at).flatten(),
        "pin_queued": pinned,
    }))
}

/// A size in points: a positive number, or null for the window's own.
pub(super) fn size(p: &P, key: &str) -> Result<Option<Option<f32>>, super::RpcError> {
    match p.0.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(v) => match v.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && *n > 0.0) {
            Some(n) => Ok(Some(Some(n))),
            None => Err(invalid(format!("{key}: points above 0, or null to follow the window, not {v}"))),
        },
    }
}

/// What is asked of a pane.
#[derive(Clone, Copy)]
enum PaneAsk {
    Dock(Place),
    Open,
    Close,
}

/// What `layout.set` asks of the panes round the page in front.
#[derive(Default)]
struct PaneAsks {
    panes: Vec<(Seen, PaneAsk)>,
    sizes: Vec<(Place, Option<f32>)>,
    away: Vec<(Place, bool)>,
}

impl PaneAsks {
    fn read(app: &App, p: &P) -> Result<Self, super::RpcError> {
        let rows = |key: &str| match p.0.get(key) {
            None => Ok(Vec::new()),
            Some(Value::Object(rows)) => Ok(rows.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
            Some(v) => Err(invalid(format!("{key}: an object, not {v}"))),
        };
        let place = |key: &str, id: &str| {
            Place::parse(id).ok_or_else(|| invalid(format!("{key}: a place is one of {}, not {id:?}", Place::ALL.map(Place::id).join(", "))))
        };
        let mut asks = Self::default();
        for (id, to) in rows("panes")? {
            let seen = &app.frame.panes.seen;
            let Some(pane) = seen.iter().find(|p| p.id == id) else {
                let ids: Vec<&str> = seen.iter().map(|p| p.id).collect();
                return Err(invalid(format!("panes: the page in front has {}, not {id:?}", ids.join(", "))));
            };
            let ask = match to.as_str() {
                Some("open") => PaneAsk::Open,
                Some("closed") => PaneAsk::Close,
                Some(to) => PaneAsk::Dock(place("panes", to)?),
                None => return Err(invalid(format!("panes: {id} takes a place, \"open\" or \"closed\", not {to}"))),
            };
            if matches!(ask, PaneAsk::Dock(_)) && pane.home.is_none() {
                return Err(err(code::REFUSED, format!("panes: {id} is the window's own, and stays at the foot of every page")));
            }
            asks.panes.push((pane.clone(), ask));
        }
        let given = json!(p.0.get("pane_sizes"));
        let sizes = P(&given);
        for (id, _) in rows("pane_sizes")? {
            let at = place("pane_sizes", &id)?;
            asks.sizes.extend(size(&sizes, &id)?.map(|to| (at, to)));
        }
        for (id, away) in rows("put_away")? {
            let at = place("put_away", &id)?;
            let away = away.as_bool().ok_or_else(|| invalid(format!("put_away: {id} takes true or false, not {away}")))?;
            asks.away.push((at, away));
        }
        Ok(asks)
    }

    /// Something a locked layout keeps as it is.
    fn moves(&self) -> bool {
        !self.sizes.is_empty() || self.panes.iter().any(|(_, ask)| matches!(ask, PaneAsk::Dock(_)))
    }

    fn apply(self, app: &mut App) {
        let screen = app.frame.panes.screen;
        for (pane, ask) in self.panes {
            let Some(home) = pane.home else {
                let own = Drawer::parse(pane.id).unwrap_or(Drawer::Console);
                let shut = &mut app.frame.panes.edit(WINDOW).shut;
                if matches!(ask, PaneAsk::Close) {
                    shut.insert(pane.id.to_owned());
                    if app.frame.drawer == Some(own) {
                        app.frame.drawer = None;
                    }
                } else {
                    shut.remove(pane.id);
                    // The window opens it.
                    app.command_panel = Some(pane.id.to_owned());
                }
                continue;
            };
            let panes = &mut app.frame.panes;
            match ask {
                PaneAsk::Dock(to) => {
                    panes.edit(screen).dock(pane.id, to, home);
                    panes.take_out(screen, to);
                }
                PaneAsk::Open => panes.show(screen, pane.id, pane.place),
                PaneAsk::Close if stays(pane.id) => panes.put_away(screen, pane.place),
                PaneAsk::Close => {
                    panes.edit(screen).shut.insert(pane.id.to_owned());
                }
            }
            if matches!(ask, PaneAsk::Dock(Place::Foot)) || matches!(ask, PaneAsk::Open) && pane.place == Place::Foot {
                app.frame.drawer = None;
            }
        }
        for (place, to) in self.sizes {
            if place == Place::Foot {
                app.frame.panes.clear_foot_sizes();
                app.frame.widths.drawer = to;
            } else {
                app.frame.panes.edit(screen).resize(place, to);
            }
        }
        for (place, away) in self.away {
            if away {
                app.frame.panes.put_away(screen, place);
            } else {
                app.frame.panes.take_out(screen, place);
            }
            if place == Place::Foot && away {
                app.frame.drawer = None;
            }
        }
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
    let library_open = p.0.get("library_open")
        .map(|v| v.as_bool().ok_or_else(|| invalid("library_open: true or false")))
        .transpose()?;
    let library_width = size(p, "library_width")?;
    let panes = PaneAsks::read(app, p)?;
    let moves =
        side.is_some() || side_open == Some(false) || side_width.is_some() || drawer_height.is_some() || library_width.is_some() || panes.moves();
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
        app.frame.panes.clear_foot_sizes();
        app.frame.widths.drawer = h;
    }
    if let Some(d) = drawer {
        app.frame.drawer = d;
    }
    panes.apply(app);
    if let Some(beside) = world_beside {
        app.frame.world_beside = beside;
    }
    if let Some(tab) = world_mode {
        // A tool chosen brings the World forward and shows the side panel
        // it lives in.
        app.choose_level_tab(tab);
        app.frame.dock.side_hidden = false;
    }
    if let Some(w) = library_width {
        app.set_library_width(w);
    }
    match library_open {
        Some(true) => app.open_library(),
        Some(false) => app.close_library(),
        None => {}
    }
    Ok(get(app))
}
