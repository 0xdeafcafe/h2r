//! `vr.stream.status`'s `perf` block: what the encoder, the transport, the
//! frame cadence and the game process did over the last completed
//! once-a-second window, and the maths the game and Studio share to make
//! and read it (docs/extensions/game/vr-head-look.md, "Performance
//! profile"; docs/apps/studio/game-view.md, "Enable VR").
//!
//! Every field is `#[serde(default)]`: an older game answers without the
//! block, an older Studio ignores it, and a figure the headset or the
//! platform cannot report is `None`, never zero.
use serde::{Deserialize, Serialize};

use crate::{VrStageMs, VrStreamTiming};

/// The whole block. `window_age_ms` is `None` until the first window ends.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrStreamPerf {
    /// Milliseconds since the window the stream figures cover completed.
    pub window_age_ms: Option<u64>,
    pub encoding: VrPerfEncoding,
    pub transport: VrPerfTransport,
    pub frames: VrPerfFrames,
    pub process: VrPerfProcess,
    /// The eye wire's own measures (`h2-eye-wire/1`), from the headset's
    /// per-frame reports on a shared clock; defaults with no wire client.
    pub wire: VrPerfWire,
}

/// The encoder's side of the window.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrPerfEncoding {
    /// `hevc` or `h264`.
    pub codec: Option<String>,
    /// One eye's size in the encoded picture (half its width: the eyes sit
    /// side by side), after foveated squeezing.
    pub eye_width: Option<u32>,
    pub eye_height: Option<u32>,
    /// The rate the encoder was told to hold, Mbit/s.
    pub target_mbps: Option<f32>,
    /// The rate the window's units actually took, Mbit/s.
    pub actual_mbps: Option<f32>,
    /// Encoded bytes a frame took: median and 95th percentile.
    pub bytes_per_frame_p50: Option<u64>,
    pub bytes_per_frame_p95: Option<u64>,
    /// Key pictures in the window, and since the service opened.
    pub keyframes: u64,
    pub keyframes_total: u64,
    /// Render records waiting for their encoded unit: how many frames sit
    /// in the encoder.
    pub encoder_queue_depth: usize,
}

/// The wire to the headset.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrPerfTransport {
    /// Bytes put on the socket a second.
    pub sent_bytes_per_s: Option<f64>,
    /// `usb` (the headset's loopback, `adb reverse`), `lan` (any other
    /// peer) or `None` with no client.
    pub route: Option<String>,
    /// Encoded bytes waiting in the ring for the socket.
    pub send_backlog_bytes: u64,
    /// Socket writes that took over 50 ms: in the window, and in all.
    pub send_stalls: u64,
    pub send_stalls_total: u64,
    /// A unit's send to the headset's acknowledgement of it, ms: the
    /// network round trip plus the headset's decode and reply.
    pub ack_rtt_ms: VrStageMs,
    /// An estimate of pose to photon: the game's `total` p50, plus the
    /// headset's reported decode and display times. `None` until the
    /// headset's app reports them.
    pub pose_to_photon_ms: Option<f32>,
    /// The headset's decode and display times for its newest unit.
    pub client_decode_ms: Option<f32>,
    pub client_display_ms: Option<f32>,
    /// What the headset's app says about its own frames, when it does.
    pub client_fps: Option<f32>,
    pub client_display_hz: Option<f32>,
    pub client_displayed: Option<u64>,
    pub client_dropped: Option<u64>,
}

/// The eye wire (docs/extensions/game/vr-head-look.md, "The eye wire"):
/// stage times from the headset's `RECEIVED` and `DONE` reports, the
/// headset's times brought onto the Mac's clock by the `PING` exchange.
/// Over the last completed second; totals since the connection opened.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrPerfWire {
    /// `h2-eye-wire/1` while a wire client is on, else `None`.
    pub protocol: Option<String>,
    /// The headset's clock minus the Mac's, ms, and the round trip of the
    /// exchange it came from (the offset's error is at most half of it).
    pub clock_offset_ms: Option<f64>,
    pub clock_rtt_ms: Option<f32>,
    /// A frame's send on the Mac to its last byte on the headset.
    pub one_way_ms: VrStageMs,
    /// Off the socket to queued into MediaCodec (the input buffer's wait).
    pub app_queue_ms: VrStageMs,
    /// Queued into MediaCodec to its picture out.
    pub decode_ms: VrStageMs,
    /// The picture out to the display time of the XR frame that showed it.
    pub display_ms: VrStageMs,
    /// The pose's `XrTime` to that display time, on the headset's clock
    /// alone: pose to photon, measured.
    pub pose_to_photon_ms: VrStageMs,
    /// Frames on the link without a receipt, and the most allowed.
    pub in_flight: usize,
    pub window: usize,
    /// The rate the pacer holds, Mbit/s.
    pub rate_mbps: Option<f32>,
    /// The session keeps long-term references: a recovery is a refresh,
    /// not a key.
    pub ltr: bool,
    /// Recoveries asked of the encoder (the headset's `RECOVER` and the
    /// Mac's own drops), and how many of them asked for a key.
    pub recoveries: u64,
    pub keys_asked: u64,
    /// Frames dropped stale on the Mac (a send queue of three or more, a
    /// gap), and on the headset (no free input buffer, skipped awaiting a
    /// refresh, refused by the decoder).
    pub dropped_mac: u64,
    pub dropped_headset: u64,
    /// Pictures decoded and superseded before display.
    pub superseded: u64,
}

/// Cadence of the frames that reached the socket.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrPerfFrames {
    /// Frames the eye stream was fed a second: the stereo draw's rate.
    pub game_fps: Option<f32>,
    /// Units on the socket a second.
    pub stream_fps: Option<f32>,
    /// Units the headset acknowledged a second (its reported fps wins in
    /// `transport.client_fps`).
    pub headset_fps: Option<f32>,
    /// The headset's display refresh, when it reports it.
    pub display_hz: Option<f32>,
    /// Frames lost a second: the encoder's inbox replacing one, the ring
    /// dropping an old unit at its cap.
    pub dropped_per_s: f32,
    /// Units the ring skipped to reach a key, plus eye frames the renderer
    /// skipped with two still on the GPU, a second.
    pub skipped_per_s: f32,
    /// Frames the headset showed twice a second, when it reports them.
    pub repeated_per_s: Option<f32>,
    /// The interval between units on the socket.
    pub interval_mean_ms: Option<f32>,
    pub interval_stddev_ms: Option<f32>,
    pub interval_p50_ms: Option<f32>,
    pub interval_p99_ms: Option<f32>,
    /// `p99 - p50` of the interval: the tail the jitter lives in.
    pub interval_p99_minus_p50_ms: Option<f32>,
}

/// The game process, sampled when the status is asked for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrPerfProcess {
    /// Percent of one core, over the time since the previous status call;
    /// `None` on the first call or where the platform gives none.
    pub cpu_percent: Option<f32>,
    pub guest_cpu_percent: Option<f32>,
    pub render_cpu_percent: Option<f32>,
    pub encoder_cpu_percent: Option<f32>,
    pub sender_cpu_percent: Option<f32>,
    /// The busiest threads, most first (at most eight).
    pub hot_threads: Vec<VrThreadCpu>,
    pub resident_bytes: Option<u64>,
    /// The GPU stage's median (pose receipt to the GPU finishing the stereo
    /// draw and its readback copy), ms; not the GPU's busy time.
    pub gpu_ms: Option<f32>,
}

/// One thread's share of a core.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrThreadCpu {
    pub name: String,
    /// `guest`, `render`, `encoder` or `sender`, from the thread's name.
    pub role: Option<String>,
    pub cpu_percent: f32,
}

/// Which of the four named roles a thread name belongs to.
pub fn thread_role(name: &str) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    if n == "guest" || n.starts_with("guest-") {
        Some("guest")
    } else if n == "render" || n.starts_with("render-") {
        Some("render")
    } else if n.contains("encode") || n.contains("head-eyes-read") || n.contains("videotoolbox") {
        Some("encoder")
    } else if n.contains("head-pose-serve") || n.contains("sender") {
        Some("sender")
    } else {
        None
    }
}

/// The value at quantile `q` (0 to 1) of an ascending slice, nearest rank
/// (the method the game's stage timings use); `None` when empty.
pub fn quantile(sorted: &[f32], q: f32) -> Option<f32> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (sorted.len() as f32 * q).ceil() as usize;
    Some(sorted[rank.clamp(1, sorted.len()) - 1])
}

/// Units a second: `count` over a window `window_ms` long; `None` for an
/// empty window.
pub fn per_second(count: u64, window_ms: f64) -> Option<f32> {
    (window_ms > 0.0).then(|| (count as f64 * 1000.0 / window_ms) as f32)
}

/// A run of inter-frame intervals, summed up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct IntervalStats {
    pub count: usize,
    pub mean_ms: f32,
    /// Population standard deviation.
    pub stddev_ms: f32,
    pub p50_ms: f32,
    pub p99_ms: f32,
}

impl IntervalStats {
    /// From the gaps between ascending timestamps (ms): `n` stamps give
    /// `n - 1` intervals. `None` below two stamps.
    pub fn from_timestamps_ms(stamps: &[f64]) -> Option<Self> {
        let gaps: Vec<f32> = stamps.windows(2).map(|w| (w[1] - w[0]).max(0.0) as f32).collect();
        Self::from_intervals_ms(&gaps)
    }

    /// From intervals (ms); `None` when empty.
    pub fn from_intervals_ms(gaps: &[f32]) -> Option<Self> {
        if gaps.is_empty() {
            return None;
        }
        let n = gaps.len() as f64;
        let mean = gaps.iter().map(|&g| g as f64).sum::<f64>() / n;
        let var = gaps.iter().map(|&g| (g as f64 - mean).powi(2)).sum::<f64>() / n;
        let mut sorted = gaps.to_vec();
        sorted.sort_by(f32::total_cmp);
        Some(Self {
            count: gaps.len(),
            mean_ms: mean as f32,
            stddev_ms: var.sqrt() as f32,
            p50_ms: quantile(&sorted, 0.5)?,
            p99_ms: quantile(&sorted, 0.99)?,
        })
    }

    /// The tail past the median: `p99 - p50`.
    pub fn spread_ms(&self) -> f32 {
        self.p99_ms - self.p50_ms
    }
}

/// The stage with the largest median among the ones that run one after
/// another (`draw`, `record`, `gpu`, `readback`, `copy`, `encode`,
/// `send`), and that median in ms. `None` with no window.
pub fn bottleneck(timing: &VrStreamTiming) -> Option<(&'static str, f32)> {
    [
        ("draw", timing.draw),
        ("record", timing.record),
        ("gpu", timing.gpu),
        ("readback", timing.readback),
        ("copy", timing.copy),
        ("encode", timing.encode),
        ("send", timing.send),
    ]
    .into_iter()
    .filter_map(|(name, ms)| Some((name, ms.p50?)))
    .max_by(|a, b| a.1.total_cmp(&b.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_frames_have_no_jitter() {
        let stamps: Vec<f64> = (0..10).map(|i| i as f64 * 13.9).collect();
        let s = IntervalStats::from_timestamps_ms(&stamps).unwrap();
        assert_eq!(s.count, 9);
        assert!((s.mean_ms - 13.9).abs() < 1e-3);
        assert!(s.stddev_ms < 1e-3);
        assert!(s.spread_ms().abs() < 1e-3);
    }

    #[test]
    fn a_hitch_shows_in_stddev_and_the_tail() {
        // 99 gaps of 10 ms and one of 110 ms: mean 11, stddev ~ 9.95.
        let mut gaps = vec![10.0_f32; 99];
        gaps.push(110.0);
        let s = IntervalStats::from_intervals_ms(&gaps).unwrap();
        assert!((s.mean_ms - 11.0).abs() < 1e-3);
        assert!((s.stddev_ms - 9.95).abs() < 0.01, "{}", s.stddev_ms);
        assert_eq!(s.p50_ms, 10.0);
        // Nearest rank: the 99th of 100 is still a 10 ms gap.
        assert_eq!(s.p99_ms, 10.0);
        let mut worse = vec![10.0_f32; 90];
        worse.extend([50.0; 10]);
        let s = IntervalStats::from_intervals_ms(&worse).unwrap();
        assert_eq!((s.p50_ms, s.p99_ms, s.spread_ms()), (10.0, 50.0, 40.0));
    }

    #[test]
    fn too_few_stamps_give_nothing() {
        assert!(IntervalStats::from_timestamps_ms(&[]).is_none());
        assert!(IntervalStats::from_timestamps_ms(&[1.0]).is_none());
        assert!(IntervalStats::from_intervals_ms(&[]).is_none());
        assert!(IntervalStats::from_timestamps_ms(&[1.0, 3.0]).is_some());
    }

    #[test]
    fn rates_are_counts_over_the_window() {
        assert_eq!(per_second(72, 1000.0), Some(72.0));
        assert_eq!(per_second(36, 500.0), Some(72.0));
        assert_eq!(per_second(5, 0.0), None);
    }

    #[test]
    fn quantile_is_nearest_rank() {
        let v = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(quantile(&v, 0.5), Some(2.0));
        assert_eq!(quantile(&v, 0.95), Some(4.0));
        assert_eq!(quantile(&v, 0.0), Some(1.0));
        assert_eq!(quantile(&[], 0.5), None);
    }

    #[test]
    fn the_bottleneck_is_the_slowest_median() {
        let mut t = VrStreamTiming::default();
        assert_eq!(bottleneck(&t), None);
        t.gpu.p50 = Some(4.0);
        t.encode.p50 = Some(9.5);
        t.send.p50 = Some(1.0);
        t.draw.p95 = Some(99.0);
        assert_eq!(bottleneck(&t), Some(("encode", 9.5)));
    }

    #[test]
    fn roles_come_from_thread_names() {
        assert_eq!(thread_role("guest"), Some("guest"));
        assert_eq!(thread_role("render"), Some("render"));
        assert_eq!(thread_role("head-eyes-encode"), Some("encoder"));
        assert_eq!(thread_role("live-encode"), Some("encoder"));
        assert_eq!(thread_role("head-pose-serve"), Some("sender"));
        assert_eq!(thread_role("sound-feed"), None);
    }

    #[test]
    fn an_old_status_without_the_block_reads_with_defaults() {
        let old = serde_json::json!({
            "on": true, "opened_by": null, "port": 8771, "lan": false, "stereo": true,
            "pose_held": false, "since_ms": 5, "pid": 1
        });
        let s: crate::VrStreamStatus = serde_json::from_value(old).unwrap();
        assert_eq!(s.perf, VrStreamPerf::default());
        assert_eq!(s.perf.encoding.codec, None);
        assert!(s.perf.process.hot_threads.is_empty());
    }

    #[test]
    fn a_partial_block_fills_the_rest_with_defaults() {
        let p: VrStreamPerf = serde_json::from_value(serde_json::json!({
            "encoding": {"codec": "hevc", "target_mbps": 150.0},
            "frames": {"dropped_per_s": 2.5}
        }))
        .unwrap();
        assert_eq!(p.encoding.codec.as_deref(), Some("hevc"));
        assert_eq!(p.encoding.keyframes, 0);
        assert_eq!(p.frames.dropped_per_s, 2.5);
        assert_eq!(p.transport.route, None);
        let back: VrStreamPerf = serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(back, p);
    }
}
