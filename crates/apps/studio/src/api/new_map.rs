//! `map.new`: File > New scenario over the API (docs/apps/studio/agent-api/agent-api.md, "New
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
                "The data directory's Custom Maps: each map package under maps/ that ick made (File > New scenario, a block-out build, an opened package saved again; `[package] tool = \"studio\"` in its manifest.toml), which the game lists under Custom Maps in its Select Map. A paired game reads them again after each write (`maps.rescan`); its `maps.list` answers the same `map_id`s. A download or an import is not one (Mods)",
                r#"{}"#,
                r#"{"maps_dir":"string","maps":[{"dir":"string","name":"string","map":"string (the map name)","map_id":"string (maps.load's map_id)","derived":"boolean (a new map, not an edit of a disc map)"}]}"#,
                r#"{}"#,
            ),
            def(
                m::MAP_TEMPLATES,
                "The starters `map.new {template}` and File > New scenario take: each one's name, title, what it is, and what a map made from it holds for each kind: multiplayer (`spawns`, the `modes` it claims to start, flags and equipment spawners, the base tags it keeps beside them as `keep`, and `roles`, each ground role with the base shader it draws with) and campaign (the start, the squad and its firing positions). `volume` is the play volume in world units of a starter whose ground is laid live outside its built faces (`incursion`), null for the others. Every starter already holds its spawns, so a new map is playable at once: Play (F5, `game.play`). `map.new` answers `next`, the steps from there to a block-out",
                r#"{}"#,
                r#"{"templates":"[{name,title,description,volume:{min:[x,y,z],max:[x,y,z]}|null,multiplayer:{spawns,modes,flags,items,keep,roles},campaign:{start,squad,firing_positions}}]"}"#,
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
                "File > New scenario: builds a starter map called `name` (`kind` multiplayer, the default, or campaign) over the open Halo 2 source's tags and writes it as a derived package in the data directory (maps/<map name>/): the `template`'s level, brushes built as the structure BSP with its lightmap and sky (`courtyard`: floor, walls, a ramp, a platform and pillars, with cover as block-out crates; `empty`: a floor plate; `range`: a lit lane with a bench of every weapon, targets and cover, for `h2 vr --range`; `incursion`: a start pad alone in a play volume of 42 by 14 cells of 32 units for ground laid live with `world.patch.set`, Slayer only, with a Ghost, a Scorpion, the base sky and the ground shaders kept), its block-out document saved as sources/<map>/blockout.yaml, and the kind's spawns (multiplayer: 16 respawns over two teams, CTF, assault, oddball, hill and territory points, a weapon and a vehicle; campaign: a start and one squad with its firing positions), so the map is playable as built (`map.templates` lists the starters and what each holds). Waits for the build, then opens the new map; `holds` says what it has and `next` the steps to a block-out and a play-test. REFUSED when no source is open, the source lacks the base map, the name is not a map name, a build is running, or the package exists (`replace` overwrites it); FAILED when the build fails, naming why",
                r#"{"name":"string (the map's title; its map name is lowercase letters, digits and '_')","kind?":"multiplayer|campaign","template?":"courtyard|empty|range|incursion (default courtyard)","replace?":"boolean"}"#,
                r#"{"name":"string (the map name)","kind":"multiplayer|campaign","custom":"boolean (listed under the game's Custom Maps)","dir":"string (the package directory)","map_id":"string (maps.load's map_id)","scenario":"string","opened":"boolean","template":"string","holds":"{spawns,modes,flags,items,keep,roles}|{start,squad,firing_positions}","next":"[string]"}"#,
                r#"{"name":"Courtyard","kind":"multiplayer"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::MAP_NEW => Some(new_map(app, &P(params))),
            m::MAP_FORK => Some(fork_map(app, &P(params))),
            m::MAPS_CUSTOM => Some(Ok(custom_maps(&app.data_root()))),
            m::MAP_TEMPLATES => Some(templates()),
            _ => None,
        }
    }
}

/// What a map made from `t` holds of `kind`: the spawns and modes of a
/// multiplayer map, the start and squad of a campaign map.
pub(crate) fn holds(t: &starter_map::Template, kind: starter_map::Kind) -> Value {
    match kind {
        starter_map::Kind::Multiplayer => json!({
            "spawns": t.multiplayer.spawns.len(),
            "modes": t.multiplayer.modes.iter().map(|m| m.name()).collect::<Vec<_>>(),
            "flags": t.multiplayer.flags.len(),
            "items": t.multiplayer.items.len(),
            "keep": t.multiplayer.keep,
            "roles": t.multiplayer.roles,
        }),
        starter_map::Kind::Campaign => json!({
            "start": 1,
            "squad": t.campaign.ai.squad.count,
            "firing_positions": t.campaign.ai.zone.firing_positions.len(),
        }),
    }
}

/// What a map of `kind` from `t` holds, in one line, for the New map
/// dialog.
pub(crate) fn holds_line(t: &starter_map::Template, kind: starter_map::Kind) -> String {
    match kind {
        starter_map::Kind::Multiplayer => format!(
            "Holds {} spawns, {} flags, {} equipment spawners; starts {}",
            t.multiplayer.spawns.len(),
            t.multiplayer.flags.len(),
            t.multiplayer.items.len(),
            t.multiplayer.modes.iter().map(|m| m.name()).collect::<Vec<_>>().join(", ")
        ),
        starter_map::Kind::Campaign => format!(
            "Holds the player's start and a squad of {} with {} firing positions",
            t.campaign.ai.squad.count,
            t.campaign.ai.zone.firing_positions.len()
        ),
    }
}

/// `map.templates`: the starters, each with what its maps hold.
fn templates() -> Reply {
    let mut out = Vec::new();
    for (name, _) in starter_map::TEMPLATES {
        let t = starter_map::Template::named(name).map_err(|e| err(code::FAILED, e.to_string()))?;
        out.push(json!({
            "name": name,
            "title": t.title,
            "description": t.description,
            "volume": t.volume,
            "multiplayer": holds(&t, starter_map::Kind::Multiplayer),
            "campaign": holds(&t, starter_map::Kind::Campaign),
        }));
    }
    Ok(json!({"templates": out}))
}

/// The steps from a new map to a play-tested block-out
/// (.claude/skills/h2-blockout/SKILL.md).
fn next_steps(name: &str) -> Vec<String> {
    vec![
        format!("game.play: play {name} as built (F5); it has its spawns"),
        "blockout.add / blockout.set: shape the level, then blockout.build".into(),
        "plan.underlay + plan.sketch + plan.draft: start from a committed sketch instead".into(),
        "playtest.static {\"wait\":true}: every game type's readiness, and the problems to fix".into(),
        "view.snapshot / shell.capture: see it".into(),
    ]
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
    Ok(super::packages::named(fork, &package))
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
                "name": p.manifest.display_name(),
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
    // File > New scenario writes the user's own map: the game's Custom Maps.
    let custom = std::fs::read_to_string(w.dir.join(content::manifest::MANIFEST_FILE))
        .ok()
        .and_then(|t| content::Manifest::from_toml(&t).ok())
        .is_some_and(|m| m.package.studio_made());
    let template_name = p.opt_str("template")?.unwrap_or("courtyard");
    let holds = starter_map::Template::named(template_name)
        .map(|t| holds(&t, w.kind))
        .unwrap_or(Value::Null);
    Ok(json!({
        "template": template_name,
        "holds": holds,
        "next": next_steps(&w.name),
        "custom": custom,
        "name": w.name,
        "kind": w.kind.name(),
        "dir": dir,
        "map_id": w.map_id,
        "scenario": w.scenario,
        "opened": opened,
    }))
}
