//! The crash report of the own game that crashed, with the crashed thread's
//! top frames (docs/apps/studio/game-view.md, "The World's loading and
//! recovery screen"): the newest in [`reports_dir`] written since the game
//! started, of its pid. macOS writes `h2-*.ips`; on Windows `h2` writes
//! `h2-*.json` of the same shape itself (`agent_proto::crash`).
//!
//! macOS writes the file a moment after the process dies, so `Play` looks
//! for it a few times after the exit ([`LOOK_FOR`], [`LOOK_EVERY`]).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

/// How long after an exit the report is looked for.
pub const LOOK_FOR: Duration = Duration::from_secs(20);
/// How often it is looked for in that time.
pub const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How many of the crashed thread's frames are kept.
pub const FRAMES: usize = 12;

/// One crash report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashReport {
    pub path: PathBuf,
    /// The crashed thread's top frames, innermost first.
    pub frames: Vec<String>,
    /// "EXC_BAD_ACCESS (SIGSEGV)".
    pub exception: Option<String>,
}

impl CrashReport {
    pub fn json(&self) -> Value {
        json!({"path": self.path, "frames": self.frames, "exception": self.exception})
    }
}

/// Where the game's crash reports are kept, on a system that has them.
pub fn reports_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    return Some(agent_proto::crash::dir());
    #[cfg(not(windows))]
    std::env::var_os("HOME")
        .filter(|_| cfg!(target_os = "macos"))
        .map(|home| Path::new(&home).join("Library/Logs/DiagnosticReports"))
}

/// The newest `h2-*` report in `dir` written at or after `since` (less a
/// little for the clock's grain) whose pid is `pid` when one is given.
/// Studio's own (`h2studio-*`) is never it.
pub fn find(dir: &Path, pid: Option<u32>, since: SystemTime) -> Option<CrashReport> {
    let since = since.checked_sub(Duration::from_secs(2)).unwrap_or(since);
    let mut candidates: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with("h2-") && !name.starts_with("h2studio") && (name.ends_with(".ips") || name.ends_with(".json"))
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(at, _)| *at >= since)
        .collect();
    candidates.sort_by_key(|c| std::cmp::Reverse(c.0));
    candidates.into_iter().find_map(|(_, path)| {
        let text = std::fs::read_to_string(&path).ok()?;
        let report = parse(&text, pid)?;
        Some(CrashReport { path, ..report })
    })
}

/// A `.ips` file's crashed thread and exception, if it is `pid`'s (any
/// pid when `None`) and not Studio's. The file is a one-line JSON header,
/// then the report's JSON.
pub fn parse(text: &str, pid: Option<u32>) -> Option<CrashReport> {
    let (head, body) = text.split_once('\n')?;
    let head: Value = serde_json::from_str(head).ok()?;
    let body: Value = serde_json::from_str(body).ok()?;
    let name = head["app_name"].as_str().or_else(|| body["procName"].as_str()).unwrap_or("");
    if name == "h2studio" {
        return None;
    }
    if let Some(pid) = pid
        && body["pid"].as_u64() != Some(u64::from(pid))
    {
        return None;
    }
    let images = body["usedImages"].as_array();
    let image = |i: &Value| -> Option<String> {
        let idx = usize::try_from(i.as_u64()?).ok()?;
        images?.get(idx)?["name"].as_str().map(str::to_owned)
    };
    let crashed = body["threads"].as_array()?.iter().find(|t| t["triggered"].as_bool() == Some(true))?;
    let frames = crashed["frames"]
        .as_array()?
        .iter()
        .take(FRAMES)
        .map(|f| match f["symbol"].as_str() {
            Some(symbol) => symbol.to_owned(),
            None => format!(
                "{} + {}",
                image(&f["imageIndex"]).unwrap_or_else(|| "?".into()),
                f["imageOffset"].as_u64().unwrap_or(0)
            ),
        })
        .collect();
    let exception = body["exception"]["type"].as_str().map(|t| match body["exception"]["signal"].as_str() {
        Some(s) => format!("{t} ({s})"),
        None => t.to_owned(),
    });
    Some(CrashReport { path: PathBuf::new(), frames, exception })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ips(pid: u32, app: &str) -> String {
        let head = json!({"app_name": app, "name": app});
        let body = json!({
            "pid": pid,
            "procName": app,
            "exception": {"type": "EXC_CRASH", "signal": "SIGABRT"},
            "usedImages": [{"name": "h2"}],
            "threads": [
                {"frames": [{"symbol": "idle"}]},
                {"triggered": true, "frames": [
                    {"symbol": "__pthread_kill"},
                    {"symbol": "abort"},
                    {"imageIndex": 0, "imageOffset": 4096}
                ]}
            ]
        });
        format!("{head}\n{}", serde_json::to_string_pretty(&body).unwrap())
    }

    #[test]
    fn the_crashed_threads_top_frames_and_exception_are_read() {
        let r = parse(&ips(42, "h2"), Some(42)).expect("a report");
        assert_eq!(r.frames, ["__pthread_kill", "abort", "h2 + 4096"]);
        assert_eq!(r.exception.as_deref(), Some("EXC_CRASH (SIGABRT)"));
        assert!(parse(&ips(42, "h2"), Some(7)).is_none(), "another pid's");
        assert!(parse(&ips(42, "h2studio"), None).is_none(), "ick's own");
        assert!(parse("not json", None).is_none());
    }

    #[test]
    fn the_newest_report_of_the_pid_is_found_and_studios_are_skipped() {
        let dir = std::env::temp_dir().join(format!("studio-crash-report-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let since = SystemTime::now();
        std::fs::write(dir.join("h2studio-2026-12-14-120000.ips"), ips(42, "h2studio")).unwrap();
        std::fs::write(dir.join("h2-2026-12-14-120001.ips"), ips(7, "h2")).unwrap();
        std::fs::write(dir.join("h2-2026-12-14-120002.ips"), ips(42, "h2")).unwrap();
        let found = find(&dir, Some(42), since).expect("found");
        assert_eq!(found.path.file_name().unwrap(), "h2-2026-12-14-120002.ips");
        assert!(find(&dir, Some(99), since).is_none());
        std::fs::write(dir.join("h2-99.json"), ips(99, "h2")).unwrap();
        assert!(find(&dir, Some(99), since).is_some(), "as h2 writes one on Windows");
        let later = since + Duration::from_secs(3600);
        assert!(find(&dir, Some(42), later).is_none(), "written before the game started");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
