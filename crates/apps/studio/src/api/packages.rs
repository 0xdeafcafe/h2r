//! `package.*`: the package document (docs/apps/studio/agent-api/agent-api.md, "Packages";
//! docs/apps/studio/studio-redesign.md, "Studio's side"). The reads and writes
//! are `app::package_doc`'s; this file is the wire: params, the edit target
//! as the default `id`, and the paired game for `package.play`.

use std::time::Duration;

use agent_proto::{CallError, Client, RpcError};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{P, Reply, err};
use crate::App;
use crate::app::assets::read_set;
use crate::app::mods;
use crate::app::package_doc::{self as doc, BaseMap, Refusal};

pub(super) fn refuse(r: Refusal) -> RpcError {
    match r {
        Refusal::Params(m) => err(code::INVALID_PARAMS, m),
        Refusal::Refused(m) => err(code::REFUSED, m),
        Refusal::Failed(m) => err(code::FAILED, m),
    }
}

/// The package a save goes to (`App::save_package`): `package`, else the
/// edit target, else Unsorted (`scratch`), made when it is not there.
pub(super) fn save_target(app: &App, package: Option<&str>) -> Result<String, RpcError> {
    app.save_package(package).map_err(|why| err(code::FAILED, why))
}

/// `v` naming the package it was saved in: `package` added when the reply
/// has none, so a save that went to Unsorted answers `package: "scratch"`.
pub(super) fn named(mut v: Value, package: &str) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.entry("package").or_insert_with(|| Value::from(package));
    }
    v
}

/// `id`, else the edit target, else Unsorted (`scratch`), as a save goes.
fn id_or_target(app: &App, p: &P) -> Result<String, RpcError> {
    save_target(app, p.opt_str("id")?)
}

/// The maps a build starts from: `map` of the open source, or all of them.
fn bases(app: &App, map: Option<&str>) -> Result<Vec<BaseMap>, RpcError> {
    let source = app.source().ok_or_else(|| {
        err(
            code::NO_DOCUMENT,
            "no source is open: source.open takes a disc, a map or a folder of maps",
        )
    })?;
    let names: Vec<String> = match map {
        Some(name) => {
            if std::path::Path::new(name).file_name().and_then(|n| n.to_str()) != Some(name)
                || name.contains(['\\', ':']) {
                return Err(err(code::INVALID_PARAMS, "map must be a single map name"));
            }
            vec![name.to_owned()]
        }
        None => {
            let mut names = app.maps().to_vec();
            names.extend(app.mappack_maps().into_iter().filter(|n| app.is_mappack_map(n)));
            names
        }
    };
    let mut out = Vec::new();
    for name in names {
        let location = match app.mappack().filter(|p| p.has(&name) && app.is_mappack_map(&name)) {
            Some(pack) => pack.location(&name),
            None => source.location(&name),
        };
        match location {
            Ok((path, region)) => out.push(BaseMap { name, path, region }),
            Err(e) if map.is_some() => {
                return Err(err(code::INVALID_PARAMS, format!("map {name:?}: {e}")));
            }
            Err(_) => {}
        }
    }
    Ok(out)
}

fn value(p: &P) -> Value {
    p.0.get("value").cloned().unwrap_or(Value::Null)
}

fn build(app: &mut App, p: &P) -> Reply {
    let id = id_or_target(app, p)?;
    let map = p.opt_str("map")?;
    let bases = bases(app, map)?;
    if map.is_none() {
        let name = app.package_name(&id);
        app.past_before(&format!("{name} as it was built"));
    }
    let out = p.opt_str("out")?.map(std::path::PathBuf::from);
    let rows =
        doc::build(&app.data_root(), &id, &bases, map.is_none(), out.as_deref()).map_err(refuse)?;
    Ok(json!({ "id": id, "maps": rows }))
}

/// `package.diff`: the package's changes per asset, and with `map` the
/// conflict table's rows over that map. The rows are kept for Problems.
fn diff(app: &mut App, p: &P) -> Reply {
    let id = id_or_target(app, p)?;
    let map = p.opt_str("map")?;
    let bases = if app.source().is_some() {
        bases(app, map)?
    } else if map.is_some() {
        return Err(err(
            code::NO_DOCUMENT,
            "no source is open: source.open takes a disc, a map or a folder of maps",
        ));
    } else {
        Vec::new()
    };
    let (v, conflicts) = mods::diff(&app.data_root(), &id, &bases, map).map_err(refuse)?;
    if let Some(m) = map
        && v["built"] == true
    {
        app.problems.set_levels(m, conflicts);
    }
    Ok(v)
}

/// Preview the built map in Studio's game. An external pair loads from
/// its own package set after the boot-time content hashes are compared.
fn play(app: &mut App, p: &P) -> Reply {
    use agent_proto::Endpoint;
    use crate::play::launch::PackageMap;
    enum Destination {
        Own(PackageMap),
        Paired(Endpoint),
    }

    let id = p.str("id")?;
    let map = p.str("map")?;
    let destination = if app.pairing.resolver.may_launch().is_ok() {
        if app.pairing.link.is_none() || app.pairing.published.is_none() {
            return Err(err(code::REFUSED, "package preview needs the editor window or h2studio --serve"));
        }
        Destination::Own(PackageMap::new(map).map_err(|e| {
            let code = if e.kind() == std::io::ErrorKind::InvalidInput { code::INVALID_PARAMS } else { code::FAILED };
            err(code, format!("creating the preview map directory: {e}"))
        })?.with_package_id(id))
    } else {
        Destination::Paired(super::preview::paired(app)?.0)
    };
    let bases = bases(app, Some(map))?;
    let data = app.data_root();
    let out = match &destination {
        Destination::Own(preview) => Some(preview.dir()),
        Destination::Paired(_) => None,
    };
    let mut rows = doc::build(&data, id, &bases, false, out).map_err(refuse)?;
    let row = rows
        .pop()
        .ok_or_else(|| err(code::FAILED, "no map was built"))?;
    let problems: Vec<String> = row["problems"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if !problems.is_empty() {
        return Err(err(
            code::REFUSED,
            format!("{id} does not build {map}: {}", problems.join("; ")),
        ));
    }
    if row["touched"] != true {
        return Err(err(code::REFUSED, format!("{id} has no applicable changes on {map}")));
    }
    let endpoint = match destination {
        Destination::Own(preview) => {
            let game = super::game_link::enqueue(app, crate::play::pair::Request::StartPackage(preview))?;
            app.preview.focus_game = true;
            return Ok(json!({ "id": id, "map": map, "build": row, "game": game }));
        }
        Destination::Paired(endpoint) => endpoint,
    };
    let failed = |what: &str, e: CallError| match e {
        CallError::Rpc(e) => err(code::FAILED, format!("{what}: {}", e.message)),
        e => err(code::FAILED, format!("{what}: {e}")),
    };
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
    let ours = read_set(&data).content_hash.map(|h| h.to_string());
    if let Ok(theirs) = client.call(agent_proto::method::PACKAGES_LIST, Value::Null)
        && let (Some(theirs), Some(ours)) = (theirs["content_hash"].as_str(), ours.as_deref())
        && theirs != ours
    {
        return Err(err(
            code::REFUSED,
            format!(
                "the paired game read another package set at boot (content hash {theirs}, here {ours}): restart it, then play again"
            ),
        ));
    }
    let loaded = client
        .call(
            agent_proto::game_load::method::LOAD,
            json!({ "scenario": map }),
        )
        .map_err(|e| failed(agent_proto::game_load::method::LOAD, e))?;
    app.preview.focus_game = true;
    Ok(json!({ "id": id, "map": map, "build": row, "game": loaded }))
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    let result = handle(app, method, p);
    if result.is_ok()
        && matches!(
            method,
            m::PACKAGE_NEW | m::PACKAGE_SET | m::PACKAGE_PATCH_ADD | m::PACKAGE_ITEM_ADD | m::PACKAGE_ITEM_SET
                | m::PACKAGE_ITEM_REMOVE | m::PACKAGE_TARGET | m::PACKAGE_ENABLE | m::PACKAGE_ORDER
                | m::PACKAGE_CHECK | m::PACKAGE_MOVE | m::PACKAGE_IMPORT | m::PACKAGE_PICTURE
        )
    {
        // The window's cached set (names, the bar's label) reads the write
        // now, not when the folder watch next ticks.
        app.packages_changed();
        app.refresh_package_document();
        if method == m::PACKAGE_CHECK {
            app.refresh_problems(Some("package"));
        }
    }
    result
}

fn handle(app: &mut App, method: &str, p: &P) -> Reply {
    let data = app.data_root();
    match method {
        m::PACKAGE_LIST => Ok(doc::list(&data)),
        m::PACKAGE_READ => {
            doc::read_with(&data, p.str("id")?, Some(&app.tags_root())).map_err(refuse)
        }
        m::PACKAGE_NEW => doc::new(&data, p.str("id")?, p.str("name")?).map_err(refuse),
        m::PACKAGE_SET => doc::set(&data, p.str("id")?, p.str("path")?, &value(p)).map_err(refuse),
        m::PACKAGE_PATCH_ADD => {
            let tag = p.str("tag")?;
            let path = p.str("path")?;
            let maps = serde_json::from_value(p.get("maps").cloned().unwrap_or(Value::Null))
                .map_err(|e| err(code::INVALID_PARAMS, format!("maps: {e}")))?;
            let doc = app.shown_tags();
            let id = crate::app::tag_api::find_tag(doc, tag)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("no tag {tag:?} in the open document")))?;
            let mut edit = crate::app::edit_lines::of_tag(doc, id)
                .ok_or_else(|| err(code::REFUSED, format!("{tag} has no changed fields to package")))?;
            edit.set.retain(|line| line.path == path);
            if edit.set.len() != 1 {
                return Err(err(code::REFUSED, format!("{path} must name one changed field of {tag}")));
            }
            doc::put_field_patch(&data, p.str("id")?, p.opt_str("name")?, edit, maps).map_err(refuse)
        }
        m::PACKAGE_ITEM_ADD => {
            let id = id_or_target(app, p)?;
            let item = p.get("item").filter(|i| i.is_object()).ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    "item is an object: {kind, source?, inputs?, tag?, maps?}",
                )
            })?;
            doc::item_add(&data, &id, item, p.opt_usize("at")?).map_err(refuse)
        }
        m::PACKAGE_ITEM_SET => {
            let id = id_or_target(app, p)?;
            doc::item_set(&data, &id, p.usize("index")?, p.str("path")?, &value(p)).map_err(refuse)
        }
        m::PACKAGE_ITEM_REMOVE => {
            let id = id_or_target(app, p)?;
            doc::item_remove(&data, &id, p.usize("index")?).map_err(refuse)
        }
        m::PACKAGE_TARGET => {
            let r = doc::edit_target(&data, p.opt_str("id")?, p.bool("clear")?).map_err(refuse);
            app.packages_changed();
            r
        }
        m::PACKAGE_ENABLE => {
            let on = p
                .get("on")
                .and_then(Value::as_bool)
                .ok_or_else(|| err(code::INVALID_PARAMS, "on is true or false"))?;
            let id = p.str("id")?;
            let mut v = doc::enable(&data, id, on).map_err(refuse)?;
            app.packages_changed();
            v["effect"] = app.changed_package(id);
            Ok(v)
        }
        m::PACKAGE_MOVE => {
            let by = p
                .get("by")
                .and_then(Value::as_i64)
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| err(code::INVALID_PARAMS, "by is a whole number of places"))?;
            app.stack_move(p.str("id")?, by).map_err(|e| err(code::REFUSED, e))
        }
        m::PACKAGE_STACK => Ok(app.stack_json()),
        m::PACKAGE_IMPORT_CHECK => app
            .import_read(std::path::Path::new(p.str("path")?))
            .map_err(|e| err(code::REFUSED, e)),
        m::PACKAGE_IMPORT => {
            if let Some(path) = p.opt_str("path")? {
                app.import_read(std::path::Path::new(path))
                    .map_err(|e| err(code::REFUSED, e))?;
            }
            let replace = p.get("replace").and_then(Value::as_bool).unwrap_or(false);
            app.import_apply(replace).map_err(|e| err(code::REFUSED, e))
        }
        m::PACKAGE_ORDER => {
            let ids: Vec<String> = p
                .get("ids")
                .and_then(Value::as_array)
                .ok_or_else(|| err(code::INVALID_PARAMS, "ids is a list of package ids"))?
                .iter()
                .map(|v| {
                    v.as_str().map(str::to_owned).ok_or_else(|| {
                        err(
                            code::INVALID_PARAMS,
                            format!("ids: {v} is not a package id"),
                        )
                    })
                })
                .collect::<Result<_, _>>()?;
            doc::order(&data, &ids).map_err(refuse)
        }
        m::PACKAGE_CHECK => {
            let id = id_or_target(app, p)?;
            doc::check_with(&data, &id, Some(&app.tags_root())).map_err(refuse)
        }
        m::PACKAGE_DIFF => diff(app, p),
        m::PACKAGE_BUILD => build(app, p),
        m::PACKAGE_PLAY => play(app, p),
        m::PACKAGE_EXPORT => {
            if p.str("id")? == crate::app::patch_store::SCRATCH {
                return Err(err(code::REFUSED, crate::app::patch_store::UNSORTED_OFF));
            }
            let out = std::path::Path::new(p.str("out")?);
            super::docs::outside_git(out)?;
            if out.extension().is_some_and(|x| x.eq_ignore_ascii_case(::workspace::h2pkg::EXT)) {
                let id = p.str("id")?;
                let path = app.export_h2pkg(id, Some(out)).map_err(|e| err(code::REFUSED, e))?;
                let read = std::fs::read(&path).unwrap_or_default();
                let files = ::workspace::h2pkg::unpack(&read).map_or(0, |f| f.len());
                return Ok(json!({"id": id, "out": path, "files": files, "bytes": read.len()}));
            }
            doc::export(&data, &app.tags_root(), p.str("id")?, out).map_err(refuse)
        }
        m::PACKAGE_PICTURE => {
            let id = p.str("id")?;
            let (file, view, clear) = (p.opt_str("file")?, p.bool("view")?, p.bool("clear")?);
            let from = match (file, view, clear) {
                (Some(file), false, false) => Some(std::path::PathBuf::from(file)),
                (None, true, false) => {
                    if app.loaded_map().is_none() {
                        return Err(err(code::NO_DOCUMENT, "Open a map first: the picture is what its view shows"));
                    }
                    Some(super::preview_picture(app).map_err(|why| err(code::REFUSED, why))?)
                }
                (None, false, true) => None,
                _ => return Err(err(code::INVALID_PARAMS, "pass one of file, view: true or clear: true")),
            };
            doc::picture(&data, id, from.as_deref()).map_err(refuse)
        }
        m::PACKAGE_SHARE_CHECK => Ok(app.share_check(p.str("id")?).0.json()),
        m::PACKAGE_SHARE => {
            let id = p.str("id")?;
            let done = app.share_now(id).map_err(|why| err(code::REFUSED, why))?;
            Ok(json!({"id": id, "package_id": done.package_id, "name": done.name, "created": done.created}))
        }
        m::PACKAGE_SHARE_WORDS => {
            let id = p.str("id")?;
            let done = app.share_words_now(id).map_err(|why| err(code::REFUSED, why))?;
            let sent: Vec<_> = done.words.iter().map(|part| part.word()).collect();
            Ok(json!({"id": id, "package_id": done.package_id, "name": done.name, "sent": sent}))
        }
        m::PACKAGE_SHARED => app.shared(p.str("id")?).map_err(|why| err(code::REFUSED, why)),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}
