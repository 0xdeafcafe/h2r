//! A new map made in place of another of its name, and the other kept.
//!
//! ```text
//!  <data>/maps/<map>/            ──┐            ┌─► the new map, as if the
//!  <data>/lightmaps/<map>-bsp<N>/ ─┼─ moved ────┤   name had been free
//!  <data>/light-sets/<map>.json   ─┤            ▼
//!            <data>/studio/replaced-maps/<map>/<number>/<the same paths>
//! ```
//!
//! All a map is lies in its package but what is baked of it, the light sets
//! chosen for it and what an ick that ended early left unsaved
//! (`drafts/<map>.yaml`), which go by its name. They are moved, not copied, so it
//! takes no time and [`bring_back`] gives back the very files. The last
//! [`KEPT`] of a name are there to be brought back.
//!
//! A map whose structure alone is replaced is copied there first
//! ([`keep_copy`]): it stays the same level, with what others have for it.
//! The two then have one [`level_of`], which their `report.json` holds.

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{Error, Result};

/// Where they are, in the data directory.
const FOLDER: &str = "studio/replaced-maps";
/// How many of one name are kept, of those that were moved and of the copies.
pub const KEPT: usize = 3;
/// In the folder of one that is a copy of the level that is there, or was.
const COPY: &str = "same-level";
/// What `report.json` calls the level by, through all its structures.
const LEVEL: &str = "level";

/// A map that another took the place of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Replaced {
    /// Its number among those of its name: the higher, the later.
    pub id: u32,
    pub title: String,
    pub holds: Vec<String>,
    /// It is the same level with another structure.
    pub same_level: bool,
}

fn all_of(data: &Path, name: &str) -> PathBuf {
    data.join(FOLDER).join(name)
}

/// The folder of replaced map `id` of `name`. What else is to be brought back
/// with it may be put there too.
pub fn folder(data: &Path, name: &str, id: u32) -> PathBuf {
    all_of(data, name).join(id.to_string())
}

fn package(root: &Path, name: &str) -> PathBuf {
    content::store::maps_dir(root).join(name)
}

fn names_in(folder: &Path) -> Vec<String> {
    let read = hostfs::read_dir(folder).into_iter().flatten().flatten();
    read.filter_map(|e| e.file_name().into_string().ok()).collect()
}

/// Whether `folder` is the bakes of one BSP of map `name`.
fn bakes_of(folder: &str, name: &str) -> bool {
    let number = folder.strip_prefix(name).and_then(|rest| rest.strip_prefix("-bsp"));
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// What is there under `root` of map `name`, as paths in it.
fn things(root: &Path, name: &str) -> Vec<PathBuf> {
    let baked = names_in(&root.join("lightmaps")).into_iter().filter(|f| bakes_of(f, name));
    let mut all: Vec<PathBuf> = baked.map(|f| Path::new("lightmaps").join(f)).collect();
    all.extend([
        Path::new("light-sets").join(format!("{name}.json")),
        Path::new("drafts").join(format!("{name}.yaml")),
        Path::new(content::store::MAPS_DIR).join(name),
    ]);
    all.retain(|rel| hostfs::exists(root.join(rel)).unwrap_or(false));
    all
}

/// Moves each of `all` from one root to the other, or none of them.
fn move_all(from: &Path, to: &Path, all: &[PathBuf]) -> io::Result<()> {
    for (n, rel) in all.iter().enumerate() {
        let at = to.join(rel);
        let made = at.parent().map_or(Ok(()), hostfs::create_dir_all);
        if let Err(e) = made.and_then(|()| hostfs::rename(from.join(rel), &at)) {
            for rel in all[..n].iter().rev() {
                let _ = hostfs::rename(to.join(rel), from.join(rel));
            }
            return Err(io::Error::new(e.kind(), format!("{}: {e}", from.join(rel).display())));
        }
    }
    Ok(())
}

fn numbers(data: &Path, name: &str) -> Vec<u32> {
    let mut all: Vec<u32> = names_in(&all_of(data, name)).iter().filter_map(|n| n.parse().ok()).collect();
    all.sort_unstable();
    all
}

fn failed(name: &str, what: &str) -> impl Fn(io::Error) -> Error {
    move |e| Error::Package(format!("{name}: {what}: {e}"))
}

/// Moves map `name` out of the way, and answers its number; `None` when there
/// is no such map.
pub(crate) fn put_aside(data: &Path, name: &str) -> Result<Option<u32>> {
    if !hostfs::exists(package(data, name)).unwrap_or(false) {
        return Ok(None);
    }
    let id = numbers(data, name).last().map_or(1, |last| last + 1);
    let kept = folder(data, name, id);
    let moved = hostfs::create_dir_all(&kept).and_then(|()| move_all(data, &kept, &things(data, name)));
    moved.map_err(|e| {
        let _ = hostfs::remove_dir_all(&kept);
        failed(name, "the map that is there could not be kept, so none was made in its place")(e)
    })?;
    Ok(Some(id))
}

/// Puts the map back that made way for one that was not written after all.
pub(crate) fn undo(data: &Path, name: &str, id: u32) -> Result<()> {
    let what = "the map that was there could not be put back";
    match hostfs::remove_dir_all(package(data, name)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(failed(name, what)(e)),
        _ => {}
    }
    let kept = folder(data, name, id);
    move_all(&kept, data, &things(&kept, name)).map_err(failed(name, what))?;
    let _ = hostfs::remove_dir_all(kept);
    Ok(())
}

fn is_copy(folder: &Path) -> bool {
    hostfs::exists(folder.join(COPY)).unwrap_or(false)
}

/// Lets all but the last [`KEPT`] of `name` go, and all but as many copies.
pub(crate) fn trim(data: &Path, name: &str) {
    let folders = || numbers(data, name).into_iter().map(|id| folder(data, name, id));
    let (copies, moved): (Vec<PathBuf>, Vec<PathBuf>) = folders().partition(|folder| is_copy(folder));
    for all in [copies, moved] {
        for old in &all[..all.len().saturating_sub(KEPT)] {
            let _ = hostfs::remove_dir_all(old);
        }
    }
}

fn report(root: &Path, name: &str) -> Option<(PathBuf, serde_json::Value)> {
    let file = package(root, name).join("report.json");
    let report = serde_json::from_slice(&hostfs::read(&file).ok()?).ok()?;
    Some((file, report))
}

/// What tells the level of map `name` under `data` from others of its name;
/// `None` for one whose structure was never replaced.
fn level_of(data: &Path, name: &str) -> Option<String> {
    report(data, name)?.1[LEVEL].as_str().map(str::to_owned)
}

/// Whether replaced map `id` is the level that is there now, with another
/// structure.
pub fn same_level(data: &Path, name: &str, id: u32) -> bool {
    level_of(data, name).is_some_and(|level| level_of(&folder(data, name, id), name) == Some(level))
}

/// The one that was moved out of the way last of those that are the level of
/// replaced map `id`: what others have for that level is with it.
pub fn moved_with(data: &Path, name: &str, id: u32) -> Option<u32> {
    let level = level_of(&folder(data, name, id), name);
    there(data, name).find(|n| {
        let at = folder(data, name, *n);
        !is_copy(&at) && (*n == id || (level.is_some() && level_of(&at, name) == level))
    })
}

/// Copies all of `all` from one root to the other.
fn copy_all(from: &Path, to: &Path, all: &[PathBuf]) -> io::Result<()> {
    fn copy(from: &Path, to: &Path) -> io::Result<()> {
        if !hostfs::metadata(from)?.is_dir() {
            return hostfs::copy(from, to).map(drop);
        }
        hostfs::create_dir_all(to)?;
        for entry in hostfs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    }
    for rel in all {
        let at = to.join(rel);
        at.parent().map_or(Ok(()), hostfs::create_dir_all)?;
        copy(&from.join(rel), &at)?;
    }
    Ok(())
}

/// Keeps a copy of map `name`, whose structure is about to be replaced, and
/// answers its number. `report` is what the map's `report.json` becomes.
pub(crate) fn keep_copy(data: &Path, name: &str, report: &mut serde_json::Value) -> Result<u32> {
    let id = numbers(data, name).last().map_or(1, |last| last + 1);
    let kept = folder(data, name, id);
    let level = report[LEVEL].as_str().map(str::to_owned).unwrap_or_else(|| {
        let now = timeline::host_clock::since_unix_epoch().as_nanos();
        tags::repo::hex(&tags::repo::sha256(format!("{name} {now}").as_bytes()))
    });
    report[LEVEL] = level.as_str().into();
    let copied = (|| -> io::Result<()> {
        hostfs::create_dir_all(&kept)?;
        hostfs::write(kept.join(COPY), "")?;
        copy_all(data, &kept, &things(data, name))?;
        let (file, mut old) = self::report(&kept, name).ok_or(io::ErrorKind::NotFound)?;
        old[LEVEL] = level.as_str().into();
        hostfs::write(file, serde_json::to_vec_pretty(&old)?)
    })();
    copied.map_err(|e| {
        let _ = hostfs::remove_dir_all(&kept);
        failed(name, "the level as it is could not be kept, so its structure was not replaced")(e)
    })?;
    Ok(id)
}

/// Has `report`, which a map `name` that is built again gets, call the level
/// what it is called by now.
pub(crate) fn still(data: &Path, name: &str, report: &mut serde_json::Value) {
    if let Some(level) = level_of(data, name) {
        report[LEVEL] = level.into();
    }
}

/// Whether replaced map `id` of `name` is there to be brought back.
pub fn is_there(data: &Path, name: &str, id: u32) -> bool {
    hostfs::exists(package(&folder(data, name, id), name)).unwrap_or(false)
}

/// The numbers of [`list`].
fn there(data: &Path, name: &str) -> impl Iterator<Item = u32> {
    numbers(data, name).into_iter().rev().filter(move |id| is_there(data, name, *id))
}

/// The last map called `name` that another took the place of.
pub fn last(data: &Path, name: &str) -> Option<u32> {
    there(data, name).next()
}

/// The maps called `name` that others took the place of, the last one first.
pub fn list(data: &Path, name: &str) -> Vec<Replaced> {
    let one = |id: u32| {
        let root = folder(data, name, id);
        Replaced { id, title: title(&root, name), holds: holds(&root, name), same_level: is_copy(&root) }
    };
    there(data, name).map(one).collect()
}

/// The names there is a replaced map of.
pub fn names(data: &Path) -> Vec<String> {
    let mut all = names_in(&data.join(FOLDER));
    all.retain(|name| last(data, name).is_some());
    all.sort_unstable();
    all
}

/// Puts replaced map `id` of `name` back. The one that is there takes its
/// place among the replaced, and its number is answered: neither is lost. The
/// folder of the one brought back stays, with what else was put there
/// ([`forget`]).
pub fn bring_back(data: &Path, name: &str, id: u32) -> Result<Option<u32>> {
    let kept = folder(data, name, id);
    if !is_there(data, name, id) {
        return Err(Error::Package(format!("there is no replaced map {id} called {name}")));
    }
    let same = same_level(data, name, id);
    let now = put_aside(data, name)?;
    if let Some(now) = now.filter(|_| same) {
        // Undone or not, the map that goes is there: a mark that is missing
        // only has it counted among those that were moved.
        let _ = hostfs::write(folder(data, name, now).join(COPY), "");
    }
    if let Err(e) = move_all(&kept, data, &things(&kept, name)) {
        if let Some(now) = now {
            undo(data, name, now)?;
        }
        return Err(failed(name, "it could not be brought back")(e));
    }
    Ok(now)
}

/// Lets go of what is left in the folder of replaced map `id`.
pub fn forget(data: &Path, name: &str, id: u32) {
    let _ = hostfs::remove_dir_all(folder(data, name, id));
    trim(data, name);
}

fn manifest(root: &Path, name: &str) -> Option<content::Manifest> {
    let text = hostfs::read_to_string(package(root, name).join(content::manifest::MANIFEST_FILE)).ok()?;
    content::Manifest::from_toml(&text).ok()
}

/// What the map `name` under `data` is called.
pub fn title(data: &Path, name: &str) -> String {
    manifest(data, name).map_or_else(|| name.to_owned(), |m| m.package.name)
}

/// What the map `name` under `data` has beside its level and what is placed
/// in it, in words. A new map in its place starts with none of it.
pub fn holds(data: &Path, name: &str) -> Vec<String> {
    let dir = package(data, name);
    let files = names_in(&dir.join("sources").join(name));
    let has = |file: &str| files.iter().any(|f| f == file);
    let counted = |n: usize, one: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {one}s")),
    };
    let stand = crate::load_placed(&dir, name).map_or(0, |all| all.placed.len());
    let buildings = files.iter().filter(|f| f.ends_with(".building.yaml")).count();
    let mut out: Vec<String> = [counted(stand, "structure"), counted(buildings, "building")].into_iter().flatten().collect();
    let baked = things(data, name).iter().any(|rel| rel.starts_with("lightmaps"));
    let rest = [
        (has(ground_edit::recipe::FILE), "ground"),
        (has(structure_import::doc::FILE), "a mesh"),
        (has(crate::sky::FILE), "sky"),
        (has("water.json"), "water"),
        (has(content::fog_doc::MADE_FILE), "mist"),
        (manifest(data, name).is_some_and(|m| m.package.image.is_some()), "a picture"),
        (baked, "baked light"),
    ];
    out.extend(rest.into_iter().filter(|(there, _)| *there).map(|(_, what)| what.to_owned()));
    out
}

#[cfg(test)]
#[path = "replaced_tests.rs"]
mod tests;
