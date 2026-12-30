//! Imported levels that convert after boot (docs/games/h3/import.md,
//! "After boot"). The import before `h2 play`, `run` and `serve` boot
//! leaves the stale Halo 3 campaign levels for later; the start puts them
//! here ([`Imports::start`]) and a worker in `h2` converts them one at a
//! time in a child process (`crates/apps/cli/src/import_later.rs`).
//!
//! | State | The level |
//! |---|---|
//! | [`State::Waiting`] | stale, queued; not loadable |
//! | [`State::Converting`] | its child is converting it; not loadable |
//! | [`State::Done`] | converted and stamped; loads as any other level |
//! | [`State::Kept`] | its conversion failed, with why, and the store still has its earlier import: loads as it did before |
//! | [`State::Failed`] | its conversion failed or never ran; not loadable, with why |
//!
//! A level that is not done or kept is never served: opening its map waits for
//! it ([`Imports::wait_for`], called by `boot::store_status`'s level
//! builds), putting it first in the queue, and a failed one is refused
//! with its reason. `store.imports` on the agent reads [`Imports::levels`].
//! One process holds the queue: the game's own, beside the worker.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;

/// Where a queued level stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "why", rename_all = "snake_case")]
pub enum State {
    Waiting,
    Converting,
    Done,
    Kept(String),
    Failed(String),
}

impl State {
    /// Whether the level still has to be converted or is being converted.
    pub fn pending(&self) -> bool {
        matches!(self, State::Waiting | State::Converting)
    }

    /// Whether the level loads as it stands in the store.
    pub fn loads(&self) -> bool {
        matches!(self, State::Done | State::Kept(_))
    }
}

/// A level of the queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Level {
    /// The game's store folder (`halo3`).
    pub game: String,
    /// The level's stem (`010_jungle`).
    pub level: String,
    #[serde(flatten)]
    pub state: State,
    /// Something is waiting to load it: it goes before the others.
    pub wanted: bool,
    /// The last line its conversion printed.
    pub line: Option<String>,
}

#[derive(Default)]
struct Queue {
    levels: Vec<Level>,
    /// The process id of the child converting now.
    child: Option<u32>,
}

/// What runs when a wait wants the level being converted: the worker
/// lifts the child's low priority (`import_later::promote`).
pub type OnWanted = Box<dyn Fn(u32) + Send + Sync>;

/// The queue: one per process ([`imports`]); tests make their own.
pub struct Imports {
    queue: Mutex<Queue>,
    changed: Condvar,
    on_wanted: Mutex<Option<OnWanted>>,
}

static IMPORTS: Imports = Imports::new();

/// The process's queue.
pub fn imports() -> &'static Imports {
    &IMPORTS
}

/// How often [`Imports::wait_for`] calls its `tick`.
pub const TICK: Duration = Duration::from_secs(10);

/// The queued stem of the map `name` the game opens, of game `game`: the
/// map name (`halo3_010_jungle`), the qualified name (`halo3/010_jungle`)
/// or the bare stem.
fn stem_of<'a>(game: &str, name: &'a str) -> &'a str {
    let name = name.strip_suffix(".map").unwrap_or(name);
    name.get(game.len()..)
        .filter(|_| name.get(..game.len()).is_some_and(|g| g.eq_ignore_ascii_case(game)))
        .and_then(|rest| rest.strip_prefix('_').or_else(|| rest.strip_prefix('/')))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(name)
}

impl Imports {
    pub const fn new() -> Self {
        Imports {
            queue: Mutex::new(Queue { levels: Vec::new(), child: None }),
            changed: Condvar::new(),
            on_wanted: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queue `levels` of `game`, in the order given, each waiting. A level
    /// queued already is left as it stands.
    pub fn start(&self, game: &str, levels: &[String]) {
        let mut q = self.lock();
        for l in levels {
            let level = l.to_ascii_lowercase();
            if q.levels.iter().any(|x| x.game == game && x.level == level) {
                continue;
            }
            q.levels.push(Level { game: game.to_owned(), level, state: State::Waiting, wanted: false, line: None });
        }
        drop(q);
        self.changed.notify_all();
    }

    /// The worker's hook for a wait that wants the level being converted.
    pub fn on_wanted(&self, f: OnWanted) {
        *self.on_wanted.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    /// The next level to convert, marked converting: a wanted one first,
    /// else the first waiting. `None` when none waits.
    pub fn next(&self) -> Option<(String, String)> {
        let mut q = self.lock();
        let at = q.levels.iter().position(|l| l.state == State::Waiting && l.wanted)
            .or_else(|| q.levels.iter().position(|l| l.state == State::Waiting))?;
        let l = &mut q.levels[at];
        l.state = State::Converting;
        let out = (l.game.clone(), l.level.clone());
        drop(q);
        self.changed.notify_all();
        Some(out)
    }

    /// Whether a wait wants `level` of `game` (the worker runs its child at
    /// full priority then).
    pub fn wanted(&self, game: &str, level: &str) -> bool {
        self.lock().levels.iter().any(|l| l.game == game && l.level == level && l.wanted)
    }

    /// The child converting now (`None`: between levels).
    pub fn set_child(&self, pid: Option<u32>) {
        self.lock().child = pid;
    }

    /// A line the conversion of `level` printed.
    pub fn line(&self, game: &str, level: &str, line: &str) {
        let mut q = self.lock();
        if let Some(l) = q.levels.iter_mut().find(|l| l.game == game && l.level == level) {
            l.line = Some(line.to_owned());
        }
    }

    /// The conversion of `level` ended: done, or failed with why.
    pub fn finished(&self, game: &str, level: &str, result: Result<(), String>) {
        self.ended(game, level, match result {
            Ok(()) => State::Done,
            Err(why) => State::Failed(why),
        });
    }

    /// The conversion of `level` failed (`why`) and left the level's
    /// earlier import in the store: it loads as it did before.
    pub fn kept(&self, game: &str, level: &str, why: String) {
        self.ended(game, level, State::Kept(why));
    }

    fn ended(&self, game: &str, level: &str, state: State) {
        let mut q = self.lock();
        if let Some(l) = q.levels.iter_mut().find(|l| l.game == game && l.level == level) {
            l.state = state;
        }
        drop(q);
        self.changed.notify_all();
    }

    /// The worker stopped (`why`): every level it had not converted fails
    /// with that reason, so no wait for one is left hanging.
    pub fn abandon(&self, why: &str) {
        let mut q = self.lock();
        q.child = None;
        for l in q.levels.iter_mut().filter(|l| l.state.pending()) {
            l.state = State::Failed(why.to_owned());
        }
        drop(q);
        self.changed.notify_all();
    }

    /// Every queued level, in queue order.
    pub fn levels(&self) -> Vec<Level> {
        self.lock().levels.clone()
    }

    /// The queued level of game `game` the map `name` opens, while it is
    /// not loadable: `None` for any other map and for a level converted or
    /// kept.
    pub fn not_done(&self, game: &str, name: &str) -> Option<Level> {
        let stem = stem_of(game, name);
        self.lock().levels.iter()
            .find(|l| l.game == game && l.level.eq_ignore_ascii_case(stem) && !l.state.loads())
            .cloned()
    }

    /// Wait until the level `name` of `game` is converted, putting it first
    /// in the queue: `Ok` at once for a map that is not queued, done or kept,
    /// `Err` with why when its conversion failed. `tick` is called every
    /// [`TICK`] with the time waited and the level as it stands, for the
    /// line the player sees.
    pub fn wait_for(&self, game: &str, name: &str, tick: &mut dyn FnMut(Duration, &Level)) -> Result<(), String> {
        let stem = stem_of(game, name).to_ascii_lowercase();
        let started = timeline::host_clock::Instant::now();
        let mut q = self.lock();
        let find = |q: &Queue| q.levels.iter().position(|l| l.game == game && l.level == stem);
        let Some(at) = find(&q) else { return Ok(()) };
        if q.levels[at].state.pending() && !q.levels[at].wanted {
            q.levels[at].wanted = true;
            let promote = (q.levels[at].state == State::Converting).then_some(q.child).flatten();
            drop(q);
            self.changed.notify_all();
            if let (Some(pid), Some(f)) = (promote, &*self.on_wanted.lock().unwrap_or_else(|e| e.into_inner())) {
                f(pid);
            }
            q = self.lock();
        }
        loop {
            let Some(at) = find(&q) else { return Ok(()) };
            match &q.levels[at].state {
                State::Done | State::Kept(_) => return Ok(()),
                State::Failed(why) => return Err(format!("{game} level {stem} did not convert: {why}")),
                State::Waiting | State::Converting => {}
            }
            let (guard, timeout) = self.changed.wait_timeout(q, TICK).unwrap_or_else(|e| e.into_inner());
            q = guard;
            if timeout.timed_out() {
                if let Some(at) = find(&q) {
                    let level = q.levels[at].clone();
                    drop(q);
                    tick(started.elapsed(), &level);
                    q = self.lock();
                }
            }
        }
    }
}

impl Default for Imports {
    fn default() -> Self {
        Self::new()
    }
}

/// The corner notice's text while levels convert after boot: the level a
/// load waits for, else how many convert in the background; `None` when
/// none is left.
pub fn notice_text(levels: &[Level]) -> Option<String> {
    let pending: Vec<&Level> = levels.iter().filter(|l| l.state.pending()).collect();
    if let Some(w) = pending.iter().find(|l| l.wanted) {
        return Some(format!("Converting {} level {} before it loads; this takes a few minutes", game_label(&w.game), w.level));
    }
    let first = pending.first()?;
    Some(match pending.len() {
        1 => format!("Converting {} level {} in the background", game_label(&first.game), first.level),
        n => format!("Converting {n} {} campaign levels in the background", game_label(&first.game)),
    })
}

fn game_label(game: &str) -> &str {
    match game {
        "halo3" => "Halo 3",
        "halo1" => "Halo 1",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn names(levels: &[&str]) -> Vec<String> {
        levels.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_map_name_finds_its_queued_stem() {
        assert_eq!(stem_of("halo3", "halo3_010_jungle"), "010_jungle");
        assert_eq!(stem_of("halo3", "HALO3_010_jungle.map"), "010_jungle");
        assert_eq!(stem_of("halo3", "halo3/020_base"), "020_base");
        assert_eq!(stem_of("halo3", "030_outskirts"), "030_outskirts");
        assert_eq!(stem_of("halo3", "halo3_"), "halo3_");
        assert_eq!(stem_of("halo3", "halo1_a30"), "halo1_a30");
    }

    #[test]
    fn the_queue_runs_in_order_and_a_wanted_level_first() {
        let q = Imports::new();
        q.start("halo3", &names(&["010_jungle", "020_base", "030_outskirts"]));
        q.start("halo3", &names(&["010_jungle"]));
        assert_eq!(q.levels().len(), 3, "queued once");
        assert_eq!(q.next(), Some(("halo3".into(), "010_jungle".into())));
        assert!(q.not_done("halo3", "halo3_010_jungle").is_some_and(|l| l.state == State::Converting));
        // A load wants the last one: it goes next.
        q.lock().levels[2].wanted = true;
        q.finished("halo3", "010_jungle", Ok(()));
        assert_eq!(q.next(), Some(("halo3".into(), "030_outskirts".into())));
        assert!(q.not_done("halo3", "halo3_010_jungle").is_none(), "done levels load");
        assert!(q.not_done("halo3", "halo3_guardian").is_none(), "unqueued maps load");
        q.finished("halo3", "030_outskirts", Err("invented".into()));
        assert_eq!(q.next(), Some(("halo3".into(), "020_base".into())));
        assert_eq!(q.next(), None);
        let failed = q.not_done("halo3", "030_outskirts").unwrap();
        assert_eq!(failed.state, State::Failed("invented".into()));
    }

    #[test]
    fn a_wait_returns_when_the_level_is_converted_and_says_why_when_it_failed() {
        let q = Arc::new(Imports::new());
        q.start("halo3", &names(&["010_jungle", "020_base"]));
        // Not queued, or done: no wait.
        assert_eq!(q.wait_for("halo3", "halo3_guardian", &mut |_, _| {}), Ok(()));
        let promoted = Arc::new(Mutex::new(Vec::new()));
        let p = Arc::clone(&promoted);
        q.on_wanted(Box::new(move |pid| p.lock().unwrap().push(pid)));
        assert_eq!(q.next().unwrap().1, "010_jungle");
        q.set_child(Some(42));
        let worker = {
            let q = Arc::clone(&q);
            std::thread::spawn(move || {
                while !q.wanted("halo3", "010_jungle") {
                    std::thread::sleep(Duration::from_millis(5));
                }
                q.line("halo3", "010_jungle", "halo3: 010_jungle: lightmaps");
                q.finished("halo3", "010_jungle", Ok(()));
            })
        };
        assert_eq!(q.wait_for("halo3", "halo3_010_jungle", &mut |_, _| {}), Ok(()));
        worker.join().unwrap();
        assert_eq!(*promoted.lock().unwrap(), [42], "the child converting it is promoted");
        assert_eq!(q.levels()[0].line.as_deref(), Some("halo3: 010_jungle: lightmaps"));
        // The worker stops: what it had not converted fails, and a wait
        // for it says why at once.
        q.abandon("the worker stopped");
        let e = q.wait_for("halo3", "020_base", &mut |_, _| {}).unwrap_err();
        assert!(e.contains("020_base") && e.contains("the worker stopped"), "{e}");
        assert_eq!(q.levels()[0].state, State::Done, "a done level stays done");
    }

    #[test]
    fn a_level_whose_conversion_failed_loads_when_its_earlier_import_is_kept() {
        let q = Imports::new();
        q.start("halo3", &names(&["010_jungle"]));
        q.next().unwrap();
        q.kept("halo3", "010_jungle", "cluster 7".into());
        assert!(q.not_done("halo3", "halo3_010_jungle").is_none(), "it loads");
        assert_eq!(q.wait_for("halo3", "halo3_010_jungle", &mut |_, _| {}), Ok(()));
        assert_eq!(notice_text(&q.levels()), None);
        // The worker's end does not turn it into a failure.
        q.abandon("the later conversion stopped");
        let v = serde_json::to_value(&q.levels()[0]).unwrap();
        assert_eq!((v["state"].as_str(), v["why"].as_str()), (Some("kept"), Some("cluster 7")));
    }

    #[test]
    fn the_notice_names_the_wanted_level_else_counts() {
        let level = |name: &str, state: State, wanted: bool| Level {
            game: "halo3".into(),
            level: name.into(),
            state,
            wanted,
            line: None,
        };
        assert_eq!(notice_text(&[]), None);
        let mut v = vec![level("010_jungle", State::Converting, false), level("020_base", State::Waiting, false)];
        assert_eq!(notice_text(&v).unwrap(), "Converting 2 Halo 3 campaign levels in the background");
        v[1].wanted = true;
        assert!(notice_text(&v).unwrap().contains("020_base before it loads"));
        v[0].state = State::Done;
        v[1].state = State::Failed("x".into());
        assert_eq!(notice_text(&v), None);
        v.push(level("030_outskirts", State::Waiting, false));
        assert_eq!(notice_text(&v).unwrap(), "Converting Halo 3 level 030_outskirts in the background");
    }

    #[test]
    fn the_agent_reads_each_level_with_its_state() {
        let l = Level { game: "halo3".into(), level: "010_jungle".into(), state: State::Failed("no disc".into()), wanted: true, line: None };
        let v = serde_json::to_value(&l).unwrap();
        assert_eq!(v["state"], "failed");
        assert_eq!(v["why"], "no disc");
        assert_eq!(v["level"], "010_jungle");
        let w = serde_json::to_value(Level { state: State::Waiting, ..l }).unwrap();
        assert_eq!(w["state"], "waiting");
        assert!(w.get("why").is_none());
    }
}
