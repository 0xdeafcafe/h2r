//! The coverage ledger in `h2 graph`: the `ran` column of `islands` and
//! `grade`, and `h2 graph unused` (docs/apps/cli/graph.md, "Coverage"). The
//! ledger is written by `H2_COVERAGE` runs (`game::coverage_ledger`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use boot::coverage_ledger::{Ledger, dir_in, newest_in};
use serde_json::{Value, json};

use super::model::{Model, Side};
use super::query::Report;

/// Lifted functions closer than this (bytes between one's end and the next's
/// start) are one region of `unused`.
pub const REGION_GAP: u32 = 0x100;

/// How often some code ran, over every session in the ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ran {
    /// A session counted it and none entered it.
    Never,
    /// Entries, summed over the functions asked about.
    Count(u64),
    /// No session counted it: the ledger says nothing.
    Unseen,
}

impl Ran {
    pub fn text(self) -> String {
        match self {
            Ran::Never => "never".into(),
            Ran::Count(n) => n.to_string(),
            Ran::Unseen => "-".into(),
        }
    }
    pub fn json(self) -> Value {
        match self {
            Ran::Never => json!("never"),
            Ran::Count(n) => json!(n),
            Ran::Unseen => Value::Null,
        }
    }
}

/// Entries into `addrs` (one function, or a region's members).
pub fn of(l: &Ledger, addrs: impl IntoIterator<Item = u32>) -> Ran {
    let (mut total, mut covered) = (0u64, false);
    for a in addrs {
        total += l.func(a).map_or(0, |f| f.entries);
        covered |= l.covered_sessions(a) > 0;
    }
    match (total, covered) {
        (0, true) => Ran::Never,
        (0, false) => Ran::Unseen,
        (n, _) => Ran::Count(n),
    }
}

/// The ledger `--ledger` names, else the newest in the cache directory;
/// `None` when there is none.
pub fn load(explicit: Option<&Path>) -> Result<Option<(PathBuf, Ledger)>> {
    let path = match explicit {
        Some(p) => {
            if !p.exists() {
                bail!("no ledger at {}", p.display());
            }
            p.to_path_buf()
        }
        None => {
            let Some(home) = std::env::var_os("HOME") else { return Ok(None) };
            match newest_in(&dir_in(Path::new(&home))) {
                Some(p) => p,
                None => return Ok(None),
            }
        }
    };
    let l = Ledger::load(&path).map_err(anyhow::Error::msg).context("reading the coverage ledger")?;
    Ok(Some((path, l)))
}

/// A run of lifted functions no session entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unused {
    pub start: u32,
    pub end: u32,
    pub functions: Vec<u32>,
    pub bytes: u32,
    /// The fewest sessions that counted any of them.
    pub sessions: u64,
}

/// Lifted functions with no entries in at least `min_sessions` sessions that
/// counted them, grouped into address regions, largest first.
pub fn unused_regions(m: &Model, l: &Ledger, min_sessions: u64) -> Vec<Unused> {
    let min = min_sessions.max(1);
    let mut out: Vec<Unused> = Vec::new();
    for f in m.funcs.values().filter(|f| f.side == Side::Lifted) {
        let sessions = l.covered_sessions(f.addr);
        if sessions < min || l.func(f.addr).is_some_and(|r| r.entries > 0) {
            continue;
        }
        match out.last_mut() {
            Some(u) if f.addr.saturating_sub(u.end) <= REGION_GAP => {
                u.end = u.end.max(f.end);
                u.functions.push(f.addr);
                u.bytes += f.bytes;
                u.sessions = u.sessions.min(sessions);
            }
            _ => out.push(Unused { start: f.addr, end: f.end, functions: vec![f.addr], bytes: f.bytes, sessions }),
        }
    }
    out.sort_by(|a, b| (b.bytes, a.start).cmp(&(a.bytes, b.start)));
    out
}

pub fn unused(m: &Model, path: &Path, l: &Ledger, min_sessions: u64, limit: usize) -> Report {
    let all = unused_regions(m, l, min_sessions);
    let (fns, bytes) = all.iter().fold((0, 0u64), |(f, b), u| (f + u.functions.len(), b + u64::from(u.bytes)));
    let mut text = format!(
        "ledger {} (image {}, {} sessions): {} lifted functions, {} bytes, in {} regions never entered over {}+ sessions\n",
        path.display(),
        l.image,
        l.sessions,
        fns,
        bytes,
        all.len(),
        min_sessions.max(1)
    );
    text.push_str("A function only called from inside its own generated body is not an entry: check `h2 graph callers` before pruning.\n\n");
    text.push_str("| region | fns | bytes | sessions | first function |\n|---|---:|---:|---:|---|\n");
    for u in all.iter().take(limit) {
        let _ = writeln!(
            text,
            "| `{:#010x}-{:#010x}` | {} | {} | {} | {} |",
            u.start,
            u.end,
            u.functions.len(),
            u.bytes,
            u.sessions,
            m.fn_label(u.functions[0])
        );
    }
    let js: Vec<Value> = all
        .iter()
        .map(|u| json!({"start": u.start, "end": u.end, "bytes": u.bytes, "sessions": u.sessions, "functions": u.functions}))
        .collect();
    Report {
        text,
        json: json!({"ledger": path.display().to_string(), "image": l.image, "sessions": l.sessions,
                     "min_sessions": min_sessions.max(1), "functions": fns, "bytes": bytes, "regions": js}),
    }
}
