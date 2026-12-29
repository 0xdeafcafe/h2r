//! `map.new`: File > New over the API (docs/apps/studio/agent-api/agent-api.md, "New
//! maps"; docs/apps/studio/editor.md, "New maps"). The build is the window's
//! (`App::start_new_map_with`); the call waits for it and answers what it wrote,
//! with the new map open. `maps.custom` lists the maps Studio made, the
//! game's Custom Maps (docs/extensions/game/map-select.md).

use serde_json::{Value, json};
use starter_map::replaced;
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

pub struct NewMap;

impl Provider for NewMap {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::MAPS_CUSTOM,
                "The data directory's Custom Maps: each map package under maps/ that ick made (File > New, a block-out build, an opened package saved again; `[package] tool = \"studio\"` in its manifest.toml), which the game lists under Custom Maps in its Select Map. A paired game reads them again after each write (`maps.rescan`); its `maps.list` answers the same `map_id`s. A download or an import is not one (Mods)",
                r#"{}"#,
                r#"{"maps_dir":"string","maps":[{"dir":"string","name":"string","map":"string (the map name)","map_id":"string (maps.load's map_id)","derived":"boolean (a new map, not an edit of a disc map)"}]}"#,
                r#"{}"#,
            ),
            def(
                m::MAP_TEMPLATES,
                "The starters `map.new {template}` and File > New take: each one's name, title, what it is, and what a map made from it holds for each kind: multiplayer (`spawns`, the `modes` it claims to start, flags and equipment spawners, the base tags it keeps beside them as `keep`, and `roles`, each ground role with the base shader it draws with) and campaign (the start, the squad and its firing positions). `volume` is the play volume in world units of a starter whose ground is laid live outside its built faces (`incursion`), null for the others. Every starter already holds its spawns, so a new map is playable at once: Play (F5, `game.play`). `map.new` answers `next`, the steps from there to a block-out",
                r#"{}"#,
                r#"{"templates":"[{name,title,description,volume:{min:[x,y,z],max:[x,y,z]}|null,multiplayer:{spawns,modes,flags,items,keep,roles},campaign:{start,squad,firing_positions}}]"}"#,
                r#"{}"#,
            ),
            def(
                m::MAP_COMPOSE,
                "Build a named Custom Map from a disc or imported level in the tag store. Apply scenario edits before resolving references so placements can bring in other installed tags. Saves a new local package and its recipe, never replaces an existing map. With incursion_sources, check the intended uses against the Incursion asset catalogue. With check only, build without saving",
                r#"{"name":"string","level":"string (disc map name or qualified store level)","incursion_sources?":"{palette edit path: {map,role}}","sandbox?":"string (default native)","description?":"string","scenario":{"block?":"[block edit]","set?":"[field edit]"},"check?":"boolean"}"#,
                r#"{"name":"string","level":"string","sandbox":"string","tags":"integer","bytes":"integer","map_id":"string","dir":"string|null"}"#,
                r#"{"name":"Valley","level":"halo1/a30","scenario":{"set":[{"path":"scenery[0].placement.scale","value":1}]},"check":true}"#,
            ),
            def(
                m::MAP_FORK,
                "Author a distinct Custom Maps project over an open source's retail map. Explicit package item indices transfer their map scope to the fork. Build with project.build using the returned project selector",
                r#"{"base":"string (retail map name)","name":"string (new map title)","package?":"string (local package, defaults to edit target)","items?":"[integer] (replace these items' scopes with the new map)"}"#,
                r#"{"base":"string","name":"string","package":"string","project":"string","source":"string","item":"integer","scoped":"[integer]"}"#,
                r#"{"base":"ascension","name":"Orphaned","package":"mine"}"#,
            ),
            def(
                m::MAP_SHARE,
                "Make the shared copy of package `map` (default the open one), a map made by map.new, as it is saved. Its built bytes hold pictures and faces of the player's own disc and never leave the machine; the copy, under maps/live-<id>/, has beside them the recipe others build the same map from: the ground, the paint, the sky and the water, the structures by the recipe of their cut, the player's own mesh, and the placements. Nothing is sent: `h2 live maps publish DIR` sends the recipe and not the map. `left_out` is what the map has and the copy does not, one line each. The working map is left alone. A copy that was made before goes when this one has another id. Waits for the build, which starts from the template and so takes as long as a new map. NO_DOCUMENT when no package is open; REFUSED for a map map.new did not make, unsaved edits (doc.save first), ground or structures that are not built in yet (terrain.build, structure.place), a file off the disc among the player's own, no Halo 2 disc at hand, or a build that is running; FAILED when the build fails, naming why",
                r#"{"map?":"string (a package; default the open one)"}"#,
                r#"{"map":"string","dir":"string","map_id":"string","recipe":"string (its SHA-256)","bytes":"integer (the recipe's, which is what is sent)","left_out":"[string]"}"#,
                "{}",
            ),
            def(
                m::MAP_NEW,
                "File > New: builds a starter map called `name` (`kind` multiplayer, the default, or campaign) over the open Halo 2 source's tags and writes it as a derived package in the data directory (maps/<map name>/): the `template`'s level built as the structure BSP with its lightmap and sky (`ground`: a sheet of grass and hills, 128 units a side, under a clear day, of the ground the source's own levels have; `empty`: a floor plate; `courtyard`: floor, walls, a ramp, a platform and pillars, with cover as block-out crates; `range`: a lit lane with a bench of every weapon, targets and cover, for `h2 vr --range`; `incursion`: a start pad alone in a play volume of 42 by 30 cells of 32 units for ground laid live with `world.patch.set`, Slayer only, with a Ghost, a Scorpion, the base sky and the ground shaders kept), its block-out document saved as sources/<map>/blockout.yaml (and its ground and sky as terrain.json and sky.json), and the kind's spawns (multiplayer: 16 respawns over two teams, CTF, assault, oddball, hill and territory points, a weapon and a vehicle; campaign: a start and one squad with its firing positions), so the map is playable as built (`map.templates` lists the starters and what each holds). Waits for the build, then opens the new map. UNSAVED, naming them, with changes that are not saved, before anything is built: save them (doc.save), or pass `discard` to lose them once the new map is built; `holds` says what it has and `next` the steps to a block-out and a play-test. REFUSED when no source is open, the source lacks the base map, the name is not a map name, a build is running, the package exists and `replace` is not true, or with `replace` the open map is the one to go and has unsaved edits (doc.save first, or undo them). With `replace` the new map takes the place of the one of its name and has nothing of it: not its structures, buildings, ground, sky, water, mist, picture, baked light or labels, nor what the packages have for that map alone. All of that is kept aside: `replaced` is its number, and map.bring_back swaps it back, as does Undo it on its entry in History; FAILED when the build fails, naming why. With `bring` the level has the bases (the structures of the player's pack that are cut from the starter's source level, each copy of them), starts, goals, weapons and vehicles of that level, in the places they have there, on level ground of its own; its hills, scenery and sky stay behind, and Output lists what was brought and what was not. REFUSED, naming why, for a campaign, for a starter without ground, and when the pack has no structure from there",
                r#"{"name":"string (the map's title; its map name is lowercase letters, digits and '_')","kind?":"multiplayer|campaign","template?":"ground|empty|courtyard|range|incursion (default ground)","replace?":"boolean","bring?":"boolean (default false)","discard?":"boolean (default false: open the new map over changes that are not saved, which are lost)"}"#,
                r#"{"name":"string (the map name)","kind":"multiplayer|campaign","custom":"boolean (listed under the game's Custom Maps)","dir":"string (the package directory)","map_id":"string (maps.load's map_id)","scenario":"string","opened":"boolean","template":"string","holds":"{spawns,modes,flags,items,keep,roles}|{start,squad,firing_positions}|{placed,modes,notes} (with bring: counts by block, and what was brought and left out)","next":"[string]","replaced":"integer|null (the map it took the place of: map.bring_back)"}"#,
                r#"{"name":"Hills","kind":"multiplayer"}"#,
            ),
            def(
                m::MAP_REPLACED,
                "The maps that others took the place of (map.new and structure.import with `replace`), by the name they had: of `map`, or of every name. `id` is the number map.bring_back takes, the last one first; `holds` is what it has beside its level and what is placed in it. `same_level` is true for the level that is there now, as it was before its structure was replaced (structure.import with `map`). The last `kept` of a name are there, of each of the two",
                r#"{"map?":"string (a map name; default all)"}"#,
                r#"{"maps":"[{map,replaced:[{id,title,holds:[string],same_level:boolean}]}]","kept":"integer"}"#,
                "{}",
            ),
            def(
                m::MAP_BRING_BACK,
                "File > Bring back the replaced map: puts replaced map `id` (default the last) of the name `map` (default the open package) back as it was saved, with its baked light, its labels and what the packages had for it, and opens it. The map that has the name goes aside in turn, so calling it again swaps the two back: `replaced` is its number. A level that comes back with an earlier structure (`same_level`) leaves the labels and the packages as they are. It is an entry in History. `left` is what could not be put back in a package, one line each, because something else has its place by now; it stays in `folder`. NO_DOCUMENT when no package is open and no `map` given, or no such map was replaced; REFUSED while a map is built, shared or opened, or when the map that would go is open with unsaved edits; UNSAVED when another level is open with changes that are not saved",
                r#"{"map?":"string (a map name; default the open package)","id?":"integer (map.replaced)"}"#,
                r#"{"map":"string","back":"{id,title,holds,same_level}","replaced":"integer|null","left":"[string]","folder":"string|null"}"#,
                "{}",
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::MAP_NEW => Some(new_map(app, &P(params))),
            m::MAP_REPLACED => Some(replaced_maps(app, &P(params))),
            m::MAP_BRING_BACK => Some(bring_back(app, &P(params))),
            m::MAP_COMPOSE => Some(compose(app, params)),
            m::MAP_FORK => Some(fork_map(app, &P(params))),
            m::MAP_SHARE => Some(share(app, &P(params))),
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
/// (.claude/skills/h2-blockout/SKILL.md). `ground`: it has a ground sheet.
fn next_steps(name: &str, ground: bool) -> Vec<String> {
    let shape = "terrain.do / terrain.look: shape and paint its ground, live in the running game; doc.save, then terrain.build puts it in the map";
    let mut steps = vec![
        format!("game.play: play {name} as built (F5); it has its spawns"),
        "blockout.add / blockout.set: shape the level, then blockout.build".into(),
        "plan.underlay + plan.sketch + plan.draft: start from a committed sketch instead".into(),
        "playtest.static {\"wait\":true}: every game type's readiness, and the problems to fix".into(),
        "view.snapshot / shell.capture: see it".into(),
    ];
    if ground {
        steps.insert(1, shape.into());
    }
    steps
}

fn compose(app: &mut App, params: &Value) -> Reply {
    use workspace::{edits, level_sandbox as levels};

    let p = P(params);
    let title = p.str("name")?.trim();
    let name = starter_map::template::map_name(title)
        .map_err(|why| err(code::INVALID_PARAMS, why.to_string()))?;
    let maps = app.session.maps_dir();
    let dir = maps.join(&name);
    super::docs::outside_git(&dir)?;
    if dir.exists() || app.maps().iter().any(|map| map.eq_ignore_ascii_case(&name)) {
        return Err(err(code::REFUSED, format!("map {name:?} already exists")));
    }
    let store = app.tags_root();
    let level = levels::level_ref(&store, p.str("level")?).map_err(|why| err(code::REFUSED, why))?;
    let mut entry = params["scenario"].clone();
    let Some(fields) = entry.as_object_mut() else {
        return Err(err(code::INVALID_PARAMS, "scenario must contain block or set edits"));
    };
    if fields.keys().any(|k| !matches!(k.as_str(), "block" | "set")) {
        return Err(err(code::INVALID_PARAMS, "only block and set are allowed in scenario"));
    }
    if let Some(sources) = params.get("incursion_sources") {
        check_incursion_sources(sources, &params["scenario"]["set"])
            .map_err(|why| err(code::REFUSED, why))?;
    }
    fields.insert("tag".into(), json!(edits::key_text(&level.scenario)));
    let file = edits::EditFile::parse(
        "scenario", edits::Origin::Local, Default::default(), json!([entry]).to_string(),
    ).map_err(|errors| err(code::INVALID_PARAMS, edits::problems_text(&errors)))?;
    let set = crate::app::assets::read_set(&app.data_root()).loaded();
    let resolved = workspace::card::resolved_sandboxes(&store, &set)
        .map_err(|why| err(code::REFUSED, why))?;
    let target = levels::target_of(p.opt_str("sandbox")?.unwrap_or(levels::NATIVE), &level, &resolved)
        .map_err(|why| err(code::REFUSED, why))?;
    let built = levels::build_custom_file(&store, &resolved, &level, &target, &name, file)
        .map_err(|why| err(code::FAILED, why))?;
    let sha256 = content_hash::Sha256::of(&built.bytes);
    let mut manifest = content::Manifest::retail(&name, sha256);
    manifest.base.derived = true;
    manifest.base.sha256 = None;
    manifest.package.name = title.to_owned();
    manifest.package.description = p.opt_str("description")?.map(str::to_owned);
    manifest.package.tool = Some(content::manifest::STUDIO_TOOL.to_owned());
    let filename = format!("{name}.map");
    manifest.patches.push(content::manifest::Layer { file: filename.clone(), sha256 });
    let saved = if p.bool("check")? {
        None
    } else {
        let recipe = serde_json::to_vec_pretty(params).map_err(|e| err(code::FAILED, e.to_string()))?;
        let path = content::store::write_package(
            &maps, &name, &manifest, &[(&filename, &built.bytes), ("compose.json", &recipe)], false,
        ).map_err(|e| err(code::FAILED, e.to_string()))?;
        app.refresh_packages();
        app.game_maps_stale = true;
        Some(path)
    };
    Ok(json!({"name":name, "level":level.stem, "sandbox":target, "tags":built.tags,
        "bytes":built.bytes.len(), "map_id":manifest.map_id().to_string(), "dir":saved}))
}

fn share(app: &mut App, p: &P) -> Reply {
    let name = match p.opt_str("map")? {
        Some(name) => name.to_owned(),
        None => app
            .opened_package()
            .ok_or_else(|| err(code::NO_DOCUMENT, "no package is open; give map"))?
            .to_owned(),
    };
    app.share_map(&name).map_err(super::structure::rpc)?;
    let s = app.wait_sharing().map_err(super::structure::rpc)?;
    Ok(json!({
        "map": name,
        "dir": s.dir.display().to_string(),
        "map_id": s.map_id,
        "recipe": s.recipe,
        "bytes": s.bytes,
        "left_out": s.left_out,
    }))
}

fn replaced_maps(app: &App, p: &P) -> Reply {
    let data = app.data_root();
    let names = match p.opt_str("map")? {
        Some(name) => {
            app.structure_package_dir(name).map_err(super::structure::rpc)?;
            vec![name.to_owned()]
        }
        None => replaced::names(&data),
    };
    let maps: Vec<Value> = names.iter().map(|name| json!({"map": name, "replaced": replaced::list(&data, name)})).collect();
    Ok(json!({"maps": maps, "kept": replaced::KEPT}))
}

fn bring_back(app: &mut App, p: &P) -> Reply {
    let name = match p.opt_str("map")? {
        Some(name) => name.to_owned(),
        None => app
            .opened_package()
            .ok_or_else(|| err(code::NO_DOCUMENT, "no package is open; give map"))?
            .to_owned(),
    };
    let id = p.opt_u64("id")?;
    let id = id.map(|id| u32::try_from(id).map_err(|_| err(code::INVALID_PARAMS, format!("id: no replaced map {id}")))).transpose()?;
    super::leaving::over_unsaved(app, &name, super::leaving::OR_CLOSE)?;
    let back = app.bring_back_map(&name, id).map_err(super::structure::rpc)?;
    let folder = (!back.left.is_empty()).then(|| back.folder.display().to_string());
    Ok(json!({"map": name, "back": back.map, "replaced": back.replaced, "left": back.left, "folder": folder}))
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
    let template_name = p.opt_str("template")?.unwrap_or(starter_map::FIRST);
    let template = starter_map::Template::named(template_name)
        .map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
    let ground = template.land.is_some();
    let bring = p.bool("bring")?;
    let discard = p.bool("discard")?;
    let name = starter_map::Request::new(title, kind).map_err(|e| err(code::REFUSED, e.to_string()))?.name;
    // Said before the build, which may take half a minute.
    if !discard {
        super::leaving::over_unsaved(app, &name, super::leaving::OR_DISCARD)?;
    }
    let from = if bring { crate::app::new_map::StartFrom::Source } else { crate::app::new_map::StartFrom::Starter };
    app.start_new_map_from(title, kind, replace, template, from)
        .map_err(|e| err(code::REFUSED, e))?;
    app.wait_new_map();
    if let Some(e) = app.new_map_error() {
        let refused = ["already exists", "Git checkout", "has unsaved edits"].iter().any(|why| e.contains(why));
        return Err(err(if refused { code::REFUSED } else { code::FAILED }, e.to_owned()));
    }
    let w = app
        .new_map_written()
        .ok_or_else(|| err(code::FAILED, "the build wrote nothing"))?
        .clone();
    let dir = w.dir.display().to_string();
    if discard {
        app.leave_unsaved();
    }
    let opened = app.opened_package().is_some_and(|k| {
        w.dir
            .file_name()
            .is_some_and(|d| d.to_string_lossy() == k)
    });
    // File > New writes the user's own map: the game's Custom Maps.
    let custom = std::fs::read_to_string(w.dir.join(content::manifest::MANIFEST_FILE))
        .ok()
        .and_then(|t| content::Manifest::from_toml(&t).ok())
        .is_some_and(|m| m.package.studio_made());
    let holds = if bring {
        // It has what its source has, not what the starter does.
        let report = std::fs::read(w.dir.join("report.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        report.map_or(Value::Null, |r| json!({"placed": r["placed"], "modes": r["modes"], "notes": r["notes"]}))
    } else {
        starter_map::Template::named(template_name).map_or(Value::Null, |t| holds(&t, w.kind))
    };
    Ok(json!({
        "template": template_name,
        "holds": holds,
        "next": next_steps(&w.name, ground),
        "custom": custom,
        "name": w.name,
        "kind": w.kind.name(),
        "dir": dir,
        "map_id": w.map_id,
        "scenario": w.scenario,
        "opened": opened,
        "replaced": w.replaced,
    }))
}

/// Match the exact group and tag path. A similar name or a geometrically
/// compatible footprint says nothing about the original function.
pub(super) fn check_incursion_sources(sources: &Value, set: &Value) -> Result<(), String> {
    let catalogue: Value = serde_json::from_str(include_str!("../../../../../content/incursion/asset-roles.json"))
        .map_err(|e| e.to_string())?;
    let mut uses = sources.as_object().ok_or("incursion_sources must name each palette edit")?.clone();
    for edit in set.as_array().ok_or("expected scenario.set edits")? {
        let path = edit["path"].as_str().ok_or("expected a field path")?;
        if !path.ends_with(".object") {
            continue;
        }
        let tag = edit["value"].as_str().ok_or_else(|| format!("{path}: expected a tag"))?;
        let source = catalogue.get(tag).ok_or_else(|| format!("{path}: unclassified Incursion asset {tag}"))?;
        if source["reuse"] != "same_role" {
            return Err(format!("{tag} belongs in its original setting ({})", source["role"]));
        }
        let usage = uses.remove(path).ok_or_else(|| format!("{path}: missing Incursion source and role"))?;
        if usage["role"] != source["role"] || usage["map"] != source["map"] {
            return Err(format!("{path}: {tag} is {} from {}, requested {usage}", source["role"], source["map"]));
        }
    }
    if let Some(key) = uses.keys().next() {
        return Err(format!("incursion_sources: no palette edit for {key}"));
    }
    Ok(())
}
