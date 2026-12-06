//! `project.*` and `edits.*` (docs/apps/studio/agent-api/agent-api.md, "Projects and edit
//! files"): the tag workspace's projects and edit files over the tree
//! (docs/tools/workspace/tag-workspace.md, "Projects", "Edits are data"),
//! registered in [`super::seams`]. Each call reads the files again, so an
//! edit file changed in an editor or by `h2 tags edits set` is what the
//! next call sees. `project.play` loads the build in the paired game
//! through its `maps.load`. After `project.build`, `doc.open {package}`
//! opens the written map in Studio.
//!
//! The roots are the `tags_root` setting (the tree), the data root, and the
//! checkout Studio was built from (the packages `content/*/`,
//! `assets/tag-edits/`); a project is a package's `map` item. The kits a project can name are
//! `workspace::stage::project_kit::KITS`.
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client};
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use workspace::edits;
use workspace::project::{self, ProjectError, Roots};
use workspace::project_build::{self, Tools};

use super::{MethodDef, P, Provider, Reply, err};
use crate::App;

/// The projects provider.
#[derive(Default)]
pub struct Projects;

const METHODS: &[MethodDef] = &[
    MethodDef {
        name: m::PROJECT_LIST,
        summary: "Every project: each map item (a level) of the packages content/*/ in the checkout, then <data>/packages/*/, with its name, level (<package>/<name>, which `project` takes), mode, base, package and item, or why the package or its map.toml does not read; and `packages`: each package with its levels and the shared edit files and import layers its project.toml gives every level",
        params: "{}",
        result: r#"{"projects":"[{name,path,origin,package,item,level,mode,base,error}]","packages":"[{package,path,origin,levels,shared_edits,shared_imports,error}]"}"#,
        example: "null",
        planned: None,
    },
    MethodDef {
        name: m::PROJECT_READ,
        summary: "What a project (a map's name, or a package directory with one map item) resolves to: its layers top first (edits, authored, import, tree), its edit files and the tags they name, the authored tags, its kits with their fingerprints, where a fresh project's scenario comes from, and every problem that would stop its build. Nothing is written. `closure` walks a fresh project's closure for the lossy tags that refuse it",
        params: r#"{"project":"string","level?":"string","closure?":"boolean"}"#,
        result: r#"{"project":"object","file":"path","package":"string","item":"integer","origin":"git|local","layers":"[{kind,name,path}]","authored":"[string]","edit_files":"[string]","edited":"[string]","kits":"[{name,fingerprint,missing}]","scenario_from":"layers|kit|null","lossy":"[string]|null","problems":"[string]"}"#,
        example: r#"{"project":"stage"}"#,
        planned: None,
    },
    MethodDef {
        name: m::PROJECT_BUILD,
        summary: "Build a project (a level) from the tree, its layers (the authored layer generated under <data>/workspace/generated/), its edit files, its kits and the other items the map takes, and write its map package <data>/maps/<name>/ with receipt.json; onto adds the tags the base lacks; any problem stops it with its message (an edit's file and line, a lossy or missing tag by name). A package with several levels and no `level` builds each, one by one: the answer is `levels`, one row per level with its own result or error (a level that fails does not stop the others); the package's shared edit files apply to every level, and a level the shared edit does not reach gives its last output",
        params: r#"{"project":"string","level?":"string"}"#,
        result: r#"{"dir?":"path (one level)","map_id?":"string","file?":"string","unchanged?":"boolean","took_ms?":"integer","receipt?":"{key,project,package,item,shared_edit_files,mode,base,layers,authored,edit_files,edited,overrides,kits,closure,rebuilt,added,taken,file_size,memory_size,memory_max}","package?":"string (a multi-level package with no level)","ok?":"boolean","levels?":"[{level,item,ok,took_ms,dir,map_id,file,unchanged,receipt,cache,error}]"}"#,
        example: r#"{"project":"stage"}"#,
        planned: None,
    },
    MethodDef {
        name: m::PROJECT_PLAY,
        summary: "Build and write a project as project.build does, then load its map package in the paired game by its map id (the game's maps.load, which installs a package written while it runs). Refused with no paired game, before anything is built",
        params: r#"{"project":"string","level?":"string"}"#,
        result: r#"{"dir":"path","map_id":"string","file":"string","unchanged":"boolean","took_ms":"integer","game":"object (maps.load's answer)"}"#,
        example: r#"{"project":"stage"}"#,
        planned: None,
    },
    MethodDef {
        name: m::EDITS_LIST,
        summary: "Every edit file: assets/tag-edits/*.yaml in the checkout, then <data>/workspace/edits/*.yaml, each with its entries, the tags it edits, and what does not parse or check",
        params: "{}",
        result: r#"{"files":"[{name,origin,path,entries,tags,problems}]"}"#,
        example: "null",
        planned: None,
    },
    MethodDef {
        name: m::EDITS_CHECK,
        summary: "Apply every edit file of a project over its layers once: each problem with its file, line and tag (a tag no layer holds, a dead path, a stale was, a from the field does not hold), and the fields two files set",
        params: r#"{"project":"string","level?":"string"}"#,
        result: r#"{"project":"string","files":"[string]","edited":"[string]","problems":"[{file,line,tag,why}]","overrides":"[{tag,path,earlier,later}]"}"#,
        example: r#"{"project":"stage"}"#,
        planned: None,
    },
    MethodDef {
        name: m::EDITS_SET,
        summary: "Write one set line into local edit file `file` (<data>/workspace/edits/<file>.yaml, made when missing), replacing the line for the same field of the file's entry for `tag`; `project` records the tag's hash under its layers as the entry's was",
        params: r#"{"file":"string","tag":"string (group:path)","path":"string","value":"any","project?":"string"}"#,
        result: r#"{"file":"string","path":"path","line":"integer","replaced":"boolean","was":"string|null"}"#,
        example: r#"{"file":"example","tag":"jpt!:objects\\weapons\\sample","path":"damage_lower_bound","value":12.5}"#,
        planned: None,
    },
];

impl Provider for Projects {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let roots = app.project_roots();
        Some(match method {
            m::PROJECT_LIST => Ok(json!({
                "projects": project::list(&roots),
                "packages": project::list_packages(&roots),
            })),
            m::PROJECT_READ => read(&roots, &p),
            m::PROJECT_BUILD => {
                let result = build(&roots, &p);
                if result.is_ok() {
                    app.refresh_packages();
                    app.game_maps_stale = true;
                }
                result
            }
            m::PROJECT_PLAY => play(app, &roots, &p),
            m::EDITS_LIST => {
                let files = edits::list(roots.checkout.as_deref(), &roots.workspace());
                Ok(json!({ "files": files }))
            }
            m::EDITS_CHECK => check(&roots, &p),
            m::EDITS_SET => set(&roots, &p),
            _ => return None,
        })
    }
}

pub(super) fn tools() -> Tools<'static> {
    Tools {
        kits: workspace::stage::project_kit::KITS,
        keep: workspace::stage::project_kit::KEEP,
    }
}

/// What `project` and `level` name together: `<project>/<level>`.
fn which_of(p: &P) -> Result<String, agent_proto::RpcError> {
    let which = p.str("project")?;
    Ok(match p.opt_str("level")? {
        Some(level) => format!("{which}/{level}"),
        None => which.to_owned(),
    })
}

fn load(roots: &Roots, p: &P) -> Result<project::ProjectFile, agent_proto::RpcError> {
    let which = which_of(p)?;
    project::load(roots, &which).map_err(|e| err(code::INVALID_PARAMS, e.to_string()))
}

fn failed(e: ProjectError) -> agent_proto::RpcError {
    err(code::FAILED, e.to_string())
}

/// A result as JSON (a macro: this crate names no `serde` trait).
macro_rules! to_json {
    ($v:expr) => {
        serde_json::to_value($v).map_err(|e| err(code::FAILED, e.to_string()))
    };
}

fn read(roots: &Roots, p: &P) -> Reply {
    let file = load(roots, p)?;
    let closure = p.bool("closure")?;
    to_json!(&project_build::describe(roots, &file, &tools(), closure))
}

/// A project built and written: what `project.build`, `project.play` and
/// `doc.open {project}` share.
pub(super) struct Made {
    pub built: project_build::Built,
    pub wrote: project_build::Wrote,
    pub took_ms: u64,
}

/// Build the project `p.project` names and write its map package.
pub(super) fn build_and_write(roots: &Roots, p: &P) -> Result<Made, agent_proto::RpcError> {
    build_and_write_with(roots, p, &[])
}

/// [`build_and_write`] with `kits` after the project's own: the build the
/// content stage makes of its content (`stage.open {content}`). A kit the
/// build does not have is an error naming it (`project_build::Tools`).
pub(super) fn build_and_write_with(
    roots: &Roots,
    p: &P,
    kits: &[String],
) -> Result<Made, agent_proto::RpcError> {
    let mut file = load(roots, p)?;
    for kit in kits {
        if !file.project.kits.contains(kit) {
            file.project.kits.push(kit.clone());
        }
    }
    let started = Instant::now();
    let built = project_build::build(roots, &file, &tools()).map_err(failed)?;
    let wrote = project_build::write(roots, &built).map_err(failed)?;
    Ok(Made {
        built,
        wrote,
        took_ms: started.elapsed().as_millis() as u64,
    })
}

pub(super) fn build(roots: &Roots, p: &P) -> Reply {
    build_with(roots, p, &[])
}

/// The package `p.project` names when it has several levels and `p` names
/// none: `project.build` of it builds each.
fn package_to_fan_out(roots: &Roots, p: &P) -> Result<Option<String>, agent_proto::RpcError> {
    if p.has("level") {
        return Ok(None);
    }
    let which = p.str("project")?;
    if project::load(roots, which).is_ok() {
        return Ok(None);
    }
    Ok(match project::levels(roots, which) {
        Ok(levels) if levels.len() > 1 => Some(which.to_owned()),
        _ => None,
    })
}

/// `project.build` of every level of `package`, one row each.
fn build_package(roots: &Roots, package: &str) -> Reply {
    let rows = project_build::build_levels(roots, package, &tools()).map_err(failed)?;
    let ok = rows.iter().all(|l| l.result.is_ok());
    let levels: Vec<Value> = rows
        .into_iter()
        .map(|l| match l.result {
            Ok((built, wrote)) => json!({
                "level": l.level,
                "item": l.item,
                "ok": true,
                "took_ms": l.took_ms,
                "dir": wrote.dir,
                "map_id": wrote.map_id,
                "file": wrote.file,
                "unchanged": wrote.unchanged,
                "receipt": built.receipt,
                "cache": built.cache,
            }),
            Err(e) => json!({
                "level": l.level,
                "item": l.item,
                "ok": false,
                "took_ms": l.took_ms,
                "error": e.to_string(),
            }),
        })
        .collect();
    Ok(json!({ "package": package, "ok": ok, "levels": levels }))
}

/// `project.build` of `p.project` with `kits` added (see
/// [`build_and_write_with`]).
pub(super) fn build_with(roots: &Roots, p: &P, kits: &[String]) -> Reply {
    if kits.is_empty()
        && let Some(package) = package_to_fan_out(roots, p)?
    {
        return build_package(roots, &package);
    }
    let made = build_and_write_with(roots, p, kits)?;
    Ok(json!({
        "dir": made.wrote.dir,
        "map_id": made.wrote.map_id,
        "file": made.wrote.file,
        "unchanged": made.wrote.unchanged,
        "took_ms": made.took_ms,
        "receipt": made.built.receipt,
        "cache": made.built.cache,
    }))
}

/// `project.play`: the pairing first, so nothing is built for no game;
/// then the build, then the game's `maps.load` by the package's map id
/// (docs/tools/workspace/tag-workspace.md, "Running built maps in the game").
fn play(app: &App, roots: &Roots, p: &P) -> Reply {
    let (endpoint, _) = super::preview::paired(app).map_err(|e| {
        err(
            e.code,
            format!("project.play loads the build in the paired game: {}", e.message),
        )
    })?;
    let made = build_and_write(roots, p)?;
    let mut client = Client::connect_with_timeout(&endpoint, Some(Duration::from_secs(5)))
        .map_err(|e| {
            err(
                code::FAILED,
                format!("connecting to the paired game at {endpoint}: {e}"),
            )
        })?;
    client
        .set_timeout(Some(Duration::from_secs(60)))
        .map_err(|e| err(code::FAILED, format!("{endpoint}: {e}")))?;
    let method = agent_proto::method::MAPS_LOAD;
    let game = client
        .call(method, json!({ "map_id": made.wrote.map_id }))
        .map_err(|e| match e {
            CallError::Rpc(e) => err(code::FAILED, format!("{method}: {}", e.message)),
            e => err(code::FAILED, format!("{method}: {e}")),
        })?;
    Ok(json!({
        "dir": made.wrote.dir,
        "map_id": made.wrote.map_id,
        "file": made.wrote.file,
        "unchanged": made.wrote.unchanged,
        "took_ms": made.took_ms,
        "game": game,
    }))
}

fn check(roots: &Roots, p: &P) -> Reply {
    let file = load(roots, p)?;
    to_json!(&project::check_edits(roots, &file).map_err(failed)?)
}

fn set(roots: &Roots, p: &P) -> Reply {
    let name = p.str("file")?;
    let tag = p.str("tag")?;
    let path = p.str("path")?;
    // `null` is a value here (a string ID or a reference cleared).
    let value =
        p.0.get("value")
            .ok_or_else(|| err(code::INVALID_PARAMS, "value is required"))?;
    let was = match p.opt_str("project")? {
        None => None,
        Some(_) => {
            let file = load(roots, p)?;
            let key = edits::parse_key(tag).map_err(|e| err(code::INVALID_PARAMS, e))?;
            Some(project::was_of(roots, &file, &key).map_err(failed)?)
        }
    };
    let wrote = edits::set_line(&roots.workspace(), name, tag, path, value, was)
        .map_err(|e| err(code::REFUSED, e))?;
    to_json!(&wrote)
}
