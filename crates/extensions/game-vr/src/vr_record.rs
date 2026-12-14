//! The headset's own motion kept and replayed
//! (docs/extensions/agent/agent-api-input.md, "Recording and replay").
//!
//! * Every immersive sample the pose server takes off a headset's POST
//!   ([`record`]) goes into a ring of the last [`RING_S`] seconds with the
//!   hand-aim tick it arrived on. It is always on; nothing records a
//!   replayed or injected sample.
//! * The ring is written to `vr-recordings/` under the cache directory when
//!   the last posting connection ends ([`save_session`]) and on
//!   `vr.record.save`. The file is little-endian binary, a magic, a count and
//!   one record per sample ([`encode`], [`decode`]).
//! * `vr.replay` posts a file's samples through
//!   [`crate::head_pose_server::apply_immersive`] at their recorded pace, the
//!   same path the headset takes, and after each game tick measures the hand
//!   ray's hit against the point the reticle is drawn at ([`aim_error`]).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration};
use timeline::host_clock::Instant;

use agent_proto::code;
use agent_proto_vr::{VrAimSample, VrAimSummary, VrRecordSaveParams, VrRecordStatus, VrRecordingInfo, VrRecordingsReply, VrReplayParams, VrReplayReply, VrReplayStatus, method};
use agent_proto::RpcError;
use input_hands::headset::PadSample;
use input_hands::hands::{Hand, Pose};

use crate::head_pose_server::{EyePose, ImmersivePose, Origin, XrPose};

/// How much of the headset's motion the ring keeps.
pub const RING_S: f64 = 600.0;
/// Session saves kept in the folder; older `session-*` files are removed.
const KEEP_SESSIONS: usize = 5;
const MAGIC: &[u8; 8] = b"H2VRREC\n";
const EXT: &str = "h2vr";

/// One recorded sample: milliseconds since the first, the hand-aim tick it
/// arrived on, and the sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rec {
    pub ms: u32,
    pub tick: u64,
    pub pose: ImmersivePose,
}

// ---- the file ----

struct W(Vec<u8>);

impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32s(&mut self, v: &[f32]) {
        for x in v {
            self.0.extend_from_slice(&x.to_le_bytes());
        }
    }
    fn pose(&mut self, p: &Pose) {
        self.f32s(&p.q);
        self.f32s(&p.p);
    }
}

/// `recs` as a file's bytes.
pub fn encode(recs: &[Rec]) -> Vec<u8> {
    let mut w = W(Vec::with_capacity(8 + 4 + recs.len() * 300));
    w.0.extend_from_slice(MAGIC);
    w.u32(recs.len() as u32);
    for r in recs {
        let p = &r.pose;
        w.u32(r.ms);
        w.u64(r.tick);
        w.i64(p.time);
        w.u64(p.id);
        w.u32(p.epoch);
        w.f32s(&p.head.q);
        w.f32s(&p.head.p);
        for e in &p.eyes {
            w.f32s(&e.q);
            w.f32s(&e.p);
            w.f32s(&e.fov);
        }
        w.f32s(&[p.origin.yaw]);
        w.f32s(&p.origin.p);
        w.u32(p.extent[0]);
        w.u32(p.extent[1]);
        w.u8(u8::from(p.hands.is_some()) | u8::from(p.pad.is_some()) << 1);
        if let Some(hands) = &p.hands {
            for h in hands {
                w.pose(&h.grip);
                w.pose(&h.aim);
                w.f32s(&h.v);
                w.f32s(&h.w);
                w.u8(h.ok);
            }
        }
        if let Some(pad) = &p.pad {
            w.u16(pad.b);
            w.u16(pad.edge);
            w.f32s(&[pad.lx, pad.ly, pad.rx, pad.ry, pad.lt, pad.rt, pad.lg, pad.rg]);
        }
    }
    w.0
}

struct R<'a>(&'a [u8]);

impl R<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or("the recording ends early")?;
        self.0 = rest;
        Ok(*head)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take()?))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take()?))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take()?))
    }
    fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(self.take()?))
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take()?))
    }
    fn arr<const N: usize>(&mut self) -> Result<[f32; N], String> {
        let mut out = [0.0; N];
        for v in &mut out {
            *v = self.f32()?;
        }
        Ok(out)
    }
    fn pose(&mut self) -> Result<Pose, String> {
        Ok(Pose { q: self.arr()?, p: self.arr()? })
    }
}

/// The records in a file's bytes.
pub fn decode(bytes: &[u8]) -> Result<Vec<Rec>, String> {
    let rest = bytes.strip_prefix(MAGIC.as_slice()).ok_or("not a VR recording")?;
    let mut r = R(rest);
    let count = r.u32()? as usize;
    let mut out = Vec::with_capacity(count.min(1 << 20));
    for _ in 0..count {
        let ms = r.u32()?;
        let tick = r.u64()?;
        let time = r.i64()?;
        let id = r.u64()?;
        let epoch = r.u32()?;
        let head = XrPose { q: r.arr()?, p: r.arr()? };
        let mut eyes = [EyePose::default(); 2];
        for e in &mut eyes {
            *e = EyePose { q: r.arr()?, p: r.arr()?, fov: r.arr()? };
        }
        let [yaw] = r.arr::<1>()?;
        let origin = Origin { yaw, p: r.arr()? };
        let extent = [r.u32()?, r.u32()?];
        let flags = r.u8()?;
        let hands = if flags & 1 != 0 {
            let mut hands = [Hand::default(); 2];
            for h in &mut hands {
                *h = Hand { grip: r.pose()?, aim: r.pose()?, v: r.arr()?, w: r.arr()?, ok: r.u8()? };
            }
            Some(hands)
        } else {
            None
        };
        let pad = if flags & 2 != 0 {
            let (b, edge) = (r.u16()?, r.u16()?);
            let [lx, ly, rx, ry, lt, rt, lg, rg] = r.arr::<8>()?;
            Some(PadSample { b, edge, lx, ly, rx, ry, lt, rt, lg, rg, ..Default::default() })
        } else {
            None
        };
        out.push(Rec { ms, tick, pose: ImmersivePose { head, eyes, time, id, epoch, origin, extent, hands, pad } });
    }
    if !r.0.is_empty() {
        return Err("the recording has bytes past its last sample".into());
    }
    Ok(out)
}

/// A recording's span in seconds.
pub fn span_s(recs: &[Rec]) -> f64 {
    match (recs.first(), recs.last()) {
        (Some(a), Some(b)) => f64::from(b.ms - a.ms) / 1000.0,
        _ => 0.0,
    }
}

// ---- the ring ----

struct Ring {
    start: Option<Instant>,
    recs: VecDeque<Rec>,
}

static RING: Mutex<Ring> = Mutex::new(Ring { start: None, recs: VecDeque::new() });

fn ring() -> MutexGuard<'static, Ring> {
    RING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Keeps one sample the headset posted, with the hand-aim tick it arrived on.
pub fn record(pose: &ImmersivePose) {
    let tick = crate::hand_aim_glue::last().map_or(0, |l| l.ticks);
    let mut ring = ring();
    let start = *ring.start.get_or_insert_with(Instant::now);
    let ms = u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX);
    push(&mut ring.recs, Rec { ms, tick, pose: *pose });
}

/// Appends `rec` and drops what is more than [`RING_S`] older than it.
fn push(recs: &mut VecDeque<Rec>, rec: Rec) {
    recs.push_back(rec);
    let keep = (RING_S * 1000.0) as u32;
    while recs.front().is_some_and(|f| rec.ms.saturating_sub(f.ms) > keep) {
        recs.pop_front();
    }
}

/// The ring's samples, oldest first.
pub fn snapshot() -> Vec<Rec> {
    ring().recs.iter().copied().collect()
}

/// Empties the ring (a test's).
pub fn reset() {
    let mut ring = ring();
    ring.recs.clear();
    ring.start = None;
}

// ---- files ----

/// Where recordings live.
pub fn dir() -> PathBuf {
    agent_proto::cache_dir().join("vr-recordings")
}

fn clean_name(name: &str) -> Result<String, String> {
    let stem = name.strip_suffix(&format!(".{EXT}")).unwrap_or(name);
    if stem.is_empty() || stem.len() > 80 || !stem.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) || stem.starts_with('.') {
        return Err("`name` is letters, digits, - _ . (up to 80)".into());
    }
    Ok(stem.to_owned())
}

fn unix_s() -> u64 {
    timeline::host_clock::system_now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Writes `recs` as `<dir>/<name>.h2vr`, atomically.
pub fn write_file(dir: &Path, name: &str, recs: &[Rec]) -> Result<VrRecordingInfo, String> {
    let name = clean_name(name)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{name}.{EXT}"));
    let tmp = dir.join(format!(".{name}.tmp"));
    let bytes = encode(recs);
    std::fs::write(&tmp, &bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(VrRecordingInfo {
        name,
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        samples: recs.len() as u64,
        span_s: span_s(recs),
    })
}

/// Saves the ring as `name` (default `vr-<unix seconds>`).
pub fn save(name: Option<&str>) -> Result<VrRecordingInfo, String> {
    let recs = snapshot();
    if recs.is_empty() {
        return Err("nothing recorded: no headset has posted".into());
    }
    let name = name.map_or_else(|| format!("vr-{}", unix_s()), str::to_owned);
    write_file(&dir(), &name, &recs)
}

/// The session's end: the ring saved as `session-<unix seconds>`, the older
/// session files beyond [`KEEP_SESSIONS`] removed.
pub fn save_session() {
    let recs = snapshot();
    if recs.is_empty() {
        return;
    }
    let dir = dir();
    match write_file(&dir, &format!("session-{}", unix_s()), &recs) {
        Ok(info) => logging::info!(target: "vr_record", "saved {} samples, {:.1} s to {}", info.samples, info.span_s, info.path),
        Err(why) => logging::warn!(target: "vr_record", "{why}"),
    }
    let mut sessions: Vec<_> = list_in(&dir).into_iter().filter(|f| f.name.starts_with("session-")).collect();
    for old in sessions.drain(KEEP_SESSIONS.min(sessions.len())..) {
        let _ = std::fs::remove_file(old.path);
    }
}

/// Reads `bytes`' header only: the count and the span.
fn peek(bytes: &[u8]) -> Option<(u64, f64)> {
    let recs = decode(bytes).ok()?;
    Some((recs.len() as u64, span_s(&recs)))
}

/// The recordings in `dir`, newest first.
pub fn list_in(dir: &Path) -> Vec<VrRecordingInfo> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<(std::time::SystemTime, VrRecordingInfo)> = read
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == EXT))
        .filter_map(|e| {
            let path = e.path();
            let meta = e.metadata().ok()?;
            let (samples, span_s) = peek(&std::fs::read(&path).ok()?)?;
            let name = path.file_stem()?.to_str()?.to_owned();
            Some((
                meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                VrRecordingInfo { name, path: path.display().to_string(), bytes: meta.len(), samples, span_s },
            ))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.name.cmp(&a.1.name)));
    files.into_iter().map(|f| f.1).collect()
}

/// A recording by name (in [`dir`]) or by path.
pub fn load(file: &str) -> Result<Vec<Rec>, String> {
    let path = if file.contains('/') || file.contains('\\') {
        PathBuf::from(file)
    } else {
        dir().join(format!("{}.{EXT}", clean_name(file)?))
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

// ---- aim error ----

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (n.is_finite() && n > 1e-6).then(|| v.map(|c| c / n))
}

/// The hand ray against the reticle's: the angle between their directions in
/// degrees, and the metres between the ray's hit and the reticle's point when
/// both met something. `None` when a direction is empty.
pub fn aim_error(
    ray_origin: [f32; 3],
    ray_dir: [f32; 3],
    hit: Option<f32>,
    reticle_origin: [f32; 3],
    reticle_dir: [f32; 3],
    reticle_distance: Option<f32>,
    unit_m: f32,
) -> Option<(f32, Option<f32>)> {
    let (a, b) = (unit(ray_dir)?, unit(reticle_dir)?);
    let dot = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
    let deg = dot.acos().to_degrees();
    let gap = hit.zip(reticle_distance).filter(|(h, d)| h.is_finite() && d.is_finite()).map(|(h, d)| {
        let p = [0, 1, 2].map(|i| ray_origin[i] + a[i] * h);
        let q = [0, 1, 2].map(|i| reticle_origin[i] + b[i] * d);
        ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt() * unit_m
    });
    Some((deg, gap))
}

/// The newest tick's aim error from `vr.rig`'s record, with its tick and
/// the reticle's source.
fn measure() -> Option<(u64, f32, Option<f32>, String)> {
    let rig = crate::vr_rig::reply(None);
    let hand = rig.hand.as_ref()?;
    let point = rig.aim_point.as_ref()?;
    let (deg, gap) = aim_error(
        hand.ray_origin,
        hand.ray_dir,
        rig.hit_distance,
        point.origin,
        point.dir,
        point.distance,
        rig.unit_m,
    )?;
    Some((rig.tick, deg, gap, point.source.clone()))
}

/// The summary of `samples`.
pub fn summarize(samples: &[VrAimSample]) -> VrAimSummary {
    let n = samples.len() as u64;
    if n == 0 {
        return VrAimSummary::default();
    }
    let gaps: Vec<f32> = samples.iter().filter_map(|s| s.gap_m).collect();
    VrAimSummary {
        n,
        mean_deg: samples.iter().map(|s| s.error_deg).sum::<f32>() / n as f32,
        max_deg: samples.iter().map(|s| s.error_deg).fold(0.0, f32::max),
        mean_gap_m: (!gaps.is_empty()).then(|| gaps.iter().sum::<f32>() / gaps.len() as f32),
        max_gap_m: (!gaps.is_empty()).then(|| gaps.iter().copied().fold(0.0, f32::max)),
    }
}

// ---- replay ----

#[derive(Default)]
struct Replay {
    playing: bool,
    file: Option<String>,
    posted: u64,
    total: u64,
    dropped: u64,
    samples: Vec<VrAimSample>,
    stop: Option<Arc<AtomicBool>>,
}

static REPLAY: Mutex<Replay> = Mutex::new(Replay {
    playing: false,
    file: None,
    posted: 0,
    total: 0,
    dropped: 0,
    samples: Vec::new(),
    stop: None,
});

fn replay() -> MutexGuard<'static, Replay> {
    REPLAY.lock().unwrap_or_else(|e| e.into_inner())
}

fn replay_status(with_samples: bool) -> VrReplayStatus {
    let r = replay();
    VrReplayStatus {
        playing: r.playing,
        file: r.file.clone(),
        posted: r.posted,
        total: r.total,
        dropped: r.dropped,
        aim: summarize(&r.samples),
        samples: if with_samples { r.samples.clone() } else { Vec::new() },
    }
}

/// The samples `from_s..=to_s` of `recs`, seconds from the first.
pub fn slice(recs: &[Rec], from_s: Option<f64>, to_s: Option<f64>) -> Vec<Rec> {
    let Some(first) = recs.first() else { return Vec::new() };
    let t = |r: &Rec| f64::from(r.ms - first.ms) / 1000.0;
    recs.iter().filter(|r| from_s.is_none_or(|a| t(r) >= a) && to_s.is_none_or(|b| t(r) <= b)).copied().collect()
}

/// `recs` as they are posted: the epochs rebased to `base_epoch` (one above
/// what the game holds, so the first sample lands over it), the ids as
/// recorded.
pub fn rebased(recs: &[Rec], base_epoch: u32) -> Vec<ImmersivePose> {
    let first = recs.first().map_or(0, |r| r.pose.epoch);
    recs.iter()
        .map(|r| ImmersivePose { epoch: base_epoch.saturating_add(r.pose.epoch.saturating_sub(first)), ..r.pose })
        .collect()
}

/// Posts `recs` through `post` at their recorded pace over `speed`, calling
/// `after(index)` once each is posted. `wait` sleeps; `stop` ends early.
/// Returns how many were posted.
pub fn play(
    recs: &[Rec],
    poses: &[ImmersivePose],
    speed: f64,
    stop: &AtomicBool,
    post: &mut dyn FnMut(ImmersivePose) -> bool,
    after: &mut dyn FnMut(usize, f64, bool),
    wait: &mut dyn FnMut(Duration),
) -> usize {
    let Some(first) = recs.first() else { return 0 };
    let began = Instant::now();
    for (i, (r, pose)) in recs.iter().zip(poses).enumerate() {
        let due = Duration::from_secs_f64(f64::from(r.ms - first.ms) / 1000.0 / speed);
        loop {
            if stop.load(Ordering::SeqCst) {
                return i;
            }
            let now = began.elapsed();
            if now >= due {
                break;
            }
            wait(due - now);
        }
        let took = post(*pose);
        after(i, f64::from(r.ms - first.ms) / 1000.0, took);
    }
    recs.len()
}

fn start_replay(params: VrReplayParams) -> Result<VrReplayReply, String> {
    let speed = params.speed.unwrap_or(1.0);
    if !(speed.is_finite() && speed > 0.0) {
        return Err("`speed` is a positive number".into());
    }
    if [params.from_s, params.to_s].iter().flatten().any(|v| !v.is_finite() || *v < 0.0) {
        return Err("`from_s` and `to_s` are seconds from the first sample".into());
    }
    let all = load(&params.file)?;
    let recs = slice(&all, params.from_s, params.to_s);
    if recs.is_empty() {
        return Err("no samples in that range".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut r = replay();
        if r.playing {
            return Err("a replay is already playing: stop it with vr.replay.stop".into());
        }
        *r = Replay {
            playing: true,
            file: Some(params.file.clone()),
            total: recs.len() as u64,
            stop: Some(Arc::clone(&stop)),
            ..Replay::default()
        };
    }
    let reply = VrReplayReply { file: params.file, samples: recs.len() as u64, span_s: span_s(&recs), speed };
    std::thread::Builder::new()
        .name("vr-replay".into())
        .spawn(move || {
            let base = crate::head_pose_server::immersive_pose().map_or(1, |p| p.epoch.saturating_add(1));
            let poses = rebased(&recs, base);
            let mut last_tick = None;
            let mut post = |pose| crate::head_pose_server::apply_immersive(pose);
            let mut after = |i: usize, t_s: f64, took: bool| {
                let mut r = replay();
                r.posted = i as u64 + 1;
                if !took {
                    r.dropped += 1;
                }
                drop(r);
                if let Some((tick, error_deg, gap_m, source)) = measure()
                    && last_tick != Some(tick)
                {
                    last_tick = Some(tick);
                    replay().samples.push(VrAimSample { sample: i as u64, tick, t_s, error_deg, gap_m, source });
                }
            };
            let mut wait = |d: Duration| std::thread::sleep(d.min(Duration::from_millis(5)));
            play(&recs, &poses, speed, &stop, &mut post, &mut after, &mut wait);
            replay().playing = false;
        })
        .map_err(|e| format!("the replay thread did not start: {e}"))?;
    Ok(reply)
}

fn stop_replay() -> VrReplayStatus {
    if let Some(stop) = replay().stop.as_ref() {
        stop.store(true, Ordering::SeqCst);
    }
    // The thread ends within one wait; give it a moment so the reply is final.
    for _ in 0..50 {
        if !replay().playing {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    replay_status(true)
}

fn status() -> VrRecordStatus {
    let ring = ring();
    let recs: Vec<&Rec> = ring.recs.iter().collect();
    let span = match (recs.first(), recs.last()) {
        (Some(a), Some(b)) => f64::from(b.ms - a.ms) / 1000.0,
        _ => 0.0,
    };
    let (samples, tick) = (recs.len() as u64, recs.last().map_or(0, |r| r.tick));
    drop(ring);
    VrRecordStatus {
        recording: samples > 0,
        samples,
        span_s: span,
        ring_s: RING_S,
        tick,
        dir: dir().display().to_string(),
        replay: replay_status(false),
    }
}

fn encode_json<T: serde::Serialize>(v: T) -> Result<serde_json::Value, RpcError> {
    serde_json::to_value(v).map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string()))
}

fn parse<T: serde::de::DeserializeOwned + Default>(params: serde_json::Value) -> Result<T, RpcError> {
    if params.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(params).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))
}

/// The five agent methods.
pub fn install(agent: &agent::Agent) {
    let invalid = |why: String| RpcError::new(code::INVALID_PARAMS, why);
    agent.add_method(method::VR_RECORD_STATUS, agent::Access::Read, |_| encode_json(status()));
    agent.add_method(method::VR_RECORD_SAVE, agent::Access::Act, move |params| {
        let p: VrRecordSaveParams = parse(params)?;
        encode_json(save(p.name.as_deref()).map_err(invalid)?)
    });
    agent.add_method(method::VR_RECORDINGS, agent::Access::Read, |_| {
        let dir = dir();
        let files = list_in(&dir);
        encode_json(VrRecordingsReply { dir: dir.display().to_string(), files })
    });
    agent.add_method(method::VR_REPLAY, agent::Access::Act, move |params| {
        let p = serde_json::from_value::<VrReplayParams>(params).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))?;
        encode_json(start_replay(p).map_err(|w| RpcError::new(code::INVALID_PARAMS, w))?)
    });
    agent.add_method(method::VR_REPLAY_STOP, agent::Access::Act, |_| encode_json(stop_replay()));
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as TestLock;

    use super::*;

    /// The ring and the replay are process-wide.
    static SERIAL: TestLock<()> = TestLock::new(());

    fn sample(i: u32) -> Rec {
        let f = i as f32;
        let hand = |s: f32| Hand {
            grip: Pose { q: [0.0, 0.0, 0.0, 1.0], p: [s, f * 0.01, -0.3] },
            aim: Pose { q: [0.0, std::f32::consts::FRAC_1_SQRT_2, 0.0, std::f32::consts::FRAC_1_SQRT_2], p: [s, f * 0.01, -0.4] },
            v: [f, 0.0, 0.5],
            w: [0.0, f, 0.25],
            ok: 3,
        };
        Rec {
            ms: i * 11,
            tick: u64::from(i / 3),
            pose: ImmersivePose {
                head: XrPose { q: [0.0, 0.1 * f, 0.0, 1.0], p: [0.0, 1.6, f * 0.001] },
                eyes: [EyePose { q: [0.0, 0.0, 0.0, 1.0], p: [-0.03, 1.6, 0.0], fov: [-0.8, 0.8, 0.8, -0.8] }; 2],
                time: i64::from(i) * 11_111_111,
                id: u64::from(i) + 1,
                epoch: 1 + i / 4,
                origin: Origin { yaw: 0.25, p: [1.0, 0.0, 2.0] },
                extent: [1832, 1920],
                hands: (i % 5 != 4).then(|| [hand(-0.2), hand(0.2)]),
                pad: (i % 2 == 0).then(|| PadSample { b: 5, edge: 1, lx: 0.5, ly: -0.5, rx: f, ry: 0.0, lt: 0.0, rt: 1.0, lg: 0.1, rg: 0.9, ..Default::default() }),
            },
        }
    }

    fn many(n: u32) -> Vec<Rec> {
        (0..n).map(sample).collect()
    }

    #[test]
    fn a_recording_round_trips_byte_exact_through_the_file() {
        let recs = many(40);
        let bytes = encode(&recs);
        let back = decode(&bytes).unwrap();
        assert_eq!(back, recs);
        assert_eq!(encode(&back), bytes);
        let dir = std::env::temp_dir().join(format!("h2-vr-record-{}", std::process::id()));
        let info = write_file(&dir, "round.h2vr", &recs).unwrap();
        assert_eq!((info.samples, info.name.as_str()), (40, "round"));
        assert_eq!(std::fs::read(&info.path).unwrap(), bytes);
        assert_eq!(list_in(&dir).iter().map(|f| (f.name.as_str(), f.samples)).collect::<Vec<_>>(), [("round", 40)]);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
        assert!(decode(b"nope").is_err());
        assert!(clean_name("../x").is_err());
    }

    #[test]
    fn the_ring_keeps_the_last_ten_minutes_in_order() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        for i in 0..5 {
            record(&sample(i).pose);
        }
        let got = snapshot();
        assert_eq!(got.iter().map(|r| r.pose.id).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        assert!(got.windows(2).all(|w| w[0].ms <= w[1].ms));
        reset();
        let mut recs = VecDeque::new();
        for i in 0..3u32 {
            push(&mut recs, Rec { ms: i * 400_000, ..sample(i) });
        }
        let ids: Vec<_> = recs.iter().map(|r| r.pose.id).collect();
        assert_eq!(ids, [2, 3], "the first is 800 s behind the newest");
    }

    #[test]
    fn a_replay_posts_the_recorded_samples_in_order_and_measures_per_tick() {
        let recs = many(12);
        let poses = rebased(&recs, 7);
        let mut posted = Vec::new();
        let mut seen = Vec::new();
        let stop = AtomicBool::new(false);
        let n = play(
            &recs,
            &poses,
            1000.0,
            &stop,
            &mut |p| {
                posted.push(p);
                true
            },
            &mut |i, t, took| seen.push((i, t, took)),
            &mut |d| std::thread::sleep(d),
        );
        assert_eq!(n, 12);
        assert_eq!(posted.len(), 12);
        for (i, (p, r)) in posted.iter().zip(&recs).enumerate() {
            assert_eq!(ImmersivePose { epoch: r.pose.epoch, ..*p }, r.pose, "sample {i}");
            assert_eq!(p.epoch, 7 + r.pose.epoch - 1, "epochs keep their steps, rebased above the held one");
        }
        assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), (0..12).collect::<Vec<_>>());
        assert!((seen[11].1 - 0.121).abs() < 1e-9);
        // A stop ends it where it is.
        let halt = AtomicBool::new(false);
        let mut count = 0;
        let n = play(&recs, &poses, 1000.0, &halt, &mut |_| {
            count += 1;
            halt.store(count == 3, Ordering::SeqCst);
            true
        }, &mut |_, _, _| {}, &mut |d| std::thread::sleep(d));
        assert_eq!((n, count), (3, 3));
    }

    #[test]
    fn a_range_and_a_speed_pick_the_samples_and_the_pace() {
        let recs = many(100);
        let part = slice(&recs, Some(0.22), Some(0.55));
        assert_eq!(part.first().map(|r| r.ms), Some(220));
        assert_eq!(part.last().map(|r| r.ms), Some(550));
        assert_eq!(slice(&recs, Some(50.0), None).len(), 0);
        assert!(start_replay(VrReplayParams { file: "x".into(), speed: Some(0.0), ..Default::default() }).is_err());
    }

    #[test]
    fn aim_error_is_the_angle_and_the_gap_between_hit_and_reticle() {
        let (deg, gap) = aim_error([0.0; 3], [0.0, 0.0, -1.0], Some(10.0), [0.0; 3], [0.0, 0.0, -1.0], Some(10.0), 1.0).unwrap();
        assert!(deg.abs() < 1e-3 && gap.unwrap().abs() < 1e-5);
        let (deg, gap) = aim_error([0.0; 3], [1.0, 0.0, 0.0], Some(2.0), [0.0; 3], [0.0, 1.0, 0.0], Some(2.0), 0.5).unwrap();
        assert!((deg - 90.0).abs() < 1e-3);
        assert!((gap.unwrap() - 2.0f32.sqrt() * 2.0 * 0.5).abs() < 1e-4);
        let (_, gap) = aim_error([0.0; 3], [1.0, 0.0, 0.0], None, [0.0; 3], [1.0, 0.0, 0.0], Some(2.0), 1.0).unwrap();
        assert_eq!(gap, None, "a miss has no point");
        assert!(aim_error([0.0; 3], [0.0; 3], None, [0.0; 3], [1.0, 0.0, 0.0], None, 1.0).is_none());
        let s = |e, g| VrAimSample { error_deg: e, gap_m: g, ..Default::default() };
        let sum = summarize(&[s(1.0, Some(0.5)), s(3.0, None)]);
        assert_eq!((sum.n, sum.mean_deg, sum.max_deg, sum.mean_gap_m), (2, 2.0, 3.0, Some(0.5)));
    }
}
