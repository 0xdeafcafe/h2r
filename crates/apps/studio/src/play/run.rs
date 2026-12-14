//! The own game's runs: what each launch was, and the first failure kept
//! before any retry (docs/apps/studio/game-view.md, "Runs and the first
//! failure").
//!
//! ```text
//! launch ─> Run {id, host, pid, build, map, log, attempt}
//! exit   ─> Failure {run, why, tail, log}   kept if none is kept yet
//! retry  ─> a new Run; the first Failure stays
//! live, or another map ─> the kept Failure and the attempts are cleared
//! ```
//!
//! [`Record`] sits on `app.pairing.run`; `Play` writes it, `game.status`
//! (`world`) and the World's status screen read it.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{Value, json};

/// One launch of the own game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The launch's number in this Studio session (also the log's name).
    pub id: u64,
    /// The machine the game runs on.
    pub host: String,
    pub pid: Option<u32>,
    /// The `h2` that was started, and when it was built.
    pub build: String,
    pub map: String,
    pub log: Option<PathBuf>,
    /// The start's attempt: 1 for the first, counting each retry until
    /// the game is live or the map changes.
    pub attempt: u32,
}

impl Run {
    pub fn new(id: u64, map: &str, pid: Option<u32>, h2: &Path, log: &Path) -> Self {
        Self {
            id,
            host: host(),
            pid,
            build: build_of(h2),
            map: map.to_owned(),
            log: Some(log.to_path_buf()),
            attempt: 1,
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "host": self.host,
            "pid": self.pid,
            "build": self.build,
            "map": self.map,
            "log": self.log,
            "attempt": self.attempt,
        })
    }

    /// One line for the Log and the copied details.
    pub fn line(&self) -> String {
        let pid = self.pid.map(|p| format!(" pid {p}")).unwrap_or_default();
        format!("run {} on {}{pid}, {}, map {}, attempt {}", self.id, self.host, self.build, self.map, self.attempt)
    }
}

/// How a run first failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub run: Option<Run>,
    pub why: String,
    /// The log's last lines when it failed.
    pub tail: Vec<String>,
    pub log: Option<PathBuf>,
}

impl Failure {
    pub fn json(&self) -> Value {
        json!({
            "run": self.run.as_ref().map(Run::json),
            "why": self.why,
            "tail": self.tail,
            "log": self.log,
        })
    }
}

/// The runs of this Studio session.
#[derive(Clone, Debug, Default)]
pub struct Record {
    pub current: Option<Run>,
    /// The first failure since the game was last live or the map changed.
    pub first_failure: Option<Failure>,
    /// Starts since then.
    pub attempts: u32,
    /// The map whose World was stopped on purpose: it is not started again
    /// on its own until Retry or another map.
    pub stopped: Option<String>,
    /// Set by `game.debug.drop_link`, taken once a frame by `Play`.
    pub drop_link: bool,
}

impl Record {
    /// A launch begins: a new run. The kept failure is another map's when
    /// the map differs, and is dropped.
    pub fn begin(&mut self, mut run: Run) {
        if self.first_failure.as_ref().and_then(|f| f.run.as_ref()).is_some_and(|f| f.map != run.map) {
            self.first_failure = None;
            self.attempts = 0;
        }
        self.attempts += 1;
        run.attempt = self.attempts;
        self.stopped = None;
        self.current = Some(run);
    }

    /// The run ended badly. Only the first failure is kept; answers
    /// whether this one was.
    pub fn fail(&mut self, why: &str, tail: &[String], log: Option<&Path>) -> bool {
        if self.first_failure.is_some() {
            return false;
        }
        self.first_failure = Some(Failure {
            run: self.current.clone(),
            why: why.to_owned(),
            tail: tail.to_vec(),
            log: log.map(Path::to_path_buf),
        });
        true
    }

    /// The game is live: the failures before it are history.
    pub fn live(&mut self) {
        if self.first_failure.is_some() || self.attempts != 0 {
            self.first_failure = None;
            self.attempts = 0;
        }
    }

    /// The World was stopped on purpose on `map`.
    pub fn stop(&mut self, map: &str) {
        self.stopped = Some(map.to_owned());
    }

    /// Whether the World on `map` is stopped on purpose.
    pub fn is_stopped(&self, map: Option<&str>) -> bool {
        match (&self.stopped, map) {
            (Some(stopped), Some(map)) => stopped == map,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    /// Retry: the stop is over.
    pub fn resume(&mut self) {
        self.stopped = None;
    }

    pub fn json(&self) -> Value {
        json!({
            "run": self.current.as_ref().map(Run::json),
            "first_failure": self.first_failure.as_ref().map(Failure::json),
            "attempts": self.attempts,
            "stopped": self.stopped.is_some(),
        })
    }
}

/// This machine's name, read once.
fn host() -> String {
    static HOST: OnceLock<String> = OnceLock::new();
    HOST.get_or_init(|| {
        std::process::Command::new("hostname")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "local".to_owned())
    })
    .clone()
}

/// The `h2` at `path` and when it was built (its file's time).
fn build_of(path: &Path) -> String {
    let built = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| format!(", built at unix {}", d.as_secs()))
        .unwrap_or_default();
    format!("{}{built}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: u64, map: &str) -> Run {
        Run { id, host: "mac".into(), pid: Some(7), build: "h2".into(), map: map.into(), log: Some("/tmp/play-1.log".into()), attempt: 1 }
    }

    #[test]
    fn the_first_failure_survives_the_retry_that_fails_again() {
        let mut r = Record::default();
        r.begin(run(1, "ascension"));
        assert!(r.fail("segv", &["a".into(), "b".into()], Some(Path::new("/tmp/play-1.log"))));
        r.begin(run(2, "ascension"));
        assert!(!r.fail("other", &["c".into()], None));
        let first = r.first_failure.as_ref().unwrap();
        assert_eq!((first.why.as_str(), first.tail.len(), first.run.as_ref().map(|x| x.id)), ("segv", 2, Some(1)));
        assert_eq!((r.attempts, r.current.as_ref().map(|x| x.attempt)), (2, Some(2)));
        assert_eq!(r.json()["first_failure"]["run"]["id"], 1);
    }

    #[test]
    fn going_live_or_another_map_forgets_the_failure() {
        let mut r = Record::default();
        r.begin(run(1, "ascension"));
        r.fail("segv", &[], None);
        r.begin(run(2, "zanzibar"));
        assert!(r.first_failure.is_none());
        assert_eq!(r.attempts, 1);
        r.fail("again", &[], None);
        r.live();
        assert!(r.first_failure.is_none());
        assert_eq!(r.attempts, 0);
    }

    #[test]
    fn a_deliberate_stop_holds_until_retry_or_a_new_start() {
        let mut r = Record::default();
        r.stop("ascension");
        assert!(r.is_stopped(Some("ascension")));
        assert!(!r.is_stopped(Some("zanzibar")));
        r.resume();
        assert!(!r.is_stopped(Some("ascension")));
        r.stop("ascension");
        r.begin(run(3, "ascension"));
        assert!(!r.is_stopped(Some("ascension")));
    }

    #[test]
    fn a_run_reads_as_one_line() {
        assert_eq!(run(4, "ascension").line(), "run 4 on mac pid 7, h2, map ascension, attempt 1");
    }
}
