//! A map's level geometry edits as a `map-patch` item
//! (docs/apps/studio/bsp-editing.md, "Saving"): the patch from the disc map
//! to the map with the edits, and its base file (`map`, `sha256`), one item
//! per map, replaced on every save.

use super::*;

/// The files of map `map`'s geometry patch in a package: the patch (by
/// its extension, `ppf` or `bps`) and its base file.
pub fn map_patch_files(map: &str, ext: &str) -> (String, String) {
    let map = map.to_ascii_lowercase();
    (format!("maps/{map}/geometry.{ext}"), format!("maps/{map}/geometry-base.toml"))
}

/// What [`put_map_patch`] wrote.
pub struct MapPatchPut {
    /// The item's place in the manifest.
    pub item: usize,
    /// The patch file's path in the package.
    pub patch: String,
    pub bytes: usize,
}

/// Put `patch` (a PPF or BPS file, `ext`) over disc map `map`, whose
/// SHA-256 is `base_sha`, in the local package `id` as a `map-patch` item,
/// and lock the package. The map's earlier patch item and file are
/// replaced.
pub(crate) fn put_map_patch(
    data: &Path,
    id: &str,
    map: &str,
    patch: &[u8],
    ext: &str,
    base_sha: &str,
    title: &str,
) -> Res<MapPatchPut> {
    if !matches!(ext, "ppf" | "bps") {
        return Err(Params(format!("a geometry patch is a ppf or bps file, not {ext:?}")));
    }
    let (file, base) = map_patch_files(map, ext);
    let toml = format!(
        "map = \"{}\"\nsha256 = \"{base_sha}\"\ntitle = {}\n",
        map.to_ascii_lowercase(),
        toml_string(title)
    );
    ::workspace::PatchBase::parse(toml.as_bytes()).map_err(Params)?;
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    let existing = manifest
        .items
        .iter()
        .position(|i| i.kind == Kind::MapPatch && i.inputs.iter().any(|x| *x == base));
    let item = existing.unwrap_or(manifest.items.len());
    let old_source = existing.and_then(|i| manifest.items[i].source.clone());
    let entry = Item {
        kind: Kind::MapPatch,
        source: Some(file.clone()),
        inputs: vec![base.clone()],
        tag: None,
        maps: Maps::Names(vec![map.to_ascii_lowercase()]),
        replaces: None,
        was: None,
        like: None,
    };
    match existing {
        Some(i) => manifest.items[i] = entry,
        None => manifest.items.push(entry),
    }
    for (rel, bytes) in [(&file, patch), (&base, toml.as_bytes())] {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Failed(format!("{}: {e}", parent.display())))?;
        }
        content::store::write_atomic(&path, bytes).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
    }
    commit(data, &dir, &manifest)?;
    // A patch of the other format is no longer named.
    if let Some(old) = old_source.filter(|o| *o != file) {
        let _ = std::fs::remove_file(dir.join(old));
    }
    Ok(MapPatchPut { item, patch: file, bytes: patch.len() })
}

/// `s` as a TOML basic string.
fn toml_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
