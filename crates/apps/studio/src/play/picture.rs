//! The paired game's picture: `render.picture` read for the Game panel and
//! the World while a game shows (docs/apps/studio/game-view.md, "Frames" and
//! "The connected game's picture").
//!
//! A [`Picture`] opens the game's picture on a connection of its own. A
//! thread keeps that connection: it makes the `render.picture.open` call
//! and then reads the `picture` events, which only keep the socket
//! drained. The frames themselves are taken on the caller's thread, by
//! [`Picture::poll`]: the panel polls once a frame while it is drawn and
//! `game.status` and `game.snapshot` poll when they are asked. A picture
//! nobody polls costs the game nothing (it stops copying frames a second
//! after the newest one went unread).
//!
//! On a Mac and on Windows the picture asks first for the game's **shared
//! surfaces** (`transport: "surface"`): the game copies each frame on the
//! GPU into one of three IOSurfaces, or Direct3D 12 textures
//! (`gfx::surface`), [`Picture::poll`] holds the newest one's slot
//! and the panel samples it as a texture, with no copy
//! ([`SurfaceFrame`]). The slot it showed before is released once
//! Studio's GPU has finished with it ([`Picture::after_submit`]). A game
//! that refuses the surface, or surfaces Studio cannot open, give the
//! shared-memory **ring** instead: the newest slot copied out of the
//! mapped file and uploaded. The switch is said once on stderr and kept
//! in [`Stats::fell_back`].
//!
//! Only a local game shares memory. A game over `tcp://` sends JPEG
//! frames on its socket instead; Studio does not decode them yet, so such
//! a picture is [`State::Failed`] with the reason.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use agent_proto::picture::{self as wire, OpenParams, Opened, Ring, Transport};
use agent_proto::picture_surface::SurfaceBlock;
use agent_proto::{Client, ConnectionShutdown, Endpoint};

/// No new frame for this long and the picture is stalled.
pub const STALL: Duration = Duration::from_secs(2);
/// How long after a picture died (a busy game left its open unanswered, or
/// closed it) it is opened again (`Play::drive_picture`).
pub const REOPEN: Duration = Duration::from_secs(1);
/// A gap between frames taken this long, with the camera or input sent
/// during it, is a hitch ([`Stats::hitches`]): the user moved and the
/// picture did not.
pub const HITCH: Duration = Duration::from_millis(250);
/// The frame rate is counted over this window.
const RATE_WINDOW: Duration = Duration::from_secs(1);
/// How long the game may take to answer `render.picture.open`.
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// A surface slot whose release never came from a GPU submission (no
/// frame was drawn: a headless run) is released after this long.
const RELEASE_AFTER: Duration = Duration::from_millis(100);
/// A pane that said it is shown ([`Picture::show`]) this recently is still
/// shown: [`Picture::pump`] keeps reading for it.
pub const SHOWN_FOR: Duration = Duration::from_millis(500);
/// No input and no new tick for this long and the picture is at rest
/// ([`Picture::at_rest`]).
pub const REST_AFTER: Duration = Duration::from_secs(1);

/// One frame taken from the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// The single game camera that drew this slot, when supplied.
    pub camera: Option<agent_proto::picture::PictureCamera>,
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8, top row first. Empty for a surface frame
    /// until a still asks for it ([`Picture::snapshot`]).
    pub rgba: Vec<u8>,
    /// The picture's frame number.
    pub number: u64,
    /// The game's tick when the frame was taken.
    pub tick: Option<u64>,
    /// Frames the game had presented.
    pub present: u64,
    /// Counts the frames this picture has taken, from 1: a texture
    /// uploaded at an older `rev` is out of date.
    pub rev: u64,
    /// Where a surface frame's pixels are: drawn from there with no copy.
    pub surface: Option<SurfaceFrame>,
    /// The texture of a frame ick drew itself.
    pub own: Option<OwnFrame>,
}

/// A frame that was drawn in this process, on the device it is shown on. The
/// next one of its size is drawn over it.
#[derive(Clone)]
pub struct OwnFrame {
    pub texture: wgpu::Texture,
    pub ctx: gfx::GfxContext,
}

impl std::fmt::Debug for OwnFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnFrame").finish_non_exhaustive()
    }
}

impl PartialEq for OwnFrame {
    fn eq(&self, other: &Self) -> bool {
        self.texture == other.texture
    }
}

/// A generation of the game's surface pair, opened in Studio.
pub struct SurfacePair {
    pub generation: u64,
    pub size: (u32, u32),
    #[cfg(any(target_os = "macos", windows))]
    pub surfaces: [gfx::surface::SharedSurface; agent_proto::picture_surface::SURFACES],
}

/// A surface frame: slot `slot` of `pair`, held while it is shown.
#[derive(Clone)]
pub struct SurfaceFrame {
    pub pair: Arc<SurfacePair>,
    pub slot: usize,
}

impl std::fmt::Debug for SurfaceFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurfaceFrame")
            .field("generation", &self.pair.generation)
            .field("slot", &self.slot)
            .finish()
    }
}

impl PartialEq for SurfaceFrame {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pair, &other.pair) && self.slot == other.slot
    }
}

impl Eq for SurfaceFrame {}

/// Where a picture is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// The game has not answered `render.picture.open` yet.
    Connecting,
    /// Frames are coming.
    Open,
    /// The picture is open, but no new frame has come for [`STALL`].
    Stalled,
    /// The game closed the picture.
    Closed,
    /// The picture could not be opened or its connection broke.
    Failed(String),
}

impl State {
    /// The spelling `game.status` uses.
    pub fn name(&self) -> &'static str {
        match self {
            State::Connecting => "connecting",
            State::Open => "open",
            State::Stalled => "stalled",
            State::Closed => "closed",
            State::Failed(_) => "failed",
        }
    }
}

/// What the panel and `game.status` say about a picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    pub state: State,
    /// How the frames come: `surface` or `ring`; none until the game
    /// answered.
    pub transport: Option<Transport>,
    /// Why the shared surfaces are not used, when the picture fell back
    /// to the ring.
    pub fell_back: Option<String>,
    /// The size of the newest frame taken.
    pub size: Option<[u32; 2]>,
    /// The rate the game was asked for.
    pub asked_fps: Option<u32>,
    /// Frames taken since the picture opened.
    pub frames: u64,
    /// Frames the game published that were never taken (the panel polled
    /// less often than the game published).
    pub dropped: u64,
    /// Of [`Stats::dropped`], those in the last second.
    pub dropped_per_s: u64,
    /// Frames taken a second, over the last second.
    pub fps: f64,
    /// Time since the newest frame was taken (since the picture opened,
    /// before the first).
    pub age: Option<Duration>,
    /// The game's tick in the newest frame.
    pub tick: Option<u64>,
    /// `picture` events the game sent.
    pub events: u64,
    /// Frames a second the game presented, over the last second
    /// (`present` counts every one, read or not).
    pub game_fps: f64,
    /// Estimated milliseconds from the newest camera or input send to the
    /// first frame taken that the game drew after it arrived; `None`
    /// before one was measured.
    pub input_to_photon_ms: Option<f64>,
    /// Gaps of [`HITCH`] or more between frames taken while the camera or
    /// input was being sent, since the pane last came back on screen.
    pub hitches: u64,
    /// The longest such gap, in milliseconds.
    pub hitch_max_ms: u64,
    /// The gap before the newest frame taken, in milliseconds.
    pub gap_ms: Option<u64>,
    /// Less than a second of frames since the pane last came back on
    /// screen: the rates are not yet over a whole second, so the World's
    /// line says none.
    pub measuring: bool,
}

#[derive(Default)]
struct Shared {
    #[cfg(all(test, target_os = "macos"))]
    opened_at: Option<Instant>,
    #[cfg(all(test, target_os = "macos"))]
    events_at: VecDeque<(u64, Instant, Instant)>,
    opened: Option<Opened>,
    failed: Option<String>,
    /// The game refused the surface: the ring was opened instead.
    surface_refused: Option<String>,
    events: u64,
    stopped: bool,
    shutdown: Option<ConnectionShutdown>,
}

static NEXT_SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Where the frames are read from, once the game has answered.
enum Source {
    Ring(Ring),
    Surface(Surfaces),
}

/// A surface picture's reader: the block, the pair opened, the slot shown
/// and the slots waiting for Studio's GPU to finish with them.
struct Surfaces {
    block: Arc<SurfaceBlock>,
    pair: Option<Arc<SurfacePair>>,
    held: Option<usize>,
    /// Whether a GPU submission came while `held` was shown: only then
    /// does Studio's GPU sample it, and only then must the slot wait for it.
    drawn: bool,
    releasing: Vec<usize>,
    releasing_since: Option<Instant>,
}

impl Surfaces {
    fn new(block: SurfaceBlock) -> Surfaces {
        Surfaces { block: Arc::new(block), pair: None, held: None, drawn: false, releasing: Vec::new(), releasing_since: None }
    }

    /// The pair of `generation`, opened (once per generation).
    fn pair_of(&mut self, generation: u64) -> Result<Option<Arc<SurfacePair>>, String> {
        if let Some(pair) = self.pair.as_ref().filter(|p| p.generation == generation) {
            return Ok(Some(Arc::clone(pair)));
        }
        let Some(wire) = self.block.pair().filter(|p| p.generation == generation) else {
            // The game is swapping pairs: the next poll sees it whole.
            return Ok(None);
        };
        let pair = Arc::new(open_pair(wire)?);
        self.pair = Some(Arc::clone(&pair));
        Ok(Some(pair))
    }

    /// The previously shown slot goes back to the game (at once when no
    /// frame drew it, else once the GPU is done with it); `slot` is shown.
    /// Studio holds at most two slots (the shown one, the one the GPU
    /// finishes with) however many frames the game publishes between draws.
    fn show(&mut self, slot: usize, now: Instant) {
        let was_drawn = std::mem::take(&mut self.drawn);
        if let Some(old) = self.held.replace(slot) {
            if was_drawn {
                self.releasing.push(old);
                self.releasing_since.get_or_insert(now);
            } else {
                self.block.release(old);
            }
        }
    }

    /// Releases what no GPU submission released in [`RELEASE_AFTER`].
    fn release_overdue(&mut self, now: Instant) {
        if self.releasing_since.is_some_and(|t| now.saturating_duration_since(t) >= RELEASE_AFTER) {
            for slot in self.releasing.drain(..) {
                self.block.release(slot);
            }
            self.releasing_since = None;
        }
    }
}

impl Drop for Surfaces {
    fn drop(&mut self) {
        for slot in self.releasing.drain(..).chain(self.held.take()) {
            self.block.release(slot);
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
fn open_pair(wire: agent_proto::picture_surface::Pair) -> Result<SurfacePair, String> {
    use gfx::surface::SharedSurface;
    let open = |slot: usize| SharedSurface::lookup(wire.ids[slot], wire.size);
    Ok(SurfacePair { generation: wire.generation, size: wire.size, surfaces: [open(0)?, open(1)?, open(2)?] })
}

#[cfg(not(any(target_os = "macos", windows)))]
fn open_pair(_: agent_proto::picture_surface::Pair) -> Result<SurfacePair, String> {
    Err("no surface can be shared on this system".into())
}

/// Whether Studio asks the game for shared surfaces first. A wider picture
/// (`pane_size::Fit`) is asked for only where it costs no copy.
pub(super) fn wants_surface() -> bool {
    cfg!(any(target_os = "macos", windows))
}

/// A game's picture, held by the pairing.
pub struct Picture {
    shared: Arc<Mutex<Shared>>,
    /// The game, to open the ring at when the surfaces cannot be used.
    endpoint: Option<Endpoint>,
    source: Option<Source>,
    source_failed: Option<String>,
    /// A surface the panel could not turn into a texture
    /// ([`Picture::import_failed`]): the next poll falls back to the ring.
    import_failed: Mutex<Option<String>>,
    /// Why this picture is a ring after asking for surfaces.
    fell_back: Option<String>,
    scratch: Vec<u8>,
    frame: Option<Frame>,
    taken: u64,
    dropped: u64,
    last_number: u64,
    arrivals: VecDeque<Instant>,
    /// When frames were dropped, and how many: [`Stats::dropped_per_s`].
    drops: VecDeque<(Instant, u64)>,
    /// When the picture opened, then when the newest frame was taken.
    since: Option<Instant>,
    /// Which picture this is: unique in the process, so a texture made from
    /// one picture's frames is not taken for a later picture's (whose `rev`
    /// counts from 1 again).
    serial: u64,
    /// When the pane last said it shows this picture.
    shown: Option<Instant>,
    /// When the pane came back after being hidden (or first showed the
    /// picture): the rates count from here.
    rates_from: Option<Instant>,
    /// The next frame's gap from the last is not drops ([`Picture::show`]).
    skip_gap: bool,
    /// `(when taken, the game's present count)` of the frames of the last
    /// second.
    presents: VecDeque<(Instant, u64)>,
    /// The newest camera or input send, and the newest frame number the
    /// game had published then.
    sent: Option<(Instant, u64)>,
    last_input: Option<Instant>,
    /// When the game's tick last moved.
    tick_moved: Option<Instant>,
    latency_ms: Option<f64>,
    /// When the newest frame was taken, for the gap before the next.
    last_taken: Option<Instant>,
    gap: Option<Duration>,
    hitches: u64,
    hitch_max: Duration,
    /// Its frames are drawn in this process and handed to it
    /// ([`Picture::take_own`]).
    own: bool,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picture")
            .field("taken", &self.taken)
            .field("dropped", &self.dropped)
            .finish_non_exhaustive()
    }
}

impl Picture {
    /// Camera benchmark only. The game starts its elapsed clock just after
    /// replying to open and timestamps each event before the surface copy.
    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn camera_times(&self) -> (Option<Instant>, Option<Instant>, Vec<(u64, Instant, Instant)>) {
        (self.last_input, self.last_taken, lock(&self.shared).events_at.drain(..).collect())
    }

    fn empty(shared: Shared) -> Picture {
        Picture {
            shared: Arc::new(Mutex::new(shared)),
            endpoint: None,
            source: None,
            source_failed: None,
            import_failed: Mutex::new(None),
            fell_back: None,
            scratch: Vec::new(),
            frame: None,
            taken: 0,
            dropped: 0,
            last_number: 0,
            arrivals: VecDeque::new(),
            drops: VecDeque::new(),
            since: None,
            serial: NEXT_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            shown: None,
            rates_from: None,
            skip_gap: false,
            presents: VecDeque::new(),
            sent: None,
            last_input: None,
            tick_moved: None,
            latency_ms: None,
            last_taken: None,
            gap: None,
            hitches: 0,
            hitch_max: Duration::ZERO,
            own: false,
        }
    }

    /// The picture of a level this process draws itself. There is nothing to
    /// open and nothing to wait for: each frame is handed to it.
    pub fn own() -> Picture {
        let mut picture = Picture::empty(Shared::default());
        picture.own = true;
        picture
    }

    /// Takes in a frame this process has drawn on `ctx`.
    pub fn take_own(&mut self, frame: &::level_view::picture::Frame, ctx: &gfx::GfxContext, now: Instant) {
        self.taken += 1;
        self.last_number = self.taken;
        let gap = self.last_taken.replace(now).map(|before| now.saturating_duration_since(before));
        self.gap = gap.filter(|_| !std::mem::take(&mut self.skip_gap));
        self.frame = Some(Frame {
            camera: Some(frame.camera),
            width: frame.size.0,
            height: frame.size.1,
            rgba: Vec::new(),
            number: self.taken,
            tick: Some(frame.serial),
            present: frame.seq,
            rev: self.taken,
            surface: None,
            own: Some(OwnFrame { texture: frame.texture.clone(), ctx: ctx.clone() }),
        });
        let old = |t: &Instant| now.saturating_duration_since(*t) > RATE_WINDOW;
        self.arrivals.push_back(now);
        while self.arrivals.front().is_some_and(old) {
            self.arrivals.pop_front();
        }
        self.presents.push_back((now, frame.seq));
        while self.presents.front().is_some_and(|(t, _)| old(t)) {
            self.presents.pop_front();
        }
        self.since = Some(now);
    }

    /// The pane draws this picture now: [`Picture::pump`] keeps taking
    /// its frames for [`SHOWN_FOR`] after the last call, so the game's
    /// copier never sees an unread frame while the pane is on screen.
    /// Back on screen after a hide (a tab switch, the window put away), the
    /// rate windows start again: the frames not taken while hidden are not
    /// drops, and the present count's jump is not a rate.
    pub fn show(&mut self, now: Instant) {
        if !self.is_shown(now) {
            self.arrivals.clear();
            self.drops.clear();
            self.presents.clear();
            // The frames the game published while hidden were never asked
            // for: the next frame's gap is not counted.
            self.skip_gap = true;
            self.rates_from = Some(now);
            self.hitches = 0;
            self.hitch_max = Duration::ZERO;
        }
        self.shown = Some(now);
    }

    /// Whether the pane showed this picture within [`SHOWN_FOR`].
    pub fn is_shown(&self, now: Instant) -> bool {
        self.shown.is_some_and(|t| now.saturating_duration_since(t) <= SHOWN_FOR)
    }

    /// Takes the newest frame while the pane is shown, whatever the UI is
    /// doing (the event loop calls it every turn). Returns whether a new
    /// frame was taken.
    pub fn pump(&mut self, now: Instant) -> bool {
        self.is_shown(now) && self.poll(now)
    }

    /// A camera or an input went to the game at `now`: the next frame the
    /// game draws after it arrived measures [`Stats::input_to_photon_ms`].
    pub fn note_input(&mut self, now: Instant) {
        self.last_input = Some(now);
        let newest = match self.source.as_ref() {
            Some(Source::Ring(r)) => r.newest(),
            Some(Source::Surface(s)) => s.block.newest(),
            None => self.last_number,
        };
        // The frame being drawn as the call lands may predate it: the
        // one after is the first the input can be in.
        self.sent.get_or_insert((now, newest.max(self.last_number)));
    }

    /// No input for [`REST_AFTER`] and the game's tick still: the World
    /// may be drawn at a low rate. Any input ends it at once.
    pub fn at_rest(&self, now: Instant) -> bool {
        let quiet = |t: Option<Instant>| t.is_none_or(|t| now.saturating_duration_since(t) >= REST_AFTER);
        self.frame.is_some() && quiet(self.last_input) && quiet(self.tick_moved)
    }

    /// This picture's identity ([`Frame::rev`] counts within it).
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Opens the picture of the game at `endpoint`, on a connection and a
    /// thread of its own: shared surfaces first where there are any, else (or when
    /// the game refuses them) the ring. The answer is read by
    /// [`Picture::poll`].
    pub fn open(endpoint: Endpoint) -> Picture {
        let first = if wants_surface() { Transport::Surface } else { Transport::Ring };
        Picture::open_as(endpoint, first)
    }

    fn open_as(endpoint: Endpoint, first: Transport) -> Picture {
        if let Endpoint::Tcp(_) = endpoint {
            return Picture::failed(
                "a game over tcp:// sends its picture as JPEG frames on the socket, which ick does not decode yet",
            );
        }
        let mut picture = Picture::empty(Shared::default());
        picture.endpoint = Some(endpoint.clone());
        let shared = Arc::clone(&picture.shared);
        let started = std::thread::Builder::new()
            .name("h2studio-picture".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || {
                    let result = run(&endpoint, &shared, first);
                    let mut s = lock(&shared);
                    s.shutdown = None;
                    if !s.stopped
                        && let Err(why) = result
                    {
                        s.failed = Some(why);
                    }
                }
            });
        if let Err(e) = started {
            lock(&shared).failed = Some(e.to_string());
        }
        picture
    }

    /// A picture that failed before it began.
    pub fn failed(why: impl Into<String>) -> Picture {
        Picture::empty(Shared {
            failed: Some(why.into()),
            ..Shared::default()
        })
    }

    /// A picture over a ring already mapped, with no connection: the
    /// tests' fake game writes the ring itself.
    pub fn with_ring(ring: Ring, opened: Opened, now: Instant) -> Picture {
        let mut picture = Picture::empty(Shared {
            opened: Some(opened),
            ..Shared::default()
        });
        picture.source = Some(Source::Ring(ring));
        picture.since = Some(now);
        picture
    }

    /// A picture over a surface block already mapped, with no connection:
    /// the tests' fake game writes the block and the surfaces itself.
    pub fn with_surfaces(block: SurfaceBlock, opened: Opened, now: Instant) -> Picture {
        let mut picture = Picture::empty(Shared {
            opened: Some(opened),
            ..Shared::default()
        });
        picture.source = Some(Source::Surface(Surfaces::new(block)));
        picture.since = Some(now);
        picture
    }

    /// A picture holding `frame` and nothing behind it (the frame shots).
    #[cfg(test)]
    pub fn still(frame: Frame) -> Picture {
        let mut picture = Picture::empty(Shared::default());
        picture.frame = Some(frame);
        picture.taken = 1;
        picture
    }

    /// Whether this picture is over and a new one should be opened (the
    /// game closed it, or its connection broke).
    pub fn dead(&self) -> bool {
        matches!(
            self.state(Instant::now()),
            State::Closed | State::Failed(_)
        )
    }

    /// The panel could not draw the surface frame it was given (Metal
    /// refused the surface as a texture): the next poll opens the ring.
    pub fn import_failed(&self, why: impl Into<String>) {
        let mut failed = self.import_failed.lock().unwrap_or_else(|e| e.into_inner());
        failed.get_or_insert_with(|| why.into());
    }

    /// Gives up the surfaces for the ring, once, saying why on stderr.
    fn fall_back(&mut self, why: String) {
        eprintln!("studio: the game's picture comes through the ring, not shared surfaces: {why}");
        // The last surface frame stays on show until the ring's first, as
        // its pixels on the CPU (its surface goes with the old source).
        let frame = self.frame.take().and_then(|mut frame| {
            if frame.surface.is_some() {
                frame.rgba = surface_pixels(&frame)?;
                frame.surface = None;
            }
            Some(frame)
        });
        match self.endpoint.clone() {
            Some(endpoint) => {
                let mut ring = Picture::open_as(endpoint, Transport::Ring);
                ring.fell_back = Some(why);
                ring.frame = frame;
                *self = ring;
            }
            None => {
                // A test's picture with no game behind it.
                self.source = None;
                self.source_failed = Some(why.clone());
                self.fell_back = Some(why);
                self.frame = frame;
            }
        }
    }

    /// Takes the newest frame the game has published since the last one, if
    /// any. Returns whether a new frame was taken.
    pub fn poll(&mut self, now: Instant) -> bool {
        let failed = self.import_failed.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(why) = failed {
            self.fall_back(why);
        }
        self.map_source(now);
        let taken = match self.source.as_mut() {
            None => return false,
            Some(Source::Ring(ring)) => {
                if ring.newest() <= self.last_number {
                    return false;
                }
                let Some(meta) = ring.read_newest(&mut self.scratch) else {
                    return false;
                };
                let mut rgba = std::mem::take(&mut self.scratch);
                if let Some(old) = self.frame.take() {
                    // Keep the old frame's allocation for the next read.
                    self.scratch = old.rgba;
                }
                rgba.truncate(meta.width as usize * meta.height as usize * 4);
                (meta.frame, meta.width, meta.height, meta.tick, meta.present, meta.camera, rgba, None)
            }
            Some(Source::Surface(surfaces)) => {
                surfaces.release_overdue(now);
                let Some(taken) = surfaces.block.take_newest(self.last_number) else {
                    return false;
                };
                match surfaces.pair_of(taken.meta.generation) {
                    Ok(Some(pair)) => {
                        surfaces.show(taken.slot, now);
                        let m = taken.meta;
                        let surface = SurfaceFrame { pair, slot: taken.slot };
                        (m.frame, m.width, m.height, m.tick, m.present, m.camera, Vec::new(), Some(surface))
                    }
                    Ok(None) => {
                        surfaces.block.release(taken.slot);
                        return false;
                    }
                    Err(why) => {
                        surfaces.block.release(taken.slot);
                        self.fall_back(why);
                        return false;
                    }
                }
            }
        };
        let (number, width, height, tick, present, camera, rgba, surface) = taken;
        if number <= self.last_number {
            return false;
        }
        let skip = std::mem::take(&mut self.skip_gap);
        if let Some(before) = self.last_taken.filter(|_| !skip) {
            let gap = now.saturating_duration_since(before);
            self.gap = Some(gap);
            // The user moved (a camera or input went) and no frame came.
            if gap >= HITCH && self.last_input.is_some_and(|t| t >= before) {
                self.hitches += 1;
                self.hitch_max = self.hitch_max.max(gap);
            }
        }
        self.last_taken = Some(now);
        if !skip && self.last_number > 0 && number > self.last_number + 1 {
            let gap = number - self.last_number - 1;
            self.dropped += gap;
            self.drops.push_back((now, gap));
        }
        while self.drops.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) > RATE_WINDOW) {
            self.drops.pop_front();
        }
        self.last_number = number;
        self.taken += 1;
        if self.frame.as_ref().map(|f| f.tick) != Some(tick) {
            self.tick_moved = Some(now);
        }
        self.frame = Some(Frame {
            camera,
            width,
            height,
            rgba,
            number,
            tick,
            present,
            rev: self.taken,
            surface,
            own: None,
        });
        self.arrivals.push_back(now);
        self.presents.push_back((now, present));
        while self.presents.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) > RATE_WINDOW) {
            self.presents.pop_front();
        }
        if let Some((t, newest)) = self.sent
            && number > newest + 1
        {
            self.latency_ms = Some(now.saturating_duration_since(t).as_secs_f64() * 1000.0);
            self.sent = None;
        }
        while self
            .arrivals
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > RATE_WINDOW)
        {
            self.arrivals.pop_front();
        }
        self.since = Some(now);
        true
    }

    /// Whether surface slots wait to go back to the game: their release
    /// runs in a GPU-done callback, which wgpu runs only when the device is
    /// polled. Polled every loop turn while this holds (`main.rs`), a slot
    /// goes back as soon as the frame that drew it is done; left to the next
    /// submit, the game waited a frame or two for each slot and the picture
    /// ran near 25 fps with two slots.
    pub fn releases_pending(&self) -> bool {
        matches!(self.source, Some(Source::Surface(_)))
    }

    /// Studio's frame that drew the picture is submitted: the surface
    /// slots it no longer shows are released once `queue` has finished
    /// the work submitted so far.
    pub fn after_submit(&mut self, queue: &wgpu::Queue) {
        let Some((block, slots)) = self.submitted() else { return };
        queue.on_submitted_work_done(move || {
            for slot in slots {
                block.release(slot);
            }
        });
    }

    /// A GPU submission came: the shown slot is sampled by it from now on,
    /// and the slots waiting for the GPU (with the block to release them
    /// in) are handed over, if any.
    fn submitted(&mut self) -> Option<(Arc<SurfaceBlock>, Vec<usize>)> {
        let Some(Source::Surface(surfaces)) = self.source.as_mut() else { return None };
        surfaces.drawn = surfaces.held.is_some();
        if surfaces.releasing.is_empty() {
            return None;
        }
        surfaces.releasing_since = None;
        Some((Arc::clone(&surfaces.block), std::mem::take(&mut surfaces.releasing)))
    }

    /// Maps the ring or the surface block once the game has answered.
    fn map_source(&mut self, now: Instant) {
        if self.source.is_some() || self.source_failed.is_some() {
            return;
        }
        let opened = lock(&self.shared).opened.clone();
        let Some(opened) = opened else { return };
        let mapped = match (opened.transport, &opened.path) {
            (Transport::Ring, Some(path)) => Ring::open(path)
                .map(Source::Ring)
                .map_err(|e| format!("mapping the picture ring {}: {e}", path.display())),
            (Transport::Surface, Some(path)) => SurfaceBlock::open(path)
                .map(|b| Source::Surface(Surfaces::new(b)))
                .map_err(|e| format!("mapping the picture surface block {}: {e}", path.display())),
            (Transport::Ring | Transport::Surface, None) => {
                Err("the game opened a picture with no path".to_owned())
            }
            (Transport::Stream, _) => Err("the game opened a stream, not a ring".to_owned()),
        };
        match mapped {
            Ok(source) => {
                self.source = Some(source);
                self.since = Some(now);
            }
            Err(why) if opened.transport == Transport::Surface => self.fall_back(why),
            Err(why) => self.source_failed = Some(why),
        }
    }

    /// The newest frame taken.
    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    fn closed(&self) -> bool {
        match &self.source {
            Some(Source::Ring(ring)) => ring.closed(),
            Some(Source::Surface(s)) => s.block.closed(),
            None => false,
        }
    }

    pub fn state(&self, now: Instant) -> State {
        if let Some(why) = &self.source_failed {
            return State::Failed(why.clone());
        }
        if self.own {
            return if self.frame.is_some() { State::Open } else { State::Connecting };
        }
        // A game that closed the picture then dropped the connection is
        // closed, not broken.
        if self.closed() {
            return State::Closed;
        }
        let (failed, opened) = {
            let s = lock(&self.shared);
            (s.failed.clone(), s.opened.is_some())
        };
        if let Some(why) = failed {
            return State::Failed(why);
        }
        if !opened || self.source.is_none() {
            return State::Connecting;
        }
        match self.since {
            Some(t) if now.saturating_duration_since(t) > STALL => State::Stalled,
            _ => State::Open,
        }
    }

    /// The game's id for this subscription (`render.picture.open`'s `id`),
    /// once it answered. One per session: moving the panel between the
    /// dock and the Game window keeps it.
    pub fn stream(&self) -> Option<u64> {
        lock(&self.shared).opened.as_ref().map(|o| o.id)
    }

    pub fn stats(&self, now: Instant) -> Stats {
        let s = lock(&self.shared);
        let asked_fps = s.opened.as_ref().map(|o| o.fps);
        let transport = s.opened.as_ref().map(|o| o.transport);
        let refused = s.surface_refused.clone();
        let events = s.events;
        drop(s);
        let recent = self
            .arrivals
            .iter()
            .filter(|t| now.saturating_duration_since(**t) <= RATE_WINDOW)
            .count();
        Stats {
            state: self.state(now),
            transport,
            fell_back: self.fell_back.clone().or(refused),
            size: self.frame.as_ref().map(|f| [f.width, f.height]),
            asked_fps,
            frames: self.taken,
            dropped: self.dropped,
            dropped_per_s: self
                .drops
                .iter()
                .filter(|(t, _)| now.saturating_duration_since(*t) <= RATE_WINDOW)
                .map(|(_, n)| n)
                .sum(),
            fps: recent as f64 / RATE_WINDOW.as_secs_f64(),
            age: self.since.map(|t| now.saturating_duration_since(t)),
            tick: self.frame.as_ref().and_then(|f| f.tick),
            events,
            game_fps: self.game_fps(),
            input_to_photon_ms: self.latency_ms,
            hitches: self.hitches,
            hitch_max_ms: self.hitch_max.as_millis() as u64,
            gap_ms: self.gap.map(|g| g.as_millis() as u64),
            measuring: self.rates_from.is_none_or(|t| now.saturating_duration_since(t) < RATE_WINDOW),
        }
    }

    /// Frames a second the game presented over the window: the present
    /// count's rise over the time between the first and last frame taken.
    fn game_fps(&self) -> f64 {
        match (self.presents.front(), self.presents.back()) {
            (Some((t0, p0)), Some((t1, p1))) if t1 > t0 => {
                p1.saturating_sub(*p0) as f64 / t1.saturating_duration_since(*t0).as_secs_f64()
            }
            _ => 0.0,
        }
    }

    /// The newest frame with its pixels on the CPU (a PNG), taking a newer
    /// one first. A surface frame's pixels are read from its held surface,
    /// and those of one ick drew from the GPU, which is waited for.
    pub fn snapshot(&mut self, now: Instant) -> Option<&Frame> {
        self.poll(now);
        let frame = self.frame.as_mut()?;
        if frame.rgba.is_empty()
            && let Some(own) = &frame.own
        {
            let size = (frame.width, frame.height);
            match gfx::readback::try_read_texture(&own.ctx, &own.texture, wgpu::TextureAspect::All, 4, size) {
                Ok(rgba) => frame.rgba = rgba,
                Err(why) => {
                    eprintln!("studio: the level's picture was not read: {why}");
                    return None;
                }
            }
        }
        if frame.rgba.is_empty() && frame.surface.is_some() {
            match surface_pixels(frame) {
                Some(rgba) => frame.rgba = rgba,
                // On Windows a surface nobody drew is not open, and only a
                // device opens it: the ring has pixels for a still.
                None => self.import_failed("its pixels cannot be read here"),
            }
        }
        self.frame.as_ref()
    }
}

/// A surface frame's pixels, read on the CPU while its slot is held.
fn surface_pixels(frame: &Frame) -> Option<Vec<u8>> {
    let surface = frame.surface.as_ref()?;
    #[cfg(any(target_os = "macos", windows))]
    {
        let rgba = surface.pair.surfaces[surface.slot].read_rgba().ok()?;
        (rgba.len() == frame.width as usize * frame.height as usize * 4).then_some(rgba)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = surface;
        None
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // The game removes the picture's file when this connection drops.
        let mut s = lock(&self.shared);
        s.stopped = true;
        if let Some(handle) = s.shutdown.take() {
            let _ = handle.shutdown();
        }
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// What to ask for after the game refused `asked`: the
/// ring after a refused surface (an older game, or one that shares none),
/// nothing after a refused ring.
pub(crate) fn after_refusal(asked: Transport) -> Option<Transport> {
    (asked == Transport::Surface).then_some(Transport::Ring)
}

/// The refresh rate of the display Studio's window is on, in Hz (0:
/// unknown).
static DISPLAY_HZ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Studio's window is on a display of `hz`: a surface picture opened
/// after this asks the game for no more frames a second.
pub fn set_display_hz(hz: u32) {
    DISPLAY_HZ.store(hz, std::sync::atomic::Ordering::Relaxed);
}

pub(super) fn display_hz() -> Option<u32> {
    let hz = DISPLAY_HZ.load(std::sync::atomic::Ordering::Relaxed);
    (1..=wire::SURFACE_FPS).contains(&hz).then_some(hz)
}

/// The connection's thread: open the picture, then drain its events.
fn run(endpoint: &Endpoint, shared: &Mutex<Shared>, first: Transport) -> Result<(), String> {
    let mut client = Client::connect_with_timeout(endpoint, Some(OPEN_TIMEOUT))
        .map_err(|e| format!("connecting to {endpoint}: {e}"))?;
    client
        .set_timeout(Some(OPEN_TIMEOUT))
        .map_err(|e| e.to_string())?;
    {
        let mut s = lock(shared);
        if s.stopped {
            return Ok(());
        }
        s.shutdown = Some(client.shutdown_handle().map_err(|e| e.to_string())?);
    }
    let mut asked = first;
    let opened = loop {
        // A surface is copied no faster than the window's display shows
        // it: frames beyond that are drawn for nobody and counted dropped.
        let fps = (asked == Transport::Surface).then(display_hz).flatten();
        let params = OpenParams {
            transport: Some(asked),
            fps,
            ..OpenParams::default()
        };
        let reply = client.call(
            wire::OPEN,
            serde_json::to_value(&params).map_err(|e| e.to_string())?,
        );
        match reply {
            Ok(reply) => {
                break serde_json::from_value::<Opened>(reply)
                    .map_err(|e| format!("{}'s reply: {e}", wire::OPEN))?;
            }
            // No answer is a busy game (a load, a world reload), not a
            // refusal of the surface: the picture is opened again, surface
            // first, once it answers (`Play::drive_picture`).
            Err(e) if e.is_timeout() => {
                return Err(format!("{}: no answer in {OPEN_TIMEOUT:?}; the game is busy", wire::OPEN));
            }
            Err(agent_proto::CallError::Rpc(e)) if e.code == agent_proto::code::LOADING => {
                return Err(format!("{}: {e}", wire::OPEN));
            }
            Err(e) => match after_refusal(asked) {
                Some(next) => {
                    lock(shared).surface_refused = Some(e.to_string());
                    asked = next;
                }
                None => return Err(format!("{}: {e}", wire::OPEN)),
            },
        }
    };
    #[cfg(all(test, target_os = "macos"))]
    { lock(shared).opened_at = Some(Instant::now()); }
    lock(shared).opened = Some(opened);
    // A game is quiet when nobody reads, and a paused one may be quiet for
    // good: the drain waits as long as it takes. Dropping the picture shuts
    // the connection down.
    client.set_timeout(None).map_err(|e| e.to_string())?;
    loop {
        match client.next_event() {
            Ok(agent_proto::Event::Picture(_event)) => {
                let mut s = lock(shared);
                s.events += 1;
                #[cfg(all(test, target_os = "macos"))]
                if let Some(start) = s.opened_at {
                    let copy = start + Duration::from_secs_f64(_event.time_ms / 1000.);
                    if s.events_at.len() >= 512 {
                        s.events_at.pop_front();
                    }
                    s.events_at.push_back((_event.frame, copy, Instant::now()));
                }
            }
            Ok(_) => {}
            Err(e) => return Err(format!("the picture's connection: {e}")),
        }
    }
}

#[cfg(test)]
mod tests;
