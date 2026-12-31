//! Level images resolved off the game thread (docs/games/h1/asset-store.md,
//! "Resolved ahead").
//!
//! Resolving a level under a sandbox is the build (when the store has no
//! image), the image's open (its skeleton read and inflated) and the check
//! of its raw files. None of it runs on the thread that asks the backend for
//! a level, and none of it runs under the builds' lock when the builder
//! gives the work as a job ([`super::LevelBuilds::image_job`]).
//!
//! | Thread | Does |
//! |---|---|
//! | `vfs-level-ahead` (one per backend, at background QoS) | resolves, one at a time, the multiplayer levels of the backend's [`LevelPaths`] table and the levels a background reader asked for ([`Ahead::want`]), under the sandbox in force, and keeps each ready; again when the sandbox or the table changes |
//! | `vfs-level-open` (one per miss) | resolves the one level the game asked for that is not ready; the game waits for that level only |
//! | a background reader ([`super::background_reader`]: the Siege census, the bots' nav) | takes a ready level or nothing: it never waits for a resolve (the census asks for the level instead, [`Ahead::want`]) |
//! | the game | takes a ready level (a reader over its skeleton) or waits; never builds, opens or checks |
//!
//! Where no thread can be started (the browser's wasm32 module) the caller
//! resolves the level itself, as it is asked for.
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use tags::repo::StoreFile;

use super::{ActiveSandbox, LevelPaths, SharedBuilds};
use crate::store_map::open_image;

/// Skeleton bytes kept ready past any open handle. A multiplayer level's
/// skeleton is 7 to 25 MB, so ten to thirty levels of one sandbox fit; a
/// table level past it opens again at its next use (no build: the worker
/// built it). A TV or a phone ends a game at about 2 GB, so there it is the
/// level in play and the one picked next.
pub(super) const READY_BYTES: u64 = if cfg!(any(target_os = "tvos", target_os = "ios")) { 32 << 20 } else { 256 << 20 };

/// Levels a background reader asked for that are kept past
/// [`READY_BYTES`] until it reads them: the oldest goes first.
const SPARE: usize = 2;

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

/// The image of `level` under `sandbox`, built when the store has none:
/// as a job run without the builds' lock when the builder gives one, so
/// the game thread's identity checks (`LevelBuilds::id`, from `opened` and
/// `map_changed`) never wait behind a build, a store look-up or a check.
fn image_of(
    builds: &SharedBuilds,
    level: &str,
    sandbox: &str,
) -> std::result::Result<Option<crate::store_map::LevelImage>, String> {
    if let Some(job) = builds.with(|b| b.image_job(level, sandbox))? {
        return job();
    }
    if let Some(job) = builds.build_job(level, sandbox)? {
        job()?;
    }
    let start = Instant::now();
    let img = builds.with(|b| b.image(level, sandbox));
    let held = start.elapsed();
    if held > Duration::from_millis(50) {
        eprintln!(
            "level maps: maps\\{level}.map under sandbox {sandbox}: the builds' lock was held {} ms for its image (the builder gives no image job)",
            held.as_millis()
        );
    }
    img
}

/// Builds, opens and checks `level` under `sandbox`.
fn resolve(builds: &SharedBuilds, raw: PathBuf, level: &str, sandbox: &str) -> Resolved {
    let failed = |why: String, id: Option<String>| Resolved {
        sandbox: sandbox.to_owned(),
        id,
        outcome: Outcome::Failed(why),
    };
    let start = Instant::now();
    let img = match image_of(builds, level, sandbox) {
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
                "level maps: maps\\{level}.map under sandbox {sandbox} from its image {} ({} bytes: {} in the image, {} extents; {} ms on {})",
                img.id,
                f.len(),
                f.skeleton_bytes(),
                f.extent_count(),
                start.elapsed().as_millis(),
                std::thread::current().name().unwrap_or("an unnamed thread"),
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

#[derive(Default, PartialEq, Eq)]
enum Worker {
    #[default]
    None,
    Running,
    /// Threads cannot be started here: callers resolve themselves.
    Inline,
}

#[derive(Default)]
struct State {
    /// The sandbox and the table generation the queue was last filled for.
    filled: Option<(String, u64)>,
    /// The table's levels: kept ready.
    table: HashSet<String>,
    /// Levels a background reader asked for under `filled`'s sandbox and
    /// has not been given yet: kept, past the budget in `spare`.
    asked: HashSet<String>,
    /// Levels the worker has still to resolve under `filled`'s sandbox,
    /// asked ones first.
    queue: VecDeque<String>,
    /// (level, sandbox) pairs some thread is resolving now.
    working: HashSet<(String, String)>,
    /// By level: each under the sandbox it holds.
    ready: HashMap<String, Arc<Resolved>>,
    /// Skeleton bytes in `ready`.
    bytes: u64,
    /// Asked levels past [`READY_BYTES`], oldest first, at most [`SPARE`].
    spare: VecDeque<(String, Arc<Resolved>)>,
    worker: Worker,
    /// The worker thread, once it runs: raised while the pair it has in
    /// hand is one the player waits for ([`Ahead::want_now`]).
    worker_thread: Option<background::ThreadRef>,
    /// The pair the worker is resolving now.
    worker_pair: Option<(String, String)>,
    /// The worker's raise, ended as its resolve ends.
    raised: Option<background::Raised>,
    closed: bool,
}

impl State {
    fn found(&self, level: &str, sandbox: &str) -> Option<&Arc<Resolved>> {
        self.ready
            .get(level)
            .or_else(|| self.spare.iter().find(|(l, _)| l == level).map(|(_, r)| r))
            .filter(|r| r.sandbox == sandbox)
    }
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
    /// ready levels of another sandbox, or no longer in the table, go, and
    /// so do the asks (a reader asks again under the new sandbox).
    fn fill(&self, st: &mut State) {
        let generation = self.paths.as_ref().map_or(0, LevelPaths::generation);
        let now = (self.active.get(), generation);
        if st.filled.as_ref() == Some(&now) {
            return;
        }
        let levels = self.paths.as_ref().map(LevelPaths::levels).unwrap_or_default();
        st.table = levels.iter().cloned().collect();
        st.asked.clear();
        let (sandbox, table) = (&now.0, &st.table);
        let mut freed = 0;
        st.ready.retain(|level, r| {
            let keep = r.sandbox == *sandbox && table.contains(level);
            if !keep {
                freed += r.bytes();
            }
            keep
        });
        st.bytes -= freed;
        st.spare.clear();
        st.queue = levels
            .into_iter()
            .filter(|l| !st.ready.contains_key(l))
            .collect();
        st.filled = Some(now);
        self.changed.notify_all();
    }

    /// Keep `r` when its level is the table's or was asked for, under the
    /// sandbox the queue was filled for: ready while it fits
    /// [`READY_BYTES`], else (an asked level) spare.
    fn offer(&self, st: &mut State, level: &str, r: &Arc<Resolved>) {
        let current = st.filled.as_ref().is_some_and(|(s, _)| *s == r.sandbox);
        let asked = st.asked.remove(level);
        if !current || !(asked || st.table.contains(level)) {
            return;
        }
        let old = st.ready.get(level).map_or(0, |o| o.bytes());
        if st.bytes - old + r.bytes() <= READY_BYTES {
            st.bytes = st.bytes - old + r.bytes();
            st.ready.insert(level.to_owned(), Arc::clone(r));
            return;
        }
        if asked {
            st.spare.retain(|(l, _)| l != level);
            if st.spare.len() == SPARE {
                st.spare.pop_front();
            }
            st.spare.push_back((level.to_owned(), Arc::clone(r)));
        }
    }

    /// The worker: the next queued level not ready nor in work, resolved
    /// and kept; idle, it looks again every [`POLL`] or when woken.
    fn run(self: Arc<Self>) {
        let mut st = self.lock();
        st.worker_thread = Some(background::current_thread());
        loop {
            if st.closed {
                return;
            }
            self.fill(&mut st);
            let sandbox = st.filled.as_ref().map(|(s, _)| s.clone());
            let next = sandbox.and_then(|sandbox| {
                while let Some(level) = st.queue.pop_front() {
                    let pair = (level, sandbox.clone());
                    if st.found(&pair.0, &sandbox).is_none() && !st.working.contains(&pair) {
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
            st.worker_pair = Some(pair.clone());
            drop(st);
            let r = Arc::new(resolve(&self.builds, self.raw.clone(), &pair.0, &pair.1));
            st = self.lock();
            st.worker_pair = None;
            // Ended before the thread can exit (`closed`).
            st.raised = None;
            st.working.remove(&pair);
            self.offer(&mut st, &pair.0, &r);
            self.changed.notify_all();
        }
    }

    /// Start the worker once; where no thread starts, callers resolve.
    fn start(self: &Arc<Self>, st: &mut State) {
        if st.worker != Worker::None {
            return;
        }
        let worker = Arc::clone(self);
        st.worker = match std::thread::Builder::new()
            .name("vfs-level-ahead".into())
            .spawn(move || {
                // Nobody waits on this thread's work this frame.
                background::lower_current();
                worker.run()
            }) {
            Ok(_) => Worker::Running,
            Err(e) => {
                eprintln!("level maps: no worker thread, levels resolve as they open: {e}");
                Worker::Inline
            }
        };
    }
}

/// The levels of one backend, resolved off the caller's thread.
pub(super) struct Ahead {
    shared: Arc<Shared>,
}

impl Ahead {
    /// Over `paths`, a worker keeps every level it names ready under the
    /// sandbox in force; with none, the worker starts at the first
    /// [`Ahead::want`], and levels resolve as they are asked for.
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
            shared.start(&mut shared.lock());
        }
        Self { shared }
    }

    /// `level` under `sandbox`: ready, or, when `wait`, resolved on a
    /// thread of its own while the caller waits for that level only.
    /// Not `wait` (a background reader): `None` when it is not ready.
    pub fn get(&self, level: &str, sandbox: &str, wait: bool) -> Option<Arc<Resolved>> {
        let s = &self.shared;
        let pair = (level.to_owned(), sandbox.to_owned());
        let mut st = s.lock();
        s.fill(&mut st);
        loop {
            if let Some(r) = st.found(level, sandbox) {
                return Some(Arc::clone(r));
            }
            let inline = st.worker == Worker::Inline;
            if !wait && !inline {
                return None;
            }
            if inline || !st.working.contains(&pair) {
                break;
            }
            // The worker has this level in hand: wait for it rather than
            // resolve it twice. Not kept (past the budget): resolved here.
            st = s.changed.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        st.working.insert(pair.clone());
        let inline = st.worker == Worker::Inline;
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
        Some(r)
    }

    /// Whether `level` is ready under `sandbox`: a [`Ahead::get`] gives it
    /// without waiting. Where no thread starts every level is (it resolves
    /// on the caller's thread: there is no other).
    pub fn is_ready(&self, level: &str, sandbox: &str) -> bool {
        let s = &self.shared;
        let mut st = s.lock();
        s.fill(&mut st);
        st.worker == Worker::Inline || st.found(level, sandbox).is_some()
    }

    /// A background reader asks for `level` under the sandbox in force:
    /// the worker resolves it next and keeps it until it is read. Asked
    /// for the levels a multiplayer list names (the Siege census), the
    /// level the copy machine is about to open and the Forge hologram
    /// material's donor (`game_core::map_copy::source_waits`,
    /// `game_core::native_map::open_ready`): the worker resolves no other
    /// campaign level.
    pub fn want(&self, level: &str) {
        let s = &self.shared;
        let mut st = s.lock();
        s.fill(&mut st);
        let Some((sandbox, _)) = st.filled.clone() else { return };
        if st.found(level, &sandbox).is_some() {
            return;
        }
        s.start(&mut st);
        st.asked.insert(level.to_owned());
        if st.working.contains(&(level.to_owned(), sandbox)) {
            return;
        }
        st.queue.retain(|l| l != level);
        st.queue.push_front(level.to_owned());
        s.changed.notify_all();
    }

    /// [`Ahead::want`] for a level the player waits for (the loading
    /// screen's copy, [`super::as_urgent`]): resolved now on a thread of
    /// its own at a load's priority, not queued behind the worker's
    /// background work, and kept until it is read. When the worker already
    /// has it in hand, the worker is raised to that priority until its
    /// resolve ends; another thread's resolve already runs at it.
    pub fn want_now(&self, level: &str) {
        let s = &self.shared;
        let mut st = s.lock();
        s.fill(&mut st);
        let Some((sandbox, _)) = st.filled.clone() else { return };
        if st.found(level, &sandbox).is_some() {
            return;
        }
        st.asked.insert(level.to_owned());
        let pair = (level.to_owned(), sandbox);
        if st.working.contains(&pair) {
            if st.worker_pair.as_ref() == Some(&pair)
                && st.raised.is_none()
                && let Some(thread) = st.worker_thread
            {
                st.raised = Some(background::raise_to_load(thread));
            }
            return;
        }
        if st.worker == Worker::Inline {
            // The caller resolves it at its open.
            return;
        }
        st.queue.retain(|l| l != level);
        st.working.insert(pair.clone());
        drop(st);
        let shared = Arc::clone(s);
        let mine = pair.clone();
        let spawned = std::thread::Builder::new()
            .name("vfs-level-open".into())
            .spawn(move || {
                background::load_current();
                // A panic still ends the job, or the level stays "in hand"
                // and its holder never sees it ready.
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    resolve(&shared.builds, shared.raw.clone(), &mine.0, &mine.1)
                }))
                .unwrap_or_else(|_| Resolved {
                    sandbox: mine.1.clone(),
                    id: None,
                    outcome: Outcome::Failed("its build stopped with a panic".into()),
                });
                let r = Arc::new(r);
                let mut st = shared.lock();
                st.working.remove(&mine);
                shared.offer(&mut st, &mine.0, &r);
                shared.changed.notify_all();
            });
        if let Err(e) = spawned {
            eprintln!("level maps: no thread to resolve {level} on now, it waits its turn: {e}");
            s.lock().working.remove(&pair);
            self.want(level);
        }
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
                s.lock().worker = Worker::Inline;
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
        st.spare.retain(|(l, r)| l != level || current(r));
        if st.ready.get(level).is_none_or(current) {
            return;
        }
        if let Some(r) = st.ready.remove(level) {
            st.bytes -= r.bytes();
        }
        if st.table.contains(level) && !st.queue.iter().any(|l| l == level) {
            st.queue.push_back(level.to_owned());
            s.changed.notify_all();
        }
    }

    /// Levels kept ready now.
    pub fn ready(&self) -> usize {
        let st = self.shared.lock();
        st.ready.len() + st.spare.len()
    }

    /// Wait until the worker has every queued level ready or in hand for the
    /// sandbox in force, at most `limit`: for tests and tools.
    pub fn settle(&self, limit: Duration) -> bool {
        let s = &self.shared;
        let end = Instant::now() + limit;
        let mut st = s.lock();
        loop {
            s.fill(&mut st);
            if st.worker != Worker::Running || (st.queue.is_empty() && st.working.is_empty()) {
                return true;
            }
            let left = end.saturating_duration_since(Instant::now());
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
