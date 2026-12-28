//! What the game thread knows of this machine's maps
//! (docs/extensions/forge/forge-map-variants-files.md, "What the lobby
//! knows without waiting").
//!
//! A build holds the [`super::Maps`] until it is done, and a map's hash
//! reads the whole map. The game thread does neither: it reads the answers
//! kept here, and asks for one that is missing ([`hash`], and
//! [`super::goals`] for the variants' goals). A thread reads it, keeps it
//! and counts a change ([`changes`]), which is what an open picker looks at
//! to fill in. The hashes are those of one [`SharedMaps`] and are kept
//! while it is in use, as the maps are the disc's.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use content::MapId;
use content::manifest::{MANIFEST_FILE, Manifest};
use content_hash::Sha256;
use forge_doc::MapRows;
use forge_doc::games::GameSet;

use super::SharedMaps;

/// What is known of this machine's map of a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installed {
    /// Its hash is being read.
    Unread,
    /// Its SHA-256; `None` when this machine has no such map.
    Read(Option<Sha256>),
}

/// The goals of a variant: the base map's path and the document's id.
pub(super) type GoalKey = (String, Sha256);

#[derive(Default)]
pub(super) struct State {
    /// The maps `hashes` are of.
    maps: Option<SharedMaps>,
    /// By lower case name.
    hashes: BTreeMap<String, Option<Sha256>>,
    /// The names to read, the one being read first.
    wanted: VecDeque<String>,
    hashing: bool,
    /// The base maps' placements, by path. A variant's id names its base's
    /// bytes, so a path's rows serve every variant that can be used on it.
    pub(super) rows: BTreeMap<String, Arc<MapRows>>,
    /// `None` when they could not be read.
    pub(super) goals: BTreeMap<GoalKey, Option<GameSet>>,
    /// The base maps whose variants' goals a thread is reading.
    pub(super) reading_goals: BTreeSet<String>,
    pub(super) changes: u64,
    /// Counts the lobby's picks, so a thread knows its own is still held.
    turn: u64,
}

impl State {
    fn is_of(&self, maps: &SharedMaps) -> bool {
        self.maps.as_ref().is_some_and(|held| Arc::ptr_eq(held, maps))
    }

    /// Other maps than the last: their hashes are not known.
    fn follow(&mut self, maps: &SharedMaps) {
        if !self.is_of(maps) {
            self.maps = Some(Arc::clone(maps));
            self.hashes.clear();
            self.wanted.clear();
            self.hashing = false;
        }
    }
}

pub(super) type Shared = Arc<Mutex<State>>;

#[cfg(not(test))]
pub(super) fn shared() -> Shared {
    static KNOWN: std::sync::OnceLock<Shared> = std::sync::OnceLock::new();
    KNOWN.get_or_init(Shared::default).clone()
}

/// Each test thread has its own, as it has its own lobby.
#[cfg(test)]
pub(super) fn shared() -> Shared {
    thread_local! {
        static KNOWN: Shared = Shared::default();
    }
    KNOWN.with(Shared::clone)
}

/// Held for a look or a note, never across a read.
pub(super) fn lock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// The hash of the map `map` of `maps`, never waiting: one not read yet is
/// asked for.
pub(super) fn hash(maps: &SharedMaps, map: &str) -> Installed {
    let state = shared();
    let name = map.to_ascii_lowercase();
    {
        let mut st = lock(&state);
        st.follow(maps);
        if let Some(hash) = st.hashes.get(&name) {
            return Installed::Read(*hash);
        }
        let new = !st.wanted.contains(&name);
        if new {
            st.wanted.push_back(name.clone());
        }
        // Read elsewhere: [`answer`] brings it.
        if super::elsewhere::installed() {
            st.hashing = true;
            drop(st);
            if new {
                super::elsewhere::ask_hash(&name);
            }
            return Installed::Unread;
        }
        if st.hashing {
            return Installed::Unread;
        }
        st.hashing = true;
    }
    let (reader, theirs) = (Arc::clone(&state), Arc::clone(maps));
    let spawned = std::thread::Builder::new()
        .name("map-hashes".into())
        .spawn(move || read_wanted(&reader, &theirs));
    match spawned {
        Ok(_) => Installed::Unread,
        // No thread to read it on (the browser): it is read here.
        Err(_) => {
            read_wanted(&state, maps);
            Installed::Read(read(&state, maps, map))
        }
    }
}

/// Reads what is wanted of `maps` until nothing is, or other maps are in use.
fn read_wanted(state: &Shared, maps: &SharedMaps) {
    loop {
        let name = {
            let mut st = lock(state);
            if !st.is_of(maps) {
                return;
            }
            let Some(name) = st.wanted.front().cloned() else {
                st.hashing = false;
                return;
            };
            name
        };
        read(state, maps, &name);
        let mut st = lock(state);
        if st.is_of(maps) {
            st.wanted.retain(|w| *w != name);
        }
    }
}

/// The hash of the map `map` of `maps`, read elsewhere
/// ([`super::elsewhere::hash_answered`]).
pub(super) fn answer(maps: &SharedMaps, map: &str, hash: Option<Sha256>) {
    let name = map.to_ascii_lowercase();
    let state = shared();
    let mut st = lock(&state);
    if !st.is_of(maps) {
        return;
    }
    st.wanted.retain(|w| *w != name);
    st.hashing = !st.wanted.is_empty();
    st.hashes.insert(name, hash);
    st.changes += 1;
}

/// [`hash`], waiting for the maps and the read: not on the game thread.
pub(super) fn read(state: &Shared, maps: &SharedMaps, map: &str) -> Option<Sha256> {
    let name = map.to_ascii_lowercase();
    {
        let mut st = lock(state);
        st.follow(maps);
        if let Some(hash) = st.hashes.get(&name) {
            return *hash;
        }
    }
    // Read elsewhere: there is no hash until [`answer`] brings it.
    if super::elsewhere::installed() {
        let _ = self::hash(maps, map);
        return None;
    }
    let hash = maps.lock().unwrap_or_else(|e| e.into_inner()).installed(map);
    let mut st = lock(state);
    if st.is_of(maps) {
        st.hashes.insert(name, hash);
        st.changes += 1;
    }
    hash
}

/// Whether a map's hash is being read.
pub(super) fn reading() -> bool {
    lock(&shared()).hashing
}

/// Counts what a thread has read since the game started.
pub fn changes() -> u64 {
    lock(&shared()).changes
}

/// The lobby holds another pick, or none.
pub(super) fn next_turn() -> u64 {
    let state = shared();
    let mut st = lock(&state);
    st.turn += 1;
    st.turn
}

/// Whether the pick of `turn` is still the lobby's.
pub(super) fn is_turn(state: &Shared, turn: u64) -> bool {
    lock(state).turn == turn
}

/// Where a built package is, as far as can be told without waiting.
pub(super) enum Found {
    Here(PathBuf),
    /// This machine has none.
    No,
    /// The maps are held by a build or a hash.
    Busy,
}

/// The built package of `id`: a short read, made only while nothing holds
/// the maps.
pub(super) fn package(maps: &SharedMaps, id: &MapId) -> Found {
    let maps = match maps.try_lock() {
        Ok(maps) => maps,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => return Found::Busy,
    };
    match maps.cached(id) {
        Some(dir) => Found::Here(dir),
        None => Found::No,
    }
}

/// The package of `id` in the data directory `data`, where a build writes
/// it: for a game that starts while the maps are held.
pub(super) fn on_disk(data: &Path, id: &MapId) -> Option<PathBuf> {
    let dir = content::store::maps_dir(data).join(format!("forge-{}", &id.to_string()[..16]));
    let text = hostfs::read_to_string(dir.join(MANIFEST_FILE)).ok()?;
    let manifest = Manifest::from_toml(&text).ok()?;
    (manifest.map_id() == *id).then_some(dir)
}
