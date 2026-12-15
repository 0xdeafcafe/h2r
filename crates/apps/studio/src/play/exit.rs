//! The own game's exit when Studio did not end it, and the game at rest's
//! one restart (docs/apps/studio/game-view.md, "When the game exits").
//!
//! ```text
//! exit ─> Exited {code, signal, why, tail, log} ─> the Log and session.log
//!   at rest, no restart yet ─> restart after BACKOFF (restarts = 1)
//!   at rest, restarted once  ─> stop: the reason and Retry
//!   playing (sim mounted)    ─> stop: the reason and Retry
//! ```
//!
//! Once the one restart is spent, the World shows the loading and recovery
//! screen's crash (`play::recovery`): the reason, the log's last lines, the
//! crash report and Retry; no last frame is held.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

/// How long after an exit the game at rest is started again.
pub const BACKOFF: Duration = Duration::from_secs(2);
/// How many times in a row the game at rest is started again on its own.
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
    /// The macOS crash report of a game stopped by a signal, once found.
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
            (Some(c), None) => format!("The game exited with code {c}"),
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

/// What follows an exit: a game at rest (simulation unmounted) restarts
/// [`MAX_RESTARTS`] times in a row; a game that was playing does not.
pub fn after(at_rest: bool, restarts: u32) -> After {
    if at_rest && restarts < MAX_RESTARTS { After::Restart(BACKOFF) } else { After::Stop }
}

/// The last `n` lines of `text` that say something, oldest first.
pub fn tail(text: &str, n: usize) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].iter().map(|l| (*l).to_owned()).collect()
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
    fn the_reason_names_the_signal_and_the_logs_last_line() {
        let e = Exited::new(None, Some(11), "boot\n\nthread 'main' panicked at x.rs:1\n", Some(Path::new("/tmp/play-1.log")));
        assert_eq!(e.why, "The game was stopped by signal 11 (SIGSEGV): thread 'main' panicked at x.rs:1");
        assert_eq!(e.tail, ["boot", "thread 'main' panicked at x.rs:1"]);
        assert_eq!(e.json(1)["restarts"], 1);
        assert!(e.log_lines().last().unwrap().ends_with("play-1.log"));
        assert_eq!(Exited::new(Some(3), None, "", None).why, "The game exited with code 3");
    }

    #[test]
    fn a_game_at_rest_restarts_once_and_a_played_one_never() {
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
}
