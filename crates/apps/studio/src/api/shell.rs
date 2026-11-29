//! `shell.*`: the document tabs (docs/editor/studio-redesign.md, "The
//! shell"). Every call runs the window's own command
//! ([`Action::OpenDoc`], [`Action::FocusDoc`], [`Action::CloseDoc`]), so a
//! click on the tab strip and the call leave the same state. A tab's id
//! is what `doc.*` takes for it. `shell.open {asset, fields: true}` is the
//! Browser's **Open as fields** ([`Action::OpenFields`]). `shell.scope`
//! reads the scope shown and shows another, as the scope bar does
//! ([`App::set_scope`]). `shell.state` lists each panel the window draws
//! with its state ([`App::panel_states`]; docs/editor/studio-redesign.md,
//! "States").

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::scenario::refused;
use super::{P, Reply, err};
use crate::App;
use crate::app::shell::Scope;
use crate::app::{Action, Doc, Refused};

/// The tabs, in order, and the one in front.
pub fn tabs(app: &mut App) -> Value {
    app.sync_tabs();
    let front = app.front_doc().map(|d| app.doc_id(d));
    let tabs: Vec<Value> = app.tabs().iter().map(|t| app.tab_json(t)).collect();
    json!({
        "front": front,
        "tool": super::tool_name(app.tool),
        "scope": app.scope().id(),
        "tabs": tabs,
    })
}

/// One scope as `shell.scope` lists it: what it keeps and its tabs.
fn scope_json(app: &App, scope: Scope) -> Value {
    let kept = app.scope_state(scope);
    let tabs: Vec<String> = app.scope_tabs(scope).map(|t| app.doc_id(t.doc)).collect();
    json!({
        "id": scope.id(),
        "title": scope.title(),
        "shortcut": format!("Cmd+{}", scope.index() + 1),
        "shown": app.scope() == scope,
        "front": kept.front.filter(|&d| app.tabs().iter().any(|t| t.doc == d)).map(|d| app.doc_id(d)),
        "tool": kept.tool.map(super::tool_name),
        "tabs": tabs,
    })
}

/// `shell.scope`: the scope shown and what each scope keeps; with `scope`,
/// show that one first ([`App::set_scope`], the scope bar's own command).
fn scope(app: &mut App, p: &P) -> Reply {
    app.sync_tabs();
    if let Some(id) = p.opt_str("scope")? {
        let Some(scope) = Scope::parse(id) else {
            let known: Vec<&str> = Scope::ALL.into_iter().map(Scope::id).collect();
            return Err(err(
                code::INVALID_PARAMS,
                format!("no scope {id:?} (scopes: {})", known.join(", ")),
            ));
        };
        app.set_scope(scope);
    }
    // The breadcrumb as the bar draws it, with the edit target for the
    // project's name.
    let project = app.edit_target();
    let breadcrumb: Vec<String> = app
        .breadcrumb(project.as_deref())
        .into_iter()
        .map(|c| c.text)
        .collect();
    let scopes: Vec<Value> = Scope::ALL.into_iter().map(|s| scope_json(app, s)).collect();
    Ok(json!({
        "scope": app.scope().id(),
        "front": app.front_doc().map(|d| app.doc_id(d)),
        "tool": super::tool_name(app.tool),
        "breadcrumb": breadcrumb,
        "scopes": scopes,
    }))
}

/// The open tab a `doc` param names.
pub fn doc_param(app: &mut App, p: &P) -> Result<Doc, RpcError> {
    app.sync_tabs();
    let id = p.str("doc")?;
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

/// Runs a tab command; a failure is refused with the log's reason.
fn run(app: &mut App, action: Action, discard: bool) -> Result<Vec<String>, RpcError> {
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
    if let Some(asset) = p.opt_str("asset")? {
        if p.has("tag") {
            return Err(err(
                code::INVALID_PARAMS,
                "shell.open takes one of asset or tag",
            ));
        }
        let (asset, map) = (asset.to_owned(), map.map(str::to_owned));
        // `fields` is Open as fields: the field panel, whatever editor
        // the tag's group gets.
        let action = if p.bool("fields")? {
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
                "a browsed map's tags are read-only: shell.open {\"map\": ...} opens the map first",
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
    log.extend(run(app, Action::OpenDoc(doc), false)?);
    // The scenario tag opens as the map's own tab.
    let shown = app.front_doc().unwrap_or(doc);
    answer(app, shown, log)
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::SHELL_PANEL => {
            let id = p.str("panel")?;
            let panel = crate::app::commands::panels::PANELS.iter().find(|panel| panel.id == id)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("unknown Studio panel {id:?}")))?;
            app.sync_tabs();
            if !panel.available(app) {
                return Err(err(code::REFUSED, format!("{} needs an open document of its kind", panel.label)));
            }
            panel.open(app);
            Ok(json!({"panel": id, "scope": app.scope().id()}))
        }
        m::SHELL_TABS => Ok(tabs(app)),
        m::SHELL_SCOPE => scope(app, p),
        m::SHELL_STATE => {
            app.sync_tabs();
            Ok(app.panel_states())
        }
        m::SHELL_OPEN => open(app, p),
        m::SHELL_FOCUS => {
            let doc = doc_param(app, p)?;
            let log = run(app, Action::FocusDoc(doc), false)?;
            answer(app, doc, log)
        }
        m::SHELL_CLOSE => {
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
