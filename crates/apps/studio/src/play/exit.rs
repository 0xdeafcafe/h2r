//! The own game's exit when Studio did not end it, and its one restart
//! (docs/apps/studio/game-view.md, "When the game exits").
//!
//! ```text
//! exit ─> Exited {code, signal, why, tail, log} ─> the Log and session.log
//!   at rest or played, no restart yet ─> at rest again after BACKOFF (restarts = 1)
//!   restarted once already            ─> stop: the reason and Retry
//!   a start for Play, not up yet      ─> stop: the reason and Retry
//! ```
//!
//! A game that was played comes back at rest, never in Play: the World
//! says why the last one ended until the new one shows.
//!
//! Once the one restart is spent, the World shows the loading and recovery
//! screen's crash (`play::recovery`): the reason, the log's last lines, the
//! crash report and Retry; no last frame is held.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

/// How long after an exit the game is started again, at rest.
pub const BACKOFF: Duration = Duration::from_secs(2);
/// How many times in a row the game is started again on its own.
pub const MAX_RESTARTS: u32 = 1;
/// A game that ran this long before it exited is a fresh failure: its
/// restart is owed again.
pub const STEADY: Duration = Duration::from_secs(60);
/// How many of the log's last lines the Log is given.
pub const TAIL: usize = 20;

/// How the own game ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exited {
    pub code: Option<i32>,
    pub signal: Option<i32>,
    /// One line: how it ended and the log's last line.
    pub why: String,
    /// The log's last lines (the game's stdout and stderr), oldest first.
    pub tail: Vec<String>,
    pub log: Option<PathBuf>,
    /// The game's pid and when it started: its crash report is looked for
    /// by them (`play::crash_report`).
    pub pid: Option<u32>,
    pub since: Option<std::time::SystemTime>,
    /// The crash report of a game that crashed, once found.
    pub report: Option<super::crash_report::CrashReport>,
}

impl Exited {
    /// The exit of `status`, with the last lines of the game's `log`.
    pub fn of(status: &std::process::ExitStatus, log: Option<&Path>) -> Self {
        #[cfg(unix)]
        let signal = std::os::unix::process::ExitStatusExt::signal(status);
        #[cfg(not(unix))]
        let signal = None;
        let text = log.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        Self::new(status.code(), signal, &text, log)
    }

    /// The exit of a game with `code` or `signal` whose log reads `text`.
    pub fn new(code: Option<i32>, signal: Option<i32>, text: &str, log: Option<&Path>) -> Self {
        let tail = tail(text, TAIL);
        let how = match (code, signal) {
            (_, Some(s)) => format!("The game was stopped by signal {s}{}", signal_name(s).map(|n| format!(" ({n})")).unwrap_or_default()),
            (Some(c), None) => match crash_name(c) {
                Some(n) => format!("The game crashed with code {c:#010x} ({n})"),
                None => format!("The game exited with code {c}"),
            },
            (None, None) => "The game exited".to_owned(),
        };
        // An h2 older than Studio refused a `--set`: one sentence, not its
        // list of settings (`play::h2_settings`); the raw line stays in the tail.
        let why = match tail.last() {
            Some(line) => super::h2_settings::older_reason(line).unwrap_or_else(|| format!("{how}: {line}")),
            None => how,
        };
        Self { code, signal, why, tail, log: log.map(Path::to_path_buf), ..Self::default() }
    }

    /// The system stopped it: a signal, or on Windows the code of an
    /// exception nobody handled.
    pub fn crashed(&self) -> bool {
        self.signal.is_some() || self.code.and_then(crash_name).is_some()
    }

    /// `game.status`' and `view.stats`' `exited`.
    pub fn json(&self, restarts: u32) -> Value {
        json!({
            "code": self.code,
            "signal": self.signal,
            "why": self.why,
            "log": self.log,
            "restarts": restarts,
            "pid": self.pid,
            "report": self.report.as_ref().map(super::crash_report::CrashReport::json),
        })
    }

    /// The Log's lines for the exit: the reason, then the log's tail and
    /// where the whole log is.
    pub fn log_lines(&self) -> Vec<String> {
        let mut out = vec![self.why.clone()];
        out.extend(self.tail.iter().map(|l| format!("  {l}")));
        if let Some(log) = &self.log {
            out.push(format!("the game's log: {}", log.display()));
        }
        out
    }
}

/// What follows an exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// Start the game at rest again after the delay.
    Restart(Duration),
    /// Show the reason and **Retry**; start nothing.
    Stop,
}

/// What follows an exit: a game that can be at rest again (`returns`)
/// restarts [`MAX_RESTARTS`] times in a row; a start for Play that died on
/// its way does not.
pub fn after(returns: bool, restarts: u32) -> After {
    if returns && restarts < MAX_RESTARTS { After::Restart(BACKOFF) } else { After::Stop }
}

/// How often the log of an own game whose link is down is read for a game
/// that stopped inside its window ([`guest_stopped`]).
pub const GUEST_LOOK_EVERY: Duration = Duration::from_secs(1);
/// How much of the log's end is read for it.
const LOG_END: u64 = 64 << 10;

/// The line the game's window prints when the game in it ends and the
/// window stays open with "The game crashed" (`crates/apps/app/src/shell.rs`,
/// docs/apps/app/app.md "When the game stops").
const GUEST_EXITED: &str = "app: guest thread exited: ";
/// The line `h2 play` prints when F5 starts the game again in the same
/// process: a stop before it is over.
const STARTED_AGAIN: &str = "play: starting the game again";

/// The last [`LOG_END`] bytes of the log at `path`, from a line's start.
pub fn log_end(path: &Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let len = f.metadata().map_or(0, |m| m.len());
    let from = len.saturating_sub(LOG_END);
    if f.seek(SeekFrom::Start(from)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    let _ = f.take(LOG_END).read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes);
    match (from > 0, text.find('\n')) {
        (true, Some(i)) => text[i + 1..].to_owned(),
        _ => text.into_owned(),
    }
}

/// Whether the game in a window that stays open has stopped, from its
/// log: how, in a few words (`Failed("…")`, `Panicked("…")`, `Returned`).
/// Its process runs on, so `try_wait` says it is running.
pub fn guest_stopped(log: &str) -> Option<String> {
    let mut stopped = None;
    for line in log.lines() {
        if let Some(how) = line.trim_end().strip_prefix(GUEST_EXITED) {
            stopped = Some(how.to_owned());
        } else if line.starts_with(STARTED_AGAIN) {
            stopped = None;
        }
    }
    stopped.map(|how| {
        const MAX: usize = 160;
        match how.char_indices().nth(MAX) {
            Some((i, _)) => format!("{}\u{2026}", &how[..i]),
            None => how,
        }
    })
}

/// The last `n` lines of `text` that say something, oldest first.
pub fn tail(text: &str, n: usize) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].iter().map(|l| (*l).to_owned()).collect()
}

/// What Windows calls the exit code of a process it stopped: the exception
/// nobody handled. No program exits with one of its own accord.
pub(crate) fn crash_name(code: i32) -> Option<&'static str> {
    Some(match code as u32 {
        0xc000_0005 => "access violation",
        0xc000_001d => "illegal instruction",
        0xc000_0094 => "integer division by zero",
        0xc000_00fd => "stack overflow",
        0xc000_0374 => "heap corruption",
        0xc000_0409 => "abort",
        0x8000_0003 => "breakpoint",
        _ => return None,
    })
}

pub(crate) fn signal_name(s: i32) -> Option<&'static str> {
    Some(match s {
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        9 => "SIGKILL",
        10 => "SIGBUS",
        11 => "SIGSEGV",
        15 => "SIGTERM",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_names_the_exception_windows_stopped_it_for() {
        let e = Exited::new(Some(0xc000_0005_u32 as i32), None, "", None);
        assert_eq!(e.why, "The game crashed with code 0xc0000005 (access violation)");
        assert!(e.crashed() && Exited::new(None, Some(11), "", None).crashed());
        assert!(!Exited::new(Some(1), None, "", None).crashed(), "it ended itself");
        assert_eq!(Exited::new(Some(101), None, "", None).why, "The game exited with code 101");
    }

    #[test]
    fn the_reason_names_the_signal_and_the_logs_last_line() {
        let e = Exited::new(None, Some(11), "boot\n\nthread 'main' panicked at x.rs:1\n", Some(Path::new("/tmp/play-1.log")));
        assert_eq!(e.why, "The game was stopped by signal 11 (SIGSEGV): thread 'main' panicked at x.rs:1");
        assert_eq!(e.tail, ["boot", "thread 'main' panicked at x.rs:1"]);
        assert_eq!(e.json(1)["restarts"], 1);
        assert!(e.log_lines().last().unwrap().ends_with("play-1.log"));
        assert_eq!(Exited::new(Some(3), None, "", None).why, "The game exited with code 3");
    }

    #[test]
    fn a_game_that_can_be_at_rest_again_restarts_once() {
        assert_eq!(after(true, 0), After::Restart(BACKOFF));
        assert_eq!(after(true, 1), After::Stop);
        assert_eq!(after(false, 0), After::Stop);
    }

    #[test]
    fn the_tail_keeps_the_last_lines() {
        let text: String = (0..30).map(|i| format!("{i}\n")).collect();
        let t = tail(&text, TAIL);
        assert_eq!((t.len(), t[0].as_str(), t[19].as_str()), (20, "10", "29"));
    }

    /// A game that stopped inside its open window is read from its log; one
    /// F5 started again is running.
    #[test]
    fn a_game_stopped_inside_its_window_is_read_from_the_log() {
        let running = "play: starting coagulation\n INFO agent: listening\n";
        assert_eq!(guest_stopped(running), None);
        let crashed = format!("{running}app: guest thread exited: Panicked(\"index out of bounds\")\n");
        assert_eq!(guest_stopped(&crashed).as_deref(), Some("Panicked(\"index out of bounds\")"));
        let again = format!("{crashed}play: starting the game again\n INFO agent: listening\n");
        assert_eq!(guest_stopped(&again), None);
        let long = format!("app: guest thread exited: Failed(\"{}\")", "x".repeat(400));
        assert!(guest_stopped(&long).unwrap().chars().count() <= 161);
    }

    #[test]
    fn the_logs_end_starts_at_a_whole_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("play-1.log");
        let mut text = String::new();
        for i in 0..20_000 {
            text.push_str(&format!("line {i}\n"));
        }
        text.push_str("app: guest thread exited: Returned\n");
        std::fs::write(&path, &text).unwrap();
        let end = log_end(&path);
        assert!(end.len() as u64 <= LOG_END);
        assert!(end.starts_with("line "), "{}", &end[..20]);
        assert_eq!(guest_stopped(&end).as_deref(), Some("Returned"));
        assert_eq!(log_end(&dir.path().join("none.log")), "");
    }
}
