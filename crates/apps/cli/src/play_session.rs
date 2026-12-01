//! What a windowed `h2 play` leaves behind (docs/apps/cli/play-session.md):
//! `<data>/logs/play/<unix>-<pid>.log`, everything the process printed,
//! and `<unix>-<pid>.summary.json`: the build, the maps with their time and
//! shown-frame spread, dropped frames, the memory peak and the gap and
//! warning lines by count. The newest [`KEEP`] sessions stay.
//!
//! The file writes happen on helper threads (the stream copiers, and the
//! once-a-second poller that writes the summary every minute), never on the
//! shell's or the game's.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Sessions kept in `logs/play`.
pub const KEEP: usize = 20;
/// Seconds between summary writes while the game runs.
pub const SUMMARY_EVERY: u64 = 60;
/// `H2_PLAY_LOG=0` turns the session files off.
pub const ENV_OFF: &str = "H2_PLAY_LOG";
/// Distinct log lines counted; more are counted under [`OTHER`].
const DISTINCT_MAX: usize = 1000;
const OTHER: &str = "(other distinct lines)";
/// Interval histogram: bins of [`BIN_MS`] up to [`SPAN_MS`].
const BIN_MS: f64 = 0.25;
const SPAN_MS: f64 = 2000.0;
const WORST: usize = 5;
/// Where the time before the first map and between maps goes.
pub const NO_MAP: &str = "(menu)";

/// `<data>/logs/play`.
pub fn dir(data: &Path) -> PathBuf {
    data.join("logs/play")
}

/// A session's file stem, `<unix>-<pid>`.
pub fn stem(unix: u64, pid: u32) -> String {
    format!("{unix}-{pid}")
}

/// `(unix, pid)` from a file name of a session (`.log` or `.summary.json`).
pub fn parse_name(name: &str) -> Option<(u64, u32)> {
    let stem = name.strip_suffix(".summary.json").or_else(|| name.strip_suffix(".log"))?;
    let (unix, pid) = stem.split_once('-')?;
    Some((unix.parse().ok()?, pid.parse().ok()?))
}

/// Deletes the sessions older than the newest `keep` in `dir` (both files
/// of each) and returns the stems it removed. A session counts once however
/// many of its files exist.
pub fn prune(dir: &Path, keep: usize) -> Vec<String> {
    let mut sessions: BTreeMap<(u64, u32), Vec<PathBuf>> = BTreeMap::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if let Some(key) = entry.file_name().to_str().and_then(parse_name) {
            sessions.entry(key).or_default().push(entry.path());
        }
    }
    let old = sessions.len().saturating_sub(keep);
    let mut removed = Vec::new();
    for ((unix, pid), files) in sessions.into_iter().take(old) {
        for f in files {
            let _ = fs::remove_file(f);
        }
        removed.push(stem(unix, pid));
    }
    removed
}

/// The newest `n` sessions in `dir`, newest first, as `(unix, pid)`.
pub fn newest(dir: &Path, n: usize) -> Vec<(u64, u32)> {
    let mut keys: Vec<(u64, u32)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(parse_name))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys.reverse();
    keys.truncate(n);
    keys
}

/// One map's shown-frame spread, from a histogram of the intervals between
/// frames that reached the window.
#[derive(Clone, Debug)]
pub struct MapStats {
    pub name: String,
    pub seconds: f64,
    pub frames: u64,
    pub dropped: u64,
    bins: Vec<u32>,
    worst: Vec<f64>,
}

impl MapStats {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            seconds: 0.0,
            frames: 0,
            dropped: 0,
            bins: vec![0; (SPAN_MS / BIN_MS) as usize],
            worst: Vec::new(),
        }
    }

    /// A new frame, `ms` after the one before it.
    pub fn shown(&mut self, ms: f64) {
        self.frames += 1;
        let bin = ((ms / BIN_MS) as usize).min(self.bins.len() - 1);
        self.bins[bin] += 1;
        if self.worst.len() < WORST || ms > self.worst[WORST - 1] {
            self.worst.push(ms);
            self.worst.sort_by(|a, b| b.total_cmp(a));
            self.worst.truncate(WORST);
        }
    }

    /// The interval at percentile `p` (nearest rank), ms: the upper edge of
    /// its bin. 0 with no frames.
    pub fn percentile_ms(&self, p: f64) -> f64 {
        if self.frames == 0 {
            return 0.0;
        }
        let rank = ((p / 100.0 * self.frames as f64).ceil() as u64).clamp(1, self.frames);
        let mut seen = 0u64;
        for (i, n) in self.bins.iter().enumerate() {
            seen += u64::from(*n);
            if seen >= rank {
                return (i + 1) as f64 * BIN_MS;
            }
        }
        SPAN_MS
    }

    pub fn summary(&self) -> MapSummary {
        let ms = |p| self.percentile_ms(p);
        let fps = |ms: f64| if ms > 0.0 { (1000.0 / ms * 10.0).round() / 10.0 } else { 0.0 };
        MapSummary {
            map: self.name.clone(),
            seconds: (self.seconds * 10.0).round() / 10.0,
            frames: self.frames,
            dropped: self.dropped,
            p50_ms: ms(50.0),
            p95_ms: ms(95.0),
            p99_ms: ms(99.0),
            fps_p50: fps(ms(50.0)),
            fps_p95: fps(ms(95.0)),
            fps_p99: fps(ms(99.0)),
            worst_ms: self.worst.iter().map(|w| (w * 10.0).round() / 10.0).collect(),
        }
    }
}

/// A map's line in the summary file. `fps_pN` is the rate of the frame
/// interval at percentile N, so `fps_p99` is the slow tail.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MapSummary {
    pub map: String,
    pub seconds: f64,
    pub frames: u64,
    pub dropped: u64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub fps_p50: f64,
    pub fps_p95: f64,
    pub fps_p99: f64,
    /// The longest intervals between shown frames, ms, longest first.
    pub worst_ms: Vec<f64>,
}

/// A distinct log line and how often it appeared.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    pub line: String,
    pub count: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub commit: String,
    pub pid: u32,
    pub started_unix: u64,
    pub updated_unix: u64,
    /// False in a summary the periodic write left (the game may have crashed).
    pub ended: bool,
    pub seconds: f64,
    pub maps: Vec<MapSummary>,
    pub dropped_frames: u64,
    pub mem_peak_bytes: u64,
    pub gaps: u64,
    pub warns: u64,
    /// Distinct gap lines, most frequent first.
    pub gap_lines: Vec<Issue>,
    /// Distinct warning and error lines, most frequent first.
    pub warn_lines: Vec<Issue>,
}

impl Summary {
    /// The headline `h2 lab player-data` prints.
    pub fn headline(&self) -> String {
        use std::fmt::Write as _;
        let mut out = format!(
            "{}-{} commit {} {:.0}s{}  mem peak {} MB  dropped {}  gaps {} warns {}\n",
            self.started_unix,
            self.pid,
            self.commit.chars().take(10).collect::<String>(),
            self.seconds,
            if self.ended { "" } else { " (no clean exit)" },
            self.mem_peak_bytes >> 20,
            self.dropped_frames,
            self.gaps,
            self.warns,
        );
        for m in &self.maps {
            let _ = writeln!(
                out,
                "  {:<14} {:>6.0}s  shown fps p50 {:.1} p99 {:.1}  worst {} ms  dropped {}",
                m.map,
                m.seconds,
                m.fps_p50,
                m.fps_p99,
                m.worst_ms.iter().take(3).map(|w| format!("{w:.0}")).collect::<Vec<_>>().join("/"),
                m.dropped
            );
        }
        for i in self.gap_lines.iter().take(5) {
            let _ = writeln!(out, "  gap x{} {}", i.count, i.line);
        }
        out
    }
}

/// Counts of lines by distinct text.
#[derive(Default)]
struct Lines {
    counts: BTreeMap<String, u64>,
    total: u64,
}

impl Lines {
    fn add(&mut self, line: &str) {
        self.total += 1;
        let key = if self.counts.contains_key(line) || self.counts.len() < DISTINCT_MAX {
            line
        } else {
            OTHER
        };
        *self.counts.entry(key.to_owned()).or_default() += 1;
    }

    fn top(&self) -> Vec<Issue> {
        let mut v: Vec<Issue> =
            self.counts.iter().map(|(line, count)| Issue { line: line.clone(), count: *count }).collect();
        v.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.line.cmp(&b.line)));
        v
    }
}

/// The session's running numbers.
#[derive(Default)]
pub struct State {
    commit: String,
    pid: u32,
    started_unix: u64,
    maps: Vec<MapStats>,
    current: usize,
    last_shown: Option<Duration>,
    dropped_seen: u64,
    gaps: Lines,
    warns: Lines,
}

impl State {
    pub fn new(commit: &str, pid: u32, started_unix: u64) -> Self {
        Self {
            commit: commit.to_owned(),
            pid,
            started_unix,
            maps: vec![MapStats::new(NO_MAP)],
            ..Self::default()
        }
    }

    /// The map the game is on now; its numbers get the frames that follow.
    pub fn set_map(&mut self, name: Option<&str>) {
        let name = name.unwrap_or(NO_MAP);
        self.current = match self.maps.iter().position(|m| m.name == name) {
            Some(i) => i,
            None => {
                self.maps.push(MapStats::new(name));
                self.maps.len() - 1
            }
        };
    }

    /// Wall time passed on the current map.
    pub fn elapsed(&mut self, seconds: f64) {
        self.maps[self.current].seconds += seconds;
    }

    /// The shell showed a frame at `at` on its clock.
    pub fn shown(&mut self, at: Duration) {
        if let Some(last) = self.last_shown.replace(at) {
            self.maps[self.current].shown(at.saturating_sub(last).as_secs_f64() * 1e3);
        }
    }

    /// Frames dropped over the run so far.
    pub fn dropped(&mut self, total: u64) {
        let new = total.saturating_sub(self.dropped_seen);
        self.dropped_seen = self.dropped_seen.max(total);
        self.maps[self.current].dropped += new;
    }

    /// One log line: target `gap` counts as a gap, other `error` and `warn`
    /// lines as warnings.
    pub fn line(&mut self, level: &str, target: &str, message: &str) {
        let text = format!("{target}: {message}");
        if target == "gap" {
            self.gaps.add(&text);
        } else if matches!(level, "warn" | "error") {
            self.warns.add(&text);
        }
    }

    pub fn summary(&self, now_unix: u64, mem_peak_bytes: u64, ended: bool) -> Summary {
        Summary {
            commit: self.commit.clone(),
            pid: self.pid,
            started_unix: self.started_unix,
            updated_unix: now_unix,
            ended,
            seconds: now_unix.saturating_sub(self.started_unix) as f64,
            maps: self.maps.iter().filter(|m| m.frames > 0 || m.seconds >= 1.0).map(MapStats::summary).collect(),
            dropped_frames: self.dropped_seen,
            mem_peak_bytes,
            gaps: self.gaps.total,
            warns: self.warns.total,
            gap_lines: self.gaps.top(),
            warn_lines: self.warns.top(),
        }
    }
}

/// Writes `summary` beside the log atomically.
pub fn write_summary(dir: &Path, stem: &str, summary: &Summary) -> std::io::Result<()> {
    let tmp = dir.join(format!("{stem}.summary.json.tmp"));
    fs::write(&tmp, serde_json::to_vec_pretty(summary)?)?;
    fs::rename(tmp, dir.join(format!("{stem}.summary.json")))
}

/// Removes ANSI colour sequences from a copy of the console's text.
pub fn strip_ansi(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] == 0x1b && text.get(i + 1) == Some(&b'[') {
            i += 2;
            while i < text.len() && !(0x40..=0x7e).contains(&text[i]) {
                i += 1;
            }
            i += 1;
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

type SharedFile = Arc<Mutex<std::io::BufWriter<fs::File>>>;
type Stop = Arc<(Mutex<bool>, Condvar)>;

/// A running session: end it with [`Session::finish`].
pub struct Session {
    state: Arc<Mutex<State>>,
    dir: PathBuf,
    stem: String,
    stop: Stop,
    poller: Option<std::thread::JoinHandle<()>>,
    #[cfg(unix)]
    tee: Vec<tee::Tee>,
}

fn unix_now() -> u64 {
    timeline::host_clock::system_now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Starts the session files for this process under `data`, unless
/// `H2_PLAY_LOG=0`. A directory or file that cannot be made is said on
/// stderr and the game plays on without.
pub fn start(data: &Path, commit: &str) -> Option<Session> {
    if std::env::var(ENV_OFF).is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false")) {
        return None;
    }
    let dir = dir(data);
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("play log: {}: {e}; no session files", dir.display());
        return None;
    }
    let (unix, pid) = (unix_now(), std::process::id());
    let stem = stem(unix, pid);
    // Before the new files exist, so this session is one of the kept.
    prune(&dir, KEEP - 1);
    let file = match fs::File::create(dir.join(format!("{stem}.log"))) {
        Ok(f) => Arc::new(Mutex::new(std::io::BufWriter::new(f))),
        Err(e) => {
            eprintln!("play log: {stem}.log: {e}; no session files");
            return None;
        }
    };
    let state = Arc::new(Mutex::new(State::new(commit, pid, unix)));
    let observed = Arc::clone(&state);
    app::observe_frames(move |ev| {
        let mut s = observed.lock().unwrap_or_else(|e| e.into_inner());
        match ev {
            app::FrameEvent::Shown(at) => s.shown(at),
            app::FrameEvent::Dropped(n) => s.dropped(n),
        }
    });
    #[cfg(unix)]
    let tee = tee::start(&file);
    #[cfg(unix)]
    let teed = !tee.is_empty();
    #[cfg(not(unix))]
    let teed = false;
    let stop: Stop = Arc::default();
    let poller = {
        let (state, file, stop, dir, stem) =
            (Arc::clone(&state), Arc::clone(&file), Arc::clone(&stop), dir.clone(), stem.clone());
        std::thread::Builder::new()
            .name("play-session".into())
            .spawn(move || poll(&state, &file, &stop, &dir, &stem, teed))
            .ok()
    };
    Some(Session {
        state,
        dir,
        stem,
        stop,
        poller,
        #[cfg(unix)]
        tee,
    })
}

fn poll(state: &Mutex<State>, file: &SharedFile, stop: &Stop, dir: &Path, stem: &str, teed: bool) {
    use std::io::Write as _;
    let ring = logging::ring();
    let mut since = 0;
    let mut last = std::time::Instant::now();
    let mut last_summary = last;
    loop {
        {
            let (flag, cv) = &**stop;
            let guard = flag.lock().unwrap_or_else(|e| e.into_inner());
            let (guard, _) = cv
                .wait_timeout_while(guard, Duration::from_secs(1), |stopped| !*stopped)
                .unwrap_or_else(|e| e.into_inner());
            if *guard {
                return;
            }
        }
        let now = std::time::Instant::now();
        let (map, _) = mem_watch::game_context();
        let mut text = String::new();
        loop {
            let reply = ring.read(&logging::ring::Query { since: Some(since), ..Default::default() });
            since = reply.next;
            let n = reply.entries.len();
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            for e in &reply.entries {
                s.line(&e.level, &e.target, &e.message);
                // With the console copied, these are in the file already.
                if !teed {
                    text.push_str(&format!("{:>8}ms {} {}: {}\n", e.ms, e.level, e.target, e.message));
                }
            }
            drop(s);
            if n < logging::ring::LIMIT {
                break;
            }
        }
        {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            // The time since the last look belongs to the map before this one.
            s.elapsed(now.duration_since(last).as_secs_f64());
            s.set_map(map.as_deref());
        }
        last = now;
        if !text.is_empty() {
            let _ = file.lock().unwrap_or_else(|e| e.into_inner()).write_all(text.as_bytes());
        }
        if now.duration_since(last_summary).as_secs() >= SUMMARY_EVERY {
            last_summary = now;
            let _ = file.lock().unwrap_or_else(|e| e.into_inner()).flush();
            write(state, dir, stem, false);
        }
    }
}

fn write(state: &Mutex<State>, dir: &Path, stem: &str, ended: bool) {
    let peak = mem_watch::snapshot().peak_bytes;
    let summary = state.lock().unwrap_or_else(|e| e.into_inner()).summary(unix_now(), peak, ended);
    if let Err(e) = write_summary(dir, stem, &summary) {
        eprintln!("play log: {stem}.summary.json: {e}");
    }
}

impl Session {
    /// The game is over: the console goes back to what it was, the poller
    /// stops and the final summary is written.
    pub fn finish(mut self) {
        #[cfg(unix)]
        for t in self.tee.drain(..) {
            t.restore();
        }
        {
            let (flag, cv) = &*self.stop;
            *flag.lock().unwrap_or_else(|e| e.into_inner()) = true;
            cv.notify_all();
        }
        if let Some(p) = self.poller.take() {
            let _ = p.join();
        }
        write(&self.state, &self.dir, &self.stem, true);
    }
}

#[cfg(unix)]
mod tee {
    //! Copies fd 1 and fd 2 into the log file: each is replaced by a pipe
    //! whose reader writes the original and the file.

    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::FromRawFd;

    use super::SharedFile;

    pub struct Tee {
        fd: i32,
        saved: i32,
    }

    impl Tee {
        /// Puts the console back on the descriptor.
        pub fn restore(self) {
            // SAFETY: `saved` is this tee's own duplicate of the console.
            unsafe {
                libc::dup2(self.saved, self.fd);
            }
        }
    }

    pub fn start(file: &SharedFile) -> Vec<Tee> {
        [1, 2].into_iter().filter_map(|fd| one(fd, file)).collect()
    }

    fn one(fd: i32, file: &SharedFile) -> Option<Tee> {
        let mut ends = [0i32; 2];
        // SAFETY: plain libc calls on descriptors this function owns; each
        // is closed or handed to a `File` that closes it.
        unsafe {
            if libc::pipe(ends.as_mut_ptr()) != 0 {
                return None;
            }
            let saved = libc::dup(fd);
            let copy = libc::dup(fd);
            if saved < 0 || copy < 0 || libc::dup2(ends[1], fd) < 0 {
                for f in [ends[0], ends[1], saved, copy] {
                    if f >= 0 {
                        libc::close(f);
                    }
                }
                return None;
            }
            libc::close(ends[1]);
            let (mut from, mut to) = (File::from_raw_fd(ends[0]), File::from_raw_fd(copy));
            let file = std::sync::Arc::clone(file);
            let spawned = std::thread::Builder::new().name(format!("play-log-{fd}")).spawn(move || {
                let mut buf = [0u8; 16 << 10];
                while let Ok(n) = from.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let _ = to.write_all(&buf[..n]);
                    let mut f = file.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = f.write_all(&super::strip_ansi(&buf[..n]));
                    let _ = f.flush();
                }
            });
            if spawned.is_err() {
                libc::dup2(saved, fd);
                return None;
            }
            Some(Tee { fd, saved })
        }
    }
}

#[cfg(test)]
mod tests;
