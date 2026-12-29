//! `structure.import`, `.get` and `.export` (docs/apps/studio/structure-import.md): a
//! mesh file read as a new map's structure, the import a package was built
//! from, and a structure BSP of the open map written as a GLB. `.pack`,
//! `.placed` and `.place` (docs/apps/studio/structure-pack.md, "In a level"):
//! the player's pack of structures, and which of them stand in a map.
//! `.levels`, `.slice`, `.edges`, `.join` and `.limits` (docs/apps/studio/
//! whole-levels.md): the whole levels that can stand in one, what stands there
//! cut along a plane, the edges that left open and what shuts them, and whether
//! all of it fits.
//!
//! An import is a build as `blockout.build` is one: `starter_map::build_with`
//! over the template with the scene as the level's structure. The package
//! keeps the scene and its options in `sources/<map>/structure.yaml`, so
//! `blockout.build` rebuilds it with the same mesh.

use std::path::PathBuf;

use agent_proto::RpcError;
use content_kit::stage::timing::{self, Timing};
use serde_json::{Value, json};
use starter_map::placed::{Change, Placed, Placements, Plane};
use starter_map::takes::{Limit, Takes};
use structure_import::level::ExportOptions;
use structure_import::{Options, Up};
use structure_pack::Kind;
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err, leaving};
use crate::App;
use crate::app::standing::edges::Opening;
use crate::app::structure::{ImportBake, StructureError, read_report};

/// The package's record of the mesh it was built from.
const STRUCTURE_FILE: &str = "structure.yaml";

/// The `structure.*` methods.
pub struct Structure;

impl Provider for Structure {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::STRUCTURE_IMPORT,
                "Builds a map whose structure is the mesh file `file` (a path on this machine; .glb, .gltf or .obj). The file's size is its metres (`scale` gives world units per file unit instead; a world unit is 3.048 m) and its up axis the file's (`up`: y or z). Each material is matched by name to a shader of the base map, else takes the file's own picture (at most `max_picture` pixels a side, a power of two from 4 to 2048, default 1024), else the dev ruler with a row in `imported.problems`. The level is one cluster (at most 65,535 drawn vertices). With `base_environment` a new map uses the first sky and scenery palette of its base, with no base placements. Without `map` a new map called `title` (default the file's stem) is built over `template` (default empty) as a `kind` (default multiplayer) map, its placements (spawns, flags, crates) the template's, and `replace` puts it in the place of the map of that name, which is kept aside with all it had (`replaced`; map.bring_back). With `map` (a package made by map.new) that package's structure is replaced and its scenario kept as saved: every placement, palette and script stays (`placements`: keep, the default); `placements`: template builds the package again from its template instead, as a new map in the place of the one that is there, which is kept the same way. Keeping the scenario puts the new structure over the old one. The level as it was is kept whole as `before` (map.bring_back, or Undo it on its entry in History), the last three of a map: the window asks first, this call does not, so pass `map` only when the owner means it. The import lights the level flat; with `bake` (default true) it then starts ick's GPU bake of BSP 0 at the Bake button's tier (lighting.bake), and `bake` answers `{job}` (follow it with lighting.bake.result) or `{skipped}` with why: not asked, a map the bake gate refuses, a bake already running, or no h2 to run it. A bake that does not start leaves the import standing. Waits for the build; the receipt is the new report's `imported`. REFUSED when no source is open, the package was not made by map.new, the open package has unsaved edits, a build is running, or a package of that name exists; UNSAVED when another level is open with changes that are not saved, before anything is built; INVALID_PARAMS when the file cannot be read; FAILED when the build fails",
                r#"{"file":"string (path to .glb, .gltf or .obj)","title?":"string","base_environment?":"boolean (new map only, default false)","map?":"string (a package to rebuild)","placements?":"keep|template (with map; default keep)","kind?":"multiplayer|campaign","template?":"courtyard|empty|range","scale?":"number (world units per file unit)","up?":"y|z","max_picture?":"number (4..2048, a power of two)","replace?":"boolean","bake?":"boolean (default true)"}"#,
                r#"{"map":"string","dir":"string","map_id":"string","scenario":"string","opened":"boolean","imported":"{materials,problems,...}","bake":"{job} | {skipped: string}","replaced":"integer|null","before":"integer|null (the level with its old structure: map.bring_back)","seconds":"number (wall time, the read included)","timings":"[{stage,seconds,count}]"}"#,
                r#"{"file":"$OUT/level.glb","title":"Yard"}"#,
            ),
            def(
                m::STRUCTURE_GET,
                "A package's record of its imported mesh, `sources/<map>/structure.yaml` (the mesh, its options and where it came from), and `imported`, the import's report from the package's report.json (materials matched, pictures taken, problems). Needs no disc. NO_DOCUMENT when the package has no structure.yaml",
                r#"{"map?":"string (a package; default the open one)"}"#,
                r#"{"map":"string","path":"string","document":"object","imported":"object|null"}"#,
                "{}",
            ),
            def(
                m::STRUCTURE_EXPORT,
                "Writes structure BSP `bsp` (an index into the open scenario's BSPs, default 0) of the open map to `file` as a GLB: each cluster and placed instance a mesh, each distinct shader a material named by its tag path with its base map as the picture. The map is read from its file on disk, so edits not yet saved are not in the export. Units are metres, Y up. `collision` and `portals` (default true) leave the collision geometry and the portals out when false. `file` must end in .glb and its folder must exist. NO_DOCUMENT when no map is open; INVALID_PARAMS for a bad path or BSP; FAILED when the structure cannot be read or the file written",
                r#"{"file":"string (a .glb path)","bsp?":"number (default 0)","collision?":"bool (default true)","portals?":"bool (default true)"}"#,
                r#"{"file":"string","bsp":"string (the structure's tag path)","meshes":"number","triangles":"number (drawn and collision)","drawn_triangles":"number","collision_triangles":"number","portals":"number","materials":"number","pictures":"number","bytes":"number","notes":"[string]","seconds":"number","timings":"[{stage,seconds,count}]"}"#,
                r#"{"file":"$OUT/level.glb"}"#,
            ),
            def(
                m::STRUCTURE_PACK,
                "The structures of the player's own pack, cut from the levels of their disc by `h2 structures pack`: each with its `key` (what structure.place takes), name, the level it is `from`, style and kind, `size` (width, depth and height in world units, facing +x), triangles, holes the cut left, the things that come along by kind, materials with no picture, and a picture. A `state` of proposed is one the finder found and nobody has named. Needs no disc. NO_DOCUMENT when there is no pack; FAILED when it can't be read",
                "{}",
                r#"{"dir":"string","structures":"[{key,name,from,part_of?,style,kind,state,size,triangles,holes_left,joints,things:[{kind,count}],missing:[string],picture}]"}"#,
                "{}",
            ),
            def(
                m::STRUCTURE_PLACED,
                "The structures of the pack, and the buildings of the Building tool, that stand in package `map` (default the open one): `id` (its number in this map, which never changes), `key`, name, `at` (world units, the middle of it at the height of the ground), `turn` (degrees from +x towards +y its front faces) and how many things it brought. A building has the `file` it is kept in. `waiting` lists where they are to stand when the map is not built with that yet (moved in the window, and not built since), else null. `built` is what the last build said of them, with what was left out and why. The package keeps the recipe and the place in `sources/<map>/placed.toml`, never the geometry. NO_DOCUMENT when no package is open",
                r#"{"map?":"string (a package; default the open one)"}"#,
                r#"{"map":"string","path":"string","structures":"[{id,key,name,file,at,turn,things}]","waiting":"[{id,key,name,file,at,turn,things}]|null","built":"{structures,triangles,things,left_out}|null"}"#,
                "{}",
            ),
            def(
                m::STRUCTURE_PLACE,
                "Changes which structures of the pack stand in package `map` (default the open one; a map made by map.new) and builds its structure again with them, all in one build: `add`, `move` and `remove` are lists, and nothing is changed when one entry is wrong. A place is in world units, the middle of the structure at the height of the ground; `turn` is in degrees from +x towards +y. The map keeps its own brushes or mesh and its scenario; a structure brings its doors, lights and the like, takes them along when it moves and away when it goes, and leaves alone what the map maker has moved. `ground` false has a whole level stand without its ground, cliffs, plants and water. `renew` takes the pack's cut of every structure that stands there. The built map is marked as built from the player's disc, so it can't be published, exported or sent to another player; the recipe can (`structure.placed`). The level is lit flat; with `bake` (default true) the GPU bake starts as after structure.import. Waits for the build. INVALID_PARAMS for a key or a number that is not there; NO_DOCUMENT when no package is open or there is no pack; REFUSED when the open package has unsaved edits, the pack has a structure cut another way than the map, no source is open or a build is running; UNSAVED when another level is open with changes that are not saved; FAILED when the build fails. A key of structure.levels stands a whole level there. `played` brings what a game is played with along with it: where players start, flags, weapons and vehicles: true, false, or a list of `starts`, `flags` and `weapons`. What is more than one map can hold is never refused: it stands there and waits, `built` is null and `over` says what is over and by how much, and the map is built once it fits (structure.slice, or `remove`)",
                r#"{"map?":"string (a package; default the open one)","add?":"[{key,at:[x,y,z],turn?,played?}]","move?":"[{id,at?,turn?,played?,ground?}]","remove?":"[id]","renew?":"boolean (default false)","bake?":"boolean (default true)"}"#,
                r#"{"map":"string","dir":"string","map_id":"string","scenario":"string","opened":"boolean","imported":"{materials,problems,...}","added":"[id]","built":"{structures,triangles,things,left_out} | null","over?":"[{key,what,value,max,over,said}] (then no map was built)","bake":"{job} | {skipped: string}","seconds":"number","timings":"[{stage,seconds,count}]"}"#,
                r#"{"add":[{"key":"example-1","at":[0,0,0],"turn":90}]}"#,
            ),
            def(
                m::STRUCTURE_LEVELS,
                "The whole levels structure.place can stand in a map, a row for each structure BSP: the disc's, and those imported from another game (`game`). Each brings its ground, its plants and all that stops things. `in_pack` says that it is cut already, which a build does otherwise. The list is read once, level by level: while `reading` is true more rows follow, so ask again. `notes` says which levels did not open, and why",
                "{}",
                r#"{"levels":"[{key,name,level,game,bsp,in_pack}]","reading":"boolean","notes":"[string]"}"#,
                "{}",
            ),
            def(
                m::STRUCTURE_SLICE,
                "Cuts what stands in the open map along a flat plane, each of `ids` into two things that stand where it stood, in one undo step: structures, buildings and whole levels alike. `plane` is a place in the map and the direction it faces, upright, level or leaning. Of each of `parts` the first is the part in front of the plane and keeps its number, and the second is a new one behind it. Each is moved, turned, sliced again and removed like any other (structure.place), and nothing is thrown away: together they are the whole. What the plane does not meet is in `missed` and stays as it is. With `preview` nothing is cut, and `sides` has how many triangles are in front and behind, one on both sides counted twice. The map is built again after it once it is saved and fits (`stage`); this call does not wait for that. INVALID_PARAMS for a number that is not there or a plane that is none; REFUSED when no map made by map.new is open, a shape does not read, or the plane meets none of them",
                r#"{"ids":"[id] (structure.placed)","plane":"{at:[x,y,z],normal:[x,y,z]}","preview?":"boolean (default false)"}"#,
                r#"{"map":"string","parts":"[[id,id]]","missed":"[id]","sides?":"[{id,front,behind}] (preview)","stage":"string"}"#,
                r#"{"ids":[1],"plane":{"at":[0,0,0],"normal":[1,0,0]}}"#,
            ),
            def(
                m::STRUCTURE_EDGES,
                "The edges a slice left open on number `id` of the open map, the largest first: `edge` (what structure.join takes; good until the map changes), its middle `at`, how wide and high it is in world units (`size`), and the nearest open edge of another thing, how far `apart` they are and how much higher (`up`) that one is. `near` is null when none is close. An edge that another thing's runs along is shut and not listed. INVALID_PARAMS for a number that is not there; REFUSED when no map made by map.new is open or a shape does not read",
                r#"{"id":"number (structure.placed)"}"#,
                r#"{"map":"string","id":"number","edges":"[{edge,at,size,near:{id,edge,apart,up}|null}]"}"#,
                r#"{"id":1}"#,
            ),
            def(
                m::STRUCTURE_JOIN,
                "Shuts open edge `edge` of number `id`: faces to the nearest open edge of another thing, or with `fill` faces over the opening itself. They stand in the open map as a small thing of their own (`made`), solid, each wearing what is beside the edge, and are moved, sliced and removed like any other (structure.place). It is one undo step. With `preview` nothing is made. The map is built again after it as after structure.slice. INVALID_PARAMS for a number that is not there; REFUSED when that edge is not open or nothing is near to bridge it to",
                r#"{"id":"number (structure.placed)","edge":"number (structure.edges)","fill?":"boolean (default false)","preview?":"boolean (default false)"}"#,
                r#"{"map":"string","name":"string","between":"string","faces":"number","materials":"number","made":"number|null","stage":"string"}"#,
                r#"{"id":1,"edge":0}"#,
            ),
            def(
                m::STRUCTURE_LIMITS,
                "What package `map` (default the open one) would take of what a map can hold with everything that is to stand in it, its own ground, brushes or mesh too, counted without building it: `limits` has each with its `value`, its `max` and how much is `over`, and `said` a sentence for each that is passed. Being over stops the build alone. Drawn triangles have no limit of their own: they are parted into `rooms`. Needs the disc only for a whole level that no build has cut yet. NO_DOCUMENT when no package is open; REFUSED when the package was not made by map.new; FAILED when something that stands there does not read",
                r#"{"map?":"string (a package; default the open one)"}"#,
                r#"{"map":"string","fits":"boolean","triangles":"number","limits":"[{key,what,value,max,over,said}]","said":"[string]"}"#,
                "{}",
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::STRUCTURE_IMPORT => Some(import(app, &p)),
            m::STRUCTURE_GET => Some(get(app, &p)),
            m::STRUCTURE_EXPORT => Some(export(app, &p)),
            m::STRUCTURE_PACK => Some(pack(app)),
            m::STRUCTURE_PLACED => Some(placed(app, &p)),
            m::STRUCTURE_PLACE => Some(place(app, &p)),
            m::STRUCTURE_LEVELS => Some(levels(app)),
            m::STRUCTURE_SLICE => Some(slice(app, &p)),
            m::STRUCTURE_EDGES => Some(edges(app, &p)),
            m::STRUCTURE_JOIN => Some(join(app, &p)),
            m::STRUCTURE_LIMITS => Some(limits(app, &p)),
            _ => None,
        }
    }
}

fn invalid(msg: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, msg)
}

/// A structure failure as the error code it has always had.
pub(super) fn rpc(e: StructureError) -> RpcError {
    match e {
        StructureError::Invalid(m) => err(code::INVALID_PARAMS, m),
        StructureError::Refused(m) => err(code::REFUSED, m),
        StructureError::NoDocument(m) => err(code::NO_DOCUMENT, m),
        StructureError::Failed(m) => err(code::FAILED, m),
    }
}

/// The package named (default the open one) and its directory.
fn package(app: &App, map: Option<&str>) -> Result<(String, PathBuf), RpcError> {
    let name = match map {
        Some(m) => m.to_owned(),
        None => app
            .opened_package()
            .ok_or_else(|| err(code::NO_DOCUMENT, "no package is open; give map"))?
            .to_owned(),
    };
    let dir = app.structure_package_dir(&name).map_err(rpc)?;
    Ok((name, dir))
}

/// The import options of the call's params.
fn options(p: &P) -> Result<Options, RpcError> {
    let scale = p.opt_f32("scale")?;
    if let Some(s) = scale.filter(|s| *s <= 0.0) {
        return Err(invalid(format!("scale: a positive number, not {s}")));
    }
    let up = match p.opt_str("up")? {
        None => None,
        Some("y") | Some("Y") => Some(Up::Y),
        Some("z") | Some("Z") => Some(Up::Z),
        Some(other) => return Err(invalid(format!("up: y or z, not {other:?}"))),
    };
    let max_picture = match p.opt_u64("max_picture")? {
        None => Options::default().max_picture,
        Some(n) if (4..=2048).contains(&n) && n.is_power_of_two() => n as u32,
        Some(n) => {
            return Err(invalid(format!("max_picture: a power of two from 4 to 2048, not {n}")));
        }
    };
    Ok(Options { scale, up, max_picture, ..Options::default() })
}

fn import(app: &mut App, p: &P) -> Reply {
    let file = PathBuf::from(p.str("file")?);
    let opts = options(p)?;
    let replace_param = match p.get("replace") {
        None => None,
        Some(v) => Some(v.as_bool().ok_or_else(|| invalid(format!("replace: expected a boolean, not {v}")))?),
    };
    let keep = match p.opt_str("placements")? {
        None | Some("keep") => true,
        Some("template") => false,
        Some(other) => return Err(invalid(format!("placements: keep or template, not {other:?}"))),
    };
    if p.opt_str("map")?.is_none() && p.get("placements").is_some() {
        return Err(invalid("placements: only with map; a new map's placements are its template's"));
    }
    let bake = opt_bool(p, "bake")?.unwrap_or(true);
    match p.opt_str("map")? {
        // A package to rebuild: its scenario kept, or built again from its
        // template.
        Some(map) => {
            if p.has("base_environment") {
                return Err(invalid("base_environment: only when creating a new map"));
            }
            let (name, _) = package(app, Some(map))?;
            let template = p.opt_str("template")?;
            leaving::over_unsaved(app, &name, leaving::OR_CLOSE)?;
            app.rebuild_structure(&name, &file, opts, keep, template).map_err(rpc)?;
        }
        None => {
            let title = p.opt_str("title")?;
            let kind = starter_map::Kind::parse(p.opt_str("kind")?.unwrap_or("multiplayer"))
                .map_err(|e| invalid(format!("kind: {e}")))?;
            let mut template = crate::app::structure::mesh_template(p.opt_str("template")?.unwrap_or("empty"))
                .map_err(rpc)?;
            template.base_environment = opt_bool(p, "base_environment")?.unwrap_or(false);
            leaving::over_unsaved(app, leaving::A_NEW_LEVEL, leaving::OR_CLOSE)?;
            app.import_mesh(&file, title, kind, template, opts, replace_param.unwrap_or(false))
                .map_err(rpc)?;
        }
    }
    let mut out = built(app)?;
    if let Some(w) = app.new_map_written().cloned() {
        out["bake"] = import_bake(app, &w, bake);
        out["replaced"] = json!(w.replaced);
        out["before"] = json!(w.before);
    }
    Ok(out)
}

/// The `bake` of an import's answer: the GPU bake of the structure
/// written (`App::bake_imported`) when `bake`, its job or why it was
/// skipped. The import stands either way, lit flat.
pub(crate) fn import_bake(app: &mut App, w: &crate::app::new_map::Written, bake: bool) -> Value {
    if !bake {
        return ImportBake::Skipped("not asked (bake: false)".into()).json();
    }
    app.bake_imported(w).json()
}

/// `answer` with `seconds`, the `total` row, and `timings`, every row as
/// `{stage, seconds, count}`.
pub(super) fn timed(mut answer: Value, rows: &[Timing]) -> Value {
    answer["seconds"] = json!(timing::sum(rows, &["total"]));
    answer["timings"] = rows
        .iter()
        .map(|r| json!({"stage": r.stage, "seconds": r.seconds, "count": r.count}))
        .collect();
    answer
}

/// Waits for the build started and gives its receipt.
pub(super) fn built(app: &mut App) -> Reply {
    app.wait_new_map();
    if let Some(e) = app.new_map_error() {
        let refused = e.contains("already exists")
            || e.contains("Git checkout")
            || e.contains("not picked")
            || e.contains("has unsaved edits")
            || e.contains("only a map made by map.new");
        return Err(err(if refused { code::REFUSED } else { code::FAILED }, e.to_owned()));
    }
    let w = app
        .new_map_written()
        .ok_or_else(|| err(code::FAILED, "the build wrote nothing"))?
        .clone();
    let fresh = read_report(&w.dir);
    let opened = app
        .opened_package()
        .is_some_and(|k| w.dir.file_name().is_some_and(|d| d.to_string_lossy() == k));
    let mut rows = w.timings.clone();
    timing::with_read(&mut rows, app.structure_read_seconds());
    Ok(timed(
        json!({
            "map": w.name,
            "dir": w.dir.display().to_string(),
            "map_id": w.map_id,
            "scenario": w.scenario,
            "opened": opened,
            "imported": fresh["imported"],
        }),
        &rows,
    ))
}

fn get(app: &mut App, p: &P) -> Reply {
    let (name, dir) = package(app, p.opt_str("map")?)?;
    let path = dir.join("sources").join(&name).join(STRUCTURE_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        err(
            code::NO_DOCUMENT,
            format!("{}: {e}; a package built by structure.import has one", path.display()),
        )
    })?;
    let document: Value = serde_yaml_ng::from_str(&text)
        .map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
    Ok(json!({
        "map": name,
        "path": path.display().to_string(),
        "document": document,
        "imported": read_report(&dir)["imported"],
    }))
}

/// `k` as a boolean, none when absent.
pub(super) fn opt_bool(p: &P, k: &str) -> Result<Option<bool>, RpcError> {
    p.get(k)
        .map(|v| v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, format!("{k} is true or false"))))
        .transpose()
}

fn pack(app: &App) -> Reply {
    let pack = app.structures_pack().map_err(rpc)?;
    // structure.levels has the whole ones, with everything in them.
    let parts = pack.index.structures.iter().filter(|row| row.summary.recipe.kind != Kind::Level);
    let rows = parts.map(|row| {
        let (s, r) = (&row.summary, &row.summary.recipe);
        let things: Vec<Value> = s.things.iter().map(|(kind, n)| json!({"kind": kind, "count": n})).collect();
        json!({
            "key": r.key,
            "name": r.name,
            "from": s.from,
            "part_of": r.part_of,
            "style": r.style,
            "kind": r.kind,
            "tags": r.tags,
            "state": r.state,
            "size": s.size,
            "triangles": s.triangles,
            "holes_left": s.holes_left,
            "joints": s.joints,
            "things": things,
            "missing": s.missing,
            "picture": pack.picture_at(&r.key).display().to_string(),
        })
    });
    Ok(json!({
        "dir": pack.dir().display().to_string(),
        "structures": rows.collect::<Vec<Value>>(),
    }))
}

fn placed_rows(placed: &Placements) -> Vec<Value> {
    let row = |s: &Placed| {
        json!({
            "id": s.id,
            "key": s.key,
            "name": placed.title(s.id),
            "file": placed.building(&s.key).map(|b| &b.file),
            "at": s.at,
            "turn": s.turn,
            "played": s.played,
            "ground": s.key.starts_with(structure_pack::whole::KEY).then(|| !structure_pack::whole::is_bare(&s.key)),
            "cuts": s.cuts.iter().map(|c| json!({"plane": c.plane, "keep": c.keep.key()})).collect::<Vec<Value>>(),
            "things": s.things.len(),
        })
    };
    placed.placed.iter().map(row).collect()
}

fn placed(app: &App, p: &P) -> Reply {
    let (name, dir) = package(app, p.opt_str("map")?)?;
    let placed = app.structures_placed(&name).map_err(rpc)?;
    let waiting = starter_map::placed::load_waiting(&dir, &name).map_err(|e| err(code::FAILED, e.to_string()))?;
    Ok(json!({
        "map": name,
        "path": starter_map::placed::file_in(&dir, &name).display().to_string(),
        "structures": placed_rows(&placed),
        "waiting": waiting.as_ref().map(placed_rows),
        "built": read_report(&dir)["placed_structures"],
    }))
}

/// The list `k` of a call, empty when absent.
fn list<T: serde::de::DeserializeOwned>(p: &P, k: &str) -> Result<Vec<T>, RpcError> {
    match p.get(k) {
        None => Ok(Vec::new()),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| invalid(format!("{k}: {e}"))),
    }
}

fn place(app: &mut App, p: &P) -> Reply {
    let change = Change {
        remove: list(p, "remove")?,
        moves: list(p, "move")?,
        add: list(p, "add")?,
        renew: opt_bool(p, "renew")?.unwrap_or(false),
        wholes: Vec::new(),
    };
    if change == Change::default() {
        return Err(invalid("give add, move, remove or renew"));
    }
    let bake = opt_bool(p, "bake")?.unwrap_or(true);
    let (name, dir) = package(app, p.opt_str("map")?)?;
    leaving::over_unsaved(app, &name, leaving::OR_CLOSE)?;
    let placing = app.place_structures(&name, &change).map_err(rpc)?;
    if let Some(over) = &placing.over {
        return Ok(json!({
            "map": name,
            "dir": dir.display().to_string(),
            "added": placing.ids,
            "built": null,
            "over": over.passed().map(limit).collect::<Vec<Value>>(),
        }));
    }
    let mut out = built(app)?;
    out["added"] = json!(placing.ids);
    out["built"] = read_report(&dir)["placed_structures"].clone();
    if let Some(w) = app.new_map_written().cloned() {
        out["bake"] = import_bake(app, &w, bake);
    }
    Ok(out)
}

fn levels(app: &mut App) -> Reply {
    let pack = app.structures_pack().ok();
    let listed = app.whole_levels();
    let rows = listed.rows.iter().map(|row| {
        let r = &row.recipe;
        json!({
            "key": r.key,
            "name": r.name,
            "level": row.level,
            "game": row.game.map_or("halo2", |game| game.dir()),
            "bsp": r.bsp,
            "in_pack": pack.as_ref().is_some_and(|pack| pack.index.get(&r.key).is_some()),
        })
    });
    Ok(json!({
        "levels": rows.collect::<Vec<Value>>(),
        "reading": listed.is_reading(),
        "notes": listed.notes,
    }))
}

fn slice(app: &mut App, p: &P) -> Reply {
    let ids: Vec<u32> = list(p, "ids")?;
    if ids.is_empty() {
        return Err(invalid("ids: the numbers of what to slice (structure.placed)"));
    }
    let plane = p.get("plane").ok_or_else(|| invalid("plane: {at, normal}"))?;
    let plane: Plane = serde_json::from_value(plane.clone()).map_err(|e| invalid(format!("plane: {e}")))?;
    if !plane.is_one() {
        return Err(invalid("plane: at and normal are numbers, and normal has a length"));
    }
    let preview = opt_bool(p, "preview")?.unwrap_or(false);
    let refused = |why: String| err(code::REFUSED, why);
    let (name, _) = package(app, None)?;
    let there = app.open_structures(&name).ok_or_else(|| refused(format!("{name} was not made by map.new")))?;
    if let Some(id) = ids.iter().find(|id| there.get(**id).is_none()) {
        return Err(invalid(format!("ids: no structure {id} stands in the map")));
    }
    let mut out = json!({"map": name, "parts": [], "missed": []});
    if preview {
        app.shapes_are_read(&ids).map_err(refused)?;
        let sides = ids.iter().filter_map(|id| {
            let [front, behind] = app.slice_sides(*id, &plane)?;
            Some(json!({"id": id, "front": front, "behind": behind}))
        });
        out["sides"] = sides.collect();
    } else {
        let sliced = app.slice_structures(&ids, &plane, true).map_err(refused)?;
        out["parts"] = json!(sliced.parts);
        out["missed"] = json!(sliced.missed);
    }
    out["stage"] = json!(app.stage().words());
    Ok(out)
}

/// The open map, and number `id` of the call with its open edges listed.
fn with_edges(app: &mut App, p: &P) -> Result<(String, u32), RpcError> {
    let id = p.opt_usize("id")?.and_then(|id| u32::try_from(id).ok());
    let id = id.ok_or_else(|| invalid("id: the number of a thing that stands in the map (structure.placed)"))?;
    let refused = |why: String| err(code::REFUSED, why);
    let (name, _) = package(app, None)?;
    let there = app.open_structures(&name).ok_or_else(|| refused(format!("{name} was not made by map.new")))?;
    let all: Vec<u32> = there.placed.iter().map(|s| s.id).collect();
    if !all.contains(&id) {
        return Err(invalid(format!("id: no structure {id} stands in the map")));
    }
    app.shapes_are_read(&all).map_err(refused)?;
    app.follow_openings(id);
    Ok((name, id))
}

fn edges(app: &mut App, p: &P) -> Reply {
    let (name, id) = with_edges(app, p)?;
    let edge = |o: &Opening| {
        let near = o.near.map(|n| json!({"id": n.id, "edge": n.line, "apart": n.apart, "up": n.up}));
        json!({"edge": o.line, "at": o.at.middle(), "size": o.size, "near": near})
    };
    let edges: Vec<Value> = app.standing.openings(id).unwrap_or_default().iter().map(edge).collect();
    Ok(json!({"map": name, "id": id, "edges": edges}))
}

fn join(app: &mut App, p: &P) -> Reply {
    let edge = p.opt_usize("edge")?.ok_or_else(|| invalid("edge: the number of an open edge (structure.edges)"))?;
    let [fill, preview] = [opt_bool(p, "fill")?, opt_bool(p, "preview")?].map(|on| on.unwrap_or(false));
    let (name, id) = with_edges(app, p)?;
    let refused = |why: String| err(code::REFUSED, why);
    app.try_join(id, edge, fill).map_err(refused)?;
    let joining = app.standing.joining().ok_or_else(|| refused("Nothing came of it".into()))?;
    let mut out = json!({
        "map": name,
        "name": joining.name(),
        "between": joining.of,
        "faces": joining.faces.len(),
        "materials": joining.materials(),
        "made": null,
    });
    if preview {
        app.drop_join();
    } else {
        out["made"] = json!(app.keep_join().map_err(refused)?);
    }
    out["stage"] = json!(app.stage().words());
    Ok(out)
}

fn limit(l: &Limit) -> Value {
    json!({"key": l.key, "what": l.what, "value": l.value, "max": l.max, "over": l.over(), "said": l.said()})
}

fn limits(app: &mut App, p: &P) -> Reply {
    let (name, _) = package(app, p.opt_str("map")?)?;
    let takes: Takes = app.structure_limits(&name).map_err(rpc)?;
    Ok(json!({
        "map": name,
        "fits": takes.fits(),
        "triangles": takes.triangles,
        "limits": takes.limits.iter().map(limit).collect::<Vec<Value>>(),
        "said": takes.passed().map(Limit::said).collect::<Vec<String>>(),
    }))
}

fn export(app: &mut App, p: &P) -> Reply {
    let file = PathBuf::from(p.str("file")?);
    let bsp = p.opt_usize("bsp")?.unwrap_or(0);
    let opts = ExportOptions {
        collision: opt_bool(p, "collision")?.unwrap_or(true),
        portals: opt_bool(p, "portals")?.unwrap_or(true),
    };
    let out = app.export_structure(&file, bsp, &opts).map_err(rpc)?;
    Ok(timed(
        json!({
        "file": out.file.display().to_string(),
        "bsp": out.bsp,
        "meshes": out.meshes,
        "triangles": out.triangles,
        "drawn_triangles": out.drawn_triangles,
        "collision_triangles": out.collision_triangles,
        "portals": out.portals,
        "materials": out.materials,
        "pictures": out.pictures,
        "bytes": out.bytes,
        "notes": out.notes,
        }),
        &out.timings,
    ))
}
