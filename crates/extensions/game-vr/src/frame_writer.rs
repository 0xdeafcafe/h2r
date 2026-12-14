//! Presented frames as PNGs: a whole-frame `render.capture`, a
//! `render.capture_clip` and `H2_BOOT_GFX`'s `frame-NNNNN.png`
//! (docs/extensions/agent/agent-api-render-checks.md, `render.capture`;
//! docs/extensions/agent/agent-api-render.md, `render.capture_clip`;
//! docs/runtime/switches.md).
//!
//! At each sealed frame ([`crate::render_glue`]'s seal observer, present
//! `n`), [`readback`] asks `game_render::render_agent::CAPTURE` whether present `n`
//! is a capture's frame, `game_render::render_agent::clip::CLIPS` whether
//! it is a clip's, whether `H2_BOOT_GFX` keeps it, and whether
//! the eye stream has a client
//! ([`crate::head_eyes::wants`], docs/extensions/game/vr-head-look.md,
//! "The eye stream"). Any of them, the frame carries a
//! [`native_render::Readback`]: the frame owner reads the presenter's
//! target back after presenting it, and on the render thread the one
//! answer fans out to the PNG, the capture, the clip and
//! [`crate::head_eyes::frame`]. With nothing asked it is one relaxed
//! load and no readback.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use game_render::render_agent::FrameCapture;
use game_render::render_agent::clip::{CLIPS, ClipCapture};

/// `H2_BOOT_GFX=<dir>`: the headless run renders on the GPU and writes
/// presented frames under `dir`.
pub const DIR_ENV: &str = "H2_BOOT_GFX";
/// `H2_BOOT_GFX_EVERY=N`: keep the first frame and every Nth present
/// (default 30); `never` writes none.
pub const EVERY_ENV: &str = "H2_BOOT_GFX_EVERY";

/// Where `H2_BOOT_GFX` writes, and how often.
#[derive(Debug)]
pub struct Shots {
    dir: PathBuf,
    every: Option<u64>,
    first: AtomicBool,
}

impl Shots {
    pub fn new(dir: PathBuf, every: Option<u64>) -> Self {
        Self {
            dir,
            every,
            first: AtomicBool::new(true),
        }
    }

    /// `H2_BOOT_GFX` and `H2_BOOT_GFX_EVERY`; `None` when `H2_BOOT_GFX` is
    /// unset or empty.
    pub fn from_env() -> anyhow::Result<Option<Self>> {
        let Some(dir) = std::env::var_os(DIR_ENV).filter(|d| !d.is_empty()) else {
            return Ok(None);
        };
        let every = every_from(std::env::var(EVERY_ENV).ok().as_deref())?;
        Ok(Some(Self::new(PathBuf::from(dir), every)))
    }

    /// Where present `n`'s PNG goes, when it is kept: the first frame
    /// asked about and every `every`th present after.
    fn due(&self, n: u64) -> Option<PathBuf> {
        let every = self.every?;
        let first = self.first.swap(false, Ordering::Relaxed);
        (first || n.is_multiple_of(every)).then(|| self.dir.join(format!("frame-{n:05}.png")))
    }
}

/// `H2_BOOT_GFX_EVERY`: `None` for `never`, 30 when unset.
fn every_from(value: Option<&str>) -> anyhow::Result<Option<u64>> {
    match value.map(str::trim) {
        None | Some("") => Ok(Some(30)),
        Some("never") => Ok(None),
        Some(v) => match v.parse::<u64>() {
            Ok(n) if n > 0 => Ok(Some(n)),
            _ => anyhow::bail!("{EVERY_ENV}={v}: expected a present count above 0 or `never`"),
        },
    }
}

static SHOTS: OnceLock<Shots> = OnceLock::new();

/// The last present a readback was attached to (0 for none), so a capture
/// bound to a present with no sealed frame fails at once.
static ATTACHED: AtomicU64 = AtomicU64::new(0);

/// Turns on `H2_BOOT_GFX`'s frames, once; creates `dir`. Clips
/// (`render.capture_clip`) go in `clip-<id>` folders under it, one frame
/// per guest present.
pub fn install_shots(shots: Shots) -> anyhow::Result<()> {
    std::fs::create_dir_all(&shots.dir)
        .map_err(|e| anyhow::anyhow!("{DIR_ENV}: {}: {e}", shots.dir.display()))?;
    let dir = shots.dir.canonicalize()
        .map_err(|e| anyhow::anyhow!("{DIR_ENV}: {}: {e}", shots.dir.display()))?;
    CLIPS.set_writer(dir, 1);
    anyhow::ensure!(
        SHOTS.set(shots).is_ok(),
        "{DIR_ENV} is installed once per process"
    );
    Ok(())
}

/// The readback present `n`'s sealed frame carries, if anything wants
/// it: a capture, `H2_BOOT_GFX`, or an eye stream client.
pub fn readback(n: u64) -> Option<native_render::Readback> {
    readback_for(&game_render::render_agent::CAPTURE, &CLIPS, SHOTS.get(), crate::head_eyes::wants(), n)
}

/// Present `n` begins: a capture still waiting on present `n - 1`, which
/// sealed no frame (a loading screen's present), fails now.
pub fn present(n: u64) {
    present_for(&game_render::render_agent::CAPTURE, n);
}

fn present_for(capture: &FrameCapture, n: u64) {
    let last = n.wrapping_sub(1);
    if capture.wanted(last).is_some() && ATTACHED.load(Ordering::Relaxed) != last {
        capture.written(last, Err(format!("present {last} sealed no frame to draw")));
    }
}

fn readback_for(
    capture: &'static FrameCapture,
    clips: &'static ClipCapture,
    shots: Option<&Shots>,
    eyes: bool,
    n: u64,
) -> Option<native_render::Readback> {
    capture.sealed_present(n);
    let write = capture.wanted(n);
    // This writer reads one frame per present: slot 0 of a clip's present.
    let clip = clips.slots(n) > 0;
    let shot = shots.and_then(|s| s.due(n));
    // `vr.capture` is a third asker of the eye targets: its ask is taken
    // by the frame it is read back for, and the stream's client count
    // still gates the encoder.
    let ask = crate::vr_capture::take();
    // A wide shot's face is read from the eye targets as well, at their own
    // size and in RGBA ([`crate::vr_wide`]).
    let face = native_render::wide_face::wants_read();
    let eyes = eyes || ask.is_some() || face;
    if write.is_none() && !clip && shot.is_none() && !eyes {
        return None;
    }
    ATTACHED.store(n, Ordering::Relaxed);
    // The immersive sidecar takes NV12, which the renderer's compute
    // pass makes on the GPU; `vr.capture` asks the same frame in RGBA, so
    // a frame it asked of stays RGBA (and the encoder converts it).
    let want = if ask.is_none() && !face && crate::head_eyes::wants_nv12() {
        // Ten bits (P010, for the Main10 session) when the tuning and the
        // encoder allow ([`crate::head_eyes::wants_ten_bit`]).
        if crate::head_eyes::wants_ten_bit() { native_render::EyeFormat::P010 } else { native_render::EyeFormat::Nv12 }
    } else {
        native_render::EyeFormat::Rgba
    };
    // The NV12 read of the immersive stream writes its rows straight into
    // a pool buffer of the in-process encoder when one is live
    // ([`crate::head_eyes::landing`]); the answer then finds the picture
    // in the slot.
    let landing = if want != native_render::EyeFormat::Rgba { crate::head_eyes::landing(want == native_render::EyeFormat::P010) } else { None };
    let (sink, slot) = landing.unzip();
    let eye_answer = move |result: native_render::ReadbackResult, format: native_render::EyeFormat| {
        if let Some(ask) = ask {
            ask.answer(n, &result);
        }
        // A wide shot's face is not a headset frame: its stream skips it.
        if crate::vr_wide::face_read(&result, format == native_render::EyeFormat::Rgba) {
            return;
        }
        crate::head_eyes::frame_in_depth(result, format.planar_depth(), slot);
    };
    // The eye stream is its own asker: with a headset pose it is answered
    // with the two eye targets side by side at their own size, and its
    // encoder re-gates on the live client count
    // ([`crate::head_eyes::frame`]), so a client that left while the
    // frame was read costs nothing. A capture and `H2_BOOT_GFX` keep the
    // window's frame.
    if write.is_none() && !clip && shot.is_none() {
        let readback = native_render::Readback::eyes_in(want, eye_answer);
        return Some(match sink {
            Some(sink) => readback.with_eyes_sink(sink),
            None => readback,
        });
    }
    let window = native_render::Readback::new(move |result| {
        // A clip's frame is encoded and written on the clip writer's own
        // thread, so the render thread only reads it back.
        let result = match (clip, shot.is_none() && write.is_none()) {
            (true, true) => return clip_writer::send(clips, n, result),
            (true, false) => {
                clip_writer::send(clips, n, result.clone());
                result
            }
            (false, _) => result,
        };
        let png = result.and_then(|((w, h), rgba)| {
            let mut png = Vec::new();
            crate::png_out::encode_png(&mut png, &rgba, w, h)
                .map_err(|e| format!("encoding the PNG: {e}"))?;
            Ok(png)
        });
        if let Some(path) = shot {
            match &png {
                Ok(png) => {
                    if let Err(e) = std::fs::write(&path, png) {
                        eprintln!("{DIR_ENV}: {}: {e}", path.display());
                    }
                }
                Err(e) => eprintln!("{DIR_ENV}: present {n}: {e}"),
            }
        }
        if let Some(write) = write {
            let written = png.and_then(|png| {
                if let Some(dir) = write.path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                }
                std::fs::write(&write.path, &png)
                    .map_err(|e| format!("{}: {e}", write.path.display()))?;
                Ok(write.digest.then(|| live_proto::maps::Sha256::of(&png)))
            });
            capture.written(n, written);
        }
    });
    Some(if eyes { window.with_eyes(move |r| eye_answer(r, native_render::EyeFormat::Rgba)) } else { window })
}

/// Encodes and writes clip frames off the render thread. A clip's frames
/// are kept scenes in the render mailbox (`frame_scene::mailbox`), which
/// holds only a few: PNG work on the render thread let a busy machine fall
/// that far behind and drop frames, failing the clip. The thread takes
/// them in present order, which [`ClipCapture::write`] requires.
mod clip_writer {
    use std::sync::Mutex;
    use std::sync::mpsc::{Sender, channel};

    use game_render::render_agent::clip::ClipCapture;

    type Job = (&'static ClipCapture, u64, native_render::ReadbackResult);

    static JOBS: Mutex<Option<Sender<Job>>> = Mutex::new(None);

    pub fn send(clips: &'static ClipCapture, n: u64, result: native_render::ReadbackResult) {
        let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        let tx = jobs.get_or_insert_with(|| {
            let (tx, rx) = channel::<Job>();
            std::thread::Builder::new()
                .name("clip writer".into())
                .spawn(move || {
                    for (clips, n, result) in rx {
                        write(clips, n, result);
                    }
                })
                .expect("clip writer thread");
            tx
        });
        if let Err(e) = tx.send((clips, n, result)) {
            let (clips, n, result) = e.0;
            write(clips, n, result);
        }
    }

    pub fn write(clips: &ClipCapture, n: u64, result: native_render::ReadbackResult) {
        clips.write(n, 0, |path| {
            let ((w, h), rgba) = result?;
            let mut png = Vec::new();
            crate::png_out::encode_png(&mut png, &rgba, w, h)
                .map_err(|e| format!("encoding the PNG: {e}"))?;
            std::fs::write(path, png).map_err(|e| e.to_string())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_render::render_agent::{FrameProbe, Hosted};
    use agent_proto_render::FrameCaptureParams;

    /// A clip capture no test arms.
    static NO_CLIPS: ClipCapture = ClipCapture::new();
    static NO_PROBE: FrameProbe = FrameProbe::new();
    static NO_HOSTED: Hosted = Hosted::new();
    /// A frame capture no test arms.
    static NO_CAPTURE: FrameCapture = FrameCapture::new(&NO_PROBE, &NO_HOSTED);

    /// 2x2 RGBA: red, green, blue, white.
    const PIXELS: [u8; 16] = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
    ];

    #[test]
    fn an_armed_capture_reads_its_present_back_and_answers_with_the_png() {
        static PROBE: FrameProbe = FrameProbe::new();
        static HOSTED: Hosted = Hosted::new();
        static CAPTURE: FrameCapture = FrameCapture::new(&PROBE, &HOSTED);
        let dir = std::env::temp_dir().join(format!("h2-frame-writer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        CAPTURE.set_writer();
        CAPTURE.tick_ended(5);
        let seq = CAPTURE.arm(&FrameCaptureParams::default(), &dir).unwrap();

        // Nothing is wanted before the tick's present: no readback.
        assert!(readback_for(&CAPTURE, &NO_CLIPS, None, false, 6).is_none());
        CAPTURE.present(6);
        CAPTURE.tick_ended(6);
        CAPTURE.present(7);
        assert!(CAPTURE.finish(seq).is_none(), "waits for the frame owner");

        let readback =
            readback_for(&CAPTURE, &NO_CLIPS, None, false, 7).expect("present 7 is the capture's frame");
        readback.answer(Ok(((2, 2), PIXELS.to_vec())));
        let reply = CAPTURE.finish(seq).expect("answered").expect("a frame");
        let path = PathBuf::from(&reply.path);
        assert!(path.starts_with(&dir), "{}", reply.path);
        let decoder =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut out = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut out).unwrap();
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(&out[..info.buffer_size()], &PIXELS);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_capture_before_the_first_tick_reads_the_next_sealed_loading_frame() {
        static PROBE: FrameProbe = FrameProbe::new();
        static HOSTED: Hosted = Hosted::new();
        static CAPTURE: FrameCapture = FrameCapture::new(&PROBE, &HOSTED);
        let dir = std::env::temp_dir().join(format!("h2-loading-capture-{}", std::process::id()));
        CAPTURE.set_writer();
        let seq = CAPTURE.arm(&FrameCaptureParams::default(), &dir).unwrap();
        CAPTURE.present(20); // Empty swap, no sealed frame.
        CAPTURE.present(21);
        assert!(CAPTURE.wanted(20).is_none());
        let readback = readback_for(&CAPTURE, &NO_CLIPS, None, false, 21).expect("the sealed loading frame");
        readback.answer(Ok(((2, 2), PIXELS.to_vec())));
        let reply = CAPTURE.finish(seq).unwrap().unwrap();
        assert_eq!((reply.tick, reply.present), (0, 21));
        assert!(std::fs::read(&reply.path).unwrap().starts_with(b"\x89PNG"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_dropped_frame_and_a_frameless_present_fail_the_capture() {
        static PROBE: FrameProbe = FrameProbe::new();
        static HOSTED: Hosted = Hosted::new();
        static CAPTURE: FrameCapture = FrameCapture::new(&PROBE, &HOSTED);
        let dir = std::env::temp_dir();
        CAPTURE.set_writer();
        CAPTURE.tick_ended(1);
        let seq = CAPTURE.arm(&FrameCaptureParams::default(), &dir).unwrap();
        CAPTURE.tick_ended(2);
        CAPTURE.present(3);
        drop(readback_for(&CAPTURE, &NO_CLIPS, None, false, 3).unwrap());
        let e = CAPTURE.finish(seq).unwrap().unwrap_err();
        assert!(e.message.contains("replaced"), "{}", e.message);

        CAPTURE.tick_ended(3);
        let seq = CAPTURE.arm(&FrameCaptureParams::default(), &dir).unwrap();
        CAPTURE.tick_ended(4);
        CAPTURE.present(90);
        present_for(&CAPTURE, 91);
        let e = CAPTURE.finish(seq).unwrap().unwrap_err();
        assert!(e.message.contains("sealed no frame"), "{}", e.message);
    }

    #[test]
    fn an_armed_clip_reads_each_of_its_presents_back_in_order() {
        use game_render::render_agent::clip::Start;
        static CLIP: ClipCapture = ClipCapture::new();
        let dir = std::env::temp_dir().join(format!("h2-frame-writer-clip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        CLIP.set_writer(dir.clone(), 1);
        let p = CLIP.start(Start { tick: 11, ticks: 2, fps: 30 }, Some(10)).unwrap();

        // Before the clip's first tick: nothing to read.
        CLIP.bind(40, Some(10));
        assert!(readback_for(&NO_CAPTURE, &CLIP, None, false, 40).is_none());
        for (present, tick) in [(41, 11), (42, 12)] {
            CLIP.bind(present, Some(tick));
            readback_for(&NO_CAPTURE, &CLIP, None, false, present)
                .expect("a clip present is read back")
                .answer(Ok(((2, 2), PIXELS.to_vec())));
        }
        CLIP.bind(43, Some(13));
        assert!(readback_for(&NO_CAPTURE, &CLIP, None, false, 43).is_none(), "after the clip");

        // The clip writer's thread writes them.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let done = loop {
            let done = CLIP.status(p.id).unwrap();
            if done.written == done.frames || std::time::Instant::now() > deadline {
                break done;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!((done.written, done.frames), (2, 2));
        for index in 0..2 {
            let png = std::fs::read(p.path.join(format!("frame-{index:05}.png"))).unwrap();
            assert!(png.starts_with(b"\x89PNG"));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn boot_gfx_keeps_the_first_frame_and_every_nth() {
        assert_eq!(every_from(None).unwrap(), Some(30));
        assert_eq!(every_from(Some("never")).unwrap(), None);
        assert!(every_from(Some("0")).is_err());
        let shots = Shots::new(PathBuf::from("/x"), Some(10));
        assert_eq!(shots.due(7), Some(PathBuf::from("/x/frame-00007.png")));
        assert_eq!(shots.due(8), None);
        assert_eq!(shots.due(20), Some(PathBuf::from("/x/frame-00020.png")));
        assert_eq!(Shots::new(PathBuf::from("/x"), None).due(1), None);
    }

    #[test]
    fn an_eye_stream_client_reads_the_frame_even_when_nothing_else_wants_it() {
        static PROBE: FrameProbe = FrameProbe::new();
        static HOSTED: Hosted = Hosted::new();
        static CAPTURE: FrameCapture = FrameCapture::new(&PROBE, &HOSTED);
        CAPTURE.set_writer();
        CAPTURE.tick_ended(1);
        CAPTURE.present(2);
        // No capture armed, no `H2_BOOT_GFX`: without the eyes tap,
        // nothing wants the frame.
        assert!(readback_for(&CAPTURE, &NO_CLIPS, None, false, 2).is_none());
        // An eye stream client (`eyes`, as `head_eyes::wants()` passes
        // it) reads the same sealed frame. The answer reaches
        // `head_eyes::frame`, which gates on the real client count and
        // stops here: no encode, nothing to clean up.
        let readback = readback_for(&CAPTURE, &NO_CLIPS, None, true, 2).expect("the eyes tap wants the frame");
        readback.answer(Ok(((2, 2), PIXELS.to_vec())));
    }
    #[test]
    fn a_vr_capture_reads_the_frame_as_an_eye_asker_alone() {
        static PROBE: FrameProbe = FrameProbe::new();
        static HOSTED: Hosted = Hosted::new();
        static CAPTURE: FrameCapture = FrameCapture::new(&PROBE, &HOSTED);
        CAPTURE.set_writer();
        CAPTURE.tick_ended(1);
        CAPTURE.present(2);
        assert!(readback_for(&CAPTURE, &NO_CLIPS, None, false, 2).is_none(), "nothing armed, nothing read");
        let path = std::env::temp_dir().join(format!("h2-vr-eyes-{}.png", std::process::id()));
        let slot = crate::vr_capture::arm(crate::vr_capture::View::Eyes, path.clone()).unwrap();
        let readback = readback_for(&CAPTURE, &NO_CLIPS, None, false, 2).expect("the armed capture wants the frame");
        assert!(readback.wants_eyes() && !readback.wants_window(), "the eyes asker alone");
        readback.answer(Ok(((2, 2), PIXELS.to_vec())));
        let reply = slot.lock().unwrap().take().unwrap().unwrap();
        assert_eq!((reply.size, reply.present), ([2, 2], 2));
        assert!(!crate::vr_capture::pending());
        let _ = std::fs::remove_file(path);
    }
}
