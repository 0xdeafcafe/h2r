//! A package's journal as it was read last: its changes, the newest of them
//! first where it is long, and the entries they are.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use ::workspace::journal::pages::{Marked, Pages, ids_differ};
use ::workspace::journal::{self, Change};
use hostfs as fs;

use super::Entry;
use super::read::entries;

/// An entry and the changes it is of, the oldest first.
pub(super) type Listed = (Arc<Entry>, Vec<String>);
/// What a journal file is known by: another file has another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    time: Option<SystemTime>,
    pub len: u64,
    /// Of its bytes, where files have no times: the browser's are in memory.
    mark: u64,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Kept {
    /// The package's name, which its entries say.
    pub name: String,
    /// None where there is no file.
    pub stamp: Option<Stamp>,
    /// The changes read so far, the oldest of them first.
    pub marked: Arc<Vec<Marked>>,
    /// The entries they are.
    pub listed: Arc<Vec<Listed>>,
    /// There are none older.
    pub whole: bool,
    /// Which reading it is of: a later one stands.
    pub turn: u64,
    /// How many changes were read from their text to make this: the tests
    /// count by it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub parsed: usize,
}

impl Kept {
    fn new(of: &Of, marked: Vec<Marked>, whole: bool, parsed: usize) -> Self {
        let listed = entries(&of.package, &of.name, marked.iter().map(|(_, change)| &**change));
        Self { name: of.name.clone(), stamp: of.stamp, marked: Arc::new(marked), listed: Arc::new(listed), whole, turn: of.turn, parsed }
    }

    /// The changes, the oldest first.
    pub fn changes(&self) -> impl DoubleEndedIterator<Item = &Change> + ExactSizeIterator {
        self.marked.iter().map(|(_, change)| &**change)
    }

    /// The changes by the marks of their text, not to read them again.
    pub fn known(&self) -> HashMap<u64, Arc<Change>> {
        self.marked.iter().cloned().collect()
    }

    /// The entry of key `key`.
    pub fn entry(&self, key: &str) -> Option<&Listed> {
        self.listed.iter().rev().find(|(entry, _)| entry.key == key)
    }

    /// The entry that change `id` is in.
    pub fn holding(&self, id: &str) -> Option<&Listed> {
        self.listed.iter().rev().find(|(_, ids)| ids.iter().any(|i| i == id))
    }
}

/// A journal that is to be read.
pub(super) struct Of {
    pub package: String,
    pub name: String,
    /// None where the package has no folder here.
    pub dir: Option<PathBuf>,
    pub stamp: Option<Stamp>,
    pub turn: u64,
    /// What was read of it before.
    pub known: HashMap<u64, Arc<Change>>,
}

pub(super) fn stamp_of(dir: Option<&Path>) -> Option<Stamp> {
    let file = journal::path(dir?);
    let meta = fs::metadata(&file).ok()?;
    let time = meta.modified().ok();
    let mut mark = DefaultHasher::new();
    if time.is_none() {
        fs::read(&file).ok()?.hash(&mut mark);
    }
    Some(Stamp { time, len: meta.len(), mark: mark.finish() })
}

/// Reads one journal back from its newest change.
pub(super) struct Reader {
    pub of: Of,
    pages: Option<Pages>,
    got: Vec<Marked>,
}

impl Reader {
    pub fn new(of: Of) -> Self {
        Self { of, pages: None, got: Vec::new() }
    }

    /// Reads `most` changes further back, and gives all there are by then.
    pub fn step(&mut self, most: usize) -> Result<Kept, String> {
        match self.back(most) {
            Ok(kept) => Ok(kept),
            // Laid out by hand, or broken: read whole, it says which.
            Err(_) => {
                let changes = self.of.dir.as_deref().map_or_else(|| Ok(Vec::new()), |dir| journal::read(dir).map(|j| j.changes))?;
                let parsed = changes.len();
                let marked = changes.into_iter().map(|change| (0, Arc::new(change))).collect();
                Ok(Kept::new(&self.of, marked, true, parsed))
            }
        }
    }

    fn back(&mut self, most: usize) -> Result<Kept, String> {
        let pages = match &mut self.pages {
            Some(pages) => pages,
            none => none.insert(self.of.dir.as_deref().map_or_else(|| Ok(Pages::default()), Pages::open)?),
        };
        let mut all = pages.older(most, &|mark| self.of.known.get(&mark).cloned())?;
        all.append(&mut self.got);
        self.got = all;
        let whole = pages.left() == 0;
        if whole && !ids_differ(&self.got) {
            return Err("an id is used twice".into());
        }
        Ok(Kept::new(&self.of, self.got.clone(), whole, pages.parsed))
    }
}
