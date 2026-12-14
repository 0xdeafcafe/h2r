//! `structure.import`, `.get` and `.export` (docs/apps/studio/structure-import.md): a
//! mesh file read as a new map's structure, the import a package was built
//! from, and a structure BSP of the open map written as a GLB.
//!
//! An import is a build as `blockout.build` is one: `starter_map::build_with`
//! over the template with the scene as the level's structure. The package
//! keeps the scene and its options in `sources/<map>/structure.yaml`, so
//! `blockout.build` rebuilds it with the same mesh.

use std::path::{Path, PathBuf};

use agent_proto::RpcError;
use serde_json::{Value, json};
use structure_import::{Options, Up};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

/// The package's record of the mesh it was built from.
const STRUCTURE_FILE: &str = "structure.yaml";

/// The `structure.*` methods that bring a mesh file in and send a structure
/// out.
pub struct Structure;

impl Provider for Structure {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::STRUCTURE_IMPORT,
                "Builds a map whose structure is the mesh file `file` (a path on this machine; .glb, .gltf or .obj). The file's size is its metres (`scale` gives world units per file unit instead; a world unit is 3.048 m) and its up axis the file's (`up`: y or z). Each material is matched by name to a shader of the base map, else takes the file's own picture (at most `max_picture` pixels a side, a power of two from 4 to 2048, default 1024), else the dev ruler with a row in `imported.problems`. The level is one cluster (at most 65,535 drawn vertices). Without `map` a new map called `title` (default the file's stem) is built over `template` (default empty) as a `kind` (default multiplayer) map, its placements (spawns, flags, crates) the template's, and `replace` overwrites a package of that name. With `map` (a package made by map.new) that package's structure is replaced and its scenario kept as saved: every placement, palette and script stays (`placements`: keep, the default); `placements`: template builds the package again from its template instead, as a new map. Waits for the build; the receipt is the new report's `imported`. REFUSED when no source is open, the package was not made by map.new, the open package has unsaved edits, a build is running, or a package of that name exists; INVALID_PARAMS when the file cannot be read; FAILED when the build fails",
                r#"{"file":"string (path to .glb, .gltf or .obj)","title?":"string","map?":"string (a package to rebuild)","placements?":"keep|template (with map; default keep)","kind?":"multiplayer|campaign","template?":"courtyard|empty|range","scale?":"number (world units per file unit)","up?":"y|z","max_picture?":"number (4..2048, a power of two)","replace?":"boolean"}"#,
                r#"{"map":"string","dir":"string","map_id":"string","scenario":"string","opened":"boolean","imported":"{materials,problems,...}"}"#,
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
                "Writes structure BSP `bsp` (an index into the open scenario's BSPs, default 0) of the open map to `file` as a GLB: each cluster and placed instance a mesh, each distinct shader a material named by its tag path with its base map as the picture. The map is read from its file on disk, so edits not yet saved are not in the export. Units are metres, Y up. `file` must end in .glb and its folder must exist. NO_DOCUMENT when no map is open; INVALID_PARAMS for a bad path or BSP; FAILED when the structure cannot be read or the file written",
                r#"{"file":"string (a .glb path)","bsp?":"number (default 0)"}"#,
                r#"{"file":"string","bsp":"string (the structure's tag path)","meshes":"number","triangles":"number","materials":"number","pictures":"number","bytes":"number","notes":"[string]"}"#,
                r#"{"file":"$OUT/level.glb"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::STRUCTURE_IMPORT => Some(import(app, &p)),
            m::STRUCTURE_GET => Some(get(app, &p)),
            m::STRUCTURE_EXPORT => Some(export(app, &p)),
            _ => None,
        }
    }
}

fn invalid(msg: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, msg)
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
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
        return Err(invalid(format!("map: {name:?} is not a package name")));
    }
    let dir = content::store::maps_dir(&app.data_root()).join(&name);
    Ok((name, dir))
}

/// A package's report.json, `Null` when it has none.
fn read_report(dir: &Path) -> Value {
    std::fs::read(dir.join("report.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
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
    Ok(Options { scale, up, max_picture })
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
    // The package to rebuild, with the title, kind and template it was made
    // from.
    let (title, kind, template_name, replace) = match p.opt_str("map")? {
        Some(map) => {
            let (name, dir) = package(app, Some(map))?;
            let report = read_report(&dir);
            if report.is_null() {
                return Err(err(
                    code::REFUSED,
                    format!(
                        "{}: no report.json; structure.import rebuilds a map made by map.new",
                        dir.display()
                    ),
                ));
            }
            let kind = starter_map::Kind::parse(report["kind"].as_str().unwrap_or("multiplayer"))
                .map_err(|e| err(code::REFUSED, e.to_string()))?;
            if keep {
                return restructure(app, &name, kind, &file, opts);
            }
            let title = report["title"].as_str().unwrap_or(&name).to_owned();
            let template = p
                .opt_str("template")?
                .or(report["template"].as_str())
                .unwrap_or("empty")
                .to_owned();
            (title, kind, template, true)
        }
        None => {
            let title = match p.opt_str("title")? {
                Some(t) => t.to_owned(),
                None => file
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| invalid("title: give one, the file has no name to take it from"))?,
            };
            let kind = starter_map::Kind::parse(p.opt_str("kind")?.unwrap_or("multiplayer"))
                .map_err(|e| invalid(format!("kind: {e}")))?;
            let template = p.opt_str("template")?.unwrap_or("empty").to_owned();
            (title, kind, template, replace_param.unwrap_or(false))
        }
    };
    let template = starter_map::Template::named(&template_name)
        .map_err(|e| invalid(format!("template: {e}")))?;
    let scene = structure_import::read(&file).map_err(|e| invalid(format!("file: {e}")))?;
    let mesh = starter_map::Mesh {
        scene,
        options: opts,
        origin: file.display().to_string(),
    };
    app.start_new_map_mesh(&title, kind, replace, template, Some(mesh))
        .map_err(|e| err(code::REFUSED, e))?;
    built(app)
}

/// `structure.import {map}` keeping the scenario: the package's structure
/// replaced by the mesh (`starter_map::restructure`). The build reads the
/// package as saved, so unsaved edits of the open package refuse it.
fn restructure(
    app: &mut App,
    name: &str,
    kind: starter_map::Kind,
    file: &Path,
    opts: Options,
) -> Reply {
    if app.opened_package() == Some(name) && app.session.is_dirty() {
        return Err(err(
            code::REFUSED,
            format!("{name} has unsaved edits; save it first: the structure is replaced in the saved package"),
        ));
    }
    let scene = structure_import::read(file).map_err(|e| invalid(format!("file: {e}")))?;
    let mesh = starter_map::Mesh {
        scene,
        options: opts,
        origin: file.display().to_string(),
    };
    app.start_restructure(name, kind, mesh)
        .map_err(|e| err(code::REFUSED, e))?;
    built(app)
}

/// Waits for the build started and gives its receipt.
fn built(app: &mut App) -> Reply {
    app.wait_new_map();
    if let Some(e) = app.new_map_error() {
        let refused = e.contains("already exists")
            || e.contains("Git checkout")
            || e.contains("not picked")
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
    Ok(json!({
        "map": w.name,
        "dir": w.dir.display().to_string(),
        "map_id": w.map_id,
        "scenario": w.scenario,
        "opened": opened,
        "imported": fresh["imported"],
    }))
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

fn export(app: &mut App, p: &P) -> Reply {
    let file = PathBuf::from(p.str("file")?);
    if !file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("glb"))
    {
        return Err(invalid(format!("file: must end in .glb, not {}", file.display())));
    }
    match file.parent() {
        Some(dir) if !dir.as_os_str().is_empty() && !dir.is_dir() => {
            return Err(invalid(format!("file: the folder {} does not exist", dir.display())));
        }
        _ => {}
    }
    let bsp = p.opt_usize("bsp")?.unwrap_or(0);
    let source = app
        .session
        .source()
        .cloned()
        .ok_or_else(|| err(code::NO_DOCUMENT, "no map is open: source.open a map, or doc.open {\"map\": ...}"))?;
    let mut map = source
        .open()
        .map_err(|e| err(code::FAILED, format!("reading the map: {e}")))?;
    let mut raw = scenario_edit::geometry::RawFiles::open(&source)
        .map_err(|e| err(code::FAILED, format!("reading the map's resources: {e}")))?;
    let mut files = scenario_edit::scene::resource_files(&source);
    let out = structure_import::level::export(&mut map, &mut raw, &mut files, bsp).map_err(|e| {
        let msg = e.to_string();
        if msg.contains("structure") && msg.contains(" of the scenario's ") {
            invalid(format!("bsp: {msg}"))
        } else {
            err(code::FAILED, msg)
        }
    })?;
    let bytes = structure_import::glb::write(&out.scene)
        .map_err(|e| err(code::FAILED, e.to_string()))?;
    std::fs::write(&file, &bytes)
        .map_err(|e| err(code::FAILED, format!("{}: {e}", file.display())))?;
    Ok(json!({
        "file": file.display().to_string(),
        "bsp": out.bsp,
        "meshes": out.scene.meshes.len(),
        "triangles": out.scene.triangles(),
        "materials": out.scene.materials.len(),
        "pictures": out.scene.materials.iter().filter(|m| m.picture.is_some()).count(),
        "bytes": bytes.len(),
        "notes": out.notes,
    }))
}
