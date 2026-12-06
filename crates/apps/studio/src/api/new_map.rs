//! `map.new`: File > New map over the API (docs/apps/studio/agent-api/agent-api.md, "New
//! maps"; docs/apps/studio/editor.md, "New maps"). The build is the window's
//! (`App::start_new_map`); the call waits for it and answers what it wrote,
//! with the new map open. `maps.custom` lists the maps Studio made, the
//! game's Custom Maps (docs/extensions/game/map-select.md).

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

pub struct NewMap;

impl Provider for NewMap {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::MAPS_CUSTOM,
                "The data directory's Custom Maps: each map package under maps/ that Studio made (File > New map, a block-out build, an opened package saved again; `[package] tool = \"studio\"` in its manifest.toml), which the game lists under Custom Maps in its Select Map. A paired game reads them again after each write (`maps.rescan`); its `maps.list` answers the same `map_id`s. A download or an import is not one (Mods)",
                r#"{}"#,
                r#"{"maps_dir":"string","maps":[{"dir":"string","name":"string","map":"string (the map name)","map_id":"string (maps.load's map_id)","derived":"boolean (a new map, not an edit of a disc map)"}]}"#,
                r#"{}"#,
            ),
            def(
                m::MAP_FORK,
                "Author a distinct Custom Maps project over an open source's retail map. Explicit package item indices transfer their map scope to the fork. Build with project.build using the returned project selector",
                r#"{"base":"string (retail map name)","name":"string (new map title)","package?":"string (local package, defaults to edit target)","items?":"[integer] (replace these items' scopes with the new map)"}"#,
                r#"{"base":"string","name":"string","package":"string","project":"string","source":"string","item":"integer","scoped":"[integer]"}"#,
                r#"{"base":"ascension","name":"Orphaned","package":"mine"}"#,
            ),
            def(
                m::MAP_NEW,
                "File > New map: builds a starter map called `name` (`kind` multiplayer, the default, or campaign) over the open Halo 2 source's tags and writes it as a derived package in the data directory (maps/<map name>/): the `template`'s level, brushes built as the structure BSP with its lightmap and sky (`courtyard`: floor, walls, a ramp, a platform and pillars, with cover as block-out crates; `empty`: a floor plate; `range`: a lit lane with a bench of every weapon, targets and cover, for `h2 vr --range`), its block-out document saved as sources/<map>/blockout.yaml, and the kind's spawns (multiplayer: 16 respawns over two teams, CTF, assault, oddball, hill and territory points, a weapon and a vehicle; campaign: a start and one squad with its firing positions). Waits for the build, then opens the new map. REFUSED when no source is open, the source lacks the base map, the name is not a map name, a build is running, or the package exists (`replace` overwrites it); FAILED when the build fails, naming why",
                r#"{"name":"string (the map's title; its map name is lowercase letters, digits and '_')","kind?":"multiplayer|campaign","template?":"courtyard|empty|range (default courtyard)","replace?":"boolean"}"#,
                r#"{"name":"string (the map name)","kind":"multiplayer|campaign","custom":"boolean (listed under the game's Custom Maps)","dir":"string (the package directory)","map_id":"string (maps.load's map_id)","scenario":"string","opened":"boolean"}"#,
                r#"{"name":"Courtyard","kind":"multiplayer"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::MAP_NEW => Some(new_map(app, &P(params))),
            m::MAP_FORK => Some(fork_map(app, &P(params))),
            m::MAPS_CUSTOM => Some(Ok(custom_maps(&app.data_root()))),
            _ => None,
        }
    }
}

fn fork_map(app: &App, p: &P) -> Reply {
    let base = p.str("base")?;
    let title = p.str("name")?.trim();
    let name = starter_map::template::map_name(title)
        .map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
    let maps = app.maps();
    let base = maps.iter().find(|map| map.eq_ignore_ascii_case(base))
        .ok_or_else(|| err(code::REFUSED, format!("the source has no retail map {base:?}")))?;
    if maps.iter().any(|map| map.eq_ignore_ascii_case(&name)) {
        return Err(err(code::REFUSED, format!("map {name:?} is a retail map")));
    }
    let package = super::assets::package_or_target(app, p)?;
    let items = p.get("items").map(|v| serde_json::from_value::<Vec<usize>>(v.clone()))
        .transpose().map_err(|e| err(code::INVALID_PARAMS, format!("items: {e}")))?
        .unwrap_or_default();
    let fork = crate::app::package_doc::fork_map(
        &app.project_roots(), &package, base, &name, title, &items,
    ).map_err(super::packages::refuse)?;
    app.packages_changed();
    Ok(fork)
}

/// The map packages under `<data_root>/maps` Studio made, by directory.
pub(crate) fn custom_maps(data_root: &std::path::Path) -> Value {
    let maps_dir = content::store::maps_dir(data_root);
    let lib = content::Library::open(&maps_dir);
    let maps: Vec<Value> = lib
        .packages()
        .iter()
        .filter(|p| p.manifest.package.studio_made())
        .map(|p| {
            json!({
                "dir": p.dir_name(),
                "name": p.manifest.package.name,
                "map": p.manifest.base.map,
                "map_id": p.id.to_string(),
                "derived": p.manifest.base.derived,
            })
        })
        .collect();
    json!({"maps_dir": maps_dir.display().to_string(), "maps": maps})
}

fn new_map(app: &mut App, p: &P) -> Reply {
    let title = p.str("name")?;
    let kind = match p.opt_str("kind")? {
        None => starter_map::Kind::Multiplayer,
        Some(k) => starter_map::Kind::parse(k).map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?,
    };
    let replace = p.bool("replace")?;
    let template = match p.opt_str("template")? {
        None => starter_map::Template::builtin(),
        Some(name) => starter_map::Template::named(name),
    }
    .map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
    app.start_new_map_with(title, kind, replace, template)
        .map_err(|e| err(code::REFUSED, e))?;
    app.wait_new_map();
    if let Some(e) = app.new_map_error() {
        let refused = e.contains("already exists") || e.contains("Git checkout");
        return Err(err(if refused { code::REFUSED } else { code::FAILED }, e.to_owned()));
    }
    let w = app
        .new_map_written()
        .ok_or_else(|| err(code::FAILED, "the build wrote nothing"))?
        .clone();
    let dir = w.dir.display().to_string();
    let opened = app.opened_package().is_some_and(|k| {
        w.dir
            .file_name()
            .is_some_and(|d| d.to_string_lossy() == k)
    });
    // File > New map writes the user's own map: the game's Custom Maps.
    let custom = std::fs::read_to_string(w.dir.join(content::manifest::MANIFEST_FILE))
        .ok()
        .and_then(|t| content::Manifest::from_toml(&t).ok())
        .is_some_and(|m| m.package.studio_made());
    Ok(json!({
        "custom": custom,
        "name": w.name,
        "kind": w.kind.name(),
        "dir": dir,
        "map_id": w.map_id,
        "scenario": w.scenario,
        "opened": opened,
    }))
}
