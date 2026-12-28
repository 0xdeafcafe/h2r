//! Draw a film snapshot and write its video on a worker thread. A page draws
//! it frame by frame instead ([`page`]), and the browser writes the file.

use std::path::PathBuf;
use std::sync::Arc;
#[cfg(feature = "native")]
use std::sync::Mutex;
#[cfg(feature = "native")]
use std::thread;
use std::time::Duration;
#[cfg(feature = "native")]
use std::time::Instant;

#[cfg(feature = "native")]
use anyhow::Context;
use anyhow::{Result, ensure};
#[cfg(feature = "native")]
use video_file::{Encoder, mix};
use video_file::{Pixels, SAMPLE_RATE, Settings};

pub use video_file::{AudioClip, AudioKind, Codec, Quality, Stereo, Stop};

#[cfg(not(feature = "native"))]
mod page;
mod subtitle;
#[cfg(not(feature = "native"))]
pub use page::Exports;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Wide,
    Square,
    Tall,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Resolution {
    P720,
    #[default]
    P1080,
    K4,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Subtitles {
    #[default]
    Off,
    OnPicture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub quality: Quality,
    pub shape: Shape,
    pub resolution: Resolution,
    pub fps: u32,
    pub subtitles: Subtitles,
    pub sound: bool,
    pub larger_textures: bool,
    pub codec: Codec,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            quality: Quality::Best,
            shape: Shape::Wide,
            resolution: Resolution::P1080,
            fps: 30,
            subtitles: Subtitles::OnPicture,
            sound: true,
            larger_textures: true,
            codec: Codec::H264,
        }
    }
}

impl Options {
    pub fn size(self) -> (u32, u32) {
        let (width, height) = match self.resolution {
            Resolution::P720 => (1280, 720),
            Resolution::P1080 => (1920, 1080),
            Resolution::K4 => (3840, 2160),
        };
        match self.shape {
            Shape::Wide => (width, height),
            Shape::Square => (height, height),
            Shape::Tall => (height, width),
        }
    }

    fn settings(self) -> Settings {
        let (width, height) = self.size();
        Settings {
            width,
            height,
            fps: self.fps,
            pixels: Pixels::Rgba,
            codec: self.codec,
            quality: self.quality,
            sound: self.sound,
        }
    }
}

#[cfg(feature = "native")]
#[derive(Clone, Copy, Debug)]
pub struct FrameRequest {
    /// Seconds from the snapshot's in point.
    pub time: f64,
    pub size: (u32, u32),
    pub quality: Quality,
    pub subtitles: Subtitles,
    /// Use the larger local texture for each asset for which one is ready.
    pub larger_textures: bool,
}

/// The film page adapts its normal scene and local sound readers here. The
/// source is created, used and dropped on the export thread.
#[cfg(feature = "native")]
pub trait FrameSource<F>: 'static {
    /// Draw one full-size tightly packed RGBA picture.
    fn frame(&mut self, film: &F, request: FrameRequest, stop: &Stop) -> Result<Vec<u8>>;

    /// Provide the current caption for the worker to draw onto the picture.
    /// A source that already composites its captions can leave this empty.
    fn subtitle(&mut self, _film: &F, _request: FrameRequest) -> Result<Option<String>> {
        Ok(None)
    }

    /// Resolve the snapshot's clip plan to stereo 48 kHz samples.
    fn audio(&mut self, film: &F, stop: &Stop) -> Result<Vec<AudioClip>>;
}

#[derive(Debug)]
pub struct Picture {
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub frame: u64,
    pub frames: u64,
    pub picture: Option<Arc<Picture>>,
    pub time_left: Option<Duration>,
}

#[derive(Clone, Debug)]
pub struct FinishedVideo {
    pub path: PathBuf,
    pub bytes: u64,
    pub frames: u64,
    pub options: Options,
}

#[derive(Clone, Debug)]
pub enum Status {
    Drawing(Progress),
    Finishing(Progress),
    Done(FinishedVideo),
    Stopped,
    Failed(String),
}

#[cfg(feature = "native")]
struct Job {
    stop: Stop,
    latest: Arc<Mutex<Option<Status>>>,
}

/// State owned by the film page. A single-slot mailbox carries the latest
/// progress without queuing an image for every frame.
#[cfg(feature = "native")]
#[derive(Default)]
pub struct Exports {
    active: Option<Job>,
    status: Option<Status>,
    finished: Vec<FinishedVideo>,
}

#[cfg(feature = "native")]
impl Exports {
    pub fn start<F: Send + 'static, S: FrameSource<F>>(
        &mut self,
        path: PathBuf,
        film: F,
        seconds: f64,
        options: Options,
        make_source: impl FnOnce() -> Result<S> + Send + 'static,
    ) -> Result<()> {
        self.poll();
        ensure!(self.active.is_none(), "This film is already making a video.");
        let settings = options.settings();
        settings.validate()?;
        ensure!(
            options.codec != Codec::Hevc || options.resolution == Resolution::K4,
            "Choose 4K to use HEVC."
        );
        let frames = frames(seconds, settings.fps)?;
        let path = std::path::absolute(path).context("Resolving the video output path.")?;
        let progress = Progress { frame: 0, frames, picture: None, time_left: None };
        let latest = Arc::new(Mutex::new(None));
        let stop = Stop::default();
        let worker = Job { stop: stop.clone(), latest: latest.clone() };
        thread::Builder::new().name("ick-film-export".into()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render(&worker, path, &film, frames, options, make_source)
            }));
            let status = match result {
                Ok(Ok(video)) => Status::Done(video),
                _ if worker.stop.requested() => Status::Stopped,
                Ok(Err(error)) => Status::Failed(format!("{error:#}")),
                Err(_) => Status::Failed("The film renderer stopped unexpectedly.".into()),
            };
            worker.report(status);
        }).context("Starting the film export worker.")?;
        self.active = Some(Job { stop, latest });
        self.status = Some(Status::Drawing(progress));
        Ok(())
    }

    /// Read the latest available state without waiting for the worker.
    pub fn poll(&mut self) -> Option<&Status> {
        if let Some(update) = self.active.as_ref().and_then(|job| job.latest.try_lock().ok()?.take()) {
            match &update {
                Status::Done(video) => {
                    self.finished.push(video.clone());
                    self.active = None;
                }
                Status::Stopped | Status::Failed(_) => self.active = None,
                Status::Drawing(_) | Status::Finishing(_) => {}
            }
            self.status = Some(update);
        }
        self.status.as_ref()
    }

    pub fn stop(&self) -> bool {
        self.active.as_ref().is_some_and(|job| job.stop.request())
    }

    pub fn finished(&self) -> &[FinishedVideo] {
        &self.finished
    }
}

#[cfg(feature = "native")]
impl Drop for Exports {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(feature = "native")]
impl Job {
    fn report(&self, status: Status) {
        // Release the previous preview outside the lock.
        let previous = self.latest.lock().unwrap_or_else(|e| e.into_inner()).replace(status);
        drop(previous);
    }
}

#[cfg(feature = "native")]
fn render<F, S: FrameSource<F>>(
    job: &Job,
    path: PathBuf,
    film: &F,
    frames: u64,
    options: Options,
    make_source: impl FnOnce() -> Result<S>,
) -> Result<FinishedVideo> {
    let settings = options.settings();
    let stop = &job.stop;
    let mut encoder = Encoder::open(&path, settings, stop.clone())?;
    stop.check()?;
    let mut source = make_source()?;
    stop.check()?;
    let samples_per_frame = settings.samples_per_frame();
    let audio = if settings.sound {
        let sample_count = (frames as usize).checked_mul(samples_per_frame).context("The sound track is too long.")?;
        mix(sample_count, &source.audio(film, stop)?, stop)?
    } else {
        Vec::new()
    };

    let size = options.size();
    let started = Instant::now();
    let mut last_update = started;
    for frame in 0..frames {
        stop.check()?;
        let request = FrameRequest {
            time: frame as f64 / f64::from(options.fps),
            size,
            quality: options.quality,
            subtitles: options.subtitles,
            larger_textures: options.larger_textures,
        };
        let mut pixels = source.frame(film, request, stop)
            .with_context(|| format!("Drawing frame {} of {frames}.", frame + 1))?;
        ensure!(pixels.len() == size.0 as usize * size.1 as usize * 4, "The film renderer returned an incomplete picture.");
        if request.subtitles == Subtitles::OnPicture {
            if let Some(text) = source.subtitle(film, request)? {
                subtitle::draw(&mut pixels, size, &text);
            }
        }
        let start = frame as usize * samples_per_frame;
        encoder.push(&pixels, &audio[start..start + samples_per_frame])?;

        let done = frame + 1;
        let now = Instant::now();
        if done == 1 || done == frames || now.duration_since(last_update) >= Duration::from_millis(100) {
            let preview = Arc::new(preview(&pixels, size));
            let time_left = Duration::try_from_secs_f64(now.duration_since(started).as_secs_f64() * (frames - done) as f64 / done as f64).ok();
            let progress = Progress { frame: done, frames, picture: Some(preview), time_left };
            job.report(if done == frames {
                Status::Finishing(Progress { time_left: None, ..progress })
            } else {
                Status::Drawing(progress)
            });
            last_update = now;
        }
    }
    let bytes = encoder.finish()?;
    Ok(FinishedVideo { path, bytes, frames, options })
}

/// How many pictures so many seconds of video have.
fn frames(seconds: f64, fps: u32) -> Result<u64> {
    let frames = (seconds * f64::from(fps)).ceil();
    ensure!(
        frames.is_finite() && frames > 0.0 && frames <= u32::MAX as f64,
        "Choose a valid start and end for the video."
    );
    Ok(frames as u64)
}

fn preview(pixels: &[u8], (width, height): (u32, u32)) -> Picture {
    let scale = (640.0 / f64::from(width)).min(360.0 / f64::from(height)).min(1.0);
    let out_w = (f64::from(width) * scale).round().max(1.0) as u32;
    let out_h = (f64::from(height) * scale).round().max(1.0) as u32;
    let mut rgba = Vec::with_capacity((out_w * out_h * 4) as usize);
    for y in 0..out_h {
        let y = y * height / out_h;
        for x in 0..out_w {
            let x = x * width / out_w;
            let at = ((y * width + x) * 4) as usize;
            rgba.extend_from_slice(&pixels[at..at + 4]);
        }
    }
    Picture { size: (out_w, out_h), rgba }
}

/// Convert the signed PCM stored in a film recording to stereo at 48 kHz.
pub fn recording_pcm(samples: &[i16], rate: u32, channels: u16) -> Result<Vec<Stereo>> {
    ensure!(rate > 0 && matches!(channels, 1 | 2), "The recording must be mono or stereo with a valid sample rate.");
    ensure!(samples.len().is_multiple_of(usize::from(channels)), "The recording ends in an incomplete sample.");
    let clip = super::audition::Clip { rate, channels, pcm: Arc::from(samples) };
    Ok(clip.stereo(SAMPLE_RATE).as_chunks::<2>().0.to_vec())
}
