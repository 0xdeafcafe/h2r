//! The thread that sees a write under `<data>/packages` that the window did
//! not say it made: a job's, the `h2` CLI's, an editor's, an action's. It
//! reads the new set too, so the window only takes it.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};

use ::workspace::{CACHE_DIR, GameSet, PACKAGES_DIR};

use super::STAMP_EVERY;

/// The package folder's stamp: every file under `<data>/packages` but the
/// built maps' cache, by relative path, size and modified time, and every
/// folder by its path. Any write, add, rename or removal changes it.
///
/// A folder's own size and time are left out, and a file is asked for its
/// own: Windows brings what a listing says up to date some time after the
/// write, so the same folder read twice would seem changed.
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
            let Ok(kind) = e.file_type() else { continue };
            let rel = path.strip_prefix(&root).unwrap_or(&path).to_path_buf();
            if kind.is_dir() {
                dirs.push(path);
                entries.push((rel, 0, 0));
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            entries.push((rel, meta.len(), modified));
        }
    }
    entries.sort();
    entries.hash(&mut h);
    h.finish()
}

/// A set the thread read.
#[derive(Clone)]
pub(super) struct Read {
    pub(super) turn: u64,
    pub(super) stamp: u64,
    pub(super) set: Arc<GameSet>,
}

/// What the window and the thread share.
#[derive(Default)]
struct Shared {
    /// Looks at the folder so far, the window's and the thread's.
    turns: AtomicU64,
    read: Mutex<Option<Read>>,
}

impl Shared {
    fn look(&self, root: &Path) -> (u64, u64) {
        // The count first: a look that began before a write orders before the
        // one after it.
        let turn = self.turns.fetch_add(1, Ordering::Relaxed) + 1;
        (turn, stamp(root))
    }
}

/// The background look at one data root.
pub(super) struct Watch {
    root: PathBuf,
    shared: Arc<Shared>,
    /// Asks for a look now. The thread ends when this is dropped.
    now: mpsc::Sender<()>,
}

impl Watch {
    pub(super) fn start(root: &Path, read: fn(&Path) -> GameSet) -> Self {
        let shared = Arc::new(Shared::default());
        let (now, asked) = mpsc::channel();
        let (s, r) = (Arc::clone(&shared), root.to_path_buf());
        let _ = std::thread::Builder::new()
            .name("studio-package-stamp".into())
            .spawn(move || {
                let mut last = None;
                loop {
                    match asked.recv_timeout(STAMP_EVERY) {
                        // Several actions ask for one look.
                        Ok(()) => while asked.try_recv().is_ok() {},
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                    let (turn, stamp) = s.look(&r);
                    if last.replace(stamp) == Some(stamp) {
                        continue;
                    }
                    let set = Arc::new(read(&r));
                    // Each package by itself too, for what asks for one of them.
                    crate::app::package_doc::warm(&r);
                    *s.read.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(Read { turn, stamp, set });
                    // The window takes it on its next turn.
                    crate::app::new_map::wake();
                }
            });
        Self {
            root: root.to_path_buf(),
            shared,
            now,
        }
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    /// The folder's stamp now, and the look's place among the others.
    pub(super) fn look(&self) -> (u64, u64) {
        crate::perf::reads_files("the names, sizes and times of every package's files");
        self.shared.look(&self.root)
    }

    /// The set the thread read last, when it looked after `turn`.
    pub(super) fn newer(&self, turn: u64) -> Option<Read> {
        self.shared
            .read
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|r| r.turn > turn)
            .cloned()
    }

    /// Has the thread look now.
    pub(super) fn nudge(&self) {
        let _ = self.now.send(());
    }
}
