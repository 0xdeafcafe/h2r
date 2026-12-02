//! The eye stream: the presented frame as Annex-B H.264 for a headset's
//! page (docs/extensions/game/vr-head-look.md, "The eye stream").
//!
//! [`crate::frame_writer`]'s readback is the tap: at each sealed frame
//! whose present a `/eyes` client waits on ([`wants`], the pose
//! server's client count), the same readback that serves a capture and
//! `H2_BOOT_GFX` hands the presented frame here too ([`frame`]), and
//! the encoder turns its RGBA rows into H.264. Encoded access units
//! collect in a ring ([`drain`]) capped at [`CAP`], oldest dropped
//! first, and [`crate::head_pose_server`] writes the ring out as HTTP
//! chunks.
//!
//! The encoder is a sidecar `ffmpeg` (`crates/formats/movies`, the
//! movie transcode's own precedent for a user-owned encoder): the
//! frames go in as raw RGBA on its stdin and Annex-B comes back on its
//! stdout, split into access units by their delimiters
//! ([`split_units`]). An in-process VideoToolbox session was tried
//! first and every session in the game's process encodes exactly its
//! first frame and then answers kVTVideoEncoderMalfunctionErr, on a
//! dedicated thread, with the software encoder, on synthetic frames
//! and at any cadence, while the same session in a bare process
//! encodes on (the `/eyes-selftest` route held that bisect); the
//! sidecar is the stream's answer until that poisoning is understood.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// The answer a readback carries for one presented frame: its size and
/// the tightly packed RGBA8 rows, top row first (the shape of
/// `native_render::ReadbackResult`, spelled here so this module
/// compiles without the renderer).
pub type ReadbackResult = Result<((u32, u32), Vec<u8>), String>;

/// One encoded access unit in the ring: the entry's place in the
/// stream, and its Annex-B bytes. `seq` counts pushes, so a client can
/// note the entries a full ring dropped before it connected.
#[derive(Debug, Clone)]
pub struct Entry {
    pub seq: u64,
    pub bytes: Vec<u8>,
}

/// The ring's ceiling, in encoded bytes. A client slower than the
/// encoder loses the front: a live stream is worth fresh over whole.
const CAP: usize = 8 * 1024 * 1024;

/// The ring, and how many encoded bytes it holds. The newest key access
/// unit sits outside the cap ([`last_key`]): a client joining between
/// key frames starts at it, not at the next one.
#[derive(Default)]
struct Ring {
    queue: VecDeque<Entry>,
    bytes: usize,
    key: Option<Entry>,
}

static RING: Mutex<Ring> = Mutex::new(Ring {
    queue: VecDeque::new(),
    bytes: 0,
    key: None,
});
static RING_ADDED: Condvar = Condvar::new();
/// The next entry's `seq`.
static SEQ: AtomicU64 = AtomicU64::new(1);
/// The `/eyes` connections on the stream.
static CLIENTS: AtomicUsize = AtomicUsize::new(0);
/// The encoder failed to start and will not retry.
static BROKEN: AtomicBool = AtomicBool::new(false);

/// Counts one `/eyes` connection in; [`wants`] turns true.
pub fn attach() {
    CLIENTS.fetch_add(1, Ordering::Relaxed);
}

/// Counts one `/eyes` connection out; stops at zero, so an extra
/// detach for a connection that never attached does not go negative.
pub fn detach() {
    let _ = CLIENTS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
}

/// A client is on the stream. The frame writer asks this of every
/// sealed frame: one relaxed load when the stream is off.
pub fn wants() -> bool {
    CLIENTS.load(Ordering::Relaxed) > 0
}

/// This build encodes: false when the sidecar `ffmpeg` cannot be
/// found or has failed.
pub fn available() -> bool {
    !BROKEN.load(Ordering::Relaxed) && encoder::available()
}

/// One presented frame, from the frame writer's readback closure on
/// the render thread. A frame nobody waits on stops here; a failed
/// readback is dropped.
pub fn frame(result: &ReadbackResult) {
    if !wants() {
        return;
    }
    FED.fetch_add(1, Ordering::Relaxed);
    tell();
    let Ok((size, rgba)) = result else {
        return;
    };
    encoder::encode(*size, rgba, next_record(*size));
}

/// How the stream encodes.
///
/// `Preview` is the page's stream: the frame halved, x264, a key every
/// 30 frames, no render record. `Immersive` is the headset's: the full
/// frame (both eye targets side by side), hardware H.264, no B-frames
/// and no lookahead, a render record SEI in every access unit
/// ([`crate::render_record`]) and a fresh IDR after a gap in the feed
/// ([`GAP`]). Chosen per `/eyes` connection (`?profile=immersive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Preview,
    Immersive,
}

static IMMERSIVE: AtomicBool = AtomicBool::new(false);

/// Picks the profile for the next frames; the sidecar respawns at the
/// change.
pub fn set_profile(profile: Profile) {
    IMMERSIVE.store(profile == Profile::Immersive, Ordering::Relaxed);
}

/// The profile in force.
pub fn profile() -> Profile {
    if IMMERSIVE.load(Ordering::Relaxed) {
        Profile::Immersive
    } else {
        Profile::Preview
    }
}

/// A feed gap that ends the sidecar: the next frame starts a fresh
/// one, whose first access unit is an IDR, so a decoder that lost
/// frames across the gap recovers at once.
const GAP: Duration = Duration::from_millis(250);

/// The pose the next frames are drawn from, latched by the pose server
/// (lane 1's `ImmersivePose`; a stub until it lands).
static LATEST_POSE: Mutex<Option<crate::render_record::ImmersivePose>> = Mutex::new(None);
static FRAME_ID: AtomicU64 = AtomicU64::new(1);

/// Latches the pose the frames from now on are drawn from.
pub fn latch_pose(pose: crate::render_record::ImmersivePose) {
    *LATEST_POSE.lock().unwrap_or_else(|e| e.into_inner()) = Some(pose);
}

/// The render record for the frame being fed: a fresh frame id, the
/// latched pose (the default one, in floating mode, when none was
/// latched) and the two eye rectangles, the frame's halves.
fn next_record(size: (u32, u32)) -> crate::render_record::RenderRecord {
    use crate::render_record::{Mode, Rect, RenderRecord};
    let pose = *LATEST_POSE.lock().unwrap_or_else(|e| e.into_inner());
    let half = (size.0 / 2) as u16;
    let high = size.1 as u16;
    RenderRecord {
        frame_id: FRAME_ID.fetch_add(1, Ordering::Relaxed),
        mode: if pose.is_some() && profile() == Profile::Immersive {
            Mode::Immersive
        } else {
            Mode::Floating
        },
        pose: pose.unwrap_or_default(),
        rects: [
            Rect { x: 0, y: 0, w: half, h: high },
            Rect { x: half, y: 0, w: half, h: high },
        ],
    }
}

/// Stamps the access units a sidecar produced with the records of the
/// frames it was fed, in order (no B-frames: output order is input
/// order). A unit with no record left goes out as it is.
fn stamp(
    units: Vec<Vec<u8>>,
    pending: &mut VecDeque<crate::render_record::RenderRecord>,
) -> Vec<Vec<u8>> {
    units
        .into_iter()
        .map(|unit| match pending.pop_front() {
            Some(record) => crate::render_record::insert_sei(&unit, &record),
            None => unit,
        })
        .collect()
}

/// The frames the readback has handed over, for the once-a-second
/// `head eyes: fed` line while a client is on.
static FED: AtomicU64 = AtomicU64::new(0);
static LAST_TELL: AtomicU64 = AtomicU64::new(0);
static START: std::sync::LazyLock<std::time::Instant> =
    std::sync::LazyLock::new(std::time::Instant::now);

/// A heartbeat while the stream runs: what the tap fed, once a second.
fn tell() {
    let second = START.elapsed().as_secs();
    let told = LAST_TELL.swap(second, Ordering::Relaxed);
    if second > told {
        eprintln!("head eyes: fed {}", FED.load(Ordering::Relaxed));
    }
}

/// Three synthetic frames through the sidecar, for `GET
/// /eyes-selftest`: what the run answered, saying whether the encoder
/// runs in this process at all.
pub fn selftest() -> String {
    encoder::selftest()
}

/// Pushes one entry onto the ring, evicting from the front while the
/// ring is past [`CAP`]. Empty bytes are refused: an empty entry would
/// read as the chunked stream's end. A key access unit also becomes the
/// pinned one.
fn push(bytes: Vec<u8>) {
    if bytes.is_empty() {
        return;
    }
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let key = carries_key(&bytes);
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    if key {
        ring.key = Some(Entry {
            seq,
            bytes: bytes.clone(),
        });
    }
    ring.bytes += bytes.len();
    ring.queue.push_back(Entry { seq, bytes });
    while ring.bytes > CAP
        && let Some(front) = ring.queue.pop_front()
    {
        ring.bytes -= front.bytes.len();
    }
    drop(ring);
    RING_ADDED.notify_one();
}

/// Whether Annex-B bytes carry a random access point: a sequence
/// parameter set (7) or an IDR slice (5) behind a start code.
fn carries_key(bytes: &[u8]) -> bool {
    (0..bytes.len().saturating_sub(4)).any(|at| {
        bytes[at..].starts_with(&START_CODE) && matches!(bytes[at + 4] & 0x1f, 5 | 7)
    })
}

/// The pinned key access unit: what a client joining between key frames
/// starts at ([`crate::head_pose_server::serve_eyes`] writes it first).
pub(crate) fn last_key() -> Option<Entry> {
    RING.lock()
        .unwrap_or_else(|e| e.into_inner())
        .key
        .clone()
}

/// Waits up to `timeout` for entries and takes everything queued. An
/// empty Vec is a quiet stream, not an end: the caller polls on.
pub fn drain(timeout: Duration) -> Vec<Entry> {
    let deadline = Instant::now() + timeout;
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    while ring.queue.is_empty() {
        let Some(wait) = deadline.checked_duration_since(Instant::now()) else {
            return Vec::new();
        };
        if wait.is_zero() {
            return Vec::new();
        }
        ring = RING_ADDED
            .wait_timeout(ring, wait)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    ring.bytes = 0;
    ring.queue.drain(..).collect()
}

/// The long form of the H.264 start code.
const START_CODE: [u8; 4] = [0, 0, 0, 1];

/// Splits Annex-B bytes into access units at their delimiters: a unit
/// ends where the next delimiter NAL (type 9, the `aud=1` the sidecar
/// asks for) or a sequence or picture parameter set (7, 8) after a
/// slice begins, so
/// every ring entry ends a whole frame and a client joining the stream
/// at any entry has the parameter sets ahead of the frame that needs
/// them. What is left over is the start of a unit still arriving.
fn split_units(bytes: &[u8]) -> (Vec<Vec<u8>>, &[u8]) {
    let mut units = Vec::new();
    let mut start = 0usize;
    let mut at = 0usize;
    // A parameter set heads a new unit only after a slice: behind a
    // delimiter (x264's AUD, SPS, PPS, IDR) it stays with its key frame,
    // so the pinned key unit carries the sets its slice needs.
    let mut has_slice = false;
    while at + 4 < bytes.len() {
        if bytes[at..].starts_with(&START_CODE) {
            let kind = bytes[at + 4] & 0x1f;
            let ends = match kind {
                9 => true,
                7 | 8 => has_slice,
                _ => false,
            };
            if ends && at > start {
                units.push(bytes[start..at].to_vec());
                start = at;
                has_slice = false;
            }
            if (1..=5).contains(&kind) {
                has_slice = true;
            }
            at += 4;
        } else {
            at += 1;
        }
    }
    (units, &bytes[start..])
}

/// The sidecar encoder behind [`frame`] and [`available`].
#[cfg(feature = "head-eyes")]
mod encoder {
    use std::io::{Read, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::OnceLock;
    use std::sync::atomic::Ordering;
    use std::thread;
    use std::time::Duration;

    use super::{BROKEN, GAP, Profile, push, split_units, stamp};
    use crate::render_record::RenderRecord;
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::time::Instant;

    /// The records of the frames the live sidecar was fed and has not
    /// yet answered, oldest first ([`stamp`] takes them in order).
    static PENDING: Mutex<VecDeque<RenderRecord>> = Mutex::new(VecDeque::new());

    /// The encoder thread's inbox. The encode is handed off the render
    /// thread entirely; two frames of room, and a third frame arriving
    /// before the thread took one is dropped, the live edge over the
    /// backlog.
    static INBOX: OnceLock<std::sync::mpsc::SyncSender<Job>> = OnceLock::new();

    /// One presented frame for the encoder thread.
    struct Job {
        size: (u32, u32),
        profile: Profile,
        record: RenderRecord,
        rgba: Vec<u8>,
        /// The time since the render thread offered the frame before
        /// this one: the feed's own gap, whatever the encoder thread was
        /// doing (a new sidecar's first write blocks while VideoToolbox
        /// starts, longer than [`GAP`]).
        gap: Duration,
    }

    /// When the render thread last offered a frame.
    static LAST_OFFER: Mutex<Option<Instant>> = Mutex::new(None);

    /// One live sidecar: the child process, its stdin and the size it
    /// was spawned for. A frame of a different size ends it and the
    /// next frame spawns a new one.
    struct Sidecar {
        child: Child,
        stdin: ChildStdin,
        size: (u32, u32),
        profile: Profile,
    }

    /// Whether `ffmpeg` is on the PATH; looked up once.
    fn found() -> bool {
        static FOUND: OnceLock<bool> = OnceLock::new();
        *FOUND.get_or_init(|| {
            Command::new("ffmpeg")
                .arg("-version")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        })
    }

    /// This build encodes when the sidecar can be run.
    pub(super) fn available() -> bool {
        found()
    }

    /// Spawns the sidecar for frames of `size`: raw RGBA in on stdin,
    /// Annex-B H.264 out on stdout, x264's headers repeated ahead of
    /// every key frame and an access-unit delimiter ahead of every
    /// frame (what [`super::split_units`] cuts on).
    fn spawn(size: (u32, u32), profile: Profile) -> Option<(Sidecar, std::process::ChildStdout)> {
        let args = match profile {
            Profile::Preview => preview_args(size),
            Profile::Immersive => immersive_args(size),
        };
        let mut child = Command::new("ffmpeg")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        PENDING.lock().unwrap_or_else(|e| e.into_inner()).clear();
        Some((
            Sidecar {
                child,
                stdin,
                size,
                profile,
            },
            stdout,
        ))
    }

    /// The immersive sidecar's arguments: the full RGBA frame in, NV12
    /// out of ffmpeg's own scaler (swscale, about 4 ms a 3840x1920 frame
    /// on one core, docs/extensions/game/notes/2026-12-02-immersive-encoder-bench.md;
    /// the conversion moves to the GPU readback when that is the
    /// limit), VideoToolbox H.264 with `-realtime 0` (which sustains 72
    /// fps at 3840x1920 where `-realtime 1` does not), no B-frames, no
    /// lookahead, one key a second, an access-unit delimiter ahead of
    /// every frame and every frame passed through at its own time.
    fn immersive_args(size: (u32, u32)) -> Vec<String> {
        [
            "-hide_banner",
            "-loglevel",
            "error",
            // No `-fflags nobuffer`: it drops a frame, and the records
            // line up with the units one to one.
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{}x{}", size.0, size.1),
            "-framerate",
            "72",
            "-i",
            "pipe:0",
            "-vf",
            "format=nv12",
            "-c:v",
            "h264_videotoolbox",
            "-realtime",
            "0",
            "-bf",
            "0",
            "-g",
            "72",
            "-b:v",
            "40M",
            "-profile:v",
            "high",
            "-bsf:v",
            "h264_metadata=aud=insert",
            "-fps_mode",
            "passthrough",
            "-flush_packets",
            "1",
            "-f",
            "h264",
            "pipe:1",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    /// The preview sidecar's arguments: x264, as the page's stream has
    /// always been.
    fn preview_args(size: (u32, u32)) -> Vec<String> {
        let mut args: Vec<String> = [
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
        ]
        .map(str::to_owned)
        .to_vec();
        args.push(format!("{}x{}", size.0, size.1));
        args.extend(
            [
                "-framerate",
                "30",
                "-i",
                "pipe:0",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-profile:v",
                "high",
                "-level",
                // A level the halved frame's macroblocks fit: x264 picks
                // one from its size math that can land below what the
                // frame needs (1662x830 is 5408 MBs, past level 3.2's
                // 5120), and a device decoder rejects the configure
                // outright when the declared level cannot hold the
                // frame. 4.0 holds 8192.
                "4.0",
                "-b:v",
                "6M",
                "-maxrate",
                "8M",
                "-bufsize",
                "3M",
                "-g",
                // A key often enough that a client joining past the
                // pinned one waits seconds, not a key interval: at the
                // encode rate of a busy machine 90 frames is minutes.
                "30",
                "-x264-params",
                "repeat-headers=1:aud=1",
                "-f",
                "h264",
                "pipe:1",
            ]
            .map(str::to_owned),
        );
        args
    }

    /// Encodes one presented frame: the rows handed to the encoder
    /// thread, which keeps the sidecar at the frame's size and replaces
    /// it when the size changes. The rows are halved on the way in
    /// ([`halved`]): the pipe to the sidecar carries a quarter of the
    /// bytes and the encoder a quarter of the pixels, worth several
    /// frames a second on a busy machine where the whole frame was
    /// worth one.
    pub(super) fn encode(size: (u32, u32), rgba: &[u8], record: RenderRecord) {
        let (width, height) = (size.0 as usize, size.1 as usize);
        if width == 0 || height == 0 || rgba.len() < width * height * 4 {
            return;
        }
        let inbox = INBOX.get_or_init(|| {
            let (send, recv) = std::sync::mpsc::sync_channel(2);
            let _ = thread::Builder::new()
                .name("head-eyes-encode".to_owned())
                .spawn(move || run(recv));
            send
        });
        // The immersive frame goes whole (cropped to even sizes for 4:2:0);
        // the preview's is halved.
        let now = Instant::now();
        let gap = LAST_OFFER
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(now)
            .map_or(Duration::ZERO, |was| now - was);
        let job = match super::profile() {
            Profile::Immersive => Job {
                size: (size.0 & !1, size.1 & !1),
                profile: Profile::Immersive,
                record,
                rgba: cropped(width, height, rgba),
                gap,
            },
            Profile::Preview => Job {
                size: (size.0 / 2 & !1, size.1 / 2 & !1),
                profile: Profile::Preview,
                record,
                rgba: halved(width, height, rgba),
                gap,
            },
        };
        let _ = inbox.try_send(job);
    }

    /// `rgba` cropped to even width and height, which are what 4:2:0
    /// needs; a frame that is already even is copied whole.
    fn cropped(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
        let (out_w, out_h) = (width & !1, height & !1);
        if (out_w, out_h) == (width, height) {
            return rgba[..width * height * 4].to_vec();
        }
        let mut out = Vec::with_capacity(out_w * out_h * 4);
        for y in 0..out_h {
            out.extend_from_slice(&rgba[y * width * 4..][..out_w * 4]);
        }
        out
    }

    /// `rgba`'s rows halved in both directions, each kept pixel the
    /// top-left of its square. Odd edges are dropped, both the last
    /// input row and, rounding the half down to the even size the
    /// encoder's 4:2:0 needs, the last output one.
    fn halved(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
        let out_w = width / 2;
        let out_h = height / 2 & !1;
        let row = out_w * 4;
        let mut out = vec![0u8; out_h * row];
        for y in 0..out_h {
            let src = &rgba[(y * 2) * width * 4..][..row * 2];
            let dst = &mut out[y * row..][..row];
            for x in 0..out_w {
                let from = &src[x * 8..][..4];
                dst[x * 4..x * 4 + 4].copy_from_slice(from);
            }
        }
        out
    }

    /// The encoder thread: every frame the render thread hands over,
    /// written to the sidecar's stdin until the process ends. The
    /// sidecar's own reading happens on the thread its stdout feeds
    /// ([`read_units`]); a sidecar that dies sets [`super::BROKEN`],
    /// the stream's end.
    fn run(recv: std::sync::mpsc::Receiver<Job>) {
        let mut sidecar = None;
        for Job { size, profile, record, rgba, gap } in recv {
            // A new size or profile, or (immersive) a feed that went
            // quiet for [`GAP`], ends the sidecar: the next one's first
            // unit is an IDR. The gap is the render thread's, not the
            // time since the last write: a fresh sidecar's first write
            // blocks while the encoder starts, and timing that respawned
            // the sidecar every frame, so nothing was ever encoded.
            let stale = |live: &Sidecar| {
                live.size != size
                    || live.profile != profile
                    || (profile == Profile::Immersive && gap > GAP)
            };
            if sidecar.as_ref().is_none_or(stale) {
                if let Some(mut dead) = sidecar.take() {
                    let _ = dead.stdin.flush();
                    let _ = dead.child.kill();
                    let _ = dead.child.wait();
                }
                match spawn(size, profile) {
                    Some((live, stdout)) => {
                        let _ = thread::Builder::new()
                            .name("head-eyes-read".to_owned())
                            .spawn(move || read_units(stdout));
                        sidecar = Some(live);
                    }
                    None => {
                        BROKEN.store(true, Ordering::Relaxed);
                        eprintln!("head eyes: no ffmpeg to encode {}x{}", size.0, size.1);
                        return;
                    }
                }
            }
            let live = sidecar.as_mut().expect("just made");
            if profile == Profile::Immersive {
                PENDING
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push_back(record);
            }
            if live.stdin.write_all(&rgba).is_err() || live.stdin.flush().is_err() {
                eprintln!("head eyes: the encoder went away mid-stream");
                BROKEN.store(true, Ordering::Relaxed);
                let _ = live.child.kill();
                let _ = live.child.wait();
                return;
            }
        }
        if let Some(mut live) = sidecar {
            let _ = live.stdin.flush();
            let _ = live.child.kill();
            let _ = live.child.wait();
        }
    }

    /// Reads the sidecar's stdout until it ends, splitting what arrives
    /// into access units for the ring. An encoder with nothing to read
    /// from is the stream's end; a read error sets [`super::BROKEN`].
    fn read_units(mut stdout: std::process::ChildStdout) {
        let mut held = Vec::new();
        let mut chunk = [0u8; 64 * 1024];
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) => return,
                Ok(read) => {
                    held.extend_from_slice(&chunk[..read]);
                    let (units, rest) = split_units(&held);
                    let units = if super::profile() == Profile::Immersive {
                        stamp(units, &mut PENDING.lock().unwrap_or_else(|e| e.into_inner()))
                    } else {
                        units
                    };
                    for unit in units {
                        push(unit);
                    }
                    held = rest.to_vec();
                }
                Err(why) => {
                    eprintln!("head eyes: the encoded stream broke: {why}");
                    BROKEN.store(true, Ordering::Relaxed);
                    return;
                }
            }
        }
    }

    /// [`super::selftest`]: three grey frames through the sidecar and
    /// what came back, on the encoder thread.
    pub(super) fn selftest() -> String {
        let size = (320u32, 240u32);
        let rgba = vec![128u8; size.0 as usize * size.1 as usize * 4];
        for _ in 0..3 {
            encode(size, &rgba, Default::default());
        }
        thread::sleep(Duration::from_secs(2));
        let bytes: usize = super::drain(Duration::ZERO)
            .iter()
            .map(|entry| entry.bytes.len())
            .sum();
        match bytes {
            0 => format!(
                "the sidecar produced nothing (found: {}, broken: {})",
                found(),
                BROKEN.load(Ordering::Relaxed)
            ),
            bytes => format!("{bytes} encoded bytes from three frames"),
        }
    }
}

/// The encoder's absence: [`frame`] stops at its [`wants`] gate, and
/// the route answers 501 ([`available`]).
#[cfg(not(feature = "head-eyes"))]
mod encoder {
    pub(super) fn available() -> bool {
        false
    }

    pub(super) fn encode(
        _size: (u32, u32),
        _rgba: &[u8],
        _record: crate::render_record::RenderRecord,
    ) {
    }

    pub(super) fn selftest() -> String {
        "no encoder in this build".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::head_pose_server::{chunk, chunk_end};

    #[test]
    fn the_units_split_at_their_delimiters() {
        // An access-unit delimiter, a frame, then the next delimiter:
        // one whole unit out, and the trailing delimiter held for the
        // frame still arriving behind it.
        let stream = [
            &[0, 0, 0, 1, 9, 0xf0][..],
            &[0, 0, 0, 1, 5, 1][..],
            &[0, 0, 0, 1, 9, 0xf0][..],
        ]
        .concat();
        let (units, rest) = split_units(&stream);
        assert_eq!(units.len(), 1, "{units:?}");
        assert_eq!(units[0], &[0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 5, 1][..]);
        assert_eq!(rest, &[0, 0, 0, 1, 9, 0xf0][..]);
    }

    #[test]
    fn a_parameter_set_starts_a_new_unit() {
        // A frame followed by a parameter set then a key frame: the
        // set heads the next entry, held until its frame arrives.
        let stream = [
            &[0, 0, 0, 1, 9, 0xf0][..],
            &[0, 0, 0, 1, 1, 1][..],
            &[0, 0, 0, 1, 7, 0x64][..],
            &[0, 0, 0, 1, 5, 2][..],
        ]
        .concat();
        let (units, rest) = split_units(&stream);
        assert_eq!(units.len(), 1, "{units:?}");
        assert!(rest.starts_with(&[0, 0, 0, 1, 7]), "the held entry carries the set");
        assert!(rest.ends_with(&[0, 0, 0, 1, 5, 2]), "with the key frame behind it");
    }

    #[test]
    fn a_key_unit_keeps_its_parameter_sets() {
        // x264's key frame: delimiter, SPS, PPS, IDR. One unit, so the
        // pin (newest unit carrying a key) holds all four.
        let stream = [
            &[0, 0, 0, 1, 9, 0xf0][..],
            &[0, 0, 0, 1, 7, 0x64][..],
            &[0, 0, 0, 1, 8, 0xee][..],
            &[0, 0, 0, 1, 5, 2][..],
            &[0, 0, 0, 1, 9, 0xf0][..],
        ]
        .concat();
        let (units, rest) = split_units(&stream);
        assert_eq!(units.len(), 1, "{units:?}");
        assert_eq!(units[0].len(), 24, "{units:?}");
        assert_eq!(rest, &[0, 0, 0, 1, 9, 0xf0][..]);
    }

    #[test]
    fn an_incomplete_tail_is_held_not_split() {
        let stream = [0, 0, 0, 1, 9, 0xf0, 0, 0, 1, 5, 1];
        let (units, rest) = split_units(&stream);
        assert!(units.is_empty());
        assert_eq!(rest, &stream[..]);
    }

    #[test]
    fn the_newest_key_entry_pins_and_survives_eviction() {
        let _ = drain(Duration::ZERO);
        // A delta frame (a non-IDR slice, type 1), then a key one (an
        // IDR, type 5): the pin takes the key, only the key.
        push(vec![0, 0, 0, 1, 1, 0]);
        assert!(last_key().is_none(), "no key yet");
        push(vec![0, 0, 0, 1, 5, 0]);
        assert_eq!(
            last_key().expect("pinned").bytes,
            vec![0, 0, 0, 1, 5, 0],
            "the newest key entry"
        );
        // A newer delta does not replace it; eviction does not drop it.
        push(vec![1u8; CAP]);
        assert_eq!(
            last_key().expect("still pinned").bytes,
            vec![0, 0, 0, 1, 5, 0],
            "pinned past the cap"
        );
        assert_eq!(drain(Duration::ZERO).len(), 1, "only the cap-sized entry");
    }

    #[test]
    fn a_ring_past_its_cap_drops_its_oldest_entries() {
        let _ = drain(Duration::ZERO);
        push(vec![0u8; 100]);
        let first_seq = SEQ.load(Ordering::Relaxed) - 1;
        push(vec![1u8; CAP]);
        let second_seq = SEQ.load(Ordering::Relaxed) - 1;
        assert_eq!(second_seq, first_seq + 1, "seqs count pushes");
        // The 8 MiB entry pushed the ring past its cap: the first
        // entry is gone.
        let taken = drain(Duration::ZERO);
        assert_eq!(taken.len(), 1, "only the new entry survives");
        assert_eq!(taken[0].seq, second_seq);
        assert_eq!(taken[0].bytes.len(), CAP);
        // One more entry evicts the 8 MiB one in turn.
        push(vec![2u8; 1]);
        let third_seq = SEQ.load(Ordering::Relaxed) - 1;
        let taken = drain(Duration::ZERO);
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].seq, third_seq);
    }

    #[test]
    fn a_stream_of_units_is_stamped_with_its_records_in_order() {
        use crate::render_record::{RenderRecord, parse_sei};
        // A key unit (AUD, SPS, PPS, IDR) then two deltas, as the
        // immersive sidecar writes them, split and stamped.
        let stream = [
            &[0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 7, 0x64, 0, 0, 0, 1, 8, 0xee, 0, 0, 1, 5, 2][..],
            &[0, 0, 0, 1, 9, 0xf0, 0, 0, 1, 1, 3][..],
            &[0, 0, 0, 1, 9, 0xf0, 0, 0, 1, 1, 4][..],
            &[0, 0, 0, 1, 9, 0xf0][..],
        ]
        .concat();
        let (units, rest) = split_units(&stream);
        assert_eq!(units.len(), 3);
        assert_eq!(rest, &[0, 0, 0, 1, 9, 0xf0][..]);
        let mut pending: VecDeque<RenderRecord> = (10..14)
            .map(|frame_id| RenderRecord { frame_id, ..Default::default() })
            .collect();
        let stamped = stamp(units, &mut pending);
        let ids: Vec<u64> = stamped.iter().map(|u| parse_sei(u).expect("stamped").frame_id).collect();
        assert_eq!(ids, [10, 11, 12], "every unit, the key one first, carries its record");
        assert_eq!(pending.len(), 1, "the fourth frame's record waits for its unit");
        assert!(carries_key(&stamped[0]), "the stamped key unit is still a key");
        // With no record left a unit goes out as it is.
        let bare = stamp(vec![vec![0, 0, 0, 1, 9, 0xf0]], &mut VecDeque::new());
        assert_eq!(bare, vec![vec![0, 0, 0, 1, 9, 0xf0]]);
    }

    #[test]
    fn the_eye_rects_are_the_frames_halves() {
        let record = next_record((3840, 1920));
        assert_eq!((record.rects[0].x, record.rects[0].w), (0, 1920));
        assert_eq!((record.rects[1].x, record.rects[1].w, record.rects[1].h), (1920, 1920, 1920));
        assert_eq!(next_record((8, 8)).frame_id, record.frame_id + 1);
    }

    #[test]
    fn wants_gates_on_the_client_count() {
        assert!(!wants(), "no client counted");
        attach();
        attach();
        assert!(wants());
        detach();
        detach();
        assert!(!wants());
        detach();
        assert!(!wants(), "the count stops at zero");
    }

    #[test]
    fn frame_stops_at_the_gate_and_ignores_a_failed_readback() {
        // No client: nothing reaches the encoder. A zero-sized frame
        // keeps this true even if a parallel test's client lands in
        // between (the encoder refuses it).
        frame(&Err("no frame".to_owned()));
        frame(&Ok(((0, 0), Vec::new())));
    }

    #[test]
    fn a_chunk_frames_its_bytes_and_the_end_terminates_the_stream() {
        assert_eq!(chunk(&[1, 2, 3]), b"3\r\n\x01\x02\x03\r\n");
        assert_eq!(chunk(b"ok"), b"2\r\nok\r\n");
        assert_eq!(chunk_end(), b"0\r\n\r\n");
    }
}
