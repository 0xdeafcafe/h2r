//! The package set the window reads every frame ([`App::package_set`]):
//! read from disk once per change, not once per frame. Reading it parses
//! every baked package and every package folder under the data root, with
//! each file's bytes, so a frame that read it (the document chip, the
//! document's asset) spent milliseconds on disk.
//!
//! The cached set is read again when:
//! - Studio itself may have written: every action ([`App::dispatch`]) and
//!   every agent call but `studio.perf` and `session.*` call
//!   [`App::packages_changed`];
//! - the data root changes;
//! - something outside Studio writes under `<data>/packages` (a job, the
//!   `h2` CLI, an editor): a background thread stamps the folder's file
//!   names, sizes and times every [`STAMP_EVERY`] and a new stamp drops
//!   the cache.
//!
//! Code that writes and then reads the set in one call keeps
//! [`super::assets::read_set`], which always reads.

use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use ::workspace::{CACHE_DIR, GameSet, PACKAGES_DIR};

use super::App;

/// How often the background thread stamps the packages folder.
pub const STAMP_EVERY: Duration = Duration::from_secs(1);

/// The package folder's stamp: every file and folder under
/// `<data>/packages` but the built maps' cache, by relative path, size
/// and modified time. Any write, add, rename or removal changes it.
pub fn stamp(data_root: &Path) -> u64 {
    let root = data_root.join(PACKAGES_DIR);
    let mut h = DefaultHasher::new();
    let mut dirs = vec![root.clone()];
    let mut entries: Vec<(PathBuf, u64, u128)> = Vec::new();
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = e.path();
            if dir == root && e.file_name() == CACHE_DIR {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            if meta.is_dir() {
                dirs.push(path.clone());
            }
            let rel = path.strip_prefix(&root).unwrap_or(&path).to_path_buf();
            entries.push((rel, meta.len(), modified));
        }
    }
    entries.sort();
    entries.hash(&mut h);
    h.finish()
}

struct Entry {
    root: PathBuf,
    rev: u64,
    stamp: u64,
    set: Arc<GameSet>,
}

/// The background stamp of one data root.
struct Watch {
    root: PathBuf,
    stamp: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Watch {
    fn start(root: &Path) -> Self {
        let stamp = Arc::new(AtomicU64::new(self::stamp(root)));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, st, r) = (Arc::clone(&stamp), Arc::clone(&stop), root.to_path_buf());
        let _ = std::thread::Builder::new()
            .name("studio-package-stamp".into())
            .spawn(move || {
                while !st.load(Ordering::Relaxed) {
                    std::thread::sleep(STAMP_EVERY);
                    s.store(self::stamp(&r), Ordering::Relaxed);
                }
            });
        Self { root: root.to_path_buf(), stamp, stop }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The cached set and what it was read at.
#[derive(Default)]
pub struct Cache {
    entry: RefCell<Option<Entry>>,
    rev: Cell<u64>,
    watch: RefCell<Option<Watch>>,
    /// Sets read from disk (tests).
    pub(crate) reads: Cell<u64>,
}

impl Cache {
    /// The set under `root`, read when anything it depends on changed.
    pub fn get(&self, root: &Path, read: impl FnOnce(&Path) -> GameSet) -> Arc<GameSet> {
        let stamp = {
            let mut watch = self.watch.borrow_mut();
            if watch.as_ref().is_none_or(|w| w.root.as_path() != root) {
                *watch = Some(Watch::start(root));
            }
            watch.as_ref().map_or(0, |w| w.stamp.load(Ordering::Relaxed))
        };
        let rev = self.rev.get();
        let mut entry = self.entry.borrow_mut();
        if let Some(e) = entry.as_ref()
            && e.root.as_path() == root
            && e.rev == rev
            && e.stamp == stamp
        {
            return Arc::clone(&e.set);
        }
        let _t = crate::perf::span("io.package_set");
        let set = Arc::new(read(root));
        self.reads.set(self.reads.get() + 1);
        *entry = Some(Entry { root: root.to_path_buf(), rev, stamp, set: Arc::clone(&set) });
        set
    }

    /// Studio may have written a package: the next [`Self::get`] reads.
    pub fn changed(&self) {
        self.rev.set(self.rev.get().wrapping_add(1));
    }

    /// Bumped by every [`Self::changed`].
    pub fn rev(&self) -> u64 {
        self.rev.get()
    }
}

impl App {
    /// The package set for the window's per-frame reads: the baked
    /// packages and the folders under the data root, read once per
    /// change (`app::package_set`).
    pub fn package_set(&self) -> Arc<GameSet> {
        self.package_sets.get(&self.data_root(), super::assets::read_set)
    }

    /// Studio may have written under the data root: the cached package
    /// set is read again.
    pub fn packages_changed(&self) {
        self.package_sets.changed();
        *self.edit_target_seen.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("studio-set-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(PACKAGES_DIR).join("pogo")).unwrap();
        std::fs::write(dir.join(PACKAGES_DIR).join("pogo").join("package.toml"), "a").unwrap();
        dir
    }

    fn empty(_: &Path) -> GameSet {
        GameSet::default()
    }

    #[test]
    fn the_set_is_read_once_until_studio_or_the_root_changes() {
        let a = temp("rev-a");
        let b = temp("rev-b");
        let cache = Cache::default();
        let first = cache.get(&a, empty);
        let again = cache.get(&a, empty);
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(cache.reads.get(), 1);
        // Studio wrote (an action or an agent call): read again.
        cache.changed();
        let after = cache.get(&a, empty);
        assert!(!Arc::ptr_eq(&first, &after));
        assert_eq!(cache.reads.get(), 2);
        // Another data root.
        cache.get(&b, empty);
        assert_eq!(cache.reads.get(), 3);
        cache.get(&b, empty);
        assert_eq!(cache.reads.get(), 3);
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_write_outside_studio_changes_the_stamp_but_the_maps_cache_does_not() {
        let root = temp("stamp");
        let before = stamp(&root);
        assert_eq!(stamp(&root), before);
        // A built map under the cache folder is not a package change.
        std::fs::create_dir_all(root.join(PACKAGES_DIR).join(CACHE_DIR)).unwrap();
        std::fs::write(root.join(PACKAGES_DIR).join(CACHE_DIR).join("x.map"), "map").unwrap();
        assert_eq!(stamp(&root), before);
        // A new file in a package is.
        std::fs::write(root.join(PACKAGES_DIR).join("pogo").join("item.yaml"), "b").unwrap();
        let added = stamp(&root);
        assert_ne!(added, before);
        // So is a longer file.
        std::fs::write(root.join(PACKAGES_DIR).join("pogo").join("item.yaml"), "bigger").unwrap();
        assert_ne!(stamp(&root), added);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_new_stamp_drops_the_cached_set() {
        let root = temp("watch");
        let cache = Cache::default();
        cache.get(&root, empty);
        // As the background thread does after an outside write.
        cache.watch.borrow().as_ref().unwrap().stamp.fetch_add(1, Ordering::Relaxed);
        cache.get(&root, empty);
        assert_eq!(cache.reads.get(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn package_set_follows_actions() {
        let root = temp("app");
        let mut app = App::new();
        app.set_data_root(root.clone());
        let first = app.package_set();
        assert!(Arc::ptr_eq(&first, &app.package_set()));
        let rev = app.package_sets.rev();
        app.dispatch(crate::app::Action::Undo);
        assert_ne!(app.package_sets.rev(), rev);
        assert!(!Arc::ptr_eq(&first, &app.package_set()));
        let _ = std::fs::remove_dir_all(root);
    }
}
