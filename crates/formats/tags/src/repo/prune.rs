    // Everything else under the repository: `maps/`, the stash, any other
    // folder (not `tags/`, read above, nor `raw/`, what is named).
    let mut rest = Vec::new();
    for e in fs::read_dir(root).into_iter().flatten().flatten() {
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() && path != tags && path != raw {
            rest.extend(files_under(&path));
        } else if !ft.is_dir() && !ft.is_symlink() {
            rest.push(path);
        }
    }
    let maps = root.join("maps");
    for file in rest {
        if unfinished(&file) {
            continue;
        }//! Raw resources nothing names (docs/formats/tags/tag-repo.md, "Pruning
//! raw resources").
//!
//! A raw file under `<repo>/raw/` stays while something names its hash:
//!
//! | Namer | Where |
//! |---|---|
//! | a tag file's raw resources | `<repo>/tags/**` (every game's tags) |
//! | a manifest's low-detail region | `<repo>/maps/<map>.txt` |
//! | an extent table | any `*.extents` under the repository (`maps/`, the re-extract stash) |
//! | a level image's extent table | each extra folder the caller names (`<data>/store/images/`) |
//!
//! [`TagRepo::reset`](super::TagRepo::reset) keeps raw files so a
//! re-extraction need not write them again; [`prune_raws`] after the
//! extraction removes what the new tree no longer names. A tag file that
//! does not decode, or an extent table that does not parse, stops the
//! prune with nothing removed: a namer that canot be read is not taken to
//! name nothing.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use hostfs as fs;

use super::format::decode;
use super::skeleton::{EXTENTS_EXT, Extents};
use super::store::Manifest;
use super::{Error, Result};

/// The level images' folder under the data root (`workspace::level`
/// keeps its images there): their extent tables name raw files of the
/// store at `<data>/tags`.
pub const LEVEL_IMAGES_DIR: &str = "store/images";

/// How long a raw file nothing names is kept after it was written, when a
/// prune runs on its own (after an extraction): a level image build stores
/// raw files before the extent table that names them.
pub const GRACE: Duration = Duration::from_secs(60 * 60);

/// The folders of extent tables beside a store at `root` (`<data>/tags`):
/// `<data>/store/images`.
pub fn beside(root: &Path) -> Vec<PathBuf> {
    root.parent()
        .map(|data| vec![data.join(LEVEL_IMAGES_DIR)])
        .unwrap_or_default()
}

/// What [`prune_raws`] removed (or, dry, would remove).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrunedRaws {
    /// The hashes, sorted.
    pub removed: Vec<String>,
    /// Their bytes.
    pub bytes: u64,
}

/// A file a writer has not finished: `write_atomic`'s temporary
/// (`<name>.tmp<id>`) or a dot file.
fn unfinished(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    name.starts_with('.')
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.starts_with("tmp"))
}

/// Every file under `dir` (no symlinks followed), sorted. A missing folder
/// has none.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(rd) = fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                todo.push(e.path());
            } else {
                out.push(e.path());
            }
        }
    }
    out.sort();
    out
}

fn is_extents(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some(EXTENTS_EXT)
}

fn add_extents(file: &Path, named: &mut HashSet<String>) -> Result<()> {
    let text = fs::read_to_string(file)?;
    let x = Extents::parse(&text)
        .map_err(|e| Error::Invalid(format!("{}: {e}", file.display())))?;
    named.extend(x.extents.into_iter().map(|e| e.hash));
    Ok(())
}

/// The hashes the repository at `root` names (module docs), and the extent
/// tables in each of `extents_dirs`.
pub fn named_raws(root: &Path, extents_dirs: &[PathBuf]) -> Result<HashSet<String>> {
    let mut named = HashSet::new();
    let (tags, raw) = (root.join("tags"), root.join("raw"));
    for file in files_under(&tags) {
        if unfinished(&file) {
            continue;
        }
        let bytes = fs::read(&file)?;
        let tag = decode(&bytes).map_err(|e| Error::Invalid(format!("{}: {e}", file.display())))?;
        if let Some(t) = tag.tree() {
            named.extend(t.raws.iter().map(|r| r.hex()));
        }
    }
    // Everything else under the repository: `maps/`, the stash, any other
    // folder (not `tags/`, read above, nor `raw/`, what is named).
    let mut rest = Vec::new();
    for e in fs::read_dir(root).into_iter().flatten().flatten() {
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if path != tags && path != raw {
                rest.extend(files_under(&path));
            }
        } else if !ft.is_symlink() {
            rest.push(path);
        }
    }
    let maps = root.join("maps");
    for file in rest {
        if unfinished(&file) {
            continue;
        }
        if is_extents(&file) {
            add_extents(&file, &mut named)?;
        } else if file.parent() == Some(maps.as_path())
            && file.extension().and_then(|e| e.to_str()) == Some("txt")
        {
            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };
            if let Ok(m) = Manifest::parse(&text)
                && let Some(h) = m.low_detail
            {
                named.insert(h);
            }
        }
    }
    for dir in extents_dirs {
        for file in files_under(dir) {
            if is_extents(&file) && !unfinished(&file) {
                add_extents(&file, &mut named)?;
            }
        }
    }
    Ok(named)
}

/// Remove the raw files under `<root>/raw/` nothing names
/// ([`named_raws`] over `root` and `extents_dirs`) and last written at
/// least `min_age` ago (a writer that stores raw files before the table
/// naming them is not raced). With `dry_run`, what would go.
pub fn prune_raws(
    root: &Path,
    extents_dirs: &[PathBuf],
    min_age: Duration,
    dry_run: bool,
) -> Result<PrunedRaws> {
    let named = named_raws(root, extents_dirs)?;
    let now = SystemTime::now();
    let mut out = PrunedRaws::default();
    for file in files_under(&root.join("raw")) {
        let hash = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        if named.contains(&hash) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&file) else {
            continue;
        };
        let age = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .unwrap_or_default();
        if age < min_age {
            continue;
        }
        if !dry_run && fs::remove_file(&file).is_err() {
            continue;
        }
        out.bytes += meta.len();
        out.removed.push(hash);
    }
    out.removed.sort();
    Ok(out)
}

#[cfg(test)]
#[path = "prune_tests.rs"]
mod tests;
