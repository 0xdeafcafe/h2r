//! Making the video: how it is made, the job that runs and those that are
//! done. Every picture is asked of the film as the page asks for its own
//! (`film_desk::moment`), at the video's size.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use film_view::FilmView;
#[cfg(feature = "native")]
use film_view::How;
use host_shell::words::fixed;
use serde::{Deserialize, Serialize};
use short_film::{Film, Shape, evaluate};
use timeline::host_clock::Instant;

use crate::app::App;
use crate::app::film_render::{self as job, AudioClip, Exports, FinishedVideo, Options, Progress, Status};
#[cfg(feature = "native")]
use crate::app::film_render::{FrameRequest, FrameSource};
use crate::app::map_pack::Picture;

/// How many pictures the strip under the video has.
pub const STRIP: usize = 26;
const SMALL: u32 = 96;

/// What the pages say of where a film and its videos are.
pub(crate) struct Where {
    /// The button of a finished video.
    pub shows: &'static str,
    pub drawn: &'static str,
    pub stays: &'static str,
    pub voices: &'static str,
    pub kept: &'static str,
    pub makes: &'static str,
    pub working: &'static str,
    /// Why there is nobody and nothing to put in one.
    pub empty: &'static str,
}

/// What a line that is typed is good for.
pub(crate) const TYPED: &str = if cfg!(feature = "native") {
    "Type the words, and a voice that was taught here says them"
} else {
    "Type the words. No voice runs in the browser, so what he says is a sound of the game"
};

pub(crate) static WHERE: LazyLock<Where> = LazyLock::new(|| {
    if cfg!(feature = "native") {
        Where {
            shows: fixed("Show in Finder"),
            drawn: fixed("The video is drawn and written on this Mac"),
            stays: fixed("Everything stays on this Mac"),
            voices: fixed("A voice you typed for is made on this Mac. It is not the actor."),
            kept: fixed("It is saved on this Mac. ick does not send it anywhere."),
            makes: "Draws every frame, mixes the sound and saves an MP4 with the film",
            working: "You can keep working. The video uses the film as it was when you pressed Make the video.",
            empty: "Open a Halo 2 disc under Games",
        }
    } else {
        Where {
            shows: "Download it",
            drawn: "The video is drawn and written in this tab",
            stays: "Everything stays in this browser",
            voices: "No voice runs in the browser: what people say is a sound of the game.",
            kept: "This tab has it until it closes, and you download it. ick does not send it anywhere.",
            makes: "Draws every frame, mixes the sound and writes an MP4 for you to download",
            working: "You can keep working in this tab. The browser draws nothing while the tab is hidden, so the video waits until it is back.",
            empty: "Open a level first: who and what is in a film comes from it",
        }
    }
});
/// The longest a frame waits for the levels in it to be read.
#[cfg(feature = "native")]
const READS: Duration = Duration::from_secs(120);

/// How the video is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Make {
    /// Every frame at its best, or the quick look.
    pub best: bool,
    pub shape: Shape,
    /// Pixels along its shorter side: 720, 1080 or 2160.
    pub size: u32,
    pub fps: u32,
    pub subtitles: bool,
    pub sound: bool,
}

impl Default for Make {
    fn default() -> Self {
        Self { best: true, shape: Shape::Wide, size: 1080, fps: 30, subtitles: true, sound: true }
    }
}

/// A change to [`Make`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MakeSet {
    pub best: Option<bool>,
    pub shape: Option<Shape>,
    pub size: Option<u32>,
    pub fps: Option<u32>,
    pub subtitles: Option<bool>,
    pub sound: Option<bool>,
}

impl Make {
    pub(super) fn with(self, set: &MakeSet) -> Result<Self, String> {
        if set.size.is_some_and(|s| ![720, 1080, 2160].contains(&s)) {
            return Err("A video is 720, 1080 or 2160 pixels high".to_owned());
        }
        if set.fps.is_some_and(|f| ![30, 60].contains(&f)) {
            return Err("A video has 30 or 60 frames a second".to_owned());
        }
        Ok(Self {
            best: set.best.unwrap_or(self.best),
            shape: set.shape.unwrap_or(self.shape),
            size: set.size.unwrap_or(self.size),
            fps: set.fps.unwrap_or(self.fps),
            subtitles: set.subtitles.unwrap_or(self.subtitles),
            sound: set.sound.unwrap_or(self.sound),
        })
    }

    pub fn options(self) -> Options {
        Options {
            quality: if self.best { job::Quality::Best } else { job::Quality::Quick },
            shape: match self.shape {
                Shape::Wide => job::Shape::Wide,
                Shape::Square => job::Shape::Square,
                Shape::Tall => job::Shape::Tall,
            },
            resolution: match self.size {
                720 => job::Resolution::P720,
                2160 => job::Resolution::K4,
                _ => job::Resolution::P1080,
            },
            fps: self.fps,
            subtitles: if self.subtitles { job::Subtitles::OnPicture } else { job::Subtitles::Off },
            sound: self.sound,
            // film-view draws with the disc's textures.
            larger_textures: false,
            ..Options::default()
        }
    }
}

/// The video that is made now, or the last one.
#[derive(Clone, Debug)]
pub struct Making {
    pub name: String,
    pub path: PathBuf,
    pub make: Make,
    pub seconds: f64,
    pub started: Instant,
    pub progress: Option<Progress>,
    pub finishing: bool,
    /// One small picture for each part of the film, as they are drawn.
    pub strip: Vec<Option<Arc<Picture>>>,
    pub picture: Option<Arc<Picture>>,
    /// None while it runs.
    pub ended: Option<Result<Duration, String>>,
}

impl Making {
    pub(super) fn begun(path: PathBuf, make: Make, seconds: f64) -> Self {
        Self {
            name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            path,
            make,
            seconds,
            started: Instant::now(),
            progress: None,
            finishing: false,
            strip: vec![None; STRIP],
            picture: None,
            ended: None,
        }
    }
}

#[derive(Default)]
pub struct Videos {
    pub(super) exports: Exports,
    pub now: Option<Making>,
    /// It starts when every sound is read.
    waits: Option<(Film, Make)>,
    /// Seconds of drawing for each second of film, as the last one went.
    took: Vec<(Make, f64)>,
}

impl Videos {
    pub fn finished(&self) -> &[FinishedVideo] {
        self.exports.finished()
    }

    pub fn running(&self) -> bool {
        self.waits.is_some() || self.now.as_ref().is_some_and(|n| n.ended.is_none())
    }

    pub fn waiting(&self) -> bool {
        self.waits.is_some()
    }

    /// How long `seconds` of film would take, when one was made this way.
    pub fn about(&self, make: Make, seconds: f64) -> Option<f64> {
        let alike = |m: &Make| (m.best, m.size, m.fps) == (make.best, make.size, make.fps);
        self.took.iter().rev().find(|(m, _)| alike(m)).map(|(_, each)| each * seconds)
    }

    pub(super) fn stop(&mut self) -> Result<String, String> {
        if self.waits.take().is_some() {
            return Ok("The video is not made".to_owned());
        }
        if !self.running() {
            return Err("No video is being made".to_owned());
        }
        if self.exports.stop() { Ok("Stopping the video".to_owned()) } else { Err("It is being written already: it is done in a moment".to_owned()) }
    }

    pub(super) fn of(&self, n: usize) -> Result<&FinishedVideo, String> {
        self.finished().get(n).ok_or_else(|| "That video is not in the list".to_owned())
    }

    /// The film whose video waits for what is in it.
    #[cfg(not(feature = "native"))]
    pub(super) fn waits_for(&self) -> Option<&Film> {
        self.waits.as_ref().map(|(film, _)| film)
    }

    #[cfg(feature = "native")]
    pub(super) fn play(&self, n: usize) -> Result<String, String> {
        host_shell::files::open(&self.of(n)?.path).map(|()| String::new())
    }

    #[cfg(feature = "native")]
    pub(super) fn show(&self, n: usize) -> Result<String, String> {
        host_shell::files::reveal(&self.of(n)?.path).map(|()| String::new())
    }
}

/// A picture no wider than [`SMALL`], for the strip.
fn small(of: &job::Picture) -> Picture {
    let (w, h) = of.size;
    let wide = SMALL.min(w).max(1);
    let high = (h * wide / w.max(1)).max(1);
    let mut rgba = Vec::with_capacity((wide * high * 4) as usize);
    for y in 0..high {
        for x in 0..wide {
            let at = ((y * h / high * w + x * w / wide) * 4) as usize;
            rgba.extend_from_slice(&of.rgba[at..at + 4]);
        }
    }
    Picture { width: wide, height: high, rgba }
}

/// Draws a film on the thread its video is made on.
#[cfg(feature = "native")]
struct Drawer {
    view: FilmView,
    clips: Vec<AudioClip>,
}

#[cfg(feature = "native")]
impl FrameSource<Film> for Drawer {
    fn frame(&mut self, film: &Film, request: FrameRequest, _stop: &job::Stop) -> anyhow::Result<Vec<u8>> {
        let size = [request.size.0, request.size.1];
        let moment = film_desk::moment::moment(film, film.range.from + request.time, size, &|_, _| None);
        let quality = if request.quality == job::Quality::Best { film_view::Quality::Best } else { film_view::Quality::Good };
        let how = How { quality, outline: None, marks: false };
        let picture = self.view.draw_whole(&moment, size, &how, READS).map_err(anyhow::Error::msg)?;
        anyhow::ensure!(picture.missing.is_empty(), "{}", picture.missing.join(". "));
        self.view.read(&picture).map_err(anyhow::Error::msg)
    }

    fn subtitle(&mut self, film: &Film, request: FrameRequest) -> anyhow::Result<Option<String>> {
        Ok(captions(film, film.range.from + request.time, [request.size.0, request.size.1]))
    }

    fn audio(&mut self, _film: &Film, _stop: &job::Stop) -> anyhow::Result<Vec<AudioClip>> {
        Ok(std::mem::take(&mut self.clips))
    }
}

/// The words over the picture at `at`: what is said, or a title.
pub(crate) fn captions(film: &Film, at: f64, size: [u32; 2]) -> Option<String> {
    let frame = evaluate(film, at, size);
    let words = frame.subtitle.map(|s| s.text).into_iter().chain(frame.titles.into_iter().map(|t| t.text));
    let words: Vec<String> = words.filter(|w| !w.trim().is_empty()).collect();
    (!words.is_empty()).then(|| words.join("\n"))
}

/// `folder/name.mp4`, or with the first number that is free.
#[cfg(feature = "native")]
fn free(folder: &std::path::Path, name: &str) -> PathBuf {
    let first = folder.join(format!("{name}.mp4"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| folder.join(format!("{name} {n}.mp4"))).find(|p| !p.exists()).expect("numbers do not end")
}

#[cfg(feature = "native")]
impl App {
    pub(super) fn film_video_play(&self, n: usize) -> Result<String, String> {
        self.film.videos.play(n)
    }

    pub(super) fn film_video_show(&self, n: usize) -> Result<String, String> {
        self.film.videos.show(n)
    }
}

impl App {
    /// Make the video of the film as it is now. It is in the list when it is
    /// done, and the film can be changed meanwhile.
    pub(super) fn film_render(&mut self) -> Result<String, String> {
        if self.film.videos.running() {
            return Err("A video is being made: stop it, or wait until it is done".to_owned());
        }
        if self.film.gpu.is_none() {
            return Err("There is no graphics device to draw it with".to_owned());
        }
        let film = self.film.open()?.film().clone();
        self.film.videos.waits = Some((film, self.film.make));
        self.film_videos_tick();
        match &self.film.videos.now {
            Some(Making { ended: Some(Err(why)), .. }) if !self.film.videos.running() => Err(why.clone()),
            Some(now) if !self.film.videos.waiting() => Ok(format!("Making {}", now.name)),
            _ => Ok("The video starts when its sounds are read".to_owned()),
        }
    }

    #[cfg(feature = "native")]
    fn film_render_now(&mut self, film: Film, make: Make, clips: Vec<AudioClip>) -> Result<(), String> {
        let ctx = self.film.gpu.clone().ok_or("There is no graphics device to draw it with")?;
        let discs = self.film_discs()?;
        let folder = self.film_folder().join("videos");
        std::fs::create_dir_all(&folder).map_err(|why| format!("The videos' folder could not be made: {why}"))?;
        let path = free(&folder, &film.name);
        let seconds = film.range.to - film.range.from;
        self.film.videos.now = Some(Making::begun(path.clone(), make, seconds));
        let source = move || Ok(Drawer { view: FilmView::new(ctx, discs), clips });
        self.film.videos.exports.start(path, film, seconds, make.options(), source).map_err(|why| format!("{why:#}"))
    }

    /// Once a frame: how far the video is.
    pub(crate) fn film_videos_tick(&mut self) {
        if let Some((film, make)) = self.film.videos.waits.take() {
            let clips = if make.sound { self.film_clips(&film) } else { Ok(Vec::new()) };
            #[cfg(not(feature = "native"))]
            let clips = clips.and_then(|clips| self.film_level_in(&film).map(|()| clips));
            let started = match clips {
                Err(None) => {
                    self.film.videos.waits = Some((film, make));
                    crate::perf::keep_drawing("the video's sounds");
                    return;
                }
                Err(Some(why)) => Err(why),
                Ok(clips) => self.film_render_now(film, make, clips),
            };
            if let Err(why) = started {
                let why = format!("The video was not made: {why}");
                if let Some(now) = &mut self.film.videos.now {
                    now.ended.get_or_insert(Err(why.clone()));
                }
                self.film.said = Some(Err(why));
            }
        }
        #[cfg(not(feature = "native"))]
        self.film_video_steps();
        let videos = &mut self.film.videos;
        let Some(now) = videos.now.as_mut().filter(|n| n.ended.is_none()) else { return };
        crate::perf::keep_drawing("the video");
        let mut told = None;
        match videos.exports.poll() {
            None => {}
            Some(Status::Drawing(progress) | Status::Finishing(progress)) => {
                if let Some(picture) = &progress.picture {
                    let new = now.progress.as_ref().and_then(|p| p.picture.as_ref()).is_none_or(|p| !Arc::ptr_eq(p, picture));
                    if new {
                        now.picture = Some(Arc::new(Picture { width: picture.size.0, height: picture.size.1, rgba: picture.rgba.clone() }));
                        let n = (progress.frame.saturating_sub(1) * STRIP as u64 / progress.frames.max(1)) as usize;
                        if let Some(place) = now.strip.get_mut(n).filter(|p| p.is_none()) {
                            *place = Some(Arc::new(small(picture)));
                        }
                    }
                }
                now.progress = Some(progress.clone());
            }
            Some(Status::Done(_)) => {
                let long = now.started.elapsed();
                now.ended = Some(Ok(long));
                videos.took.push((now.make, long.as_secs_f64() / now.seconds.max(0.1)));
                told = Some(Ok(format!("{} is made", now.name)));
            }
            Some(Status::Stopped) => {
                now.ended = Some(Err("Stopped".to_owned()));
                told = Some(Ok("The video was stopped, and nothing of it is kept".to_owned()));
            }
            Some(Status::Failed(why)) => {
                now.ended = Some(Err(why.clone()));
                told = Some(Err(format!("The video was not made: {why}")));
            }
        }
        now.finishing = matches!(videos.exports.poll(), Some(Status::Finishing(_)));
        if told.is_some() {
            self.film.said = told;
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_video_is_only_made_in_sizes_there_are() {
        let make = Make::default();
        assert_eq!(make.with(&MakeSet { size: Some(720), best: Some(false), ..MakeSet::default() }).unwrap().options().size(), (1280, 720));
        assert!(make.with(&MakeSet { size: Some(1), ..MakeSet::default() }).is_err());
        assert!(make.with(&MakeSet { fps: Some(24), ..MakeSet::default() }).is_err());
    }

    #[test]
    fn a_second_video_does_not_take_the_place_of_the_first() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(free(folder.path(), "soda"), folder.path().join("soda.mp4"));
        std::fs::write(folder.path().join("soda.mp4"), "").unwrap();
        assert_eq!(free(folder.path(), "soda"), folder.path().join("soda 2.mp4"));
    }

    #[test]
    fn a_picture_of_the_strip_is_small() {
        let of = job::Picture { size: (640, 360), rgba: vec![7; 640 * 360 * 4] };
        let small = small(&of);
        assert_eq!((small.width, small.height, small.rgba.len()), (96, 54, 96 * 54 * 4));
    }
}
