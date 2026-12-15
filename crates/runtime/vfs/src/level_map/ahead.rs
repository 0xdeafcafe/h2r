//! Level images resolved off the game thread (docs/games/h1/asset-store.md,
//! "Resolved ahead").
//!
//! Resolving a level under a sandbox is the build (when the store has no
//! image), the image's open (its skeleton read and inflated) and the check
//! of its raw files. None of it runs on the thread that asks the backend for
//! a level: often the game thread, through its file I/O and host hooks, or a
//! thread holding the VFS lock the game thread waits on (the map list's
//! census, `game_core::rules_gate::siege`).
//!
//! | Thread | Does |
//! |---|---|
//! | `vfs-level-ahead` (one per backend over [`LevelPaths`]) | resolves every level the table names under the sandbox in force, one at a time, and keeps each ready; again when the sandbox or the table changes |
//! | `vfs-level-open` (one per miss) | resolves the one level a caller asked for that is not ready; the caller waits for that level only |
//! | the caller | takes a ready level (a reader over its skeleton) or waits; never builds, opens or checks |
//!
//! Where no thread can be started (the browser's wasm32 module) the caller
//! resolves the level itself, as it is asked for.
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::Duration,
};

use tags::repo::StoreFile;

use super::{ActiveSandbox, LevelPaths, SharedBuilds};
use crate::store_map::open_image;

/// Skeleton bytes kept ready past any open handle. A multiplayer level's
/// skeleton is 7 to 20 MB, so every multiplayer level of one sandbox fits;
/// a level past it is opened again on its own thread at its next use (no
/// build: the worker built it).
pub(super) const READY_BYTES: u64 = 512 << 20;

/// How often an idle worker looks for a new sandbox or table without
/// being woken by a backend call.
const POLL: Duration = Duration::from_millis(500);

/// A level resolved under a sandbox.
pub(super) struct Resolved {
    pub sandbox: String,
    /// The image's `LevelId`, when it is one.
    pub id: Option<String>,
    pub outcome: Outcome,
}

pub(super) enum Outcome {
    /// The inner backend's file.
    Native,
    /// The image, opened and checked: each user takes a
    /// [`StoreFile::reader`] over its skeleton.
    Image(StoreFile),
    /// The image could not be built or read: why.
    Failed(String),
}

impl Resolved {
    fn bytes(&self) -> u64 {
        match &self.outcome {
            Outcome::Image(f) => f.skeleton_bytes(),
            _ => 0,
        }
    }
}

/// Builds, opens and checks `level` under `sandbox`: the build (when the
/// builder gives one) without the builds' lock, so a long build holds up
/// no other level's identity check.
fn resolve(builds: &SharedBuilds, raw: PathBuf, level: &str, sandbox: &str) -> Resolved {
    let failed = |why: String, id: Option<String>| Resolved {
        sandbox: sandbox.to_owned(),
        id,
        outcome: Outcome::Failed(why),
    };
    match builds.build_job(level, sandbox) {
        Ok(Some(job)) => {
            if let Err(why) = job() {
                return failed(why, None);
            }
        }
        Ok(None) => {}
        Err(why) => return failed(why, None),
    }
    let img = match builds.with(|b| b.image(level, sandbox)) {
        Ok(None) => {
            return Resolved {
                sandbox: sandbox.to_owned(),
                id: None,
                outcome: Outcome::Native,
            };
        }
        Ok(Some(img)) => img,
        Err(why) => return failed(why, None),
    };
    match open_image(level, &img, raw)
        .and_then(|f| f.check_raws().map(|()| f).map_err(|e| e.to_string()))
    {
        Ok(f) => {
            eprintln!(
                "level maps: maps\\{level}.map under sandbox {sandbox} from its image {} ({} bytes: {} in the image, {} extents)",
                img.id,
                f.len(),
                f.skeleton_bytes(),
                f.extent_count()
            );
            Resolved {
                sandbox: sandbox.to_owned(),
                id: Some(img.id),
                outcome: Outcome::Image(f),
            }
        }
        Err(e) => {
            let why = format!("its image {} does not read: {e}", img.id);
            failed(why, Some(img.id))
        }
    }
}

#[derive(Default)]
struct State {
    /// The sandbox and the table generation the queue was last filled for.
    filled: Option<(String, u64)>,
    /// The levels kept ready: the table's.
    wanted: HashSet<String>,
    /// Levels the worker has still to resolve under `filled`'s sandbox.
    queue: VecDeque<String>,
    /// (level, sandbox) pairs some thread is resolving now.
    working: HashSet<(String, String)>,
    /// By level: each under the sandbox it holds.
    ready: HashMap<String, Arc<Resolved>>,
    /// Skeleton bytes in `ready`.
    bytes: u64,
    /// Threads cannot be started here: callers resolve themselves.
    inline: bool,
    closed: bool,
}

struct Shared {
    builds: SharedBuilds,
    raw: PathBuf,
    active: ActiveSandbox,
    paths: Option<LevelPaths>,
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Refill the queue when the sandbox in force or the table moved:
    /// ready levels of another sandbox, or no longer in the table, go.
    fn fill(&self, st: &mut State) {
        let Some(paths) = &self.paths else { return };
        let now = (self.active.get(), paths.generation());
        if st.filled.as_ref() == Some(&now) {
            return;
        }
        let levels = paths.levels();
        st.wanted = levels.iter().cloned().collect();
        let (sandbox, wanted) = (&now.0, &st.wanted);
        let mut freed = 0;
        st.ready.retain(|level, r| {
            let keep = r.sandbox == *sandbox && wanted.contains(level);
            if !keep {
                freed += r.bytes();
            }
            keep
        });
        st.bytes -= freed;
        st.queue = levels
            .into_iter()
            .filter(|l| !st.ready.contains_key(l))
            .collect();
        st.filled = Some(now);
        self.changed.notify_all();
    }

    /// Keep `r` ready when its level is the table's under the sandbox the
    /// queue was filled for, and its skeleton fits [`READY_BYTES`].
    fn offer(&self, st: &mut State, level: &str, r: &Arc<Resolved>) {
        let current = st.filled.as_ref().is_some_and(|(s, _)| *s == r.sandbox);
        if !current || !st.wanted.contains(level) {
            return;
        }
        let old = st.ready.get(level).map_or(0, |o| o.bytes());
        if st.bytes - old + r.bytes() > READY_BYTES {
            return;
        }
        st.bytes = st.bytes - old + r.bytes();
        st.ready.insert(level.to_owned(), Arc::clone(r));
    }

    /// The worker: the next queued level not ready nor in work, resolved
    /// and kept; idle, it looks again every [`POLL`] or when woken.
    fn run(self: Arc<Self>) {
        let mut st = self.lock();
        loop {
            if st.closed {
                return;
            }
            self.fill(&mut st);
            let sandbox = st.filled.as_ref().map(|(s, _)| s.clone());
            let next = sandbox.and_then(|sandbox| {
                while let Some(level) = st.queue.pop_front() {
                    let pair = (level, sandbox.clone());
                    let ready = st.ready.get(&pair.0).is_some_and(|r| r.sandbox == sandbox);
                    if !ready && !st.working.contains(&pair) {
                        return Some(pair);
                    }
                }
                None
            });
            let Some(pair) = next else {
                st = self
                    .changed
                    .wait_timeout(st, POLL)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                continue;
            };
            st.working.insert(pair.clone());
            drop(st);
            let r = Arc::new(resolve(&self.builds, self.raw.clone(), &pair.0, &pair.1));
            st = self.lock();
            st.working.remove(&pair);
            self.offer(&mut st, &pair.0, &r);
            self.changed.notify_all();
        }
    }
}

/// The levels of one backend, resolved off the caller's thread.
pub(super) struct Ahead {
    shared: Arc<Shared>,
}

impl Ahead {
    /// Over `paths`, a worker keeps every level it names ready under the
    /// sandbox in force; with none, levels resolve as they are asked for.
    pub fn new(
        builds: SharedBuilds,
        raw: PathBuf,
        active: ActiveSandbox,
        paths: Option<LevelPaths>,
    ) -> Self {
        let ahead = paths.is_some();
        let shared = Arc::new(Shared {
            builds,
            raw,
            active,
            paths,
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        });
        if ahead {
            let worker = Arc::clone(&shared);
            if let Err(e) = std::thread::Builder::new()
                .name("vfs-level-ahead".into())
                .spawn(move || worker.run())
            {
                eprintln!("level maps: no worker thread, levels resolve as they open: {e}");
                shared.lock().inline = true;
            }
        }
        Self { shared }
    }

    /// `level` under `sandbox`: ready, or resolved on a thread of its own
    /// while the caller waits for that level only.
    pub fn get(&self, level: &str, sandbox: &str) -> Arc<Resolved> {
        let s = &self.shared;
        let pair = (level.to_owned(), sandbox.to_owned());
        let mut st = s.lock();
        s.fill(&mut st);
        loop {
            if let Some(r) = st.ready.get(level).filter(|r| r.sandbox == sandbox) {
                return Arc::clone(r);
            }
            if st.inline || !st.working.contains(&pair) {
                break;
            }
            // The worker has this level in hand: wait for it rather than
            // resolve it twice. Not kept (past the budget): resolved here.
            st = s.changed.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        st.working.insert(pair.clone());
        let inline = st.inline;
        drop(st);
        let r = Arc::new(if inline {
            resolve(&s.builds, s.raw.clone(), level, sandbox)
        } else {
            self.on_own_thread(level, sandbox)
        });
        let mut st = s.lock();
        st.working.remove(&pair);
        s.offer(&mut st, level, &r);
        s.changed.notify_all();
        r
    }

    fn on_own_thread(&self, level: &str, sandbox: &str) -> Resolved {
        let s = &self.shared;
        let (builds, raw) = (s.builds.clone(), s.raw.clone());
        let (l, sb) = (level.to_owned(), sandbox.to_owned());
        match std::thread::Builder::new()
            .name("vfs-level-open".into())
            .spawn(move || resolve(&builds, raw, &l, &sb))
        {
            Ok(t) => t.join().unwrap_or_else(|_| Resolved {
                sandbox: sandbox.to_owned(),
                id: None,
                outcome: Outcome::Failed("its build stopped with a panic".into()),
            }),
            Err(e) => {
                eprintln!("level maps: no thread to open {level} on, opening it here: {e}");
                s.lock().inline = true;
                resolve(&s.builds, s.raw.clone(), level, sandbox)
            }
        }
    }

    /// Drop `level`'s ready image unless it is (`sandbox`, `id`), what the
    /// level would be served under now (its identity moved under the same
    /// sandbox: the store changed); a table level is queued to be resolved
    /// again.
    pub fn forget_unless(&self, level: &str, sandbox: &str, id: Option<&str>) {
        let s = &self.shared;
        let mut st = s.lock();
        let current = |r: &Arc<Resolved>| r.sandbox == sandbox && r.id.as_deref() == id;
        if st.ready.get(level).is_none_or(current) {
            return;
        }
        if let Some(r) = st.ready.remove(level) {
            st.bytes -= r.bytes();
        }
        if st.wanted.contains(level) && !st.queue.iter().any(|l| l == level) {
            st.queue.push_back(level.to_owned());
            s.changed.notify_all();
        }
    }

    /// Levels kept ready now.
    pub fn ready(&self) -> usize {
        self.shared.lock().ready.len()
    }

    /// Wait until the worker has every table level ready or in hand for the
    /// sandbox in force, at most `limit`: for tests and tools.
    pub fn settle(&self, limit: Duration) -> bool {
        let s = &self.shared;
        let end = std::time::Instant::now() + limit;
        let mut st = s.lock();
        loop {
            s.fill(&mut st);
            if st.inline || (st.queue.is_empty() && st.working.is_empty()) {
                return true;
            }
            let left = end.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            st = s
                .changed
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.changed.notify_all();
    }
}
