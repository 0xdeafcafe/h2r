//! Which maps have Siege's objectives, told off the game thread
//! (docs/extensions/game/map-select.md, "Siege, told off the game thread").
//!
//! Telling needs a census of the map: the map file read through the VFS
//! and parsed (`Sources::census`). Select Map's constructor runs on the
//! game thread and asks about every map, so it only reads answers told
//! before ([`known`]); a map not told yet is queued for the `siege-census`
//! worker and reads as "not Siege" for that open. The next open has it.
//!
//! An answer is kept per (list id, path, saved variant) under the
//! [`Stamp`] it was told under: the sandbox in force and the store's
//! revisions. A census that could not tell (`None`) is kept the same way.
//! A changed stamp tells every kept answer again; a changed catalogue
//! drops the answers of the maps it no longer lists ([`catalogue`]).
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

/// A map's question: its list id, its path, and the saved variant (file,
/// revision) applied, if any.
pub type Key = (u32, String, Option<(String, String)>);

/// What an answer depends on besides the map: the sandbox in force and
/// the store's revisions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    pub sandbox: String,
    pub store: String,
}

/// Tells one key: `Some(None)` when it cannot be told, `None` when it
/// cannot be asked yet (the sources are not installed): not kept, asked
/// again when the map is.
pub type Census = Box<dyn Fn(&Key) -> Option<Option<bool>> + Send + Sync>;
/// Reads the stamp in force (a few small files: the worker's to read).
pub type StampOf = Box<dyn Fn() -> Stamp + Send + Sync>;

/// How often an idle worker reads the stamp again.
const POLL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct State {
    /// The stamp as the worker last read it.
    stamp: Option<Stamp>,
    answers: BTreeMap<Key, (Stamp, Option<bool>)>,
    queue: VecDeque<Key>,
    /// Keys queued or being told.
    pending: BTreeSet<Key>,
    worker: Worker,
}

#[derive(Default, PartialEq, Eq)]
enum Worker {
    #[default]
    None,
    Running,
    /// No thread starts here: the caller tells.
    Inline,
}

pub struct Cache {
    census: Census,
    stamp_of: StampOf,
    /// The sandbox in force, cheap to read on any thread.
    sandbox: Box<dyn Fn() -> String + Send + Sync>,
    state: Mutex<State>,
    changed: Condvar,
}

impl Cache {
    pub fn new(
        census: Census,
        stamp_of: StampOf,
        sandbox: impl Fn() -> String + Send + Sync + 'static,
    ) -> Self {
        Cache {
            census,
            stamp_of,
            sandbox: Box::new(sandbox),
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The answer for `key` told under the stamp in force: `Some(true)` or
    /// `Some(false)`, `None` while it is not told (now queued) or when it
    /// cannot be told. Never runs a census on the calling thread unless no
    /// thread can be started.
    pub fn known(&'static self, key: Key) -> Option<bool> {
        let sandbox = (self.sandbox)();
        let mut st = self.lock();
        if let Some((stamp, answer)) = st.answers.get(&key)
            && st.stamp.as_ref() == Some(stamp)
            && stamp.sandbox == sandbox
        {
            return *answer;
        }
        self.start(&mut st);
        if st.worker == Worker::Inline {
            drop(st);
            let stamp = (self.stamp_of)();
            let answer = (self.census)(&key)?;
            let mut st = self.lock();
            st.stamp = Some(stamp.clone());
            st.answers.insert(key, (stamp, answer));
            return answer;
        }
        self.queue(&mut st, key);
        None
    }

    fn queue(&self, st: &mut State, key: Key) {
        if st.pending.insert(key.clone()) {
            st.queue.push_back(key);
            self.changed.notify_all();
        }
    }

    fn start(&'static self, st: &mut State) {
        if st.worker != Worker::None {
            return;
        }
        st.worker = match std::thread::Builder::new()
            .name("siege-census".into())
            .spawn(move || self.run())
        {
            Ok(_) => Worker::Running,
            Err(e) => {
                logging::info!(target: "map_select", "no Siege census thread, maps are told as they are asked about: {e}");
                Worker::Inline
            }
        };
    }

    /// Queue every map of `maps` not yet told, and drop the answers of
    /// maps no longer listed: a catalogue that did not change drops none.
    pub fn catalogue(&'static self, maps: impl IntoIterator<Item = (u32, String)>) {
        let maps: BTreeSet<(u32, String)> = maps.into_iter().collect();
        let mut st = self.lock();
        st.answers
            .retain(|(id, path, _), _| maps.contains(&(*id, path.clone())));
        self.start(&mut st);
        if st.worker == Worker::Inline {
            return;
        }
        for (id, path) in maps {
            let key = (id, path, None);
            if !st.answers.contains_key(&key) {
                self.queue(&mut st, key);
            }
        }
    }

    fn run(&self) {
        loop {
            let stamp = (self.stamp_of)();
            let mut st = self.lock();
            if st.stamp.as_ref() != Some(&stamp) {
                // The sandbox or the store moved: tell every answer again.
                st.stamp = Some(stamp.clone());
                let keys: Vec<Key> = st.answers.keys().cloned().collect();
                for key in keys {
                    self.queue(&mut st, key);
                }
            }
            let Some(key) = st.queue.pop_front() else {
                let _ = self.changed.wait_timeout(st, POLL);
                continue;
            };
            drop(st);
            let answer = (self.census)(&key);
            let mut st = self.lock();
            st.pending.remove(&key);
            if let Some(answer) = answer {
                st.answers.insert(key, (stamp, answer));
            }
            self.changed.notify_all();
        }
    }

    /// Wait until nothing is queued or being told, at most `limit`: for
    /// tests and tools.
    pub fn settle(&self, limit: Duration) -> bool {
        let end = std::time::Instant::now() + limit;
        let mut st = self.lock();
        loop {
            if st.pending.is_empty() || st.worker == Worker::Inline {
                return true;
            }
            let left = end.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            st = self
                .changed
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// The game's cache: [`super::siege_census`] over the installed sources,
/// stamped with the sandbox in force and the store's revisions.
static GAME: LazyLock<Mutex<Option<&'static Cache>>> = LazyLock::new(|| Mutex::new(None));

fn game_stamp() -> Stamp {
    Stamp {
        sandbox: crate::sandbox::active().get(),
        store: super::store_stamp(),
    }
}

/// The cache the game uses, made on first use.
pub fn game() -> &'static Cache {
    let mut g = GAME.lock().unwrap_or_else(|e| e.into_inner());
    *g.get_or_insert_with(|| {
        Box::leak(Box::new(Cache::new(
            Box::new(|(id, _, variant): &Key| {
                super::SOURCES.get()?;
                Some(super::siege_census(
                    *id,
                    variant.as_ref().map(|(file, _)| file.as_str()),
                ))
            }),
            Box::new(game_stamp),
            || crate::sandbox::active().get(),
        )))
    })
}

/// Use `census` for the game's cache from now on (tests).
#[cfg(test)]
pub fn use_census(census: Census) {
    let cache: &'static Cache =
        Box::leak(Box::new(Cache::new(census, Box::new(game_stamp), || {
            crate::sandbox::active().get()
        })));
    *GAME.lock().unwrap_or_else(|e| e.into_inner()) = Some(cache);
}
