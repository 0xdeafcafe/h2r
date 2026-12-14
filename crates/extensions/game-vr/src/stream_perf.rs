//! The eye stream's performance profile for `vr.stream.status`'s `perf`
//! block (`agent_proto_vr::VrStreamPerf`; docs/extensions/game/vr-head-look.md,
//! "Performance profile").
//!
//! The producers note what they see as it happens: the sender each unit it
//! writes ([`sent`]) and each write that stalls ([`stall`]), the pose
//! server each acknowledgement ([`acked`]) and the route's peer
//! ([`route`]), the feed the stream's picture size ([`stream_size`]). Once
//! a second `head_eyes::latency::line` closes the window ([`close_window`]):
//! the samples become rates, the byte-per-frame percentiles and the
//! inter-frame jitter ([`window_perf`], pure). [`current`] answers a status
//! call with the last window, aged, plus the figures read at call time:
//! queue depths, the route, the process ([`process`]).
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use timeline::host_clock::Instant;

use agent_proto_vr::{
    IntervalStats, VrPerfEncoding, VrPerfFrames, VrPerfProcess, VrPerfTransport, VrStageMs, VrStreamPerf,
    VrStreamSizes, VrStreamTiming, VrThreadCpu, per_second, quantile, thread_role,
};

use crate::render_record::Codec;

mod process;

/// A socket write that takes this long is a stall: the headset or the
/// link is not taking the stream.
pub const STALL: Duration = Duration::from_millis(50);

/// Units kept between two windows: a second at 120 fps with room.
const KEPT: usize = 512;

/// One unit on the socket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sent {
    /// Milliseconds on the module's clock.
    pub at_ms: f64,
    pub bytes: usize,
    pub key: bool,
}

/// What the game's own counters say happened in a window.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Counts {
    /// Frames the readback fed the eye stream.
    pub fed: u64,
    /// Frames the encoder's one-slot inbox replaced.
    pub replaced: u64,
    /// Units the ring dropped at its cap.
    pub ring_dropped: u64,
    /// Units the ring skipped to reach a key.
    pub ring_skipped: u64,
    /// Eye frames the renderer skipped with two on the GPU.
    pub eye_skipped: u64,
}

/// What the headset's app reported about its own frames.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Client {
    pub fps: Option<f32>,
    pub display_hz: Option<f32>,
    pub displayed: Option<u64>,
    pub dropped: Option<u64>,
}

#[derive(Default)]
struct Acc {
    sent: Vec<Sent>,
    /// The previous window's last stamp: the first gap of this one.
    carry: Option<f64>,
    rtts: Vec<f32>,
    acked: u64,
    stalls: u64,
    closed_at: Option<Instant>,
    prev_fed: u64,
    prev_ring_dropped: u64,
    route: Option<&'static str>,
    size: Option<(u32, u32)>,
    client: Client,
    last: Option<(Instant, VrStreamPerf)>,
}

static ACC: Mutex<Acc> = Mutex::new(Acc {
    sent: Vec::new(),
    carry: None,
    rtts: Vec::new(),
    acked: 0,
    stalls: 0,
    closed_at: None,
    prev_fed: 0,
    prev_ring_dropped: 0,
    route: None,
    size: None,
    client: Client { fps: None, display_hz: None, displayed: None, dropped: None },
    last: None,
});
static KEYFRAMES: AtomicU64 = AtomicU64::new(0);
static STALLS: AtomicU64 = AtomicU64::new(0);
static T0: LazyLock<Instant> = LazyLock::new(Instant::now);

fn acc() -> std::sync::MutexGuard<'static, Acc> {
    ACC.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> f64 {
    T0.elapsed().as_secs_f64() * 1e3
}

/// A unit of `bytes` is on the client's socket.
pub fn sent(bytes: usize, key: bool) {
    if key {
        KEYFRAMES.fetch_add(1, Ordering::Relaxed);
    }
    let at_ms = now_ms();
    let mut acc = acc();
    if acc.sent.len() >= KEPT {
        acc.sent.remove(0);
    }
    acc.sent.push(Sent { at_ms, bytes, key });
}

/// A socket write took `took`; counts a stall when it was [`STALL`] or more.
pub fn write_took(took: Duration) {
    if took >= STALL {
        STALLS.fetch_add(1, Ordering::Relaxed);
        acc().stalls += 1;
    }
}

/// The headset acknowledged a unit; `rtt` is the time since it was sent
/// when the sender still held it.
pub fn acked(rtt: Option<Duration>) {
    let mut acc = acc();
    acc.acked += 1;
    if let Some(rtt) = rtt {
        if acc.rtts.len() >= KEPT {
            acc.rtts.remove(0);
        }
        acc.rtts.push(rtt.as_secs_f32() * 1e3);
    }
}

/// The `/eyes` client's address: loopback is the USB route (`adb reverse`
/// arrives on it), anything else is the LAN. `None` (the peer is gone)
/// clears the route.
pub fn route(peer: Option<IpAddr>) {
    let mut acc = acc();
    // A new viewer starts with no display reports or carry-over inter-frame gap.
    acc.client = Client::default();
    acc.carry = None;
    acc.route = peer.map(|ip| if ip.is_loopback() { "usb" } else { "lan" });
}

/// The picture the encoder is fed, both eyes side by side.
pub fn stream_size(size: (u32, u32)) {
    acc().size = Some(size);
}

/// What the headset's app reported (any field it left out keeps its last
/// value).
pub fn client(report: Client) {
    let mut acc = acc();
    let c = &mut acc.client;
    c.fps = report.fps.or(c.fps);
    c.display_hz = report.display_hz.or(c.display_hz);
    c.displayed = report.displayed.or(c.displayed);
    c.dropped = report.dropped.or(c.dropped);
}

/// Ends the window: the units since the last close become the block
/// [`current`] answers with. `totals` are the game's running counters;
/// the window is their difference from the last close.
pub fn close_window(totals: Counts, ring_dropped_total: u64) {
    let now = Instant::now();
    let mut acc = acc();
    let window_ms = acc.closed_at.map_or(1000.0, |t| now.duration_since(t).as_secs_f64() * 1e3).max(1.0);
    let counts = Counts {
        fed: totals.fed.saturating_sub(acc.prev_fed),
        ring_dropped: ring_dropped_total.saturating_sub(acc.prev_ring_dropped),
        ..totals
    };
    acc.prev_fed = totals.fed;
    acc.prev_ring_dropped = ring_dropped_total;
    acc.closed_at = Some(now);
    let sent = std::mem::take(&mut acc.sent);
    let rtts = std::mem::take(&mut acc.rtts);
    let acked = std::mem::take(&mut acc.acked);
    let stalls = std::mem::take(&mut acc.stalls);
    let carry = acc.carry;
    acc.carry = sent.last().map(|s| s.at_ms).or(carry);
    let mut perf = window_perf(&sent, carry, &rtts, acked, stalls, window_ms, counts);
    perf.encoding.keyframes_total = KEYFRAMES.load(Ordering::Relaxed);
    perf.transport.send_stalls_total = STALLS.load(Ordering::Relaxed);
    acc.last = Some((now, perf));
}

/// The block for one window: rates, byte percentiles, the interval's
/// jitter. `carry` is the previous window's last stamp, so the first unit
/// of this window has a gap too.
pub fn window_perf(sent: &[Sent], carry: Option<f64>, rtts: &[f32], acked: u64, stalls: u64, window_ms: f64, counts: Counts) -> VrStreamPerf {
    let total_bytes: usize = sent.iter().map(|s| s.bytes).sum();
    let mut bytes: Vec<f32> = sent.iter().map(|s| s.bytes as f32).collect();
    bytes.sort_by(f32::total_cmp);
    let stamps: Vec<f64> = carry.into_iter().chain(sent.iter().map(|s| s.at_ms)).collect();
    let interval = IntervalStats::from_timestamps_ms(&stamps);
    let mut rtts = rtts.to_vec();
    rtts.sort_by(f32::total_cmp);
    let seconds = window_ms / 1e3;
    VrStreamPerf {
        window_age_ms: None,
        encoding: VrPerfEncoding {
            actual_mbps: (!sent.is_empty()).then(|| (total_bytes as f64 * 8.0 / 1e6 / seconds) as f32),
            bytes_per_frame_p50: quantile(&bytes, 0.5).map(|b| b as u64),
            bytes_per_frame_p95: quantile(&bytes, 0.95).map(|b| b as u64),
            keyframes: sent.iter().filter(|s| s.key).count() as u64,
            ..Default::default()
        },
        transport: VrPerfTransport {
            sent_bytes_per_s: (!sent.is_empty()).then(|| total_bytes as f64 / seconds),
            send_stalls: stalls,
            ack_rtt_ms: VrStageMs { p50: quantile(&rtts, 0.5), p95: quantile(&rtts, 0.95) },
            ..Default::default()
        },
        frames: VrPerfFrames {
            game_fps: per_second(counts.fed, window_ms),
            stream_fps: per_second(sent.len() as u64, window_ms),
            headset_fps: per_second(acked, window_ms),
            dropped_per_s: per_second(counts.replaced + counts.ring_dropped, window_ms).unwrap_or(0.0),
            skipped_per_s: per_second(counts.ring_skipped + counts.eye_skipped, window_ms).unwrap_or(0.0),
            interval_mean_ms: interval.map(|i| i.mean_ms),
            interval_stddev_ms: interval.map(|i| i.stddev_ms),
            interval_p50_ms: interval.map(|i| i.p50_ms),
            interval_p99_ms: interval.map(|i| i.p99_ms),
            interval_p99_minus_p50_ms: interval.map(|i| i.spread_ms()),
            ..Default::default()
        },
        process: VrPerfProcess::default(),
        wire: Default::default(),
    }
}

/// The eye wire's block ([`agent_proto_vr::VrPerfWire`]), set by the wire
/// connection once a second and cleared when it ends.
static WIRE: Mutex<Option<agent_proto_vr::VrPerfWire>> = Mutex::new(None);

/// The wire connection's newest second (`None`: no wire client).
pub fn wire(block: Option<agent_proto_vr::VrPerfWire>) {
    *WIRE.lock().unwrap_or_else(|e| e.into_inner()) = block;
}

/// The estimate of pose to photon: the game's pose-to-socket median plus
/// what the headset reports it spent decoding and showing. `None` with
/// no median or no headset figure.
pub fn pose_to_photon(total_p50: Option<f32>, decode: Option<f32>, display: Option<f32>) -> Option<f32> {
    if decode.is_none() && display.is_none() {
        return None;
    }
    Some(total_p50? + decode.unwrap_or(0.0) + display.unwrap_or(0.0))
}

/// The name `vr.stream.status` gives a codec.
pub fn codec_name(codec: Codec) -> &'static str {
    match codec {
        Codec::H264 => "h264",
        Codec::Hevc => "hevc",
    }
}

/// The roles' totals and the hottest threads out of `(name, percent)`
/// pairs: each role sums its threads; `hot` is the busiest eight over
/// 0.5 percent, most first.
pub fn summarize_threads(threads: &[(String, f32)]) -> (VrPerfProcess, Vec<VrThreadCpu>) {
    let mut out = VrPerfProcess::default();
    let role_sum = |role: &str| {
        let mut sum = None;
        for (name, pct) in threads {
            if thread_role(name) == Some(role) {
                *sum.get_or_insert(0.0) += pct;
            }
        }
        sum
    };
    out.guest_cpu_percent = role_sum("guest");
    out.render_cpu_percent = role_sum("render");
    out.encoder_cpu_percent = role_sum("encoder");
    out.sender_cpu_percent = role_sum("sender");
    let mut hot: Vec<VrThreadCpu> = threads
        .iter()
        .filter(|(_, pct)| *pct >= 0.5)
        .map(|(name, pct)| VrThreadCpu { name: name.clone(), role: thread_role(name).map(str::to_owned), cpu_percent: *pct })
        .collect();
    hot.sort_by(|a, b| b.cpu_percent.total_cmp(&a.cpu_percent));
    hot.truncate(8);
    (out, hot)
}

/// Percent of one core a CPU time delta is over a wall time delta; 0 for
/// a time that went backwards (a thread ended).
pub fn percent_of_core(cpu_s: f64, wall_s: f64) -> f32 {
    if wall_s <= 0.0 { 0.0 } else { (cpu_s.max(0.0) / wall_s * 100.0) as f32 }
}

/// The block a status call answers with: the last window aged, plus
/// what is read now.
pub fn current(timing: &VrStreamTiming, sizes: &VrStreamSizes) -> VrStreamPerf {
    let (mut perf, route, size, client) = {
        let acc = acc();
        let perf = acc.last.as_ref().map(|(at, p)| VrStreamPerf { window_age_ms: Some(at.elapsed().as_millis() as u64), ..p.clone() });
        (perf.unwrap_or_default(), acc.route, acc.size, acc.client)
    };
    let on = sizes.clients > 0;
    perf.encoding.encoder_queue_depth = sizes.pending_records;
    perf.encoding.keyframes_total = KEYFRAMES.load(Ordering::Relaxed);
    if on {
        perf.encoding.codec = Some(codec_name(crate::head_eyes::codec_of(crate::head_eyes::profile())).to_owned());
        if crate::head_eyes::profile() == crate::head_eyes::Profile::Immersive {
            perf.encoding.target_mbps = Some(crate::head_eyes::target_mbps() as f32);
        }
        perf.encoding.eye_width = size.map(|s| s.0 / 2);
        perf.encoding.eye_height = size.map(|s| s.1);
    }
    perf.transport.route = on.then(|| route.map(str::to_owned)).flatten();
    perf.transport.send_backlog_bytes = sizes.ring_bytes as u64;
    perf.transport.send_stalls_total = STALLS.load(Ordering::Relaxed);
    perf.transport.client_decode_ms = timing.client_decode_ms;
    perf.transport.client_display_ms = timing.client_display_ms;
    perf.transport.pose_to_photon_ms = pose_to_photon(timing.total.p50, timing.client_decode_ms, timing.client_display_ms);
    if let Some(wire) = WIRE.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        // Keep the headset measurement independent of the transport estimate.
        perf.wire = wire;
    }
    perf.transport.client_fps = client.fps;
    perf.transport.client_display_hz = client.display_hz;
    perf.transport.client_displayed = client.displayed;
    perf.transport.client_dropped = client.dropped;
    perf.frames.display_hz = client.display_hz;
    if !on {
        perf.frames.headset_fps = None;
    } else if let Some(fps) = client.fps {
        perf.frames.headset_fps = Some(fps);
    }
    let sample = process::sample();
    let (mut proc, hot) = summarize_threads(&sample.threads);
    proc.cpu_percent = sample.cpu_percent;
    proc.resident_bytes = sample.resident_bytes;
    proc.hot_threads = hot;
    proc.gpu_ms = timing.gpu.p50;
    perf.process = proc;
    perf
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(at_ms: f64, bytes: usize, key: bool) -> Sent {
        Sent { at_ms, bytes, key }
    }

    #[test]
    fn a_steady_second_of_units_gives_rates_and_no_jitter() {
        let sent: Vec<Sent> = (0..72).map(|i| unit(i as f64 * (1000.0 / 72.0), 250_000, i == 0)).collect();
        let counts = Counts { fed: 72, ..Default::default() };
        let p = window_perf(&sent, None, &[4.0, 5.0, 6.0], 72, 0, 1000.0, counts);
        assert_eq!(p.frames.stream_fps, Some(72.0));
        assert_eq!(p.frames.game_fps, Some(72.0));
        assert_eq!(p.frames.headset_fps, Some(72.0));
        assert_eq!(p.encoding.keyframes, 1);
        assert_eq!(p.encoding.bytes_per_frame_p50, Some(250_000));
        // 250 kB x 72 = 144 Mbit/s.
        assert!((p.encoding.actual_mbps.unwrap() - 144.0).abs() < 0.01);
        assert_eq!(p.transport.sent_bytes_per_s, Some(18_000_000.0));
        assert!(p.frames.interval_stddev_ms.unwrap() < 1e-3);
        assert_eq!(p.transport.ack_rtt_ms.p50, Some(5.0));
        assert_eq!(p.frames.dropped_per_s, 0.0);
    }

    #[test]
    fn a_hitch_and_the_drops_show() {
        let mut sent: Vec<Sent> = (0..10).map(|i| unit(i as f64 * 10.0, 100, false)).collect();
        sent.push(unit(190.0, 100, false));
        let counts = Counts { fed: 12, replaced: 2, ring_dropped: 1, ring_skipped: 1, eye_skipped: 1 };
        let p = window_perf(&sent, Some(-10.0), &[], 0, 3, 500.0, counts);
        assert_eq!(p.frames.dropped_per_s, 6.0);
        assert_eq!(p.frames.skipped_per_s, 4.0);
        assert_eq!(p.transport.send_stalls, 3);
        assert_eq!(p.frames.interval_p50_ms, Some(10.0));
        assert_eq!(p.frames.interval_p99_ms, Some(100.0));
        assert_eq!(p.frames.interval_p99_minus_p50_ms, Some(90.0));
        assert!(p.frames.interval_stddev_ms.unwrap() > 20.0);
        assert_eq!(p.transport.ack_rtt_ms, VrStageMs::default());
    }

    #[test]
    fn an_empty_window_reports_no_rates_not_zeros() {
        let p = window_perf(&[], None, &[], 0, 0, 1000.0, Counts::default());
        assert_eq!(p.encoding.actual_mbps, None);
        assert_eq!(p.transport.sent_bytes_per_s, None);
        assert_eq!(p.frames.interval_mean_ms, None);
        assert_eq!(p.frames.stream_fps, Some(0.0));
    }

    #[test]
    fn pose_to_photon_needs_a_headset_figure() {
        assert_eq!(pose_to_photon(Some(20.0), None, None), None);
        assert_eq!(pose_to_photon(Some(20.0), Some(4.0), Some(8.0)), Some(32.0));
        assert_eq!(pose_to_photon(Some(20.0), Some(4.0), None), Some(24.0));
        assert_eq!(pose_to_photon(None, Some(4.0), None), None);
    }

    #[test]
    fn threads_sum_by_role_and_list_the_hot_ones() {
        let threads: Vec<(String, f32)> = [("guest", 80.0), ("render", 30.0), ("head-eyes-encode", 12.0), ("head-pose-serve", 3.0), ("head-eyes-read", 4.0), ("idle", 0.1)]
            .into_iter()
            .map(|(n, p)| (n.to_owned(), p))
            .collect();
        let (p, hot) = summarize_threads(&threads);
        assert_eq!(p.guest_cpu_percent, Some(80.0));
        assert_eq!(p.render_cpu_percent, Some(30.0));
        assert_eq!(p.encoder_cpu_percent, Some(16.0));
        assert_eq!(p.sender_cpu_percent, Some(3.0));
        assert_eq!(hot.len(), 5);
        assert_eq!(hot[0].name, "guest");
        assert_eq!(hot[0].role.as_deref(), Some("guest"));
        assert!(summarize_threads(&[]).0.guest_cpu_percent.is_none());
    }

    #[test]
    fn cpu_percent_is_cpu_time_over_wall_time() {
        assert_eq!(percent_of_core(0.5, 1.0), 50.0);
        assert_eq!(percent_of_core(2.0, 1.0), 200.0);
        assert_eq!(percent_of_core(-1.0, 1.0), 0.0);
        assert_eq!(percent_of_core(1.0, 0.0), 0.0);
    }

    #[test]
    fn only_a_long_write_is_a_stall() {
        let before = STALLS.load(Ordering::Relaxed);
        write_took(Duration::from_millis(10));
        assert_eq!(STALLS.load(Ordering::Relaxed), before);
        write_took(STALL);
        assert!(STALLS.load(Ordering::Relaxed) > before);
    }

    #[test]
    fn loopback_is_usb_and_anything_else_is_lan() {
        route(Some("127.0.0.1".parse().unwrap()));
        assert_eq!(acc().route, Some("usb"));
        route(Some("192.168.1.20".parse().unwrap()));
        assert_eq!(acc().route, Some("lan"));
        route(None);
        assert_eq!(acc().route, None);
    }
}
