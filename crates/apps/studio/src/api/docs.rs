//! `source.*` and `doc.*`: what is open, opening, saving, the diff a save
//! would write, undo and redo, for every tool's document.

use std::path::{Path, PathBuf};

use agent_proto::RpcError;
use editor_core::map_groups::MapGroup;
use scenario_edit::layout;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::params::block_name;
use super::scenario::refused;
use super::{P, Reply, err};
use crate::App;
use crate::app::map_cards::MapEntry;
use crate::app::pending_edits::leaves_map;
use crate::app::edit_owner::EditOwner;
use crate::app::shell::Page;
use crate::app::step_names::LISTED;
use crate::app::textures::on_the_model;
use crate::app::{Action, Doc, SaveTarget, ToolKind};

/// A `doc` param as a tool (default: the tool shown).
pub fn doc_kind(app: &App, p: &P) -> Result<ToolKind, RpcError> {
    match p.opt_str("doc")? {
        None => Ok(app.tool),
        Some(d) => parse_doc(d),
    }
}

pub fn parse_doc(d: &str) -> Result<ToolKind, RpcError> {
    Ok(match d {
        "map" | "scenario" => ToolKind::Scenario,
        "playlists" | "playlist" | "hopper" => ToolKind::Playlists,
        "ui" | "ui-screens" => ToolKind::UiScreens,
        "tags" => ToolKind::Tags,
        "hud" => ToolKind::Hud,
        "scripts" => ToolKind::Scripts,
        "bitmaps" | "textures" => ToolKind::Textures,
        "package" => ToolKind::Package,
        other => {
            return Err(err(
                code::INVALID_PARAMS,
                format!("no document {other:?} (map, tags, scripts, bitmaps, playlists, ui, hud, package)"),
            ));
        }
    })
}

pub fn doc_name(t: ToolKind) -> &'static str {
    match t {
        ToolKind::Scenario => "map",
        ToolKind::Playlists => "playlists",
        ToolKind::UiScreens => "ui",
        ToolKind::Tags => "tags",
        ToolKind::Hud => "hud",
        ToolKind::Scripts => "scripts",
        ToolKind::Textures => "bitmaps",
        ToolKind::Package => "package",
    }
}

/// The `doc` of `doc.undo` and `doc.redo` that is the models' own steps, as
/// their page takes them. It is no document: it has nothing to save.
const MODEL: &str = "model";

/// What one step of the models did.
fn step_model(app: &mut App, undo: bool) -> Reply {
    let before = app.model_can();
    let log = run(app, Action::StepModel { undo }, false)?;
    let (u, r) = app.model_can();
    Ok(json!({ "done": if undo { before.0 } else { before.1 }, "can_undo": u, "can_redo": r, "log": log }))
}

/// The history of the strings, whatever is in front.
const STRINGS: &str = "strings";

/// Undo or redo of the strings: a step puts drafts back, which
/// `strings.draft.save` writes.
fn step_strings(app: &mut App, undo: bool) -> Value {
    let did = app.string_drafts.step(undo);
    app.strings_draft_changed();
    let (u, r) = app.string_drafts.can_step();
    let log: Vec<String> = did.iter().map(|name| format!("{}: {name}", if undo { "Undid" } else { "Redid" })).collect();
    json!({ "done": did.is_some(), "can_undo": u, "can_redo": r, "log": log })
}

/// A picture's step that only the model's page takes says which call does.
fn or_on_the_model(mut e: RpcError, undo: bool) -> RpcError {
    if e.message.contains(on_the_model(undo)) {
        e.code = code::REFUSED;
        e.message += &format!(": doc.{} {{\"doc\":\"{MODEL}\"}}", if undo { "undo" } else { "redo" });
    }
    e
}

fn is_open(app: &App, t: ToolKind) -> bool {
    match t {
        ToolKind::Scenario => app.session.is_open(),
        ToolKind::Playlists => app.hoppers.is_open(),
        ToolKind::UiScreens => app.ui_screens.pick.is_some(),
        // A browsed map's tags are open with no map open too.
        ToolKind::Tags => app.session.is_open() || app.browsing().is_some(),
        ToolKind::Hud => app.hud.session.is_some(),
        ToolKind::Scripts => app.scripts_loaded().is_ok(),
        ToolKind::Textures => app.session.is_open(),
        ToolKind::Package => app.package_document.id().is_some(),
    }
}

fn can(app: &App, t: ToolKind) -> (bool, bool) {
    app.edit_can(EditOwner::Tool(t))
}

fn name_of(app: &App, t: ToolKind) -> Option<String> {
    match t {
        ToolKind::Scenario => app.loaded_map().map(str::to_owned),
        ToolKind::Playlists => app.hoppers.is_open().then(|| {
            app.hoppers
                .path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "untitled playlists".into())
        }),
        ToolKind::UiScreens => app.ui_screens.pick.as_ref().map(|p| format!("{p:?}")),
        ToolKind::Tags => app.loaded_map().map(str::to_owned),
        ToolKind::Hud => app.hud.session.as_ref().map(|s| match s.hud() {
            Some(h) => format!("{} / {}", s.name, h.name),
            None => s.name.clone(),
        }),
        ToolKind::Scripts => app.scripts_loaded().ok().map(|l| l.map.clone()),
        ToolKind::Textures => app.loaded_map().map(str::to_owned),
        ToolKind::Package => app.package_document.name().map(str::to_owned),
    }
}

/// `doc.list`: each tool's document, then each tag tab's.
pub fn list(app: &App) -> Value {
    let tags = app.tabs().iter().filter_map(|tab| match tab.doc {
        Doc::Tag(_) => {
            let (u, r) = app.doc_can(tab.doc);
            Some(json!({
                "doc": app.doc_id(tab.doc),
                "open": true,
                "name": app.doc_title(tab.doc),
                "dirty": app.doc_dirty(tab.doc),
                "can_undo": u,
                "can_redo": r,
                "shown": app.front_doc() == Some(tab.doc) && app.tool == app.doc_tool(tab.doc),
            }))
        }
        _ => None,
    });
    Value::Array(
        ToolKind::ALL
            .into_iter()
            .chain(app.package_document.id().map(|_| ToolKind::Package))
            .map(|t| {
                let (u, r) = can(app, t);
                let mut v = json!({
                    "doc": doc_name(t),
                    "open": is_open(app, t),
                    "name": name_of(app, t),
                    "dirty": app.tool_dirty(t),
                    "can_undo": u,
                    "can_redo": r,
                    "shown": app.tool == t,
                });
                let path = match t {
                    ToolKind::Scenario => app.saved_path().map(Path::to_path_buf),
                    ToolKind::Playlists => app.hoppers.path().map(Path::to_path_buf),
                    ToolKind::Hud => app.hud.session.as_ref().and_then(|s| s.saved_path.clone()),
                    _ => None,
                };
                if let Some(p) = path {
                    v["path"] = json!(p.display().to_string());
                }
                v
            })
            .chain(tags)
            .collect(),
    )
}

/// A `doc` param naming an open tag tab (`group:path` or `0x...`).
fn tag_tab(app: &mut App, p: &P) -> Result<Option<Doc>, RpcError> {
    let Some(id) = p.opt_str("doc")? else {
        return Ok(None);
    };
    if parse_doc(id).is_ok() {
        return Ok(None);
    }
    app.sync_tabs();
    Ok(app.find_doc(id).filter(|d| matches!(d, Doc::Tag(_))))
}

fn run(app: &mut App, a: Action, discard: bool) -> Result<Vec<String>, RpcError> {
    app.perform(a, discard).map_err(refused)
}

/// Refuses an output path inside a Git checkout: what is drawn or patched
/// from the user's disc stays out of repositories.
pub fn outside_git(path: &Path) -> Result<(), RpcError> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
    let dir = dir.unwrap_or(Path::new("."));
    if let Some(repo) = crate::app::ui_screens::git_checkout(dir) {
        return Err(err(
            code::REFUSED,
            format!(
                "{} is inside the Git checkout {}: maps and renders from your disc stay out of repositories; pick a path outside it",
                path.display(),
                repo.display()
            ),
        ));
    }
    Ok(())
}

fn source_entries(entries: Vec<MapEntry<'_>>) -> Vec<Value> {
    entries
        .into_iter()
        .map(|entry| {
            json!({ "map": entry.stem, "label": entry.label, "group": entry.group.key() })
        })
        .collect()
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::SOURCE_OPEN => {
            let path = PathBuf::from(p.str("path")?);
            if !path.exists() {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("{}: no such file or folder", path.display()),
                ));
            }
            let log = run(app, Action::OpenSource(path), p.bool("discard")?)?;
            Ok(json!({ "maps": app.maps(), "loaded": app.loaded_map(), "log": log }))
        }
        m::SOURCE_MAPS => {
            app.poll_cards();
            app.poll_content();
            let found = app.levels_json();
            Ok(json!({
                "level_sources": found["sources"],
                "levels": found["levels"],
                "levels_scanning": app.content().is_none() && app.content_folder().is_some(),
                "source": app.source().map(|s| s.path().display().to_string()),
                "maps": app.maps(),
                "map_entries": source_entries(app.halo2_map_entries()),
                "halo1_maps": source_entries(app.halo1_map_entries()),
                "loaded": app.loaded_map(),
                "map_pack": app.map_pack_entries().into_iter().map(|m| json!({
                    "map": m.map, "label": m.name, "group": MapGroup::MapPack.key(),
                })).collect::<Vec<_>>(),
                "packages": app.packages().iter().map(|e| json!({
                    "key": e.key(), "label": e.label(), "map": e.map, "group": e.map_group().key(),
                })).collect::<Vec<_>>(),
            }))
        }
        m::DOC_LIST => Ok(list(app)),
        m::DOC_OPEN => open(app, p),
        m::DOC_SAVE => match p.opt_str("doc")? {
            Some("rules") => super::game_script::save_item(app, p),
            None if app.front_doc() == Some(Doc::Rules) => super::game_script::save_item(app, p),
            named => match front_save(app).filter(|_| named.is_none()) {
                Some((doc, action)) => save_front(app, doc, action),
                None => save(app, map_for_tags(doc_kind(app, p)?), p.bool("replace_map_variants")?),
            },
        },
        m::DOC_SAVE_AS => {
            let t = map_for_tags(doc_kind(app, p)?);
            save_as(app, t, PathBuf::from(p.str("path")?), p.bool("replace_map_variants")?)
        }
        m::DOC_DIFF => diff(app, map_for_tags(doc_kind(app, p)?)),
        m::DOC_UNDO | m::DOC_REDO => {
            let undo = method == m::DOC_UNDO;
            if p.opt_str("doc")? == Some(MODEL) {
                return step_model(app, undo);
            }
            if p.opt_str("doc")? == Some(STRINGS) {
                return Ok(step_strings(app, undo));
            }
            if let Some(doc) = tag_tab(app, p)? {
                let before = app.doc_can(doc);
                let action = if undo {
                    Action::UndoDoc(doc)
                } else {
                    Action::RedoDoc(doc)
                };
                let log = app.perform(action, false).map_err(|r| match r {
                    crate::app::Refused::Failed(e) => or_on_the_model(err(code::REFUSED, e), undo),
                    other => refused(other),
                })?;
                let done = if undo { before.0 } else { before.1 };
                let (u, r) = app.doc_can(doc);
                return Ok(json!({ "done": done, "can_undo": u, "can_redo": r, "log": log }));
            }
            let t = doc_kind(app, p)?;
            // With no `doc`, the one owner of the front edit answers, as the
            // menu and the key do (`app::edit_owner`); a named `doc` is that tool.
            let front = p.opt_str("doc")?.is_none();
            let now = |app: &App| if front { (app.can_undo(), app.can_redo()) } else { can(app, t) };
            let before = now(app);
            let many = p.opt_usize("steps")?.filter(|_| front).map(|count| Action::Steps { undo, count: count.max(1) });
            let action = many.unwrap_or(match (front, undo) {
                (true, true) => Action::Undo,
                (true, false) => Action::Redo,
                (false, true) => Action::UndoIn(t),
                (false, false) => Action::RedoIn(t),
            });
            let log = run(app, action, false).map_err(|e| or_on_the_model(e, undo))?;
            let done = if undo { before.0 } else { before.1 };
            let (u, r) = now(app);
            let mut said = json!({ "done": done, "can_undo": u, "can_redo": r, "log": log });
            if front {
                said["undo"] = json!(app.edit_steps(true, LISTED));
                said["redo"] = json!(app.edit_steps(false, LISTED));
            }
            Ok(said)
        }
        m::DOC_CLOSE => {
            if let Some(doc) = tag_tab(app, p)? {
                run(app, Action::CloseDoc(doc), false)?;
                return Ok(json!({ "closed": true }));
            }
            // As `doc.save` takes it: the script in front has a tab and no tool.
            if p.str("doc")? == "rules" {
                run(app, Action::CloseDoc(Doc::Rules), p.bool("discard")?)?;
                return Ok(json!({ "closed": true }));
            }
            let t = parse_doc(p.str("doc")?)?;
            if t == ToolKind::Package {
                run(app, Action::CloseDoc(Doc::Package), false)?;
                return Ok(json!({ "closed": true }));
            }
            if app.tool_dirty(t) && !p.bool("discard")? {
                return Err(err(
                    code::UNSAVED,
                    format!(
                        "{} has unsaved edits: save them, or pass \"discard\": true",
                        doc_name(t)
                    ),
                ));
            }
            // As a person's Close: with the level go the tabs of its tags, and
            // the page they were on.
            if t == ToolKind::Scenario && app.session.is_open() {
                app.sync_tabs();
                run(app, Action::CloseDoc(Doc::Map), p.bool("discard")?)?;
                return Ok(json!({ "closed": true }));
            }
            // Drafts left of a level that is closed already go with "discard".
            if t == ToolKind::Scenario && p.bool("discard")? {
                app.pending_beyond_tools(&Action::CloseDoc(Doc::Map), true);
            }
            app.close_tool(t);
            app.sync_tabs();
            Ok(json!({ "closed": true }))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// [`run`] for an action that opens a level. The level that is open already
/// stays open as it is, so one told to drop its edits is closed first.
fn open_level(app: &mut App, a: Action, discard: bool) -> Result<Vec<String>, RpcError> {
    let edited = [ToolKind::Scenario, ToolKind::Tags].into_iter().any(|t| app.tool_dirty(t));
    if discard && edited && !leaves_map(app, &a) {
        run(app, Action::CloseDoc(Doc::Map), true)?;
    }
    run(app, a, discard)
}

fn open(app: &mut App, p: &P) -> Reply {
    let discard = p.bool("discard")?;
    let given: Vec<&str> = ["map", "path", "package", "playlists", "level"]
        .into_iter()
        .filter(|k| p.has(k))
        .collect();
    let [what] = given[..] else {
        return Err(err(
            code::INVALID_PARAMS,
            "doc.open takes one of map, path, package, playlists, level",
        ));
    };
    let (doc, log) = match what {
        "map" => {
            let name = p.str("map")?;
            if !app.maps().iter().any(|m| m == name) {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("the source has no map {name:?} (source.maps lists them)"),
                ));
            }
            (
                ToolKind::Scenario,
                open_level(app, Action::SelectMap(name.to_owned()), discard)?,
            )
        }
        "level" => {
            let open = store_level(app, p.str("level")?)?;
            (ToolKind::Scenario, run(app, open, discard)?)
        }
        "path" => {
            let path = PathBuf::from(p.str("path")?);
            (
                ToolKind::Scenario,
                run(app, Action::OpenSource(path), discard)?,
            )
        }
        "package" => {
            let key = p.str("package")?;
            (
                ToolKind::Scenario,
                open_level(app, Action::OpenPackageEntry(key.to_owned()), discard)?,
            )
        }
        "playlists" => {
            // The Playlists tool is a Live admin's.
            if app.playlists_refusal().is_some() {
                return Err(super::playlists::not_admin(m::DOC_OPEN));
            }
            let action = match p.str("playlists")? {
                "default" => Action::NewDefaultHopper,
                "blank" => Action::NewHopper,
                path => Action::OpenHopper(PathBuf::from(path)),
            };
            (ToolKind::Playlists, run(app, action, discard)?)
        }
        _ => unreachable!(),
    };
    if !is_open(app, doc) {
        return Err(err(
            code::FAILED,
            format!("{} did not open: {}", doc_name(doc), log.join("; ")),
        ));
    }
    let out = json!({ "doc": doc_name(doc), "name": name_of(app, doc), "log": log });
    Ok(out)
}

/// A `level` param, `<game>:<stem>` (`halo3:guardian`, `halo1:a10`), as
/// the tag store level the game plays, opened as the Open level picker's
/// Halo 3 cards open theirs (`app::store_levels`). Only a missing import needs the source.
fn store_level(app: &mut App, level: &str) -> Result<Action, RpcError> {
    use h1_store::key::Game;
    let bad = || err(code::INVALID_PARAMS, format!("level {level:?} is <game>:<map>, such as halo3:guardian or halo1:a10"));
    let (game, stem) = level.split_once(':').ok_or_else(bad)?;
    let (store, kinds): (Game, &[cmd_import::Kind]) = match game {
        "halo1" => (Game::Halo1, &[cmd_import::Kind::Halo1Xbox, cmd_import::Kind::Halo1Ce]),
        "halo3" => (Game::Halo3, &[cmd_import::Kind::Halo3Xbox]),
        _ => return Err(bad()),
    };
    if app.store_holds(store, stem) {
        return Ok(Action::OpenStoreLevel { game: store, map: stem.to_owned() });
    }
    app.poll_content();
    app.content()
        .and_then(|f| f.scan.sources.iter().find(|s| kinds.contains(&s.kind)))
        .ok_or_else(|| err(code::REFUSED, format!("no {game} source in the content folder (content.sources lists them)")))?;
    Ok(Action::OpenStoreLevel { game: store, map: stem.to_owned() })
}

/// The Scripts tool writes nothing (docs/apps/studio/rich-editors.md, slice H3).
const SCRIPTS_READ_ONLY: &str = "the Scripts tool is read only: it saves nothing";

/// Tag edits save and diff with the map: the session writes them.
fn map_for_tags(t: ToolKind) -> ToolKind {
    match t {
        ToolKind::Tags => ToolKind::Scenario,
        t => t,
    }
}

fn need_open(app: &App, t: ToolKind) -> Result<(), RpcError> {
    if is_open(app, t) {
        Ok(())
    } else {
        Err(err(
            code::NO_DOCUMENT,
            format!("no {} is open", doc_name(t)),
        ))
    }
}

/// Refuses a playlist save at `path` that would replace map variants which
/// were not read (`app::playlist_table`), naming them.
fn keeps_map_variants(app: &App, path: &Path) -> Result<(), RpcError> {
    let Some(why) = app.playlist_table_over(path) else { return Ok(()) };
    let mut e = err(code::REFUSED, format!("{why}. Pass \"replace_map_variants\": true to save over them"));
    e.data = Some(json!({"why": "map_variants_mismatch", "path": path.display().to_string()}));
    Err(e)
}

/// The document in front and what Save does on it in the window, when that
/// is a save of its own: an asset, a material, a voice. None for the level,
/// its tags and what a tool holds, which [`save`] writes.
pub(super) fn front_save(app: &App) -> Option<(Doc, Result<Action, &'static str>)> {
    let Page::Doc(doc) = app.front_page() else { return None };
    let action = app.save_action();
    let of_a_tool = match &action {
        Ok(action) => matches!(action, Action::Save | Action::SaveHopper),
        Err(_) => matches!(doc, Doc::Map | Doc::Playlists | Doc::Ui | Doc::Hud | Doc::Package | Doc::Tag(_)),
    };
    (!of_a_tool && doc != Doc::Rules).then_some((doc, action))
}

fn save_front(app: &mut App, doc: Doc, action: Result<Action, &'static str>) -> Reply {
    let action = action.map_err(|why| err(code::REFUSED, format!("{why}. To save the level, pass \"doc\": \"map\"")))?;
    let log = run(app, action, false)?;
    Ok(json!({ "saved": true, "doc": app.doc_id(doc), "log": log }))
}

/// `replace`: a playlist save may replace map variants that were not read.
fn save(app: &mut App, t: ToolKind, replace: bool) -> Reply {
    need_open(app, t)?;
    match t {
        // A browsed map's edits with no map open: Save files them alone,
        // as patches over that map in the edit target.
        ToolKind::Tags if !app.session.is_open() => {
            let target = app.patch_package(None);
            let log = run(app, Action::Save, false)?;
            Ok(json!({ "saved": true, "edit_target": target, "package": target, "log": log }))
        }
        // The bitmaps are the map's: its save encodes the edited images
        // and writes them with the rest (`App::push_bitmap_changes`).
        ToolKind::Scenario | ToolKind::Tags | ToolKind::Textures => {
            let target = app.save_target();
            let log = run(app, Action::Save, false)?;
            match target {
                SaveTarget::File(path) => {
                    let bytes = std::fs::metadata(&path).map(|m| m.len()).ok();
                    Ok(json!({
                        "saved": true, "path": path.display().to_string(), "bytes": bytes, "log": log,
                    }))
                }
                SaveTarget::Package(dir) => Ok(json!({
                    "saved": true, "path": dir.display().to_string(), "log": log,
                })),
                SaveTarget::EditTarget(id) => {
                    use crate::app::modeling::UNVERIFIED_REFUSAL;
                    let mut said = json!({"saved": true, "edit_target": id, "package": id, "log": log});
                    // The rest was saved, and that waits for a person.
                    let waits = [
                        (app.bsp_save_refusal(), "the level geometry"),
                        (app.geometry_save_refusal(), "the models' geometry"),
                    ];
                    let not_saved: Vec<String> = waits
                        .into_iter()
                        .filter(|(why, _)| why.as_deref() == Some(UNVERIFIED_REFUSAL))
                        .map(|(_, what)| format!("{what} ({UNVERIFIED_REFUSAL})"))
                        .collect();
                    if !not_saved.is_empty() {
                        said["not_saved"] = json!(not_saved);
                    }
                    Ok(said)
                }
                SaveTarget::Nothing => Err(err(code::NO_DOCUMENT, "no map is open")),
            }
        }
        ToolKind::Playlists => {
            let target = super::packages::save_target(app, None)?;
            if !replace && let Some(path) = app.playlist_item_over(&target) {
                keeps_map_variants(app, &path)?;
            }
            let path = app.save_playlist_item(&target).map_err(super::packages::refuse)?;
            Ok(json!({"saved": true, "edit_target": target, "package": target, "path": path, "log": [format!("saved {}", path.display())]}))
        }
        ToolKind::UiScreens => Err(err(
            code::REFUSED,
            "UI screens have nothing to save: ui.render writes a PNG",
        )),
        ToolKind::Scripts => Err(err(code::REFUSED, SCRIPTS_READ_ONLY)),
        ToolKind::Package => Err(err(code::REFUSED, "package changes save immediately")),
        ToolKind::Hud => Err(err(
            code::REFUSED,
            "HUD edits are patches of the write target: they are written as they are made (patches.list); no bench writes a map",
        )),
    }
}

fn save_as(app: &mut App, t: ToolKind, path: PathBuf, replace: bool) -> Reply {
    need_open(app, t)?;
    let action = match t {
        ToolKind::Hud => {
            return Err(err(
                code::REFUSED,
                "HUD edits are patches of the write target, not a map: patches.list",
            ));
        }
        ToolKind::Scenario | ToolKind::Tags | ToolKind::Textures => {
            outside_git(&path)?;
            if let Some(src) = app.session.source()
                && same_file(&src.path, &path)
            {
                return Err(err(
                    code::REFUSED,
                    "that is the map's source: the editor never overwrites it",
                ));
            }
            Action::SaveMapAs(path.clone())
        }
        ToolKind::Playlists => {
            if !replace {
                keeps_map_variants(app, &path)?;
            }
            Action::ExportPlaylist(path.clone())
        }
        ToolKind::UiScreens => {
            return Err(err(
                code::REFUSED,
                "UI screens save nothing: ui.render writes a PNG",
            ));
        }
        ToolKind::Scripts => return Err(err(code::REFUSED, SCRIPTS_READ_ONLY)),
        ToolKind::Package => return Err(err(code::REFUSED, "use package.export")),
    };
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    let log = app.with_playlist_table_agreed(replace, |app| run(app, action, false))?;
    let bytes = std::fs::metadata(&path).map(|m| m.len()).ok();
    Ok(json!({ "saved": true, "path": path.display().to_string(), "bytes": bytes, "log": log }))
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn diff(app: &mut App, t: ToolKind) -> Reply {
    need_open(app, t)?;
    let dirty = app.tool_dirty(t);
    match t {
        ToolKind::Scenario | ToolKind::Tags => {
            let s = super::scenario::open(app)?;
            let changes = s.changes();
            let mut patches: Vec<Value> = changes
                .patches
                .iter()
                .map(|(address, bytes)| {
                    let mut v = json!({
                        "address": format!("{address:#010x}"),
                        "len": bytes.len(),
                        "bytes": hex(bytes),
                    });
                    if let Some(b) = s.blocks.iter().find(|b| {
                        let end = b.address as u64 + b.def.stride as u64 * b.capacity() as u64;
                        b.capacity() > 0
                            && (*address as u64) >= b.address as u64
                            && (*address as u64) < end
                    }) {
                        let rel = address - b.address;
                        let (index, off) = (rel / b.def.stride, rel % b.def.stride);
                        let end = off + bytes.len() as u32;
                        v["block"] = json!(block_name(b.def.kind));
                        v["index"] = json!(index);
                        v["fields"] = json!(
                            layout::block(b.def.kind)
                                .fields
                                .iter()
                                .filter(|f| f.offset < end && off < f.offset + f.ty.size())
                                .map(|f| f.name)
                                .collect::<Vec<_>>()
                        );
                    } else if let Some(b) = s
                        .blocks
                        .iter()
                        .find(|b| s.address + b.def.offset == *address)
                    {
                        v["block"] = json!(block_name(b.def.kind));
                        v["fields"] = json!(["count"]);
                    } else if let Some(t) = app.tags.tags().iter().find(|t| {
                        t.bsp.is_none()
                            && *address >= t.address
                            && (*address as u64) < t.address as u64 + t.size as u64
                    }) {
                        // A Tags tool edit.
                        v["tag"] = json!(format!("{}:{}", tags::defs::fourcc_text(t.group), t.name));
                        v["offset"] = json!(format!("{:#x}", address - t.address));
                    }
                    v
                })
                .collect();
            patches.extend(changes.bsp_patches.iter().map(|patch| {
                json!({
                    "address": format!("{:#010x}", patch.address),
                    "bsp_region_offset": patch.space.file_offset,
                    "len": patch.bytes.len(),
                    "bytes": hex(&patch.bytes),
                })
            }));
            let grown: Vec<Value> = changes
                .grown
                .iter()
                .map(|g| json!({"block": block_name(g.kind), "count": g.count, "bytes": g.bytes.len()}))
                .collect();
            Ok(json!({ "doc": "map", "dirty": dirty, "patches": patches, "grown": grown }))
        }
        ToolKind::Playlists => {
            let (Some(now), Some(was)) = (app.hoppers.hoppers(), app.hoppers.baseline()) else {
                return Err(err(code::NO_DOCUMENT, "no playlist file is open"));
            };
            let changed: Vec<Value> = now
                .iter()
                .zip(was)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(i, (a, b))| {
                    let mut what = Vec::new();
                    if a.title != b.title {
                        what.push("title");
                    }
                    if a.description != b.description {
                        what.push("description");
                    }
                    if a.records != b.records {
                        what.push("entries");
                    }
                    json!({ "playlist": i, "changed": what, "entries": a.records.len(), "was_entries": b.records.len() })
                })
                .collect();
            Ok(json!({ "doc": "playlists", "dirty": dirty, "changed": changed }))
        }
        ToolKind::UiScreens => Ok(json!({ "doc": "ui", "dirty": false })),
        ToolKind::Scripts => Ok(json!({ "doc": "scripts", "dirty": false })),
        ToolKind::Textures => Ok(super::bitmaps::diff(app)),
        ToolKind::Hud => super::hud::diff(app),
        ToolKind::Package => Ok(json!({ "doc": "package", "dirty": false })),
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
