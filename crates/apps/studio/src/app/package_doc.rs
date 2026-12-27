//! The package document (docs/apps/studio/studio-redesign.md, "Packages" and
//! "Studio's side"): what `package.*` reads and writes. A package is a
//! folder under `<data>/packages/<id>/` with a `package.toml`, its files and
//! a `package.lock`; the user's order and what is off are
//! `<data>/packages/set.toml`; the edit target is `<data>/packages/target.txt`.
//!
//! Every write goes through one path: the new manifest is written, read back
//! with its files (`Loaded::from_dir`), put in the set (`content::package::Set`,
//! which keeps the always-on rule and refuses a cycle), and only then locked.
//! A manifest the set refuses is put back as it was.
//!
//! The built-in packages (`boot::packages::baked`) are read and listed; they
//! are never written.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ::workspace::one_level::{self, LevelRow};
use ::workspace::{Loaded, Target, build_map, scope_of};
use content::package::{Item, Kind, LOCK_FILE, MANIFEST_FILE, MapScope, Maps};
use serde_json::{Value, json};

mod closure;
pub(super) use closure::build_packages;
use closure::closure;
mod sources;
pub(super) use sources::{item_tag, put_after_sounds, put_sound, sound_maps};
use sources::{free_source, put_source};
mod files;
pub(super) use files::{Moved, move_files, relock};
pub(super) use files::{keep_item, sound_sources, tag_sources};
pub use files::{Refusal, ensure_items, ensure_unsorted, item_file, loaded, loaded_local, local_dir, new, package_dir, put_item_file};
use files::Refusal::{Failed, Params, Refused};
use files::{Res, Wrote, changed, commit, journal_file, known, new_with_item, ordered, set_file};

mod load_set;
pub use load_set::{TARGET_FILE, edit_target, enable, order, target};
mod read;
pub(super) use read::edits_of;
pub use read::{check, check_with, list, read, read_with};
mod manifest;
pub(super) use manifest::{item_add_as, item_remove_as, manifest_of, restore_manifest};
pub use manifest::{item_add, item_remove, item_set, picture, restore_file, set};
mod patches_file;
pub use patches_file::{put_patches, read_patches};
mod document;
pub(crate) use document::Document;
pub mod method;

mod map_patch;
pub use map_patch::{PatchPut, kept_map_patch, kept_map_patches, mesh_patch_files, put_map_patch};

mod field_patch;
pub(crate) use field_patch::put_field_patch;

pub(crate) mod archive;
use archive::exportable;
mod map_fork;
pub(crate) use map_fork::fork_map;
pub(crate) mod scenery;

// ---- writing the manifest ----

/// Save an editor's source, updating its original item when it belongs to
/// this target. A new document gets an unused path even if the title matches.
pub(super) fn put_document(
    data: &Path,
    id: &str,
    kind: Kind,
    origin: Option<&Path>,
    suggested: &str,
    bytes: &[u8],
) -> Res<PathBuf> {
    put_source(data, id, kind, origin, suggested, None, bytes).map(|(path, _)| path)
}

/// Where [`put_document`] would write in package `id`, read and not
/// written: the source of the item `origin` is, and true; else the free
/// path it would add, and false. What an editor shows as its Save
/// destination, so the two never disagree.
pub(super) fn document_place(data: &Path, id: &str, kind: Kind, origin: Option<&Path>, suggested: &str) -> Res<(String, bool)> {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let own = loaded.package.manifest.items.iter().find(|i| {
        i.kind == kind && i.source.as_ref().is_some_and(|p| origin.is_some_and(|path| path == dir.join(p)))
    });
    match own {
        Some(item) => item.source.clone().map(|s| (s, true)).ok_or_else(|| Refused("the item has no source".into())),
        None => Ok((free_source(loaded, &dir, suggested), false)),
    }
}

/// Save a grip in its package, checking that the item the editor opened
/// still points to the same source and that its bytes were unchanged.
pub(super) fn put_grip(
    data: &Path,
    id: &str,
    original: Option<(usize, &str, &str)>,
    suggested: &str,
    bytes: &[u8],
) -> Res<(PathBuf, usize)> {
    let path = if let Some((index, source, text)) = original {
        let known = known(data);
        let (loaded, dir) = known.local(id)?;
        let same_item = loaded.package.manifest.items.get(index).is_some_and(|item| {
            item.kind == Kind::VrGrip && item.source.as_deref() == Some(source)
        });
        if !same_item || loaded.files.get(source).map(Vec::as_slice) != Some(text.as_bytes()) {
            return Err(Refused(format!("{id}: {source} changed on disk. Reopen it before editing.")));
        }
        Some(dir.join(source))
    } else {
        None
    };
    put_source(data, id, Kind::VrGrip, path.as_deref(), suggested, None, bytes)
}

/// The edits file the window and `tag.set` write for `map`: a path in the
/// package, which is also the `edits` item's source.
pub fn edits_file(map: &str) -> String {
    format!("edits/{map}.yaml")
}

/// Put `text` in the local package `id` as `edits/<map>.yaml`, with the
/// `edits` item that names it (its `maps` just `map`), and lock the
/// package. Empty text removes the file and its item. Answers whether
/// anything changed on disc.
pub fn put_edits(data: &Path, id: &str, map: &str, text: &str) -> Res<bool> {
    if map.is_empty() || !map.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(Params(format!(
            "map {map:?} cannot name a file: letters, digits, '_' and '-'"
        )));
    }
    put_edits_at(
        data,
        id,
        &edits_file(map),
        content::package::Maps::Names(vec![map.to_owned()]),
        text,
    )
}

/// [`put_edits`] for any file of the package: `rel` is the file and the
/// `edits` item's source, `maps` the item's scope when the item is made.
/// Empty text removes the file and its item.
pub fn put_edits_at(
    data: &Path,
    id: &str,
    rel: &str,
    maps: content::package::Maps,
    text: &str,
) -> Res<bool> {
    put_item_file(data, id, content::package::Kind::Edits, rel, maps, text)
}

/// The files of a ground map in its package: its `map.toml` (the `map`
/// item's source) and the ground file it names.
pub fn ground_files(name: &str) -> (String, String) {
    (format!("maps/{name}/map.toml"), format!("maps/{name}/ground.yaml"))
}

/// What [`put_map_ground`] did.
pub struct GroundPut {
    /// The `map` item's place in the manifest.
    pub item: usize,
    /// The ground file's path in the package.
    pub ground: String,
    /// Whether anything changed on disc.
    pub changed: bool,
}

/// Put the AI ground of a map in the local package `id`: a `map` item
/// (`onto`, over the disc map `base`, served as `name`) with the ground file
/// `yaml`, and lock the package. The `edits` items of the map `takes` also
/// name the new map, so it is the open map as edited, with its ground built
/// over it. The item and its files are replaced when `name` is in the
/// package already.
pub fn put_map_ground(
    data: &Path,
    id: &str,
    base: &str,
    name: &str,
    takes: &str,
    yaml: &str,
) -> Res<GroundPut> {
    let (toml_file, ground) = ground_files(name);
    let toml = format!(
        "mode = \"onto\"\nbase = \"{}\"\nname = \"{name}\"\nground = \"{ground}\"\n",
        base.to_ascii_lowercase()
    );
    ::workspace::MapSpec::parse(toml.as_bytes()).map_err(Params)?;
    ::workspace::GroundFile::parse(yaml.as_bytes()).map_err(Params)?;
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    let existing = manifest
        .items
        .iter()
        .position(|i| i.kind == Kind::Map && i.source.as_deref() == Some(toml_file.as_str()));
    let item = existing.unwrap_or(manifest.items.len());
    if existing.is_none() {
        manifest.items.push(Item {
            kind: Kind::Map,
            source: Some(toml_file.clone()),
            inputs: vec![ground.clone()],
            tag: None,
            maps: content::package::Maps::Scope(MapScope::All),
            replaces: None,
            was: None,
            like: None,
            preset: None,
        });
    }
    // The loader reads only the files items name: the ground file is the map item's input.
    let mut inputs_changed = false;
    if let Some(i) = existing
        && !manifest.items[i].inputs.contains(&ground)
    {
        manifest.items[i].inputs.push(ground.clone());
        inputs_changed = true;
    }
    // The new map takes what the open map's edits change.
    let mut renamed = false;
    for i in &mut manifest.items {
        if i.kind != Kind::Edits {
            continue;
        }
        if let content::package::Maps::Names(names) = &mut i.maps
            && names.iter().any(|n| n.eq_ignore_ascii_case(takes))
            && !names.iter().any(|n| n.eq_ignore_ascii_case(name))
        {
            names.push(name.to_owned());
            renamed = true;
        }
    }
    let mut changed = existing.is_none() || renamed || inputs_changed;
    let mut written = Vec::new();
    let mut files = Vec::new();
    for (rel, text) in [(&toml_file, toml.as_str()), (&ground, yaml)] {
        let path = dir.join(rel);
        let old = std::fs::read(&path).ok();
        if old.as_deref() == Some(text.as_bytes()) {
            continue;
        }
        files.push((rel.as_str(), old, text.as_bytes()));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Failed(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(&path, text).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
        written.push(path);
        changed = true;
    }
    if let Err(e) = commit(data, &dir, &manifest) {
        if existing.is_none() {
            for path in written {
                let _ = std::fs::remove_file(path);
            }
        }
        return Err(e);
    }
    Wrote {
        files: files.iter().map(|(rel, old, new)| (*rel, old.as_deref(), Some(*new))).collect(),
        ..Wrote::manifest(&loaded.package.manifest, &manifest)
    }
    .named(format!("{name} \u{b7} AI ground"))
    .record(id, &dir, Vec::new())?;
    Ok(GroundPut {
        item,
        ground,
        changed,
    })
}

// ---- building ----

/// A map the build can start from: where its file is.
#[derive(Debug, Clone)]
pub struct BaseMap {
    pub name: String,
    pub path: PathBuf,
    /// `(offset, length)` inside `path` for a map in a disc image.
    pub region: Option<(u64, u64)>,
}

fn scope_at(base: &BaseMap) -> Result<MapScope, String> {
    let mut f = File::open(&base.path).map_err(|e| format!("{}: {e}", base.path.display()))?;
    let (at, len) = match base.region {
        Some(r) => r,
        None => (
            0,
            f.metadata()
                .map_err(|e| format!("{}: {e}", base.path.display()))?
                .len(),
        ),
    };
    let h = map::Header::read_region(&mut f, at, len).map_err(|e| format!("not a map: {e}"))?;
    Ok(scope_of(h.cache_type))
}

/// The class of `base`'s map, read from its header.
pub fn scope_of_base(base: &BaseMap) -> Result<MapScope, String> {
    scope_at(base)
}

/// Every package the set has on, in load order: what a level is built over.
pub fn in_order(data: &Path) -> Res<Vec<Loaded>> {
    let k = known(data);
    let file = set_file(data)?;
    let set = ordered(&k, &file)?;
    Ok(set
        .loaded
        .iter()
        .filter_map(|p| k.get(p.name()).map(|(l, _)| l.clone()))
        .collect())
}

/// `package.build`: what the package (and what it requires) gives each of
/// `bases`. With `only_touched`, a map the package has no item for is left
/// out; otherwise it is answered with `touched: false` and not built. Each
/// row is a [`LevelRow`]; a build that fails has `problems`. With `out`, each
/// built map is written to `<out>/<map>.map`.
pub fn build(
    data: &Path,
    id: &str,
    bases: &[BaseMap],
    only_touched: bool,
    out: Option<&Path>,
) -> Res<Vec<Value>> {
    let k = known(data);
    let packages: Vec<Loaded> = closure(data, &k, id)?.into_iter().map(|(l, _)| l).collect();
    let me = k.need(id)?.0.package.manifest.clone();
    let mut rows = Vec::new();
    for base in bases {
        let scope = match scope_at(base) {
            Ok(s) => s,
            Err(e) => {
                if !only_touched {
                    let row = LevelRow { problems: vec![e], ..LevelRow::new(&base.name, None) };
                    rows.push(json!(row));
                }
                continue;
            }
        };
        let row = LevelRow::new(&base.name, Some(scope));
        let target = Target {
            name: &base.name,
            scope,
        };
        if !one_level::touches(&me, &target) {
            if !only_touched {
                rows.push(json!(row));
            }
            continue;
        }
        let began = Instant::now();
        let built = scenario_edit::MapSource::region(&base.path, base.region)
            .read_base()
            .map_err(|e| format!("{}: {e}", base.path.display()))
            .and_then(|bytes| build_map(&bytes, &packages, &target));
        let mut row = match built {
            Ok((_, report)) if !one_level::ran(&report, id) => {
                if only_touched { continue; }
                row
            }
            Ok((bytes, report)) => {
                let mut row = row.built(&report, bytes.len() as u64);
                if let Some(dir) = out {
                    let file = dir.join(format!("{}.map", base.name));
                    if let Err(e) =
                        std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&file, &bytes))
                    {
                        row.problems.push(format!("{}: {e}", file.display()));
                    }
                }
                row
            }
            Err(e) => row.broken(e),
        };
        row.took_ms = began.elapsed().as_millis() as u64;
        rows.push(json!(row));
    }
    Ok(rows)
}

impl super::App {
    /// A `package.*` call, as the agent API's are.
    pub(super) fn package_call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        crate::api::packages::call(self, method, &crate::api::P(params)).map_err(|e| e.message)
    }
}

/// Export the manifest and only its named files, with a lock for these bytes.
pub(crate) fn export(data: &Path, store: &Path, id: &str, out: &Path) -> Res {
    let (loaded, _dir) = exportable(data, Some(store), id)?;
    let failed = |e: std::io::Error| Failed(format!("{}: {e}", out.display()));
    std::fs::create_dir(out).map_err(failed)?;
    let write = || -> std::io::Result<()> {
        std::fs::write(out.join(MANIFEST_FILE), loaded.package.manifest.to_toml())?;
        std::fs::write(out.join(LOCK_FILE), loaded.package.lock.to_toml())?;
        for (name, bytes) in &loaded.files {
            let file = out.join(name);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(file, bytes)?;
        }
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_dir_all(out);
        return Err(failed(e));
    }
    Ok(json!({"id": id, "out": out, "files": loaded.files.len() + 2}))
}
