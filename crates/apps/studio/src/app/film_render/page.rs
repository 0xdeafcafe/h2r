//! A film's video in a browser (docs/apps/studio-web/web-editor.md, "A film's
//! video"). The page has no thread of its own, so the video is drawn a frame
//! of the window at a time, and the browser's encoder, in a worker, takes one
//! picture after another:
//!
//! ```text
//!  FilmView::draw_when_whole ─> Taken ─> the words on it ─> FilmAsk::Frame ─┐
//!        ^                                                                 v
//!        └──────── no more than AHEAD on their way ──── FilmHeard::Took <─ encoder
//! ```

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use film_view::{FilmView, How, Taken};
use short_film::Film;
use timeline::host_clock::Instant;
use video_file::mix;

use super::{AudioClip, FinishedVideo, Options, Picture, Progress, Quality, Status, Stop, Subtitles, preview, subtitle};
use crate::web::start::{FilmAsk, FilmHeard};

/// Pictures on their way to the encoder. One of 4K is 33 MB.
const AHEAD: u64 = 3;
/// The longest the film stands still because something of it is read.
const READS: Duration = Duration::from_secs(120);
/// How often a picture of it is shown.
const SHOWS: Duration = Duration::from_millis(100);

struct Job {
    name: String,
    view: FilmView,
    film: Film,
    options: Options,
    frames: u64,
    /// The encoder is there.
    ready: bool,
    /// The next picture to draw, how many the encoder was given, and how many
    /// it has taken.
    drawn: u64,
    sent: u64,
    took: u64,
    ended: bool,
    coming: VecDeque<Taken>,
    started: Instant,
    /// When the last picture was drawn.
    moved: Instant,
    shown: Option<Instant>,
    picture: Option<Arc<Picture>>,
}

/// The video that is made, and those that are done.
#[derive(Default)]
pub struct Exports {
    active: Option<Box<Job>>,
    status: Option<Status>,
    finished: Vec<FinishedVideo>,
    asks: Vec<FilmAsk>,
}

/// The mixed sound as the encoder has it: left and right by turns.
fn bytes_of(samples: &[super::Stereo]) -> Vec<u8> {
    samples.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
}

impl Exports {
    pub fn start(&mut self, name: String, film: Film, seconds: f64, options: Options, view: FilmView, clips: &[AudioClip]) -> Result<()> {
        ensure!(self.active.is_none(), "This film is already making a video.");
        let settings = options.settings();
        settings.validate()?;
        let frames = super::frames(seconds, settings.fps)?;
        let sound = if settings.sound {
            let count = (frames as usize).checked_mul(settings.samples_per_frame()).context("The sound track is too long.")?;
            Some(bytes_of(&mix(count, clips, &Stop::default())?))
        } else {
            None
        };
        let (width, height) = options.size();
        let ask = serde_json::json!({
            "name": name, "width": width, "height": height, "fps": options.fps, "bitrate": settings.bitrate(), "frames": frames, "sound": sound.is_some(),
        });
        self.asks.push(FilmAsk::Start { ask: ask.to_string(), sound });
        let now = Instant::now();
        self.active = Some(Box::new(Job {
            name, view, film, options, frames, ready: false, drawn: 0, sent: 0, took: 0, ended: false, coming: VecDeque::new(), started: now, moved: now, shown: None, picture: None,
        }));
        self.status = Some(Status::Drawing(Progress { frame: 0, frames, picture: None, time_left: None }));
        Ok(())
    }

    /// Once a frame of the window: draws the next picture, and hands on those
    /// that came back from the device.
    pub fn step(&mut self) {
        let Some(job) = &mut self.active else { return };
        if let Err(why) = job.step(&mut self.asks) {
            self.asks.push(FilmAsk::Stop);
            self.end(Status::Failed(why));
            return;
        }
        let progress = job.progress();
        self.status = Some(if job.ended { Status::Finishing(Progress { time_left: None, ..progress }) } else { Status::Drawing(progress) });
    }

    /// What the page's encoder says.
    pub fn heard(&mut self, what: FilmHeard) {
        let Some(job) = &mut self.active else { return };
        match what {
            FilmHeard::Ready => (job.ready, job.moved) = (true, Instant::now()),
            FilmHeard::Took(n) => job.took = job.took.max(n + 1),
            FilmHeard::Failed(why) => self.end(Status::Failed(why)),
            FilmHeard::Done { name, bytes } => {
                let video = FinishedVideo { path: PathBuf::from(name), bytes, frames: job.frames, options: job.options };
                self.finished.push(video.clone());
                self.end(Status::Done(video));
            }
        }
    }

    fn end(&mut self, status: Status) {
        self.active = None;
        self.status = Some(status);
    }

    /// What the page is to be asked.
    pub fn asks(&mut self) -> Vec<FilmAsk> {
        std::mem::take(&mut self.asks)
    }

    pub fn poll(&mut self) -> Option<&Status> {
        self.status.as_ref()
    }

    pub fn stop(&mut self) -> bool {
        if self.active.is_none() {
            return false;
        }
        self.asks.push(FilmAsk::Stop);
        self.end(Status::Stopped);
        true
    }

    pub fn finished(&self) -> &[FinishedVideo] {
        &self.finished
    }
}

impl Job {
    fn at(&self, frame: u64) -> f64 {
        self.film.range.from + frame as f64 / f64::from(self.options.fps)
    }

    fn step(&mut self, asks: &mut Vec<FilmAsk>) -> Result<(), String> {
        if !self.ready || self.ended {
            return Ok(());
        }
        self.send(asks)?;
        self.draw()?;
        if self.took == self.frames {
            self.ended = true;
            asks.push(FilmAsk::End);
        }
        Ok(())
    }

    /// The oldest picture, once the device has given it back.
    fn send(&mut self, asks: &mut Vec<FilmAsk>) -> Result<(), String> {
        let Some(rows) = self.coming.front().and_then(Taken::rows) else { return Ok(()) };
        self.coming.pop_front();
        let mut pixels = rows.map_err(|why| format!("Frame {} did not come back from the graphics device: {why}", self.sent + 1))?;
        let size = self.options.size();
        if self.options.subtitles == Subtitles::OnPicture
            && let Some(text) = crate::app::film::video::captions(&self.film, self.at(self.sent), [size.0, size.1])
        {
            subtitle::draw(&mut pixels, size, &text);
        }
        if self.shown.is_none_or(|at| at.elapsed() >= SHOWS) {
            (self.shown, self.picture) = (Some(Instant::now()), Some(Arc::new(preview(&pixels, size))));
        }
        asks.push(FilmAsk::Frame { n: self.sent, pixels });
        self.sent += 1;
        Ok(())
    }

    fn draw(&mut self) -> Result<(), String> {
        if self.drawn == self.frames || self.drawn - self.took >= AHEAD {
            // The encoder's turn, not the disc's.
            self.moved = Instant::now();
            return Ok(());
        }
        let size = [self.options.size().0, self.options.size().1];
        let moment = film_desk::moment::moment(&self.film, self.at(self.drawn), size, &|_, _| None);
        let quality = if self.options.quality == Quality::Best { film_view::Quality::Best } else { film_view::Quality::Good };
        let picture = self.view.draw_when_whole(&moment, size, &How { quality, outline: None, marks: false })?;
        let Some(picture) = picture else {
            if self.moved.elapsed() > READS {
                return Err(format!("frame {} still waits after {} seconds for what is in it to be read", self.drawn + 1, READS.as_secs()));
            }
            return Ok(());
        };
        if !picture.missing.is_empty() {
            return Err(picture.missing.join(". "));
        }
        self.coming.push_back(self.view.take(&picture));
        self.drawn += 1;
        self.moved = Instant::now();
        Ok(())
    }

    fn progress(&self) -> Progress {
        let each = (self.took > 0).then(|| self.started.elapsed().as_secs_f64() / self.took as f64);
        let time_left = each.and_then(|each| Duration::try_from_secs_f64(each * (self.frames - self.took) as f64).ok());
        Progress { frame: self.took, frames: self.frames, picture: self.picture.clone(), time_left }
    }
}
