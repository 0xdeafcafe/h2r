//! Per-thread CPU of this process, grouped by thread name: the view behind
//! the game's `host.threads` and Studio's `studio.threads`
//! (docs/extensions/agent/agent-api-host.md, "host.threads").
//!
//! [`snapshot`] reads every thread's CPU time (macOS `proc_pidinfo`, Linux
//! `/proc/self/task`); [`Report::between`] turns two snapshots into the
//! rows. Other platforms have no snapshot.

use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

/// The name given to threads that have none.
pub const UNNAMED: &str = "(unnamed)";
/// Rows below this share of one core are left out.
pub const MIN_PERCENT: f64 = 0.1;
/// The window a call takes when it names none.
pub const DEFAULT_WINDOW_MS: u64 = 1000;
/// The longest window a call may take.
pub const MAX_WINDOW_MS: u64 = 10_000;

/// One thread's CPU time (user plus system) at a [`Snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadCpu {
    /// The kernel's id for the thread; stable for its life.
    pub id: u64,
    /// Its name; empty when it has none.
    pub name: String,
    /// CPU nanoseconds since the thread started.
    pub cpu_ns: u64,
}

/// Every thread's CPU time, and the process's, at one moment.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub at: Instant,
    pub threads: Vec<ThreadCpu>,
    /// The whole process's CPU nanoseconds (includes threads that ended).
    pub process_ns: Option<u64>,
}

/// One thread name's row.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub name: String,
    /// Threads of this name alive at the end of the window.
    pub count: usize,
    /// CPU over the window; 100 is one fully used core.
    pub cpu_percent: f64,
    /// CPU milliseconds spent in the window.
    pub cpu_ms: f64,
}

/// The CPU between two snapshots.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// The wall time between the snapshots, in milliseconds.
    pub window_ms: u64,
    /// The whole process over the window; 100 is one core. `null` where the
    /// host has no process clock.
    pub process_cpu_percent: Option<f64>,
    /// Costliest first; rows under [`MIN_PERCENT`] are dropped.
    pub threads: Vec<Row>,
}

fn round(v: f64, places: i32) -> f64 {
    let k = 10f64.powi(places);
    (v * k).round() / k
}

impl Report {
    /// What the threads cost from `prev` to `next`. A thread only in `next`
    /// counts from zero; one only in `prev` has ended and counts nothing.
    pub fn between(prev: &Snapshot, next: &Snapshot) -> Report {
        let secs = next.at.saturating_duration_since(prev.at).as_secs_f64();
        let percent = |ns: u64| if secs > 0.0 { ns as f64 / 1e7 / secs } else { 0.0 };
        let mut rows: Vec<Row> = Vec::new();
        let mut cpu_ns: Vec<u64> = Vec::new();
        for t in &next.threads {
            let before = prev
                .threads
                .iter()
                .find(|p| p.id == t.id)
                .map_or(0, |p| p.cpu_ns);
            let spent = t.cpu_ns.saturating_sub(before);
            let name = if t.name.is_empty() { UNNAMED } else { t.name.as_str() };
            match rows.iter().position(|r| r.name == name) {
                Some(i) => {
                    rows[i].count += 1;
                    cpu_ns[i] += spent;
                }
                None => {
                    rows.push(Row { name: name.to_owned(), count: 1, cpu_percent: 0.0, cpu_ms: 0.0 });
                    cpu_ns.push(spent);
                }
            }
        }
        let mut keep: Vec<(u64, Row)> = rows
            .into_iter()
            .zip(cpu_ns)
            .filter(|(_, ns)| percent(*ns) >= MIN_PERCENT)
            .map(|(r, ns)| (ns, r))
            .collect();
        // Costliest first; equal cost in name order so the answer is stable.
        keep.sort_by(|(a, ra), (b, rb)| b.cmp(a).then_with(|| ra.name.cmp(&rb.name)));
        let threads = keep
            .into_iter()
            .map(|(ns, mut r)| {
                r.cpu_percent = round(percent(ns), 2);
                r.cpu_ms = round(ns as f64 / 1e6, 2);
                r
            })
            .collect();
        let process_ns = next.process_ns.zip(prev.process_ns).map(|(n, p)| n.saturating_sub(p));
        Report {
            window_ms: (secs * 1000.0).round() as u64,
            process_cpu_percent: process_ns.map(|ns| round(percent(ns), 2)),
            threads,
        }
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// The window a call asks for: `{"window_ms": N}`, or none for the default.
pub fn parse_window(params: &Value) -> Result<Duration, String> {
    let obj = match params {
        Value::Null => return Ok(Duration::from_millis(DEFAULT_WINDOW_MS)),
        Value::Object(o) => o,
        other => return Err(format!("expected an object, not {other}")),
    };
    if let Some(k) = obj.keys().find(|k| *k != "window_ms") {
        return Err(format!("unknown param {k}; only window_ms is taken"));
    }
    match obj.get("window_ms") {
        None | Some(Value::Null) => Ok(Duration::from_millis(DEFAULT_WINDOW_MS)),
        Some(v) => match v.as_u64() {
            Some(ms) if (1..=MAX_WINDOW_MS).contains(&ms) => Ok(Duration::from_millis(ms)),
            _ => Err(format!("window_ms is 1 to {MAX_WINDOW_MS}, not {v}")),
        },
    }
}

/// Takes a snapshot, waits `window` on the calling thread, takes another.
/// `None` where the host cannot list its threads.
pub fn measure(window: Duration) -> Option<Report> {
    let a = snapshot()?;
    std::thread::sleep(window);
    let b = snapshot()?;
    Some(Report::between(&a, &b))
}

/// Every thread's CPU time now; `None` where the host cannot list them.
pub fn snapshot() -> Option<Snapshot> {
    let threads = sys::threads()?;
    Some(Snapshot {
        at: Instant::now(),
        threads,
        process_ns: timeline::host::process_cpu_ns(),
    })
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod sys {
    use super::ThreadCpu;
    use std::ffi::c_void;

    unsafe extern "C" {
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut c_void, size: i32) -> i32;
        fn getpid() -> i32;
    }

    const PROC_PIDLISTTHREADS: i32 = 6;
    const PROC_PIDTHREADINFO: i32 = 5;

    /// `struct proc_threadinfo` (sys/proc_info.h): CPU times in ns.
    #[repr(C)]
    struct ProcThreadInfo {
        user_time: u64,
        system_time: u64,
        cpu_usage: i32,
        policy: i32,
        run_state: i32,
        flags: i32,
        sleep_time: i32,
        cur_pri: i32,
        priority: i32,
        max_priority: i32,
        name: [u8; 64],
    }

    pub fn threads() -> Option<Vec<ThreadCpu>> {
        // SAFETY: no arguments.
        let pid = unsafe { getpid() };
        // The id list grows until it fits with room to spare.
        let mut ids = vec![0u64; 256];
        loop {
            // SAFETY: the buffer is `ids.len() * 8` bytes, which the call is told.
            let got = unsafe {
                proc_pidinfo(
                    pid,
                    PROC_PIDLISTTHREADS,
                    0,
                    ids.as_mut_ptr().cast(),
                    (ids.len() * 8) as i32,
                )
            };
            if got <= 0 {
                return None;
            }
            if (got as usize) < ids.len() * 8 {
                ids.truncate(got as usize / 8);
                break;
            }
            ids = vec![0u64; ids.len() * 2];
        }
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            // SAFETY: an all-zero plain-data struct of the size the call fills.
            let mut info: ProcThreadInfo = unsafe { std::mem::zeroed() };
            let size = std::mem::size_of::<ProcThreadInfo>() as i32;
            let n = unsafe {
                proc_pidinfo(pid, PROC_PIDTHREADINFO, id, (&raw mut info).cast(), size)
            };
            // A thread that ended since the list is skipped.
            if n < size {
                continue;
            }
            let len = info.name.iter().position(|&b| b == 0).unwrap_or(info.name.len());
            out.push(ThreadCpu {
                id,
                name: String::from_utf8_lossy(&info.name[..len]).into_owned(),
                cpu_ns: info.user_time.saturating_add(info.system_time),
            });
        }
        Some(out)
    }
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod sys {
    use super::ThreadCpu;

    unsafe extern "C" {
        fn sysconf(name: i32) -> i64;
    }
    const SC_CLK_TCK: i32 = 2;

    pub fn threads() -> Option<Vec<ThreadCpu>> {
        // SAFETY: a plain query with no pointers.
        let hz = unsafe { sysconf(SC_CLK_TCK) }.max(1) as u64;
        let mut out = Vec::new();
        for entry in std::fs::read_dir("/proc/self/task").ok()?.flatten() {
            let Some(id) = entry.file_name().to_str().and_then(|s| s.parse::<u64>().ok()) else {
                continue;
            };
            let dir = entry.path();
            // A thread that ended since the listing has no files.
            let Ok(stat) = std::fs::read_to_string(dir.join("stat")) else {
                continue;
            };
            let Some(ticks) = parse_stat_ticks(&stat) else {
                continue;
            };
            let name = std::fs::read_to_string(dir.join("comm"))
                .map(|s| s.trim_end_matches('\n').to_owned())
                .unwrap_or_default();
            out.push(ThreadCpu { id, name, cpu_ns: ticks * (1_000_000_000 / hz) });
        }
        Some(out)
    }

    /// utime plus stime (fields 14 and 15) of a `/proc/<pid>/task/<tid>/stat`
    /// line. The name in field 2 may hold spaces and parentheses, so the
    /// fields are counted after its last `)`.
    pub(super) fn parse_stat_ticks(stat: &str) -> Option<u64> {
        let rest = &stat[stat.rfind(')')? + 1..];
        let mut f = rest.split_whitespace();
        let utime: u64 = f.nth(11)?.parse().ok()?;
        let stime: u64 = f.next()?.parse().ok()?;
        Some(utime + stime)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod sys {
    use super::ThreadCpu;

    pub fn threads() -> Option<Vec<ThreadCpu>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn t(id: u64, name: &str, ms: u64) -> ThreadCpu {
        ThreadCpu { id, name: name.into(), cpu_ns: ms * 1_000_000 }
    }

    fn snap(at: Instant, threads: Vec<ThreadCpu>, process_ms: u64) -> Snapshot {
        Snapshot { at, threads, process_ns: Some(process_ms * 1_000_000) }
    }

    #[test]
    fn groups_by_name_sorts_costliest_first_and_drops_the_idle() {
        let t0 = Instant::now();
        let a = snap(
            t0,
            vec![t(1, "game", 100), t(2, "worker", 10), t(3, "worker", 10), t(4, "", 0), t(5, "idle", 5)],
            200,
        );
        let b = snap(
            t0 + Duration::from_secs(1),
            vec![
                t(1, "game", 600),
                t(2, "worker", 110),
                t(3, "worker", 60),
                t(4, "", 200),
                t(5, "idle", 5),
                // New since the first snapshot: counts from zero.
                t(6, "worker", 40),
            ],
            1100,
        );
        let r = Report::between(&a, &b);
        assert_eq!(r.window_ms, 1000);
        assert_eq!(r.process_cpu_percent, Some(90.0));
        let names: Vec<_> = r.threads.iter().map(|x| x.name.as_str()).collect();
        // game 500 ms, worker 100+50+40 = 190 ms, unnamed 200 ms; idle 0.
        assert_eq!(names, ["game", UNNAMED, "worker"]);
        assert_eq!(r.threads[0].cpu_percent, 50.0);
        assert_eq!(r.threads[0].cpu_ms, 500.0);
        assert_eq!(r.threads[0].count, 1);
        assert_eq!(r.threads[1].cpu_percent, 20.0);
        assert_eq!(r.threads[2].count, 3);
        assert_eq!(r.threads[2].cpu_percent, 19.0);
    }

    #[test]
    fn percent_scales_with_the_window_and_small_rows_drop_at_a_tenth() {
        let t0 = Instant::now();
        let a = snap(t0, vec![t(1, "a", 0), t(2, "b", 0), t(3, "c", 0)], 0);
        // 2 s window: a 400 ms = 20%, b 2 ms = 0.1%, c 1 ms = 0.05% (dropped).
        let b = snap(t0 + Duration::from_secs(2), vec![t(1, "a", 400), t(2, "b", 2), t(3, "c", 1)], 403);
        let r = Report::between(&a, &b);
        assert_eq!(r.window_ms, 2000);
        let rows: Vec<_> = r.threads.iter().map(|x| (x.name.as_str(), x.cpu_percent)).collect();
        assert_eq!(rows, [("a", 20.0), ("b", 0.1)]);
        assert_eq!(r.process_cpu_percent, Some(20.15));
    }

    #[test]
    fn an_ended_thread_counts_nothing_and_no_process_clock_is_null() {
        let t0 = Instant::now();
        let a = snap(t0, vec![t(1, "gone", 900)], 900);
        let mut b = snap(t0 + Duration::from_secs(1), vec![t(2, "new", 0)], 900);
        b.process_ns = None;
        let r = Report::between(&a, &b);
        assert!(r.threads.is_empty());
        assert_eq!(r.process_cpu_percent, None);
        assert_eq!(r.to_value()["process_cpu_percent"], Value::Null);
    }

    #[test]
    fn the_window_param_defaults_and_is_bounded() {
        assert_eq!(parse_window(&Value::Null), Ok(Duration::from_millis(1000)));
        assert_eq!(parse_window(&json!({})), Ok(Duration::from_millis(1000)));
        assert_eq!(parse_window(&json!({"window_ms": 250})), Ok(Duration::from_millis(250)));
        assert_eq!(parse_window(&json!({"window_ms": 10000})), Ok(Duration::from_millis(10_000)));
        for bad in [json!({"window_ms": 0}), json!({"window_ms": 10001}), json!({"window_ms": "1"}), json!({"x": 1}), json!(3)] {
            assert!(parse_window(&bad).is_err(), "{bad}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stat_line_with_a_hostile_name_gives_utime_plus_stime() {
        let line = "42 (a) b (c)) S 1 2 3 4 5 6 7 8 9 10 11 150 25 0 0 20 0 1 0 100 1000 200";
        assert_eq!(sys::parse_stat_ticks(line), Some(175));
        assert_eq!(sys::parse_stat_ticks("garbage"), None);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn this_process_lists_a_thread_it_names() {
        let (stop, parked) = std::sync::mpsc::channel::<()>();
        let (ready, started) = std::sync::mpsc::channel::<()>();
        // 15 characters at most: Linux truncates a comm to that.
        let handle = std::thread::Builder::new()
            .name("h2-thr-probe".into())
            .spawn(move || {
                ready.send(()).unwrap();
                let _ = parked.recv();
            })
            .unwrap();
        started.recv().unwrap();
        let snap = snapshot().expect("this host lists its threads");
        assert!(snap.threads.iter().any(|x| x.name == "h2-thr-probe"), "{:?}", snap.threads);
        assert!(snap.process_ns.is_some());
        let r = measure(Duration::from_millis(20)).unwrap();
        assert!(r.window_ms >= 20);
        stop.send(()).unwrap();
        handle.join().unwrap();
    }
}
