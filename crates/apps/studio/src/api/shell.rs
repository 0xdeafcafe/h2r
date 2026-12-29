//! `shell.*`: the document tabs (docs/apps/studio/studio-redesign.md, "The
//! shell"). Every call runs the window's own command
//! ([`Action::OpenDoc`], [`Action::FocusDoc`], [`Action::CloseDoc`],
//! [`Action::ShowHome`]), so a window command and the call leave
//! the same state. A tab's id is what `doc.*` takes for it. `shell.open
//! {asset, tab: "data"}` is the Browser's **Open as Tag data**
//! ([`Action::OpenFields`]). `shell.front` reads the tab in front, `home`
//! or a document, and brings another forward as a click does; the layout
//! follows the tab and no call sets it. `shell.state` lists each panel the
//! window draws with its state ([`App::panel_states`];
//! docs/apps/studio/studio-redesign.md, "States").

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::scenario::refused;
use super::{P, Reply, err};
use crate::App;
use crate::app::shell::{LinkPage, Page};
use crate::app::split::Side;
use crate::app::{Action, Doc, Refused};

/// The name the Home tab answers to.
pub const HOME: &str = "home";
/// The pinned World page's key (`frame.strip` of `shell.tabs`).
pub const WORLD: &str = "world";

/// The tabs, in order, and the one in front. `front` is null when the Home
/// tab is in front. A pure read: it does not sync the tabs (the window's
/// frame does), and `body` is what the last frame drew (null before one).
pub fn tabs(app: &App) -> Value {
    let front = app.front_doc().filter(|_| !app.home_front()).map(|d| app.doc_id(d));
    let tabs: Vec<Value> = app.tabs().iter().map(|t| app.tab_json(t)).collect();
    json!({
        "front": front,
        "home": app.home_front(),
        "body": app.frame.body_drawn,
        "library": super::chain::library_json(app),
        "tool": super::tool_name(app.tool),
        "scope": app.scope().id(),
        "tabs": tabs,
        "frame": app.frame_view(),
    })
}

/// `shell.front`: the tab in front (`home` or a document's id) and every
/// tab's id with `home` first; with `tab`, bring that one forward first
/// ([`Action::ShowHome`], [`Action::FocusDoc`]: the strip's own commands).
fn front(app: &mut App, p: &P) -> Reply {
    app.sync_tabs();
    if let Some(id) = tab_param(p)? {
        if id == HOME {
            run(app, Action::ShowHome, false)?;
        } else {
            let doc = tab_named(app, id)?;
            run(app, Action::FocusDoc(doc), false)?;
        }
        app.sync_tabs();
    }
    let ids: Vec<String> = std::iter::once(HOME.to_owned())
        .chain(app.tabs().iter().map(|t| app.doc_id(t.doc)))
        .collect();
    let front = match app.front_doc() {
        Some(doc) if !app.home_front() => app.doc_id(doc),
        _ => HOME.to_owned(),
    };
    Ok(json!({
        "front": front,
        "home": app.home_front(),
        "scope": app.scope().id(),
        "tool": super::tool_name(app.tool),
        "tabs": ids,
    }))
}

/// The open tab `id` names.
fn tab_named(app: &mut App, id: &str) -> Result<Doc, RpcError> {
    app.sync_tabs();
    app.find_doc(id).ok_or_else(|| {
        let open: Vec<String> = app.tabs().iter().map(|t| app.doc_id(t.doc)).collect();
        err(
            code::INVALID_PARAMS,
            format!(
                "no tab {id:?} is open (open: {})",
                if open.is_empty() {
                    "none".to_owned()
                } else {
                    open.join(", ")
                }
            ),
        )
    })
}

/// The open tab a `doc` param names.
/// `doc` or `tab`: the calls that name a tab take either.
pub fn doc_param(app: &mut App, p: &P) -> Result<Doc, RpcError> {
    let id = tab_param(p)?.ok_or_else(|| {
        err(code::INVALID_PARAMS, "doc is required: a tab id from shell.tabs (tab names the same)")
    })?;
    tab_named(app, id)
}

/// The tab id a call names, as `doc` or `tab`.
fn tab_param<'a>(p: &'a P) -> Result<Option<&'a str>, RpcError> {
    Ok(p.opt_str("doc")?.or(p.opt_str("tab")?))
}

/// Runs a tab command; a failure is refused with the log's reason.
pub(super) fn run(app: &mut App, action: Action, discard: bool) -> Result<Vec<String>, RpcError> {
    app.perform(action, discard).map_err(|r| match r {
        Refused::Failed(e) => err(code::REFUSED, e),
        other => refused(other),
    })
}

/// A tab's line once a command ran, with the log it wrote.
fn answer(app: &mut App, doc: Doc, log: Vec<String>) -> Reply {
    app.sync_tabs();
    let tab = app
        .tabs()
        .iter()
        .find(|t| t.doc == doc)
        .map(|t| app.tab_json(t))
        .unwrap_or(Value::Null);
    Ok(json!({ "tab": tab, "front": app.front_doc().map(|d| app.doc_id(d)), "log": log }))
}

/// `shell.open`: an asset, a tag of the open map, or a map alone.
fn open(app: &mut App, p: &P) -> Reply {
    let discard = p.bool("discard")?;
    let map = p.opt_str("map")?;
    if let Some(page) = p.opt_str("page")? {
        return open_page(app, p, page, discard);
    }
    if let Some(asset) = p.opt_str("asset")? {
        if p.has("tag") {
            return Err(err(
                code::INVALID_PARAMS,
                "shell.open takes one of asset or tag",
            ));
        }
        let (asset, map) = (asset.to_owned(), map.map(str::to_owned));
        // `tab: "data"` is Open as Tag data: the field panel, whatever
        // editor the tag's group gets.
        let as_data = match p.opt_str("tab")? {
            None => false,
            Some("data") => true,
            Some(other) => {
                return Err(err(code::INVALID_PARAMS, format!("tab: {other:?} is not data")));
            }
        };
        let action = if as_data {
            Action::OpenFields { asset: asset.clone(), map }
        } else {
            Action::OpenAsset { asset: asset.clone(), map }
        };
        let log = run(app, action, discard)?;
        app.sync_tabs();
        let Some(shown) = app.front_doc() else {
            return Err(err(code::REFUSED, format!("{asset} did not open")));
        };
        return answer(app, shown, log);
    }
    let mut log = Vec::new();
    if let Some(map) = map {
        if app.loaded_map() != Some(map) || app.browsing().is_some() {
            log.extend(run(app, Action::SelectMap(map.to_owned()), discard)?);
        }
        if app.loaded_map() != Some(map) {
            return Err(err(
                code::INVALID_PARAMS,
                format!("{map:?} did not open as the map (source.maps lists them)"),
            ));
        }
    }
    let doc = if p.has("tag") {
        if app.browsing().is_some() {
            return Err(err(
                code::REFUSED,
                "a browsed map's tags open in place in the Tags tool, not as tabs (tabs are the open map's tags): shell.open {\"map\": ...} opens the map first",
            ));
        }
        Doc::Tag(super::tag_fields::resolve(app, p)?)
    } else if p.has("map") {
        Doc::Map
    } else {
        return Err(err(
            code::INVALID_PARAMS,
            "shell.open takes an asset, a tag, or a map",
        ));
    };
    // `preview` is a tag list's single click: the tag takes the preview tab.
    if p.bool("preview")? && matches!(doc, Doc::Tag(_)) {
        app.frame.tab_open = crate::app::frame::TabOpen::Preview;
    }
    log.extend(run(app, Action::OpenDoc(doc), false)?);
    // The scenario tag opens as the map's own tab.
    let shown = app.front_doc().unwrap_or(doc);
    answer(app, shown, log)
}

/// `shell.open {page}`: a page by its key, as `shell.tabs` lists it under
/// `frame.strip` ([`App::open_page`], run as [`Action::OpenPage`], the
/// menu rows' and the strip's own command): `home`, `world`, `textures`
/// (the open level's pictures, over the World), `tags`,
/// `scripts`, `cinematics` and `sky` (or `scripts:<map>` and so on), a
/// link page (`session`, `rendering`, `objects`, `devices`, `vr`, `films`,
/// `history`, `strings`, `fonts`, `controls`), a single-instance tab open with
/// nothing in it (`ui`, `hud`, `playlists`, `rules`, `skulls`,
/// `campaigns`, `game-content`), an open tab's key or id, a tool
/// document's id that opens it, or an item's id (`film:<path>`,
/// `shot:<path>`, `forge:<map>:<file>`, `tag:<group>:<path>`, a package,
/// an item, a voice). There is one of each page: a page
/// already open comes forward. Any other key is refused with the reason.
fn open_page(app: &mut App, p: &P, page: &str, discard: bool) -> Reply {
    if p.has("asset") || p.has("tag") || p.has("map") {
        return Err(err(code::INVALID_PARAMS, "shell.open takes page alone"));
    }
    app.sync_tabs();
    // An open tab's API id (`doc.*`'s id, `map`) names its page too.
    let key = match app.find_doc(page) {
        Some(doc) if !app.is_page_key(page) => app.doc_key(doc),
        _ => page.to_owned(),
    };
    // The Playlists tool is a Live admin's.
    if key == "playlists" && app.playlists_refusal().is_some() {
        return Err(super::playlists::not_admin(m::SHELL_OPEN));
    }
    if !app.is_page_key(&key) {
        let strip: Vec<String> = app.strip_pages().into_iter().map(|p| app.page_key(p)).collect();
        return Err(err(
            code::INVALID_PARAMS,
            format!("no page is {page:?} (the strip has: {})", strip.join(", ")),
        ));
    }
    let log = run(app, Action::OpenPage(key.clone()), discard)?;
    app.sync_tabs();
    app.sync_pages();
    let view = app.frame_view();
    let home = view["front"] == HOME;
    // The tab the page in front is, if it is one (World and the level's
    // pages are the map's).
    let front = match app.front_page() {
        Page::Doc(doc) => Some(doc),
        Page::World | Page::Scripts | Page::Cinematics | Page::Sky => Some(Doc::Map),
        _ => None,
    };
    let tab = front
        .and_then(|doc| app.tabs().iter().find(|t| t.doc == doc))
        .map_or(Value::Null, |t| app.tab_json(t));
    Ok(json!({
        "page": view["front"].clone(),
        "front": front.map(|d| app.doc_id(d)),
        "home": home,
        "tab": tab,
        "library": super::chain::library_json(app),
        "frame": view,
        "log": log,
    }))
}

/// `shell.dialogs`: every dialog and whether it is open, with the question
/// about unsaved changes while one waits.
pub fn dialogs(app: &App) -> Reply {
    Ok(json!({"dialogs": app.dialog_list()}))
}

/// `shell.dialog`: opens (`open` true, the default) or closes a dialog, as
/// its menu item and its Cancel do. `fields` presets the New dialog.
pub fn dialog(app: &mut App, window: bool, p: &P) -> Reply {
    use crate::app::dialogs::DialogError;
    let id = p.str("id")?;
    let open = if p.has("open") { p.bool("open")? } else { true };
    let fields = p.get("fields").cloned().unwrap_or(Value::Null);
    let id = app.dialog_set(id, open, &fields, window).map_err(|e| match e {
        DialogError::Unknown(why) | DialogError::Invalid(why) => err(code::INVALID_PARAMS, why),
        DialogError::Refused(why) => err(code::REFUSED, why),
    })?;
    Ok(json!({"id": id, "open": app.dialog_open(id), "queued": id}))
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::SHELL_PANEL => {
            let id = p.str("panel")?;
            // A size of null is asked for too: the usual one.
            if p.has("pinned") || p.0.get("size").is_some() {
                return super::layout::edit_pane(app, id, p);
            }
            if let Some(query) = p.opt_str("query")? {
                if id != "console" || query.len() > 4096 || query.chars().any(char::is_control) {
                    return Err(err(code::INVALID_PARAMS, "query takes one line of at most 4096 bytes for the console panel"));
                }
                app.dialogs.game_query = Some(query.to_owned());
            }
            let id = if id == "log" { "console" } else { id };
            if p.has("connections") || p.has("conversation") {
                if id != "assistant" {
                    return Err(err(code::INVALID_PARAMS, "Only the Assistant has connections and conversations"));
                }
                let connections = p.bool("connections")?;
                if let Some(conversation) = p.opt_str("conversation")? {
                    if connections {
                        return Err(err(code::INVALID_PARAMS, "Choose either Connections or a conversation"));
                    }
                    app.assistant_open();
                    if app.assistant.get(conversation).is_none() {
                        return Err(err(code::INVALID_PARAMS, "Choose a conversation from assistant.list once it has loaded"));
                    }
                    // Settle the current package before picking a conversation
                    // from a different one, as the list does when drawn.
                    app.assistant_follow();
                    app.assistant_show(conversation);
                }
                app.assistant.connect = connections;
            }
            // The Library is a pane: it shows and takes the search, and the
            // page in front stays. The scenario names set its scope too.
            if matches!(id, "library" | "tags-home" | "repository" | "browser" | "scenario-tags" | "map-tags") {
                let scenario = matches!(id, "scenario-tags" | "map-tags");
                app.sync_tabs();
                if scenario && !app.session.is_open() {
                    return Err(err(code::REFUSED, "Open a level first: the level tags belong to it"));
                }
                let scope = if scenario { crate::app::frame::LibraryScope::Scenario } else { crate::app::frame::LibraryScope::Everything };
                app.show_library(Some(scope));
                return Ok(json!({"panel": "library", "scope": app.scope().id(), "library": super::chain::library_json(app)}));
            }
            let panel = crate::app::commands::panels::PANELS.iter().find(|panel| panel.id == id)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("unknown ick panel {id:?}")))?;
            app.sync_tabs();
            if panel.playlists() && app.playlists_refusal().is_some() {
                return Err(super::playlists::not_admin(m::SHELL_PANEL));
            }
            if !panel.available(app) {
                let why = if panel.level_tab().is_some() {
                    format!("Open a level first: the {} belongs to it", panel.label.to_lowercase())
                } else {
                    format!("The {} shows an open document of its kind: open one first", panel.label.to_lowercase())
                };
                return Err(err(code::REFUSED, why));
            }
            panel.open(app);
            Ok(json!({"panel": id, "scope": app.scope().id()}))
        }
        m::SHELL_TABS => Ok(tabs(app)),
        m::SHELL_FRONT => front(app, p),
        m::SHELL_STATE => {
            app.sync_tabs();
            Ok(app.panel_states())
        }
        m::SHELL_OPEN => open(app, p),
        m::SHELL_FOCUS => {
            let at = p.opt_usize("at")?;
            app.sync_tabs();
            // A page that is no document (History, World) by its key of the
            // strip, as a press or a drag of its tab.
            if let Some(key) = tab_param(p)?
                && let Some(page) = app.strip_pages().into_iter().find(|&page| !matches!(page, Page::Doc(_)) && app.page_key(page) == key)
            {
                app.open_page(key).map_err(|why| err(code::REFUSED, why))?;
                if let Some(slot) = at {
                    app.move_tab(page, slot);
                }
                let view = app.frame_view();
                return Ok(json!({"tab": Value::Null, "front": view["front"], "frame": view, "log": []}));
            }
            let doc = doc_param(app, p)?;
            let log = run(app, Action::FocusDoc(doc), false)?;
            if let Some(slot) = at {
                app.move_tab(Page::Doc(doc), slot);
            }
            answer(app, doc, log)
        }
        m::SHELL_SPLIT => {
            if p.bool("end")? {
                app.split_end();
            } else {
                let key = p.opt_str("page")?.ok_or_else(|| err(code::INVALID_PARAMS, "page is required: a key of shell.tabs frame.strip (or end)"))?;
                let word = p.opt_str("side")?.unwrap_or("right");
                let side = Side::ALL.into_iter().find(|s| s.id() == word);
                let side = side.ok_or_else(|| err(code::INVALID_PARAMS, format!("no side {word:?}: left, right, top or foot")))?;
                app.sync_tabs();
                let page = app.strip_pages().into_iter().find(|&page| app.page_key(page) == key);
                let page = page.ok_or_else(|| err(code::INVALID_PARAMS, format!("no tab {key:?} is open: shell.tabs lists them under frame.strip")))?;
                app.split_beside(page, side).map_err(|why| err(code::REFUSED, why))?;
            }
            let frame = app.frame_view();
            Ok(json!({ "split": frame["split"], "front": frame["front"] }))
        }
        m::SHELL_CLOSE => {
            // World is pinned: closing the scenario is `map`'s.
            if tab_param(p)? == Some(WORLD) {
                return Err(err(
                    code::REFUSED,
                    "World is pinned and never closes: close the level with shell.close {\"doc\": \"map\"}",
                ));
            }
            // The level's scripts, cinematics or sky leave the strip.
            if let Some((page, map)) = tab_param(p)?.or(p.opt_str("page")?).and_then(crate::app::shell::level_page) {
                if map.is_some_and(|map| app.loaded_map() != Some(map)) {
                    return Err(err(code::REFUSED, "that level is not open"));
                }
                app.close_level_page(page);
                let view = app.frame_view();
                return Ok(json!({
                    "closed": !app.strip_pages().contains(&page),
                    "page": view["front"].clone(),
                    "frame": view,
                    "log": [],
                }));
            }
            // A link page leaves the strip, as its Close page does; the
            // page under it shows again.
            if let Some(page) = tab_param(p)?.or(p.opt_str("page")?).and_then(LinkPage::from_key) {
                app.close_link_page(page);
                app.sync_tabs();
                let view = app.frame_view();
                return Ok(json!({
                    "closed": !app.strip_pages().contains(&Page::Link(page)),
                    "page": view["front"].clone(),
                    "frame": view,
                    "log": [],
                }));
            }
            let doc = doc_param(app, p)?;
            let log = run(app, Action::CloseDoc(doc), p.bool("discard")?)?;
            app.sync_tabs();
            Ok(json!({
                "closed": !app.tabs().iter().any(|t| t.doc == doc),
                "front": app.front_doc().map(|d| app.doc_id(d)),
                "log": log,
            }))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}
