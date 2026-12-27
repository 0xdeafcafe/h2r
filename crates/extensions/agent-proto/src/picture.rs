//! `render.picture`: the game's presented frames, live, for a client to
//! show (docs/extensions/agent/agent-api.md, "Picture feed"; docs/apps/studio/game-view.md).
//!
//! Three transports share one set of params and one per-frame stamp
//! ([`PictureEvent`]):
//!
//! - **surface**: three IOSurfaces (Direct3D 12 textures on Windows) the
//!   game copies each frame into on the GPU, opened by a client on the same
//!   machine as textures: no frame crosses the CPU
//!   ([`crate::picture_surface`]). A game that cannot
//!   share surfaces refuses it with `UNAVAILABLE` and the client opens a
//!   ring.
//! - **ring**: a memory-mapped file of [`SLOTS`] RGBA slots under the cache
//!   directory ([`Ring`]). The game writes each frame into the slot after
//!   the newest, guarded by a per-slot sequence number, and the reader
//!   copies the newest slot whose sequence is even and unchanged across
//!   the copy. The reader writes back the newest frame it took
//!   ([`Ring::read_newest`]); a ring left unread for a second stops the
//!   game's readbacks. The connection that opened it gets a `picture`
//!   event per frame.
//! - **stream**: for a game reached over `tcp://`. The opening connection
//!   switches to length-prefixed binary frames after the reply line, as
//!   `live.subscribe` does: each is a [`PictureEvent`] and a JPEG
//!   ([`read_stream_frame`]).
//!
//! The frame source is a hub ([`hub`]) the window shell attaches its
//! readback to, as [`crate::host_shot`] does, so the shell links this
//! module without the agent.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering, fence};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

pub const OPEN: &str = "render.picture.open";
pub const CLOSE: &str = "render.picture.close";
/// The open pictures' frames, the copies and the handoff's counters.
pub const STATUS: &str = "render.picture.status";
pub const METHODS: &[&str] = &[OPEN, CLOSE, STATUS, RECORD_START, RECORD_STATUS, RECORD_STOP];

/// Starts, reads and stops a recording of the presented picture
/// (docs/extensions/agent/agent-api-render.md, "render.record").
pub const RECORD_START: &str = "render.record.start";
pub const RECORD_STATUS: &str = "render.record.status";
pub const RECORD_STOP: &str = "render.record.stop";

/// A recording's rate and width when none is asked for, and their bounds.
pub const RECORD_FPS: u32 = 15;
pub const RECORD_WIDTH: u32 = 960;
pub const RECORD_MAX_FPS: u32 = 30;
pub const RECORD_MIN_WIDTH: u32 = 320;
pub const RECORD_MAX_WIDTH: u32 = 1920;

/// `render.record.start`'s params.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordParams {
    /// Frames a second, 1 to 30 (default 15).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    /// The widest the video is, 320 to 1920 (default 960).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// The folder's name: `[a-z0-9-]{1,40}` (default `rec-<id>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl RecordParams {
    /// The rate and width asked for, defaults filled in, or why the params
    /// are refused (the name included).
    pub fn resolve(&self) -> Result<(u32, u32), String> {
        let fps = self.fps.unwrap_or(RECORD_FPS);
        let width = self.width.unwrap_or(RECORD_WIDTH);
        if !(1..=RECORD_MAX_FPS).contains(&fps) {
            return Err(format!("fps must be 1 to {RECORD_MAX_FPS}"));
        }
        if !(RECORD_MIN_WIDTH..=RECORD_MAX_WIDTH).contains(&width) {
            return Err(format!(
                "width must be {RECORD_MIN_WIDTH} to {RECORD_MAX_WIDTH}"
            ));
        }
        if let Some(name) = &self.name
            && !Self::valid_name(name)
        {
            return Err("name must be 1 to 40 of a-z, 0-9 and -".into());
        }
        Ok((fps, width))
    }

    /// A folder name: 1 to 40 of `a-z`, `0-9` and `-`.
    pub fn valid_name(name: &str) -> bool {
        (1..=40).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    }
}

/// `render.record.start`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordStarted {
    pub id: u64,
    /// The recording's folder.
    pub path: PathBuf,
    pub fps: u32,
    /// The video's size: both even.
    pub width: u32,
    pub height: u32,
    /// `ffmpeg` (`video.mp4`) or `jpeg` (`frame-NNNNNN.jpg`).
    pub encoder: String,
}

/// `render.record.status`'s and `render.record.stop`'s result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordStatus {
    pub recording: bool,
    /// The newest recording's id, running or finished; none before the first.
    pub id: Option<u64>,
    pub path: Option<PathBuf>,
    /// Frames the sink took (the lines in `frames.jsonl`).
    pub frames: u64,
    /// Frames skipped because the writer's queue was full.
    pub dropped: u64,
    /// The video's length: frames over the rate.
    pub seconds: f64,
    pub encoder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Ring defaults: the asked rate and width when none is given.
pub const RING_FPS: u32 = 60;
pub const RING_WIDTH: u32 = 1280;
/// Stream defaults (docs/apps/studio/game-view.md, "Frames").
pub const STREAM_FPS: u32 = 15;
pub const STREAM_WIDTH: u32 = 640;
/// Accepted `width` and `fps`.
pub const MIN_WIDTH: u32 = 16;
pub const MAX_WIDTH: u32 = 2560;
pub const MAX_FPS: u32 = 60;
/// A surface's default and highest rate: every presented frame, up to
/// a 240 Hz display.
pub const SURFACE_FPS: u32 = 240;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    /// A shared-memory ring: same machine only.
    #[default]
    Ring,
    /// JPEG frames on this connection, after the reply.
    Stream,
    /// Shared GPU surfaces: same machine only, a Mac or Windows
    /// ([`crate::picture_surface`]).
    Surface,
}

impl Transport {
    /// The spelling on the wire.
    pub fn name(self) -> &'static str {
        match self {
            Transport::Ring => "ring",
            Transport::Stream => "stream",
            Transport::Surface => "surface",
        }
    }
}

/// `render.picture.open`'s params.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenParams {
    /// The widest frame wanted, in pixels; a frame keeps its aspect and is
    /// never scaled up. The ring's slots hold `width` x `width`. A surface
    /// carries the frame at its own size and takes no `width`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Frames a second at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<Transport>,
    /// A stream whose frames are asked for one by one ([`ask_stream_frame`]):
    /// the reader decides how fast they come, and one at most is on its way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<bool>,
}

impl OpenParams {
    /// The width, rate and transport asked for, defaults filled in, or why
    /// they are refused.
    pub fn resolve(&self) -> Result<(u32, u32, Transport), String> {
        let transport = self.transport.unwrap_or_default();
        let (width, fps, max_fps) = match transport {
            Transport::Ring => (RING_WIDTH, RING_FPS, MAX_FPS),
            Transport::Stream => (STREAM_WIDTH, STREAM_FPS, MAX_FPS),
            Transport::Surface => {
                if self.width.is_some() {
                    return Err("a surface carries the frame at its own size: give no width".into());
                }
                (0, SURFACE_FPS, SURFACE_FPS)
            }
        };
        let width = self.width.unwrap_or(width);
        let fps = self.fps.unwrap_or(fps);
        if transport != Transport::Surface && !(MIN_WIDTH..=MAX_WIDTH).contains(&width) {
            return Err(format!("width must be {MIN_WIDTH} to {MAX_WIDTH}"));
        }
        if !(1..=max_fps).contains(&fps) {
            return Err(format!("fps must be 1 to {max_fps}"));
        }
        if self.asked == Some(true) && transport != Transport::Stream {
            return Err("only a stream's frames are asked for one by one".into());
        }
        Ok((width, fps, transport))
    }
}

/// `render.picture.open`'s result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opened {
    /// The picture's id, for `render.picture.close` and its events.
    pub id: u64,
    pub transport: Transport,
    /// The ring's file ([`Ring::open`]) or the surface's block
    /// ([`crate::picture_surface::SurfaceBlock::open`]); none for a stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// The largest frame: a ring slot's capacity, `[width, width]`; `[0, 0]`
    /// for a surface, whose frames are the game's own size. Each frame's
    /// own size is in its slot and its event.
    pub size: [u32; 2],
    /// `rgba8` (ring, surface) or `jpeg` (stream).
    pub format: String,
    pub fps: u32,
}

/// `render.picture.close`'s params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloseParams {
    pub id: u64,
}

/// One published frame: the `picture` event of a ring, the header of a
/// stream frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PictureEvent {
    /// The picture ([`Opened::id`]).
    pub id: u64,
    /// This picture's frame number, from 1.
    pub frame: u64,
    /// The game's tick when the frame was taken (none before a game state
    /// is readable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    /// Frames the game had presented (`at.present`).
    pub present: u64,
    /// Milliseconds since the picture opened.
    pub time_ms: f64,
    pub width: u32,
    pub height: u32,
}

/// The size a `src` frame shows at in a `width` x `width` box: its aspect
/// kept, never scaled up, at least one pixel each way.
pub fn fit(src: (u32, u32), width: u32) -> (u32, u32) {
    let (w, h) = (src.0.max(1), src.1.max(1));
    if w <= width && h <= width {
        return (w, h);
    }
    let scale = width as f64 / w.max(h) as f64;
    let dim = |v: u32| ((v as f64 * scale).round() as u32).clamp(1, width);
    (dim(w), dim(h))
}

/// `src` (RGBA8, `from` pixels) scaled to `to` by averaging the source
/// pixels under each target pixel.
pub fn scale_rgba(src: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    if from == to {
        return src.to_vec();
    }
    let (sw, sh) = (from.0 as usize, from.1 as usize);
    let (dw, dh) = (to.0 as usize, to.1 as usize);
    let mut out = vec![0u8; dw * dh * 4];
    for y in 0..dh {
        let y0 = y * sh / dh;
        let y1 = ((y + 1) * sh / dh).max(y0 + 1).min(sh);
        for x in 0..dw {
            let x0 = x * sw / dw;
            let x1 = ((x + 1) * sw / dw).max(x0 + 1).min(sw);
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                let row = &src[(sy * sw + x0) * 4..(sy * sw + x1) * 4];
                for px in row.chunks_exact(4) {
                    for c in 0..4 {
                        sum[c] += u32::from(px[c]);
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            let at = (y * dw + x) * 4;
            for c in 0..4 {
                out[at + c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    out
}

// ---- the ring ----

/// Frames the ring holds.
pub const SLOTS: usize = 3;
const MAGIC: [u8; 8] = *b"H2PICT\0\x01";
const VERSION: u32 = 1;
/// `rgba8`: 4 bytes a pixel, rows top first, tightly packed.
pub const FORMAT_RGBA8: u32 = 1;

// The header, all little-endian and 8-byte aligned.
const AT_MAGIC: usize = 0;
const AT_VERSION: usize = 8;
const AT_SLOTS: usize = 12;
const AT_CAP_W: usize = 16;
const AT_CAP_H: usize = 20;
const AT_FORMAT: usize = 24;
const AT_SLOT_BYTES: usize = 32;
/// The newest frame number published (0: none yet). Slot `n % SLOTS`.
const AT_NEWEST: usize = 40;
/// The newest frame number the reader took: the reader writes it.
const AT_READ: usize = 48;
/// Non-zero once the game closed the picture.
const AT_CLOSED: usize = 56;
const AT_META: usize = 64;
const META_BYTES: usize = 48;
// Within a slot's meta.
const M_SEQ: usize = 0;
const M_FRAME: usize = 8;
const M_TICK: usize = 16;
const M_PRESENT: usize = 24;
const M_TIME_US: usize = 32;
/// Width in the low half, height in the high half.
const M_SIZE: usize = 40;
/// Where slot 0's pixels start.
pub const DATA_AT: usize = 256;
const NO_TICK: u64 = u64::MAX;
/// Where the cameras start, past the pixels and 8-aligned (0: a ring
/// written without them; every frame reads `camera: None`).
const AT_CAMERAS: usize = 208;
/// One word per slot: non-zero when the slot's frame has a camera.
const AT_CAMERA_SET: usize = 216;

const _: () = assert!(AT_META + SLOTS * META_BYTES <= AT_CAMERAS);
const _: () = assert!(AT_CAMERA_SET + SLOTS * 8 <= DATA_AT);

/// The camera a frame was drawn with, so a client can project world
/// points onto that exact frame (`render.picture`'s overlays).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PictureCamera {
    /// World units.
    pub position: [f32; 3],
    /// Unit vectors, world space.
    pub forward: [f32; 3],
    pub up: [f32; 3],
    /// Vertical field of view, radians.
    pub fov: f32,
    /// Clip planes, world units.
    pub near: f32,
    pub far: f32,
}

/// A camera's bytes in a ring or surface block: twelve little-endian
/// `f32`s, two to a word.
pub(crate) const CAMERA_BYTES: usize = 48;
pub(crate) const CAMERA_WORDS: usize = CAMERA_BYTES / 8;

impl PictureCamera {
    pub(crate) fn to_words(self) -> [u64; CAMERA_WORDS] {
        let f = [
            self.position[0], self.position[1], self.position[2],
            self.forward[0], self.forward[1], self.forward[2],
            self.up[0], self.up[1], self.up[2],
            self.fov, self.near, self.far,
        ];
        std::array::from_fn(|i| u64::from(f[2 * i].to_bits()) | u64::from(f[2 * i + 1].to_bits()) << 32)
    }

    pub(crate) fn from_words(w: [u64; CAMERA_WORDS]) -> PictureCamera {
        let f = |i: usize| f32::from_bits((w[i / 2] >> (32 * (i % 2))) as u32);
        PictureCamera {
            position: [f(0), f(1), f(2)],
            forward: [f(3), f(4), f(5)],
            up: [f(6), f(7), f(8)],
            fov: f(9),
            near: f(10),
            far: f(11),
        }
    }
}

/// Where the cameras go in a ring whose pixels end at `pixels_end`.
fn cameras_at(pixels_end: usize) -> usize {
    pixels_end.next_multiple_of(8)
}

/// What a slot holds besides its pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotMeta {
    pub frame: u64,
    pub tick: Option<u64>,
    pub present: u64,
    pub time_us: u64,
    pub width: u32,
    pub height: u32,
    /// The camera the frame was drawn with, when the source knows it.
    pub camera: Option<PictureCamera>,
}

/// Makes the folder pictures' files are in. On Windows it also clears what
/// earlier pictures left: a file cannot be deleted while anyone has it
/// mapped, so the one that made it often cannot. One still in use stays.
pub fn files_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    if cfg!(windows) {
        // Longer than a reader takes from the reply to its mapping.
        sweep(dir, std::time::Duration::from_secs(60));
    }
    Ok(())
}

/// Removes the pictures' files in `dir` made longer ago than `age`; one that
/// will not go is left.
fn sweep(dir: &Path, age: std::time::Duration) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = || Some(entry.metadata().ok()?.created().ok()?.elapsed().ok()? >= age);
        if entry.file_name().to_string_lossy().starts_with("picture-") && old() == Some(true) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A picture's ring, mapped: the game creates it ([`Ring::create`]), a
/// client maps it ([`Ring::open`]). Both may be in one process (the
/// tests); each has its own mapping.
pub struct Ring {
    _map: memmap2::MmapMut,
    ptr: *mut u8,
    len: usize,
    cap: (u32, u32),
    slot_bytes: usize,
    /// Where the cameras are; 0 in a ring written without them.
    cameras: usize,
}

// SAFETY: the mapping lives as long as the Ring; every shared field is
// accessed through atomics, and pixel copies are guarded by the slot's
// sequence number.
unsafe impl Send for Ring {}
unsafe impl Sync for Ring {}

impl Ring {
    /// Creates a new ring file at `path` (refusing an existing one), mode
    /// 0600, holding [`SLOTS`] frames of up to `cap` pixels.
    pub fn create(path: &Path, cap: (u32, u32)) -> io::Result<Ring> {
        let slot_bytes = cap.0 as usize * cap.1 as usize * 4;
        let cameras = cameras_at(DATA_AT + SLOTS * slot_bytes);
        let len = cameras + SLOTS * CAMERA_BYTES;
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(path)?;
        file.set_len(len as u64)?;
        // SAFETY: a file we just created; nobody else has written it.
        let mut map = unsafe { memmap2::MmapMut::map_mut(&file) }?;
        map[AT_MAGIC..AT_MAGIC + 8].copy_from_slice(&MAGIC);
        map[AT_VERSION..AT_VERSION + 4].copy_from_slice(&VERSION.to_le_bytes());
        map[AT_SLOTS..AT_SLOTS + 4].copy_from_slice(&(SLOTS as u32).to_le_bytes());
        map[AT_CAP_W..AT_CAP_W + 4].copy_from_slice(&cap.0.to_le_bytes());
        map[AT_CAP_H..AT_CAP_H + 4].copy_from_slice(&cap.1.to_le_bytes());
        map[AT_FORMAT..AT_FORMAT + 4].copy_from_slice(&FORMAT_RGBA8.to_le_bytes());
        map[AT_SLOT_BYTES..AT_SLOT_BYTES + 8].copy_from_slice(&(slot_bytes as u64).to_le_bytes());
        map[AT_CAMERAS..AT_CAMERAS + 8].copy_from_slice(&(cameras as u64).to_le_bytes());
        let ptr = map.as_mut_ptr();
        Ok(Ring {
            _map: map,
            ptr,
            len,
            cap,
            slot_bytes,
            cameras,
        })
    }

    /// Maps an existing ring to read it.
    pub fn open(path: &Path) -> io::Result<Ring> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        // SAFETY: the game resizes the file only before it answers with
        // its path; shared fields are atomics.
        let mut map = unsafe { memmap2::MmapMut::map_mut(&file) }?;
        let bad = |why: &str| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("not a picture ring: {why}"),
            )
        };
        if map.len() < DATA_AT || map[AT_MAGIC..AT_MAGIC + 8] != MAGIC {
            return Err(bad("no header"));
        }
        let u32_at = |at: usize| u32::from_le_bytes(map[at..at + 4].try_into().expect("4 bytes"));
        if u32_at(AT_VERSION) != VERSION
            || u32_at(AT_SLOTS) as usize != SLOTS
            || u32_at(AT_FORMAT) != FORMAT_RGBA8
        {
            return Err(bad("version, slots or format"));
        }
        let cap = (u32_at(AT_CAP_W), u32_at(AT_CAP_H));
        let slot_bytes = u64::from_le_bytes(
            map[AT_SLOT_BYTES..AT_SLOT_BYTES + 8]
                .try_into()
                .expect("8 bytes"),
        ) as usize;
        if slot_bytes != cap.0 as usize * cap.1 as usize * 4
            || map.len() < DATA_AT + SLOTS * slot_bytes
        {
            return Err(bad("size"));
        }
        let cameras = u64::from_le_bytes(map[AT_CAMERAS..AT_CAMERAS + 8].try_into().expect("8 bytes")) as usize;
        if cameras != 0
            && (cameras != cameras_at(DATA_AT + SLOTS * slot_bytes) || map.len() < cameras + SLOTS * CAMERA_BYTES)
        {
            return Err(bad("cameras"));
        }
        let len = map.len();
        let ptr = map.as_mut_ptr();
        Ok(Ring {
            _map: map,
            ptr,
            len,
            cap,
            slot_bytes,
            cameras,
        })
    }

    /// The largest frame a slot holds.
    pub fn capacity(&self) -> (u32, u32) {
        self.cap
    }

    fn word(&self, at: usize) -> &AtomicU64 {
        assert!(at.is_multiple_of(8) && at + 8 <= DATA_AT);
        // SAFETY: in bounds, 8-aligned (the mapping is page aligned), and
        // only ever accessed atomically.
        unsafe { &*(self.ptr.add(at) as *const AtomicU64) }
    }

    fn meta(&self, slot: usize, field: usize) -> &AtomicU64 {
        self.word(AT_META + slot * META_BYTES + field)
    }

    /// Word `i` of slot `slot`'s camera; only in a ring with cameras.
    fn camera_word(&self, slot: usize, i: usize) -> &AtomicU64 {
        assert!(self.cameras != 0 && slot < SLOTS && i < CAMERA_WORDS);
        let at = self.cameras + slot * CAMERA_BYTES + i * 8;
        assert!(at.is_multiple_of(8) && at + 8 <= self.len);
        // SAFETY: in bounds, 8-aligned (checked above), and only ever
        // accessed atomically.
        unsafe { &*(self.ptr.add(at) as *const AtomicU64) }
    }

    fn data(&self, slot: usize) -> *mut u8 {
        let at = DATA_AT + slot * self.slot_bytes;
        assert!(at + self.slot_bytes <= self.len);
        // SAFETY: in bounds (checked above).
        unsafe { self.ptr.add(at) }
    }

    // ---- the game's side ----

    /// Writes frame `meta.frame` (one more than the newest) into its slot
    /// and publishes it. `rgba` is `meta.width` x `meta.height`, within the
    /// capacity.
    pub fn publish(&self, meta: SlotMeta, rgba: &[u8]) {
        assert!(meta.width <= self.cap.0 && meta.height <= self.cap.1);
        assert_eq!(rgba.len(), meta.width as usize * meta.height as usize * 4);
        let slot = (meta.frame % SLOTS as u64) as usize;
        let seq = self.meta(slot, M_SEQ);
        let s0 = seq.load(Ordering::Relaxed);
        // Odd while the slot is being written.
        seq.store(s0.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        // SAFETY: within the slot; a reader racing this copy sees the odd
        // or a changed sequence and throws its copy away.
        unsafe { std::ptr::copy_nonoverlapping(rgba.as_ptr(), self.data(slot), rgba.len()) };
        self.meta(slot, M_FRAME)
            .store(meta.frame, Ordering::Relaxed);
        self.meta(slot, M_TICK)
            .store(meta.tick.unwrap_or(NO_TICK), Ordering::Relaxed);
        self.meta(slot, M_PRESENT)
            .store(meta.present, Ordering::Relaxed);
        self.meta(slot, M_TIME_US)
            .store(meta.time_us, Ordering::Relaxed);
        self.meta(slot, M_SIZE).store(
            u64::from(meta.width) | u64::from(meta.height) << 32,
            Ordering::Relaxed,
        );
        if self.cameras != 0 {
            self.word(AT_CAMERA_SET + slot * 8)
                .store(u64::from(meta.camera.is_some()), Ordering::Relaxed);
            if let Some(camera) = meta.camera {
                for (i, w) in camera.to_words().into_iter().enumerate() {
                    self.camera_word(slot, i).store(w, Ordering::Relaxed);
                }
            }
        }
        seq.store(s0.wrapping_add(2), Ordering::Release);
        self.word(AT_NEWEST).store(meta.frame, Ordering::Release);
    }

    /// The newest frame number the reader says it took.
    pub fn read_ack(&self) -> u64 {
        self.word(AT_READ).load(Ordering::Acquire)
    }

    /// The game closed the picture: a reader stops.
    pub fn mark_closed(&self) {
        self.word(AT_CLOSED).store(1, Ordering::Release);
    }

    // ---- the reader's side ----

    /// The newest frame number published (0: none yet).
    pub fn newest(&self) -> u64 {
        self.word(AT_NEWEST).load(Ordering::Acquire)
    }

    /// Whether the game closed this picture.
    pub fn closed(&self) -> bool {
        self.word(AT_CLOSED).load(Ordering::Acquire) != 0
    }

    /// Copies the newest whole frame into `out` (resized to fit) and tells
    /// the game it was taken. `None` before the first frame, or when the
    /// writer kept overwriting the slot for every try.
    pub fn read_newest(&self, out: &mut Vec<u8>) -> Option<SlotMeta> {
        for _ in 0..16 {
            let newest = self.newest();
            if newest == 0 {
                return None;
            }
            let slot = (newest % SLOTS as u64) as usize;
            let seq = self.meta(slot, M_SEQ);
            let s1 = seq.load(Ordering::Acquire);
            if !s1.is_multiple_of(2) {
                std::hint::spin_loop();
                continue;
            }
            let size = self.meta(slot, M_SIZE).load(Ordering::Relaxed);
            let (width, height) = (size as u32, (size >> 32) as u32);
            let tick = self.meta(slot, M_TICK).load(Ordering::Relaxed);
            let meta = SlotMeta {
                frame: self.meta(slot, M_FRAME).load(Ordering::Relaxed),
                tick: (tick != NO_TICK).then_some(tick),
                present: self.meta(slot, M_PRESENT).load(Ordering::Relaxed),
                time_us: self.meta(slot, M_TIME_US).load(Ordering::Relaxed),
                width,
                height,
                camera: (self.cameras != 0
                    && self.word(AT_CAMERA_SET + slot * 8).load(Ordering::Relaxed) != 0)
                    .then(|| {
                        PictureCamera::from_words(std::array::from_fn(|i| {
                            self.camera_word(slot, i).load(Ordering::Relaxed)
                        }))
                    }),
            };
            let bytes = width as usize * height as usize * 4;
            if width > self.cap.0 || height > self.cap.1 {
                continue;
            }
            out.resize(bytes, 0);
            // SAFETY: within the slot. The copy may race the writer; the
            // sequence check below throws a torn copy away.
            unsafe { std::ptr::copy_nonoverlapping(self.data(slot), out.as_mut_ptr(), bytes) };
            fence(Ordering::Acquire);
            if seq.load(Ordering::Relaxed) != s1 || meta.frame != newest {
                continue;
            }
            self.word(AT_READ).fetch_max(meta.frame, Ordering::AcqRel);
            return Some(meta);
        }
        None
    }
}

// ---- the stream ----

/// A stream frame's payload is capped at this.
pub const STREAM_MAX: usize = 16 << 20;

/// One frame off the stream.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamFrame {
    pub event: PictureEvent,
    pub jpeg: Vec<u8>,
}

/// A stream frame's bytes: a little-endian u32 payload length, then the
/// payload: a u32 header length, the [`PictureEvent`] as JSON, the JPEG.
pub fn encode_stream_frame(event: &PictureEvent, jpeg: &[u8]) -> Vec<u8> {
    let header = serde_json::to_vec(event).expect("picture events serialise");
    let payload = 4 + header.len() + jpeg.len();
    let mut out = Vec::with_capacity(4 + payload);
    out.extend_from_slice(&(payload as u32).to_le_bytes());
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(jpeg);
    out
}

/// Reads one stream frame (blocking).
pub fn read_stream_frame(r: &mut impl Read) -> io::Result<StreamFrame> {
    let bad = |why: String| io::Error::new(io::ErrorKind::InvalidData, why);
    let mut word = [0u8; 4];
    r.read_exact(&mut word)?;
    let payload = u32::from_le_bytes(word) as usize;
    if !(4..=STREAM_MAX).contains(&payload) {
        return Err(bad(format!("picture frame of {payload} bytes")));
    }
    let mut bytes = vec![0u8; payload];
    r.read_exact(&mut bytes)?;
    let header = u32::from_le_bytes(bytes[..4].try_into().expect("4 bytes")) as usize;
    if header > payload - 4 {
        return Err(bad(format!(
            "picture header of {header} bytes in {payload}"
        )));
    }
    let event = serde_json::from_slice(&bytes[4..4 + header]).map_err(|e| bad(e.to_string()))?;
    let jpeg = bytes.split_off(4 + header);
    Ok(StreamFrame { event, jpeg })
}

/// Asks for the next frame of a stream opened with [`OpenParams::asked`], on
/// the stream's own connection.
pub fn ask_stream_frame(w: &mut impl Write) -> io::Result<()> {
    w.write_all(b"next\n")?;
    w.flush()
}

/// Writes one stream frame.
pub fn write_stream_frame(w: &mut impl Write, event: &PictureEvent, jpeg: &[u8]) -> io::Result<()> {
    w.write_all(&encode_stream_frame(event, jpeg))
}

// ---- the frame source ----

/// A presented frame read back: tightly packed RGBA8, top row first.
#[derive(Debug, Clone, PartialEq)]
pub struct Grabbed {
    /// The frame's number in its source: a grab asked with this number
    /// as `after` answers `None` until a newer frame is presented.
    pub seq: u64,
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
    /// The camera this frame was drawn with, when the source knows it.
    pub camera: Option<PictureCamera>,
    /// Where the readback's time went, in microseconds: the copy's
    /// submit, the wait for the GPU to map it, and the copy out of the
    /// mapping. Zeros from a source that does not time itself.
    pub read_us: [u32; 3],
}

/// The frame handoff's counters (`app::FrameStats`): what the game
/// published to the picture's source, and how much of it was the display
/// frames the render thread made between the guest's presents. A picture
/// can run no faster than `published`, whatever it asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handoff {
    /// Frames published: the guest's presents and the made frames.
    pub published: u64,
    /// Of those, the display frames between the guest's presents.
    pub made: u64,
    /// Frames the window took at a redraw.
    pub shown: u64,
    /// Frames replaced before the window took them.
    pub dropped: u64,
}

/// The source's handoff counters.
pub type HandoffStats = Box<dyn Fn() -> Option<Handoff> + Send + Sync>;

/// The shell's readback: the newest presented frame unless it is `after`.
/// The second value is the widest picture it is for: a source may give the
/// frame smaller than it is, at least that wide or high.
pub type Grab = Box<dyn Fn(Option<u64>, u32) -> Result<Option<Grabbed>, String> + Send + Sync>;

/// Where the window shell (or a headless host) and `render.picture` meet.
/// [`hub`] is the process's; tests make their own.
#[derive(Default)]
pub struct Hub {
    grab: Mutex<Option<Arc<Grab>>>,
    surfaces: Mutex<Option<Arc<crate::picture_surface::SurfaceMaker>>>,
    handoff: Mutex<Option<Arc<HandoffStats>>>,
}

static HUB: Hub = Hub::new();

/// The process's hub.
pub fn hub() -> &'static Hub {
    &HUB
}

/// Without a frame source there is nothing to show.
pub const NO_SOURCE: &str =
    "this game publishes no frames (no window and no headless GPU view): no picture to open";

impl Hub {
    pub const fn new() -> Hub {
        Hub {
            grab: Mutex::new(None),
            surfaces: Mutex::new(None),
            handoff: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Arc<Grab>>> {
        self.grab.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A frame source is here.
    pub fn attach(&self, grab: Grab) {
        *self.lock() = Some(Arc::new(grab));
    }

    /// The frame source is gone (and its surfaces with it).
    pub fn detach(&self) {
        *self.lock() = None;
        *self.surfaces.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.handoff.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The frame source's handoff counters (`render.picture`'s status).
    pub fn attach_handoff(&self, stats: HandoffStats) {
        *self.handoff.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(stats));
    }

    /// The handoff counters, when the source reports them.
    pub fn handoff(&self) -> Option<Handoff> {
        let stats = self.handoff.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        stats()
    }

    /// The frame source can also copy its frames into shared GPU surfaces.
    pub fn attach_surfaces(&self, maker: crate::picture_surface::SurfaceMaker) {
        *self.surfaces.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(maker));
    }

    /// A writer for a new surface picture, or why there is none.
    pub fn surface_writer(&self) -> Result<Box<dyn crate::picture_surface::SurfaceWriter>, String> {
        let maker = self
            .surfaces
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or(crate::picture_surface::NO_SURFACE)?;
        maker()
    }

    /// Whether a source is attached.
    pub fn attached(&self) -> bool {
        self.lock().is_some()
    }

    /// The newest frame unless it is `after`, for a picture `width` wide
    /// ([`Grab`]); the readback runs on the calling thread, outside the
    /// hub's lock.
    pub fn grab(&self, after: Option<u64>, width: u32) -> Result<Option<Grabbed>, String> {
        let grab = self.lock().clone().ok_or(NO_SOURCE)?;
        grab(after, width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("h2-picture-proto-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_hub_reports_the_sources_handoff_until_it_detaches() {
        let hub = Hub::new();
        assert_eq!(hub.handoff(), None);
        let counted = Handoff { published: 120, made: 90, shown: 30, dropped: 5 };
        hub.attach_handoff(Box::new(move || Some(counted)));
        assert_eq!(hub.handoff(), Some(counted));
        hub.detach();
        assert_eq!(hub.handoff(), None);
    }

    #[test]
    fn defaults_and_limits() {
        assert_eq!(
            OpenParams::default().resolve().unwrap(),
            (RING_WIDTH, RING_FPS, Transport::Ring)
        );
        let stream = OpenParams {
            transport: Some(Transport::Stream),
            ..Default::default()
        };
        assert_eq!(
            stream.resolve().unwrap(),
            (STREAM_WIDTH, STREAM_FPS, Transport::Stream)
        );
        for bad in [
            OpenParams {
                width: Some(8),
                ..Default::default()
            },
            OpenParams {
                width: Some(MAX_WIDTH + 1),
                ..Default::default()
            },
            OpenParams {
                fps: Some(0),
                ..Default::default()
            },
            OpenParams {
                fps: Some(61),
                ..Default::default()
            },
        ] {
            assert!(bad.resolve().is_err(), "{bad:?}");
        }
        let surface = OpenParams { transport: Some(Transport::Surface), ..Default::default() };
        assert_eq!(surface.resolve().unwrap(), (0, SURFACE_FPS, Transport::Surface));
        assert!(OpenParams { width: Some(640), ..surface.clone() }.resolve().is_err(), "a surface takes no width");
        assert!(OpenParams { fps: Some(SURFACE_FPS + 1), ..surface }.resolve().is_err());
        let p: OpenParams = serde_json::from_str(r#"{"width":320,"transport":"stream"}"#).unwrap();
        assert_eq!(p.resolve().unwrap(), (320, STREAM_FPS, Transport::Stream));
        assert!(serde_json::from_str::<OpenParams>(r#"{"size":1}"#).is_err());
        let p: OpenParams = serde_json::from_str(r#"{"transport":"stream","asked":true}"#).unwrap();
        assert!(p.resolve().is_ok());
        let p: OpenParams = serde_json::from_str(r#"{"asked":true}"#).unwrap();
        assert!(p.resolve().is_err(), "a ring's reader takes the newest");
    }

    #[test]
    fn a_ring_round_trips_a_frame_and_takes_the_ack() {
        let dir = scratch("roundtrip");
        let path = dir.join("r.rgba");
        let ring = Ring::create(&path, (4, 4)).unwrap();
        let reader = Ring::open(&path).unwrap();
        let mut out = Vec::new();
        assert_eq!(reader.read_newest(&mut out), None);
        let meta = SlotMeta {
            frame: 1,
            tick: Some(7),
            present: 9,
            time_us: 10,
            width: 4,
            height: 2,
            camera: None,
        };
        ring.publish(meta, &[5u8; 32]);
        assert_eq!(reader.read_newest(&mut out), Some(meta));
        assert_eq!(out, vec![5u8; 32]);
        assert_eq!(ring.read_ack(), 1);
        ring.mark_closed();
        assert!(reader.closed());
        assert!(
            Ring::create(&path, (4, 4)).is_err(),
            "an existing file is refused"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        drop((ring, reader));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn camera(x: f32) -> PictureCamera {
        PictureCamera {
            position: [x, -2.5, 3.25],
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.25,
            near: 0.0625,
            far: 1024.0,
        }
    }

    #[test]
    fn a_camera_packs_into_six_words_exactly() {
        let c = PictureCamera { fov: f32::NAN, near: -0.0, ..camera(f32::MAX) };
        let back = PictureCamera::from_words(c.to_words());
        assert_eq!(back.position, c.position);
        assert!(back.fov.is_nan());
        assert_eq!(back.near.to_bits(), (-0.0f32).to_bits());
        assert_eq!(PictureCamera::from_words(camera(1.5).to_words()), camera(1.5));
    }

    #[test]
    fn a_rings_frames_carry_their_camera_or_none() {
        let dir = scratch("camera");
        // 3 x 1 pixels: the slots end off a word, the cameras start on one.
        let path = dir.join("r.rgba");
        let ring = Ring::create(&path, (3, 1)).unwrap();
        let reader = Ring::open(&path).unwrap();
        assert_eq!(reader.cameras, 296);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 296 + 3 * 48);
        let meta = |frame, camera| SlotMeta { frame, tick: None, present: frame, time_us: 0, width: 3, height: 1, camera };
        let mut out = Vec::new();
        ring.publish(meta(1, Some(camera(1.0))), &[1u8; 12]);
        assert_eq!(reader.read_newest(&mut out), Some(meta(1, Some(camera(1.0)))));
        ring.publish(meta(2, Some(camera(2.0))), &[2u8; 12]);
        assert_eq!(reader.read_newest(&mut out).unwrap().camera, Some(camera(2.0)));
        // Frame 4 reuses frame 1's slot: its None hides the old camera.
        ring.publish(meta(3, None), &[3u8; 12]);
        ring.publish(meta(4, None), &[4u8; 12]);
        assert_eq!(reader.read_newest(&mut out), Some(meta(4, None)));
        drop((ring, reader));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_sweep_takes_old_pictures_and_nothing_else() {
        let dir = scratch("sweep");
        let (picture, other) = (dir.join("picture-1-1.rgba"), dir.join("notes.txt"));
        std::fs::write(&picture, b"x").unwrap();
        std::fs::write(&other, b"x").unwrap();
        sweep(&dir, std::time::Duration::from_secs(3600));
        assert!(picture.exists(), "a new picture stays");
        if std::fs::metadata(&picture).unwrap().created().is_ok() {
            sweep(&dir, std::time::Duration::ZERO);
            assert!(!picture.exists());
        }
        assert!(other.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_ring_written_without_cameras_still_opens_and_reads_none() {
        let dir = scratch("camera-old");
        let path = dir.join("r.rgba");
        // A ring as written before the cameras: no camera offset, no tail.
        let ring = Ring::create(&path, (4, 4)).unwrap();
        drop(ring);
        {
            use std::io::{Seek, SeekFrom};
            let mut f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
            f.seek(SeekFrom::Start(AT_CAMERAS as u64)).unwrap();
            f.write_all(&0u64.to_le_bytes()).unwrap();
            f.set_len((DATA_AT + SLOTS * 64) as u64).unwrap();
        }
        let ring = Ring::open(&path).unwrap();
        let reader = Ring::open(&path).unwrap();
        let meta = SlotMeta { frame: 1, tick: None, present: 1, time_us: 0, width: 4, height: 4, camera: Some(camera(1.0)) };
        ring.publish(meta, &[9u8; 64]);
        let mut out = Vec::new();
        assert_eq!(reader.read_newest(&mut out), Some(SlotMeta { camera: None, ..meta }));
        assert_eq!(out, vec![9u8; 64]);
        // A camera offset that does not match the slots is refused.
        drop((ring, reader));
        {
            use std::io::{Seek, SeekFrom};
            let mut f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
            f.seek(SeekFrom::Start(AT_CAMERAS as u64)).unwrap();
            f.write_all(&8u64.to_le_bytes()).unwrap();
        }
        assert!(Ring::open(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stream_frames_round_trip() {
        let event = PictureEvent {
            id: 3,
            frame: 2,
            tick: None,
            present: 40,
            time_ms: 66.5,
            width: 2,
            height: 1,
        };
        let mut bytes = Vec::new();
        write_stream_frame(&mut bytes, &event, b"jpeg").unwrap();
        write_stream_frame(&mut bytes, &event, b"").unwrap();
        let mut r = bytes.as_slice();
        assert_eq!(
            read_stream_frame(&mut r).unwrap(),
            StreamFrame {
                event: event.clone(),
                jpeg: b"jpeg".to_vec()
            }
        );
        assert_eq!(read_stream_frame(&mut r).unwrap().jpeg, b"");
        assert!(read_stream_frame(&mut r).is_err());
        let huge = ((STREAM_MAX + 1) as u32).to_le_bytes();
        assert!(read_stream_frame(&mut huge.as_slice()).is_err());
    }

    #[test]
    fn the_hub_needs_a_source() {
        let hub = Hub::new();
        assert_eq!(hub.grab(None, 640).unwrap_err(), NO_SOURCE);
        hub.attach(Box::new(|after, _| {
            Ok((after != Some(1)).then(|| Grabbed {
                seq: 1,
                size: (1, 1),
                rgba: vec![0; 4],
                camera: None,
                read_us: [0; 3],
            }))
        }));
        assert!(hub.attached());
        assert_eq!(hub.grab(None, 640).unwrap().unwrap().seq, 1);
        assert_eq!(hub.grab(Some(1), 640).unwrap(), None);
        hub.detach();
        assert!(!hub.attached());
    }
}
