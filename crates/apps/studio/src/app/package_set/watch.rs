//! The thread that sees a write under `<data>/packages` from outside
//! Studio: a job, the `h2` CLI, an editor.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ::workspace::{CACHE_DIR, PACKAGES_DIR};

use super::STAMP_EVERY;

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

/// The background stamp of one data root.
pub(super) struct Watch {
    root: PathBuf,
    stamp: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Watch {
    pub(super) fn start(root: &Path) -> Self {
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

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    /// The stamp the thread took last.
    pub(super) fn now(&self) -> u64 {
        self.stamp.load(Ordering::Relaxed)
    }

    /// As the thread finds a write from outside.
    #[cfg(test)]
    pub(super) fn outside_write(&self) {
        self.stamp.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
