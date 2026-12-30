//! A package's patches: `patches.yaml`, and what the list lowers to.

use std::path::Path;

use hostfs::{self as fs, PathExt};

use super::files::Refusal::{Failed, Params, Refused};
use super::files::{Known, Res, commit, known, one, safe_path};

/// The patches of local package `id` (`patches.yaml`); none when it has no
/// list yet, and none for `scratch` before it exists.
#[track_caller]
pub fn read_patches(data: &Path, id: &str) -> Res<Vec<::workspace::patches::Patch>> {
    patches_in(&one(data, id), id)
}

/// [`read_patches`] of each of `ids`; none for one whose list does not read.
pub(in crate::app) fn read_patches_of(data: &Path, ids: &[String]) -> Vec<(String, Vec<::workspace::patches::Patch>)> {
    let k = known(data);
    ids.iter().map(|id| (id.clone(), patches_in(&k, id).unwrap_or_default())).collect()
}

fn patches_in(k: &Known, id: &str) -> Res<Vec<::workspace::patches::Patch>> {
    let dir = match k.local(id) {
        Ok((_, dir)) => dir,
        Err(Params(_)) if id == "scratch" => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let file = dir.join(::workspace::patches::FILE);
    match fs::read_to_string(&file) {
        Ok(text) => ::workspace::patches::parse(&text).map_err(Refused),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(Failed(format!("{}: {e}", file.display()))),
    }
}

/// Write `list` as local package `id`'s `patches.yaml` and what it lowers
/// to ([`::workspace::patches::lower`]): the files under `patches/` and the
/// items that name them, in place of the items the list made before. The
/// package's other items stay. Answers whether anything changed on disc.
pub fn put_patches(
    data: &Path,
    id: &str,
    list: &[::workspace::patches::Patch],
    lowered: &::workspace::patches::Lowered,
) -> Res<bool> {
    put_patches_from(data, id, list, lowered, false)
}

/// A move carries the source package's disc provenance with its patches.
pub(in crate::app) fn put_patches_from(
    data: &Path,
    id: &str,
    list: &[::workspace::patches::Patch],
    lowered: &::workspace::patches::Lowered,
    from_disc: bool,
) -> Res<bool> {
    use ::workspace::patches as pt;
    let old_list = read_patches(data, id)?;
    let k = known(data);
    let (loaded, dir) = k.local(id)?;
    let text = pt::text(list).map_err(Refused)?;
    let file = dir.join(pt::FILE);
    let old_text = fs::read_to_string(&file).unwrap_or_default();
    let mut manifest = loaded.package.manifest.clone();
    manifest.package.built_from_disc |= from_disc || content::disc_mark::holds(old_text.as_bytes());
    manifest
        .items
        .retain(|i| !(pt::is_lowered(&old_list, i) || pt::is_lowered(list, i)));
    manifest.items.extend(lowered.items.iter().cloned());
    manifest.hold_made();
    let mut changed = manifest != loaded.package.manifest || old_text != text;
    for rel in lowered.files.keys() {
        if !safe_path(rel) {
            return Err(Refused(format!("{rel:?} is not a path inside the package")));
        }
    }
    let fail = |p: &Path, e: std::io::Error| Failed(format!("{}: {e}", p.display()));
    let folder = dir.join(pt::DIR);
    if let Ok(read) = fs::read_dir(&folder) {
        for e in read.flatten() {
            let rel = format!("{}/{}", pt::DIR, e.file_name().to_string_lossy());
            if e.path().fs_is_file() && !lowered.files.contains_key(&rel) {
                fs::remove_file(e.path()).map_err(|x| fail(&e.path(), x))?;
                changed = true;
            }
        }
    }
    for (rel, bytes) in &lowered.files {
        let path = dir.join(rel);
        if fs::read(&path).is_ok_and(|b| &b == bytes) {
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|x| fail(parent, x))?;
        }
        content::store::write_atomic(&path, bytes).map_err(|x| fail(&path, x))?;
        changed = true;
    }
    if !changed {
        return Ok(false);
    }
    if text.is_empty() {
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(fail(&file, e)),
        }
    } else {
        content::store::write_atomic(&file, text.as_bytes()).map_err(|x| fail(&file, x))?;
    }
    if let Err(why) = commit(data, &dir, &manifest) {
        let _ = if old_text.is_empty() {
            fs::remove_file(&file)
        } else {
            fs::write(&file, &old_text)
        };
        return Err(why);
    }
    Ok(true)
}
