//! Which maps have Siege's objectives, told off the game thread
//! (docs/extensions/game/map-select.md, "Siege, told off the game thread").
//!
//! Telling needs a census of the map: the map file read through the VFS
//! and parsed (`Sources::census`). Select Map's constructor runs on the
//! game thread and asks about every map, so it only reads answers told
//! before ([`known`]); a map not told yet is queued for the `siege-census`
//! worker and reads as "not Siege" for that open. The next open has it.
//!
//! A queued map is told only once it reads without waiting ([`Ready`]):
//! a store level not ready under the sandbox in force is asked for (the
//! VFS level worker builds, opens and checks it, docs/games/h1/asset-store.md
//! "Resolved ahead") and stays queued, never waited on. The worker is a
//! background reader of the VFS (`vfs::level_map::background_reader`): it
//! holds the VFS lock only for reads that do not wait.
//!
//! An answer is kept per (list id, path, saved variant) under the
//! [`Stamp`] it was told under: the sandbox in force and the store's
//! revisions. A census that could not tell (`None`) is kept the same way.
//! A changed stamp tells every kept answer again; a changed catalogue
//! drops the answers of the maps it no longer lists ([`catalogue`]).
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard};
use std::time::Duration;
use timeline::host_clock::Instant;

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
/// Whether a key's map reads now without waiting on a level resolve;
/// when it does not, the map is asked for (`vfs::Vfs::prepare`). Never
/// waits itself: a VFS held by another thread is "not now".
pub type Ready = Box<dyn Fn(&Key) -> bool + Send + Sync>;

/// How often an idle worker reads the stamp again.
const POLL: Duration = Duration::from_secs(1);
/// How often the worker looks again at a queued map that is not ready.
const NOT_READY: Duration = Duration::from_millis(250);
/// How long one map that is not ready holds the head of the queue before
/// the next is asked for (a level waiting on its conversion).
const HEAD: Duration = Duration::from_secs(20);

#[derive(Default)]
struct State {
    /// The stamp as the worker last read it.
    stamp: Option<Stamp>,
    answers: BTreeMap<Key, (Stamp, Option<bool>)>,
    /// Keys to tell, each once its map is ready, in order.
    queue: VecDeque<Key>,
    /// Keys queued or being told.
    pending: BTreeSet<Key>,
    /// Since when the head of `queue` has not been ready.
    head_since: Option<Instant>,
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
    ready: Ready,
    /// The sandbox in force, cheap to read on any thread.
    sandbox: Box<dyn Fn() -> String + Send + Sync>,
    state: Mutex<State>,
    changed: Condvar,
}

impl Cache {
    pub fn new(
        census: Census,
        stamp_of: StampOf,
        ready: Ready,
        sandbox: impl Fn() -> String + Send + Sync + 'static,
    ) -> Self {
        Cache {
            census,
            stamp_of,
            ready,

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
            .spawn(move || {
                // Nobody waits on a census this frame; and no VFS call on
                // this thread waits for a level to resolve.
                background::lower_current();
                vfs::level_map::background_reader();
                self.run()
            })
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

    /// The worker: the head of the queue, told once its map is ready; a
    /// map that is not ready was asked for by the probe and keeps the head
    /// (at most [`HEAD`]), looked at again every [`NOT_READY`].
    fn run(&self) {
        let mut read: Option<(Instant, Stamp)> = None;
        loop {
            let stamp = match &read {
                Some((at, stamp)) if at.elapsed() < POLL => stamp.clone(),
                _ => {
                    let stamp = (self.stamp_of)();
                    read = Some((Instant::now(), stamp.clone()));
                    stamp
                }
            };
            let mut st = self.lock();
            if st.stamp.as_ref() != Some(&stamp) {
                // The sandbox or the store moved: tell every answer again.
                st.stamp = Some(stamp.clone());
                let keys: Vec<Key> = st.answers.keys().cloned().collect();
                for key in keys {
                    self.queue(&mut st, key);
                }
            }
            let Some(key) = st.queue.front().cloned() else {
                let _ = self.changed.wait_timeout(st, POLL);
                continue;
            };
            drop(st);
            if !(self.ready)(&key) {
                let mut st = self.lock();
                let since = *st.head_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= HEAD && st.queue.front() == Some(&key) {
                    // Still not ready: let the next map be asked for.
                    st.queue.pop_front();
                    st.queue.push_back(key);
                    st.head_since = None;
                }
                let _ = self.changed.wait_timeout(st, NOT_READY);
                continue;
            }
            let answer = (self.census)(&key);
            // A census that could not tell because its level went out of
            // ready between the probe and the read is not an answer.
            let unready = answer == Some(None) && !(self.ready)(&key);
            let mut st = self.lock();
            st.head_since = None;
            if st.queue.front() == Some(&key) {
                st.queue.pop_front();
            } else {
                st.queue.retain(|k| *k != key);
            }
            if unready {
                st.queue.push_front(key);
                continue;
            }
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
        let end = timeline::host_clock::Instant::now() + limit;
        let mut st = self.lock();
        loop {
            if st.pending.is_empty() || st.worker == Worker::Inline {
                return true;
            }
            let left = end.saturating_duration_since(timeline::host_clock::Instant::now());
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

/// Whether the map reads without waiting (`Sources::ready`); with no
/// sources there is nothing to read and the census says so.
fn game_ready((id, _, _): &Key) -> bool {
    super::SOURCES.get().is_none_or(|s| s.ready(*id))
}

/// The cache the game uses, made on first use.
pub fn game() -> &'static Cache {
    let mut g = GAME.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(|| {
        Box::leak(Box::new(Cache::new(
            Box::new(|(id, _, variant): &Key| {
                super::SOURCES.get()?;
                Some(super::siege_census(
                    *id,
                    variant.as_ref().map(|(file, _)| file.as_str()),
                ))
            }),
            Box::new(game_stamp),
            Box::new(game_ready),
            || crate::sandbox::active().get(),
        )))
    })
}

/// Use `census` for the game's cache from now on (tests).
#[cfg(test)]
pub fn use_census(census: Census) {
    use_census_when(census, Box::new(|_| true));
}

/// [`use_census`], each map told once `ready` says it reads (tests).
#[cfg(test)]
pub fn use_census_when(census: Census, ready: Ready) {
    let cache: &'static Cache = Box::leak(Box::new(Cache::new(
        census,
        Box::new(game_stamp),
        ready,
        || crate::sandbox::active().get(),
    )));
    *GAME.lock().unwrap_or_else(|e| e.into_inner()) = Some(cache);
}

