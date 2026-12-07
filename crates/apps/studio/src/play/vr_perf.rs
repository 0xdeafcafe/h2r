//! The VR **Performance** view's data: the last 60 s of `vr.stream.status`
//! samples, the figures drawn from them, the JSONL record and the copied
//! summary (docs/apps/studio/game-view.md, "Enable VR").
//!
//! * The window fills only while the view is open (the panel touches it
//!   each frame it draws) or a record runs; closed, the poll stays at one
//!   a second and nothing is kept. Open, it polls twice a second.
//! * A record writes each kept sample as one JSON line,
//!   `{"t_ms", "status"}` (the whole `vr.stream.status` reply), to
//!   `<data root>/studio/vr-perf/vr-perf-<unix seconds>.jsonl`.
//! * `game.vr {op: "perf"}` answers [`Perf::view`].
use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agent_proto_vr::{VrStreamStatus, bottleneck};
use serde_json::{Value, json};

/// The rolling window's length.
pub const WINDOW_MS: u64 = 60_000;
/// The poll interval with the view open (the view's ceiling is 2 Hz).
pub const OPEN_POLL: Duration = Duration::from_millis(500);
/// The view counts as open this long after the panel last drew it.
const TOUCH_FOR: Duration = Duration::from_millis(1500);
/// An agent's read keeps the window filling this long.
const WATCH_FOR: Duration = Duration::from_secs(30);

/// One charted figure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    Fps,
    HeadsetFps,
    Latency,
    Mbps,
    Drops,
    Jitter,
    Rtt,
    Cpu,
    Backlog,
}

impl Metric {
    pub const ALL: [Metric; 9] = [
        Metric::Fps,
        Metric::HeadsetFps,
        Metric::Latency,
        Metric::Mbps,
        Metric::Drops,
        Metric::Jitter,
        Metric::Rtt,
        Metric::Cpu,
        Metric::Backlog,
    ];

    /// The key in `game.vr {op: perf}`'s `series`.
    pub fn key(self) -> &'static str {
        match self {
            Metric::Fps => "fps",
            Metric::HeadsetFps => "headset_fps",
            Metric::Latency => "latency_ms",
            Metric::Mbps => "mbps",
            Metric::Drops => "drops_per_s",
            Metric::Jitter => "jitter_stddev_ms",
            Metric::Rtt => "ack_rtt_ms",
            Metric::Cpu => "cpu_percent",
            Metric::Backlog => "backlog_kb",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Metric::Fps => "Game fps",
            Metric::HeadsetFps => "Headset fps",
            Metric::Latency => "Latency",
            Metric::Mbps => "Bitrate",
            Metric::Drops => "Drops",
            Metric::Jitter => "Jitter",
            Metric::Rtt => "Ack round trip",
            Metric::Cpu => "Game CPU",
            Metric::Backlog => "Send backlog",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Metric::Fps | Metric::HeadsetFps => "fps",
            Metric::Latency | Metric::Jitter | Metric::Rtt => "ms",
            Metric::Mbps => "Mbit/s",
            Metric::Drops => "/s",
            Metric::Cpu => "%",
            Metric::Backlog => "KB",
        }
    }

    /// The figure in one status. Latency is pose to photon when the
    /// headset reports its times, else the game's pose to socket median.
    pub fn of(self, s: &VrStreamStatus) -> Option<f32> {
        let p = &s.perf;
        match self {
            Metric::Fps => p.frames.stream_fps,
            Metric::HeadsetFps => p.frames.headset_fps,
            Metric::Latency => p.transport.pose_to_photon_ms.or(s.timing.total.p50),
            Metric::Mbps => p.encoding.actual_mbps,
            Metric::Drops => p.window_age_ms.map(|_| p.frames.dropped_per_s + p.frames.skipped_per_s),
            Metric::Jitter => p.frames.interval_stddev_ms,
            Metric::Rtt => p.transport.ack_rtt_ms.p50,
            Metric::Cpu => p.process.cpu_percent,
            Metric::Backlog => p.window_age_ms.map(|_| p.transport.send_backlog_bytes as f32 / 1024.0),
        }
    }
}

/// Latest, mean, extremes and 95th percentile of a series' present values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    pub latest: f32,
    pub mean: f32,
    pub min: f32,
    pub max: f32,
    pub p95: f32,
}

/// [`Stats`] of a series; `None` when it has no value.
pub fn stats(series: &[Option<f32>]) -> Option<Stats> {
    let latest = series.iter().rev().find_map(|v| *v)?;
    let mut present: Vec<f32> = series.iter().filter_map(|v| *v).collect();
    present.sort_by(f32::total_cmp);
    let mean = present.iter().sum::<f32>() / present.len() as f32;
    Some(Stats {
        latest,
        mean,
        min: present[0],
        max: present[present.len() - 1],
        p95: agent_proto_vr::quantile(&present, 0.95)?,
    })
}

struct Entry {
    t_ms: u64,
    status: VrStreamStatus,
}

struct Recording {
    path: PathBuf,
    file: File,
    lines: u64,
}

/// The rolling window, the record and the view's state.
#[derive(Default)]
pub struct Perf {
    entries: VecDeque<Entry>,
    touched: Option<Instant>,
    watched_until: Option<Instant>,
    epoch: Option<Instant>,
    recording: Option<Recording>,
    /// What the Record and Copy buttons last did.
    pub line: String,
    pub error: bool,
}

impl Perf {
    /// The panel is drawing the view now.
    pub fn touch(&mut self, now: Instant) {
        self.touched = Some(now);
    }

    /// An agent read the window (`game.vr {op: perf}`): it keeps filling
    /// for [`WATCH_FOR`] with no view open.
    pub fn watch(&mut self, now: Instant) {
        self.watched_until = Some(now + WATCH_FOR);
    }

    pub fn is_open(&self, now: Instant) -> bool {
        self.touched.is_some_and(|t| now.saturating_duration_since(t) < TOUCH_FOR) || self.watched_until.is_some_and(|t| now < t)
    }

    /// Whether a status poll is wanted at this rate: the view is open, or
    /// a record is running.
    pub fn wants_fast(&self, now: Instant) -> bool {
        self.is_open(now) || self.recording.is_some()
    }

    pub fn recording(&self) -> Option<&Path> {
        self.recording.as_ref().map(|r| r.path.as_path())
    }

    /// Adds one status when something wants it (the view open or a record
    /// running, VR on); drops what is older than the window. Times count
    /// from the first sample kept.
    pub fn push(&mut self, now: Instant, status: &VrStreamStatus) {
        if !status.on || !self.wants_fast(now) {
            return;
        }
        let epoch = *self.epoch.get_or_insert(now);
        self.push_at(now.saturating_duration_since(epoch).as_millis() as u64, status);
    }

    /// A window already full: `statuses` half a second apart, ending now,
    /// so the polls that follow continue its clock (the frame shots).
    #[cfg(test)]
    pub(crate) fn seed(&mut self, now: Instant, statuses: &[VrStreamStatus]) {
        let span = Duration::from_millis(500 * statuses.len().saturating_sub(1) as u64);
        self.epoch = Some(now.checked_sub(span).unwrap_or(now));
        self.touch(now);
        for (i, s) in statuses.iter().enumerate() {
            self.push_at(i as u64 * 500, s);
        }
    }

    pub(super) fn push_at(&mut self, t_ms: u64, status: &VrStreamStatus) {
        while self.entries.front().is_some_and(|e| t_ms.saturating_sub(e.t_ms) > WINDOW_MS) {
            self.entries.pop_front();
        }
        if let Some(rec) = &mut self.recording {
            let line = json!({"t_ms": t_ms, "status": status});
            if writeln!(rec.file, "{line}").is_ok() {
                rec.lines += 1;
            }
        }
        self.entries.push_back(Entry { t_ms, status: status.clone() });
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn latest(&self) -> Option<&VrStreamStatus> {
        self.entries.back().map(|e| &e.status)
    }

    /// The time of each kept sample, ms on the window's clock.
    pub fn times(&self) -> Vec<u64> {
        self.entries.iter().map(|e| e.t_ms).collect()
    }

    /// One metric across the window, oldest first.
    pub fn series(&self, metric: Metric) -> Vec<Option<f32>> {
        self.entries.iter().map(|e| metric.of(&e.status)).collect()
    }

    /// The slowest stage of the newest status, named with its median.
    pub fn bottleneck_line(&self) -> Option<String> {
        let (stage, ms) = bottleneck(&self.latest()?.timing)?;
        Some(format!("Bottleneck: {stage}, {ms:.1} ms median"))
    }

    /// Starts a record under `data_root`; the newest samples follow it.
    pub fn start_recording(&mut self, data_root: &Path, unix_s: u64) -> Result<PathBuf, String> {
        let dir = data_root.join("studio").join("vr-perf");
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
        let path = dir.join(format!("vr-perf-{unix_s}.jsonl"));
        let file = File::create(&path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        self.recording = Some(Recording { path: path.clone(), file, lines: 0 });
        self.say(format!("Recording to {}", path.display()), false);
        Ok(path)
    }

    /// Ends the record; the line says where it went and how long it is.
    pub fn stop_recording(&mut self) {
        if let Some(rec) = self.recording.take() {
            self.say(format!("Saved {} samples to {}", rec.lines, rec.path.display()), false);
        }
    }

    pub fn say(&mut self, line: impl Into<String>, error: bool) {
        self.line = line.into();
        self.error = error;
    }

    /// The summary the Copy button puts on the clipboard.
    pub fn summary(&self) -> String {
        let Some(latest) = self.latest() else {
            return "VR performance: no samples (turn VR on and open the Performance view)".into();
        };
        let span = self.entries.back().map_or(0, |b| b.t_ms - self.entries.front().map_or(b.t_ms, |f| f.t_ms)) as f32 / 1000.0;
        let mut out = format!("VR performance, last {span:.0} s ({} samples)\n", self.len());
        for m in Metric::ALL {
            match stats(&self.series(m)) {
                Some(s) => out.push_str(&format!(
                    "{}: now {:.1} {u}, mean {:.1}, min {:.1}, max {:.1}, p95 {:.1}\n",
                    m.label(),
                    s.latest,
                    s.mean,
                    s.min,
                    s.max,
                    s.p95,
                    u = m.unit()
                )),
                None => out.push_str(&format!("{}: not reported\n", m.label())),
            }
        }
        let t = &latest.timing;
        out.push_str("Stages, p50/p95 ms:");
        for (name, ms) in [("draw", t.draw), ("gpu", t.gpu), ("readback", t.readback), ("copy", t.copy), ("encode", t.encode), ("send", t.send), ("total", t.total)] {
            match (ms.p50, ms.p95) {
                (Some(a), Some(b)) => out.push_str(&format!(" {name} {a:.1}/{b:.1}")),
                _ => out.push_str(&format!(" {name} -")),
            }
        }
        out.push('\n');
        if let Some(line) = self.bottleneck_line() {
            out.push_str(&line);
            out.push('\n');
        }
        let (e, tr) = (&latest.perf.encoding, &latest.perf.transport);
        out.push_str(&format!(
            "Encoding: {} {}x{} per eye, target {} Mbit/s, {} keyframes, queue {}\n",
            e.codec.as_deref().unwrap_or("-"),
            e.eye_width.map_or("-".into(), |w| w.to_string()),
            e.eye_height.map_or("-".into(), |h| h.to_string()),
            e.target_mbps.map_or("-".into(), |m| format!("{m:.0}")),
            e.keyframes_total,
            e.encoder_queue_depth
        ));
        out.push_str(&format!(
            "Transport: {}, {} stalls, backlog {} KB\n",
            tr.route.as_deref().unwrap_or("-"),
            tr.send_stalls_total,
            tr.send_backlog_bytes / 1024
        ));
        out
    }

    /// `game.vr {op: perf}`'s answer: the window's series (oldest first,
    /// `null` where a figure was not reported), the newest status's perf
    /// block and timing, the bottleneck and the record's path.
    pub fn view(&self) -> Value {
        let series: serde_json::Map<String, Value> = Metric::ALL
            .into_iter()
            .map(|m| (m.key().to_owned(), json!(self.series(m))))
            .collect();
        let stats: serde_json::Map<String, Value> = Metric::ALL
            .into_iter()
            .filter_map(|m| {
                let s = stats(&self.series(m))?;
                Some((m.key().to_owned(), json!({"latest": s.latest, "mean": s.mean, "min": s.min, "max": s.max, "p95": s.p95})))
            })
            .collect();
        json!({
            "window_s": WINDOW_MS / 1000,
            "samples": self.len(),
            "t_ms": self.entries.iter().map(|e| e.t_ms).collect::<Vec<_>>(),
            "series": series,
            "stats": stats,
            "latest": self.latest().map(|s| json!({"perf": s.perf, "timing": s.timing, "stream": s.stream})),
            "bottleneck": self.latest().and_then(|s| bottleneck(&s.timing)).map(|(stage, ms)| json!({"stage": stage, "p50_ms": ms})),
            "recording": self.recording().map(|p| p.display().to_string()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(fps: f32, cpu: f32) -> VrStreamStatus {
        let mut s = VrStreamStatus { on: true, ..Default::default() };
        s.perf.frames.stream_fps = Some(fps);
        s.perf.process.cpu_percent = Some(cpu);
        s
    }

    #[test]
    fn the_window_keeps_sixty_seconds() {
        let mut p = Perf::default();
        for i in 0..=150u64 {
            p.push_at(i * 500, &status(72.0, 100.0));
        }
        // 75 s of samples at 2 Hz: the newest 60 s, both ends included.
        assert_eq!(p.len(), 121);
        assert_eq!(p.entries.front().unwrap().t_ms, 15_000);
    }

    #[test]
    fn a_closed_view_keeps_nothing_and_an_open_one_does() {
        let mut p = Perf::default();
        let now = Instant::now();
        p.push(now, &status(72.0, 1.0));
        assert!(p.is_empty());
        p.touch(now);
        p.push(now, &status(72.0, 1.0));
        assert_eq!(p.len(), 1);
        let later = now + Duration::from_secs(3);
        assert!(!p.is_open(later));
        p.push(later, &status(72.0, 1.0));
        assert_eq!(p.len(), 1, "closed again");
        let mut off = status(72.0, 1.0);
        off.on = false;
        p.touch(later);
        p.push(later, &off);
        assert_eq!(p.len(), 1, "VR off adds none");
    }

    #[test]
    fn an_agent_read_arms_the_window_for_thirty_seconds() {
        let mut p = Perf::default();
        let now = Instant::now();
        p.watch(now);
        assert!(p.is_open(now + Duration::from_secs(29)));
        assert!(!p.is_open(now + Duration::from_secs(31)));
    }

    #[test]
    fn stats_skip_gaps_and_name_the_latest_present_value() {
        let s = stats(&[Some(10.0), None, Some(30.0), Some(20.0), None]).unwrap();
        assert_eq!((s.latest, s.mean, s.min, s.max), (20.0, 20.0, 10.0, 30.0));
        assert!(stats(&[None, None]).is_none());
        assert!(stats(&[]).is_none());
    }

    #[test]
    fn latency_prefers_pose_to_photon_then_the_game_median() {
        let mut s = VrStreamStatus::default();
        assert_eq!(Metric::Latency.of(&s), None);
        s.timing.total.p50 = Some(20.0);
        assert_eq!(Metric::Latency.of(&s), Some(20.0));
        s.perf.transport.pose_to_photon_ms = Some(33.0);
        assert_eq!(Metric::Latency.of(&s), Some(33.0));
    }

    #[test]
    fn the_bottleneck_names_the_slowest_stage() {
        let mut p = Perf::default();
        let mut s = status(72.0, 1.0);
        s.timing.gpu.p50 = Some(3.0);
        s.timing.encode.p50 = Some(8.5);
        p.push_at(0, &s);
        assert_eq!(p.bottleneck_line().as_deref(), Some("Bottleneck: encode, 8.5 ms median"));
        assert_eq!(p.view()["bottleneck"]["stage"], "encode");
    }

    #[test]
    fn a_record_writes_one_line_a_sample_and_the_summary_reads() {
        let dir = std::env::temp_dir().join(format!("h2-vr-perf-test-{}", std::process::id()));
        let mut p = Perf::default();
        let path = p.start_recording(&dir, 7).unwrap();
        assert!(path.ends_with("studio/vr-perf/vr-perf-7.jsonl"));
        p.push_at(0, &status(70.0, 50.0));
        p.push_at(500, &status(72.0, 60.0));
        p.stop_recording();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1]["t_ms"], 500);
        assert_eq!(lines[1]["status"]["perf"]["frames"]["stream_fps"], 72.0);
        assert!(p.line.starts_with("Saved 2 samples"));
        let summary = p.summary();
        assert!(summary.contains("Game fps: now 72.0 fps, mean 71.0"), "{summary}");
        assert!(summary.contains("Headset fps: not reported"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_agent_view_has_a_series_per_metric_with_gaps_as_null() {
        let mut p = Perf::default();
        p.push_at(0, &status(70.0, 5.0));
        p.push_at(500, &VrStreamStatus { on: true, ..Default::default() });
        let v = p.view();
        assert_eq!(v["samples"], 2);
        assert_eq!(v["series"]["fps"], json!([70.0, null]));
        assert_eq!(v["series"].as_object().unwrap().len(), Metric::ALL.len());
        assert_eq!(v["stats"]["fps"]["latest"], 70.0);
        assert!(v["stats"].get("headset_fps").is_none());
        assert_eq!(v["recording"], Value::Null);
    }
}
