//! Writing a package's manifest: its words, its picture and its items, and
//! a revert's files.

use std::path::Path;

use ::workspace::Loaded;
use ::workspace::journal::Note;
use content::package::{Item, LOCK_FILE, Manifest};
use hostfs as fs;
use serde_json::{Value, json};

use super::files::Refusal::{Failed, Params, Refused};
use super::files::{Res, Wrote, changed, commit, known, local_dir, safe_path};

/// The manifest of local package `id`.
pub(in crate::app) fn manifest_of(data: &Path, id: &str) -> Res<Manifest> {
    Ok(known(data).local(id)?.0.package.manifest.clone())
}

/// A revert's manifest (`App::change_revert`), locked. The journal records
/// the revert, not this write.
pub(in crate::app) fn restore_manifest(data: &Path, id: &str, manifest: &Manifest) -> Res<()> {
    let dir = local_dir(data, id)?;
    commit(data, &dir, manifest).map(drop)
}

/// A revert's file (`App::change_revert`): put `bytes` in `rel` and add the
/// manifest entry `item` when the package has none for it, or with no
/// bytes take the file and `item` out; then lock. The journal records the
/// revert, not this write.
pub fn restore_file(data: &Path, id: &str, rel: &str, item: Option<&Item>, bytes: Option<&[u8]>) -> Res<()> {
    if !safe_path(rel) {
        return Err(Refused(format!("{rel:?} is not a path inside the package")));
    }
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let mut manifest = loaded.package.manifest.clone();
    let names = |i: &Item, it: &Item| i.kind == it.kind && i.source == it.source;
    let path = dir.join(rel);
    let fail = |e: std::io::Error| Failed(format!("{}: {e}", path.display()));
    match bytes {
        Some(b) => {
            if let Some(it) = item
                && !manifest.items.iter().any(|i| names(i, it))
            {
                manifest.items.push(it.clone());
            }
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(fail)?;
            }
            content::store::write_atomic(&path, b).map_err(fail)?;
            commit(data, &dir, &manifest)?;
        }
        None => {
            if let Some(it) = item {
                manifest.items.retain(|i| !names(i, it));
            }
            commit(data, &dir, &manifest)?;
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(fail(e)),
            }
            let lock = dir.join(LOCK_FILE);
            let l = Loaded::from_dir(&dir).map_err(|e| Refused(e.to_string()))?;
            content::store::write_atomic(&lock, l.package.lock.to_toml().as_bytes())
                .map_err(|e| Failed(format!("{}: {e}", lock.display())))?;
        }
    }
    Ok(())
}

/// The manifest with `path` set in its `[package]` table (`name`,
/// `description`, `image`, `requires`, `after`, `features`) or `[credit]`
/// (`credit.authors`, `credit.notes`, ...). A null value removes an optional
/// field. A field the table does not have, or a value of the wrong type, is
/// refused by the manifest's own reader.
fn edit_header(m: &Manifest, path: &str, value: &Value) -> Result<Manifest, String> {
    let (table, key) = match path.split_once('.') {
        Some(("credit", key)) => ("credit", key),
        Some(_) => {
            return Err(format!(
                "{path:?} is a [package] field (name, description, image, requires, after, features) or credit.<field>"
            ));
        }
        None => ("package", path),
    };
    if table == "package" && matches!(key, "id" | "format") {
        return Err(format!(
            "a package's {key} is not edited: the id is its folder's name, so make a new package"
        ));
    }
    let mut v = serde_json::to_value(m).map_err(|e| e.to_string())?;
    let obj = v
        .get_mut(table)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("the manifest has no {table} table"))?;
    if value.is_null() {
        obj.remove(key);
    } else {
        obj.insert(key.to_owned(), value.clone());
    }
    serde_json::from_value(v).map_err(|e| format!("{path}: {e}"))
}

/// `package.set`.
pub fn set(data: &Path, id: &str, path: &str, value: &Value) -> Res {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let manifest = edit_header(&loaded.package.manifest, path, value).map_err(Params)?;
    let l = commit(data, &dir, &manifest)?;
    Wrote::manifest(&loaded.package.manifest, &manifest).record(id, &dir, Vec::new())?;
    let mut v = changed(id, &l);
    v["path"] = json!(path);
    v["value"] = value.clone();
    Ok(v)
}

/// The file a package's own picture goes in, by its form.
const PICTURE: &str = "picture";
/// The most bytes a picture has: what Live takes.
const MAX_PICTURE: usize = 512 * 1024;
#[cfg(feature = "native")]
const _: () = assert!(MAX_PICTURE == live_proto::map_variants::MAX_PREVIEW);

/// `package.picture`: the PNG or JPEG at `from` becomes the package's
/// picture (`[package] image`), copied into its folder; `None` takes the
/// picture off, and leaves its file.
pub fn picture(data: &Path, id: &str, from: Option<&Path>) -> Res {
    let read = |from: &Path| fs::read(from).map_err(|_| Params(format!("Can't read the picture {}", from.display())));
    picture_of(data, id, from.map(|from| Ok((from, read(from)?))).transpose()?)
}

/// [`picture`] of the bytes of the file `from`.
pub fn picture_of(data: &Path, id: &str, from: Option<(&Path, Vec<u8>)>) -> Res {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let before = &loaded.package.manifest;
    let mut manifest = before.clone();
    let Some((from, bytes)) = from else {
        manifest.package.image = None;
        let l = commit(data, &dir, &manifest)?;
        Wrote::manifest(before, &manifest).record(id, &dir, Vec::new())?;
        return Ok(changed(id, &l));
    };
    if bytes.len() > MAX_PICTURE {
        return Err(Refused(format!("The picture is over {} KB", MAX_PICTURE / 1024)));
    }
    content::map_list::decode_image(&bytes)
        .map_err(|e| Refused(format!("{} is not a PNG or JPEG Studio can read: {e}", from.display())))?;
    let form = if bytes.starts_with(b"\x89PNG") { "png" } else { "jpg" };
    let rel = format!("{PICTURE}.{form}");
    let path = dir.join(&rel);
    let old = fs::read(&path).ok();
    // An item's own file is not written over.
    if before.items.iter().any(|i| i.source.as_ref() == Some(&rel) || i.inputs.contains(&rel)) {
        return Err(Refused(format!("an item of {id} is {rel}: rename its file first")));
    }
    let failed = |e: std::io::Error| Failed(format!("{}: {e}", path.display()));
    content::store::write_atomic(&path, &bytes).map_err(failed)?;
    manifest.package.image = Some(rel.clone());
    let l = commit(data, &dir, &manifest).inspect_err(|_| {
        let _ = match &old {
            Some(old) => fs::write(&path, old),
            None => fs::remove_file(&path),
        };
    })?;
    Wrote {
        files: vec![(rel.as_str(), old.as_deref(), Some(bytes.as_slice()))],
        ..Wrote::manifest(before, &manifest)
    }
    .record(id, &dir, Vec::new())?;
    let mut v = changed(id, &l);
    v["image"] = json!(rel);
    Ok(v)
}

fn item_index(m: &Manifest, index: usize) -> Res<()> {
    if index >= m.items.len() {
        return Err(Params(format!(
            "the package has {} items: no item {index}",
            m.items.len()
        )));
    }
    Ok(())
}

/// `package.item.add`: an item from its manifest form (`{kind, source?,
/// inputs?, tag?, maps?}`), at `at` or last. Its files must be in the
/// package already.
pub fn item_add(data: &Path, id: &str, item: &Value, at: Option<usize>) -> Res {
    item_add_as(data, id, item, at, Note::default())
}

/// [`item_add`] with the journal's `note`: an item moved here from another
/// package (`App::move_rows`).
pub(in crate::app) fn item_add_as(data: &Path, id: &str, item: &Value, at: Option<usize>, note: Note) -> Res {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let item: Item =
        serde_json::from_value(item.clone()).map_err(|e| Params(format!("item: {e}")))?;
    let mut manifest = loaded.package.manifest.clone();
    let at = at.unwrap_or(manifest.items.len());
    if at > manifest.items.len() {
        return Err(Params(format!(
            "at: the package has {} items",
            manifest.items.len()
        )));
    }
    manifest.items.insert(at, item);
    let l = commit(data, &dir, &manifest)?;
    Wrote { note, ..Wrote::manifest(&loaded.package.manifest, &manifest) }.record(id, &dir, Vec::new())?;
    let mut v = changed(id, &l);
    v["item"] = json!(at);
    v["asset"] = json!(format!("item:{id}:{at}"));
    Ok(v)
}

/// `package.item.set`: one field of an item (`kind`, `source`, `inputs`,
/// `tag`, `maps`); null removes an optional one.
pub fn item_set(data: &Path, id: &str, index: usize, path: &str, value: &Value) -> Res {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    item_index(&loaded.package.manifest, index)?;
    let mut v =
        serde_json::to_value(&loaded.package.manifest).map_err(|e| Failed(e.to_string()))?;
    let item = v
        .get_mut("item")
        .and_then(|i| i.get_mut(index))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| Failed("the manifest has no item table".into()))?;
    if value.is_null() {
        item.remove(path);
    } else {
        item.insert(path.to_owned(), value.clone());
    }
    let manifest: Manifest =
        serde_json::from_value(v).map_err(|e| Params(format!("item {index} {path}: {e}")))?;
    let l = commit(data, &dir, &manifest)?;
    Wrote::manifest(&loaded.package.manifest, &manifest).record(id, &dir, Vec::new())?;
    let mut out = changed(id, &l);
    out["item"] = json!(index);
    out["path"] = json!(path);
    Ok(out)
}

/// `package.item.remove`: the item leaves the manifest; its files stay in
/// the folder.
pub fn item_remove(data: &Path, id: &str, index: usize) -> Res {
    item_remove_as(data, id, index, Note::default())
}

/// [`item_remove`] with the journal's `note`: an item moved to another
/// package (`App::move_rows`).
pub(in crate::app) fn item_remove_as(data: &Path, id: &str, index: usize, note: Note) -> Res {
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    item_index(&loaded.package.manifest, index)?;
    let mut manifest = loaded.package.manifest.clone();
    let gone = manifest.items.remove(index);
    let l = commit(data, &dir, &manifest)?;
    Wrote { note, ..Wrote::manifest(&loaded.package.manifest, &manifest) }.record(id, &dir, Vec::new())?;
    let mut v = changed(id, &l);
    v["removed"] = serde_json::to_value(&gone).unwrap_or(Value::Null);
    v["index"] = json!(index);
    Ok(v)
}
