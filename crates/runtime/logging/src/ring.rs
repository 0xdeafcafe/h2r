//! The ring of recent log lines (`log.read`) and the layer that fills it
//! and the JSON lines file.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::sync::{Arc, Mutex};
use timeline::host_clock::Instant;

use serde::{Deserialize, Serialize};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;

/// Lines kept by the process-wide ring.
pub const CAPACITY: usize = 4096;

/// One log line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Count of lines since start, from 1; `since` and `next` use it.
    pub seq: u64,
    /// Milliseconds since the logger started.
    pub ms: u64,
    /// `error`, `warn`, `info`, `debug` or `trace`.
    pub level: String,
    /// The subsystem: `native_lights`, `gap`, `sim`...
    pub target: String,
    /// The message, then any `name=value` fields.
    pub message: String,
}

/// `log.read` params. Everything is optional.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Query {
    /// Only lines after this `seq` (a previous reply's `next`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// This level or more severe: `error`, `warn`, `info`, `debug`, `trace`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// This target or one under it (`a` matches `a` and `a::b`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// At most this many of the newest matches (default 500).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

/// `log.read` result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub entries: Vec<Entry>,
    /// Pass as `since` to read what follows.
    pub next: u64,
    /// Lines the ring dropped between `since` and its oldest line.
    pub lost: u64,
}

/// Default and largest `limit`.
pub const LIMIT: usize = 500;

struct State {
    seq: u64,
    lines: VecDeque<Entry>,
}

/// A bounded ring of log lines.
pub struct Ring {
    cap: usize,
    state: Mutex<State>,
}

impl Ring {
    pub fn new(cap: usize) -> Self {
        Ring { cap: cap.max(1), state: Mutex::new(State { seq: 0, lines: VecDeque::new() }) }
    }

    pub fn push(&self, ms: u64, level: Level, target: &str, message: String) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.seq += 1;
        let entry = Entry {
            seq: s.seq,
            ms,
            level: level_name(level).to_owned(),
            target: target.to_owned(),
            message,
        };
        if s.lines.len() == self.cap {
            s.lines.pop_front();
        }
        s.lines.push_back(entry);
    }

    /// The lines matching `q`, oldest first (the newest `limit` of them).
    pub fn read(&self, q: &Query) -> Reply {
        let max = q.level.as_deref().and_then(parse_level);
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let since = q.since.unwrap_or(0);
        let oldest = s.lines.front().map_or(s.seq + 1, |e| e.seq);
        let lost = oldest.saturating_sub(since + 1);
        let mut entries: Vec<Entry> = s
            .lines
            .iter()
            .filter(|e| e.seq > since)
            // `Level` orders by verbosity: error is the smallest.
            .filter(|e| max.is_none_or(|m| parse_level(&e.level).is_some_and(|l| l <= m)))
            .filter(|e| q.target.as_deref().is_none_or(|t| in_target(&e.target, t)))
            .cloned()
            .collect();
        let limit = q.limit.unwrap_or(LIMIT).clamp(1, LIMIT);
        if entries.len() > limit {
            entries.drain(..entries.len() - limit);
        }
        Reply { entries, next: s.seq, lost }
    }
}

fn in_target(target: &str, want: &str) -> bool {
    let want = want.replace('-', "_");
    target == want || target.strip_prefix(&want).is_some_and(|r| r.starts_with("::"))
}

pub fn level_name(level: Level) -> &'static str {
    match level {
        Level::ERROR => "error",
        Level::WARN => "warn",
        Level::INFO => "info",
        Level::DEBUG => "debug",
        Level::TRACE => "trace",
    }
}

/// `warn`, `WARN`, `warning`...: a level, or None.
pub fn parse_level(s: &str) -> Option<Level> {
    match s.to_ascii_lowercase().as_str() {
        "error" => Some(Level::ERROR),
        "warn" | "warning" => Some(Level::WARN),
        "info" => Some(Level::INFO),
        "debug" => Some(Level::DEBUG),
        "trace" => Some(Level::TRACE),
        _ => None,
    }
}

/// The layer that keeps each event in a [`Ring`] and, if given, writes it
/// as a JSON line.
pub struct RingLayer {
    ring: Arc<Ring>,
    start: Instant,
    json: Option<Mutex<File>>,
}

impl RingLayer {
    pub fn new(ring: Arc<Ring>) -> Self {
        RingLayer { ring, start: Instant::now(), json: None }
    }

    pub fn with_json(mut self, file: File) -> Self {
        self.json = Some(Mutex::new(file));
        self
    }
}

#[derive(Default)]
struct Fields {
    message: String,
    rest: String,
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.rest, " {}={value:?}", field.name());
        }
    }
}

impl<S: Subscriber> Layer<S> for RingLayer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut f = Fields::default();
        event.record(&mut f);
        f.message.push_str(&f.rest);
        let meta = event.metadata();
        let ms = self.start.elapsed().as_millis() as u64;
        if let Some(file) = &self.json {
            let line = serde_json::json!({
                "ms": ms,
                "level": level_name(*meta.level()),
                "target": meta.target(),
                "message": f.message,
            });
            let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(file, "{line}");
        }
        self.ring.push(ms, *meta.level(), meta.target(), f.message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    fn ring_with(f: impl FnOnce()) -> Arc<Ring> {
        let ring = Arc::new(Ring::new(4));
        let sub = tracing_subscriber::registry().with(RingLayer::new(ring.clone()));
        tracing::subscriber::with_default(sub, f);
        ring
    }

    #[test]
    fn the_ring_keeps_the_newest_lines_and_counts_what_it_lost() {
        let ring = ring_with(|| {
            for i in 1..=6 {
                tracing::info!(target: "sim", "line {i}");
            }
        });
        let all = ring.read(&Query::default());
        let texts: Vec<_> = all.entries.iter().map(|e| e.message.as_str()).collect();
        assert_eq!(texts, ["line 3", "line 4", "line 5", "line 6"]);
        assert_eq!((all.next, all.lost), (6, 2));
        // Polling from `next` returns nothing new and loses nothing.
        let none = ring.read(&Query { since: Some(all.next), ..Query::default() });
        assert!(none.entries.is_empty() && none.lost == 0 && none.next == 6);
        let tail = ring.read(&Query { since: Some(4), ..Query::default() });
        assert_eq!(tail.entries.len(), 2);
        assert_eq!(tail.lost, 0);
    }

    #[test]
    fn level_is_a_minimum_severity_and_target_matches_a_subtree() {
        let ring = ring_with(|| {
            tracing::error!(target: "sim", "e");
            tracing::warn!(target: "sim::physics", "w");
            tracing::info!(target: "simulated", "i");
            tracing::debug!(target: "sim", "d");
        });
        let q = |level: Option<&str>, target: Option<&str>| {
            ring.read(&Query {
                level: level.map(str::to_owned),
                target: target.map(str::to_owned),
                ..Query::default()
            })
            .entries
            .into_iter()
            .map(|e| e.message)
            .collect::<Vec<_>>()
        };
        assert_eq!(q(Some("warn"), None), ["e", "w"]);
        assert_eq!(q(Some("info"), Some("sim")), ["e", "w"]);
        assert_eq!(q(None, Some("sim")), ["e", "w", "d"]);
        assert_eq!(q(Some("trace"), None).len(), 4);
    }

    #[test]
    fn limit_keeps_the_newest_and_fields_follow_the_message() {
        let ring = ring_with(|| {
            tracing::warn!(target: "gap", count = 3, "menus: no row");
            tracing::warn!(target: "gap", "b");
            tracing::warn!(target: "gap", "c");
        });
        let r = ring.read(&Query { limit: Some(2), ..Query::default() });
        assert_eq!(r.entries.len(), 2);
        assert_eq!(r.entries[0].message, "b");
        let all = ring.read(&Query::default());
        assert_eq!(all.entries[0].message, "menus: no row count=3");
    }
}
