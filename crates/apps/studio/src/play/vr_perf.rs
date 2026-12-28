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
//! * `vr.editor.perf` reads a saved record back with no game ([`recordings`],
//!   [`load`]): a [`Perf`] that keeps the whole record, not the last 60 s.
//! * Three frame rates are three figures: the game's stereo draw, the
//!   stream's units on the socket and the headset's receipts.
//! * The eye wire's `one_way` starts at the frame's send on the Mac, so it
//!   overlaps the `send` stage and is never added to the stages.
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agent_proto_vr::{VrPerfWire, VrStageMs, VrStreamStatus, bottleneck};
use serde_json::{Value, json};

/// The rolling window's length.
pub const WINDOW_MS: u64 = 60_000;
/// The poll interval with the view open (the view's ceiling is 2 Hz).
pub const OPEN_POLL: Duration = Duration::from_millis(500);
/// The view counts as open this long after the panel last drew it.
const TOUCH_FOR: Duration = Duration::from_millis(1500);
/// An agent's read keeps the window filling this long.
const WATCH_FOR: Duration = Duration::from_secs(30);
/// The largest record [`load`] reads.
pub const MAX_RECORD_BYTES: u64 = 64 << 20;
/// The most samples [`load`] takes: two hours at the open view's rate.
pub const MAX_RECORD_SAMPLES: usize = 14_400;
/// The most records [`recordings`] lists.
pub const MAX_LISTED: usize = 500;

/// One charted figure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    GameFps,
    StreamFps,
    HeadsetFps,
    Latency,
    PhotonMeasured,
    PhotonMeasuredP95,
    PhotonEstimate,
    Mbps,
    Drops,
    Jitter,
    Rtt,
    Cpu,
    Backlog,
    EncodeQueue,
    EncodeWork,
    OneWay,
    OneWayP95,
    AppQueue,
    Decode,
    DecodeP95,
    Display,
    DisplayP95,
}

impl Metric {
    pub const ALL: [Metric; 22] = [
        Metric::GameFps,
        Metric::StreamFps,
        Metric::HeadsetFps,
        Metric::Latency,
        Metric::PhotonMeasured,
        Metric::PhotonMeasuredP95,
        Metric::PhotonEstimate,
        Metric::Mbps,
        Metric::Drops,
        Metric::Jitter,
        Metric::Rtt,
        Metric::Cpu,
        Metric::Backlog,
        Metric::EncodeQueue,
        Metric::EncodeWork,
        Metric::OneWay,
        Metric::OneWayP95,
        Metric::AppQueue,
        Metric::Decode,
        Metric::DecodeP95,
        Metric::Display,
        Metric::DisplayP95,
    ];

    /// The figures [`Perf::summary`] gives a line of their own; the stage
    /// figures are on its stage lines, from the newest window.
    const SUMMED: [Metric; 9] = [
        Metric::GameFps,
        Metric::StreamFps,
        Metric::HeadsetFps,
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
            Metric::GameFps => "game_fps",
            Metric::StreamFps => "stream_fps",
            Metric::HeadsetFps => "headset_fps",
            Metric::Latency => "latency_ms",
            Metric::PhotonMeasured => "pose_to_display_measured_ms",
            Metric::PhotonMeasuredP95 => "pose_to_display_measured_p95_ms",
            Metric::PhotonEstimate => "pose_to_display_estimate_ms",
            Metric::Mbps => "mbps",
            Metric::Drops => "drops_per_s",
            Metric::Jitter => "jitter_stddev_ms",
            Metric::Rtt => "ack_rtt_ms",
            Metric::Cpu => "cpu_percent",
            Metric::Backlog => "backlog_kb",
            Metric::EncodeQueue => "encode_queue_ms",
            Metric::EncodeWork => "encode_work_ms",
            Metric::OneWay => "one_way_ms",
            Metric::OneWayP95 => "one_way_p95_ms",
            Metric::AppQueue => "app_queue_ms",
            Metric::Decode => "decode_ms",
            Metric::DecodeP95 => "decode_p95_ms",
            Metric::Display => "display_ms",
            Metric::DisplayP95 => "display_p95_ms",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Metric::GameFps => "Game fps",
            Metric::StreamFps => "Stream fps",
            Metric::HeadsetFps => "Headset fps",
            Metric::Latency => "Latency",
            Metric::PhotonMeasured => "Pose to display, measured",
            Metric::PhotonMeasuredP95 => "Pose to display, measured p95",
            Metric::PhotonEstimate => "Pose to display, estimate",
            Metric::Mbps => "Bitrate",
            Metric::Drops => "Drops",
            Metric::Jitter => "Jitter",
            Metric::Rtt => "Ack round trip",
            Metric::Cpu => "Game CPU",
            Metric::Backlog => "Send backlog",
            Metric::EncodeQueue => "Encoder queue",
            Metric::EncodeWork => "Encoder work",
            Metric::OneWay => "One way",
            Metric::OneWayP95 => "One way p95",
            Metric::AppQueue => "Decoder queue",
            Metric::Decode => "Decode",
            Metric::DecodeP95 => "Decode p95",
            Metric::Display => "Display",
            Metric::DisplayP95 => "Display p95",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Metric::GameFps | Metric::StreamFps | Metric::HeadsetFps => "fps",
            Metric::Mbps => "Mbit/s",
            Metric::Drops => "/s",
            Metric::Cpu => "%",
            Metric::Backlog => "KB",
            _ => "ms",
        }
    }

    /// The figure in one status. Latency is the headset's measured pose to
    /// display, else the estimate, else the game's pose to socket median
    /// ([`LatencySource`]).
    pub fn of(self, s: &VrStreamStatus) -> Option<f32> {
        let p = &s.perf;
        match self {
            Metric::GameFps => p.frames.game_fps,
            Metric::StreamFps => p.frames.stream_fps,
            Metric::HeadsetFps => p.frames.headset_fps,
            Metric::Latency => latency(s).map(|(ms, _)| ms),
            Metric::PhotonMeasured => p.wire.pose_to_photon_ms.p50,
            Metric::PhotonMeasuredP95 => p.wire.pose_to_photon_ms.p95,
            Metric::PhotonEstimate => p.transport.pose_to_photon_ms,
            Metric::Mbps => p.encoding.actual_mbps,
            Metric::Drops => p.window_age_ms.map(|_| p.frames.dropped_per_s + p.frames.skipped_per_s),
            Metric::Jitter => p.frames.interval_stddev_ms,
            Metric::Rtt => p.transport.ack_rtt_ms.p50,
            Metric::Cpu => p.process.cpu_percent,
            Metric::Backlog => p.window_age_ms.map(|_| p.transport.send_backlog_bytes as f32 / 1024.0),
            Metric::EncodeQueue => s.timing.encode_queue.p50,
            Metric::EncodeWork => s.timing.encode_work.p50,
            Metric::OneWay => p.wire.one_way_ms.p50,
            Metric::OneWayP95 => p.wire.one_way_ms.p95,
            Metric::AppQueue => p.wire.app_queue_ms.p50,
            Metric::Decode => p.wire.decode_ms.p50,
            Metric::DecodeP95 => p.wire.decode_ms.p95,
            Metric::Display => p.wire.display_ms.p50,
            Metric::DisplayP95 => p.wire.display_ms.p95,
        }
    }
}

/// Where a latency figure comes from. The three end at different places,
/// so each is named beside the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LatencySource {
    /// The pose's time to its display time, on the headset's clock.
    Measured,
    /// The game's pose to socket median plus the headset's decode and
    /// display times.
    Estimate,
    /// Pose receipt to the socket: nothing past the Mac.
    Game,
}

impl LatencySource {
    pub fn key(self) -> &'static str {
        match self {
            LatencySource::Measured => "measured",
            LatencySource::Estimate => "estimate",
            LatencySource::Game => "game",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            LatencySource::Measured => "pose to display, measured",
            LatencySource::Estimate => "pose to display, estimated",
            LatencySource::Game => "pose to socket only",
        }
    }
}

/// The best latency one status has, and what it is.
pub fn latency(s: &VrStreamStatus) -> Option<(f32, LatencySource)> {
    let measured = s.perf.wire.pose_to_photon_ms.p50.map(|v| (v, LatencySource::Measured));
    measured
        .or_else(|| s.perf.transport.pose_to_photon_ms.map(|v| (v, LatencySource::Estimate)))
        .or_else(|| s.timing.total.p50.map(|v| (v, LatencySource::Game)))
}

/// The eye wire's counters: frames lost on the Mac and on the headset,
/// pictures decoded and superseded before display, and recoveries asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WireCounts {
    pub dropped_mac: u64,
    pub dropped_headset: u64,
    pub superseded: u64,
    pub recoveries: u64,
    /// The recoveries that asked for a key picture.
    pub keys_asked: u64,
}

impl WireCounts {
    /// A connection's totals; `None` with no wire client.
    fn of(w: &VrPerfWire) -> Option<Self> {
        w.protocol.as_ref()?;
        Some(Self {
            dropped_mac: w.dropped_mac,
            dropped_headset: w.dropped_headset,
            superseded: w.superseded,
            recoveries: w.recoveries,
            keys_asked: w.keys_asked,
        })
    }

    /// What was counted since `before`. A counter that went down belongs to
    /// a new connection, which counted from zero.
    fn since(self, before: Self) -> Self {
        let d = |now: u64, was: u64| if now >= was { now - was } else { now };
        Self {
            dropped_mac: d(self.dropped_mac, before.dropped_mac),
            dropped_headset: d(self.dropped_headset, before.dropped_headset),
            superseded: d(self.superseded, before.superseded),
            recoveries: d(self.recoveries, before.recoveries),
            keys_asked: d(self.keys_asked, before.keys_asked),
        }
    }

    fn add(self, o: Self) -> Self {
        Self {
            dropped_mac: self.dropped_mac + o.dropped_mac,
            dropped_headset: self.dropped_headset + o.dropped_headset,
            superseded: self.superseded + o.superseded,
            recoveries: self.recoveries + o.recoveries,
            keys_asked: self.keys_asked + o.keys_asked,
        }
    }

    /// Frames that never reached the decoder's output, at either end. A
    /// superseded picture was decoded, so it is not one.
    pub fn lost(self) -> u64 {
        self.dropped_mac + self.dropped_headset
    }

    fn json(self) -> Value {
        json!({
            "lost": self.lost(),
            "dropped_mac": self.dropped_mac,
            "dropped_headset": self.dropped_headset,
            "superseded": self.superseded,
            "recoveries": self.recoveries,
            "keys_asked": self.keys_asked,
        })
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
    /// A record read back ([`load`]): every sample is kept.
    whole: bool,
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
        while !self.whole && self.entries.front().is_some_and(|e| t_ms.saturating_sub(e.t_ms) > WINDOW_MS) {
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

    /// From the oldest kept sample to the newest.
    fn span_ms(&self) -> u64 {
        match (self.entries.front(), self.entries.back()) {
            (Some(first), Some(last)) => last.t_ms.saturating_sub(first.t_ms),
            _ => 0,
        }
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

    /// What the wire counted between each sample and the one before it,
    /// `None` where no wire client was on. The window's first sample is the
    /// baseline; a sample after a gap is a new connection's whole count.
    pub fn wire_increments(&self) -> Vec<Option<WireCounts>> {
        let mut before: Option<Option<WireCounts>> = None;
        self.entries
            .iter()
            .map(|e| {
                let now = WireCounts::of(&e.status.perf.wire);
                let step = now.map(|n| match before {
                    None => WireCounts::default(),
                    Some(was) => n.since(was.unwrap_or_default()),
                });
                before = Some(now);
                step
            })
            .collect()
    }

    /// The window's wire counts; `None` when no sample had a wire client.
    pub fn wire_counts(&self) -> Option<WireCounts> {
        self.wire_increments().into_iter().flatten().reduce(WireCounts::add)
    }

    /// The slowest stage of the newest status, named with its median.
    pub fn bottleneck_line(&self) -> Option<String> {
        let (stage, ms) = bottleneck(&self.latest()?.timing)?;
        Some(format!("Bottleneck: {stage}, {ms:.1} ms median"))
    }

    /// Starts a record under `data_root`; the newest samples follow it.
    pub fn start_recording(&mut self, data_root: &Path, unix_s: u64) -> Result<PathBuf, String> {
        let dir = recordings_dir(data_root);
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
            if self.whole {
                return "VR performance: the record has no samples".into();
            }
            return "VR performance: no samples (turn VR on and open the Performance view)".into();
        };
        let span = self.span_ms() as f32 / 1000.0;
        let which = if self.whole { "recorded" } else { "last" };
        let mut out = format!("VR performance, {which} {span:.0} s ({} samples)\n", self.len());
        for m in Metric::SUMMED {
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
        let pairs = |list: &[(&str, VrStageMs)]| {
            list.iter()
                .map(|(name, ms)| match (ms.p50, ms.p95) {
                    (Some(a), Some(b)) => format!(" {name} {a:.1}/{b:.1}"),
                    _ => format!(" {name} -"),
                })
                .collect::<String>()
        };
        out.push_str(&format!(
            "Stages, p50/p95 ms:{}\n",
            pairs(&[("draw", t.draw), ("record", t.record), ("gpu", t.gpu), ("readback", t.readback), ("copy", t.copy), ("encode", t.encode), ("send", t.send), ("total", t.total)])
        ));
        out.push_str(&format!("Inside encode, p50/p95 ms:{}\n", pairs(&[("queue", t.encode_queue), ("work", t.encode_work)])));
        let w = &latest.perf.wire;
        out.push_str(&format!(
            "Headset link, p50/p95 ms (one way overlaps send):{}\n",
            pairs(&[("one_way", w.one_way_ms), ("decoder_queue", w.app_queue_ms), ("decode", w.decode_ms), ("display", w.display_ms)])
        ));
        let estimate = latest.perf.transport.pose_to_photon_ms.map_or("-".into(), |v| format!("{v:.1} ms"));
        out.push_str(&format!(
            "Pose to display, p50/p95 ms:{}, estimate {estimate}\n",
            pairs(&[("measured", w.pose_to_photon_ms)])
        ));
        match self.wire_counts() {
            Some(c) => out.push_str(&format!(
                "Wire, in the window: {} lost ({} {}, headset {}), {} superseded, {} recoveries ({} keys)\n",
                c.lost(),
                host_shell::words::this_computer(),
                c.dropped_mac,
                c.dropped_headset,
                c.superseded,
                c.recoveries,
                c.keys_asked
            )),
            None => out.push_str("Wire: not reported\n"),
        }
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
        let mut series: serde_json::Map<String, Value> = Metric::ALL
            .into_iter()
            .map(|m| (m.key().to_owned(), json!(self.series(m))))
            .collect();
        let steps = self.wire_increments();
        let count = |f: fn(WireCounts) -> u64| json!(steps.iter().map(|c| c.map(f)).collect::<Vec<_>>());
        series.insert("wire_lost".to_owned(), count(WireCounts::lost));
        series.insert("wire_superseded".to_owned(), count(|c| c.superseded));
        series.insert("wire_recoveries".to_owned(), count(|c| c.recoveries));
        let stats: serde_json::Map<String, Value> = Metric::ALL
            .into_iter()
            .filter_map(|m| {
                let s = stats(&self.series(m))?;
                Some((m.key().to_owned(), json!({"latest": s.latest, "mean": s.mean, "min": s.min, "max": s.max, "p95": s.p95})))
            })
            .collect();
        json!({
            "window_s": if self.whole { self.span_ms().div_ceil(1000) } else { WINDOW_MS / 1000 },
            "samples": self.len(),
            "t_ms": self.entries.iter().map(|e| e.t_ms).collect::<Vec<_>>(),
            "series": series,
            "stats": stats,
            "latency": self.latest().and_then(latency).map(|(ms, source)| json!({"ms": ms, "source": source.key()})),
            "wire": {
                "window": self.wire_counts().map(WireCounts::json),
                "connection": self.latest().and_then(|s| WireCounts::of(&s.perf.wire)).map(WireCounts::json),
            },
            "latest": self.latest().map(|s| json!({"perf": s.perf, "timing": s.timing, "stream": s.stream})),
            "bottleneck": self.latest().and_then(|s| bottleneck(&s.timing)).map(|(stage, ms)| json!({"stage": stage, "p50_ms": ms})),
            "recording": self.recording().map(|p| p.display().to_string()),
        })
    }
}

/// Where the records are kept.
pub fn recordings_dir(data_root: &Path) -> PathBuf {
    data_root.join("studio").join("vr-perf")
}

/// A bare `.jsonl` file name: no folder, no `..`, nothing hidden.
pub fn is_record_name(name: &str) -> bool {
    name.len() <= 128
        && name.ends_with(".jsonl")
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// The saved records, by name from last to first (the newest first, for the
/// names Studio gives), with their sizes; `true` when there are more than
/// [`MAX_LISTED`]. Links and folders are not records.
pub fn recordings(data_root: &Path) -> Result<(Vec<(String, u64)>, bool), String> {
    let dir = recordings_dir(data_root);
    let cannot = |e: std::io::Error| format!("cannot list {}: {e}", dir.display());
    let read = match std::fs::read_dir(&dir) {
        Ok(read) => read,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), false)),
        Err(e) => return Err(cannot(e)),
    };
    let mut found = Vec::new();
    for entry in read {
        let entry = entry.map_err(cannot)?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        // `DirEntry::metadata` does not follow a link.
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_file() && is_record_name(&name) {
            found.push((name, meta.len()));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let more = found.len() > MAX_LISTED;
    found.truncate(MAX_LISTED);
    Ok((found, more))
}

/// A record read back.
pub struct Loaded {
    pub perf: Perf,
    /// The last line was cut off (a record still being written) and left out.
    pub partial: bool,
}

/// Reads the record `name` (an [`is_record_name`]) from the records' folder.
pub fn load(data_root: &Path, name: &str) -> Result<Loaded, String> {
    if !is_record_name(name) {
        return Err(format!("{name} is not a record's file name"));
    }
    let path = recordings_dir(data_root).join(name);
    let cannot = |e: std::io::Error| format!("cannot read {name}: {e}");
    if !std::fs::symlink_metadata(&path).map_err(cannot)?.is_file() {
        return Err(format!("{name} is not a file"));
    }
    let mut bytes = Vec::new();
    File::open(&path).map_err(cannot)?.take(MAX_RECORD_BYTES + 1).read_to_end(&mut bytes).map_err(cannot)?;
    if bytes.len() as u64 > MAX_RECORD_BYTES {
        return Err(format!("{name} is over {} MiB", MAX_RECORD_BYTES >> 20));
    }
    let mut perf = Perf { whole: true, ..Default::default() };
    let mut partial = false;
    let mut last_t = 0;
    for (i, line) in bytes.split_inclusive(|b| *b == b'\n').enumerate() {
        let bad = |why: String| format!("{name} line {}: {why}", i + 1);
        if i >= MAX_RECORD_SAMPLES {
            return Err(format!("{name} has over {MAX_RECORD_SAMPLES} samples"));
        }
        let mut value: Value = match serde_json::from_slice(line) {
            Ok(value) => value,
            Err(_) if !line.ends_with(b"\n") => {
                partial = true;
                break;
            }
            Err(e) => return Err(bad(e.to_string())),
        };
        let t_ms = value["t_ms"].as_u64().ok_or_else(|| bad("no t_ms".into()))?;
        if t_ms < last_t {
            return Err(bad("t_ms goes backwards".into()));
        }
        last_t = t_ms;
        let status: VrStreamStatus = serde_json::from_value(value["status"].take()).map_err(|e| bad(format!("status: {e}")))?;
        perf.push_at(t_ms, &status);
    }
    Ok(Loaded { perf, partial })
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
    fn latency_prefers_measured_then_estimate_then_the_game_median() {
        let mut s = VrStreamStatus::default();
        assert_eq!(Metric::Latency.of(&s), None);
        s.timing.total.p50 = Some(20.0);
        assert_eq!(Metric::Latency.of(&s), Some(20.0));
        assert_eq!(latency(&s), Some((20.0, LatencySource::Game)));
        s.perf.transport.pose_to_photon_ms = Some(33.0);
        assert_eq!(latency(&s), Some((33.0, LatencySource::Estimate)));
        s.perf.wire.pose_to_photon_ms.p50 = Some(36.0);
        assert_eq!(latency(&s), Some((36.0, LatencySource::Measured)));
        assert_eq!(Metric::PhotonEstimate.of(&s), Some(33.0), "the estimate keeps its own series");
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
        assert!(summary.contains("mean 71.0"), "{summary}");
        assert!(summary.contains("Stream fps: now 72.0 fps"), "{summary}");
        assert!(summary.contains("Headset fps: not reported"));
        assert!(summary.contains("Wire: not reported"), "{summary}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_agent_view_has_a_series_per_metric_with_gaps_as_null() {
        let mut p = Perf::default();
        p.push_at(0, &status(70.0, 5.0));
        p.push_at(500, &VrStreamStatus { on: true, ..Default::default() });
        let v = p.view();
        assert_eq!(v["samples"], 2);
        assert_eq!(v["series"]["stream_fps"], json!([70.0, null]));
        assert_eq!(v["series"].as_object().unwrap().len(), Metric::ALL.len() + 3);
        assert_eq!(v["stats"]["stream_fps"]["latest"], 70.0);
        assert!(v["stats"].get("headset_fps").is_none());
        assert_eq!(v["recording"], Value::Null);
    }

    fn wired(dropped_mac: u64, dropped_headset: u64, superseded: u64) -> VrStreamStatus {
        let mut s = status(72.0, 1.0);
        s.perf.wire = VrPerfWire { protocol: Some("h2-eye-wire/1".into()), dropped_mac, dropped_headset, superseded, ..Default::default() };
        s
    }

    #[test]
    fn wire_counts_are_the_windows_increments_across_connections() {
        let mut p = Perf::default();
        // A baseline, a step, a gap, a new connection, then a reset with no gap.
        for (i, s) in [wired(5, 1, 2), wired(6, 3, 2), status(72.0, 1.0), wired(2, 0, 9), wired(1, 0, 1)].iter().enumerate() {
            p.push_at(i as u64 * 500, s);
        }
        let lost: Vec<_> = p.wire_increments().iter().map(|c| c.map(WireCounts::lost)).collect();
        assert_eq!(lost, vec![Some(0), Some(3), None, Some(2), Some(1)]);
        let c = p.wire_counts().unwrap();
        assert_eq!((c.dropped_mac, c.dropped_headset, c.superseded, c.lost()), (4, 2, 10, 6));
        let view = p.view();
        assert_eq!(view["series"]["wire_superseded"], json!([0, 0, null, 9, 1]));
        assert_eq!(view["wire"]["window"]["lost"], 6);
        assert_eq!(view["wire"]["connection"]["lost"], 1);
        let lost = format!("6 lost ({} 4, headset 2), 10 superseded", host_shell::words::this_computer());
        assert!(p.summary().contains(&lost), "{}", p.summary());
    }

    #[test]
    fn the_headset_link_and_encoder_split_are_series_and_summed_up() {
        let mut s = status(72.0, 1.0);
        s.perf.frames.game_fps = Some(90.0);
        s.timing.encode_queue = VrStageMs { p50: Some(1.5), p95: Some(2.0) };
        s.timing.encode_work = VrStageMs { p50: Some(4.0), p95: Some(5.0) };
        s.perf.wire.decode_ms = VrStageMs { p50: Some(3.0), p95: Some(7.0) };
        let mut p = Perf::default();
        p.push_at(0, &s);
        let view = p.view();
        assert_eq!(view["series"]["game_fps"][0], 90.0);
        assert_eq!(view["series"]["stream_fps"][0], 72.0);
        assert_eq!(view["series"]["encode_queue_ms"][0], 1.5);
        assert_eq!(view["series"]["decode_p95_ms"][0], 7.0);
        assert_eq!(view["series"]["wire_lost"], json!([null]));
        let text = p.summary();
        assert!(text.contains("Inside encode, p50/p95 ms: queue 1.5/2.0 work 4.0/5.0"), "{text}");
        assert!(text.contains("decode 3.0/7.0"), "{text}");
    }

}
