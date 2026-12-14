//! `render.record`: the presented picture as a video, with a sidecar that
//! maps each video frame to its game tick (docs/extensions/agent/agent-api-render.md,
//! "render.record").
//!
//! A [`Recorder`] is one more consumer of the picture worker's pump
//! ([`super::Pictures::pump`]): when its interval is due the pump scales
//! the newest frame to the recording's fixed even size and [`Recorder::offer`]s
//! it. The frame goes over a bounded channel ([`QUEUE`]) to a writer
//! thread, so a slow encoder costs a dropped frame, never a stalled pump.
//! The writer hands each frame to a [`Sink`] and then appends its line to
//! `frames.jsonl`, so the sidecar holds exactly what the sink took: line N
//! is video frame N.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use timeline::host_clock::Instant;

use agent_proto::picture::RecordStatus;

/// Frames waiting for the writer at most; a frame offered to a full
/// queue is dropped and counted.
pub(super) const QUEUE: usize = 4;
/// The JPEG sink's quality.
const JPEG_QUALITY: u8 = 80;
/// The sidecar's name in a recording's folder.
pub(super) const SIDECAR: &str = "frames.jsonl";

/// Where a recording's frames go.
pub(super) trait Sink: Send {
    /// The next frame: `w` x `h` RGBA8, the same size every time.
    fn frame(&mut self, rgba: &[u8], w: u32, h: u32) -> io::Result<()>;
    /// No more frames: finish the file.
    fn finish(self: Box<Self>) -> io::Result<()>;
}

/// Makes the sink for a recording in `dir` at `fps` and a size, and names
/// its encoder (`ffmpeg` or `jpeg`).
pub(super) type SinkFactory =
    Box<dyn Fn(&Path, u32, (u32, u32)) -> io::Result<(Box<dyn Sink>, &'static str)> + Send + Sync>;

/// The real sinks: ffmpeg when it is installed, else numbered JPEGs.
pub(super) fn open_sink(
    dir: &Path,
    fps: u32,
    size: (u32, u32),
) -> io::Result<(Box<dyn Sink>, &'static str)> {
    if let Some(ffmpeg) = find_ffmpeg()
        && let Ok(sink) = FfmpegSink::spawn(&ffmpeg, dir, fps, size)
    {
        return Ok((Box::new(sink), "ffmpeg"));
    }
    Ok((
        Box::new(JpegSink {
            dir: dir.to_owned(),
            next: 0,
        }),
        "jpeg",
    ))
}

/// `ffmpeg` on `PATH`, else where Homebrew puts it.
fn find_ffmpeg() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|d| d.join("ffmpeg"))
        .chain(["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"].map(PathBuf::from))
        .find(|p| p.is_file())
}

/// ffmpeg's arguments: raw RGBA on stdin, H.264 in `out`.
pub(super) fn ffmpeg_args(fps: u32, size: (u32, u32), out: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    args.push(format!("{}x{}", size.0, size.1).into());
    args.push("-framerate".into());
    args.push(fps.to_string().into());
    args.extend(
        [
            "-i", "pipe:0", "-an", "-c:v", "libx264", "-preset", "veryfast", "-crf", "23",
            "-pix_fmt", "yuv420p", "-movflags", "+faststart",
        ]
        .iter()
        .map(OsString::from),
    );
    args.push(out.as_os_str().to_owned());
    args
}

struct FfmpegSink {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl FfmpegSink {
    fn spawn(ffmpeg: &Path, dir: &Path, fps: u32, size: (u32, u32)) -> io::Result<FfmpegSink> {
        let mut child = Command::new(ffmpeg)
            .args(ffmpeg_args(fps, size, &dir.join("video.mp4")))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take();
        Ok(FfmpegSink { child, stdin })
    }
}

impl Sink for FfmpegSink {
    fn frame(&mut self, rgba: &[u8], _: u32, _: u32) -> io::Result<()> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::other("ffmpeg's input is closed"))?;
        stdin.write_all(rgba)
    }

    fn finish(mut self: Box<Self>) -> io::Result<()> {
        drop(self.stdin.take());
        let out = self.child.wait_with_output()?;
        if out.status.success() {
            Ok(())
        } else {
            let said = String::from_utf8_lossy(&out.stderr);
            Err(io::Error::other(format!(
                "ffmpeg {}: {}",
                out.status,
                said.trim()
            )))
        }
    }
}

/// `frame-000000.jpg` onward, in the recording's folder.
struct JpegSink {
    dir: PathBuf,
    next: u64,
}

impl Sink for JpegSink {
    fn frame(&mut self, rgba: &[u8], w: u32, h: u32) -> io::Result<()> {
        let jpeg = super::encode_jpeg_at(rgba, (w, h), JPEG_QUALITY).map_err(io::Error::other)?;
        std::fs::write(self.dir.join(format!("frame-{:06}.jpg", self.next)), jpeg)?;
        self.next += 1;
        Ok(())
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        Ok(())
    }
}

/// The size a `src` frame records at in a `width` box: [`super::fit`]'s,
/// each side rounded down to even (yuv420p needs it), at least 2.
pub(super) fn even_fit(src: (u32, u32), width: u32) -> (u32, u32) {
    let (w, h) = super::fit(src, width);
    ((w & !1).max(2), (h & !1).max(2))
}

/// One frame on its way to the writer.
struct Frame {
    rgba: Vec<u8>,
    tick: Option<u64>,
    present: u64,
    time_ms: u64,
}

/// What the writer reports back to the pump and to status.
#[derive(Default)]
struct Shared {
    /// Frames the sink took.
    frames: AtomicU64,
    dropped: AtomicU64,
    /// The writer has stopped on an error.
    failed: AtomicBool,
    error: Mutex<Option<String>>,
}

impl Shared {
    fn fail(&self, error: String) {
        let mut slot = self.error.lock().unwrap_or_else(|e| e.into_inner());
        slot.get_or_insert(error);
        self.failed.store(true, Ordering::Release);
    }
}

/// A running recording.
pub(super) struct Recorder {
    pub(super) id: u64,
    pub(super) dir: PathBuf,
    pub(super) fps: u32,
    pub(super) size: (u32, u32),
    pub(super) encoder: &'static str,
    pub(super) interval: Duration,
    pub(super) next_due: Instant,
    started: Instant,
    tx: Option<SyncSender<Frame>>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Recorder {
    /// Starts a recording in `dir` (made here, and refused if it is
    /// there already) writing through the sink `make` builds.
    pub(super) fn start(
        id: u64,
        dir: &Path,
        fps: u32,
        size: (u32, u32),
        make: &SinkFactory,
        now: Instant,
    ) -> io::Result<Recorder> {
        std::fs::create_dir(dir)?;
        let made = (|| {
            let (sink, encoder) = make(dir, fps, size)?;
            let sidecar = File::create(dir.join(SIDECAR))?;
            Ok::<_, io::Error>((sink, encoder, sidecar))
        })();
        let (sink, encoder, sidecar) = match made {
            Ok(m) => m,
            Err(e) => {
                let _ = std::fs::remove_dir_all(dir);
                return Err(e);
            }
        };
        let shared = Arc::new(Shared::default());
        let (tx, rx) = sync_channel(QUEUE);
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("agent-record".into())
                .spawn(move || write_frames(rx, sink, sidecar, size, &shared))?
        };
        Ok(Recorder {
            id,
            dir: dir.to_owned(),
            fps,
            size,
            encoder,
            interval: Duration::from_secs(1) / fps,
            next_due: now,
            started: now,
            tx: Some(tx),
            shared,
            thread: Some(thread),
        })
    }

    /// The writer stopped on an error.
    pub(super) fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Acquire)
    }

    /// Hands the writer a frame already scaled to [`Recorder::size`]. A
    /// full queue drops it. Moves the next due time on.
    pub(super) fn offer(&mut self, now: Instant, rgba: Vec<u8>, tick: Option<u64>, present: u64) {
        self.next_due = if now.saturating_duration_since(self.next_due) >= self.interval {
            now + self.interval
        } else {
            self.next_due + self.interval
        };
        let frame = Frame {
            rgba,
            tick,
            present,
            time_ms: now.saturating_duration_since(self.started).as_millis() as u64,
        };
        let Some(tx) = &self.tx else { return };
        match tx.try_send(frame) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.shared.dropped.fetch_add(1, Ordering::Relaxed);
            }
            // The writer is gone; it said why.
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    /// The counters now; `recording` unless the writer failed.
    pub(super) fn status(&self) -> RecordStatus {
        let frames = self.shared.frames.load(Ordering::Relaxed);
        RecordStatus {
            recording: self.tx.is_some() && !self.failed(),
            id: Some(self.id),
            path: Some(self.dir.clone()),
            frames,
            dropped: self.shared.dropped.load(Ordering::Relaxed),
            seconds: frames as f64 / f64::from(self.fps),
            encoder: Some(self.encoder.into()),
            error: self
                .shared
                .error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        }
    }

    /// Closes the queue, waits for the writer to take what is in it and
    /// the sink to finish, and returns the final status.
    pub(super) fn finish(mut self) -> RecordStatus {
        self.close();
        let mut status = self.status();
        status.recording = false;
        status
    }

    fn close(&mut self) {
        drop(self.tx.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.close();
    }
}

/// The writer thread: each frame to the sink, then its line to the
/// sidecar; the sink finishes when the queue closes or a write fails.
fn write_frames(
    rx: Receiver<Frame>,
    mut sink: Box<dyn Sink>,
    mut sidecar: File,
    (w, h): (u32, u32),
    shared: &Shared,
) {
    let mut written = 0u64;
    while let Ok(f) = rx.recv() {
        let line = serde_json::json!({
            "frame": written,
            "tick": f.tick,
            "present": f.present,
            "time_ms": f.time_ms,
        });
        let wrote = sink
            .frame(&f.rgba, w, h)
            .and_then(|()| writeln!(sidecar, "{line}"));
        if let Err(e) = wrote {
            shared.fail(format!("writing frame {written}: {e}"));
            break;
        }
        written += 1;
        shared.frames.store(written, Ordering::Relaxed);
    }
    drop(rx);
    if let Err(e) = sink.finish() {
        shared.fail(format!("finishing the recording: {e}"));
    }
}
