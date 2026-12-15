//! `<data>/packages/cache`: the maps the package rewrite built, kept per
//! base map (docs/runtime/vfs/storage.md, "The packages cache").
//!
//! An entry is `<base>-<key>.splice` and `<base>-<key>.json` (the first 16
//! hex digits of the base map's SHA-256, then of the key over the packages
//! applied: `workspace::rewrite`). `base-ids/` keeps each base's SHA-256 by
//! its host file's identity, so a later process does not read the map
//! again. A sweep:
//!
//! | Rule | Goes |
//! |---|---|
//! | age | an entry not used for [`CACHE_AGE`] |
//! | orphan | an entry not used for [`ORPHAN_AGE`] whose base no map names ([`live_bases`]) |
//! | newest | every entry of a base but the one used last |
//! | cap | the least recently used entries, until the rest fit [`PACKAGES_CACHE_CAP`] |
//! | stale base id | a `base-ids/` file whose host file is gone or changed |
//!
//! The orphan rule runs only when `<data>/tags/stamps.txt` reads: without
//! it the disc's maps are not known, and nothing is taken for an orphan.
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::{CACHE_AGE, DAY, Report, age, expire, remove_file};

/// The packages cache's size cap, as the level images' (`workspace::level`).
pub const PACKAGES_CACHE_CAP: u64 = 4 << 30;
/// An entry whose base no map names goes once it is not used for this
/// long: a base with no host file (a package served as an overlay) is not
/// in `base-ids/`, and its entry is renewed on each use.
pub const ORPHAN_AGE: Duration = DAY;
/// The folder of base hashes by host file identity.
const BASE_IDS: &str = "base-ids";

/// One cached map: its files and when it was last used.
struct Entry {
    base: String,
    used: SystemTime,
    bytes: u64,
    files: Vec<(PathBuf, fs::Metadata)>,
    /// The receipt's `map`: the SHA-256 of the splice, which is the whole
    /// map for a replaced one (mainmenu with the level pictures in it, the
    /// base of a further rebuild).
    map: Option<String>,
}

fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The first 16 hex digits of `sha`, lower case, if it is a SHA-256.
fn prefix(sha: &str) -> Option<String> {
    let sha = sha.trim();
    hex(sha, 64).then(|| sha[..16].to_ascii_lowercase())
}

/// The base of an entry file `<16 hex>-<16 hex>.<ext>...`, and its stem.
fn entry_of(name: &str) -> Option<(&str, &str)> {
    let stem = name.split('.').next()?;
    let (base, key) = stem.split_once('-')?;
    (hex(base, 16) && hex(key, 16) && name.len() > stem.len()).then_some((stem, base))
}

/// The `"map"` of a receipt's JSON text.
fn receipt_map(text: &str) -> Option<String> {
    let at = text.find("\"map\"")?;
    let rest = &text[at + 5..];
    let start = rest.find('"')? + 1;
    let end = start + rest[start..].find('"')?;
    prefix(&rest[start..end])
}

/// Whether the host file a base id names is as it was: `host <path>
/// @<offset>+<len> file <size> <mtime ns> <dev:ino>`
/// (`content::patch::host_identity`). `None` for an identity of another
/// form, which is kept.
fn host_identity_holds(identity: &str) -> Option<bool> {
    let rest = identity.strip_prefix("host ")?;
    let at = rest.rfind(" @")?;
    let (path, tail) = (&rest[..at], &rest[at + 2..]);
    let f: Vec<&str> = tail.split(' ').collect();
    let [_, "file", size, mtime, inode] = f.as_slice() else { return None };
    let Ok(meta) = fs::metadata(path) else { return Some(false) };
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().to_string());
    #[cfg(unix)]
    let same_inode = {
        use std::os::unix::fs::MetadataExt;
        *inode == format!("{}:{}", meta.dev(), meta.ino())
    };
    #[cfg(not(unix))]
    let same_inode = *inode == "-";
    Some(meta.len().to_string() == *size && modified.as_deref() == Some(*mtime) && same_inode)
}

/// Every SHA-256 named by a `file` line in the `*.extents` tables and
/// `*.converted` markers directly in `dir`.
fn file_lines(dir: &Path, out: &mut HashSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or_default();
        if ext != "extents" && ext != "converted" {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else { continue };
        for line in text.lines().take(4) {
            if let Some(sha) = line.strip_prefix("file\t").or_else(|| line.strip_prefix("file ")) {
                out.extend(prefix(sha));
            }
        }
    }
}

/// The bases a map of this data root may still be: the disc's maps as the
/// store last hashed them (`<data>/tags/stamps.txt`, column 6), the store's
/// levels and converted levels (`file` of `<data>/tags/maps/*.extents` and
/// `*.converted`), the level images (`file` of
/// `<data>/store/images/*.extents`: Halo 1 and other store levels as the
/// game is served them) and the names of `<data>/maps/cache/*.map`. `None`
/// when `stamps.txt` does not read.
pub fn live_bases(root: &Path) -> Option<HashSet<String>> {
    let stamps = fs::read_to_string(root.join("tags").join("stamps.txt")).ok()?;
    let mut live = HashSet::new();
    for line in stamps.lines() {
        if let [_, _, _, _, _, sha] = line.split('\t').collect::<Vec<_>>().as_slice() {
            live.extend(prefix(sha));
        }
    }
    if live.is_empty() {
        return None;
    }
    file_lines(&root.join("tags").join("maps"), &mut live);
    file_lines(&root.join("store").join("images"), &mut live);
    if let Ok(entries) = fs::read_dir(root.join("maps").join("cache")) {
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if let Some(stem) = name.strip_suffix(".map")
                && stem.len() >= 16
                && hex(&stem[..16], 16)
            {
                live.insert(stem[..16].to_ascii_lowercase());
            }
        }
    }
    Some(live)
}

/// Sweeps `<root>/packages/cache` (module docs).
pub(super) fn sweep(root: &Path, now: SystemTime, r: &mut Report) {
    sweep_capped(root, now, PACKAGES_CACHE_CAP, r);
}

fn sweep_capped(root: &Path, now: SystemTime, cap: u64, r: &mut Report) {
    let dir = root.join("packages").join("cache");
    let Ok(listing) = fs::read_dir(&dir) else { return };
    let mut entries: BTreeMap<String, Entry> = BTreeMap::new();
    for e in listing.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() {
            if name != BASE_IDS {
                expire(&path, CACHE_AGE, now, r);
                let _ = fs::remove_dir(&path);
            }
            continue;
        }
        let Some((stem, base)) = entry_of(&name) else {
            if age(&meta, now) >= CACHE_AGE {
                remove_file(&path, &meta, r);
            }
            continue;
        };
        let entry = entries.entry(stem.to_owned()).or_insert_with(|| Entry {
            base: base.to_ascii_lowercase(),
            used: SystemTime::UNIX_EPOCH,
            bytes: 0,
            files: Vec::new(),
            map: None,
        });
        entry.used = entry.used.max(meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        entry.bytes += meta.len();
        if name == format!("{stem}.json") {
            entry.map = fs::read_to_string(&path).ok().and_then(|t| receipt_map(&t));
        }
        entry.files.push((path, meta));
    }

    // Base ids: a stale one goes; a current one names a live base.
    let mut live = live_bases(root);
    if let Ok(ids) = fs::read_dir(dir.join(BASE_IDS)) {
        for e in ids.flatten() {
            let path = e.path();
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if !meta.is_file() {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap_or_default();
            let (identity, sha) = text.split_once('\n').unwrap_or((text.as_str(), ""));
            match host_identity_holds(identity) {
                Some(false) => remove_file(&path, &meta, r),
                Some(true) => {
                    if let Some(live) = &mut live {
                        live.extend(prefix(sha));
                    }
                }
                None => {
                    if age(&meta, now) >= CACHE_AGE {
                        remove_file(&path, &meta, r);
                    } else if let Some(live) = &mut live {
                        live.extend(prefix(sha));
                    }
                }
            }
        }
    }
    // A map built whole from a live base (mainmenu with its pictures) is
    // itself the base of the set's rebuild over it.
    if let Some(live) = &mut live {
        loop {
            let more: Vec<String> = entries
                .values()
                .filter(|e| live.contains(&e.base))
                .filter_map(|e| e.map.clone())
                .filter(|m| !live.contains(m))
                .collect();
            if more.is_empty() {
                break;
            }
            live.extend(more);
        }
    }

    let mut kept: Vec<Entry> = Vec::new();
    let mut gone: Vec<Entry> = Vec::new();
    let mut all: Vec<Entry> = entries.into_values().collect();
    // Most recently used first.
    all.sort_by_key(|b| std::cmp::Reverse(b.used));
    let mut bases = HashSet::new();
    for e in all {
        let unused = now.duration_since(e.used).unwrap_or_default();
        let orphan = live.as_ref().is_some_and(|l| !l.contains(&e.base)) && unused >= ORPHAN_AGE;
        if unused >= CACHE_AGE || orphan || !bases.insert(e.base.clone()) {
            gone.push(e);
        } else {
            kept.push(e);
        }
    }
    // The cap: least recently used first.
    let mut total: u64 = kept.iter().map(|e| e.bytes).sum();
    while total > cap {
        let Some(e) = kept.pop() else { break };
        total -= e.bytes;
        gone.push(e);
    }
    for e in gone {
        // The receipt first: without it the splice is not used.
        let mut files = e.files;
        files.sort_by_key(|(p, _)| p.extension().is_none_or(|x| x != "json"));
        for (path, meta) in files {
            remove_file(&path, &meta, r);
        }
    }
}

#[cfg(test)]
#[path = "tidy_packages_tests.rs"]
mod tests;
