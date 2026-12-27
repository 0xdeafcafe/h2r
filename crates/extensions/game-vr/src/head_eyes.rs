//! The eye stream: the presented frame as Annex-B video (HEVC for the
//! headset, H.264 for the preview page) for a headset's
//! page (docs/extensions/game/vr-head-look.md, "The eye stream").
//!
//! [`crate::frame_writer`]'s readback is the tap: at each sealed frame
//! whose present a `/eyes` client waits on ([`wants`], the pose
//! server's client count), the same readback that serves a capture and
//! `H2_BOOT_GFX` hands the presented frame here too ([`frame`]), and
//! the encoder turns its rows into video. The immersive stream's rows
//! arrive as NV12 from the renderer's compute pass
//! (`native_render::EyeFormat::Nv12`); the preview's, and any frame the
//! pass did not convert, arrive as RGBA. Each eye is drawn larger than the
//! stream's eye and squeezed into it (foveated encoding, [`stream_pixels`],
//! `gfx::foveation`); the render record names the warp. Encoded access units
//! collect in a ring ([`drain`]) capped at [`CAP`], oldest dropped
//! first, and [`crate::head_pose_server`] writes the ring to the eye wire
//! or the chunked preview.
//!
//! On macOS the immersive stream is encoded in process by a
//! VideoToolbox HEVC session (`vt`, framing in `hevc_units`): the NV12
//! picture is written into a `CVPixelBuffer` from the session's pool
//! and the output callback hands each Annex-B access unit to [`push_unit`].
//! The preview's H.264, and the immersive stream where the session
//! cannot be made or fails a frame (an earlier build saw every session
//! in the game's process answer kVTVideoEncoderMalfunctionErr after its
//! first frame), go through a sidecar `ffmpeg` (`crates/formats/movies`,
//! the movie transcode's own precedent for a user-owned encoder): raw
//! NV12 (the preview's RGBA) on its stdin, one complete Annex-B packet
//! at a time out using FFmpeg's packet lengths (the preview splits on
//! its delimiters, [`split_units`]). The switch to the sidecar is one
//! logged line, `head eyes: direct VideoToolbox unavailable`.

pub mod hud_tiles;
#[cfg(any(all(feature = "head-eyes", target_os = "macos"), test))]
mod hevc_units;
#[cfg(feature = "head-eyes")]
mod packet_pipe;
#[cfg(all(feature = "head-eyes", target_os = "macos"))]
mod vt;
pub mod qoi;

use crate::render_record::Codec;
use agent_proto_vr::VrFrameEnd;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration};
use timeline::host_clock::Instant;

/// The answer a readback carries for one presented frame: its size and
/// the tightly packed RGBA8 rows, top row first (the shape of
/// `native_render::ReadbackResult`, spelled here so this module
/// compiles without the renderer).
pub type ReadbackResult = Result<((u32, u32), Vec<u8>), String>;

/// The rows of a frame handed to the encoder, and what they are.
pub enum Pixels {
    /// Tightly packed RGBA8, `size` pixels.
    Rgba(Vec<u8>),
    /// NV12 of the even top-left part of `size` (the luma plane, then the
    /// interleaved chroma), as `gfx::nv12` writes it.
    Nv12(Vec<u8>),
    /// P010 of the same part (ten bits a sample, two bytes each), the
    /// Main10 session's input (`gfx::nv12::Depth::Ten`).
    P010(Vec<u8>),
    /// NV12 the readback already wrote into an encoder pool buffer
    /// ([`landing`]); the encoder takes it without a copy.
    Landed(Landed),
}

/// A picture the readback wrote straight into a pool buffer of the
/// in-process encoder's session.
#[cfg(all(feature = "head-eyes", target_os = "macos"))]
pub struct Landed(vt::Picture);

/// No in-process encoder on this platform, so nothing lands.
#[cfg(not(all(feature = "head-eyes", target_os = "macos")))]
pub enum Landed {}

impl Landed {
    /// The picture is P010 (a Main10 session's pool buffer).
    pub fn ten_bit(&self) -> bool {
        #[cfg(all(feature = "head-eyes", target_os = "macos"))]
        {
            self.0.ten_bit
        }
        #[cfg(not(all(feature = "head-eyes", target_os = "macos")))]
        match *self {}
    }
}

/// Where the readback leaves a [`Landed`] picture for the frame's answer.
pub type Slot = std::sync::Arc<Mutex<Option<Landed>>>;

/// The session's pool, lent to the readback worker; set while an
/// in-process session is live.
#[cfg(all(feature = "head-eyes", target_os = "macos"))]
static LENDER: Mutex<Option<std::sync::Arc<vt::Lender>>> = Mutex::new(None);

#[cfg(all(feature = "head-eyes", target_os = "macos"))]
fn lend(lender: std::sync::Arc<vt::Lender>) {
    *LENDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(lender);
}

/// No session is live: nothing is lent, so the next read is a plain one.
#[cfg(all(feature = "head-eyes", target_os = "macos"))]
fn unlend() {
    *LENDER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// A session going away takes back its pool, unless a newer one already
/// lent its own.
#[cfg(all(feature = "head-eyes", target_os = "macos"))]
fn withdraw(lender: &std::sync::Arc<vt::Lender>) {
    let mut held = LENDER.lock().unwrap_or_else(|e| e.into_inner());
    if held.as_ref().is_some_and(|h| std::sync::Arc::ptr_eq(h, lender)) {
        *held = None;
    }
}

/// Writes the mapped NV12 (P010) into a pool buffer of the live session.
#[cfg(all(feature = "head-eyes", target_os = "macos"))]
struct Landing {
    lender: std::sync::Arc<vt::Lender>,
    slot: Slot,
    /// The depth the readback wrote: a pool of the other depth takes none of it.
    ten_bit: bool,
    /// The pool buffer whose IOSurface the GPU is writing (the zero-copy
    /// route, [`gfx::readback::RowSink::surface`]), until it is written.
    lent: Option<vt::Picture>,
}

#[cfg(all(feature = "head-eyes", target_os = "macos"))]
impl gfx::readback::RowSink for Landing {
    fn take(&mut self, mapped: &[u8], size: (u32, u32)) -> bool {
        if size != self.lender.size || self.ten_bit != self.lender.ten_bit {
            return false;
        }
        let Ok(picture) = self.lender.borrow() else { return false };
        if picture.fill(mapped).is_err() {
            return false;
        }
        *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Landed(picture));
        true
    }

    fn surface(&mut self, size: (u32, u32), depth: gfx::nv12::Depth) -> Option<gfx::readback::IoSurface> {
        let ten_bit = depth == gfx::nv12::Depth::Ten;
        if size != self.lender.size || ten_bit != self.ten_bit || ten_bit != self.lender.ten_bit {
            return None;
        }
        let picture = self.lender.borrow().ok()?;
        let surface = picture.io_surface()?;
        self.lent = Some(picture);
        Some(surface)
    }

    fn written(&mut self) -> bool {
        let Some(picture) = self.lent.take() else { return false };
        ZERO_COPY.fetch_add(1, Ordering::Relaxed);
        *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Landed(picture));
        true
    }

    fn unwritten(&mut self) {
        self.lent = None;
    }
}

/// The renderer's stamps of one eye read ([`latency`]): its eye passes and
/// conversion submitted, the GPU done, the buffer mapped.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ReadStamps {
    pub submitted: Option<Instant>,
    pub gpu_done: Option<Instant>,
    pub mapped: Option<Instant>,
}

/// Frames the GPU wrote straight into an encoder pool buffer (the
/// zero-copy route) since the last latency window.
static ZERO_COPY: AtomicU64 = AtomicU64::new(0);

/// The destination for the next NV12 read and the slot its picture is
/// left in, when an in-process session is live to take it: the readback
/// worker then writes the mapped rows straight into one of its pool
/// buffers ([`frame_in`] takes the picture from the slot). `None` on the
/// ffmpeg sidecar's path, which gets the rows in a `Vec`.
#[cfg(feature = "gpu")]
pub fn landing(ten_bit: bool) -> Option<(Box<dyn gfx::readback::RowSink>, Slot)> {
    #[cfg(all(feature = "head-eyes", target_os = "macos"))]
    {
        if profile() != Profile::Immersive {
            return None;
        }
        let lender = LENDER.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        let slot = Slot::default();
        Some((Box::new(Landing { lender, slot: slot.clone(), ten_bit, lent: None }), slot))
    }
    #[cfg(not(all(feature = "head-eyes", target_os = "macos")))]
    {
        let _ = ten_bit;
        None
    }
}

/// Whether the next frame's readback should ask for NV12: the
/// immersive sidecar takes it as it is, the preview's takes RGBA. A
/// readback `vr.capture` also asks of stays RGBA ([`crate::frame_writer`]).
pub fn wants_nv12() -> bool {
    profile() == Profile::Immersive
}

/// Set once VideoToolbox refused a Main10 session on this Mac: the stream
/// is eight-bit from then on.
#[cfg(all(feature = "head-eyes", target_os = "macos"))]
static TEN_REFUSED: AtomicBool = AtomicBool::new(false);

/// The headset asked for 8-bit (`/eyes?...&ten=0`: its decoder could not
/// run Main10), set at each immersive connection.
static CLIENT_EIGHT_BIT: AtomicBool = AtomicBool::new(false);

/// Records what the connecting headset's request said about Main10.
pub fn set_client_eight_bit(eight: bool) {
    if CLIENT_EIGHT_BIT.swap(eight, Ordering::Relaxed) != eight {
        eprintln!("head eyes: the headset {} Main10; the stream is {}", if eight { "cannot decode" } else { "decodes" }, if eight { "8-bit Main" } else { "10-bit when the tuning says" });
    }
}

/// Whether the next frame's readback should be P010 (ten bits a sample,
/// `native_render::EyeFormat::P010`) for the Main10 session: the VR
/// tuning's `stream.ten_bit` (read live, so `vr.tuning.set` switches it on
/// the next frame and the encoder is remade), with the in-process encoder
/// running and not refusing Main10 ([`hevc_units::stream_depth`]).
pub fn wants_ten_bit() -> bool {
    #[cfg(all(feature = "head-eyes", target_os = "macos"))]
    {
        wants_nv12()
            && hevc_units::stream_depth(
                ::vr_tuning::get().stream.ten_bit,
                !encoder::direct_off(),
                TEN_REFUSED.load(Ordering::Relaxed) || CLIENT_EIGHT_BIT.load(Ordering::Relaxed),
            )
                == gfx::nv12::Depth::Ten
    }
    #[cfg(not(all(feature = "head-eyes", target_os = "macos")))]
    false
}

/// One encoded access unit in the ring: the entry's place in the
/// stream, and its Annex-B bytes. `seq` counts pushes, so a client can
/// note the entries a full ring dropped before it connected.
#[derive(Debug, Clone)]
pub struct Entry {
    pub seq: u64,
    pub bytes: Vec<u8>,
    // The wire sends these separately. Only the elementary stream needs SEI.
    pub record: Option<crate::render_record::RenderRecord>,
    pub hud: Option<Vec<u8>>,
    pub encoder_epoch: u64,
    pub key_picture: bool,
    /// The render record's frame id the unit carries (0: none, the
    /// preview stream's), for the latency line ([`sent`]).
    pub frame_id: u64,
    /// The unit answers a recovery ([`request_recovery`]) with a refresh
    /// from an acknowledged long-term reference: decodable after a loss.
    pub refresh: bool,
    /// The LTR token the headset acknowledges once it decoded the unit
    /// ([`ltr_decoded`]); 0 for none.
    pub ltr_token: u64,
    /// When the unit left the encoder.
    pub encoded_at: Instant,
}

/// What the encoder knows of a unit beyond its bytes.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnitMeta {
    pub record: Option<crate::render_record::RenderRecord>,
    pub ltr_token: u64,
}

/// A recovery the eye wire asked for (`RECOVERY_*`), taken by the encoder
/// with the next immersive frame: a refresh from an acknowledged long-term
/// reference where the session keeps them, a key picture otherwise or when
/// asked for one (docs/extensions/game/vr-head-look.md, "The eye wire").
static RECOVERY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub const RECOVERY_REFRESH: u8 = 1;
pub const RECOVERY_KEY: u8 = 2;

/// Asks the next immersive frame to recover a lost one; a key request
/// outranks a refresh request.
pub fn request_recovery(key: bool) {
    RECOVERY.fetch_max(if key { RECOVERY_KEY } else { RECOVERY_REFRESH }, Ordering::SeqCst);
}

/// The pending recovery, once (0: none).
#[cfg_attr(not(feature = "head-eyes"), allow(dead_code))]
fn take_recovery() -> u8 {
    RECOVERY.swap(0, Ordering::SeqCst)
}

/// LTR tokens of units the headset decoded, for the session's next frame.
static LTR_ACKS: Mutex<Vec<i64>> = Mutex::new(Vec::new());
/// The live session keeps long-term references.
static LTR_ON: AtomicBool = AtomicBool::new(false);
/// Frame ids of the frames submitted as a refresh, oldest first: their
/// units carry `refresh`.
static REFRESH_IDS: Mutex<VecDeque<u64>> = Mutex::new(VecDeque::new());

/// The headset decoded the unit that carried `token`.
pub fn ltr_decoded(token: u64) {
    if token != 0 {
        let mut acks = LTR_ACKS.lock().unwrap_or_else(|e| e.into_inner());
        if acks.len() < 64 {
            acks.push(token as i64);
        }
    }
}

/// Whether a recovery is a refresh P frame (the session took `EnableLTR`)
/// rather than a key picture.
pub fn ltr_on() -> bool {
    LTR_ON.load(Ordering::Relaxed)
}

/// The ring's ceiling, in encoded bytes. A client slower than the
/// encoder loses the front: a live stream is worth fresh over whole.
const CAP: usize = 8 * 1024 * 1024;

/// The most units the ring holds for a client before it jumps to the
/// newest key unit: a client this far behind shows a picture this many
/// frames old, and a key unit restarts it at the live edge (the
/// frames before it are superseded; without B-frames nothing after the
/// key refers to them). A ring with no key unit in it keeps everything,
/// since dropping a delta frame breaks the picture until the next key.
const BACKLOG: usize = 6;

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

/// The stream's rate at the default VR Resolution (125): two 2580x2760
/// eyes at 72 fps, the 150 the encoder bench held
/// (docs/extensions/game/notes/2026-12-02-immersive-encoder-bench.md) and
/// the Quest decoder's 160.
pub const DEFAULT_IMMERSIVE_MBPS: u32 = 150;
/// The least and most the default takes when the VR Resolution row moves.
const MIN_DEFAULT_MBPS: u32 = 40;
const MAX_DEFAULT_MBPS: u32 = 150;

/// The default rate at a VR Resolution of `percent`: [`DEFAULT_IMMERSIVE_MBPS`]
/// scaled by the pixels (the percentage over the default's, squared), within 40 and 150.
pub fn default_mbps_at(percent: u32) -> u32 {
    (DEFAULT_IMMERSIVE_MBPS * percent * percent / (frame_types::vr_resolution::DEFAULT * frame_types::vr_resolution::DEFAULT)).clamp(MIN_DEFAULT_MBPS, MAX_DEFAULT_MBPS)
}

/// The rate the VR Resolution in force asks for.
pub fn rate_by_resolution() -> u32 {
    default_mbps_at(frame_types::vr_resolution::get())
}

/// The rate a stream starts at: the tuning's highest (`pacing.max_mbps`), or
/// [`rate_by_resolution`] where it names none.
pub fn default_mbps() -> u32 {
    vr_tuning::get().pacing.target_mbps(rate_by_resolution())
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ImmersiveSettings {
    epoch: u64,
    mbps: u32,
}

static IMMERSIVE_SETTINGS: Mutex<ImmersiveSettings> = Mutex::new(ImmersiveSettings {
    epoch: 0,
    mbps: DEFAULT_IMMERSIVE_MBPS,
});

/// The rate the immersive encoder is told to hold, Mbit/s.
pub fn target_mbps() -> u32 {
    IMMERSIVE_SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).mbps
}

/// Starts a new encoder epoch. A late unit from the preceding encoder
/// cannot be used to restart a client's decoder.
pub fn restart_immersive(mbps: u32) -> u64 {
    KEY.request();
    let mut settings = IMMERSIVE_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    settings.epoch += 1;
    settings.mbps = mbps;
    settings.epoch
}

/// A new rate for the immersive encoder with no new epoch and no key: the
/// in-process session takes it live (`vt::Session::set_rate`); the sidecar
/// restarts, its first unit a key.
pub fn set_immersive_rate(mbps: u32) {
    IMMERSIVE_SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).mbps = mbps;
}

pub fn restore_immersive_rate() {
    let mut settings = IMMERSIVE_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    let default = default_mbps();
    if settings.mbps != default {
        KEY.request();
        settings.epoch += 1;
        settings.mbps = default;
    }
}

/// Whether the next immersive frame must be a key picture: a client
/// joined, or the encoder epoch changed, and its decoder can start only
/// at a key. One flag; the encoder thread takes it with the next frame.
pub struct KeyRequest(AtomicBool);

impl Default for KeyRequest {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyRequest {
    pub const fn new() -> Self {
        Self(AtomicBool::new(false))
    }
    pub fn request(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    /// True once per request: the frame being offered is the key.
    pub fn take(&self) -> bool {
        self.0.swap(false, Ordering::SeqCst)
    }
    pub fn pending(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

static KEY: KeyRequest = KeyRequest::new();

/// The next frame will be a key picture, so a wait for one is not yet
/// overdue ([`KeyRequest::pending`]).
pub fn key_pending() -> bool {
    KEY.pending()
}

/// Counts one `/eyes` connection in; [`wants`] turns true.
pub fn attach() {
    register_probes();
    KEY.request();
    CLIENTS.fetch_add(1, Ordering::Relaxed);
}

/// Registers the memory watchdog's reads of the eye stream's queues, once:
/// the ring, the render records, the HUD layers and the encoder's inbox
/// frame are the places a fed frame waits, and none of them showed in
/// the watchdog's native or gfx probes.
fn register_probes() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        mem_watch::register_probe("vr.eyes_ring_bytes", || RING.lock().unwrap_or_else(|e| e.into_inner()).bytes as u64);
        mem_watch::register_probe("vr.eyes_hud_bytes", || {
            HUD.lock().unwrap_or_else(|e| e.into_inner()).held.iter().map(|(_, hud)| hud.len() as u64).sum()
        });
        mem_watch::register_probe("vr.eyes_inbox_bytes", || INBOX_BYTES.load(Ordering::Relaxed) as u64);
        #[cfg(feature = "head-eyes")]
        mem_watch::register_probe("vr.eyes_pending_records", || encoder::live().pending as u64);
        mem_watch::register_probe("vr.eyes_dropped", || {
            [&DROPPED_RING, &DROPPED_PENDING, &DROPPED_HUD, &DROPPED_LANDED, &REPLACED]
                .iter()
                .map(|n| n.load(Ordering::Relaxed))
                .sum()
        });
    });
}

/// Counts one `/eyes` connection out; stops at zero, so an extra
/// detach for a connection that never attached does not go negative.
pub fn detach() {
    let before = CLIENTS.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
    // The last client gone: the encoder thread ends its sidecar and
    // session, which would otherwise hold the pool's pictures, the
    // sidecar's process and its pipes until the process ends.
    if before == Ok(1) {
        #[cfg(feature = "head-eyes")]
        { *CLIENT_MS.lock().unwrap_or_else(|e| e.into_inner()) = (None, None); }
        encoder::reap();
    }
}

/// Pushes `item` on `queue`, dropping the oldest first when it holds `cap`.
/// The queues the encoder feeds one entry to per frame and drains one per
/// unit are bounded this way: a unit the encoder drops or a session that
/// fails never answers its entry, and without a bound the queue grew a
/// frame at a time for the rest of the stream. Returns how many it dropped.
fn push_capped<T>(queue: &mut VecDeque<T>, item: T, cap: usize) -> usize {
    let mut dropped = 0;
    while queue.len() >= cap.max(1) {
        queue.pop_front();
        dropped += 1;
    }
    queue.push_back(item);
    dropped
}

/// What the eye stream holds, for `vr.stream.status` (the growth to watch
/// in a long session: each count stays at or under its cap).
#[cfg(feature = "head-eyes")]
pub fn sizes() -> agent_proto_vr::VrStreamSizes {
    let (ring_units, ring_bytes) = {
        let ring = RING.lock().unwrap_or_else(|e| e.into_inner());
        (ring.queue.len(), ring.bytes)
    };
    let live = encoder::live();
    agent_proto_vr::VrStreamSizes {
        clients: CLIENTS.load(Ordering::Relaxed),
        ring_units,
        ring_bytes,
        ring_cap_bytes: CAP,
        pending_records: live.pending,
        pending_cap: encoder::PENDING_CAP,
        latency_stages: latency::stages(),
        latency_stages_cap: latency::IN_FLIGHT,
        sidecars: live.sidecars,
        sessions: live.sessions,
        hud_held: HUD.lock().unwrap_or_else(|e| e.into_inner()).held.len(),
        hud_held_cap: HUD_HELD,
        encoder_slot_replaced: REPLACED.load(Ordering::Relaxed),
        inbox_bytes: INBOX_BYTES.load(Ordering::Relaxed),
        dropped_ring: DROPPED_RING.load(Ordering::Relaxed),
        dropped_pending: DROPPED_PENDING.load(Ordering::Relaxed),
        dropped_hud: DROPPED_HUD.load(Ordering::Relaxed),
        dropped_landed: DROPPED_LANDED.load(Ordering::Relaxed),
    }
}

#[cfg(not(feature = "head-eyes"))]
pub fn sizes() -> agent_proto_vr::VrStreamSizes {
    agent_proto_vr::VrStreamSizes::default()
}

/// The last window's per-stage timing, for `vr.stream.status`, with the
/// headset's own decode and display times when its app reports them.
#[cfg(feature = "head-eyes")]
pub fn timing() -> agent_proto_vr::VrStreamTiming {
    let mut timing = latency::timing();
    let client = *CLIENT_MS.lock().unwrap_or_else(|e| e.into_inner());
    (timing.client_decode_ms, timing.client_display_ms) = client;
    timing
}

#[cfg(not(feature = "head-eyes"))]
pub fn timing() -> agent_proto_vr::VrStreamTiming {
    agent_proto_vr::VrStreamTiming::default()
}

/// The headset's newest reported decode and display milliseconds.
#[cfg(feature = "head-eyes")]
static CLIENT_MS: Mutex<(Option<f32>, Option<f32>)> = Mutex::new((None, None));

/// Records what the headset's app reported for an acknowledged unit.
#[cfg(feature = "head-eyes")]
pub fn note_client(decode_ms: Option<f32>, display_ms: Option<f32>) {
    if decode_ms.is_some() || display_ms.is_some() {
        *CLIENT_MS.lock().unwrap_or_else(|e| e.into_inner()) = (decode_ms, display_ms);
    }
}

#[cfg(not(feature = "head-eyes"))]
pub fn note_client(_decode_ms: Option<f32>, _display_ms: Option<f32>) {}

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

/// One presented frame, from the frame writer's readback closure. The
/// immersive eye read is pipelined (`native_render::Renderer::read_eyes_async`),
/// so this runs on the `gfx-readback` worker a frame or so after the
/// draw, never on the render thread; the draw it answers is
/// `immersive::answered_draw` for the duration. A frame nobody waits on stops
/// here; a failed readback (including a full ring: the encoder is behind)
/// is dropped.
pub fn frame(result: ReadbackResult, nv12: bool) {
    frame_in(result, nv12, None);
}

/// [`frame`] for a read whose NV12 rows may have been written into
/// `slot`'s pool buffer ([`landing`]): the answer's bytes are then empty
/// and the picture is in the slot.
pub fn frame_in(result: ReadbackResult, nv12: bool, slot: Option<Slot>) {
    frame_in_depth(result, nv12.then_some(gfx::nv12::Depth::Eight), slot);
}

/// [`frame_in`] for rows of `planar`'s depth (NV12 or P010), none for RGBA.
pub fn frame_in_depth(result: ReadbackResult, planar: Option<gfx::nv12::Depth>, slot: Option<Slot>) {
    if !wants() {
        return;
    }
    let fed_at = Instant::now();
    FED.fetch_add(1, Ordering::Relaxed);
    tell();
    let Ok((size, bytes)) = result else {
        return;
    };
    let landed = slot.and_then(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()).take());
    let (size, pixels, layout) = stream_pixels(size, bytes, planar, landed);
    crate::stream_perf::stream_size(size);
    let (mut record, pose_at, drawn_at) = next_record(size);
    set_layout(&mut record, layout, inset_fovs());
    // A layered frame's HUD rides beside the eyes (the readback hands both
    // over); the record says so and the encoder's output stage turns the
    // HUD into the unit's tile payload.
    if let Some(hud) = take_hud().filter(|hud| hud.len() == hud_tiles::WIDTH * hud_tiles::HEIGHT * 4)
        && record.mode == crate::render_record::Mode::Immersive
        && profile() == Profile::Immersive
    {
        record.hud = true;
        HUD.lock().unwrap_or_else(|e| e.into_inner()).keep(record.frame_id, hud);
    }
    #[cfg(feature = "gpu")]
    let read = native_render::immersive::answered_draw()
        .map(|draw| native_render::immersive::take_read_times(draw.sample.local_pose.id))
        .map_or_else(ReadStamps::default, |t| ReadStamps { submitted: t.submitted, gpu_done: t.gpu_done, mapped: t.mapped });
    #[cfg(not(feature = "gpu"))]
    let read = ReadStamps::default();
    latency::fed(record.frame_id, record.pose.pose_id, pose_at, drawn_at, read, fed_at);
    encoder::encode(size, pixels, record);
}

/// The depth the CPU reference converts an RGBA immersive frame to
/// (`vr.capture`'s read, a size the compute pass cannot take): the one
/// the stream wants now, so the session is not remade for it.
fn rgba_depth() -> gfx::nv12::Depth {
    if wants_ten_bit() { gfx::nv12::Depth::Ten } else { gfx::nv12::Depth::Eight }
}

/// `rows` of `depth` as the encoder's pixels.
fn planar_rows(rows: Vec<u8>, depth: gfx::nv12::Depth) -> Pixels {
    match depth {
        gfx::nv12::Depth::Eight => Pixels::Nv12(rows),
        gfx::nv12::Depth::Ten => Pixels::P010(rows),
    }
}

/// The frame as the encoder takes it, its size, and its layout: the warp
/// it is squeezed with and where its eyes and insets stand
/// (docs/extensions/game/vr-head-look.md, "Foveated encoding", "Inset
/// foveation"); `None` is two plain eyes side by side. The renderer's NV12
/// (or P010) is already warped (the answered draw's `warped`, its `layout`). An
/// immersive frame read as RGBA (a readback `vr.capture` also asked of) is
/// the eyes (and insets) as drawn: it is warped here by the pass's CPU
/// reference (`gfx::nv12::reference_warped`), so the stream keeps its
/// size. `head.testcard` sends the known card in place of the eyes at the
/// encoded eyes' size, not warped.
fn stream_pixels(size: (u32, u32), bytes: Vec<u8>, planar: Option<gfx::nv12::Depth>, landed: Option<Landed>) -> ((u32, u32), Pixels, Option<gfx::foveation::Warp>) {
    #[cfg(feature = "gpu")]
    let draw = native_render::immersive::answered_draw();
    #[cfg(feature = "gpu")]
    let warp = draw
        .filter(|_| planar.is_none() && profile() == Profile::Immersive)
        .and_then(|d| d.layout)
        .filter(|w| (!w.foveation.is_none() || w.has_inset()) && w.src_size() == size);
    #[cfg(not(feature = "gpu"))]
    let warp: Option<gfx::foveation::Warp> = None;
    if crate::head_testcard::on() {
        let out = warp.map_or(size, |w| (2 * w.encoded.0, w.encoded.1));
        return (out, Pixels::Rgba(crate::head_testcard::card(out)), None);
    }
    if let Some(depth) = planar {
        #[cfg(feature = "gpu")]
        let warped = draw.filter(|d| d.warped.is_some()).and_then(|d| d.layout).filter(|w| w.out_size() == size);
        #[cfg(not(feature = "gpu"))]
        let warped = None;
        if let Some(landed) = landed {
            return (size, Pixels::Landed(landed), warped);
        }
        let rows = if depth == gfx::nv12::Depth::Ten { Pixels::P010(bytes) } else { Pixels::Nv12(bytes) };
        return (size, rows, warped);
    }
    match warp {
        Some(w) if bytes.len() >= (size.0 * size.1 * 4) as usize => {
            let depth = rgba_depth();
            (w.out_size(), planar_rows(gfx::nv12::reference_warped_at(&w, &bytes, depth), depth), Some(w))
        }
        _ => (size, Pixels::Rgba(bytes), None),
    }
}

/// The record's picture layout from `layout` (a frame's warp): its
/// foveation, each eye's rect, and with insets their rects, the windows
/// `fovs` they were drawn through and the tuning's feather
/// (`stream.inset_feather`). `None` leaves the record's two halves.
fn set_layout(record: &mut crate::render_record::RenderRecord, layout: Option<gfx::foveation::Warp>, fovs: Option<[[f32; 4]; 2]>) {
    use crate::render_record::{InsetRecord, Rect};
    let Some(w) = layout else { return };
    let rect = |[x, y, w, h]: [u32; 4]| Rect { x: x as u16, y: y as u16, w: w as u16, h: h as u16 };
    record.foveation = w.foveation;
    record.rects = w.eye_rects().map(rect);
    record.inset = w.inset_rects().zip(fovs).map(|(rects, fovs)| InsetRecord {
        rects: rects.map(rect),
        fovs,
        feather: vr_tuning::get().stream.inset_feather,
    });
}

/// The answered draw's inset windows (inset foveation), in the record's
/// pose; none in a build without the renderer.
fn inset_fovs() -> Option<[[f32; 4]; 2]> {
    #[cfg(feature = "gpu")]
    return native_render::immersive::answered_draw().and_then(|d| d.sample.inset).map(|i| i.fovs);
    #[cfg(not(feature = "gpu"))]
    None
}

/// How the stream encodes.
///
/// `Preview` is the page's stream: the frame halved, x264, a key every
/// 30 frames, no render record. `Immersive` is the headset's: the full
/// frame (both eye targets side by side), hardware HEVC, no B-frames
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

/// The codec each profile's stream is in: the preview page's x264 is
/// H.264, the headset's hardware stream is HEVC.
pub fn codec_of(profile: Profile) -> Codec {
    match profile {
        Profile::Preview => Codec::H264,
        Profile::Immersive => Codec::Hevc,
    }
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

static FRAME_ID: AtomicU64 = AtomicU64::new(1);

/// Convert the draw's immutable LOCAL-space sample to the headset's wire record.
#[cfg(feature = "gpu")]
pub fn record_pose(pose: native_render::immersive::ImmersivePose) -> crate::render_record::ImmersivePose {
    use crate::render_record::{EyeView, ImmersivePose, Pose};
    ImmersivePose {
        pose_id: pose.id,
        epoch: pose.epoch,
        time_ns: pose.time,
        head: Pose { pos: pose.head.1, quat: pose.head.0 },
        eyes: pose.eyes.map(|(quat, pos, [left, right, up, down])| EyeView {
            pose: Pose { quat, pos },
            left,
            right,
            up,
            down,
        }),
    }
}

/// The render record for the frame being fed: a fresh frame id, the
/// pose it was drawn from (the default one, in floating mode, when none
/// was latched) and the two eye rectangles, the frame's halves. And when
/// that pose was received and when the draw latched it, for the latency
/// line.
fn next_record(
    size: (u32, u32),
) -> (crate::render_record::RenderRecord, Option<Instant>, Option<Instant>) {
    use crate::render_record::{Mode, Rect, RenderRecord};
    #[cfg(feature = "gpu")]
    let (pose, pose_at, drawn_at, flat, main_menu) = native_render::immersive::answered_draw().map_or(
        (None, None, None, false, false),
        |draw| (
            Some(record_pose(draw.sample.local_pose)),
            Some(draw.sample.received_at),
            Some(draw.at),
            draw.cinematic,
            draw.main_menu,
        ),
    );
    #[cfg(not(feature = "gpu"))]
    let (pose, pose_at, drawn_at, flat, main_menu) = (None, None, None, false, false);
    let half = (size.0 / 2) as u16;
    let high = size.1 as u16;
    let immersive = pose.is_some() && profile() == Profile::Immersive && !flat;
    let frame_id = FRAME_ID.fetch_add(1, Ordering::Relaxed);
    let record = RenderRecord {
        frame_id,
        mode: if immersive { Mode::Immersive } else { Mode::Floating },
        pose: pose.unwrap_or_default(),
        rects: [
            Rect { x: 0, y: 0, w: half, h: high },
            Rect { x: half, y: 0, w: half, h: high },
        ],
        hud: false,
        main_menu: immersive && main_menu,
        foveation: gfx::foveation::Foveation::NONE,
        inset: None,
    };
    (record, pose_at, drawn_at)
}

/// The HUD layer's rows the readback being answered carries
/// (`native_render::immersive::answering_hud`); none in a build without the
/// renderer.
fn take_hud() -> Option<Vec<u8>> {
    #[cfg(feature = "gpu")]
    return native_render::immersive::take_answered_hud();
    #[cfg(not(feature = "gpu"))]
    None
}

/// The HUD layers of the frames fed and not yet stamped, by frame id, and
/// the tiles the stream has sent ([`hud_tiles::Tiles`]).
#[derive(Default)]
struct HudStream {
    held: VecDeque<(u64, Vec<u8>)>,
    tiles: hud_tiles::Tiles,
}

/// Frames' HUDs kept at once (about 5 MB each): the encoder is a frame or
/// two behind the feed, and a frame the encoder replaced is never stamped.
const HUD_HELD: usize = 4;

impl HudStream {
    fn keep(&mut self, frame_id: u64, hud: Vec<u8>) {
        if self.held.len() >= HUD_HELD {
            self.held.pop_front();
            DROPPED_HUD.fetch_add(1, Ordering::Relaxed);
        }
        self.held.push_back((frame_id, hud));
    }

    /// The HUD SEI payload for the unit of `record`'s frame, if it has one
    /// to send; a frame with no HUD layer resets the stream's tiles.
    fn payload(&mut self, record: &crate::render_record::RenderRecord, key: bool) -> Option<Vec<u8>> {
        if !record.hud {
            self.tiles.forget();
            return None;
        }
        // The frames before this one were replaced or are done.
        while self.held.front().is_some_and(|(id, _)| *id < record.frame_id) {
            self.held.pop_front();
        }
        let (id, _) = self.held.front()?;
        if *id != record.frame_id {
            return None;
        }
        let (_, hud) = self.held.pop_front().expect("the matching HUD is at the front");
        self.tiles.payload(hud, key)
    }
}

static HUD: Mutex<HudStream> = Mutex::new(HudStream {
    held: VecDeque::new(),
    tiles: hud_tiles::Tiles::new(),
});

impl Entry {
    fn payload_len(&self) -> usize {
        self.bytes.len() + self.hud.as_ref().map_or(0, Vec::len)
    }

    /// Only the elementary stream (/eyes) embeds the metadata. The wire
    /// borrows the encoder's bytes directly, including for a pinned key.
    pub fn elementary(&self) -> std::borrow::Cow<'_, [u8]> {
        elementary(&self.bytes, self.record.as_ref(), self.hud.as_deref(), Codec::Hevc)
    }
}

fn elementary<'a>(
    unit: &'a [u8],
    record: Option<&crate::render_record::RenderRecord>,
    hud: Option<&[u8]>,
    codec: Codec,
) -> std::borrow::Cow<'a, [u8]> {
    use std::borrow::Cow;
    let Some(record) = record else { return Cow::Borrowed(unit) };
    let unit = match hud {
        Some(payload) => Cow::Owned(hud_tiles::insert_sei(unit, payload, codec)),
        None => Cow::Borrowed(unit),
    };
    Cow::Owned(crate::render_record::insert_sei(&unit, record, codec))
}

#[cfg(test)]
fn stamp(
    units: Vec<Vec<u8>>,
    pending: &mut VecDeque<crate::render_record::RenderRecord>,
    codec: Codec,
) -> Vec<Vec<u8>> {
    stamp_with(units, pending, &mut HUD.lock().unwrap_or_else(|e| e.into_inner()), codec)
}

#[cfg(test)]
fn stamp_with(
    units: Vec<Vec<u8>>,
    pending: &mut VecDeque<crate::render_record::RenderRecord>,
    hud: &mut HudStream,
    codec: Codec,
) -> Vec<Vec<u8>> {
    units.into_iter().map(|unit| {
        let record = pending.pop_front();
        let payload = record.as_ref().and_then(|r| hud.payload(r, hud_tiles::is_key(&unit, codec)));
        elementary(&unit, record.as_ref(), payload.as_deref(), codec).into_owned()
    }).collect()
}

/// The frames the readback has handed over, for the once-a-second
/// `head eyes: fed` line while a client is on.
static FED: AtomicU64 = AtomicU64::new(0);
static LAST_TELL: AtomicU64 = AtomicU64::new(0);
static START: std::sync::LazyLock<timeline::host_clock::Instant> =
    std::sync::LazyLock::new(timeline::host_clock::Instant::now);

/// A heartbeat while the stream runs: what the tap fed, and how old the
/// pose was at each stage ([`latency`]), once a second.
fn tell() {
    let second = START.elapsed().as_secs();
    let told = LAST_TELL.swap(second, Ordering::Relaxed);
    if second > told {
        eprintln!("head eyes: fed {}", FED.load(Ordering::Relaxed));
        if let Some(line) = latency::line() {
            eprintln!("{line}");
        }
    }
}

/// Closes the performance window with the second's counters
/// ([`crate::stream_perf::close_window`]).
fn close_perf_window(replaced: u64, ring_skipped: u64, eye_skipped: u64) {
    crate::stream_perf::close_window(
        crate::stream_perf::Counts { fed: FED.load(Ordering::Relaxed), replaced, ring_dropped: 0, ring_skipped, eye_skipped },
        DROPPED_RING.load(Ordering::Relaxed),
    );
}

/// The frames the encoder thread's slot replaced before it wrote them
/// (the encoder was behind; the newest frame wins), and the units the
/// ring skipped to reach a key ([`BACKLOG`]).
static REPLACED: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);
/// Entries each bounded queue between the feed and the socket dropped
/// at its cap (oldest first), and the pictures the encoder thread
/// dropped because their session was gone or stale. Shown in
/// `vr.stream.status`.
static DROPPED_RING: AtomicU64 = AtomicU64::new(0);
static DROPPED_PENDING: AtomicU64 = AtomicU64::new(0);
static DROPPED_HUD: AtomicU64 = AtomicU64::new(0);
static DROPPED_LANDED: AtomicU64 = AtomicU64::new(0);
/// Bytes of the frame waiting in the encoder's inbox slot.
static INBOX_BYTES: AtomicUsize = AtomicUsize::new(0);

/// A unit the writer has put on the client's socket: the last stage of
/// the latency line ([`latency`]).
/// When the game received the pose the unit's frame was drawn from, while
/// it is in flight (before [`sent`]): the eye wire's `FRAME` time.
pub fn pose_received(entry: &Entry) -> Option<Instant> {
    latency::pose_received(entry.frame_id)
}

pub fn sent(entry: &Entry) {
    crate::stream_perf::sent(entry.payload_len(), entry.key_picture);
    crate::stream_frames::sent(entry.frame_id, entry.payload_len() as u64, entry.key_picture, entry.refresh);
    latency::sent(entry.frame_id);
}

/// `at` in milliseconds on the clock the stream's figures are told on.
pub fn clock_ms(at: Instant) -> f64 {
    let now = Instant::now();
    START.elapsed().as_secs_f64() * 1e3 - now.saturating_duration_since(at).as_secs_f64() * 1e3
}

/// Where the time goes between the headset's pose and the first byte of
/// the picture drawn from it, per frame id, summed up once a second in
/// the `head eyes: latency` line. Every column counts from the moment
/// the game received the pose (the pose server's latch): `drawn` is when
/// the renderer latched it for the eyes (the late latch, just before the
/// eye passes are recorded), `submitted` when the eye passes and the
/// stream's conversion were all submitted to the GPU, `gpu_done` when the
/// GPU finished them (the queue's submitted-work-done callback, seen on
/// the readback worker's poll, so within a poll's wait of the truth),
/// `mapped` when the readback buffer's map callback fired (the same
/// instant on the zero-copy route, which maps nothing), `fed` when the
/// readback handed the frame over (the answer thread's turn), `encoder_in`
/// when the encoder thread handed it to the encoder, `encoded` when the
/// encoder's unit for it came out and `sent` when the writer had put it on
/// the socket. What follows `sent` (adb reverse, the app's splitter,
/// MediaCodec, the swapchain) is the app's own log line,
/// `predictedDisplayTime - record.time_ns`.
mod latency {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;
    use timeline::host_clock::Instant;
    use agent_proto_vr::{VrStageMs, VrStreamDelayStats, VrStreamMetricsReply, VrStreamMetricsWindow, VrStreamTiming};

    struct Stage {
        frame: u64,
        pose_id: u64,
        pose: Instant,
        drawn: Option<Instant>,
        read: super::ReadStamps,
        fed: Instant,
        /// The encoder thread handed the frame to the encoder.
        submitted: Option<Instant>,
        encoded: Option<Instant>,
    }

    /// A pose received this long before its frame was drawn is stale: the
    /// headset is not sending poses (a live one sends 72 a second).
    pub const STALE_POSE: std::time::Duration = std::time::Duration::from_millis(500);

    /// Whether a frame drawn at `drawn` from the pose received at `pose`
    /// redrew a stale pose ([`STALE_POSE`]).
    pub fn pose_is_stale(pose: Instant, drawn: Instant) -> bool {
        drawn.saturating_duration_since(pose) > STALE_POSE
    }

    /// Frames kept while their units are in flight.
    pub const IN_FLIGHT: usize = 256;

    /// One finished frame's stamps, ms from the pose, by the indices below.
    type Columns = [Option<f32>; 8];
    const DRAWN: usize = 0;
    const SUBMITTED: usize = 1;
    const GPU_DONE: usize = 2;
    const MAPPED: usize = 3;
    const FED: usize = 4;
    const ENCODER_IN: usize = 5;
    const ENCODED: usize = 6;
    const SENT: usize = 7;

    static STAGES: Mutex<VecDeque<Stage>> = Mutex::new(VecDeque::new());
    /// Finished frames' columns since the last line, and the newest frame's.
    static DONE: Mutex<(Vec<Columns>, Option<(u64, u64, Columns)>)> =
        Mutex::new((Vec::new(), None));
    /// Finished frames kept between two lines: a second at 72 fps with
    /// room; a stream that stalls after `sent` stops the line taking them.
    const DONE_KEPT: usize = 512;

    /// Frames in flight now.
    pub fn stages() -> usize {
        STAGES.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    #[cfg(test)]
    pub fn keep_done_for_test(done: &mut Vec<Columns>, at: f32, cap: usize) {
        let mut columns = [None; 8];
        columns[DRAWN] = Some(at);
        keep_done(done, columns, cap);
    }

    /// Adds a finished frame to `done`, dropping the oldest at the cap.
    fn keep_done(done: &mut Vec<Columns>, columns: Columns, cap: usize) {
        if done.len() >= cap {
            done.remove(0);
        }
        done.push(columns);
    }
    /// The last window's per-stage timing, with the time it completed.
    static TIMING: Mutex<Option<(Instant, VrStreamTiming)>> = Mutex::new(None);

    /// One stage's median and p95 over the samples' differences between
    /// column `to` and column `from` (`None`: from the pose). A frame
    /// without either stamp is left out of the stage.
    fn stage_ms(samples: &[Columns], from: Option<usize>, to: usize) -> VrStageMs {
        let mut values: Vec<f32> = samples
            .iter()
            .filter_map(|s| {
                let end = s[to]?;
                Some(end - from.map_or(Some(0.0), |f| s[f])?)
            })
            .map(|v| v.max(0.0))
            .collect();
        values.sort_by(f32::total_cmp);
        if values.is_empty() {
            return VrStageMs::default();
        }
        VrStageMs { p50: Some(quantile(&values, 0.5)), p95: Some(quantile(&values, 0.95)) }
    }

    /// The window's stage times (see `VrStreamTiming`): pose, latched,
    /// eyes submitted, GPU done, mapped, fed, encoder in, encoded, sent.
    fn timing_of(samples: &[Columns], counts: Counts) -> VrStreamTiming {
        VrStreamTiming {
            window_age_ms: None,
            frames: samples.len(),
            draw: stage_ms(samples, None, DRAWN),
            record: stage_ms(samples, Some(DRAWN), SUBMITTED),
            gpu: stage_ms(samples, Some(SUBMITTED), GPU_DONE),
            readback: stage_ms(samples, Some(GPU_DONE), MAPPED),
            copy: stage_ms(samples, Some(MAPPED), FED),
            encode: stage_ms(samples, Some(FED), ENCODED),
            encode_queue: stage_ms(samples, Some(FED), ENCODER_IN),
            encode_work: stage_ms(samples, Some(ENCODER_IN), ENCODED),
            send: stage_ms(samples, Some(ENCODED), SENT),
            total: stage_ms(samples, None, SENT),
            encoder_slot_replaced: counts.replaced,
            ring_skipped: counts.skipped,
            eye_frames_skipped: counts.eye_skipped,
            zero_copy_frames: counts.zero_copy,
            client_decode_ms: None,
            client_display_ms: None,
        }
    }

    /// A window's counters.
    #[derive(Clone, Copy, Default)]
    struct Counts {
        replaced: u64,
        skipped: u64,
        eye_skipped: u64,
        zero_copy: u64,
    }

    /// The last window's timing, aged to now; empty before the first.
    pub fn timing() -> VrStreamTiming {
        match TIMING.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some((at, timing)) => VrStreamTiming { window_age_ms: Some(at.elapsed().as_millis() as u64), ..timing.clone() },
            None => VrStreamTiming::default(),
        }
    }

    /// Once-per-second completed windows exposed to the read-only agent API.
    const HISTORY: usize = 120;
    static WINDOWS: Mutex<VecDeque<VrStreamMetricsWindow>> = Mutex::new(VecDeque::new());

    /// A frame the readback handed over, with the pose it was drawn from.
    /// A frame with no pose (floating) is not measured.
    pub fn fed(
        frame: u64,
        pose_id: u64,
        pose: Option<Instant>,
        drawn: Option<Instant>,
        read: super::ReadStamps,
        fed: Instant,
    ) {
        let Some(pose) = pose else { return };
        // A pose that old is a headset that stopped sending (taken off,
        // app paused): the frame redraws the last pose, and its age would
        // run the draw stage up forever. It is not measured.
        if drawn.is_some_and(|drawn| pose_is_stale(pose, drawn)) {
            return;
        }
        crate::stream_frames::begin(frame, pose_id, pose, drawn, read, fed);
        let mut stages = STAGES.lock().unwrap_or_else(|e| e.into_inner());
        if stages.len() >= IN_FLIGHT {
            stages.pop_front();
        }
        stages.push_back(Stage { frame, pose_id, pose, drawn, read, fed, submitted: None, encoded: None });
    }

    /// The encoder thread is about to hand the frame to the encoder:
    /// `fed` to here is the wait in the inbox and behind the thread's
    /// previous frame, here to `encoded` the encoder's own work.
    // Called by the macOS VideoToolbox session only.
    #[cfg_attr(not(all(feature = "head-eyes", target_os = "macos")), allow(dead_code))]
    pub fn submitted(frame: u64) {
        let now = Instant::now();
        let mut stages = STAGES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(stage) = stages.iter_mut().rev().find(|s| s.frame == frame) {
            stage.submitted = Some(now);
        }
        drop(stages);
        crate::stream_frames::encoder_in(frame, now);
    }

    /// The frame's unit left the encoder.
    pub fn encoded(frame: u64) {
        let now = Instant::now();
        let mut stages = STAGES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(stage) = stages.iter_mut().rev().find(|s| s.frame == frame) {
            stage.encoded = Some(now);
        }
        drop(stages);
        crate::stream_frames::encoded(frame, now);
    }

    /// The frame's unit is on the socket: the frame is done.
    /// When the game received the pose frame `frame` was drawn from, while
    /// the frame is in flight.
    pub fn pose_received(frame: u64) -> Option<Instant> {
        STAGES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|s| s.frame == frame).map(|s| s.pose)
    }

    pub fn sent(frame: u64) {
        let now = Instant::now();
        let mut stages = STAGES.lock().unwrap_or_else(|e| e.into_inner());
        let Some(at) = stages.iter().position(|s| s.frame == frame) else {
            return;
        };
        let stage = stages.remove(at).expect("found");
        drop(stages);
        let columns = columns(&stage, now);
        let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
        keep_done(&mut done.0, columns, DONE_KEPT);
        done.1 = Some((frame, stage.pose_id, columns));
    }

    /// One frame's columns, ms from the pose: each stage is clamped to
    /// no earlier than the one before it (the GPU and map callbacks are
    /// seen on a poll, so one can be stamped just after the next), and a
    /// stage the frame has no stamp for stays `None`.
    fn columns(stage: &Stage, sent: Instant) -> Columns {
        let mut floor = stage.pose;
        let mut column = |at: Option<Instant>| {
            at.map(|at| {
                floor = floor.max(at);
                elapsed_ms(stage.pose, floor)
            })
        };
        [
            column(stage.drawn),
            column(stage.read.submitted),
            column(stage.read.gpu_done),
            column(stage.read.mapped),
            column(Some(stage.fed)),
            column(stage.submitted),
            column(stage.encoded),
            column(Some(sent)),
        ]
    }

    fn quantile(sorted: &[f32], q: f32) -> f32 {
        sorted[((sorted.len() as f32 * q).ceil() as usize).clamp(1, sorted.len()) - 1]
    }

    /// Eye frames the renderer skipped at its in-flight cap since the
    /// last window (`native_render::eye_flight`).
    #[cfg(feature = "gpu")]
    fn eye_frames_skipped() -> u64 {
        native_render::eye_flight::take_skipped()
    }

    #[cfg(not(feature = "gpu"))]
    fn eye_frames_skipped() -> u64 {
        0
    }

    /// The eye-flight tickets' time out, as the line's tail; empty with no
    /// GPU.
    #[cfg(feature = "gpu")]
    fn eye_flight_tail() -> String {
        let (n, mean, max) = native_render::eye_flight::take_held();
        format!(", eye flight held {mean:.1}/{max:.1} ms (mean/max over {n})")
    }

    #[cfg(not(feature = "gpu"))]
    fn eye_flight_tail() -> String {
        String::new()
    }

    fn elapsed_ms(start: Instant, end: Instant) -> f32 {
        end.saturating_duration_since(start).as_secs_f32() * 1e3
    }

    fn stage(samples: &[Columns], latest: Columns, index: usize) -> VrStreamDelayStats {
        let mut values: Vec<f32> = samples.iter().filter_map(|sample| sample[index]).collect();
        values.sort_by(f32::total_cmp);
        VrStreamDelayStats {
            count: values.len(),
            p50_ms: (!values.is_empty()).then(|| quantile(&values, 0.5)),
            p95_ms: (!values.is_empty()).then(|| quantile(&values, 0.95)),
            latest_ms: latest[index],
        }
    }

    /// The line for the frames finished since the last one, and the
    /// counts the slot and the ring dropped; `None` when nothing was.
    pub fn line() -> Option<String> {
        let (samples, last) = {
            let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
            (std::mem::take(&mut done.0), done.1.take())
        };
        let zero_copy = super::ZERO_COPY.swap(0, Ordering::Relaxed);
        let Some((last_frame, last_pose, last)) = last else {
            // No unit reached the socket: the window still closes, so the
            // rates fall to zero rather than hold the last second's.
            super::close_perf_window(0, 0, 0);
            return None;
        };
        let at_ms = super::START.elapsed().as_millis().min(u64::MAX as u128) as u64;
        let window = VrStreamMetricsWindow {
            at_ms,
            count: samples.len(),
            frame_id: last_frame,
            pose_id: last_pose,
            drawn: stage(&samples, last, DRAWN),
            eyes_submitted: stage(&samples, last, SUBMITTED),
            gpu_done: stage(&samples, last, GPU_DONE),
            mapped: stage(&samples, last, MAPPED),
            fed: stage(&samples, last, FED),
            encoder_in: stage(&samples, last, ENCODER_IN),
            encoded: stage(&samples, last, ENCODED),
            sent: stage(&samples, last, SENT),
            encoder_slot_replaced: super::REPLACED.swap(0, Ordering::Relaxed),
            ring_skipped: super::SKIPPED.swap(0, Ordering::Relaxed),
            eye_frames_skipped: eye_frames_skipped(),
            zero_copy_frames: zero_copy,
        };
        super::close_perf_window(window.encoder_slot_replaced, window.ring_skipped, window.eye_frames_skipped);
        let counts = Counts {
            replaced: window.encoder_slot_replaced,
            skipped: window.ring_skipped,
            eye_skipped: window.eye_frames_skipped,
            zero_copy,
        };
        *TIMING.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), timing_of(&samples, counts)));
        {
            let mut windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
            push_history(&mut windows, window);
        }
        let mut out = format!(
            "head eyes: latency, pose received to (ms, median/p95 over {} frames):",
            window.count
        );
        let named = [
            ("drawn", window.drawn),
            ("submitted", window.eyes_submitted),
            ("gpu_done", window.gpu_done),
            ("mapped", window.mapped),
            ("fed", window.fed),
            ("encoder_in", window.encoder_in),
            ("encoded", window.encoded),
            ("sent", window.sent),
        ];
        for (name, stats) in named {
            out.push_str(&format!(
                " {name} {:.0}/{:.0}",
                stats.p50_ms.unwrap_or(0.0),
                stats.p95_ms.unwrap_or(0.0),
            ));
        }
        let latest: Vec<String> = named.iter().map(|(_, s)| format!("{:.0}", s.latest_ms.unwrap_or(0.0))).collect();
        out.push_str(&format!(
            "; frame {last_frame} (pose {last_pose}): {}; zero-copy {zero_copy} of {} frames; encoder slot replaced {} frames, ring skipped {} units, eye frames skipped {}{}",
            latest.join("/"),
            window.count,
            window.encoder_slot_replaced,
            window.ring_skipped,
            window.eye_frames_skipped,
            eye_flight_tail(),
        ));
        Some(out)
    }

    pub fn metrics(limit: Option<usize>) -> VrStreamMetricsReply {
        let limit = limit.unwrap_or(30).clamp(1, HISTORY);
        let now_ms = super::START.elapsed().as_millis().min(u64::MAX as u128) as u64;
        let windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        let selected = select(&windows, limit);
        let last_window_age_ms = windows.back().map(|window| now_ms.saturating_sub(window.at_ms));
        VrStreamMetricsReply {
            active: super::wants(),
            last_window_age_ms,
            windows: selected,
        }
    }

    fn select(windows: &VecDeque<VrStreamMetricsWindow>, limit: usize) -> Vec<VrStreamMetricsWindow> {
        windows.iter().skip(windows.len().saturating_sub(limit)).copied().collect()
    }

    fn push_history(windows: &mut VecDeque<VrStreamMetricsWindow>, window: VrStreamMetricsWindow) {
        if windows.len() == HISTORY {
            windows.pop_front();
        }
        windows.push_back(window);
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Columns from ms values, `None` for a missing stamp.
        fn row(ms: [Option<f32>; 8]) -> Columns {
            ms
        }

        #[test]
        fn a_windows_stages_are_the_gaps_between_a_frames_stamps() {
            // pose -> drawn 2, submitted 4, gpu_done 5, mapped 6, fed 8,
            // encoder in 9, encoded 20, sent 21
            let a = row([Some(2.0), Some(4.0), Some(5.0), Some(6.0), Some(8.0), Some(9.0), Some(20.0), Some(21.0)]);
            // a frame with no GPU or map stamp: the stages either side of them are left out
            let b = row([Some(4.0), Some(5.0), None, None, Some(10.0), Some(13.0), Some(14.0), Some(15.0)]);
            let counts = Counts { replaced: 3, skipped: 1, eye_skipped: 4, zero_copy: 2 };
            let t = timing_of(&[a, b], counts);
            assert_eq!(t.frames, 2);
            assert_eq!(t.draw.p50, Some(2.0));
            assert_eq!((t.record.p50, t.record.p95), (Some(1.0), Some(2.0)));
            assert_eq!((t.gpu.p50, t.gpu.p95), (Some(1.0), Some(1.0)));
            assert_eq!(t.readback.p50, Some(1.0));
            assert_eq!(t.copy.p50, Some(2.0));
            assert_eq!(t.encode.p50, Some(4.0));
            assert_eq!(t.encode.p95, Some(12.0));
            // The encode stage split: the wait to be submitted, the encoder's work.
            assert_eq!((t.encode_queue.p50, t.encode_queue.p95), (Some(1.0), Some(3.0)));
            assert_eq!((t.encode_work.p50, t.encode_work.p95), (Some(1.0), Some(11.0)));
            assert_eq!(t.send.p50, Some(1.0));
            assert_eq!(t.total.p95, Some(21.0));
            assert_eq!((t.encoder_slot_replaced, t.ring_skipped, t.eye_frames_skipped, t.zero_copy_frames), (3, 1, 4, 2));
            assert_eq!(timing_of(&[], Counts::default()).encode_work, VrStageMs::default());
        }

        #[test]
        fn stream_metrics_history_returns_the_newest_bounded_windows() {
            use agent_proto_vr::VrStreamMetricsWindow;
            let mut windows = VecDeque::new();
            for at_ms in 0..125 {
                push_history(&mut windows, VrStreamMetricsWindow { at_ms, ..Default::default() });
            }
            assert_eq!(windows.len(), 120);
            assert_eq!((windows.front().unwrap().at_ms, windows.back().unwrap().at_ms), (5, 124));
            let all = select(&windows, HISTORY);
            assert_eq!(all.len(), 120);
            assert_eq!((all[0].at_ms, all[119].at_ms), (5, 124));
            let last = select(&windows, 2);
            assert_eq!(last.iter().map(|window| window.at_ms).collect::<Vec<_>>(), [123, 124]);
        }

        #[test]
        fn every_stage_sits_in_order_between_the_pose_and_the_socket() {
            let pose = Instant::now();
            let at = |ms: u64| pose + std::time::Duration::from_millis(ms);
            let stage = Stage {
                frame: 1,
                pose_id: 1,
                pose,
                drawn: Some(at(5)),
                read: super::super::ReadStamps { submitted: Some(at(20)), gpu_done: Some(at(50)), mapped: Some(at(52)) },
                fed: at(60),
                submitted: Some(at(64)),
                encoded: Some(at(70)),
            };
            let got = columns(&stage, at(80));
            let want = [5.0, 20.0, 50.0, 52.0, 60.0, 64.0, 70.0, 80.0];
            for (got, want) in got.iter().zip(want) {
                assert!((got.unwrap() - want).abs() < 0.01, "{got:?} vs {want}");
            }
            // The GPU callback stamped after the map callback is clamped up
            // to it, never earlier than `drawn`; a frame with no read stamps
            // keeps those columns null.
            let late = Stage { read: super::super::ReadStamps { gpu_done: Some(at(55)), mapped: Some(at(53)), ..stage.read }, ..stage };
            let got = columns(&late, at(80));
            assert_eq!(got[MAPPED], got[GPU_DONE]);
            assert!(got[GPU_DONE].unwrap() <= got[FED].unwrap());
            let none = Stage { read: super::super::ReadStamps::default(), submitted: None, ..stage };
            let got = columns(&none, at(80));
            assert_eq!((got[SUBMITTED], got[GPU_DONE], got[MAPPED], got[ENCODER_IN]), (None, None, None, None));
            assert!((got[FED].unwrap() - 60.0).abs() < 0.01);
            // p50 over frames counts only the frames that have the stage.
            let rows = [columns(&stage, at(80)), columns(&none, at(80))];
            assert_eq!(super::stage(&rows, rows[1], GPU_DONE).count, 1);
            assert_eq!(super::stage(&rows, rows[1], FED).count, 2);
        }

        #[test]
        fn stream_metrics_keep_missing_stages_null() {
            let rows = [row([None, None, None, None, Some(12.0), None, None, Some(20.0)])];
            let missing = stage(&rows, rows[0], DRAWN);
            assert_eq!(missing.count, 0);
            assert_eq!((missing.p50_ms, missing.p95_ms, missing.latest_ms), (None, None, None));
        }
    }
}

/// Recent completed eye-stream timing windows for `vr.stream.metrics`.
/// Empty `windows` means no pose-backed access unit has completed; an increasing
/// `last_window_age_ms` exposes an ongoing stall without inventing samples.
pub fn metrics(limit: Option<usize>) -> agent_proto_vr::VrStreamMetricsReply {
    latency::metrics(limit)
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
/// pinned one, and a ring holding more than [`BACKLOG`] units jumps to
/// its newest key unit: a client that cannot keep up gets the live edge
/// whole rather than the old frames first.
fn push_as(bytes: Vec<u8>, codec: Codec, encoder_epoch: u64) {
    push_unit(bytes, codec, encoder_epoch, UnitMeta::default());
}

/// [`push_as`] with what the in-process session knows of the unit.
fn push_unit(bytes: Vec<u8>, codec: Codec, encoder_epoch: u64, meta: UnitMeta) {
    if bytes.is_empty() {
        return;
    }
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    // Stop at the first picture slice. Its compressed payload can be
    // megabytes long and emulation prevention excludes start codes in it.
    let (key, key_picture) = picture_kind(&bytes, codec);
    let frame_id = meta.record.map_or(0, |record| record.frame_id);
    if frame_id != 0 {
        latency::encoded(frame_id);
    }
    let refresh = frame_id != 0 && {
        let mut ids = REFRESH_IDS.lock().unwrap_or_else(|e| e.into_inner());
        while ids.front().is_some_and(|&id| id < frame_id) {
            ids.pop_front();
        }
        ids.front() == Some(&frame_id) && ids.pop_front().is_some()
    };
    // A refresh repairs missing HUD tiles as well as video references.
    let hud = meta.record.as_ref().and_then(|record| {
        HUD.lock().unwrap_or_else(|e| e.into_inner()).payload(record, key_picture || refresh)
    });
    let entry = Entry {
        seq,
        bytes,
        record: meta.record,
        hud,
        encoder_epoch,
        key_picture,
        frame_id,
        refresh,
        ltr_token: meta.ltr_token,
        encoded_at: Instant::now(),
    };
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    if key {
        ring.key = Some(entry.clone());
    }
    ring.bytes += entry.payload_len();
    ring.queue.push_back(entry);
    if ring.queue.len() > BACKLOG
        && let Some(at) = ring.queue.iter().rposition(|entry| carries_key(&entry.bytes, codec))
        && at > 0
    {
        let skipped: Vec<Entry> = ring.queue.drain(..at).collect();
        for entry in skipped {
            ring.bytes -= entry.payload_len();
            SKIPPED.fetch_add(1, Ordering::Relaxed);
            crate::stream_frames::gone(entry.frame_id, VrFrameEnd::TooOld);
        }
    }
    while ring.bytes > CAP
        && let Some(front) = ring.queue.pop_front()
    {
        ring.bytes -= front.payload_len();
        DROPPED_RING.fetch_add(1, Ordering::Relaxed);
        crate::stream_frames::gone(front.frame_id, VrFrameEnd::TooOld);
    }
    drop(ring);
    RING_ADDED.notify_one();
}

/// Whether Annex-B bytes carry a random access point: a sequence
/// parameter set (H.264 7, HEVC the VPS and SPS 32, 33) or an IDR slice
/// behind a start code.
fn carries_key(bytes: &[u8], codec: Codec) -> bool {
    picture_kind(bytes, codec).0
}

/// Random access marker and actual IDR picture, respectively. Accept
/// both three- and four-byte Annex-B start codes.
fn picture_kind(bytes: &[u8], codec: Codec) -> (bool, bool) {
    let mut key = false;
    for header in bytes.windows(4).filter(|w| w[..3] == [0, 0, 1]) {
        let kind = codec.nal_type(header[3]);
        key |= codec.is_key_nal(kind);
        if codec.is_slice(kind) {
            return (key, codec.is_idr(kind));
        }
    }
    (key, false)
}

#[cfg(test)]
/// Whether Annex-B bytes carry a slice NAL ([`Codec::is_slice`]) behind a
/// start code of either length: the picture's own data, which a unit
/// still arriving has not reached while it holds only its delimiter,
/// parameter sets and SEI. Emulation prevention keeps `00 00 01` out of
/// a NAL's payload, so a hit is a NAL header.
fn has_slice(bytes: &[u8], codec: Codec) -> bool {
    bytes
        .windows(4)
        .any(|w| w[..3] == [0, 0, 1] && codec.is_slice(codec.nal_type(w[3])))
}

/// A stand-in for the encoder thread, for the stream's tests: one HEVC unit
/// a call, a key (VPS and IDR) when a key was requested or the epoch moved
/// since its last unit, a delta otherwise, tagged with the epoch in force.
#[cfg(all(test, feature = "head-eyes", target_os = "macos"))]
pub(crate) fn fake_encode(session_epoch: &mut Option<u64>) {
    let epoch = IMMERSIVE_SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).epoch;
    let key = KEY.take() || *session_epoch != Some(epoch);
    *session_epoch = Some(epoch);
    let mut unit = vec![0, 0, 0, 1, 0x46, 0x01, 0x50];
    if key {
        unit.extend_from_slice(&[0, 0, 0, 1, 0x40, 0x01, 0x0c, 0, 0, 0, 1, 0x26, 0x01, 0xaf]);
    } else {
        unit.extend_from_slice(&[0, 0, 0, 1, 0x02, 0x01, 0xd0]);
    }
    push_as(unit, Codec::Hevc, epoch);
}

/// The pinned key access unit: what a client joining between key frames
/// starts at ([`crate::head_pose_server::serve_eyes`] writes it first).
pub fn last_key() -> Option<Entry> {
    RING.lock()
        .unwrap_or_else(|e| e.into_inner())
        .key
        .clone()
}

/// Waits up to `timeout` for entries and takes everything queued. An
/// empty Vec is a quiet stream, not an end: the caller polls on.
pub fn drain(timeout: Duration) -> Vec<Entry> {
    let mut ring = wait_for_ring(timeout);
    ring.bytes = 0;
    let entries = ring.queue.drain(..).collect();
    drop(ring);
    #[cfg(feature = "head-eyes")]
    encoder::writer_ready();
    entries
}

/// Units waiting in the ring for the socket.
pub fn ring_len() -> usize {
    RING.lock().unwrap_or_else(|e| e.into_inner()).queue.len()
}

/// Take one unit without pulling pending units out of the ring.
pub fn take_next(timeout: Duration) -> Option<Entry> {
    let mut ring = wait_for_ring(timeout);
    let entry = ring.queue.pop_front()?;
    ring.bytes -= entry.payload_len();
    drop(ring);
    #[cfg(feature = "head-eyes")]
    encoder::writer_ready();
    Some(entry)
}

fn wait_for_ring(timeout: Duration) -> std::sync::MutexGuard<'static, Ring> {
    let deadline = Instant::now() + timeout;
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    while ring.queue.is_empty() {
        let Some(wait) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if wait.is_zero() {
            break;
        }
        ring = RING_ADDED
            .wait_timeout(ring, wait)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    ring
}

/// The long form of the Annex-B start code.
const START_CODE: [u8; 4] = [0, 0, 0, 1];

/// Splits Annex-B bytes into access units at their delimiters: a unit
/// ends where the next delimiter NAL (H.264 type 9, HEVC 35, the AUD the
/// sidecar's bitstream filter inserts) or a parameter set (H.264 SPS and
/// PPS, HEVC VPS, SPS and PPS) after a slice begins, so
/// every ring entry ends a whole frame and a client joining the stream
/// at any entry has the parameter sets ahead of the frame that needs
/// them. What is left over is the start of a unit still arriving.
fn split_units(bytes: &[u8], codec: Codec) -> (Vec<Vec<u8>>, &[u8]) {
    let mut units = Vec::new();
    let mut start = 0usize;
    let mut at = 0usize;
    // A parameter set heads a new unit only after a slice: behind a
    // delimiter (the AUD, parameter sets, IDR) it stays with its key frame,
    // so the pinned key unit carries the sets its slice needs.
    let mut has_slice = false;
    while at + 4 < bytes.len() {
        if bytes[at..].starts_with(&START_CODE) {
            let kind = codec.nal_type(bytes[at + 4]);
            let ends = codec.is_aud(kind) || (codec.is_param_set(kind) && has_slice);
            if ends && at > start {
                units.push(bytes[start..at].to_vec());
                start = at;
                has_slice = false;
            }
            if codec.is_slice(kind) {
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
    use std::io::{self, BufReader, Read, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::{Arc, OnceLock};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::{
        BROKEN, Codec, GAP, IMMERSIVE_SETTINGS, ImmersiveSettings, Profile, packet_pipe,
        push_as, split_units,
    };
    use crate::render_record::RenderRecord;
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use timeline::host_clock::Instant;

    /// The records of the frames the live sidecar was fed and has not
    /// yet answered, oldest first.
    static PENDING: Mutex<VecDeque<RenderRecord>> = Mutex::new(VecDeque::new());

    /// Records kept at once. The encoder is a frame or two behind the
    /// feed (the sidecar holds one input frame, VideoToolbox its low-delay
    /// few); a unit the encoder dropped, or an encode that failed, never
    /// pops its record, and an unbounded queue grew by one per such frame
    /// and stamped every later unit with the wrong frame's record.
    pub const PENDING_CAP: usize = 32;

    /// Queues `record` for the next unit out of the encoder.
    fn keep_pending(record: RenderRecord) {
        let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        let dropped = super::push_capped(&mut pending, record, PENDING_CAP);
        super::DROPPED_PENDING.fetch_add(dropped as u64, Ordering::Relaxed);
    }

    /// Live sidecar processes (an ffmpeg and its reader thread).
    static SIDECARS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// Counts one [`Sidecar`] while it lives.
    struct SidecarCount;

    impl SidecarCount {
        fn new() -> Self {
            SIDECARS.fetch_add(1, Ordering::Relaxed);
            Self
        }
    }

    impl Drop for SidecarCount {
        fn drop(&mut self) {
            SIDECARS.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// What the encoder holds now.
    pub struct Live {
        pub pending: usize,
        pub sidecars: usize,
        pub sessions: usize,
    }

    pub fn live() -> Live {
        Live {
            pending: PENDING.lock().unwrap_or_else(|e| e.into_inner()).len(),
            sidecars: SIDECARS.load(Ordering::Relaxed),
            #[cfg(target_os = "macos")]
            sessions: super::vt::live_sessions(),
            #[cfg(not(target_os = "macos"))]
            sessions: 0,
        }
    }

    /// The last client left: the encoder thread drops its sidecar and
    /// session at its next wake.
    pub fn reap() {
        INBOX.reap();
    }

    /// The encoder thread's inbox: one slot. The encode is handed off
    /// the render thread entirely; a frame arriving before the thread
    /// took the last one replaces it (and counts in
    /// [`super::REPLACED`]), so the thread always takes the newest frame
    /// the game drew, never a queue of older ones (a bounded channel
    /// that refused the newest kept the two oldest, each a frame of
    /// delay at the game's 20 fps).
    static INBOX: Inbox = Inbox {
        slot: Mutex::new(None),
        arrived: std::sync::Condvar::new(),
        reap: AtomicBool::new(false),
    };
    static THREAD: std::sync::Once = std::sync::Once::new();

    struct Inbox {
        slot: Mutex<Option<Job>>,
        arrived: std::sync::Condvar,
        /// The last client left ([`reap`]).
        reap: AtomicBool,
    }

    /// Release the encoder after the socket takes the previous unit.
    /// Synchronize with the check below without holding the ring lock.
    pub(super) fn writer_ready() {
        let _slot = INBOX.slot.lock().unwrap_or_else(|e| e.into_inner());
        INBOX.arrived.notify_one();
    }

    impl Inbox {
        /// Takes the slot's frame, waiting for one; `None` when the last
        /// client left and the thread is to drop its encoders.
        fn take(&self) -> Option<Job> {
            let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if self.reap.swap(false, Ordering::AcqRel) && !super::wants() {
                    slot.take();
                    super::INBOX_BYTES.store(0, Ordering::Relaxed);
                    return None;
                }
                // When the writer backs up, replace unsent raw frames in
                // the inbox. Dropping encoded deltas instead would break
                // the reference chain and force another key burst.
                let blocked = slot.as_ref().is_some_and(|job| job.profile == Profile::Immersive)
                    && super::wants() && super::ring_len() != 0;
                if !blocked && let Some(job) = slot.take() {
                    super::INBOX_BYTES.store(0, Ordering::Relaxed);
                    return Some(job);
                }
                slot = self.arrived.wait(slot).unwrap_or_else(|e| e.into_inner());
            }
        }

        /// Wakes the thread to drop its encoders.
        fn reap(&self) {
            self.reap.store(true, Ordering::Release);
            // Under the slot's lock, so the wake cannot fall between the
            // thread's check and its wait.
            let _slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            self.arrived.notify_one();
        }

        /// Puts a frame in the slot; the frame it replaces is dropped.
        fn put(&self, mut job: Job) {
            let bytes = job.pixels.len();
            let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            // A frame replaced before the thread took it hands its
            // recovery on to the frame that replaces it.
            if let Some(old) = slot.as_ref() {
                job.recovery = job.recovery.max(old.recovery);
                job.gap = job.gap.max(old.gap);
            }
            let replaced = slot.replace(job);
            super::INBOX_BYTES.store(bytes, Ordering::Relaxed);
            drop(slot);
            if let Some(old) = replaced {
                super::REPLACED.fetch_add(1, Ordering::Relaxed);
                crate::stream_frames::gone(old.record.frame_id, super::VrFrameEnd::Replaced);
            }
            self.arrived.notify_one();
        }
    }

    /// One presented frame for the encoder thread.
    struct Job {
        size: (u32, u32),
        profile: Profile,
        record: RenderRecord,
        /// The sidecar's input rows: NV12 under the immersive profile,
        /// RGBA under the preview's (P010 when `ten_bit`).
        pixels: Vec<u8>,
        /// The rows (or the landed picture) are P010 for a Main10 session.
        ten_bit: bool,
        /// The immersive picture the readback already wrote into a pool
        /// buffer of the in-process session, in place of `pixels` (empty).
        landed: Option<super::Landed>,
        /// The time since the render thread offered the frame before
        /// this one: the feed's own gap, whatever the encoder thread was
        /// doing (a new sidecar's first write blocks while VideoToolbox
        /// starts, longer than [`GAP`]).
        gap: Duration,
        /// A recovery the eye wire asked for (`super::RECOVERY_*`, 0 none).
        recovery: u8,
    }

    /// When the render thread last offered a frame.
    static LAST_OFFER: Mutex<Option<Instant>> = Mutex::new(None);

    /// One live sidecar: the child process, its stdin and the size it
    /// was spawned for. A frame of a different size ends it and the
    /// next frame spawns a new one.
    struct Sidecar {
        child: Child,
        stdin: ChildStdin,
        reader: thread::JoinHandle<()>,
        stopped: Arc<AtomicBool>,
        size: (u32, u32),
        profile: Profile,
        settings: ImmersiveSettings,
        _count: SidecarCount,
    }

    /// Ends the live sidecar, if any: its process, then its reader.
    fn stop_sidecar(sidecar: &mut Option<Sidecar>) {
        if let Some(mut dead) = sidecar.take() {
            dead.stopped.store(true, Ordering::Release);
            let _ = dead.child.kill();
            let _ = dead.child.wait();
            let _ = dead.reader.join();
        }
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
    pub fn available() -> bool {
        found() || cfg!(target_os = "macos")
    }

    /// Spawn the sidecar with raw frames in and Annex-B bytes out. The
    /// immersive encoder also writes one packet length row before each
    /// complete picture so the reader can frame it without a timing guess.
    fn spawn(size: (u32, u32), profile: Profile, settings: ImmersiveSettings) -> Option<Sidecar> {
        let (args, stderr) = match profile {
            Profile::Preview => (preview_args(size), Stdio::null()),
            Profile::Immersive => (immersive_args(size, settings.mbps), Stdio::piped()),
        };
        let mut child = Command::new("ffmpeg")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        let rows = child.stderr.take();
        PENDING.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let stopped = Arc::new(AtomicBool::new(false));
        let reader_stopped = Arc::clone(&stopped);
        let reader = match thread::Builder::new().name("head-eyes-read".to_owned()).spawn(move || {
            background::raise_current();
            let result = if let Some(rows) = rows {
                packet_pipe::read_packets(BufReader::new(rows), stdout, |packet| {
                    let record = PENDING.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                    super::push_unit(packet, Codec::Hevc, settings.epoch, super::UnitMeta { record, ltr_token: 0 });
                })
            } else {
                read_preview(stdout, settings.epoch)
            };
            if !reader_stopped.load(Ordering::Acquire) {
                match result {
                    Ok(()) => eprintln!("head eyes: the encoder output closed"),
                    Err(why) => eprintln!("head eyes: the encoded stream broke: {why}"),
                }
                BROKEN.store(true, Ordering::Relaxed);
            }
        }) {
            Ok(reader) => reader,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        };
        Some(Sidecar { child, stdin, reader, stopped, size, profile, settings, _count: SidecarCount::new() })
    }

    /// The bitstream filter that inserts the access-unit delimiter and
    /// writes the VUI's colour description, whatever the encoder wrote:
    /// primaries 1 (BT.709), transfer 13 (sRGB, IEC 61966-2-1), matrix 1
    /// (BT.709), limited range.
    pub const IMMERSIVE_BSF: &str = "hevc_mp4toannexb,hevc_metadata=aud=insert:video_full_range_flag=0:colour_primaries=1:transfer_characteristics=13:matrix_coefficients=1";

    /// The sidecar's input queue, in frames ([`immersive_args`]).
    pub const THREAD_QUEUE_SIZE: &str = "1";

    /// The immersive sidecar's arguments: the NV12 frame in as it is (the
    /// renderer's compute pass made it from the full-range, sRGB-encoded
    /// RGBA with the BT.709 matrix and limited range, which is what the
    /// stream's VUI says ([`IMMERSIVE_BSF`]); `gfx::nv12`), so no filter
    /// runs and the pipe carries 1.5 bytes a pixel, VideoToolbox HEVC (Main profile) with `-realtime 0` (which sustains 72
    /// fps at 3840x1920 where `-realtime 1` does not), no B-frames, no
    /// lookahead, one key a second, an access-unit delimiter ahead of
    /// every frame and every frame passed through at its own time.
    pub fn immersive_args(size: (u32, u32), mbps: u32) -> Vec<String> {
        [
            "-hide_banner",
            "-loglevel",
            "error",
            // No `-fflags nobuffer`: it drops a frame, and the records
            // line up with the units one to one.
            "-f",
            "rawvideo",
            "-pix_fmt",
            "nv12",
            "-s",
            &format!("{}x{}", size.0, size.1),
            "-framerate",
            "72",
            // ffmpeg's demuxer thread reads ahead of the encoder into a
            // queue of whole frames (8 by default, 14 MB each at the
            // stream's size). The queue is a second inbox that keeps the
            // oldest frames and hides the encoder's backlog from
            // [`INBOX`], which keeps the newest: with one slot the write
            // on stdin blocks while the encoder is busy and the stale
            // frame is the one replaced here.
            "-thread_queue_size",
            THREAD_QUEUE_SIZE,
            "-i",
            "pipe:0",
            "-c:v",
            "hevc_videotoolbox",
            "-realtime",
            "0",
            // The encoder's speed hint over quality (VideoToolbox's
            // PrioritizeEncodingSpeedOverQuality), as the in-process
            // session sets it. `-realtime` stays 0: at the stream's size
            // 1 is the slower setting (the encoder bench note).
            "-prio_speed",
            "1",
            // ffmpeg's low-delay mode: without it the sidecar holds
            // about four frames between its stdin and its stdout (210 ms
            // at the game's 20 fps, 150 at 40), with it the first byte
            // of a frame is out 25 to 45 ms after the frame went in
            // (docs/extensions/game/notes/2026-12-03-eye-stream-latency.md).
            "-flags",
            "+low_delay",
            "-bf",
            "0",
            // One reference frame: the SPS then says max_dec_pic_buffering
            // 1 (VideoToolbox's default is 5), and a device decoder that
            // sizes its output delay by it shows a frame as it is decoded.
            "-max_ref_frames",
            "1",
            "-g",
            "72",
            "-b:v",
            &format!("{mbps}M"),
            "-profile:v",
            "main",
            // The colour the stream means, in the encoder's own tags and
            // in the SPS VUI: BT.709 matrix and primaries, the sRGB
            // transfer, limited range (docs/extensions/game/vr-head-look.md,
            // "Colour and the test card").
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "iec61966-2-1",
            "-color_range",
            "tv",
            "-bsf:v",
            IMMERSIVE_BSF,
            "-fps_mode",
            "passthrough",
            "-map",
            "0:v:0",
            "-f",
            "tee",
            packet_pipe::TEE_OUTPUT,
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
    pub fn encode(size: (u32, u32), pixels: super::Pixels, record: RenderRecord) {
        use super::Pixels;
        let (width, height) = (size.0 as usize, size.1 as usize);
        let nv12_bytes = gfx::nv12::nv12_len((size.0 & !1, size.1 & !1));
        let short = match &pixels {
            Pixels::Rgba(rgba) => rgba.len() < width * height * 4,
            Pixels::Nv12(nv12) => nv12.len() < nv12_bytes,
            Pixels::P010(p010) => p010.len() < nv12_bytes * 2,
            Pixels::Landed(_) => false,
        };
        if width == 0 || height == 0 || short {
            return;
        }
        THREAD.call_once(|| {
            let _ = thread::Builder::new()
                .name("head-eyes-encode".to_owned())
                .spawn(|| {
                    background::raise_current();
                    run()
                });
        });
        // The immersive frame goes whole (cropped to even sizes for 4:2:0);
        // the preview's is halved.
        let now = Instant::now();
        let gap = LAST_OFFER
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(now)
            .map_or(Duration::ZERO, |was| now - was);
        // A new client or epoch: past the gap, so the session forces a
        // key picture (a sidecar is restarted, its first unit a key).
        let gap = if super::profile() == Profile::Immersive && super::KEY.take() { GAP * 2 } else { gap };
        let recovery = if super::profile() == Profile::Immersive { super::take_recovery() } else { 0 };
        let Some(mut job) = job_for(super::profile(), size, pixels, record, gap) else {
            if recovery != 0 {
                super::request_recovery(recovery == super::RECOVERY_KEY);
            }
            return;
        };
        job.recovery = recovery;
        INBOX.put(job);
    }

    /// The encoder's job for a frame of `size` read as `pixels` under
    /// `profile`; none when the frame is of no use to that profile.
    fn job_for(profile: Profile, size: (u32, u32), pixels: super::Pixels, record: RenderRecord, gap: Duration) -> Option<Job> {
        use super::Pixels;
        let (width, height) = (size.0 as usize, size.1 as usize);
        let nv12_bytes = gfx::nv12::nv12_len((size.0 & !1, size.1 & !1));
        let depth = super::rgba_depth();
        Some(match (profile, pixels) {
            // The renderer's NV12, whole.
            (Profile::Immersive, Pixels::Nv12(mut nv12)) => {
                nv12.truncate(nv12_bytes);
                Job { size: (size.0 & !1, size.1 & !1), profile: Profile::Immersive, record, pixels: nv12, ten_bit: false, landed: None, gap, recovery: 0 }
            }
            // The renderer's P010, whole.
            (Profile::Immersive, Pixels::P010(mut p010)) => {
                p010.truncate(nv12_bytes * 2);
                Job { size: (size.0 & !1, size.1 & !1), profile: Profile::Immersive, record, pixels: p010, ten_bit: true, landed: None, gap, recovery: 0 }
            }
            // The readback's own write into the session's pool buffer.
            (Profile::Immersive, Pixels::Landed(landed)) => {
                Job { size: (size.0 & !1, size.1 & !1), profile: Profile::Immersive, record, pixels: Vec::new(), ten_bit: landed.ten_bit(), landed: Some(landed), gap, recovery: 0 }
            }
            // An RGBA frame under the immersive profile (`vr.capture`'s
            // readback, `head.testcard`, a size the compute pass cannot
            // take): converted here by the reference, which the pass is
            // tested against, so the sidecar's input stays NV12.
            (Profile::Immersive, Pixels::Rgba(rgba)) => Job {
                size: (size.0 & !1, size.1 & !1),
                profile: Profile::Immersive,
                record,
                pixels: gfx::nv12::reference_at(size, &rgba, depth),
                ten_bit: depth == gfx::nv12::Depth::Ten,
                landed: None,
                gap,
                recovery: 0,
            },
            (Profile::Preview, Pixels::Rgba(rgba)) => Job {
                size: ((size.0 / 2) & !1, (size.1 / 2) & !1),
                profile: Profile::Preview,
                record,
                pixels: halved(width, height, &rgba),
                ten_bit: false,
                landed: None,
                gap,
                recovery: 0,
            },
            // NV12 for a preview the profile changed to after the read
            // was asked: the next frame is asked in RGBA.
            (Profile::Preview, Pixels::Nv12(_) | Pixels::P010(_) | Pixels::Landed(_)) => return None,
        })
    }

    /// `rgba`'s rows halved in both directions, each kept pixel the
    /// top-left of its square. Odd edges are dropped, both the last
    /// input row and, rounding the half down to the even size the
    /// encoder's 4:2:0 needs, the last output one.
    fn halved(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
        let out_w = width / 2;
        let out_h = (height / 2) & !1;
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
    /// ([`packet_pipe`]); a sidecar that dies sets [`super::BROKEN`],
    /// the stream's end.
    fn run() {
        let mut sidecar = None;
        #[cfg(target_os = "macos")]
        let mut direct: Option<super::vt::Session> = None;
        loop {
            let Some(Job { size, profile, record, pixels, ten_bit, landed, gap, recovery }) = INBOX.take() else {
                // Nobody is watching: no process, no session, no pool.
                stop_sidecar(&mut sidecar);
                #[cfg(target_os = "macos")]
                {
                    direct = None;
                }
                PENDING.lock().unwrap_or_else(|e| e.into_inner()).clear();
                continue;
            };
            #[cfg(not(target_os = "macos"))]
            let _ = landed;
            let settings = *IMMERSIVE_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(target_os = "macos")]
            {
                if profile != Profile::Immersive {
                    direct = None;
                } else if !DIRECT_OFF.load(Ordering::Relaxed) {
                    match feed_direct(&mut direct, size, settings, gap, recovery, &pixels, ten_bit, landed, record) {
                        Ok(()) => {
                            // The session has the stream: a sidecar left
                            // from a preview or an earlier fallback is an
                            // idle ffmpeg for the rest of the process.
                            stop_sidecar(&mut sidecar);
                            continue;
                        }
                        Err(why) => {
                            // The one named fallback: the sidecar takes this
                            // frame and every one after it.
                            eprintln!("head eyes: direct VideoToolbox unavailable ({why}); falling back to the ffmpeg sidecar");
                            DIRECT_OFF.store(true, Ordering::Relaxed);
                            direct = None;
                            PENDING.lock().unwrap_or_else(|e| e.into_inner()).clear();
                        }
                    }
                }
            }
            // P010 rows are for the in-process Main10 session; the sidecar
            // takes NV12, and the next frame is read as that.
            if ten_bit {
                continue;
            }
            // A picture the readback wrote into a pool buffer has no rows
            // for the sidecar: the frame is lost with the session.
            if pixels.is_empty() {
                continue;
            }
            // A new size or profile, or (immersive) a feed that went
            // quiet for [`GAP`], ends the sidecar: the next one's first
            // unit is an IDR. The gap is the render thread's, not the
            // time since the last write: a fresh sidecar's first write
            // blocks while the encoder starts, and timing that respawned
            // the sidecar every frame, so nothing was ever encoded.
            let stale = |live: &Sidecar| {
                live.size != size
                    || live.profile != profile
                    || (profile == Profile::Immersive && (gap > GAP || recovery != 0 || live.settings != settings))
            };
            if sidecar.as_ref().is_none_or(stale) {
                stop_sidecar(&mut sidecar);
                match spawn(size, profile, settings) {
                    Some(live) => sidecar = Some(live),
                    None => {
                        BROKEN.store(true, Ordering::Relaxed);
                        eprintln!("head eyes: no ffmpeg to encode {}x{}", size.0, size.1);
                        return;
                    }
                }
            }
            let live = sidecar.as_mut().expect("just made");
            if profile == Profile::Immersive {
                keep_pending(record);
            }
            if live.stdin.write_all(&pixels).is_err() || live.stdin.flush().is_err() {
                eprintln!("head eyes: the encoder went away mid-stream");
                BROKEN.store(true, Ordering::Relaxed);
                let _ = live.child.kill();
                let _ = live.child.wait();
                return;
            }
        }
    }

    /// Set when the in-process VideoToolbox session failed: the immersive
    /// stream then runs through the sidecar for the rest of the process.
    #[cfg(target_os = "macos")]
    static DIRECT_OFF: AtomicBool = AtomicBool::new(false);

    /// The in-process session is not the encoder (it failed, so the ffmpeg
    /// sidecar is): the stream is NV12 ([`super::wants_ten_bit`]).
    #[cfg(target_os = "macos")]
    pub fn direct_off() -> bool {
        DIRECT_OFF.load(Ordering::Relaxed)
    }

    /// One immersive frame through the in-process session, made (or
    /// remade, for a new size or bitrate) as needed. A feed that went
    /// quiet for [`GAP`] gets a key picture, as a fresh sidecar's first
    /// unit was. The session's units are stamped with the records of the
    /// frames fed, in order (no reordering), as the sidecar's were.
    #[cfg(target_os = "macos")]
    #[allow(clippy::too_many_arguments)]
    fn feed_direct(
        direct: &mut Option<super::vt::Session>,
        size: (u32, u32),
        settings: ImmersiveSettings,
        gap: Duration,
        recovery: u8,
        pixels: &[u8],
        ten_bit: bool,
        landed: Option<super::Landed>,
        record: RenderRecord,
    ) -> Result<(), String> {
        // A picture already in a pool buffer is for the session it was
        // borrowed from: one since replaced (a new size) loses the frame
        // and keeps its successor.
        if let Some(landed) = landed {
            let fits = direct
                .as_ref()
                .is_some_and(|live| live.ten_bit == ten_bit && landed_fits((live.size, live.mbps, live.epoch), (size, settings.mbps, settings.epoch)));
            if !fits {
                // A new client or rate bumped the epoch (or the session is
                // gone) while the readback went on writing into the old
                // session's pool: the old session is dropped, which takes
                // its pool back, so the next frame is read into a plain
                // buffer and builds the session for this epoch, a key
                // picture first. Keeping the stale session, as this once
                // did, dropped every landed frame for the rest of the
                // stream.
                *direct = None;
                super::unlend();
                super::DROPPED_LANDED.fetch_add(1, Ordering::Relaxed);
                return Ok(());
            }
            let live = direct.as_mut().expect("fits");
            let force_key = prepare(live, settings, gap > GAP, recovery, record.frame_id)?;
            keep_pending(record);
            super::latency::submitted(record.frame_id);
            return live.encode_picture(landed.0, force_key);
        }
        let mut force_key = gap > GAP;
        let mut recovery = recovery;
        let stale = direct
            .as_ref()
            .is_some_and(|live| live.size != size || live.epoch != settings.epoch || live.ten_bit != ten_bit);
        if stale {
            *direct = None;
        }
        if direct.is_none() {
            let epoch = settings.epoch;
            PENDING.lock().unwrap_or_else(|e| e.into_inner()).clear();
            // Its units carry this epoch, so a later epoch (a new client)
            // gets a session of its own, whose first picture is a key.
            let made = super::vt::Session::new(
                size,
                settings.mbps,
                ten_bit,
                Box::new(move |unit, ltr_token| {
                    let record = PENDING.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                    let Some(unit) = unit else {
                        super::DROPPED_PENDING.fetch_add(1, Ordering::Relaxed);
                        return;
                    };
                    let meta = super::UnitMeta { record, ltr_token: ltr_token.map_or(0, |t| t as u64) };
                    super::push_unit(unit, Codec::Hevc, epoch, meta);
                }),
            );
            let mut made = match made {
                Ok(made) => made,
                Err(why) if ten_bit => {
                    // The one named fallback for Main10: this Mac's
                    // VideoToolbox refused it, so the stream is eight-bit
                    // from the next frame (the rows of this one are P010,
                    // which an eight-bit session cannot take).
                    eprintln!("head eyes: VideoToolbox refused HEVC Main10 ({why}); streaming 8-bit Main");
                    super::TEN_REFUSED.store(true, Ordering::Relaxed);
                    super::unlend();
                    return Ok(());
                }
                Err(why) => return Err(why),
            };
            made.epoch = epoch;
            super::LTR_ON.store(made.ltr, Ordering::Relaxed);
            static LTR_SAID: AtomicBool = AtomicBool::new(false);
            if !LTR_SAID.swap(true, Ordering::Relaxed) {
                if made.ltr {
                    eprintln!("head eyes: long-term references on: a lost frame is recovered by a refresh P frame");
                } else {
                    eprintln!("head eyes: VideoToolbox refused EnableLTR: a lost frame is recovered by a key picture");
                }
            }
            // A fresh session's tokens start over.
            super::LTR_ACKS.lock().unwrap_or_else(|e| e.into_inner()).clear();
            *direct = Some(made);
            // Its first picture is a key: nothing left to recover.
            force_key = false;
            recovery = 0;
        }
        let live = direct.as_mut().expect("just made");
        if let Ok(lender) = live.lend() {
            super::lend(lender);
        }
        let force_key = prepare(live, settings, force_key, recovery, record.frame_id)?;
        keep_pending(record);
        super::latency::submitted(record.frame_id);
        live.encode(pixels, force_key)
    }

    /// Readies the live session for one frame: the rate in force (set in
    /// place), the LTR tokens the headset decoded, and the recovery asked
    /// for. Whether the frame is to be a key.
    #[cfg(target_os = "macos")]
    fn prepare(
        live: &mut super::vt::Session,
        settings: ImmersiveSettings,
        force_key: bool,
        recovery: u8,
        frame_id: u64,
    ) -> Result<bool, String> {
        if live.mbps != settings.mbps {
            live.set_rate(settings.mbps)?;
        }
        live.acknowledge(std::mem::take(&mut *super::LTR_ACKS.lock().unwrap_or_else(|e| e.into_inner())));
        let key = force_key || recovery == super::RECOVERY_KEY || (recovery == super::RECOVERY_REFRESH && !live.ltr);
        if !key && (recovery == super::RECOVERY_REFRESH || live.refresh_pending()) {
            live.request_refresh();
            let mut ids = super::REFRESH_IDS.lock().unwrap_or_else(|e| e.into_inner());
            if ids.len() >= 8 {
                ids.pop_front();
            }
            ids.push_back(frame_id);
        }
        Ok(key)
    }

    /// Whether a picture written into a live session's pool is for the
    /// session wanted: its size and epoch the same (a new rate is set on
    /// the live session, [`prepare`]).
    #[cfg(any(target_os = "macos", test))]
    pub fn landed_fits(live: ((u32, u32), u32, u64), want: ((u32, u32), u32, u64)) -> bool {
        live.0 == want.0 && live.2 == want.2
    }

    /// The browser preview uses an elementary H.264 stream and splits it
    /// at the encoder's delimiters.
    fn read_preview(mut stdout: impl Read, encoder_epoch: u64) -> io::Result<()> {
        let mut held = Vec::new();
        let mut chunk = [0u8; 64 * 1024];
        loop {
            let read = stdout.read(&mut chunk)?;
            if read == 0 {
                return Ok(());
            }
            held.extend_from_slice(&chunk[..read]);
            let (units, rest) = split_units(&held, Codec::H264);
            held = rest.to_vec();
            for unit in units {
                push_as(unit, Codec::H264, encoder_epoch);
            }
        }
    }

    /// [`super::selftest`]: three grey frames through the sidecar and
    /// what came back, on the encoder thread.
    pub fn selftest() -> String {
        let size = (320u32, 240u32);
        let rgba = vec![128u8; size.0 as usize * size.1 as usize * 4];
        for _ in 0..3 {
            encode(size, crate::head_eyes::Pixels::Rgba(rgba.clone()), Default::default());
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

    #[cfg(test)]
    mod tests {
        use super::*;

        fn arg_after<'a>(args: &'a [String], flag: &str) -> &'a str {
            let at = args.iter().position(|a| a == flag).expect(flag);
            &args[at + 1]
        }

        #[test]
        fn the_immersive_sidecar_queues_one_input_frame_so_the_newest_wins_in_the_inbox() {
            let args = immersive_args((4128, 2304), crate::head_eyes::DEFAULT_IMMERSIVE_MBPS);
            let queue = args.iter().position(|a| a == "-thread_queue_size").expect("queue size");
            let input = args.iter().position(|a| a == "-i").expect("input");
            assert!(queue < input, "an input option goes before -i: {args:?}");
            assert_eq!(args[queue + 1], THREAD_QUEUE_SIZE);
            assert_eq!(THREAD_QUEUE_SIZE, "1", "the demuxer must not hold stale frames");
        }

        #[test]
        fn the_immersive_stream_says_its_colour_in_the_vui_and_takes_nv12_as_it_is() {
            let args = immersive_args((4096, 2304), crate::head_eyes::DEFAULT_IMMERSIVE_MBPS);
            // The renderer's pass converts (BT.709, limited range, the
            // tags below): the sidecar takes NV12 and runs no filter.
            assert_eq!(arg_after(&args, "-pix_fmt"), "nv12", "1.5 bytes a pixel down the pipe");
            assert!(!args.contains(&"-vf".to_owned()), "no scale filter: {args:?}");
            assert!(!args.iter().any(|a| a.contains("scale=")), "{args:?}");
            assert_eq!(arg_after(&args, "-colorspace"), "bt709");
            assert_eq!(arg_after(&args, "-color_primaries"), "bt709");
            assert_eq!(arg_after(&args, "-color_trc"), "iec61966-2-1");
            assert_eq!(arg_after(&args, "-color_range"), "tv");
            // The VUI the decoder reads: set explicitly, whatever the
            // encoder wrote.
            let bsf = arg_after(&args, "-bsf:v");
            for part in [
                "aud=insert",
                "video_full_range_flag=0",
                "colour_primaries=1",
                "transfer_characteristics=13",
                "matrix_coefficients=1",
            ] {
                assert!(bsf.contains(part), "{bsf} lacks {part}");
            }
            assert_eq!(arg_after(&args, "-c:v"), "hevc_videotoolbox");
            assert_eq!(arg_after(&args, "-profile:v"), "main");
            assert_eq!(arg_after(&args, "-f"), "rawvideo", "the first -f is the input's");
            assert_eq!(args[args.len() - 3..], ["-f", "tee", packet_pipe::TEE_OUTPUT]);
            assert!(bsf.starts_with("hevc_mp4toannexb,hevc_metadata="), "{bsf}");
            assert_eq!(arg_after(&args, "-realtime"), "0");
            assert_eq!(arg_after(&args, "-prio_speed"), "1");
            assert_eq!(arg_after(&args, "-bf"), "0");
            assert_eq!(arg_after(&args, "-max_ref_frames"), "1");
            assert_eq!(arg_after(&args, "-g"), "72");
            assert_eq!(arg_after(&args, "-flags"), "+low_delay");
            assert_eq!(arg_after(&args, "-b:v"), "150M");
            assert_eq!([crate::head_eyes::default_mbps_at(50), crate::head_eyes::default_mbps_at(100), crate::head_eyes::default_mbps_at(125)], [40, 96, 150]);
            let adaptive = immersive_args((4096, 2304), 45);
            assert_eq!(arg_after(&adaptive, "-b:v"), "45M");
            assert!(!args.contains(&"-level".to_owned()), "VideoToolbox picks the HEVC level");
            assert_eq!(arg_after(&args, "-s"), "4096x2304");
        }

        #[test]
        fn an_immersive_frame_reaches_the_sidecar_as_nv12_whichever_way_it_was_read() {
            let size = (8u32, 4u32);
            let rgba: Vec<u8> = (0..size.0 * size.1).flat_map(|i| [i as u8 * 7, 200, 255 - i as u8, 255]).collect();
            let want = gfx::nv12::reference(size, &rgba);
            assert_eq!(want.len(), size.0 as usize * size.1 as usize * 3 / 2);
            let job = |profile, pixels| job_for(profile, size, pixels, Default::default(), Duration::ZERO);
            // The renderer's NV12 goes through untouched.
            let from_gpu = job(Profile::Immersive, crate::head_eyes::Pixels::Nv12(want.clone())).expect("a job");
            assert_eq!((from_gpu.size, from_gpu.pixels.as_slice()), (size, want.as_slice()));
            // An RGBA read (vr.capture, the test card) is converted by the reference.
            let from_rgba = job(Profile::Immersive, crate::head_eyes::Pixels::Rgba(rgba.clone())).expect("a job");
            assert_eq!(from_rgba.pixels, want);
            // The preview stays RGBA, halved; NV12 is no use to it.
            let preview = job(Profile::Preview, crate::head_eyes::Pixels::Rgba(rgba)).expect("a job");
            assert_eq!((preview.size, preview.pixels.len()), ((4, 2), 4 * 2 * 4));
            assert!(job(Profile::Preview, crate::head_eyes::Pixels::Nv12(want)).is_none());
        }

        #[test]
        fn a_p010_frame_is_a_ten_bit_job_and_never_goes_to_the_preview() {
            let size = (8u32, 4u32);
            let rgba: Vec<u8> = (0..size.0 * size.1).flat_map(|i| [i as u8 * 7, 200, 255 - i as u8, 255]).collect();
            let ten = gfx::nv12::reference_at(size, &rgba, gfx::nv12::Depth::Ten);
            assert_eq!(ten.len(), gfx::nv12::frame_len(size, gfx::nv12::Depth::Ten));
            let job = |profile, pixels| job_for(profile, size, pixels, Default::default(), Duration::ZERO);
            let from_gpu = job(Profile::Immersive, crate::head_eyes::Pixels::P010(ten.clone())).expect("a job");
            assert!(from_gpu.ten_bit, "the session is remade at ten bits for it");
            assert_eq!((from_gpu.size, from_gpu.pixels.as_slice()), (size, ten.as_slice()));
            let eight = job(Profile::Immersive, crate::head_eyes::Pixels::Nv12(gfx::nv12::reference(size, &rgba))).expect("a job");
            assert!(!eight.ten_bit);
            assert!(job(Profile::Preview, crate::head_eyes::Pixels::P010(ten)).is_none());
        }

        #[test]
        fn the_inbox_hands_the_encoder_the_newest_frame() {
            let job = |n: u32| Job {
                size: (n, n),
                profile: Profile::Immersive,
                record: Default::default(),
                pixels: Vec::new(),
                ten_bit: false,
                landed: None,
                gap: Duration::ZERO,
                recovery: 0,
            };
            // A replaced frame's recovery request carries to its successor.
            INBOX.put(Job { recovery: super::super::RECOVERY_REFRESH, gap: GAP * 2, ..job(2) });
            INBOX.put(job(4));
            INBOX.put(job(6));
            let taken = INBOX.take().expect("a frame waits");
            assert!(taken.gap > GAP, "preserve the key after a pause");
            assert_eq!(taken.size, (6, 6), "the older frames were replaced");
            assert_eq!(taken.recovery, super::super::RECOVERY_REFRESH, "the recovery was not lost with its frame");
            assert_eq!(super::super::REPLACED.load(Ordering::Relaxed), 2);
        }

        #[test]
        fn a_replaced_client_gets_a_session_for_its_epoch_and_a_key_at_once() {
            // The old client's session: epoch 7. A new client joins and
            // the encoder restarts: the epoch moves, so a picture written
            // into the old session's pool does not fit it, and the next
            // frame is a key.
            let old = ((4128, 2208), 100, 7);
            assert!(landed_fits(old, old));
            super::super::KEY.take();
            super::super::attach();
            let epoch = super::super::restart_immersive(100);
            assert!(!landed_fits(old, ((4128, 2208), 100, epoch)), "the stale session is replaced, not kept");
            assert!(super::super::key_pending(), "the new client's first frame is a key");
            super::super::KEY.take();
            super::super::detach();
        }

        #[test]
        fn feeding_a_thousand_frames_with_no_session_keeps_memory_bounded() {
            // Nothing drains the inbox, the pending records or the ring:
            // each holds to its cap and counts what it dropped.
            let replaced = super::super::REPLACED.load(Ordering::Relaxed);
            let dropped_pending = super::super::DROPPED_PENDING.load(Ordering::Relaxed);
            let _ = crate::head_eyes::drain(Duration::ZERO);
            for n in 0..1000u64 {
                INBOX.put(Job {
                    size: (2, 2),
                    profile: Profile::Immersive,
                    record: Default::default(),
                    pixels: vec![0; 6],
                    ten_bit: false,
                    landed: None,
                    gap: Duration::ZERO,
                    recovery: 0,
                });
                keep_pending(Default::default());
                super::super::push_as(vec![0, 0, 0, 1, 0x40, n as u8], Codec::Hevc, 1);
            }
            assert!(super::super::INBOX_BYTES.load(Ordering::Relaxed) <= 6, "one frame waits");
            assert!(super::super::REPLACED.load(Ordering::Relaxed) >= replaced, "the inbox replaced the older frames");
            assert!(live().pending <= PENDING_CAP);
            assert!(super::super::DROPPED_PENDING.load(Ordering::Relaxed) > dropped_pending, "the pending records dropped their oldest");
            let sizes = crate::head_eyes::sizes();
            assert!(sizes.ring_bytes <= sizes.ring_cap_bytes && sizes.ring_units <= 1000);
            let _ = INBOX.take();
        }

    }

}

/// The encoder's absence: [`frame`] stops at its [`wants`] gate, and
/// the route answers 501 ([`available`]).
#[cfg(not(feature = "head-eyes"))]
mod encoder {
    pub fn available() -> bool {
        false
    }

    pub fn reap() {}

    pub fn encode(
        _size: (u32, u32),
        _pixels: super::Pixels,
        _record: crate::render_record::RenderRecord,
    ) {
    }

    pub fn selftest() -> String {
        "no encoder in this build".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::head_pose_server::{chunk, chunk_end};

    fn push_h264(bytes: Vec<u8>) {
        push_as(bytes, Codec::H264, 0);
    }

    #[test]
    fn a_queue_the_encoder_feeds_stays_at_its_cap_over_many_frames() {
        // A record per frame fed, a pop only for the units that come out:
        // one frame in four never comes out (a dropped sample, a failed
        // encode), for ten thousand frames and a hundred reconnects.
        let mut queue = VecDeque::new();
        let mut dropped = 0;
        for reconnect in 0..100 {
            queue.clear();
            for frame in 0..100u64 {
                dropped += push_capped(&mut queue, frame + reconnect, 8);
                if frame % 4 != 0 {
                    queue.pop_front();
                }
                assert!(queue.len() <= 8, "{} records after frame {frame}", queue.len());
            }
        }
        assert!(dropped > 0, "the cap was reached and the oldest went first");
        // The newest is always kept, and the oldest goes.
        let mut queue: VecDeque<u32> = (0..4).collect();
        assert_eq!(push_capped(&mut queue, 9, 4), 1);
        assert_eq!(queue, [1, 2, 3, 9]);
        assert_eq!(push_capped(&mut queue, 10, 0), 4, "a zero cap keeps the one");
        assert_eq!(queue, [10]);
    }

    #[test]
    fn the_latency_samples_between_two_lines_are_bounded() {
        let mut done = Vec::new();
        for n in 0..10_000 {
            latency::keep_done_for_test(&mut done, n as f32, 512);
        }
        assert_eq!(done.len(), 512);
        assert_eq!(done[0][0], Some(9_488.0), "the oldest went first");
    }

    #[test]
    fn a_new_client_or_epoch_makes_the_next_frame_a_key_once() {
        let key = KeyRequest::new();
        assert!(!key.pending() && !key.take(), "no request, no key");
        key.request();
        key.request();
        assert!(key.pending());
        assert!(key.take(), "the next frame is the key");
        assert!(!key.pending() && !key.take(), "and only that one");
        // The process-wide request is raised by a client joining and by
        // an encoder restart.
        KEY.take();
        attach();
        assert!(key_pending());
        KEY.take();
        restart_immersive(DEFAULT_IMMERSIVE_MBPS);
        assert!(key_pending());
        KEY.take();
        detach();
    }

    #[test]
    fn the_immersive_stream_is_hevc_and_the_preview_h264() {
        assert_eq!(codec_of(Profile::Immersive), Codec::Hevc);
        assert_eq!(codec_of(Profile::Preview), Codec::H264);
    }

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
        let (units, rest) = split_units(&stream, Codec::H264);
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
        let (units, rest) = split_units(&stream, Codec::H264);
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
        let (units, rest) = split_units(&stream, Codec::H264);
        assert_eq!(units.len(), 1, "{units:?}");
        assert_eq!(units[0].len(), 24, "{units:?}");
        assert_eq!(rest, &[0, 0, 0, 1, 9, 0xf0][..]);
    }

    #[test]
    fn an_hevc_key_unit_keeps_its_parameter_sets_and_the_units_split_at_the_aud() {
        use crate::render_record::tests::unit;
        // Three units as the HEVC sidecar writes them: a key (AUD, VPS, SPS,
        // PPS, IDR) and two deltas, then the next frame's AUD.
        let stream = [
            unit(Codec::Hevc, true),
            unit(Codec::Hevc, false),
            unit(Codec::Hevc, false),
            vec![0, 0, 0, 1, 0x46, 1],
        ]
        .concat();
        let (units, rest) = split_units(&stream, Codec::Hevc);
        assert_eq!(units.len(), 3, "{units:?}");
        assert_eq!(units[0], unit(Codec::Hevc, true), "the sets stay with their IDR");
        assert_eq!(units[1], unit(Codec::Hevc, false));
        assert_eq!(rest, &[0, 0, 0, 1, 0x46, 1][..]);
        // Keys and slices by the HEVC types: an IDR (19) and the VPS (32)
        // are keys, a trail slice (1) is a picture and not a key.
        assert!(carries_key(&unit(Codec::Hevc, true), Codec::Hevc));
        assert!(!carries_key(&unit(Codec::Hevc, false), Codec::Hevc));
        assert!(has_slice(&unit(Codec::Hevc, false), Codec::Hevc));
        assert!(!has_slice(&[0, 0, 0, 1, 0x46, 1, 0, 0, 0, 1, 0x4e, 1, 5, 1], Codec::Hevc), "AUD and SEI alone");
        assert!(!has_slice(&[0, 0, 0, 1, 0x40, 1, 0, 0, 0, 1, 0x42, 1, 0, 0, 0, 1, 0x44, 1], Codec::Hevc), "sets alone");
        // A stamped unit keeps its record and stays a key.
        let record = crate::render_record::RenderRecord { frame_id: 21, ..Default::default() };
        let mut pending = VecDeque::from([record]);
        let stamped = stamp(vec![unit(Codec::Hevc, true)], &mut pending, Codec::Hevc);
        assert_eq!(crate::render_record::parse_sei(&stamped[0], Codec::Hevc).map(|r| r.frame_id), Some(21));
        assert!(carries_key(&stamped[0], Codec::Hevc));
    }

    #[test]
    fn an_immersive_entry_keeps_video_clean_and_stamps_only_the_elementary_stream() {
        use crate::render_record::{RenderRecord, tests::unit};
        let _ = drain(Duration::ZERO);
        let record = RenderRecord { frame_id: 75, hud: true, ..Default::default() };
        let mut rows = vec![0; hud_tiles::WIDTH * hud_tiles::HEIGHT * 4];
        rows[3] = 255;
        HUD.lock().unwrap().keep(record.frame_id, rows);
        REFRESH_IDS.lock().unwrap().extend([74, 75]); // 74 was dropped, 75 retries
        let bytes = unit(Codec::Hevc, false);
        push_unit(bytes.clone(), Codec::Hevc, 8, UnitMeta { record: Some(record), ltr_token: 22 });
        let entry = take_next(Duration::ZERO).unwrap();
        assert!(entry.refresh && !entry.key_picture);
        assert_eq!(entry.bytes, bytes);
        assert_eq!(entry.frame_id, 75);
        assert!(hud_tiles::parse(entry.hud.as_deref().unwrap()).unwrap().0);
        let (video, decoded, hud) = crate::eye_wire::take_apart(&entry.elementary(), Codec::Hevc);
        assert_eq!(video, bytes);
        assert_eq!(decoded.unwrap().frame_id, 75);
        assert_eq!(hud, entry.hud);
    }

    #[test]
    fn an_incomplete_tail_is_held_not_split() {
        let stream = [0, 0, 0, 1, 9, 0xf0, 0, 0, 1, 5, 1];
        let (units, rest) = split_units(&stream, Codec::H264);
        assert!(units.is_empty());
        assert_eq!(rest, &stream[..]);
    }

    #[test]
    fn the_newest_key_entry_pins_and_survives_eviction() {
        let _ = drain(Duration::ZERO);
        // A delta frame (a non-IDR slice, type 1), then a key one (an
        // IDR, type 5): the pin takes the key, only the key.
        push_h264(vec![0, 0, 0, 1, 1, 0]);
        assert!(last_key().is_none(), "no key yet");
        push_h264(vec![0, 0, 0, 1, 5, 0]);
        assert_eq!(
            last_key().expect("pinned").bytes,
            vec![0, 0, 0, 1, 5, 0],
            "the newest key entry"
        );
        // A newer delta does not replace it; eviction does not drop it.
        push_h264(vec![1u8; CAP]);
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
        push_h264(vec![0u8; 100]);
        let first_seq = SEQ.load(Ordering::Relaxed) - 1;
        push_h264(vec![1u8; CAP]);
        let second_seq = SEQ.load(Ordering::Relaxed) - 1;
        assert_eq!(second_seq, first_seq + 1, "seqs count pushes");
        // The 8 MiB entry pushed the ring past its cap: the first
        // entry is gone.
        let taken = drain(Duration::ZERO);
        assert_eq!(taken.len(), 1, "only the new entry survives");
        assert_eq!(taken[0].seq, second_seq);
        assert_eq!(taken[0].bytes.len(), CAP);
        // One more entry evicts the 8 MiB one in turn.
        push_h264(vec![2u8; 1]);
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
        let (units, rest) = split_units(&stream, Codec::H264);
        assert_eq!(units.len(), 3);
        assert_eq!(rest, &[0, 0, 0, 1, 9, 0xf0][..]);
        let mut pending: VecDeque<RenderRecord> = (10..14)
            .map(|frame_id| RenderRecord { frame_id, ..Default::default() })
            .collect();
        let stamped = stamp(units, &mut pending, Codec::H264);
        let ids: Vec<u64> = stamped.iter().map(|u| parse_sei(u, Codec::H264).expect("stamped").frame_id).collect();
        assert_eq!(ids, [10, 11, 12], "every unit, the key one first, carries its record");
        assert_eq!(pending.len(), 1, "the fourth frame's record waits for its unit");
        assert!(carries_key(&stamped[0], Codec::H264), "the stamped key unit is still a key");
        // With no record left a unit goes out as it is.
        let bare = stamp(vec![vec![0, 0, 0, 1, 9, 0xf0]], &mut VecDeque::new(), Codec::H264);
        assert_eq!(bare, vec![vec![0, 0, 0, 1, 9, 0xf0]]);
    }

    #[test]
    fn a_layered_frames_unit_carries_its_hud_tiles_and_the_stream_keeps_them_whole() {
        use crate::render_record::{RenderRecord, parse_sei};
        let key = vec![0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 7, 0x64, 0, 0, 1, 5, 2];
        let delta = vec![0, 0, 0, 1, 9, 0xf0, 0, 0, 1, 1, 3];
        let units = vec![key.clone(), delta.clone(), delta.clone(), delta.clone(), delta];
        let mut rows = vec![0u8; hud_tiles::WIDTH * hud_tiles::HEIGHT * 4];
        rows[(100 * hud_tiles::WIDTH + 100) * 4..][..4].copy_from_slice(&[10, 20, 30, 255]);
        let mut hud = HudStream::default();
        let mut pending = VecDeque::new();
        // Frames 1, 2, 4 and 5 have the layer; 3 has none.
        for (frame_id, layered) in [(1, true), (2, true), (3, false), (4, true), (5, true)] {
            pending.push_back(RenderRecord { frame_id, hud: layered, ..Default::default() });
            if layered {
                let mut frame = rows.clone();
                if frame_id == 5 {
                    frame[(500 * hud_tiles::WIDTH + 900) * 4 + 3] = 255;
                }
                hud.keep(frame_id, frame);
            }
        }
        let stamped = stamp_with(units, &mut pending, &mut hud, Codec::H264);
        let flags: Vec<bool> = stamped.iter().map(|u| parse_sei(u, Codec::H264).unwrap().hud).collect();
        assert_eq!(flags, [true, true, false, true, true]);
        let sent: Vec<Option<(bool, Vec<(u16, u16)>)>> = stamped
            .iter()
            .map(|u| {
                let payload = hud_tiles::parse_sei(u, Codec::H264)?;
                let (full, tiles) = hud_tiles::parse(&payload)?;
                Some((full, tiles.iter().map(|&(x, y, _)| (x, y)).collect()))
            })
            .collect();
        assert_eq!(sent[0], Some((true, vec![(64, 64)])), "the key unit is whole");
        assert_eq!(sent[1], None, "nothing changed");
        assert_eq!(sent[2], None, "no layer, no HUD SEI");
        assert_eq!(sent[3], Some((true, vec![(64, 64)])), "whole again after a frame without");
        assert_eq!(sent[4], Some((false, vec![(896, 448)])), "only the tile that changed");
        assert!(hud_tiles::is_key(&stamped[0], Codec::H264) && !hud_tiles::is_key(&stamped[1], Codec::H264));
        // A record that says HUD with no frame held (it was replaced) sends none.
        let mut lost = VecDeque::from([RenderRecord { frame_id: 9, hud: true, ..Default::default() }]);
        let out = stamp_with(vec![key], &mut lost, &mut HudStream::default(), Codec::H264);
        assert_eq!(hud_tiles::parse_sei(&out[0], Codec::H264), None);
    }

    #[test]
    fn a_slice_marks_a_unit_with_its_picture_in() {
        // A delimiter and SEI alone: the frame has not arrived.
        assert!(!has_slice(&[0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 6, 5, 1], Codec::H264));
        // A delta slice behind a short start code, as VideoToolbox writes.
        assert!(has_slice(&[0, 0, 0, 1, 9, 0xf0, 0, 0, 1, 1, 7, 7], Codec::H264));
        // A key unit: parameter sets then the IDR slice.
        assert!(has_slice(&[0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 7, 0x64, 0, 0, 0, 1, 8, 0xee, 0, 0, 1, 5, 2], Codec::H264));
        // Parameter sets alone are not a picture.
        assert!(!has_slice(&[0, 0, 0, 1, 7, 0x64, 0, 0, 0, 1, 8, 0xee], Codec::H264));
    }

    #[test]
    fn a_ring_behind_by_more_than_the_backlog_jumps_to_its_newest_key() {
        let _ = drain(Duration::ZERO);
        let key = || vec![0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 5, 1];
        let delta = |n: u8| vec![0, 0, 0, 1, 9, 0xf0, 0, 0, 1, 1, n];
        push_h264(key());
        for n in 0..BACKLOG as u8 {
            push_h264(delta(n));
        }
        // Past the backlog with no newer key: everything is kept, since
        // dropping a delta frame breaks the picture until the next key.
        assert_eq!(drain(Duration::ZERO).len(), BACKLOG + 1, "no newer key: all kept");
        push_h264(key());
        for n in 0..BACKLOG as u8 {
            push_h264(delta(n));
        }
        let mut newer = key();
        newer.push(2);
        push_h264(newer.clone());
        push_h264(delta(9));
        let kept = drain(Duration::ZERO);
        assert_eq!(kept.len(), 2, "the newest key and what follows it");
        assert_eq!(kept[0].bytes, newer);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn a_stream_record_uses_the_draws_local_space_and_asymmetric_fovs() {
        let local = native_render::immersive::ImmersivePose {
            epoch: 7,
            id: 6,
            time: 5,
            head: ([0.0, 0.0, 0.0, 1.0], [1.0, 2.0, 3.0]),
            eyes: [
                ([0.0, 0.0, 0.0, 1.0], [1.01, 2.0, 3.0], [-0.8, 0.7, 0.6, -0.9]),
                ([0.0, 0.0, 0.0, 1.0], [1.04, 2.0, 3.0], [-0.7, 0.9, 0.4, -0.6]),
            ],
        };
        let record = record_pose(local);
        assert_eq!((record.epoch, record.pose_id, record.time_ns), (7, 6, 5));
        assert_eq!(record.head.pos, [1.0, 2.0, 3.0]);
        assert_eq!((record.eyes[0].left, record.eyes[1].left), (-0.8, -0.7));
        assert_eq!((record.eyes[0].down, record.eyes[1].down), (-0.9, -0.6));
    }

    #[test]
    fn a_frame_that_redrew_a_stale_pose_is_not_measured() {
        let now = Instant::now();
        let old = now - latency::STALE_POSE - std::time::Duration::from_secs(17);
        assert!(latency::pose_is_stale(old, now));
        assert!(!latency::pose_is_stale(now - std::time::Duration::from_millis(40), now));
        let stamps = ReadStamps { submitted: Some(now), gpu_done: Some(now), mapped: Some(now) };
        latency::fed(0x57a1e, 1, Some(old), Some(now), stamps, now);
        assert!(latency::pose_received(0x57a1e).is_none(), "the stale frame took no stage");
        latency::fed(0x57a1f, 2, Some(now), Some(now), stamps, now);
        assert!(latency::pose_received(0x57a1f).is_some());
        latency::sent(0x57a1f);
    }

    #[test]
    fn the_latency_line_counts_from_the_pose_to_the_socket() {
        let frame = 0xfeed;
        let pose_id = 0xbeef;
        let pose_at = Instant::now();
        latency::fed(frame, pose_id, Some(pose_at), Some(pose_at), ReadStamps { submitted: Some(pose_at), gpu_done: Some(pose_at), mapped: Some(pose_at) }, Instant::now());
        latency::encoded(frame);
        latency::sent(frame);
        // A floating frame (no pose) is not measured.
        latency::fed(8, 0, None, None, ReadStamps::default(), Instant::now());
        latency::sent(8);
        let line = latency::line().expect("one frame finished");
        assert!(line.contains("over 1 frames"), "{line}");
        assert!(line.contains("frame 65261 (pose 48879)"), "{line}");
        let snapshot = latency::metrics(Some(1));
        let window = snapshot.windows.iter().find(|window| window.frame_id == frame).unwrap();
        assert_eq!((window.count, window.pose_id), (1, pose_id));
        assert!(window.drawn.p50_ms.unwrap() <= window.gpu_done.p50_ms.unwrap());
        assert!(window.gpu_done.p50_ms.unwrap() <= window.mapped.p50_ms.unwrap());
        assert!(window.mapped.p50_ms.unwrap() <= window.fed.p50_ms.unwrap());
        assert!(window.fed.p50_ms.unwrap() <= window.encoded.p50_ms.unwrap());
        assert!(window.encoded.p50_ms.unwrap() <= window.sent.p50_ms.unwrap());
        assert!(latency::line().is_none(), "the second's frames are taken");
    }


    #[test]
    fn the_eye_rects_are_the_frames_halves() {
        let (record, _, _) = next_record((3840, 1920));
        assert_eq!((record.rects[0].x, record.rects[0].w), (0, 1920));
        assert_eq!((record.rects[1].x, record.rects[1].w, record.rects[1].h), (1920, 1920, 1920));
        assert_eq!(next_record((8, 8)).0.frame_id, record.frame_id + 1);
    }

    /// An inset atlas's record names the warped eyes' rects, the insets'
    /// column and their windows; without a layout the halves stay.
    #[test]
    fn an_inset_layout_names_the_eyes_and_the_insets() {
        let (mut record, _, _) = next_record((3108, 1922));
        let warp = gfx::foveation::Warp::with_inset((3022, 3460), (1678, 1922), (752, 752));
        let fovs = [[-0.35, 0.35, 0.35, -0.35]; 2];
        set_layout(&mut record, Some(warp), Some(fovs));
        assert_eq!((record.rects[1].x, record.rects[1].w, record.rects[1].h), (1678, 1678, 1922));
        let inset = record.inset.expect("insets");
        assert_eq!((inset.rects[0].x, inset.rects[0].y, inset.rects[1].y, inset.rects[1].w), (3356, 0, 752, 752));
        assert_eq!(inset.fovs, fovs);
        assert!(!record.foveation.is_none());
        let (mut plain, _, _) = next_record((3840, 1920));
        set_layout(&mut plain, None, Some(fovs));
        assert_eq!((plain.rects[1].x, plain.inset), (1920, None));
    }

    /// With no in-process session live there is no pool to write into: the
    /// readback keeps its `Vec`.
    #[cfg(feature = "gpu")]
    #[test]
    fn no_session_lends_no_landing() {
        assert!(landing(false).is_none());
    }

    /// The readback's sink writes the mapped NV12 into a pool buffer of
    /// the session and leaves it in the slot to encode; a size it was not
    /// made for or too few bytes are declined (the rows then stay in the
    /// `Vec`). Skips where VideoToolbox makes no session.
    #[cfg(all(feature = "head-eyes", target_os = "macos"))]
    #[test]
    fn a_readback_lands_in_the_sessions_pool_buffer_and_encodes() {
        use gfx::readback::RowSink;
        let size = (256u32, 128u32);
        let Ok(mut session) = vt::Session::new(size, 10, false, Box::new(|_, _| {})) else { return };
        let Ok(lender) = session.lend() else { return };
        let slot = Slot::default();
        let mut sink = Landing { lender, slot: slot.clone(), ten_bit: false, lent: None };
        let nv12 = vec![0x80u8; (size.0 * size.1 * 3 / 2) as usize];
        assert!(!sink.take(&nv12, (128, 128)), "a size the session is not for");
        assert!(!sink.take(&nv12[..10], size), "too few bytes");
        assert!(slot.lock().unwrap().is_none());
        assert!(sink.take(&nv12, size));
        let landed = slot.lock().unwrap().take().expect("the picture is in the slot");
        session.encode_picture(landed.0, true).expect("a pool buffer encodes as it is");
        let other = vt::Session::new((128, 128), 10, false, Box::new(|_, _| {}));
        if let Ok(mut other) = other {
            assert!(sink.take(&nv12, size));
            let landed = slot.lock().unwrap().take().expect("a picture");
            assert!(other.encode_picture(landed.0, true).is_err(), "a picture of another session's size");
        }
    }

    /// The zero-copy route end to end, NV12 (Main) and P010 (Main10): the
    /// sink lends a pool buffer's IOSurface, the GPU's pass writes its
    /// planes at the session's depth, `written` leaves the picture in the
    /// slot and the session encodes it. A size or depth the session is not
    /// for lends nothing, and `unwritten` drops the lent buffer. Skips where
    /// VideoToolbox makes no session of that depth or there is no GPU.
    #[cfg(all(feature = "gpu", target_os = "macos"))]
    #[test]
    fn the_gpu_writes_a_pool_buffer_and_the_session_encodes_it() {
        use gfx::nv12::Depth;
        use gfx::readback::RowSink;
        let size = (256u32, 128u32);
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        for (ten_bit, depth, other) in [(false, Depth::Eight, Depth::Ten), (true, Depth::Ten, Depth::Eight)] {
            let Ok(mut session) = vt::Session::new(size, 10, ten_bit, Box::new(|_, _| {})) else { continue };
            let Ok(lender) = session.lend() else { continue };
            let slot = Slot::default();
            let mut sink = Landing { lender, slot: slot.clone(), ten_bit, lent: None };
            assert!(sink.surface((128, 128), depth).is_none(), "a size the session is not for");
            assert!(sink.surface(size, other).is_none(), "a depth the session is not for");
            sink.surface(size, depth).expect("the pool's buffers are IOSurface NV12 or P010");
            sink.unwritten();
            assert!(!sink.written(), "nothing lent after unwritten");
            let surface = sink.surface(size, depth).expect("lends again");
            let Ok(planes) = (unsafe { gfx::surface::nv12_planes(&ctx.device, surface, size, depth) }) else { continue };
            let grey = vec![0x80u8; (size.0 * size.1 * 4) as usize];
            let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("zero-copy test"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            ctx.queue.write_texture(
                texture.as_image_copy(),
                &grey,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.0 * 4), rows_per_image: Some(size.1) },
                wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            );
            let mut pass = gfx::nv12::Nv12Pass::new(&ctx.device);
            pass.convert_into(&ctx, &texture, &gfx::foveation::Warp::none(size), &planes).expect("converts into the surface");
            ctx.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            assert!(sink.written());
            let landed = slot.lock().unwrap().take().expect("the picture is in the slot");
            session.encode_picture(landed.0, true).expect("the GPU-written buffer encodes");
        }
    }

    /// Off an answered draw nothing is warped: the rows go as read, and
    /// the renderer's NV12 keeps its size with no foveation named.
    #[test]
    fn a_frame_without_a_draw_is_sent_as_read() {
        let (size, pixels, layout) = stream_pixels((8, 4), vec![0; 8 * 4 * 4], None, None);
        assert_eq!(size, (8, 4));
        assert!(matches!(pixels, Pixels::Rgba(_)));
        assert!(layout.is_none());
        let (size, pixels, layout) = stream_pixels((8, 4), vec![0; 48], Some(gfx::nv12::Depth::Eight), None);
        assert_eq!(size, (8, 4));
        assert!(matches!(pixels, Pixels::Nv12(_)));
        assert!(layout.is_none());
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
        frame(Err("no frame".to_owned()), false);
        frame(Ok(((0, 0), Vec::new())), false);
    }

    #[test]
    fn a_chunk_frames_its_bytes_and_the_end_terminates_the_stream() {
        assert_eq!(chunk(&[1, 2, 3]), b"3\r\n\x01\x02\x03\r\n");
        assert_eq!(chunk(b"ok"), b"2\r\nok\r\n");
        assert_eq!(chunk_end(), b"0\r\n\r\n");
    }
}
