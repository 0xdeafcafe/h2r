//! `asset.*`: the browser's rows, its link views (Where used, Show
//! edits), thumbnails and Copy into a package
//! (docs/apps/studio/studio-redesign.md, "The browser"). The rows are
//! `app::assets`'s, the ones the browser panel reads.

use std::path::PathBuf;

use studio_proto::{code, method as m};

use super::{P, Reply, err};
use crate::App;
use crate::app::{Action, Refused};
use crate::app::assets::{self, AssetId, CreateAsset, Query, Root, ThumbRefusal};
use crate::app::content_tree::{self, ContentTree};
use crate::app::mods;
use crate::app::package_doc::{self, Refusal};
use ::workspace::SetLine;

/// The default row count of a list.
const DEFAULT_LIMIT: usize = 200;

fn asset(p: &P) -> Result<AssetId, agent_proto::RpcError> {
    AssetId::parse(p.str("asset")?).map_err(|e| err(code::INVALID_PARAMS, e))
}

/// [`asset`] for what reads its links. Whether a voice is one takes the
/// app: the user's own are not in the table.
fn linked(app: &App, p: &P) -> Result<AssetId, agent_proto::RpcError> {
    let id = asset(p)?;
    match &id {
        AssetId::Voice(v) if app.voice_name(v).is_none() => {
            Err(err(code::INVALID_PARAMS, format!("{v:?} is not a voice: voice.state lists them")))
        }
        _ => Ok(id),
    }
}

fn list(app: &mut App, p: &P) -> Reply {
    let root = match p.opt_str("root")? {
        None => Root::Tags,
        Some(r) => Root::parse(r).ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                format!("root: {r:?} is not tags, packages or live"),
            )
        })?,
    };
    let q = Query {
        root,
        package: p.opt_str("package")?.map(str::to_owned),
        kind: p.opt_str("kind")?.map(str::to_owned),
        map: p.opt_str("map")?.map(str::to_owned),
        text: p.opt_str("query")?.unwrap_or("").to_owned(),
        limit: p.opt_usize("limit")?.unwrap_or(DEFAULT_LIMIT),
    };
    // The Voices, Forge variants and Forge items kinds are read from the
    // data root.
    if let Some(listed) = app.kind_list(&q) {
        return listed.map_err(|e| err(code::REFUSED, e));
    }
    let set = assets::read_set(&app.data_root());
    assets::list(&app.tags_root(), &set, &q).map_err(|e| err(code::REFUSED, e))
}

/// `assets.tree`: the Content tree's model (`app::content_tree`) over the
/// tags tree and the packages on.
fn content_tree(app: &mut App, p: &P) -> Reply {
    let path = p.opt_str("path")?.unwrap_or("");
    let depth = p.opt_usize("depth")?.unwrap_or(1).min(16);
    let data = app.data_root();
    let set = assets::read_set(&data);
    let project = package_doc::target(&data);
    let rows = content_tree::listing(&app.tags_root(), &set, project.as_deref())
        .map_err(|e| err(code::REFUSED, e))?;
    let mut tree = ContentTree::new();
    let revision = content_tree::revision_of(&rows);
    tree.set_listing(rows, revision);
    tree.set_filter(p.opt_str("filter")?.unwrap_or(""));
    tree.describe(path, depth)
        .map_err(|e| err(code::INVALID_PARAMS, e))
}

fn thumb(app: &mut App, p: &P) -> Reply {
    let id = asset(p)?;
    let set = assets::read_set(&app.data_root());
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => app.data_root().join("thumbs").join(format!(
            "{}.png",
            p.str("asset")?.replace([':', '\\', '/'], "_")
        )),
    };
    let refuse = |e: ThumbRefusal| match e {
        ThumbRefusal::NoPicture(m) => err(code::NOT_YET, m),
        ThumbRefusal::Failed(m) => err(code::FAILED, m),
    };
    // A tag's picture is drawn (a bitmap of the open map), and written as
    // the PNG of the thumbnail the Browser shows.
    if let AssetId::Tag(_) = &id {
        let pic = app.thumb_picture(&id).map_err(refuse)?;
        let mut bytes = Vec::new();
        ::assets::png::write_rgba(&mut bytes, pic.width, pic.height, &pic.rgba)
            .map_err(|e| err(code::FAILED, e.to_string()))?;
        if let Some(dir) = out.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
        }
        let bytes = content::disc_mark::seal_png(&bytes).ok_or_else(|| err(code::FAILED, "The picture could not be marked"))?;
        std::fs::write(&out, &bytes)
            .map_err(|e| err(code::FAILED, format!("{}: {e}", out.display())))?;
        return Ok(serde_json::json!({
            "asset": p.str("asset")?,
            "path": out.display().to_string(),
            "bytes": bytes.len(),
            "width": pic.width,
            "height": pic.height,
            "source": app.shown_map_name(),
        }));
    }
    assets::thumb(&set, &id, &out).map_err(refuse)
}

fn copy(app: &mut App, p: &P) -> Reply {
    let package = package_or_target(app, p)?;
    let request = CreateAsset::Copy {
        asset: p.str("asset")?.to_owned(),
        to: p.opt_str("to")?.map(str::to_owned),
    };
    app.create_asset(request, &package).map_err(super::import::copy_error)
        .map(|v| super::packages::named(v, &package))
}

fn links(app: &mut App, p: &P) -> Reply {
    let id = linked(app, p)?;
    let l = app.asset_links(&id).map_err(|e| err(code::REFUSED, e))?;
    Ok(l.json(p.str("asset")?))
}

/// `asset.where_used` and `asset.edits`: the Browser's link view, set by
/// the window's own command, so the panel shows the rows answered.
fn browse(app: &mut App, p: &P, edits: bool) -> Reply {
    linked(app, p)?;
    let asset = p.str("asset")?.to_owned();
    let action = if edits {
        Action::ShowEdits { asset }
    } else {
        Action::WhereUsed { asset }
    };
    app.perform(action, false).map_err(|r| match r {
        Refused::Failed(e) => err(code::REFUSED, e),
        other => super::scenario::refused(other),
    })?;
    match &app.browse.view {
        Some(view) => Ok(view.json()),
        None => Err(err(code::FAILED, "the Browser took no view")),
    }
}

/// `asset.drop`: a source file into a package, as a file dropped on the
/// window goes into the one the Browser shows.
fn drop_file(app: &mut App, p: &P) -> Reply {
    let file = PathBuf::from(p.str("file")?);
    let kind = assets::DropKind::of(&file).ok_or_else(|| {
        err(
            code::INVALID_PARAMS,
            format!(
                "{} is not a source file (a .wav, a .png or a model .yaml); source.open opens a map",
                file.display()
            ),
        )
    })?;
    let package = package_or_target(app, p)?;
    let action = Action::DropFile {
        file: file.clone(),
        package: Some(package.clone()),
    };
    let log = app.perform(action, false).map_err(|r| match r {
        Refused::Failed(e) => err(code::REFUSED, e),
        other => super::scenario::refused(other),
    })?;
    app.sync_tabs();
    let tag = kind.tag(&file);
    Ok(serde_json::json!({
        "file": file.display().to_string(),
        "kind": kind.id(),
        "tag": app.own_path(Some(&package), &tag).unwrap_or(tag),
        "package": package,
        "front": app.front_doc().map(|d| app.doc_id(d)),
        "log": log,
    }))
}

/// `package`, else the edit target, else Unsorted (`scratch`): the one
/// rule a save follows (`App::save_package`).
pub(super) fn package_or_target(app: &App, p: &P) -> Result<String, agent_proto::RpcError> {
    super::packages::save_target(app, p.opt_str("package")?)
}

fn refuse(r: Refusal) -> agent_proto::RpcError {
    match r {
        Refusal::Params(m) => err(code::INVALID_PARAMS, m),
        Refusal::Refused(m) => err(code::REFUSED, m),
        Refusal::Failed(m) => err(code::FAILED, m),
    }
}

/// `set`: a list of `{path, value, from?}` lines.
fn set_lines(p: &P) -> Result<Option<Vec<SetLine>>, agent_proto::RpcError> {
    let Some(v) = p.get("set") else {
        return Ok(None);
    };
    let list = v.as_array().ok_or_else(|| {
        err(
            code::INVALID_PARAMS,
            "set is a list of {path, value, from?} lines",
        )
    })?;
    let mut out = Vec::new();
    for (i, line) in list.iter().enumerate() {
        let path = line.get("path").and_then(serde_json::Value::as_str).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("set[{i}]: path is a string"))
        })?;
        let value = line.get("value").ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("set[{i}]: value is required"))
        })?;
        let mut l = SetLine::from_json(path, value)
            .map_err(|e| err(code::INVALID_PARAMS, format!("set[{i}]: {e}")))?;
        if let Some(from) = line.get("from").filter(|f| !f.is_null()) {
            // The same value form as `value`: a line is made of `from` and
            // takes its value.
            let f = SetLine::from_json(path, from)
                .map_err(|e| err(code::INVALID_PARAMS, format!("set[{i}]: from: {e}")))?;
            l.from = Some(f.value);
        }
        out.push(l);
    }
    Ok(Some(out))
}

fn fork(app: &mut App, p: &P) -> Reply {
    let key = mods::parse_tag(p.str("tag")?).map_err(refuse)?;
    let map = p.str("map")?;
    let package = package_or_target(app, p)?;
    let set = set_lines(p)?;
    mods::fork(&app.data_root(), &package, &key, map, set).map_err(refuse).map(|v| super::packages::named(v, &package))
}

fn revert(app: &mut App, p: &P) -> Reply {
    let key = mods::parse_tag(p.str("tag")?).map_err(refuse)?;
    let package = package_or_target(app, p)?;
    mods::revert(&app.data_root(), &package, &key, p.opt_str("map")?).map_err(refuse).map(|v| super::packages::named(v, &package))
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::ASSET_FORK => fork(app, p),
        m::ASSET_REVERT => revert(app, p),
        m::ASSET_LIST => list(app, p),
        m::ASSETS_TREE => content_tree(app, p),
        m::ASSET_THUMB => thumb(app, p),
        m::ASSET_COPY => copy(app, p),
        m::ASSET_LINKS => links(app, p),
        m::ASSET_WHERE_USED => browse(app, p, false),
        m::ASSET_EDITS => browse(app, p, true),
        m::ASSET_DROP => drop_file(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}
