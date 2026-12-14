//! The coverage ledger (docs/extensions/agent/agent-api-render.md, "Entry counts";
//! docs/apps/cli/graph.md, "Coverage"): `H2_COVERAGE=<ranges>|all` counts
//! entries to lifted functions from boot ([`runtime::Runtime::watch_entries`])
//! and merges the counts, on exit and every [`FLUSH_SECS`], into a file that
//! outlives the run: `~/Library/Caches/h2recomp/coverage/<image id>.json`.
//! `h2 graph` reads it to show which lifted code never runs.
//!
//! The merge ([`Ledger::merge`]), the switch ([`Spec::parse`]) and the file
//! are plain data and tested without a runtime; [`Recorder`] is the thin part
//! that reads the runtime's counts and the loaded level.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use timeline::host_clock::Instant;

use runtime::Runtime;
use serde::{Deserialize, Serialize};

/// The switch: ranges (`0x337000-0x389000,0x2d0000-0x2e0000`) or `all`.
pub const SWITCH: &str = "H2_COVERAGE";
/// Seconds between merges into the file.
pub const FLUSH_SECS: u64 = 60;
/// Sessions the log keeps (the totals keep counting).
pub const KEEP_SESSIONS: usize = 200;

/// What `H2_COVERAGE` asks to count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spec {
    /// Every lifted entry.
    All,
    /// `[start, end)` ranges, ascending, overlaps merged.
    Ranges(Vec<(u32, u32)>),
}

fn parse_addr(s: &str) -> Result<u32, String> {
    let s = s.trim();
    let n = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16),
        None => s.parse(),
    };
    n.map_err(|_| format!("{s:?} is not an address"))
}

impl Spec {
    /// `None` for an unset-like value (empty, `off`, `0`); an error names
    /// the bad part.
    pub fn parse(v: &str) -> Result<Option<Spec>, String> {
        let v = v.trim();
        if v.is_empty() || v == "0" || v.eq_ignore_ascii_case("off") {
            return Ok(None);
        }
        if v.eq_ignore_ascii_case("all") {
            return Ok(Some(Spec::All));
        }
        let mut ranges = Vec::new();
        for tok in v.split(',') {
            let Some((a, b)) = tok.split_once('-') else {
                return Err(format!("{:?} is not START-END", tok.trim()));
            };
            let (a, b) = (parse_addr(a)?, parse_addr(b)?);
            if a >= b {
                return Err(format!("range {a:#x}-{b:#x} is empty or backwards"));
            }
            ranges.push((a, b));
        }
        Ok(Some(Spec::Ranges(normalize(ranges))))
    }
    /// `[start, end)` ranges, ascending and disjoint.
    pub fn ranges(&self) -> Vec<(u32, u32)> {
        match self {
            Spec::All => vec![(0, u32::MAX)],
            Spec::Ranges(r) => r.clone(),
        }
    }
}

/// Sorted, with overlapping and touching ranges joined.
pub fn normalize(mut r: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    r.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (a, b) in r {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// One lifted function that was entered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FuncRec {
    pub addr: u32,
    /// Entries over every session.
    pub entries: u64,
    /// Sessions it was entered in.
    pub sessions: u64,
    /// Unix seconds of the first and last merge that saw it.
    pub first: u64,
    pub last: u64,
}

/// Sessions that counted `[start, end)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cover {
    pub start: u32,
    pub end: u32,
    pub sessions: u64,
}

/// One session in the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRec {
    /// Unix seconds at boot (the session's identity) and at its last merge.
    pub start: u64,
    pub end: u64,
    /// Level or menu map names it reached, sorted.
    pub levels: Vec<String>,
    pub entries: u64,
}

/// The file's content.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    pub image: String,
    pub sessions: u64,
    pub covered: Vec<Cover>,
    /// Ascending by address; only functions entered at least once.
    pub functions: Vec<FuncRec>,
    pub log: Vec<SessionRec>,
}

/// What one run has told the ledger so far.
#[derive(Debug, Clone)]
pub struct Session {
    pub start: u64,
    ranges: Vec<(u32, u32)>,
    counted: bool,
    seen: HashSet<u32>,
    levels: BTreeSet<String>,
    entries: u64,
}

impl Session {
    pub fn new(start: u64, ranges: Vec<(u32, u32)>) -> Self {
        Self { start, ranges: normalize(ranges), counted: false, seen: HashSet::new(), levels: BTreeSet::new(), entries: 0 }
    }
    /// The run is in this level or menu.
    pub fn reached(&mut self, level: &str) {
        self.levels.insert(level.to_string());
    }
}

/// `old` with one more session over `new` (both ascending and disjoint).
fn add_cover(old: &[Cover], new: &[(u32, u32)]) -> Vec<Cover> {
    let mut pts: Vec<u32> = old.iter().flat_map(|c| [c.start, c.end]).chain(new.iter().flat_map(|r| [r.0, r.1])).collect();
    pts.sort_unstable();
    pts.dedup();
    let mut out: Vec<Cover> = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n: u64 = old.iter().filter(|c| c.start <= a && b <= c.end).map(|c| c.sessions).sum::<u64>()
            + u64::from(new.iter().any(|r| r.0 <= a && b <= r.1));
        if n == 0 {
            continue;
        }
        match out.last_mut() {
            Some(l) if l.end == a && l.sessions == n => l.end = b,
            _ => out.push(Cover { start: a, end: b, sessions: n }),
        }
    }
    out
}

impl Ledger {
    /// Fold a session's new entries in: `deltas` is `(addr, entries since
    /// the last merge)`. The first merge of a session adds the session and
    /// its covered ranges; later ones add only counts, levels and time.
    pub fn merge(&mut self, s: &mut Session, now: u64, deltas: &[(u32, u64)]) {
        if !s.counted {
            self.sessions += 1;
            self.covered = add_cover(&self.covered, &s.ranges);
            s.counted = true;
        }
        for &(addr, n) in deltas.iter().filter(|d| d.1 > 0) {
            let i = match self.functions.binary_search_by_key(&addr, |f| f.addr) {
                Ok(i) => i,
                Err(i) => {
                    self.functions.insert(i, FuncRec { addr, entries: 0, sessions: 0, first: now, last: now });
                    i
                }
            };
            let f = &mut self.functions[i];
            f.entries += n;
            f.last = now;
            if s.seen.insert(addr) {
                f.sessions += 1;
            }
            s.entries += n;
        }
        let rec = SessionRec { start: s.start, end: now, levels: s.levels.iter().cloned().collect(), entries: s.entries };
        match self.log.iter_mut().find(|r| r.start == s.start) {
            Some(r) => *r = rec,
            None => self.log.push(rec),
        }
        if self.log.len() > KEEP_SESSIONS {
            self.log.drain(..self.log.len() - KEEP_SESSIONS);
        }
    }
    /// The record of `addr`, if it was ever entered.
    pub fn func(&self, addr: u32) -> Option<&FuncRec> {
        self.functions.binary_search_by_key(&addr, |f| f.addr).ok().map(|i| &self.functions[i])
    }
    /// Sessions that counted `addr` (0 when no session covered it).
    pub fn covered_sessions(&self, addr: u32) -> u64 {
        self.covered.iter().find(|c| c.start <= addr && addr < c.end).map_or(0, |c| c.sessions)
    }
    /// The file at `path`; a missing file is an empty ledger, a file that
    /// does not parse an error (it is never overwritten).
    pub fn load(path: &Path) -> Result<Ledger, String> {
        match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Ledger::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
    /// Write to `path` through a temporary file and a rename.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension(format!("json.{}.tmp", timeline::process_id()));
        std::fs::write(&tmp, serde_json::to_vec(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, path)
    }
}

/// `<home>/Library/Caches/h2recomp/coverage`.
pub fn dir_in(home: &Path) -> PathBuf {
    home.join("Library/Caches/h2recomp/coverage")
}

/// The ledger file of an image id.
pub fn path_in(home: &Path, id: &str) -> PathBuf {
    dir_in(home).join(format!("{id}.json"))
}

/// The most recently written ledger in `dir`, if any.
pub fn newest_in(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max()
        .map(|(_, p)| p)
}

/// The image id: FNV-1a over the lifted entry addresses (ascending), so it
/// changes when a build lifts different functions and not otherwise.
pub fn image_id(entries: &[u32]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in entries.iter().flat_map(|a| a.to_le_bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn unix_now() -> u64 {
    timeline::host_clock::system_now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Counts for one run and the merges into its ledger. Merges once more when
/// dropped.
pub struct Recorder {
    rt: Arc<Runtime>,
    ranges: Vec<(u32, u32)>,
    id: String,
    path: PathBuf,
    session: Session,
    /// The totals at the last merge, to take the difference (the agent's
    /// `profile.entries` may reset the live counts in between).
    prev: HashMap<u32, u64>,
    next_flush: Instant,
    next_level: Instant,
    warned: bool,
}

impl Recorder {
    /// Starts counting when `H2_COVERAGE` asks to; says why when it cannot.
    pub fn from_env(rt: &Arc<Runtime>) -> Option<Recorder> {
        let v = std::env::var(SWITCH).ok()?;
        match Spec::parse(&v) {
            Ok(None) => None,
            Ok(Some(spec)) => {
                let Some(home) = std::env::var_os("HOME") else {
                    eprintln!("coverage: {SWITCH} needs HOME for the ledger; nothing is counted");
                    return None;
                };
                Recorder::start(rt, &spec, &PathBuf::from(home))
            }
            Err(e) => {
                eprintln!("coverage: {SWITCH}: {e}; nothing is counted");
                None
            }
        }
    }

    /// Counts `spec`, with the ledger under `home`.
    pub fn start(rt: &Arc<Runtime>, spec: &Spec, home: &Path) -> Option<Recorder> {
        let lifted = rt.read_dispatch(|d| d.lifted_entries_in(&[(0, u32::MAX)]));
        let id = image_id(&lifted);
        let ranges = spec.ranges();
        let addrs = rt.read_dispatch(|d| d.lifted_entries_in(&ranges));
        if let Err(e) = rt.watch_entries(&addrs) {
            eprintln!("coverage: {e}; nothing is counted");
            return None;
        }
        let path = path_in(home, &id);
        eprintln!("coverage: counting {} of {} lifted entries; ledger {}", addrs.len(), lifted.len(), path.display());
        let now = Instant::now();
        Some(Recorder {
            rt: Arc::clone(rt),
            session: Session::new(unix_now(), ranges.clone()),
            ranges,
            id,
            path,
            prev: HashMap::new(),
            next_flush: now + Duration::from_secs(FLUSH_SECS),
            next_level: now,
            warned: false,
        })
    }

    /// Call between slices: samples the level about once a second and
    /// merges every [`FLUSH_SECS`].
    pub fn tick(&mut self) {
        let now = Instant::now();
        if now >= self.next_level {
            self.next_level = now + Duration::from_secs(1);
            if let Ok(name) = crate::health::loaded_map_name(&*self.rt.memory()) {
                let level = name.rsplit(['\\', '/']).next().unwrap_or(&name);
                if !level.is_empty() {
                    self.session.reached(level);
                }
            }
        }
        if now >= self.next_flush {
            self.next_flush = now + Duration::from_secs(FLUSH_SECS);
            self.flush();
        }
    }

    /// Merges the counts since the last merge into the file.
    pub fn flush(&mut self) {
        // An agent `profile.entries` with an empty set stops counting:
        // count again, from zero.
        if self.rt.watched_entries().is_empty() {
            let addrs = self.rt.read_dispatch(|d| d.lifted_entries_in(&self.ranges));
            if self.rt.watch_entries(&addrs).is_ok() {
                self.prev.clear();
            }
        }
        let mut deltas = Vec::new();
        for (a, n) in self.rt.entered_entries() {
            let p = self.prev.insert(a, n).unwrap_or(0);
            // Below the last total: the counts were reset in between.
            deltas.push((a, if n >= p { n - p } else { n }));
        }
        let result = Ledger::load(&self.path).and_then(|mut l| {
            l.image = self.id.clone();
            l.merge(&mut self.session, unix_now(), &deltas);
            l.save(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))
        });
        if let Err(e) = result
            && !std::mem::replace(&mut self.warned, true)
        {
            eprintln!("coverage: ledger not written: {e}");
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::{Dispatch, Guest};

    #[test]
    fn the_switch_parses_ranges_all_and_off() {
        assert_eq!(Spec::parse("all").unwrap(), Some(Spec::All));
        assert_eq!(Spec::parse(" ALL ").unwrap(), Some(Spec::All));
        for off in ["", "0", "off", "Off"] {
            assert_eq!(Spec::parse(off).unwrap(), None, "{off:?}");
        }
        assert_eq!(
            Spec::parse("0x337000-0x389000, 0x2d0000-0x2e0000").unwrap(),
            Some(Spec::Ranges(vec![(0x2d0000, 0x2e0000), (0x337000, 0x389000)]))
        );
        // Overlapping and touching ranges join; decimal works.
        assert_eq!(
            Spec::parse("0x1000-0x2000,0x1800-0x3000,0x3000-0x3100,4096-4100").unwrap(),
            Some(Spec::Ranges(vec![(0x1000, 0x3100)]))
        );
        assert_eq!(Spec::All.ranges(), [(0, u32::MAX)]);
        for bad in ["0x1000", "0x2000-0x1000", "0x2000-0x2000", "zz-0x10", "0x10-0x20,", "0x10-0x20,all", "-0x20"] {
            assert!(Spec::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_merge_adds_entries_sessions_and_times_per_function() {
        let mut l = Ledger::default();
        let mut s1 = Session::new(100, vec![(0x1000, 0x2000)]);
        s1.reached("mainmenu");
        l.merge(&mut s1, 110, &[(0x1500, 3), (0x1100, 1), (0x1200, 0)]);
        // The same session again: counts add, the session does not.
        s1.reached("00a_introduction");
        l.merge(&mut s1, 170, &[(0x1500, 2)]);
        assert_eq!(l.sessions, 1);
        assert_eq!(l.functions.iter().map(|f| f.addr).collect::<Vec<_>>(), [0x1100, 0x1500], "ascending, never-entered not listed");
        assert_eq!(l.func(0x1500), Some(&FuncRec { addr: 0x1500, entries: 5, sessions: 1, first: 110, last: 170 }));
        assert_eq!(l.func(0x1100), Some(&FuncRec { addr: 0x1100, entries: 1, sessions: 1, first: 110, last: 110 }));
        assert_eq!(l.func(0x1200), None);

        let mut s2 = Session::new(500, vec![(0x1800, 0x3000)]);
        l.merge(&mut s2, 520, &[(0x1500, 4)]);
        assert_eq!(l.sessions, 2);
        assert_eq!(l.func(0x1500), Some(&FuncRec { addr: 0x1500, entries: 9, sessions: 2, first: 110, last: 520 }));
        // Coverage counts the sessions that watched each part.
        assert_eq!(
            l.covered,
            [
                Cover { start: 0x1000, end: 0x1800, sessions: 1 },
                Cover { start: 0x1800, end: 0x2000, sessions: 2 },
                Cover { start: 0x2000, end: 0x3000, sessions: 1 },
            ]
        );
        assert_eq!((l.covered_sessions(0x1900), l.covered_sessions(0x2500), l.covered_sessions(0x3000)), (2, 1, 0));
        // The log: one row per session, its levels and entries.
        assert_eq!(
            l.log,
            [
                SessionRec { start: 100, end: 170, levels: vec!["00a_introduction".into(), "mainmenu".into()], entries: 6 },
                SessionRec { start: 500, end: 520, levels: vec![], entries: 4 },
            ]
        );
    }

    #[test]
    fn the_log_keeps_the_latest_sessions_and_the_file_round_trips() {
        let mut l = Ledger::default();
        for i in 0..(KEEP_SESSIONS as u64 + 5) {
            l.merge(&mut Session::new(i + 1, vec![(0, 0x10)]), i + 1, &[(0x4, 1)]);
        }
        assert_eq!(l.sessions, KEEP_SESSIONS as u64 + 5);
        assert_eq!(l.log.len(), KEEP_SESSIONS);
        assert_eq!(l.log[0].start, 6);
        assert_eq!(l.func(0x4).unwrap().sessions, KEEP_SESSIONS as u64 + 5);

        let dir = std::env::temp_dir().join(format!("h2-coverage-ledger-{}", std::process::id()));
        let path = path_in(&dir, "abc");
        assert_eq!(Ledger::load(&path).unwrap(), Ledger::default(), "missing is empty");
        l.save(&path).unwrap();
        assert_eq!(Ledger::load(&path).unwrap(), l);
        assert_eq!(newest_in(&dir_in(&dir)), Some(path.clone()));
        std::fs::write(&path, b"{nope").unwrap();
        assert!(Ledger::load(&path).is_err(), "a damaged file is an error, not an empty ledger");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_image_id_follows_the_lifted_set() {
        assert_eq!(image_id(&[1, 2, 3]), image_id(&[1, 2, 3]));
        assert_ne!(image_id(&[1, 2, 3]), image_id(&[1, 2, 4]));
        assert_eq!(image_id(&[]).len(), 16);
    }

    #[test]
    fn a_recorder_counts_the_spec_and_writes_a_session_on_drop() {
        let mut d = Dispatch::default();
        for a in [0x1000, 0x1100, 0x9000] {
            d.register_generated_rust(a, |_, _, _| Ok(runtime::TransferAbi::stop(0))).unwrap();
        }
        let rt = Runtime::new(Guest::new(), d);
        let home = std::env::temp_dir().join(format!("h2-coverage-rec-{}", std::process::id()));
        let spec = Spec::parse("0x1000-0x2000").unwrap().unwrap();
        let rec = Recorder::start(&rt, &spec, &home).expect("starts");
        assert_eq!(rt.watched_entries(), [0x1000, 0x1100], "only the lifted entries in the range");
        let path = rec.path.clone();
        // An agent that clears the set is undone by the next merge.
        rt.clear_watched_entries();
        drop(rec);
        assert_eq!(rt.watched_entries(), [0x1000, 0x1100]);
        let l = Ledger::load(&path).unwrap();
        assert_eq!((l.sessions, l.functions.len()), (1, 0));
        assert_eq!(l.covered, [Cover { start: 0x1000, end: 0x2000, sessions: 1 }]);
        let _ = std::fs::remove_dir_all(&home);
    }
}
