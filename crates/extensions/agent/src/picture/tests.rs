//! `render.picture` against a synthetic frame source.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::live::Frames;
use agent_proto::picture::{OpenParams, PictureCamera, read_stream_frame};

/// The fakes' camera: even source frames have one, odd frames none.
fn camera_of(seq: u64) -> Option<PictureCamera> {
    seq.is_multiple_of(2).then_some(PictureCamera {
        position: [seq as f32, 1.0, 2.0],
        forward: [0.0, 1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 1.25,
        near: 0.0625,
        far: 1024.0,
    })
}

/// A frame source that presents a new frame at every grab: frame `seq`
/// is `size` pixels of `fill(seq)`.
struct Synthetic {
    size: (u32, u32),
    fill: fn(u64) -> [u8; 4],
}

impl FrameFeed for Synthetic {
    fn ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn grab(&self, after: Option<u64>) -> Result<Option<Grabbed>, String> {
        let seq = after.map_or(1, |s| s + 1);
        let px = (self.fill)(seq);
        let rgba = px.repeat(self.size.0 as usize * self.size.1 as usize);
        Ok(Some(Grabbed {
            seq,
            size: self.size,
            rgba,
            camera: camera_of(seq),
            read_us: [0; 3],
        }))
    }
}

/// Never ready: a game with no window.
struct Nothing;

impl FrameFeed for Nothing {
    fn ready(&self) -> Result<(), String> {
        Err(wire::NO_SOURCE.into())
    }
    fn grab(&self, _: Option<u64>) -> Result<Option<Grabbed>, String> {
        Err(wire::NO_SOURCE.into())
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("h2-picture-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn pictures(name: &str, size: (u32, u32), fill: fn(u64) -> [u8; 4]) -> (Arc<Pictures>, PathBuf) {
    let dir = scratch(name);
    (
        Arc::new(Pictures::new(
            Arc::new(Synthetic { size, fill }),
            dir.clone(),
            false,
        )),
        dir,
    )
}

fn ring_params(width: u32) -> OpenParams {
    OpenParams {
        width: Some(width),
        fps: Some(60),
        ..Default::default()
    }
}

fn by_seq(seq: u64) -> [u8; 4] {
    let v = (seq % 251) as u8;
    [v, v, v, v]
}

#[test]
fn a_reader_never_sees_a_torn_slot() {
    let (p, dir) = pictures("torn", (256, 256), by_seq);
    let opened = p.open_ring(1, &ring_params(256), None).unwrap();
    p.start(opened.id);
    let path = opened.path.clone().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let ring = Ring::open(&path).unwrap();
            let mut out = Vec::new();
            let (mut whole, mut last) = (0u64, 0u64);
            while !stop.load(Ordering::Relaxed) {
                let Some(meta) = ring.read_newest(&mut out) else {
                    continue;
                };
                assert!(meta.frame >= last, "frames go forward");
                last = meta.frame;
                assert_eq!((meta.width, meta.height), (256, 256));
                let want = (meta.frame % 251) as u8;
                assert!(
                    out.iter().all(|&b| b == want),
                    "frame {} is torn",
                    meta.frame
                );
                whole += 1;
            }
            whole
        })
    };
    // Frames as fast as the writer goes: each pump is a frame interval on.
    let mut now = Instant::now();
    let mut written = 0;
    while written < 3000 {
        now += Duration::from_millis(17);
        if let Pump::Published(n) = p.pump(now) {
            written += n;
        }
        if reader.is_finished() {
            break;
        }
    }
    stop.store(true, Ordering::Relaxed);
    let whole = reader.join().expect("no torn frame");
    assert!(whole > 0, "the reader took frames");
    drop(p);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_unread_ring_stops_readbacks() {
    let (p, dir) = pictures("unread", (64, 32), by_seq);
    assert_eq!(
        p.pump(Instant::now()),
        Pump::Closed,
        "nothing open, nothing read"
    );
    assert_eq!(p.readbacks(), 0);
    let opened = p.open_ring(1, &ring_params(64), None).unwrap();
    assert!(
        matches!(p.pump(Instant::now()), Pump::Wait(_)),
        "not started yet"
    );
    assert_eq!(p.readbacks(), 0, "no frames before the reply");
    p.start(opened.id);
    let t0 = Instant::now();
    assert_eq!(p.pump(t0), Pump::Published(1));
    assert_eq!(p.pump(t0 + Duration::from_millis(100)), Pump::Published(1));
    assert_eq!(p.readbacks(), 2);
    // Not due again until a frame interval has passed.
    assert!(matches!(
        p.pump(t0 + Duration::from_millis(101)),
        Pump::Wait(_)
    ));
    // A second with the newest frame unread: no more readbacks.
    for ms in [1100, 1300, 2000] {
        assert!(
            matches!(p.pump(t0 + Duration::from_millis(ms)), Pump::Wait(_)),
            "{ms}"
        );
    }
    assert_eq!(p.readbacks(), 2);
    // The client reads: frames come again.
    let ring = Ring::open(opened.path.as_ref().unwrap()).unwrap();
    let mut out = Vec::new();
    let second = ring.read_newest(&mut out).unwrap();
    assert_eq!(second.frame, 2);
    assert_eq!(second.camera, camera_of(2), "the source's camera, in the slot");
    assert_eq!(p.pump(t0 + Duration::from_millis(2100)), Pump::Published(1));
    assert_eq!(p.readbacks(), 3);
    assert_eq!(ring.newest(), 3);
    let third = ring.read_newest(&mut out).unwrap();
    assert_eq!((third.frame, third.camera), (3, None), "a frame with no camera says none");
    drop((ring, p));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn close_and_drop_free_the_file() {
    let (p, dir) = pictures("free", (32, 32), by_seq);
    let a = p.open_ring(1, &ring_params(32), None).unwrap();
    let a_path = a.path.clone().unwrap();
    assert!(a_path.exists());
    assert!(a_path.starts_with(&dir));
    p.start(a.id);
    assert_eq!(p.pump(Instant::now()), Pump::Published(1));
    let reader = Ring::open(&a_path).unwrap();
    assert!(p.close(a.id));
    assert!(!a_path.exists(), "close removes the file");
    assert!(reader.closed(), "a reader still mapping it is told");
    assert!(!p.close(a.id), "closing twice");

    // The connection drops.
    let b = p.open_ring(7, &ring_params(32), None).unwrap();
    let c = p.open_ring(8, &ring_params(32), None).unwrap();
    p.close_conn(7);
    assert!(!b.path.as_ref().unwrap().exists());
    assert!(
        c.path.as_ref().unwrap().exists(),
        "another connection's picture stays"
    );
    p.retain_conns(|conn| conn != 8);
    assert!(!c.path.as_ref().unwrap().exists());
    assert_eq!(p.count(), 0);

    // The agent goes.
    let d = p.open_ring(9, &ring_params(32), None).unwrap();
    drop(p);
    assert!(
        !d.path.as_ref().unwrap().exists(),
        "dropping the pictures removes the file"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_streams_frames_decode() {
    fn colour(_: u64) -> [u8; 4] {
        [200, 40, 90, 255]
    }
    let (p, dir) = pictures("stream", (320, 200), colour);
    let (tx, frames) = Frames::channel(STREAM_QUEUE);
    let params = OpenParams {
        width: Some(160),
        fps: Some(15),
        transport: Some(Transport::Stream),
        asked: None,
    };
    let opened = p.open_stream(1, &params, tx).unwrap();
    assert_eq!(
        (
            opened.transport,
            opened.path.as_ref(),
            opened.format.as_str()
        ),
        (Transport::Stream, None, "jpeg")
    );
    p.start(opened.id);
    let t0 = Instant::now();
    assert_eq!(p.pump(t0), Pump::Published(1));
    let bytes = frames.next_bytes(Duration::from_secs(1)).expect("a frame");
    let frame = read_stream_frame(&mut bytes.as_slice()).unwrap();
    assert_eq!((frame.event.id, frame.event.frame), (opened.id, 1));
    assert_eq!((frame.event.width, frame.event.height), (160, 100));
    let img = image::load_from_memory_with_format(&frame.jpeg, image::ImageFormat::Jpeg)
        .expect("the frame is a JPEG")
        .to_rgb8();
    assert_eq!(img.dimensions(), (160, 100));
    let px = img.get_pixel(80, 50).0;
    for (got, want) in px.iter().zip([200u8, 40, 90]) {
        assert!(got.abs_diff(want) <= 8, "{px:?}");
    }

    // A client that stops reading fills the queue: then no readbacks.
    let step = Duration::from_millis(67);
    for i in 1..=STREAM_QUEUE as u32 {
        assert_eq!(p.pump(t0 + step * i), Pump::Published(1));
    }
    let read = p.readbacks();
    assert!(matches!(p.pump(t0 + step * 10), Pump::Wait(_)));
    assert_eq!(p.readbacks(), read);
    // Reading one makes room.
    frames.next_bytes(Duration::from_secs(1)).unwrap();
    assert_eq!(p.pump(t0 + step * 11), Pump::Published(1));

    // The writer goes (the client closed): the next frame finds it gone
    // and the picture closes itself.
    while frames.next_bytes(Duration::from_millis(10)).is_some() {}
    drop(frames);
    assert_eq!(p.pump(t0 + step * 20), Pump::Published(1));
    assert_eq!(p.count(), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_stream_that_is_asked_sends_one_frame_for_each_ask() {
    let (p, dir) = pictures("asked", (320, 200), by_seq);
    let (tx, frames) = Frames::channel(STREAM_QUEUE);
    let params = OpenParams {
        transport: Some(Transport::Stream),
        asked: Some(true),
        ..Default::default()
    };
    let opened = p.open_stream(7, &params, tx).unwrap();
    p.start(opened.id);
    let t0 = Instant::now();
    let step = Duration::from_millis(67);
    let read = |n| {
        let bytes = frames.next_bytes(Duration::from_millis(10));
        let frame = bytes.map(|b| read_stream_frame(&mut b.as_slice()).unwrap().event.frame);
        assert_eq!(frame, n);
    };
    assert!(matches!(p.pump(t0), Pump::Wait(_)), "nobody asked");
    assert_eq!(p.readbacks(), 0);
    p.asks(3);
    assert!(matches!(p.pump(t0), Pump::Wait(_)), "another connection's");
    p.asks(7);
    p.asks(7);
    assert_eq!(p.pump(t0), Pump::Published(1));
    read(Some(1));
    assert!(matches!(p.pump(t0 + step * 5), Pump::Wait(_)), "two asks before it are one");
    read(None);
    // No faster than its rate, however soon it is asked.
    p.asks(7);
    assert_eq!(p.pump(t0 + step * 5), Pump::Published(1));
    p.asks(7);
    assert!(matches!(p.pump(t0 + step * 5), Pump::Wait(_)));
    assert_eq!(p.pump(t0 + step * 6), Pump::Published(1));
    read(Some(2));
    read(Some(3));
    let _ = std::fs::remove_dir_all(dir);
}

/// A game that stands still: one frame, and what it was asked for.
struct Stands(Mutex<Vec<u32>>);

impl FrameFeed for Stands {
    fn ready(&self) -> Result<(), String> {
        Ok(())
    }
    fn grab(&self, after: Option<u64>) -> Result<Option<Grabbed>, String> {
        self.grab_for(after, u32::MAX)
    }
    fn grab_for(&self, after: Option<u64>, width: u32) -> Result<Option<Grabbed>, String> {
        self.0.lock().unwrap().push(width);
        Ok((after != Some(9)).then(|| Grabbed {
            seq: 9,
            size: (64, 32),
            rgba: vec![7; 64 * 32 * 4],
            camera: None,
            read_us: [0; 3],
        }))
    }
}

#[test]
fn whoever_comes_to_a_still_game_sees_it_and_the_source_hears_how_wide() {
    let (feed, dir) = (Arc::new(Stands(Mutex::default())), scratch("stands"));
    let p = Arc::new(Pictures::new(feed.clone(), dir.clone(), false));
    let first = p.open_ring(1, &ring_params(32), None).unwrap();
    p.start(first.id);
    let t0 = Instant::now();
    assert_eq!(p.pump(t0), Pump::Published(1));
    assert_eq!(p.pump(t0 + Duration::from_millis(20)), Pump::NoFrame);
    let second = p.open_ring(2, &ring_params(48), None).unwrap();
    p.start(second.id);
    assert!(matches!(p.pump(Instant::now() + Duration::from_millis(40)), Pump::Published(_)));
    let ring = Ring::open(second.path.as_ref().unwrap()).unwrap();
    assert_eq!(ring.read_newest(&mut Vec::new()).unwrap().width, 48);
    assert_eq!(*feed.0.lock().unwrap(), [32, 32, 48]);
    drop(p);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn no_source_refuses_the_open() {
    let p = Arc::new(Pictures::new(Arc::new(Nothing), scratch("none"), false));
    let e = p.open_ring(1, &ring_params(64), None).unwrap_err();
    assert_eq!(e.code, code::UNAVAILABLE);
    let bad = OpenParams {
        width: Some(4),
        ..Default::default()
    };
    let (p, _) = pictures("bad", (8, 8), by_seq);
    assert_eq!(
        p.open_ring(1, &bad, None).unwrap_err().code,
        code::INVALID_PARAMS
    );
}

#[test]
fn frames_fit_the_width_and_average_down() {
    assert_eq!(fit((1280, 720), 640), (640, 360));
    assert_eq!(fit((720, 1280), 640), (360, 640));
    assert_eq!(fit((320, 200), 640), (320, 200), "never scaled up");
    // A black row over a white row: one grey pixel.
    let src: Vec<u8> = [
        [0u8, 0, 0, 255],
        [0, 0, 0, 255],
        [255, 255, 255, 255],
        [255, 255, 255, 255],
    ]
    .concat();
    assert_eq!(scale_rgba(&src, (2, 2), (1, 1)), vec![128, 128, 128, 255]);
}

#[test]
fn the_status_sums_where_the_readbacks_time_went() {
    let (p, dir) = pictures("timing", (64, 64), by_seq);
    let opened = p.open_ring(1, &ring_params(32), None).unwrap();
    p.start(opened.id);
    assert!(matches!(p.pump(Instant::now()), Pump::Published(1)));
    let status = p.status();
    assert_eq!(status["readbacks"], 1);
    let t = &status["timing"];
    // One frame scaled from 64 to 32 wide; the synthetic source times no
    // stage of its own.
    assert_eq!(t["scales"], 1);
    assert_eq!(t["submit_ms"], 0.0);
    assert_eq!(t["wait_ms"], 0.0);
    assert_eq!(t["copy_ms"], 0.0);
    assert!(t["grab_ms"].as_f64().is_some_and(|ms| ms >= 0.0));
    assert!(t["scale_ms"].as_f64().is_some_and(|ms| ms >= 0.0));
    drop(p);
    let _ = std::fs::remove_dir_all(dir);
}

/// A source whose frames go to surfaces: each write puts the source's
/// frame number into the slot's cell (the surface), and a new size makes
/// a new pair.
struct SurfaceFeed {
    /// The frames' size, by the source's frame number.
    size: fn(u64) -> (u32, u32),
    cells: Arc<[AtomicU64; 3]>,
    refuse: bool,
}

struct FakeWriter {
    size: fn(u64) -> (u32, u32),
    cells: Arc<[AtomicU64; 3]>,
    pair: Option<agent_proto::picture_surface::Pair>,
}

impl SurfaceWriter for FakeWriter {
    fn write(&mut self, after: Option<u64>, slot: usize) -> Result<Option<agent_proto::picture_surface::Written>, String> {
        let seq = after.map_or(1, |s| s + 1);
        let size = (self.size)(seq);
        if self.pair.is_none_or(|p| p.size != size) {
            let generation = self.pair.map_or(1, |p| p.generation + 1);
            self.pair = Some(agent_proto::picture_surface::Pair { generation, ids: [generation as u32 * 3, generation as u32 * 3 + 1, generation as u32 * 3 + 2], size });
        }
        self.cells[slot].store(seq, Ordering::SeqCst);
        Ok(Some(agent_proto::picture_surface::Written { seq, pair: self.pair.expect("set above"), camera: camera_of(seq) }))
    }
}

impl FrameFeed for SurfaceFeed {
    fn ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn grab(&self, _: Option<u64>) -> Result<Option<Grabbed>, String> {
        Err("this test reads surfaces only".into())
    }

    fn surface_writer(&self) -> Result<Box<dyn SurfaceWriter>, String> {
        if self.refuse {
            return Err(agent_proto::picture_surface::NO_SURFACE.into());
        }
        Ok(Box::new(FakeWriter { size: self.size, cells: self.cells.clone(), pair: None }))
    }
}

fn surface_params() -> OpenParams {
    OpenParams { transport: Some(Transport::Surface), ..Default::default() }
}

fn surfaces(name: &str, size: fn(u64) -> (u32, u32), refuse: bool) -> (Arc<Pictures>, Arc<[AtomicU64; 3]>, PathBuf) {
    let dir = scratch(name);
    let cells = Arc::new([AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]);
    let feed = SurfaceFeed { size, cells: cells.clone(), refuse };
    (Arc::new(Pictures::new(Arc::new(feed), dir.clone(), false)), cells, dir)
}

#[test]
fn a_game_with_no_surfaces_refuses_and_a_ring_still_opens() {
    let (p, _, dir) = surfaces("no-surface", |_| (8, 8), true);
    let e = p.open_surface(1, &surface_params(), None).unwrap_err();
    assert_eq!(e.code, code::UNAVAILABLE, "the client falls back to a ring");
    assert_eq!(e.message, agent_proto::picture_surface::NO_SURFACE);
    assert!(p.open_ring(1, &ring_params(16), None).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_surface_publishes_each_frame_into_the_free_slot() {
    use agent_proto::picture_surface::SurfaceBlock;
    // The frame grows at the third: a new pair.
    let (p, cells, dir) = surfaces("surface", |seq| if seq < 3 { (64, 32) } else { (128, 64) }, false);
    let opened = p.open_surface(1, &surface_params(), None).unwrap();
    assert_eq!((opened.transport, opened.size), (Transport::Surface, [0, 0]));
    let path = opened.path.clone().unwrap();
    assert_eq!(path.extension().unwrap(), "surf");
    let block = SurfaceBlock::open(&path).unwrap();
    p.start(opened.id);
    let t0 = Instant::now();
    assert_eq!(p.pump(t0), Pump::Published(1));
    assert_eq!(p.readbacks(), 0, "nothing is read back");
    let first = block.take_newest(0).unwrap();
    assert_eq!((first.meta.frame, first.meta.generation, first.meta.camera), (1, 1, None));
    assert_eq!(cells[first.slot].load(Ordering::SeqCst), 1);
    assert_eq!(block.pair().unwrap().size, (64, 32));
    // Frames 2 and 3 go to the other two slots while the reader holds
    // the first (and then the second: shown and being released).
    let tick = Duration::from_secs(1) / agent_proto::picture::SURFACE_FPS;
    assert_eq!(p.pump(t0 + tick), Pump::Published(1));
    let second = block.take_newest(1).unwrap();
    assert_ne!(second.slot, first.slot);
    assert_eq!(second.meta.camera, camera_of(2), "the writer's camera, in the slot");
    assert_eq!(p.pump(t0 + tick * 2), Pump::Published(1), "the third surface is the game's");
    let third = block.take_newest(2).unwrap();
    assert!(third.slot != first.slot && third.slot != second.slot);
    assert_eq!((third.meta.width, third.meta.height, third.meta.generation), (128, 64, 2));
    assert_eq!(block.pair().unwrap().generation, 2, "the new pair is set before its frame");
    // All held: the frame is skipped, the held surfaces untouched.
    assert_eq!(p.pump(t0 + tick * 3), Pump::NoFrame);
    assert_eq!(cells[first.slot].load(Ordering::SeqCst), 1);
    block.release(first.slot);
    assert_eq!(p.pump(t0 + tick * 4), Pump::Published(1));
    let fourth = block.take_newest(3).unwrap();
    assert_eq!(fourth.slot, first.slot);
    assert_eq!(p.surface_copies(), 4);
    assert!(p.close(opened.id));
    assert!(block.closed());
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(dir);
}

// `render.record` through a fake sink.

use record::Sink;
use std::sync::mpsc::{Receiver, Sender, channel};

/// What a fake sink was given, in order: each frame's size and first byte.
type Taken = Arc<Mutex<Vec<(u32, u32, u8)>>>;

struct FakeSink {
    taken: Taken,
    finished: Arc<AtomicBool>,
    /// Sent once on the first frame, which then waits for `release`.
    entered: Option<Sender<()>>,
    release: Option<Receiver<()>>,
}

impl Sink for FakeSink {
    fn frame(&mut self, rgba: &[u8], w: u32, h: u32) -> std::io::Result<()> {
        if let Some(entered) = self.entered.take() {
            let _ = entered.send(());
            if let Some(release) = self.release.take() {
                let _ = release.recv();
            }
        }
        self.taken.lock().unwrap().push((w, h, rgba[0]));
        Ok(())
    }

    fn finish(self: Box<Self>) -> std::io::Result<()> {
        self.finished.store(true, Ordering::SeqCst);
        Ok(())
    }
}

/// Pictures recording into a [`FakeSink`]; the sink holds its first frame
/// until the returned sender fires, when `gated`.
fn recording_pictures(
    name: &str,
    size: (u32, u32),
    gated: bool,
) -> (Arc<Pictures>, PathBuf, Taken, Arc<AtomicBool>, Option<(Receiver<()>, Sender<()>)>) {
    let dir = scratch(name);
    let taken = Taken::default();
    let finished = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    let gate = Mutex::new(gated.then_some((entered_tx, release_rx)));
    let sinks: record::SinkFactory = {
        let (taken, finished) = (taken.clone(), finished.clone());
        Box::new(move |_, _, _| {
            let (entered, release) = match gate.lock().unwrap().take() {
                Some((e, r)) => (Some(e), Some(r)),
                None => (None, None),
            };
            Ok((
                Box::new(FakeSink {
                    taken: taken.clone(),
                    finished: finished.clone(),
                    entered,
                    release,
                }) as Box<dyn Sink>,
                "jpeg",
            ))
        })
    };
    let p = Arc::new(
        Pictures::new(
            Arc::new(Synthetic { size, fill: by_seq }),
            dir.clone(),
            false,
        )
        .with_sinks(sinks),
    );
    (p, dir, taken, finished, gated.then_some((entered_rx, release_tx)))
}

fn sidecar(dir: &Path, name: &str) -> Vec<serde_json::Value> {
    std::fs::read_to_string(dir.join("records").join(name).join(record::SIDECAR))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn a_recording_takes_frames_at_its_rate_with_their_ticks() {
    let (p, dir, taken, finished, _) = recording_pictures("rec-rate", (64, 36), false);
    let started = p
        .record_start(&wire::RecordParams {
            fps: Some(10),
            width: Some(320),
            name: Some("rate".into()),
        })
        .unwrap();
    assert_eq!((started.fps, started.encoder.as_str()), (10, "jpeg"));
    assert_eq!(started.path, dir.join("records/rate"));
    // Pumps every 50 ms against a 100 ms interval: every other pump records.
    let base = Instant::now();
    let mut recorded = 0;
    for i in 0..9u64 {
        p.stamp(Some(100 + i), 7 + i);
        if let Pump::Published(n) = p.pump(base + Duration::from_millis(50 * i)) {
            recorded += n;
            // The pumps here are microseconds apart, not 100 ms: let the
            // writer take each frame, or a busy machine fills the queue of
            // four and the fifth frame is dropped.
            let end = std::time::Instant::now() + Duration::from_secs(5);
            while taken.lock().unwrap().len() < recorded {
                assert!(std::time::Instant::now() < end, "the writer took no frame");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    assert_eq!(recorded, 5, "frames at 0, 100, 200, 300 and 400 ms");
    let status = p.record_stop().unwrap();
    assert!(!status.recording && status.error.is_none(), "{status:?}");
    assert_eq!((status.frames, status.dropped), (5, 0));
    assert!((status.seconds - 0.5).abs() < 1e-9);
    assert!(finished.load(Ordering::SeqCst), "the sink was finished");
    let lines = sidecar(&dir, "rate");
    let ticks: Vec<_> = lines.iter().map(|l| l["tick"].as_u64().unwrap()).collect();
    assert_eq!(ticks, [100, 102, 104, 106, 108]);
    for (n, l) in lines.iter().enumerate() {
        assert_eq!(l["frame"], n);
        assert_eq!(l["present"], 7 + 2 * n as u64);
        assert!(l["time_ms"].is_u64());
    }
    // The frames are the source's, in order, at the even size.
    let taken = taken.lock().unwrap();
    assert_eq!(taken.len(), 5);
    assert!(taken.iter().all(|&(w, h, _)| (w, h) == (64, 36)));
    let bytes: Vec<_> = taken.iter().map(|t| t.2).collect();
    assert!(bytes.windows(2).all(|w| w[0] < w[1]), "{bytes:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_full_queue_drops_frames_and_the_sidecar_matches_the_sink() {
    let (p, dir, taken, _, gate) = recording_pictures("rec-drop", (64, 36), true);
    let (entered, release) = gate.unwrap();
    p.record_start(&wire::RecordParams {
        fps: Some(30),
        width: None,
        name: Some("drop".into()),
    })
    .unwrap();
    let base = Instant::now();
    let pump = |i: u64| {
        p.stamp(Some(i), i);
        p.pump(base + Duration::from_millis(40 * i));
    };
    // The first frame is in the sink, which waits; the next four fill the
    // queue and the other five are dropped.
    pump(0);
    entered.recv().unwrap();
    for i in 1..10 {
        pump(i);
    }
    assert_eq!(p.record_status().dropped, 5);
    release.send(()).unwrap();
    let status = p.record_stop().unwrap();
    assert_eq!((status.frames, status.dropped), (5, 5), "{status:?}");
    let lines = sidecar(&dir, "drop");
    assert_eq!(lines.len(), taken.lock().unwrap().len());
    let ticks: Vec<_> = lines.iter().map(|l| l["tick"].as_u64().unwrap()).collect();
    assert_eq!(ticks, [0, 1, 2, 3, 4], "the frames kept are the first five");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_second_start_is_busy_and_stop_with_nothing_is_refused() {
    let (p, dir, _, _, _) = recording_pictures("rec-busy", (64, 36), false);
    let none = p.record_stop().unwrap_err();
    assert_eq!(none.code, code::UNAVAILABLE);
    p.record_start(&wire::RecordParams::default()).unwrap();
    let busy = p.record_start(&wire::RecordParams::default()).unwrap_err();
    assert_eq!(busy.code, code::BUSY);
    assert!(p.record_status().recording);
    p.record_stop().unwrap();
    assert!(!p.record_status().recording);
    assert_eq!(p.record_stop().unwrap_err().code, code::UNAVAILABLE);
    // A finished recording's folder is not reused for the same name.
    let named = wire::RecordParams {
        name: Some("again".into()),
        ..Default::default()
    };
    p.record_start(&named).unwrap();
    p.record_stop().unwrap();
    assert_eq!(p.record_start(&named).unwrap_err().code, code::INVALID_PARAMS);
    let bad = wire::RecordParams {
        name: Some("../x".into()),
        ..Default::default()
    };
    assert_eq!(p.record_start(&bad).unwrap_err().code, code::INVALID_PARAMS);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_recording_is_refused_without_a_feed() {
    let p = Arc::new(Pictures::new(Arc::new(Nothing), scratch("rec-none"), false));
    let err = p.record_start(&wire::RecordParams::default()).unwrap_err();
    assert_eq!(err.code, code::UNAVAILABLE);
}

#[test]
fn recorded_sizes_come_out_even() {
    assert_eq!(record::even_fit((999, 555), 999), (998, 554));
    assert_eq!(record::even_fit((1281, 721), 960), (960, 540));
    assert_eq!(record::even_fit((1, 1), 960), (2, 2));
    let (p, dir, _, _, _) = recording_pictures("rec-even", (641, 361), false);
    let started = p.record_start(&wire::RecordParams::default()).unwrap();
    assert_eq!((started.width, started.height), (640, 360));
    p.record_stop().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ffmpeg_gets_raw_rgba_on_stdin_and_writes_an_mp4() {
    let args: Vec<String> = record::ffmpeg_args(15, (960, 540), Path::new("/r/rec-1/video.mp4"))
        .into_iter()
        .map(|a| a.into_string().unwrap())
        .collect();
    assert_eq!(
        args.join(" "),
        "-hide_banner -loglevel error -nostdin -y -f rawvideo -pix_fmt rgba -s 960x540 \
         -framerate 15 -i pipe:0 -an -c:v libx264 -preset veryfast -crf 23 -pix_fmt yuv420p \
         -movflags +faststart /r/rec-1/video.mp4"
    );
}
