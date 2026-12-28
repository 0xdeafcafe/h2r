//! `render.picture`: the game's presented frames for a client to show
//! (docs/extensions/agent/agent-api.md, "Picture feed"; docs/apps/studio/game-view.md).
//!
//! [`Pictures`] holds the open pictures. A worker thread, started with the
//! first and gone with the last, reads the newest presented frame back
//! through a [`FrameFeed`] (the window shell's readback, attached at
//! [`agent_proto::picture::hub`]) when some picture is due, scales it to
//! each picture's width and hands it on: into a ring's next slot, with a
//! `picture` event to the connection that opened it, or as a JPEG onto a
//! stream's binary queue. Nothing here runs on the game thread except
//! opening, closing and the stamp.
//!
//! A surface picture is not read back: its [`SurfaceWriter`] copies the
//! newest frame on the GPU into the pair's free surface and the worker
//! publishes it in the picture's block ([`agent_proto::picture_surface`]).
//! A frame the reader holds both surfaces for is skipped.
//!
//! The idle skip: a ring or surface whose newest frame stays unread for
//! [`IDLE_AFTER`] gets no frames, and a stream whose queue is full gets
//! none, so a client that stops reading costs the game no readbacks.
//! When nothing is due the worker reads nothing. A stream opened with
//! `asked` gets one frame for each line its reader sends ([`Pictures::asks`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use timeline::host_clock::Instant;

use agent_proto::picture::{
    self as wire, Grabbed, Opened, PictureEvent, Ring, SlotMeta, Transport,
};
pub use agent_proto::picture::{fit, scale_rgba};
use agent_proto::picture_surface::{SurfaceBlock, SurfaceMeta, SurfaceWriter};
use agent_proto::{Notification, RpcError, code};

use crate::ConnId;
use crate::live::{FramesTx, Sent};

mod record;
use record::{Recorder, SinkFactory};

/// A ring whose newest frame nobody took for this long gets no more
/// until it is read.
pub const IDLE_AFTER: Duration = Duration::from_secs(1);
/// Stream frames in flight to the socket writer at most.
pub(crate) const STREAM_QUEUE: usize = 3;
const JPEG_QUALITY: u8 = 75;
/// How long the worker waits when the source has no new frame yet.
const NO_FRAME_POLL: Duration = Duration::from_millis(2);
/// How long the worker waits after the source failed.
const FAILED_POLL: Duration = Duration::from_millis(100);
/// How often an idle picture is looked at again.
const IDLE_POLL: Duration = Duration::from_millis(50);

/// Where frames come from.
pub trait FrameFeed: Send + Sync {
    /// `Err` when there is no source to open a picture on.
    fn ready(&self) -> Result<(), String>;
    /// The newest presented frame unless it is `after` ([`Grabbed::seq`]).
    fn grab(&self, after: Option<u64>) -> Result<Option<Grabbed>, String>;
    /// The same for pictures `width` wide at most: a source that gives the
    /// frame smaller for less does ([`wire::Grab`]).
    fn grab_for(&self, after: Option<u64>, _width: u32) -> Result<Option<Grabbed>, String> {
        self.grab(after)
    }
    /// The source's handoff counters, when it reports them.
    fn handoff(&self) -> Option<wire::Handoff> {
        None
    }
    /// A writer for a new surface picture, or why this game shares no
    /// GPU surfaces.
    fn surface_writer(&self) -> Result<Box<dyn SurfaceWriter>, String> {
        Err(agent_proto::picture_surface::NO_SURFACE.into())
    }
}

/// The stages a readback's time is summed by (`render.picture.status`,
/// `timing`): the whole grab, then inside it the copy's submit, the wait
/// for the GPU and the copy out of the mapping, and the CPU scale after.
#[derive(Clone, Copy)]
enum Timing {
    Grab,
    Submit,
    Wait,
    Copy,
    Scale,
}

/// The process's frame source: the hub the window shell attaches to.
struct HubFeed;

impl FrameFeed for HubFeed {
    fn ready(&self) -> Result<(), String> {
        if wire::hub().attached() {
            Ok(())
        } else {
            Err(wire::NO_SOURCE.into())
        }
    }

    fn grab(&self, after: Option<u64>) -> Result<Option<Grabbed>, String> {
        self.grab_for(after, u32::MAX)
    }

    fn grab_for(&self, after: Option<u64>, width: u32) -> Result<Option<Grabbed>, String> {
        wire::hub().grab(after, width)
    }

    fn handoff(&self) -> Option<wire::Handoff> {
        wire::hub().handoff()
    }

    fn surface_writer(&self) -> Result<Box<dyn SurfaceWriter>, String> {
        wire::hub().surface_writer()
    }
}

/// Queues one JSON line for the opening connection; `false` when its
/// queue is full (the event is dropped; the frame is still in the ring).
pub(crate) type EventSink = Box<dyn Fn(String) -> bool + Send + Sync>;

enum Out {
    Ring {
        ring: Ring,
        path: PathBuf,
        events: Option<EventSink>,
    },
    Stream(FramesTx),
    Surface {
        block: SurfaceBlock,
        path: PathBuf,
        events: Option<EventSink>,
        writer: Mutex<Box<dyn SurfaceWriter>>,
    },
}

struct Entry {
    conn: ConnId,
    width: u32,
    interval: Duration,
    out: Arc<Out>,
    /// Frames go out once the reply has (ordering on the connection).
    started: bool,
    opened: Instant,
    next_due: Instant,
    frame: u64,
    /// The ring's read acknowledgement as last seen, and when it moved.
    read_seen: u64,
    read_moved: Instant,
    events_dropped: u64,
    /// A surface's: the source's number of the newest frame copied, and
    /// the pair it went to.
    last_seq: Option<u64>,
    generation: u64,
    /// For a stream whose frames are asked for: whether one is.
    asked: Option<bool>,
}

impl Entry {
    /// Skipped: a ring unread for [`IDLE_AFTER`], a full stream queue, a
    /// stream whose reader asked for no more.
    fn idle(&mut self, now: Instant) -> bool {
        if self.asked == Some(false) {
            return true;
        }
        let read = match &*self.out {
            Out::Ring { ring, .. } => ring.read_ack(),
            Out::Surface { block, .. } => block.read_ack(),
            Out::Stream(tx) => return tx.queued() >= STREAM_QUEUE as u64,
        };
        if read != self.read_seen {
            self.read_seen = read;
            self.read_moved = now;
        }
        self.frame > read && now.saturating_duration_since(self.read_moved) >= IDLE_AFTER
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        match self {
            Out::Ring { ring, path, .. } => {
                ring.mark_closed();
                let _ = std::fs::remove_file(&*path);
            }
            Out::Stream(tx) => tx.close(),
            Out::Surface { block, path, .. } => {
                block.mark_closed();
                let _ = std::fs::remove_file(&*path);
            }
        }
    }
}

#[derive(Default)]
struct Inner {
    next_id: u64,
    open: BTreeMap<u64, Entry>,
    /// The source's number of the newest frame read back.
    last_seq: Option<u64>,
    /// Something changed since the worker last looked.
    nudged: bool,
    worker: bool,
    error: Option<String>,
    /// The live recording (`render.record`), and the newest finished one.
    record: Option<Recorder>,
    last_record: Option<wire::RecordStatus>,
    next_record_id: u64,
}

/// What one pass of the worker did ([`Pictures::pump`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pump {
    /// No picture is open.
    Closed,
    /// Nothing due before this instant.
    Wait(Instant),
    /// Pictures were due but the source has no frame newer than the last.
    NoFrame,
    /// The source failed.
    Failed(String),
    /// A frame went to this many pictures.
    Published(usize),
}

/// The open pictures. One per [`crate::Agent`]; tests make their own.
pub struct Pictures {
    feed: Arc<dyn FrameFeed>,
    dir: PathBuf,
    /// Where recordings go, a folder each.
    records: PathBuf,
    /// Run a worker thread (tests drive [`Pictures::pump`] themselves).
    worker: bool,
    inner: Mutex<Inner>,
    wake: Condvar,
    /// The game's tick (`u64::MAX`: none) and presents, for the stamps.
    tick: AtomicU64,
    present: AtomicU64,
    /// Frames read back from the source.
    readbacks: AtomicU64,
    /// Frames copied into surfaces on the GPU.
    surface_copies: AtomicU64,
    /// Where the readbacks' time went, summed in microseconds
    /// ([`Timing`]'s order), and how many frames were scaled.
    timing: [AtomicU64; 5],
    scales: AtomicU64,
    /// Makes a recording's sink ([`record::open_sink`]; a test's fake).
    sinks: SinkFactory,
}

impl Default for Pictures {
    fn default() -> Self {
        // Recordings sit under the frames directory, which `h2 lab` relays
        // (`relay_shots`), beside what `render.capture` writes.
        Pictures {
            records: agent_proto::cache_dir().join("frames").join("records"),
            ..Pictures::new(
                Arc::new(HubFeed),
                agent_proto::cache_dir().join("pictures"),
                true,
            )
        }
    }
}

impl Pictures {
    /// Pictures reading `feed`, keeping ring files in `dir` and recordings
    /// in `dir/records`.
    pub fn new(feed: Arc<dyn FrameFeed>, dir: PathBuf, worker: bool) -> Pictures {
        Pictures {
            feed,
            records: dir.join("records"),
            dir,
            worker,
            inner: Mutex::new(Inner::default()),
            wake: Condvar::new(),
            tick: AtomicU64::new(u64::MAX),
            present: AtomicU64::new(0),
            readbacks: AtomicU64::new(0),
            surface_copies: AtomicU64::new(0),
            timing: Default::default(),
            scales: AtomicU64::new(0),
            sinks: Box::new(record::open_sink),
        }
    }

    /// These pictures with their recordings written through `sinks`.
    #[cfg(test)]
    fn with_sinks(mut self, sinks: SinkFactory) -> Pictures {
        self.sinks = sinks;
        self
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The game's stamp for the next frames (the game thread, each tick).
    pub fn stamp(&self, tick: Option<u64>, present: u64) {
        self.tick.store(tick.unwrap_or(u64::MAX), Ordering::Relaxed);
        self.present.store(present, Ordering::Relaxed);
    }

    /// Frames read back from the source so far.
    pub fn readbacks(&self) -> u64 {
        self.readbacks.load(Ordering::Relaxed)
    }

    /// Frames copied into surfaces so far.
    pub fn surface_copies(&self) -> u64 {
        self.surface_copies.load(Ordering::Relaxed)
    }

    /// Pictures open.
    pub fn count(&self) -> usize {
        self.lock().open.len()
    }

    /// Opens a ring for `conn`. Its frames start at [`Pictures::start`].
    pub(crate) fn open_ring(
        self: &Arc<Self>,
        conn: ConnId,
        params: &wire::OpenParams,
        events: Option<EventSink>,
    ) -> Result<Opened, RpcError> {
        self.open(conn, params, Transport::Ring, |path, width| {
            let ring = Ring::create(path, (width, width)).map_err(|e| {
                RpcError::new(
                    code::UNAVAILABLE,
                    format!("creating {}: {e}", path.display()),
                )
            })?;
            Ok(Out::Ring {
                ring,
                path: path.to_owned(),
                events,
            })
        })
    }

    /// Opens a pair of shared GPU surfaces for `conn`, refused with
    /// `UNAVAILABLE` when the game shares none (the client opens a ring).
    /// Its frames start at [`Pictures::start`].
    pub(crate) fn open_surface(
        self: &Arc<Self>,
        conn: ConnId,
        params: &wire::OpenParams,
        events: Option<EventSink>,
    ) -> Result<Opened, RpcError> {
        let writer = self
            .feed
            .surface_writer()
            .map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
        self.open(conn, params, Transport::Surface, |path, _| {
            let block = SurfaceBlock::create(path).map_err(|e| {
                RpcError::new(code::UNAVAILABLE, format!("creating {}: {e}", path.display()))
            })?;
            Ok(Out::Surface {
                block,
                path: path.to_owned(),
                events,
                writer: Mutex::new(writer),
            })
        })
    }

    /// Opens a stream for `conn` onto `tx`. Its frames start at
    /// [`Pictures::start`].
    pub(crate) fn open_stream(
        self: &Arc<Self>,
        conn: ConnId,
        params: &wire::OpenParams,
        tx: FramesTx,
    ) -> Result<Opened, RpcError> {
        self.open(conn, params, Transport::Stream, |_, _| Ok(Out::Stream(tx)))
    }

    fn open(
        self: &Arc<Self>,
        conn: ConnId,
        params: &wire::OpenParams,
        transport: Transport,
        make: impl FnOnce(&Path, u32) -> Result<Out, RpcError>,
    ) -> Result<Opened, RpcError> {
        let (width, fps, asked) = params
            .resolve()
            .map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
        debug_assert_eq!(asked, transport);
        self.feed
            .ready()
            .map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
        let mut inner = self.lock();
        inner.next_id += 1;
        let id = inner.next_id;
        let path = match transport {
            Transport::Ring | Transport::Surface => {
                agent_proto::picture::files_dir(&self.dir).map_err(|e| {
                    RpcError::new(
                        code::UNAVAILABLE,
                        format!("creating {}: {e}", self.dir.display()),
                    )
                })?;
                let ext = if transport == Transport::Ring { "rgba" } else { "surf" };
                Some(
                    self.dir
                        .join(format!("picture-{}-{id}.{ext}", timeline::process_id())),
                )
            }
            Transport::Stream => None,
        };
        let out = make(path.as_deref().unwrap_or(Path::new("")), width)?;
        let now = Instant::now();
        inner.open.insert(
            id,
            Entry {
                conn,
                width,
                interval: Duration::from_secs(1) / fps,
                out: Arc::new(out),
                started: false,
                opened: now,
                next_due: now,
                frame: 0,
                read_seen: 0,
                read_moved: now,
                events_dropped: 0,
                last_seq: None,
                generation: 0,
                asked: params.asked.unwrap_or(false).then_some(false),
            },
        );
        Ok(Opened {
            id,
            transport,
            path,
            size: if transport == Transport::Surface { [0, 0] } else { [width, width] },
            format: match transport {
                Transport::Ring | Transport::Surface => "rgba8",
                Transport::Stream => "jpeg",
            }
            .into(),
            fps,
        })
    }

    /// The reply went out: frames may follow. Starts the worker.
    pub(crate) fn start(self: &Arc<Self>, id: u64) {
        let mut inner = self.lock();
        let now = Instant::now();
        if let Some(e) = inner.open.get_mut(&id) {
            e.started = true;
            e.opened = now;
            e.next_due = now;
            e.read_moved = now;
        }
        // A game that stands still presents nothing newer: whoever comes to
        // it sees the frame that is there.
        inner.last_seq = None;
        inner.nudged = true;
        self.ensure_worker(&mut inner);
        drop(inner);
        self.wake.notify_all();
    }

    /// The reader of `conn`'s stream takes one more frame. A stream that
    /// sends by itself ([`wire::OpenParams::asked`]) takes no notice.
    pub(crate) fn asks(&self, conn: ConnId) {
        let mut inner = self.lock();
        for e in inner.open.values_mut().filter(|e| e.conn == conn) {
            e.asked = e.asked.map(|_| true);
        }
        inner.nudged = true;
        drop(inner);
        self.wake.notify_all();
    }

    /// Starts the worker thread when there is none.
    fn ensure_worker(self: &Arc<Self>, inner: &mut Inner) {
        if self.worker && !inner.worker {
            inner.worker = true;
            let me = Arc::clone(self);
            let spawned = std::thread::Builder::new()
                .name("agent-picture".into())
                .spawn(move || me.run());
            if spawned.is_err() {
                inner.worker = false;
                inner.error = Some("could not start the picture worker".into());
            }
        }
    }

    /// Starts recording the presented picture (`render.record.start`).
    /// The video's size is fixed by the newest frame now.
    pub(crate) fn record_start(
        self: &Arc<Self>,
        params: &wire::RecordParams,
    ) -> Result<wire::RecordStarted, RpcError> {
        let (fps, width) = params
            .resolve()
            .map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
        self.retire_failed_recording();
        if self.lock().record.is_some() {
            return Err(busy());
        }
        self.feed
            .ready()
            .map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
        let src = match self.feed.grab(None) {
            Ok(Some(g)) => g.size,
            Ok(None) => return Err(RpcError::new(code::UNAVAILABLE, "no frame has been presented yet")),
            Err(e) => return Err(RpcError::new(code::UNAVAILABLE, e)),
        };
        let size = record::even_fit(src, width);
        let root = self.records.clone();
        std::fs::create_dir_all(&root).map_err(|e| {
            RpcError::new(code::UNAVAILABLE, format!("creating {}: {e}", root.display()))
        })?;
        let mut inner = self.lock();
        if inner.record.is_some() {
            return Err(busy());
        }
        let (id, dir) = match &params.name {
            Some(name) => {
                inner.next_record_id += 1;
                (inner.next_record_id, root.join(name))
            }
            // A default name skips the folders an earlier run left.
            None => loop {
                inner.next_record_id += 1;
                let dir = root.join(format!("rec-{}", inner.next_record_id));
                if !dir.exists() {
                    break (inner.next_record_id, dir);
                }
            },
        };
        let recorder = Recorder::start(id, &dir, fps, size, &self.sinks, Instant::now())
            .map_err(|e| {
                let code = if e.kind() == std::io::ErrorKind::AlreadyExists {
                    code::INVALID_PARAMS
                } else {
                    code::UNAVAILABLE
                };
                RpcError::new(code, format!("starting a recording in {}: {e}", dir.display()))
            })?;
        let started = wire::RecordStarted {
            id,
            path: dir,
            fps,
            width: size.0,
            height: size.1,
            encoder: recorder.encoder.into(),
        };
        inner.record = Some(recorder);
        self.ensure_worker(&mut inner);
        drop(inner);
        self.wake.notify_all();
        Ok(started)
    }

    /// `render.record.status`: the live recording, else the newest finished.
    pub(crate) fn record_status(&self) -> wire::RecordStatus {
        self.retire_failed_recording();
        let inner = self.lock();
        match (&inner.record, &inner.last_record) {
            (Some(r), _) => r.status(),
            (None, Some(last)) => last.clone(),
            (None, None) => wire::RecordStatus {
                recording: false,
                id: None,
                path: None,
                frames: 0,
                dropped: 0,
                seconds: 0.0,
                encoder: None,
                error: None,
            },
        }
    }

    /// `render.record.stop`: closes the encoder (waiting for the frames
    /// queued) and returns the final status.
    pub(crate) fn record_stop(&self) -> Result<wire::RecordStatus, RpcError> {
        self.retire_failed_recording();
        let taken = self.lock().record.take();
        let Some(recorder) = taken else {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                "nothing is recording: render.record.start first",
            ));
        };
        let status = recorder.finish();
        self.lock().last_record = Some(status.clone());
        Ok(status)
    }

    /// Ends the recording when the agent shuts down.
    pub fn stop_recording(&self) {
        let _ = self.record_stop();
    }

    /// A recording whose writer failed is over: its error stays in the
    /// status and a new one may start.
    fn retire_failed_recording(&self) {
        let mut inner = self.lock();
        if inner.record.as_ref().is_some_and(Recorder::failed) {
            let recorder = inner.record.take().expect("checked above");
            drop(inner);
            let status = recorder.finish();
            self.lock().last_record = Some(status);
        }
    }

    /// Gives the live recording the frame just read back, when it is due.
    /// Scaling happens outside the lock.
    fn record_frame(&self, now: Instant, grabbed: &Grabbed, tick: Option<u64>, present: u64) -> bool {
        let size = {
            let inner = self.lock();
            match &inner.record {
                Some(r) if r.next_due <= now && !r.failed() => r.size,
                _ => return false,
            }
        };
        let rgba = self.scaled(&grabbed.rgba, grabbed.size, size);
        let mut inner = self.lock();
        let Some(r) = inner.record.as_mut() else {
            return false;
        };
        r.offer(now, rgba, tick, present);
        true
    }

    /// Closes picture `id`: its ring file is removed, its stream ends.
    pub fn close(&self, id: u64) -> bool {
        let entry = self.lock().open.remove(&id);
        self.wake.notify_all();
        entry.is_some()
    }

    /// Closes every picture `conn` opened (it disconnected).
    pub fn close_conn(&self, conn: ConnId) {
        self.retain_conns(|c| c != conn);
    }

    /// Keeps only the pictures whose connection `alive` says is still up.
    pub fn retain_conns(&self, alive: impl Fn(ConnId) -> bool) {
        let mut inner = self.lock();
        if inner.open.values().all(|e| alive(e.conn)) {
            return;
        }
        // Dropped outside the lock: removing a file is not instant.
        let mut gone = Vec::new();
        inner.open.retain(|_, e| {
            let keep = alive(e.conn);
            if !keep {
                gone.push(e.out.clone());
            }
            keep
        });
        drop(inner);
        drop(gone);
        self.wake.notify_all();
    }

    /// `render.picture`'s part of a status: each picture's frames.
    pub fn status(&self) -> serde_json::Value {
        let inner = self.lock();
        let pictures: Vec<_> = inner
            .open
            .iter()
            .map(|(id, e)| {
                let (written, dropped) = match &*e.out {
                    Out::Stream(tx) => tx.written(),
                    Out::Ring { .. } | Out::Surface { .. } => (e.frame, e.events_dropped),
                };
                let transport = match &*e.out {
                    Out::Ring { .. } => Transport::Ring,
                    Out::Stream(_) => Transport::Stream,
                    Out::Surface { .. } => Transport::Surface,
                };
                serde_json::json!({"id": id, "transport": transport.name(), "frames": e.frame, "written": written, "dropped": dropped})
            })
            .collect();
        serde_json::json!({"pictures": pictures, "readbacks": self.readbacks(), "surface_copies": self.surface_copies(), "handoff": self.feed.handoff(), "timing": self.timing(), "error": inner.error})
    }

    /// Where the readbacks' time has gone since the game started, in
    /// milliseconds summed over `readbacks`: a picture or a recording
    /// that runs slower than `handoff.published` reads the stage that
    /// holds it from the difference of two statuses.
    fn timing(&self) -> serde_json::Value {
        let ms = |at: Timing| self.timing[at as usize].load(Ordering::Relaxed) as f64 / 1000.0;
        serde_json::json!({
            "grab_ms": ms(Timing::Grab),
            "submit_ms": ms(Timing::Submit),
            "wait_ms": ms(Timing::Wait),
            "copy_ms": ms(Timing::Copy),
            "scale_ms": ms(Timing::Scale),
            "scales": self.scales.load(Ordering::Relaxed),
        })
    }

    /// [`scale_rgba`], timed.
    fn scaled(&self, src: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
        let started = Instant::now();
        let out = scale_rgba(src, from, to);
        let us = Instant::now().saturating_duration_since(started).as_micros() as u64;
        self.timing[Timing::Scale as usize].fetch_add(us, Ordering::Relaxed);
        self.scales.fetch_add(1, Ordering::Relaxed);
        out
    }

    fn run(self: Arc<Self>) {
        loop {
            match self.pump_at(Instant::now(), true) {
                Pump::Closed => return,
                Pump::Published(_) => {}
                Pump::NoFrame => std::thread::sleep(NO_FRAME_POLL),
                Pump::Failed(_) => std::thread::sleep(FAILED_POLL),
                Pump::Wait(until) => {
                    let mut inner = self.lock();
                    let wait = until.saturating_duration_since(Instant::now());
                    if !std::mem::take(&mut inner.nudged) && !wait.is_zero() {
                        let _ = self.wake.wait_timeout(inner, wait);
                    }
                }
            }
        }
    }

    /// One pass: if a picture is due at `now`, read the newest frame back
    /// and give it to every due picture.
    pub fn pump(&self, now: Instant) -> Pump {
        self.pump_at(now, false)
    }

    fn pump_at(&self, now: Instant, worker: bool) -> Pump {
        // Which pictures are due.
        let (due, record_due, after) = {
            let mut inner = self.lock();
            if inner.open.is_empty() && inner.record.is_none() {
                if worker {
                    inner.worker = false;
                }
                return Pump::Closed;
            }
            let mut due = Vec::new();
            let mut next = now + IDLE_POLL;
            for (id, e) in inner.open.iter_mut() {
                if !e.started || e.idle(now) {
                    continue;
                }
                if e.next_due <= now {
                    due.push(*id);
                } else {
                    next = next.min(e.next_due);
                }
            }
            let mut record_due = false;
            if let Some(r) = inner.record.as_ref().filter(|r| !r.failed()) {
                if r.next_due <= now {
                    record_due = true;
                } else {
                    next = next.min(r.next_due);
                }
            }
            if due.is_empty() && !record_due {
                return Pump::Wait(next);
            }
            (due, record_due, inner.last_seq)
        };
        let tick = self.tick.load(Ordering::Relaxed);
        let tick = (tick != u64::MAX).then_some(tick);
        let present = self.present.load(Ordering::Relaxed);
        let (copied, due, failed) = self.pump_surfaces(now, due, tick, present);
        if due.is_empty() && !record_due {
            return match failed {
                Some(e) if copied == 0 => Pump::Failed(e),
                _ if copied == 0 => Pump::NoFrame,
                _ => Pump::Published(copied),
            };
        }
        // A recording keeps the size it began with.
        let width = if record_due {
            u32::MAX
        } else {
            let inner = self.lock();
            let widths = due.iter().filter_map(|id| inner.open.get(id)).map(|e| e.width);
            widths.max().unwrap_or(u32::MAX)
        };
        let asked = Instant::now();
        let grabbed = match self.feed.grab_for(after, width) {
            Ok(Some(g)) => g,
            Ok(None) if copied > 0 => return Pump::Published(copied),
            Ok(None) => return Pump::NoFrame,
            Err(e) => {
                self.lock().error = Some(e.clone());
                return Pump::Failed(e);
            }
        };
        self.readbacks.fetch_add(1, Ordering::Relaxed);
        let grab_us = Instant::now().saturating_duration_since(asked).as_micros() as u64;
        self.timing[Timing::Grab as usize].fetch_add(grab_us, Ordering::Relaxed);
        for (at, us) in [Timing::Submit, Timing::Wait, Timing::Copy].into_iter().zip(grabbed.read_us) {
            self.timing[at as usize].fetch_add(u64::from(us), Ordering::Relaxed);
        }

        // Rings are written under the lock (a copy); stream frames are
        // encoded after it.
        let mut scaled: BTreeMap<(u32, u32), Vec<u8>> = BTreeMap::new();
        let mut lines = Vec::new();
        let mut streams = Vec::new();
        let mut published = copied;
        {
            let mut inner = self.lock();
            inner.last_seq = Some(grabbed.seq);
            inner.error = None;
            for id in due {
                let Some(e) = inner.open.get_mut(&id) else {
                    continue;
                };
                let (w, h) = fit(grabbed.size, e.width);
                let pixels = scaled
                    .entry((w, h))
                    .or_insert_with(|| self.scaled(&grabbed.rgba, grabbed.size, (w, h)));
                e.frame += 1;
                e.next_due = if now.saturating_duration_since(e.next_due) >= e.interval {
                    now + e.interval
                } else {
                    e.next_due + e.interval
                };
                let event = PictureEvent {
                    id,
                    frame: e.frame,
                    tick,
                    present,
                    time_ms: now.saturating_duration_since(e.opened).as_secs_f64() * 1000.0,
                    width: w,
                    height: h,
                };
                match &*e.out {
                    Out::Ring { ring, events, .. } => {
                        ring.publish(
                            SlotMeta {
                                frame: e.frame,
                                tick,
                                present,
                                time_us: now.saturating_duration_since(e.opened).as_micros() as u64,
                                width: w,
                                height: h,
                                camera: grabbed.camera,
                            },
                            pixels,
                        );
                        if events.is_some() {
                            let line = serde_json::to_string(&Notification::event(
                                agent_proto::Event::Picture(event),
                            ))
                            .expect("events serialise");
                            lines.push((id, e.out.clone(), line));
                        }
                    }
                    Out::Stream(_) => {
                        e.asked = e.asked.map(|_| false);
                        streams.push((id, e.out.clone(), event, pixels.clone()));
                    }
                    Out::Surface { .. } => unreachable!("surfaces are pumped apart"),
                }
                published += 1;
            }
        }
        if record_due && self.record_frame(now, &grabbed, tick, present) {
            published += 1;
        }
        let mut dropped_events = Vec::new();
        for (id, out, line) in lines {
            if let Out::Ring {
                events: Some(sink), ..
            } = &*out
                && !sink(line)
            {
                dropped_events.push(id);
            }
        }
        let mut gone = Vec::new();
        for (id, out, event, pixels) in streams {
            let Out::Stream(tx) = &*out else { continue };
            let jpeg = match encode_jpeg(&pixels, (event.width, event.height)) {
                Ok(j) => j,
                Err(e) => {
                    let mut inner = self.lock();
                    inner.error = Some(e);
                    // What was asked for did not go.
                    if let Some(e) = inner.open.get_mut(&id) {
                        e.asked = e.asked.map(|_| true);
                    }
                    continue;
                }
            };
            if tx.send(wire::encode_stream_frame(&event, &jpeg)) == Sent::Gone {
                gone.push(id);
            }
        }
        if !dropped_events.is_empty() || !gone.is_empty() {
            let mut inner = self.lock();
            for id in dropped_events {
                if let Some(e) = inner.open.get_mut(&id) {
                    e.events_dropped += 1;
                }
            }
            let closed: Vec<_> = gone.iter().filter_map(|id| inner.open.remove(id)).collect();
            drop(inner);
            drop(closed);
        }
        Pump::Published(published)
    }

    /// The surface pictures among `due`: each copies the newest frame on
    /// the GPU into its pair's free surface and publishes it. Returns how
    /// many published, the pictures left (rings and streams) and the
    /// last error.
    fn pump_surfaces(
        &self,
        now: Instant,
        due: Vec<u64>,
        tick: Option<u64>,
        present: u64,
    ) -> (usize, Vec<u64>, Option<String>) {
        let mut surfaces = Vec::new();
        let mut rest = Vec::new();
        {
            let inner = self.lock();
            for id in due {
                match inner.open.get(&id) {
                    Some(e) if matches!(&*e.out, Out::Surface { .. }) => {
                        surfaces.push((id, e.out.clone(), e.last_seq, e.frame + 1, e.generation, e.opened));
                    }
                    Some(_) => rest.push(id),
                    None => {}
                }
            }
        }
        if surfaces.is_empty() {
            return (0, rest, None);
        }
        let mut done = Vec::new();
        let mut failed = None;
        // The copies wait on the GPU: outside the lock.
        for (id, out, after, frame, generation, opened) in surfaces {
            let Out::Surface { block, writer, .. } = &*out else { continue };
            // The reader holds both surfaces: this frame is skipped.
            let Some(writing) = block.begin_write() else { continue };
            let written = writer.lock().unwrap_or_else(|e| e.into_inner()).write(after, writing.slot);
            match written {
                Ok(Some(w)) => {
                    if w.pair.generation != generation {
                        block.set_pair(w.pair);
                    }
                    let time_us = now.saturating_duration_since(opened).as_micros() as u64;
                    let (width, height) = w.pair.size;
                    block.publish(
                        writing,
                        SurfaceMeta { frame, generation: w.pair.generation, tick, present, time_us, width, height, camera: w.camera },
                    );
                    self.surface_copies.fetch_add(1, Ordering::Relaxed);
                    let event = PictureEvent {
                        id,
                        frame,
                        tick,
                        present,
                        time_ms: time_us as f64 / 1000.0,
                        width,
                        height,
                    };
                    done.push((id, out.clone(), w.seq, w.pair.generation, event));
                }
                Ok(None) => block.abort(writing),
                Err(e) => {
                    block.abort(writing);
                    failed = Some(e);
                }
            }
        }
        let mut lines = Vec::new();
        {
            let mut inner = self.lock();
            if let Some(e) = &failed {
                inner.error = Some(e.clone());
            }
            for (id, out, seq, generation, event) in done.iter().cloned() {
                let Some(e) = inner.open.get_mut(&id) else { continue };
                e.frame = event.frame;
                e.last_seq = Some(seq);
                e.generation = generation;
                e.next_due = if now.saturating_duration_since(e.next_due) >= e.interval {
                    now + e.interval
                } else {
                    e.next_due + e.interval
                };
                if let Out::Surface { events: Some(_), .. } = &*out {
                    let line = serde_json::to_string(&Notification::event(agent_proto::Event::Picture(event)))
                        .expect("events serialise");
                    lines.push((id, out, line));
                }
            }
        }
        let mut dropped = Vec::new();
        for (id, out, line) in lines {
            if let Out::Surface { events: Some(sink), .. } = &*out
                && !sink(line)
            {
                dropped.push(id);
            }
        }
        if !dropped.is_empty() {
            let mut inner = self.lock();
            for id in dropped {
                if let Some(e) = inner.open.get_mut(&id) {
                    e.events_dropped += 1;
                }
            }
        }
        (done.len(), rest, failed)
    }
}

/// The refusal for a second recording.
fn busy() -> RpcError {
    RpcError::new(
        code::BUSY,
        "a recording is running: render.record.stop it first",
    )
}

/// RGBA8 as a JPEG (alpha dropped).
pub fn encode_jpeg(rgba: &[u8], size: (u32, u32)) -> Result<Vec<u8>, String> {
    encode_jpeg_at(rgba, size, JPEG_QUALITY)
}

/// RGBA8 as a JPEG of `quality` (alpha dropped).
fn encode_jpeg_at(rgba: &[u8], size: (u32, u32), quality: u8) -> Result<Vec<u8>, String> {
    let rgb: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode(&rgb, size.0, size.1, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("encoding a picture frame: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests;
