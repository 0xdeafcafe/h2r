//! The package set the window reads every frame ([`App::package_set`]):
//! read from disk once per change, not once per frame. Reading it parses
//! every baked package and every package folder under the data root, with
//! each file's bytes, so a frame that read it (the document chip, the
//! document's asset) spent milliseconds on disk.
//!
//! The cached set is another one only when a file under `<data>/packages`
//! is another than it was, by the folder's stamp (names, sizes and times,
//! `watch::stamp`), or the data root changes. A click that writes nothing
//! keeps the set, and with it everything that is made from it
//! ([`App::packages_written`]).
//! - Studio wrote ([`App::packages_changed`]), or may have (an agent's
//!   call): the next [`Cache::get`] looks at the stamp, and reads there and
//!   then if it is another, so what follows a write sees it.
//! - An action ran in the window ([`App::packages_acted`]), or something
//!   outside Studio wrote (a job, the `h2` CLI, an editor): the background
//!   thread, which looks every [`STAMP_EVERY`] and at once after an action,
//!   reads the set and hands it over. The window reads nothing.
//!
//! In the browser nothing outside the page writes its files, so there is no
//! thread: the page says when they changed (`web::shell`), and each time the
//! set is read.
//!
//! Code that writes and then reads the set in one call keeps [`read_set`],
//! which always reads.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ::workspace::GameSet;

use super::App;
#[cfg(feature = "native")]
use watch::Watch;
#[cfg(all(test, feature = "native"))]
use watch::stamp;

/// The set under `data_root`, read now: the game's own packages, then the
/// user's. The page has none of the game's.
#[track_caller]
pub fn read_set(data_root: &Path) -> GameSet {
    crate::perf::reads_files("the package set");
    #[cfg(feature = "native")]
    let baked = boot::packages::baked().0;
    #[cfg(not(feature = "native"))]
    let baked = Vec::new();
    GameSet::read(baked, data_root, &|_| true)
}

/// Identify a saved document by its full package source path.
pub(super) fn item_at_path(set: &GameSet, kind: content::package::Kind, path: &Path) -> Option<String> {
    for entry in &set.on {
        let id = entry.loaded.package.name();
        let Some(dir) = set.listed.iter().find(|entry| entry.id == id)
            .and_then(|entry| entry.dir.as_deref())
        else {
            continue;
        };
        let Ok(rel) = path.strip_prefix(dir) else { continue; };
        if let Some(index) = entry.loaded.package.manifest.items.iter().position(|item| {
            item.kind == kind && item.source.as_deref().is_some_and(|source| Path::new(source) == rel)
        }) {
            return Some(format!("item:{id}:{index}"));
        }
    }
    None
}

/// How often the background thread stamps the packages folder.
pub const STAMP_EVERY: Duration = Duration::from_secs(1);

#[cfg(feature = "native")]
mod watch;

struct Entry {
    root: PathBuf,
    /// The folder as it was when the set was read.
    #[cfg(feature = "native")]
    stamp: u64,
    /// When that was, in the count of the window's looks and the thread's: a
    /// set the thread read before a write is not taken after it.
    #[cfg(feature = "native")]
    turn: u64,
    set: Arc<GameSet>,
}

/// The cached set and what it was read at.
#[derive(Default)]
pub struct Cache {
    entry: RefCell<Option<Entry>>,
    rev: Cell<u64>,
    /// How many sets were given.
    written: Cell<u64>,
    /// Studio wrote, or may have: the next [`Self::get`] looks for itself.
    doubt: Cell<bool>,
    #[cfg(feature = "native")]
    watch: RefCell<Option<Watch>>,
    /// Sets the asking thread read from disk (tests).
    pub(crate) reads: Cell<u64>,
}

impl Cache {
    /// The set under `root`, read when a file it is made from is another.
    #[cfg(feature = "native")]
    pub fn get(&self, root: &Path, read: fn(&Path) -> GameSet) -> Arc<GameSet> {
        let mut watch = self.watch.borrow_mut();
        if watch.as_ref().is_none_or(|w| w.root() != root) {
            *watch = Some(Watch::start(root, read));
        }
        let watch = watch.as_ref().expect("it was just started");
        let mut entry = self.entry.borrow_mut();
        let doubt = self.doubt.replace(false);
        if let Some(e) = entry.as_mut().filter(|e| e.root.as_path() == root) {
            if !doubt {
                if let Some(new) = watch.newer(e.turn) {
                    e.turn = new.turn;
                    if new.stamp != e.stamp {
                        (e.stamp, e.set) = (new.stamp, new.set);
                        self.moved();
                    }
                }
                return Arc::clone(&e.set);
            }
            let (turn, stamp) = watch.look();
            e.turn = turn;
            if stamp == e.stamp {
                return Arc::clone(&e.set);
            }
        }
        let _t = crate::perf::span("io.package_set");
        // The stamp before the set: a write in between is seen next time.
        let (turn, stamp) = watch.look();
        let set = Arc::new(read(root));
        self.reads.set(self.reads.get() + 1);
        *entry = Some(Entry { root: root.to_path_buf(), stamp, turn, set: Arc::clone(&set) });
        self.moved();
        set
    }

    /// The set under `root`, read when the page said its files changed.
    #[cfg(not(feature = "native"))]
    pub fn get(&self, root: &Path, read: fn(&Path) -> GameSet) -> Arc<GameSet> {
        let mut entry = self.entry.borrow_mut();
        let doubt = self.doubt.replace(false);
        if let Some(e) = entry.as_ref()
            && e.root.as_path() == root
            && !doubt
        {
            return Arc::clone(&e.set);
        }
        let _t = crate::perf::span("io.package_set");
        let set = Arc::new(read(root));
        self.reads.set(self.reads.get() + 1);
        *entry = Some(Entry { root: root.to_path_buf(), set: Arc::clone(&set) });
        self.moved();
        set
    }

    /// Another set is given from here on.
    fn moved(&self) {
        self.written.set(self.written.get().wrapping_add(1));
        self.rev.set(self.rev.get().wrapping_add(1));
    }

    /// Studio wrote a package, or may have: the next [`Self::get`] looks.
    pub fn changed(&self) {
        self.doubt.set(true);
        self.rev.set(self.rev.get().wrapping_add(1));
    }

    /// An action of the window ran: the thread looks at once, and the window
    /// goes on with the set it has.
    #[cfg(feature = "native")]
    fn acted(&self) {
        match self.watch.borrow().as_ref() {
            Some(watch) => {
                watch.nudge();
                self.rev.set(self.rev.get().wrapping_add(1));
            }
            None => self.changed(),
        }
    }

    /// A window has a watcher for actual writes. The general cache's
    /// revision also changes on navigation. Only use that broader signal
    /// when a socket has no watcher.
    #[cfg(feature = "native")]
    pub(super) fn command_revision(&self) -> (bool, u64) {
        self.watch.borrow().as_ref().map_or((false, self.rev()), |_| (true, self.written.get()))
    }

    /// Bumped by every [`Self::changed`], every action and every new set: for
    /// what is made from more than the packages. What is made from the
    /// packages alone goes by [`App::packages_written`].
    pub fn rev(&self) -> u64 {
        self.rev.get()
    }
}

impl App {
    /// The package set for the window's per-frame reads: the baked
    /// packages and the folders under the data root, read once per
    /// change (`app::package_set`).
    pub fn package_set(&self) -> Arc<GameSet> {
        self.package_sets.get(&self.data_root(), read_set)
    }

    /// How many sets [`Self::package_set`] has given: another number is
    /// another set. It stands still while nothing is written.
    pub fn packages_written(&self) -> u64 {
        self.package_set();
        self.package_sets.written.get()
    }

    /// Studio wrote under the data root, or may have: the cached package
    /// set is read again if a file of it is another.
    pub fn packages_changed(&self) {
        self.package_sets.changed();
    }

    /// An action ran. Any of them may write a package, and nearly none does:
    /// where reads go to workers the package thread looks, elsewhere the next
    /// read of the set.
    #[cfg(feature = "native")]
    pub(super) fn packages_acted(&self) {
        if self.aside() {
            self.package_sets.acted();
        } else {
            self.packages_changed();
        }
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "package_set/tests.rs"]
mod tests;
