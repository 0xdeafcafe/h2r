//! The sweep after an import's commit (docs/games/h1/asset-store.md,
//! "Sweeping old variants"): the game's tag files nothing reads any more,
//! and the temporary files a stopped write left, under `<store>/tags/<game>/`
//! and `<store>/<game>/`.
//!
//! A tag file stays while one of these names it:
//!
//! | Namer | Why |
//! |---|---|
//! | it is the key's main file | a level reads the main file of every key its entry names no variant for |
//! | a level entry of any game names the variant, one put aside too (`level_store::away`) | the level reads it |
//! | the newest index line of its key and source kind | a sandbox's copy falls back on it (`level_store::index`) |
//! | an index line of a map with no newer line for that key | the line still says what the map met |
//!
//! Every other variant file is superseded: a later conversion of each map
//! that put it put the key again. Its index lines go with it, written
//! before the file is removed. A variant file no index line names (a run
//! stopped between the file and the commit) goes too. A file written less
//! than [`SWEEP_GRACE`] ago stays, so another import's uncommitted files
//! are not raced.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use hostfs as fs;
use level_store::LevelEntry;
use tags::repo::TagKey;
use tags::repo::prune::{self, PrunedRaws};

use super::Store;
use crate::Result;
use crate::key::Game;
use crate::sources::SourceKind;

/// How long after it was written a file the sweep would remove is kept: a
/// writer stores a tag file before the index line that names it is
/// committed.
pub const SWEEP_GRACE: Duration = Duration::from_secs(60 * 60);

/// How long after it was written a raw file nothing names is kept: a
/// writer stores raw files before the tag or pack index that names them.
pub const RAW_GRACE: Duration = prune::GRACE;

/// What [`Store::sweep`] removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    /// The superseded tag files, sorted.
    pub files: Vec<PathBuf>,
    /// The temporary files of stopped writes, sorted.
    pub temps: Vec<PathBuf>,
    /// The index lines that went with the files.
    pub lines: usize,
    /// The bytes of the files removed.
    pub bytes: u64,
}

impl Swept {
    /// Whether nothing was removed.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.temps.is_empty()
    }

    /// The line an import says.
    pub fn line(&self) -> String {
        format!(
            "removed {} superseded tag file(s) and {} unfinished write(s), {:.1} MiB",
            self.files.len(),
            self.temps.len(),
            self.bytes as f64 / f64::from(1 << 20)
        )
    }
}

/// A temporary file of a write that did not finish: `write_atomic`'s
/// `<name>.tmp<process>` (the store's and the tag repository's).
fn unfinished(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(|e| e.strip_prefix("tmp"))
        .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
}

/// Every file under `dir` (no symlink followed); none for a missing folder.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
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

/// A path compared without case: a case-insensitive file system may list
/// a file in another case than its key, and a mismatch must keep the file.
fn folded(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

impl Store {
    /// The variants nothing reads any more (docs/games/h1/asset-store.md,
    /// "Sweeping old variants"), and the variants that stay: named by a
    /// level entry, or by an index line that stays.
    fn superseded(&self) -> (BTreeSet<(TagKey, String)>, BTreeSet<(TagKey, String)>) {
        let mut live: BTreeSet<(TagKey, String)> = BTreeSet::new();
        // A level that was deleted can come back while its files are there.
        let others: Vec<LevelEntry> = Game::ALL
            .into_iter()
            .filter(|g| *g != self.game)
            .flat_map(|g| LevelEntry::list_in(g, &self.root))
            .chain(Game::all().into_iter().flat_map(|g| level_store::away::held(g, &self.root)))
            .collect();
        for entry in self.levels.values().chain(&others) {
            for (k, v) in &entry.variants {
                live.insert((k.clone(), v.clone()));
            }
        }
        let mut named = BTreeSet::new();
        let mut dead = BTreeSet::new();
        for (key, lines) in &self.index {
            let mut newest: BTreeMap<SourceKind, u32> = BTreeMap::new();
            for l in lines {
                let n = newest.entry(l.source).or_insert(l.converter);
                *n = (*n).max(l.converter);
            }
            for l in lines {
                let Some(v) = &l.variant else { continue };
                named.insert((key.clone(), v.clone()));
                if newest.get(&l.source) == Some(&l.converter) {
                    live.insert((key.clone(), v.clone()));
                }
            }
            for l in lines {
                let Some(v) = &l.variant else { continue };
                let pair = (key.clone(), v.clone());
                if live.contains(&pair) {
                    continue;
                }
                // Every map that put it put the key again since.
                let replaced = lines.iter().filter(|o| o.variant.as_ref() == Some(v)).all(|o| {
                    lines
                        .iter()
                        .any(|n| n.source == o.source && n.map == o.map && n.converter > o.converter)
                });
                if replaced {
                    dead.insert(pair);
                }
            }
        }
        let keep = named.into_iter().filter(|p| !dead.contains(p)).chain(live).collect();
        (dead, keep)
    }

    /// Removes the game's tag files nothing reads any more and the
    /// temporary files of stopped writes (docs/games/h1/asset-store.md,
    /// "Sweeping old variants"), each written at least `min_age` ago; called
    /// after an import's commit.
    /// The index lines of the files removed are committed first. A file
    /// that does not remove stays (and is not counted).
    pub fn sweep(&mut self, min_age: Duration) -> Result<Swept> {
        let now = timeline::host_clock::system_now();
        let aged = |path: &Path| -> Option<u64> {
            let meta = fs::symlink_metadata(path).ok()?;
            // A time ahead of the clock is no age.
            let age = now.duration_since(meta.modified().ok()?).unwrap_or_default();
            (age >= min_age).then_some(meta.len())
        };
        let (dead, keep) = self.superseded();
        let path_of = |(k, v): &(TagKey, String)| folded(&self.repo.path_of(k, Some(v.as_str())));
        let dead_paths: BTreeMap<String, (TagKey, String)> =
            dead.iter().map(|p| (path_of(p), p.clone())).collect();
        let keep_paths: BTreeSet<String> = keep.iter().map(path_of).collect();
        let tags_dir = self.repo.root().join("tags").join(self.game.dir());
        let mut out = Swept::default();
        let mut remove: Vec<(PathBuf, u64)> = Vec::new();
        let mut gone: BTreeSet<(TagKey, String)> = BTreeSet::new();
        let (mut variants_seen, mut variants_known) = (0usize, 0usize);
        for file in files_under(&tags_dir) {
            if unfinished(&file) {
                if let Some(len) = aged(&file) {
                    out.temps.push(file.clone());
                    remove.push((file, len));
                }
                continue;
            }
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !name.contains('~') {
                continue;
            }
            variants_seen += 1;
            let at = folded(&file);
            if keep_paths.contains(&at) {
                variants_known += 1;
                continue;
            }
            let pair = dead_paths.get(&at);
            if pair.is_some() {
                variants_known += 1;
            }
            let Some(len) = aged(&file) else { continue };
            if let Some(pair) = pair {
                gone.insert(pair.clone());
            }
            out.files.push(file.clone());
            remove.push((file, len));
        }
        // No variant on disk matches what the index names: the paths are not
        // read as they were written, and nothing is taken to be superseded.
        if variants_seen > 0 && variants_known == 0 && !(keep.is_empty() && dead.is_empty()) {
            return Ok(Swept::default());
        }
        for file in files_under(&self.dir()) {
            if unfinished(&file)
                && let Some(len) = aged(&file)
            {
                out.temps.push(file.clone());
                remove.push((file, len));
            }
        }
        if !gone.is_empty() {
            for (key, lines) in self.index.iter_mut() {
                let before = lines.len();
                lines.retain(|l| {
                    l.variant
                        .as_ref()
                        .is_none_or(|v| !gone.contains(&(key.clone(), v.clone())))
                });
                out.lines += before - lines.len();
            }
            self.commit()?;
        }
        let removed: BTreeSet<PathBuf> = remove
            .into_iter()
            .filter_map(|(file, len)| {
                fs::remove_file(&file).ok()?;
                out.bytes += len;
                Some(file)
            })
            .collect();
        out.files.retain(|f| removed.contains(f));
        out.temps.retain(|f| removed.contains(f));
        out.files.sort();
        out.temps.sort();
        Ok(out)
    }

    /// Removes the raw files nothing names any more (`tags::repo::prune`:
    /// every tag file of every game, the manifests, the extent tables of
    /// the maps and the level images, and the texture packs), each written
    /// at least `min_age` ago ([`RAW_GRACE`] after an import). Called after
    /// [`Store::sweep`], whose removed variants were the last to name
    /// some (docs/games/h1/asset-store.md, "Sweeping old variants").
    pub fn prune_raws(&self, min_age: Duration) -> Result<PrunedRaws> {
        let root = self.repo.root();
        Ok(prune::prune_raws(root, &prune::beside(root), min_age, false)?)
    }
}
