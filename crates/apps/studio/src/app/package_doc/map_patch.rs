//! A map's geometry edits in a package, as a `map-patch` item. It goes
//! through `hostfs`, so the browser's Studio keeps them by the same code.

use std::path::Path;

use content::package::{Item, Kind, MapScope};
use content_hash::Sha256;
use hostfs as fs;

use super::files::Refusal::{Failed, Params};
use super::files::{Known, Res, Wrote, commit, known};

/// The files of a map's geometry edits in its package: the patch (the
/// `map-patch` item's source) and the base file it names.
pub fn mesh_patch_files(map: &str) -> (String, String) {
    (format!("maps/{map}/geometry.bps"), format!("maps/{map}/geometry.base.toml"))
}

/// The geometry edits of `map` that the local package `id` keeps: the
/// SHA-256 of the disc map they were made for, and the patch. None when it
/// keeps none.
pub fn kept_map_patch(data: &Path, id: &str, map: &str) -> Res<Option<(Sha256, Vec<u8>)>> {
    kept_in(&known(data), id, map)
}

/// [`kept_map_patch`] of each of `ids` that keeps some, in their order.
#[cfg(feature = "native")]
pub fn kept_map_patches(data: &Path, ids: &[String], map: &str) -> Vec<(String, Res<(Sha256, Vec<u8>)>)> {
    let k = known(data);
    ids.iter().filter_map(|id| Some((id.clone(), kept_in(&k, id, map).transpose()?))).collect()
}

fn kept_in(k: &Known, id: &str, map: &str) -> Res<Option<(Sha256, Vec<u8>)>> {
    let (patch_file, base_file) = mesh_patch_files(&map.to_ascii_lowercase());
    let Ok((loaded, dir)) = k.local(id) else { return Ok(None) };
    let items = &loaded.package.manifest.items;
    if !items.iter().any(|i| i.kind == Kind::MapPatch && i.source.as_deref() == Some(patch_file.as_str())) {
        return Ok(None);
    }
    let read = |rel: &str| fs::read(dir.join(rel)).map_err(|e| Failed(format!("{rel}: {e}")));
    let base = ::workspace::PatchBase::parse(&read(&base_file)?).map_err(Params)?;
    Ok(Some((base.sha256, read(&patch_file)?)))
}

/// What [`put_map_patch`] did.
pub struct PatchPut {
    /// The `map-patch` item's place in the manifest.
    pub item: usize,
    /// The patch and its base file, as paths in the package.
    pub patch: String,
    pub base: String,
    /// Whether anything changed on disc.
    pub changed: bool,
}

/// Put a map's geometry edits in the local package `id` as a `map-patch`
/// item (docs/apps/studio/model-editor.md, "Save"): `patch` turns the disc
/// map `map` (SHA-256 `base`) into the map as edited, and the base file
/// names both, as `workspace`'s `map-patch` builder reads them. A second
/// save for the map replaces its files and keeps the item; the lock
/// follows.
pub fn put_map_patch(data: &Path, id: &str, map: &str, base: Sha256, patch: &[u8]) -> Res<PatchPut> {
    let map = map.to_ascii_lowercase();
    let (patch_file, base_file) = mesh_patch_files(&map);
    let toml = format!("map = \"{map}\"\nsha256 = \"{base}\"\ntitle = \"{map} geometry edits\"\n");
    ::workspace::PatchBase::parse(toml.as_bytes()).map_err(Params)?;
    if !content::patch::Patch::recognises(patch) {
        return Err(Params("the patch is not a PPF, IPS or BPS file".into()));
    }
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    let existing = manifest
        .items
        .iter()
        .position(|i| i.kind == Kind::MapPatch && i.source.as_deref() == Some(patch_file.as_str()));
    let item = existing.unwrap_or(manifest.items.len());
    if existing.is_none() {
        manifest.items.push(Item {
            kind: Kind::MapPatch,
            source: Some(patch_file.clone()),
            inputs: vec![base_file.clone()],
            tag: None,
            maps: content::package::Maps::Scope(MapScope::All),
            replaces: None,
            was: None,
            like: None,
            preset: None,
        });
    } else if let Some(i) = existing {
        manifest.items[i].inputs = vec![base_file.clone()];
    }
    let mut changed = existing.is_none();
    let mut written = Vec::new();
    let mut files = Vec::new();
    for (rel, bytes) in [(&patch_file, patch), (&base_file, toml.as_bytes())] {
        let path = dir.join(rel);
        let old = fs::read(&path).ok();
        if old.as_deref() == Some(bytes) {
            continue;
        }
        files.push((rel.as_str(), old, bytes));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| Failed(format!("{}: {e}", parent.display())))?;
        }
        fs::write(&path, bytes).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
        written.push(path);
        changed = true;
    }
    if let Err(e) = commit(data, &dir, &manifest) {
        if existing.is_none() {
            for path in written {
                let _ = fs::remove_file(path);
            }
        }
        return Err(e);
    }
    Wrote {
        files: files.iter().map(|(rel, old, new)| (*rel, old.as_deref(), Some(*new))).collect(),
        ..Wrote::manifest(&loaded.package.manifest, &manifest)
    }
    .named(format!("{map} \u{b7} geometry edits"))
    .record(id, &dir, Vec::new())?;
    Ok(PatchPut {
        item,
        patch: patch_file,
        base: base_file,
        changed,
    })
}
