//! `blockout.gauges`, `.measure`, `.get` and `.build` (docs/apps/studio/blockout.md,
//! "Interfaces"): the player's and the vehicles' sizes read from the open
//! disc's base map, a brush's size judged against them, a package's
//! `blockout.yaml`, and its build into the map.
//!
//! The gauges are read from the tags of the base the level is built over
//! (`starter_map::open`, `blockout_build::Gauges::read`), never from a
//! figure in the repository; a gauge a tag cannot give (gravity, the step,
//! a vehicle's width and turn) is `null` with what it needs, until a game
//! measures it and the caller passes `measured`.
//!
//! The document lives in the package: `<data>/maps/<map>/sources/<map>/
//! blockout.yaml`, written by `map.new` and `blockout.build`.

use std::path::PathBuf;

use agent_proto::RpcError;
use blockout_build::{Document, Form, Gauges, Measured, gauges};
use forge_shapes::Shape;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

/// The `blockout.*` methods that read and build a level's brushes.
pub struct BlockoutDoc;

impl Provider for BlockoutDoc {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::BLOCKOUT_GAUGES,
                "The gauges a block-out is judged against, read from the base map of the open Halo 2 source (default: the new-map template's base and multiplayer biped): the biped's stand, crouch and width, its slope limit, each default vehicle's bounding diameter (Warthog, Ghost, Scorpion; those the base holds), and every gauge a tag cannot give as `null` with `needs`: the step, the jump up and across (they need gravity), each vehicle's width, height and turn. `measured` gives what a running game measured ({gravity (world units per second squared), step, vehicles: {name: {width, height, turn}}}, world units) and the gauges that follow from it are computed. Lengths are block-out units (a hundredth of a world unit) with `metres`. `at` adds the World's `overlay`: the figures stood at that point and the ring of the jump's reach (world units). REFUSED when no source is open or it lacks the base; FAILED when the base lacks the biped",
                r#"{"base?":"string (a disc map; default the template's)","biped?":"string (tag path)","measured?":"{gravity?,step?,vehicles?}","at?":"[x,y,z] world units"}"#,
                r#"{"base":"string","biped":"string","gauges":"[{name,value:number|null,unit,metres:number|null,source,needs:string|null}]","vehicles":"[string]","overlay?":"{figures:[{name,size,at}],rings:[{name,radius,at}]}"}"#,
                "{}",
            ),
            def(
                m::BLOCKOUT_MEASURE,
                "A brush's size as verdict rows (the THIS BRUSH rows of the bench): its top against the crouch and stand heights, whether a jump clears it, whether the Chief fits its narrowest side, a ramp's slope against the walkable limit, and each vehicle's fit. Give `id` (a brush of the package's blockout.yaml) or `shape` and `size`. A verdict that needs a gauge not yet measured has `ok` null and says so; the gauges are those of `blockout.gauges` (same `base`, `biped` and `measured`). REFUSED as `blockout.gauges`; NO_DOCUMENT when `id` is given and there is no document",
                r#"{"id?":"string (a brush)","map?":"string (a package; default the open one)","shape?":"string","size?":"[x,y,z] units","base?":"string","biped?":"string","measured?":"{gravity?,step?,vehicles?}"}"#,
                r#"{"id?":"string","shape":"string","size":"[x,y,z]","verdicts":"[{row:string,ok:boolean|null}]"}"#,
                r#"{"shape":"ramp","size":[512,256,128]}"#,
            ),
            def(
                m::BLOCKOUT_GET,
                "A package's block-out document, `sources/<map>/blockout.yaml`: the grid, the level's materials and the brushes (id, shape, size in units, `at` in world units, yaw, form `structure`, `piece`, `clip` or `cut`, faces, group), and the counts by form. Needs no disc. NO_DOCUMENT when the package has none",
                r#"{"map?":"string (a package; default the open one)"}"#,
                r#"{"map":"string","path":"string","document":"{map,base,grid,materials?,brushes}","counts":"{structure,piece,clip,cut}"}"#,
                "{}",
            ),
            def(
                m::BLOCKOUT_BUILD,
                "Builds the package's blockout.yaml into its map: the brushes become the level's structure BSP (cuts subtracted, faces inside another brush not drawn, lit by the template's sun and sky), their collision compiled and merged into the level's, and the template's spawns, flags and crates placed over it, as map.new does. The package is replaced (the map's placements are the template's again). Waits for the build; the receipt is the new report's `structure` (brush counts, faces, buried faces, triangles, collision surfaces, materials, `problems`: what collision_build::verify::check says of the merged level, empty when it passes), and `imported` when the package's structure is an imported mesh (structure.import), which the rebuild keeps. A running game is not reloaded. REFUSED when no source is open, the package was not made by map.new, a build is running, or a material is not picked; NO_DOCUMENT when there is no document; FAILED when the build fails, naming the brush",
                r#"{"map?":"string (a package; default the open one)","template?":"courtyard|empty|range (default: the one the package was made from)"}"#,
                r#"{"map":"string","dir":"string","map_id":"string","scenario":"string","opened":"boolean","structure":"{version,structure_brushes,clip_brushes,cut_brushes,piece_brushes,solids,faces,buried,triangles,collision_surfaces,materials,problems}","imported":"object|null (the import's report when the package's structure is an imported mesh)"}"#,
                "{}",
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::BLOCKOUT_GAUGES => Some(gauges_call(app, &p)),
            m::BLOCKOUT_MEASURE => Some(measure(app, &p)),
            m::BLOCKOUT_GET => Some(get(app, &p)),
            m::BLOCKOUT_BUILD => Some(build(app, &p)),
            _ => None,
        }
    }
}

fn invalid(msg: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, msg)
}

/// The gauges of the open source's base, and the base and biped they came
/// from.
fn read_gauges(app: &App, p: &P) -> Result<(Gauges, String, String), RpcError> {
    let t = starter_map::Template::builtin().map_err(|e| err(code::FAILED, e.to_string()))?;
    let base = p
        .opt_str("base")?
        .unwrap_or(t.multiplayer.base.as_str())
        .to_owned();
    let biped = p
        .opt_str("biped")?
        .unwrap_or(t.multiplayer.biped.as_str())
        .to_owned();
    let measured: Measured = match p.get("measured") {
        None => Measured::default(),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| invalid(format!("measured: {e}")))?,
    };
    let disc = app.base_disc(&base).map_err(|e| err(code::REFUSED, e))?;
    let read = starter_map::open(&base, &*disc, |src| {
        Gauges::read(src, &biped, &gauges::VEHICLES)
            .map_err(|e| starter_map::Error::Base(e.to_string()))
    })
    .map_err(|e| err(code::FAILED, e.to_string()))?;
    Ok((read.measured(measured), base, biped))
}

/// The gauges of the template's base and biped, with nothing measured
/// (what block-out mode draws): the reason they cannot be read, as text.
pub(crate) fn default_gauges(app: &App) -> Result<Gauges, String> {
    let none = json!({});
    read_gauges(app, &P(&none)).map(|(g, _, _)| g).map_err(|e| e.message)
}

fn gauges_call(app: &mut App, p: &P) -> Reply {
    let at = p.opt_vec3("at")?;
    let (g, base, biped) = read_gauges(app, p)?;
    let mut out = json!({
        "base": base,
        "biped": biped,
        "gauges": g.rows(),
        "vehicles": g.vehicles.iter().map(|v| v.name.clone()).collect::<Vec<_>>(),
    });
    if let Some(at) = at {
        out["overlay"] = json!(gauges::overlay(&g, at));
    }
    Ok(out)
}

/// `[x, y, z]` of units.
fn size_of(p: &P) -> Result<[u16; 3], RpcError> {
    let v = p
        .get("size")
        .ok_or_else(|| invalid("size: required with shape"))?;
    let a = v
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| invalid(format!("size: [x, y, z] in units, not {v}")))?;
    let mut out = [0u16; 3];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| invalid(format!("size: whole units from 0 to 65535, not {x}")))?;
    }
    Ok(out)
}

fn measure(app: &mut App, p: &P) -> Reply {
    let (id, shape, size) = match p.opt_str("id")? {
        Some(id) => {
            if p.has("shape") || p.has("size") {
                return Err(invalid("id: give a brush or a shape with its size, not both"));
            }
            let (_, _, doc) = load(app, p.opt_str("map")?)?;
            let b = doc
                .brush(id)
                .ok_or_else(|| invalid(format!("id: no brush {id:?} in the document")))?;
            (Some(id.to_owned()), b.shape, b.size)
        }
        None => {
            let name = p.str("shape")?;
            let shape = Shape::from_name(name)
                .ok_or_else(|| invalid(format!("shape: no such shape {name:?}")))?;
            (None, shape, size_of(p)?)
        }
    };
    let (g, _, _) = read_gauges(app, p)?;
    let mut out = json!({
        "shape": shape.name(),
        "size": size,
        "verdicts": gauges::verdicts(&g, shape, size),
    });
    if let Some(id) = id {
        out["id"] = json!(id);
    }
    Ok(out)
}

/// The package named (default the open one), its directory and its
/// document.
pub(crate) fn load(app: &App, map: Option<&str>) -> Result<(String, PathBuf, Document), RpcError> {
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
    let path = dir
        .join("sources")
        .join(&name)
        .join(starter_map::BLOCKOUT_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        err(
            code::NO_DOCUMENT,
            format!("{}: {e}; a package made by map.new has one", path.display()),
        )
    })?;
    let doc = Document::parse(&text)
        .map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
    Ok((name, dir, doc))
}

fn get(app: &mut App, p: &P) -> Reply {
    let (name, dir, doc) = load(app, p.opt_str("map")?)?;
    let count = |f: Form| doc.of_form(f).count();
    Ok(json!({
        "map": name,
        "path": dir
            .join("sources")
            .join(&name)
            .join(starter_map::BLOCKOUT_FILE)
            .display()
            .to_string(),
        "document": &doc,
        "counts": {
            "structure": count(Form::Structure),
            "piece": count(Form::Piece),
            "clip": count(Form::Clip),
            "cut": count(Form::Cut),
            "water": count(Form::Water),
        },
    }))
}

fn build(app: &mut App, p: &P) -> Reply {
    let (name, dir, doc) = load(app, p.opt_str("map")?)?;
    let report_path = dir.join("report.json");
    let report: Value = std::fs::read(&report_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| {
            err(
                code::REFUSED,
                format!(
                    "{}: no report.json; blockout.build rebuilds a map made by map.new",
                    dir.display()
                ),
            )
        })?;
    let kind = starter_map::Kind::parse(report["kind"].as_str().unwrap_or("multiplayer"))
        .map_err(|e| err(code::REFUSED, e.to_string()))?;
    let title = report["title"].as_str().unwrap_or(&name).to_owned();
    let template_name = p
        .opt_str("template")?
        .or(report["template"].as_str())
        .unwrap_or("courtyard")
        .to_owned();
    let template = starter_map::Template::named(&template_name)
        .map_err(|e| invalid(format!("template: {e}")))?
        .with_structure(doc);
    let mesh = starter_map::load_mesh(&dir, &name).map_err(|e| err(code::FAILED, e.to_string()))?;
    app.start_new_map_mesh(&title, kind, true, template, mesh, true)
        .map_err(|e| err(code::REFUSED, e))?;
    app.wait_new_map();
    if let Some(e) = app.new_map_error() {
        let refused = e.contains("already exists") || e.contains("Git checkout") || e.contains("not picked");
        return Err(err(if refused { code::REFUSED } else { code::FAILED }, e.to_owned()));
    }
    let w = app
        .new_map_written()
        .ok_or_else(|| err(code::FAILED, "the build wrote nothing"))?
        .clone();
    let fresh: Value = std::fs::read(w.dir.join("report.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let opened = app.opened_package().is_some_and(|k| {
        w.dir
            .file_name()
            .is_some_and(|d| d.to_string_lossy() == k)
    });
    Ok(json!({
        "map": w.name,
        "dir": w.dir.display().to_string(),
        "map_id": w.map_id,
        "scenario": w.scenario,
        "opened": opened,
        "structure": fresh["structure"],
        "imported": fresh["imported"],
    }))
}
