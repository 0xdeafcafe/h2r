//! Your own lips on a character (docs/apps/studio/face-page.md): the camera
//! or the video a face is read from, the recording, the takes of a line, what
//! each stretch of one comes from and what the line is given. The My face
//! page and the agent API (`face.view`, `face.do`) both go through
//! [`App::faces_act`], so a press and a call do the same.
//!
//! The camera and the microphone are opened by a press and by nothing else,
//! and let go when the page is left. Pictures stay in memory: they are beside
//! a take while ick is open and are never written to a file. What is kept is
//! where the face's points were, and the voice ([`kept`]).
//!
//! `body-camera` finds the face, `mocap::face` measures it, and `face-desk`
//! decides what a take is made of. What comes of it goes into the sound's own
//! document as one of its steps ([`put`]).

mod kept;
mod made_up;
mod motion;
mod put;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use body_camera::face::{Event, Session};
use body_camera::{CameraInfo, From as Source, Picture};
use face_desk::{Guess, Heard, Hush, Settings};
use mocap::face::{BlendWeights, Calibration, Channel, FaceTake, Live, Overlay, PoseBinding, Sample, SourceTrack, Stretch};
use mocap_desk::{Did, Ended, History, Recorder, Rules, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sound_edit::Wave;
use sound_edit::words::{self, Word};

use super::App;
use super::audition::Clip;
use super::graph::Address;
use super::lips::{Front, Showing};
use super::shell::Page;
use crate::ui::kit::two_up::{Stand, TwoUp};

pub use motion::Face;

/// The count: lips at rest, the mouth wide open, and ready.
pub const COUNT: f64 = 3.0;
/// The longest take, in seconds.
pub const LONGEST: f64 = 60.0;
/// The video files it reads.
pub const VIDEOS: [&str; 3] = ["mp4", "mov", "m4v"];
/// How wide the pictures beside a take are, and how good.
const BESIDE: u32 = 480;
const QUALITY: u8 = 72;
/// How much of what waits is read before the page draws again.
const AT_ONCE: usize = 96;
const TICK: f64 = 1.0 / face_desk::HZ;

/// What is said on the page of what a line plays. It is all that is known.
pub const PLAYS: [(&str, &str, bool); 5] = [
    ("Mouth open", "Every line", true),
    ("Mouth shapes", "A face track", false),
    ("Brows", "A face track", false),
    ("Blinks", "A face track", false),
    ("Looks at", "Not found yet", false),
];
pub const TRACKS: &str = "A line can carry face tracks, 12 poses at once. Not tried in the game yet.";

/// The four parts of the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    #[default]
    SetUp,
    Record,
    CleanUp,
    PutIn,
}

impl Step {
    pub const ALL: [Self; 4] = [Self::SetUp, Self::Record, Self::CleanUp, Self::PutIn];

    /// Its name, and what it is for.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::SetUp => ("Set up", "Choose the camera and whose face it goes on"),
            Self::Record => ("Record", "Say the line and act it. Every recording is a take, and all of them are kept"),
            Self::CleanUp => ("Clean up", "Choose what each part of the take comes from: your face, the words or the sound"),
            Self::PutIn => ("Put it in the game", "Give the line your take"),
        }
    }
}

/// Where the face is read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum From {
    Camera(CameraInfo),
    Video(PathBuf),
}

impl From {
    pub fn name(&self) -> String {
        match self {
            Self::Camera(camera) => camera.name.clone(),
            Self::Video(file) => file.file_name().map_or_else(|| file.display().to_string(), |n| n.to_string_lossy().into_owned()),
        }
    }
}

/// Whose voice the line keeps, which its lips are timed to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Voice {
    Yours,
    #[default]
    Line,
}

/// How the two pictures stand, as a call names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    Side,
    Over,
    You,
    Character,
}

impl View {
    pub fn stand(self) -> Stand {
        match self {
            Self::Side => Stand::Side,
            Self::Over => Stand::Over,
            Self::You => Stand::First,
            Self::Character => Stand::Second,
        }
    }

    pub fn of(stand: Stand) -> Self {
        match stand {
            Stand::Side => Self::Side,
            Stand::Over => Self::Over,
            Stand::First => Self::You,
            Stand::Second => Self::Character,
        }
    }
}

/// Something to do on the page. `do` is its name in a call.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    Step { step: Step },
    /// Look for cameras again.
    Cameras {},
    /// Choose a camera, by its id.
    Camera { id: String },
    /// Turn the chosen camera and the microphone on, or off.
    Look { on: bool },
    /// Make a take of a video file.
    Video { file: PathBuf },
    /// Count in and record.
    Record {},
    /// Stop and keep the take.
    Stop {},
    /// Stop and keep nothing.
    Discard {},
    /// Stop by itself when the person stops talking.
    Hush { on: bool },
    Take { take: u32 },
    Best { take: u32 },
    /// Take a take off the list.
    Remove { take: u32 },
    /// What ticks `from` to `to` of the mouth come from.
    From { from: usize, to: usize, source: SourceTrack, weights: Option<BlendWeights> },
    /// Cut the stretch at a tick in two.
    Slice { at: usize },
    /// The guess that starts at a tick is right as it is.
    Right { at: usize },
    /// The words for every guess that nobody chose something for.
    WordsForGuesses {},
    /// Change what is chosen of the whole take, by name.
    Set { set: serde_json::Map<String, Value> },
    /// What the person says.
    Words { text: String },
    Voice { voice: Voice },
    /// Write no face track, only how open the mouth is.
    OnlyOpen { on: bool },
    /// Which control is on which frame of the character's facial poses.
    Binding { binding: Vec<PoseBinding> },
    /// Give the line the take, as one step of its sound.
    Put {},
    /// Play the voice of the take, or stop.
    Play {},
    /// Put the playhead, in seconds.
    Go { at: f32 },
    /// The turn of the head, on a node of an animation that is open.
    Head { document: u64, node: usize, first: Option<usize>, model: Option<String> },
    View { view: View },
    /// How much of the character is over the person, 0 to 1.
    Blend { to: f32 },
    /// Left is right, as in a mirror.
    Mirror { on: bool },
    Points { on: bool },
    /// The line over the picture.
    Text { on: bool },
}

/// What Undo takes back: everything a person decides about the takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Edits {
    /// What is chosen of each take that is on the list.
    pub takes: BTreeMap<u32, Settings>,
    pub best: Option<u32>,
    /// What the person says, when it is not what the line says.
    pub text: Option<String>,
    pub voice: Voice,
    pub only_open: bool,
    pub binding: Vec<PoseBinding>,
    /// The step of the sound that has what was put last. It is of this
    /// session, so it is not kept.
    #[serde(skip)]
    put: Option<u64>,
}

impl Edits {
    /// A take of this session is in the line, by the steps of this page.
    pub fn is_put(&self) -> bool {
        self.put.is_some()
    }
}

impl Default for Edits {
    fn default() -> Self {
        Self { takes: BTreeMap::new(), best: None, text: None, voice: Voice::Line, only_open: true, binding: Vec::new(), put: None }
    }
}

/// A take, with its pictures while ick is open.
#[derive(Clone, Debug)]
pub struct Taken {
    pub id: u32,
    pub take: Arc<FaceTake>,
    /// When the line starts and ends on the take's own clock.
    pub span: [f64; 2],
    pub calibration: Calibration,
    /// JPEG files in memory, each with its time. Empty for a take of another
    /// day.
    pub pictures: Arc<[(f64, Arc<[u8]>)]>,
    /// None while it is read.
    pub heard: Option<Result<Arc<Heard>, String>>,
    pub guesses: Arc<[Guess]>,
}

impl Taken {
    /// Seconds.
    pub fn length(&self) -> f32 {
        (self.span[1] - self.span[0]) as f32
    }

    pub fn ticks(&self) -> usize {
        ((self.span[1] - self.span[0]) * face_desk::HZ - 1e-6).ceil().max(0.0) as usize
    }

    /// What was seen at `at` seconds.
    pub fn at(&self, at: f32) -> Option<&mocap::face::FaceFrame> {
        let time = self.span[0] + f64::from(at) + 1e-4;
        let n = self.take.observations.partition_point(|o| o.time <= time).checked_sub(1)?;
        self.take.observations[n].face.as_ref()
    }

    /// The number of the picture at `at` seconds.
    pub fn picture(&self, at: f32) -> Option<usize> {
        let time = self.span[0] + f64::from(at) + 1e-4;
        self.pictures.partition_point(|(t, _)| *t <= time).checked_sub(1)
    }

    pub fn heard(&self) -> Option<&Arc<Heard>> {
        self.heard.as_ref()?.as_ref().ok()
    }

    /// What the list says of it.
    pub fn words(&self) -> String {
        match &self.heard {
            None => "Being read".to_owned(),
            Some(Err(why)) => why.clone(),
            Some(Ok(heard)) => face_desk::take_words(&heard.tracks, &self.guesses),
        }
    }
}

/// A recording from its first picture to its last.
struct Rolling {
    observations: Vec<mocap::face::Observation>,
    audio: Vec<mocap::face::Audio>,
    pictures: Vec<(f64, Arc<[u8]>)>,
    /// When the line starts, once the count is over.
    start: Option<f64>,
    calibration: Option<Calibration>,
    /// The person's face as an earlier take has it was used.
    earlier: bool,
    hush: Hush,
    /// What was measured since the line started, with its time from there.
    trail: Vec<(f32, Sample)>,
    /// How loud each part of the voice was, 0 to 1, with the same time.
    loud: Vec<(f32, f32)>,
}

/// The takes of one line.
#[derive(Default)]
pub struct Doc {
    taken: Vec<Taken>,
    next: u32,
    pub edits: History<Edits>,
    /// The take in front.
    pub take: Option<u32>,
    /// Seconds from the start of the take.
    pub head: f32,
    pub range: Option<[f32; 2]>,
}

/// What was made of the take in front, and what it was made of.
struct Made {
    of: (u32, Settings, String),
    words: Arc<[Word]>,
    unfit: Option<String>,
    tracks: Result<Arc<mocap::face::Tracks>, String>,
}

/// The page's state.
pub struct Bench {
    docs: BTreeMap<String, Doc>,
    /// The line whose takes are in front, as its folder is called.
    of: Option<String>,
    /// A line whose takes did not read, and why.
    unread: Option<(String, String)>,
    pub step: Step,
    pub two: TwoUp,
    pub points: bool,
    pub mirror: bool,
    pub text: bool,
    /// None before they were looked for.
    pub cameras: Option<Vec<CameraInfo>>,
    pub microphone: Option<String>,
    pub from: Option<From>,
    session: Option<Session>,
    /// It starts with the next picture.
    waits: bool,
    recorder: Recorder<()>,
    rolling: Option<Box<Rolling>>,
    /// The time of the newest picture, on the source's clock.
    now: f64,
    /// The newest picture and its number.
    pub picture: Option<(u64, Arc<Picture>)>,
    /// The face as the camera has it now. None while there is none.
    pub live: Option<mocap::face::FaceFrame>,
    follow: Live,
    pub expression: Option<Sample>,
    pub laid: Option<Overlay>,
    /// The voice now, in decibels under full.
    pub level: Option<f32>,
    pub hush: bool,
    reading: Option<(String, u32, mpsc::Receiver<Result<Heard, String>>)>,
    made: Option<Made>,
    pub playing: bool,
    /// It starts again at the end.
    pub looping: bool,
    pub speed: f32,
    pub snap: bool,
    /// The timeline has the curves alone.
    pub curves: bool,
    /// How wide and high the character's face is, once it was drawn.
    head_size: Option<[f32; 2]>,
    framed: Option<motion::Framed>,
    /// What the last thing did, or why it did not.
    pub said: Option<Result<String, String>>,
    /// The number of a drag: its edits are one step.
    run: u64,
}

impl Default for Bench {
    fn default() -> Self {
        Self {
            docs: BTreeMap::new(),
            of: None,
            unread: None,
            step: Step::SetUp,
            two: TwoUp::standing(Stand::Over),
            points: true,
            mirror: false,
            text: true,
            cameras: None,
            microphone: None,
            from: None,
            session: None,
            waits: false,
            recorder: Recorder::default(),
            rolling: None,
            now: 0.0,
            picture: None,
            live: None,
            follow: Live::default(),
            expression: None,
            laid: None,
            level: None,
            hush: true,
            reading: None,
            made: None,
            playing: false,
            looping: false,
            speed: 1.0,
            snap: true,
            curves: false,
            head_size: None,
            framed: None,
            said: None,
            run: 0,
        }
    }
}

impl Bench {
    pub fn doc(&self) -> Option<&Doc> {
        self.docs.get(self.of.as_ref()?)
    }

    fn doc_mut(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.of.as_ref()?)
    }

    /// A camera or a video is open.
    pub fn looking(&self) -> bool {
        self.session.is_some()
    }

    pub fn busy(&self) -> bool {
        self.waits || self.recorder.busy()
    }

    /// Something is being worked out: the page goes on drawing.
    pub fn working(&self) -> bool {
        self.looking() || self.reading.is_some() || self.playing
    }

    pub fn recording(&self) -> bool {
        self.recorder.recording()
    }

    pub fn state(&self) -> &'static str {
        match self.recorder.state() {
            _ if self.waits => "waiting",
            State::Idle => "idle",
            State::Counting(_) => "counting",
            State::Recording(_) => "recording",
        }
    }

    /// 3, 2, 1, and what to do in each.
    pub fn count(&self) -> Option<(u32, &'static str)> {
        let left = self.recorder.count(self.now)?;
        // A video has two, which are the first two of a person's three.
        let done = self.recorder.rules().count_in - f64::from(left);
        let words = match done as u32 {
            0 => "Rest your lips",
            1 => "Open wide",
            _ => "Ready",
        };
        Some((left, words))
    }

    /// Seconds and pictures of the recording so far.
    pub fn so_far(&self) -> (f32, usize) {
        (self.recorder.long(self.now) as f32, self.recorder.frames().len())
    }

    /// What was measured of the recording so far, and how loud it was.
    pub fn trail(&self) -> (&[(f32, Sample)], &[(f32, f32)]) {
        self.rolling.as_ref().map_or((&[], &[]), |r| (r.trail.as_slice(), r.loud.as_slice()))
    }

    /// The takes on the list, the oldest first.
    pub fn takes(&self) -> impl Iterator<Item = &Taken> {
        self.doc().into_iter().flat_map(Doc::takes)
    }

    pub fn taken(&self) -> Option<&Taken> {
        self.doc()?.taken()
    }

    pub fn settings(&self) -> Option<&Settings> {
        let doc = self.doc()?;
        doc.edits.now().takes.get(&doc.take?)
    }

    pub fn head(&self) -> f32 {
        self.doc().map_or(0.0, |d| d.head)
    }

    pub fn range(&self) -> Option<[f32; 2]> {
        self.doc()?.range
    }

    pub fn set_range(&mut self, range: Option<[f32; 2]>) {
        if let Some(doc) = self.doc_mut() {
            doc.range = range;
        }
    }

    /// The number the take being recorded gets.
    pub fn next_take(&self) -> u32 {
        self.doc().map_or(1, |d| d.next.max(1))
    }

    /// The number of the drag in hand.
    pub fn run(&self) -> u64 {
        self.run
    }

    /// Why the camera cannot be turned on.
    pub fn no_camera(&self) -> Option<&'static str> {
        match &self.from {
            Some(From::Camera(_)) => None,
            _ if self.cameras.as_ref().is_some_and(Vec::is_empty) => Some("No camera was found. Connect one and press Refresh, or open a video file"),
            _ => Some("Choose a camera first"),
        }
    }

    fn video(&self) -> bool {
        matches!(self.from, Some(From::Video(_)))
    }

    /// Let the camera and the microphone go.
    fn close(&mut self) {
        if let Some(session) = self.session.take() {
            session.stop();
        }
        self.still();
        (self.live, self.picture, self.expression, self.laid, self.level) = (None, None, None, None, None);
        self.follow = Live::default();
    }

    fn still(&mut self) {
        self.recorder.throw_away();
        (self.rolling, self.waits) = (None, false);
    }

    /// The newest calibration of this line's takes.
    fn known(&self) -> Option<Calibration> {
        self.doc()?.taken.last().map(|t| t.calibration.clone())
    }
}

impl Doc {
    pub fn takes(&self) -> impl Iterator<Item = &Taken> {
        let listed = &self.edits.now().takes;
        self.taken.iter().filter(|t| listed.contains_key(&t.id))
    }

    pub fn taken(&self) -> Option<&Taken> {
        let id = self.take?;
        self.takes().find(|t| t.id == id)
    }

    fn go(&mut self, take: Option<u32>) {
        if self.take != take {
            (self.take, self.head, self.range) = (take, 0.0, None);
        }
    }
}

/// `picture` for the page beside a take: smaller, and a JPEG.
fn beside(picture: &Picture) -> Option<Arc<[u8]>> {
    let (w, h) = (picture.width, picture.height);
    if w == 0 || h == 0 || picture.rgba.len() < w as usize * h as usize * 4 {
        return None;
    }
    let wide = w.min(BESIDE);
    let high = (h * wide / w).max(1);
    let mut rgb = Vec::with_capacity((wide * high * 3) as usize);
    for y in 0..high {
        for x in 0..wide {
            let at = ((y * h / high * w + x * w / wide) * 4) as usize;
            rgb.extend_from_slice(&picture.rgba[at..at + 3]);
        }
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, QUALITY).encode(&rgb, wide, high, image::ExtendedColorType::Rgb8).ok()?;
    Some(out.into())
}

#[cfg_attr(test, heard_macro::heard(looks(faces_line, faces_words, faces_unfit, faces_text, faces_made)))]
impl App {
    pub(crate) fn faces_in_front(&self) -> bool {
        let sound = self.frame.chain.current().is_some_and(|l| l.lens == "face" && matches!(&l.address, Address::Tag { key, .. } if key.group.0 == *b"snd!"));
        sound && !matches!(self.front_page(), Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky)
    }

    /// The line in front, and its takes with it: those that are kept are read
    /// the first time.
    pub(crate) fn faces_line(&mut self) -> Result<Arc<Showing>, String> {
        let line = match self.lips_front() {
            Front::Here(line) => line,
            Front::Silent(why) | Front::Unread(why) => return Err(why),
        };
        self.faces_of(&line)?;
        Ok(line)
    }

    /// Do `act`. What it did is said in the status bar, and answered.
    pub fn faces_act(&mut self, act: &Act) -> Result<String, String> {
        let done = self.faces_line().and_then(|line| self.faces_do(&line, act));
        self.faces.said = Some(done.clone()).filter(|d| !matches!(d, Ok(words) if words.is_empty()));
        done
    }

    fn faces_do(&mut self, line: &Arc<Showing>, act: &Act) -> Result<String, String> {
        let bench = &mut self.faces;
        let quiet = Ok(String::new());
        match act {
            Act::Step { step } => return self.faces_step(*step),
            Act::Cameras {} => {
                let found = body_camera::face::cameras();
                if bench.from.is_none() {
                    bench.from = found.first().cloned().map(From::Camera);
                }
                bench.microphone = body_camera::face::microphone();
                bench.cameras = Some(found);
            }
            Act::Camera { id } => {
                if bench.busy() {
                    return Err("Stop the recording first".to_owned());
                }
                let camera = bench.cameras.iter().flatten().find(|c| c.id == *id).cloned().ok_or("There is no such camera now. Press Refresh")?;
                let was_on = bench.looking();
                bench.close();
                bench.from = Some(From::Camera(camera));
                if was_on {
                    self.faces_look()?;
                }
            }
            Act::Look { on: true } => self.faces_look()?,
            Act::Look { on: false } => bench.close(),
            Act::Video { file } => return self.faces_video(file.clone()),
            Act::Record {} => {
                if bench.busy() {
                    return Err("It is recording already".to_owned());
                }
                if !matches!(bench.from, Some(From::Camera(_))) {
                    // A video that was read is done: the camera is next.
                    bench.from = bench.cameras.iter().flatten().next().cloned().map(From::Camera);
                }
                self.faces_look()?;
                self.sound_stop();
                let bench = &mut self.faces;
                (bench.step, bench.playing) = (Step::Record, false);
                bench.roll();
            }
            Act::Stop {} => {
                if !bench.busy() {
                    return Err("Nothing is being recorded".to_owned());
                }
                let did = bench.recorder.stop();
                return self.faces_did(did);
            }
            Act::Discard {} => {
                if !bench.busy() {
                    return Err("Nothing is being recorded".to_owned());
                }
                if bench.video() { bench.close() } else { bench.still() }
                return Ok("Thrown away. Nothing was kept of it".to_owned());
            }
            Act::Hush { on } => bench.hush = *on,
            Act::Take { take } => {
                let doc = self.faces_with(*take)?;
                doc.go(Some(*take));
                self.faces.playing = false;
            }
            Act::Best { take } => {
                let doc = self.faces_with(*take)?;
                let best = (doc.edits.now().best != Some(*take)).then_some(*take);
                doc.edits.edit("The best take", None, |e| e.best = best);
                return self.faces_keep().and(quiet);
            }
            Act::Remove { take } => {
                let doc = self.faces_with(*take)?;
                doc.edits.edit(&format!("Remove take {take}"), None, |e| {
                    e.takes.remove(take);
                    e.best = e.best.filter(|b| b != take);
                });
                if doc.take == Some(*take) {
                    let next = doc.takes().last().map(|t| t.id);
                    doc.go(next);
                }
                self.faces.playing = false;
                self.faces_keep()?;
                return Ok(format!("Take {take} is off the list. Undo brings it back"));
            }
            Act::From { from, to, source, weights } => {
                let ticks = self.faces.taken().ok_or(NO_TAKE)?.ticks();
                if from >= to || *to > ticks {
                    return Err(format!("A stretch is some of the take's {ticks} ticks, from before to after"));
                }
                let weights = (*source == SourceTrack::Blend).then(|| weights.unwrap_or(BlendWeights { face: 0.5, words: 0.5, sound: 0.0 }));
                let stretch = Stretch { from: *from, to: *to, source: *source, weights };
                self.faces_set("Comes from", None, |s| s.lay(stretch))?;
                return self.faces_keep().and(quiet);
            }
            Act::Slice { at } => {
                let ticks = self.faces.taken().ok_or(NO_TAKE)?.ticks();
                let settings = self.faces.settings().ok_or(NO_TAKE)?;
                // The face between two others is cut by what is laid on it.
                let cuts = face_desk::stretch_at(settings, ticks, *at).is_some_and(|s| s.source != SourceTrack::Face && s.from < *at);
                if !cuts {
                    return Err("Put the playhead inside a stretch of words, sound or a blend first".to_owned());
                }
                self.faces_set("Cut", None, |s| {
                    s.slice(*at);
                })?;
                return self.faces_keep().and(quiet);
            }
            Act::Right { at } => {
                if !self.faces.taken().ok_or(NO_TAKE)?.guesses.iter().any(|g| g.from == *at) {
                    return Err(format!("No guess starts at tick {at}"));
                }
                self.faces_set("Looks right", None, |s| {
                    if !s.right.contains(at) {
                        s.right.push(*at);
                        s.right.sort_unstable();
                    }
                })?;
                return self.faces_keep().and(quiet);
            }
            Act::WordsForGuesses {} => {
                let guesses = self.faces.taken().ok_or(NO_TAKE)?.guesses.clone();
                if self.faces_words().is_empty() {
                    return Err(self.faces_unfit().unwrap_or_else(|| "Type what is said first".to_owned()));
                }
                let mut count = 0;
                self.faces_set("Words for the guesses", None, |s| {
                    let right = s.right.clone();
                    for guess in guesses.iter().filter(|g| !right.contains(&g.from)) {
                        s.lay(Stretch { from: guess.from, to: guess.to, source: SourceTrack::Words, weights: None });
                        count += 1;
                    }
                })?;
                self.faces_keep()?;
                return if count == 0 { Err("There is no guess to use the words for".to_owned()) } else { Ok(format!("{count} of them come from the words")) };
            }
            Act::Set { set } => {
                let settings = self.faces.settings().ok_or(NO_TAKE)?;
                let mut value = serde_json::to_value(settings).map_err(|e| e.to_string())?;
                let all = value.as_object_mut().ok_or("The settings did not read")?;
                for (name, to) in set {
                    *all.get_mut(name).ok_or_else(|| format!("{name:?} is no setting of a take"))? = to.clone();
                }
                let settings: Settings = serde_json::from_value(value).map_err(|e| e.to_string())?;
                settings.check(self.faces.taken().ok_or(NO_TAKE)?.ticks())?;
                self.faces_set("The whole take", None, |s| *s = settings)?;
                return self.faces_keep().and(quiet);
            }
            Act::Words { text } => {
                let text = (text.trim() != line.sheet.text.trim()).then(|| text.trim().to_owned());
                self.faces_edit("The words", None, |e| e.text = text)?;
                return self.faces_keep().and(quiet);
            }
            Act::Voice { voice } => {
                self.faces_edit("The voice", None, |e| e.voice = *voice)?;
                return self.faces_keep().and(quiet);
            }
            Act::OnlyOpen { on } => {
                self.faces_edit("What the game plays", None, |e| e.only_open = *on)?;
                return self.faces_keep().and(quiet);
            }
            Act::Binding { binding } => {
                put::check(binding)?;
                self.faces_edit("Facial poses", None, |e| e.binding.clone_from(binding))?;
                return self.faces_keep().and(quiet);
            }
            Act::Put {} => return self.faces_put(line),
            Act::Play {} => return self.faces_play(line).and(quiet),
            Act::Go { at } => {
                let long = self.faces.taken().ok_or(NO_TAKE)?.length();
                self.faces_go(at.clamp(0.0, long));
            }
            Act::Head { document, node, first, model } => {
                let ticks = self.faces_key_head(*document, *node, first.unwrap_or(0), model.as_deref())?;
                return Ok(format!("The head turns over {ticks} frames of the animation"));
            }
            Act::View { view } => {
                bench.two.turn(view.stand());
            }
            Act::Blend { to } => {
                if !(0.0..=1.0).contains(to) {
                    return Err("The slider goes from 0 to 1".to_owned());
                }
                bench.two.blend = *to;
            }
            Act::Mirror { on } => bench.mirror = *on,
            Act::Points { on } => bench.points = *on,
            Act::Text { on } => bench.text = *on,
        }
        quiet
    }

    /// This line's takes, when take `id` is on their list.
    fn faces_with(&mut self, id: u32) -> Result<&mut Doc, String> {
        let none = || format!("There is no take {id}");
        let doc = self.faces.doc_mut().ok_or_else(none)?;
        if doc.takes().any(|t| t.id == id) { Ok(doc) } else { Err(none()) }
    }

    fn faces_step(&mut self, step: Step) -> Result<String, String> {
        let bench = &mut self.faces;
        if bench.busy() && step != Step::Record {
            return Err("Stop the recording first".to_owned());
        }
        if matches!(step, Step::CleanUp | Step::PutIn) {
            let doc = bench.doc_mut().ok_or(NO_TAKE)?;
            if doc.taken().is_none() {
                let best = doc.edits.now().best.or_else(|| doc.takes().last().map(|t| t.id));
                doc.go(Some(best.ok_or(NO_TAKE)?));
            }
            // Nobody looks at the camera there.
            bench.close();
        } else {
            bench.playing = false;
        }
        bench.step = step;
        Ok(String::new())
    }

    /// Turn the chosen camera on, and the microphone with it.
    fn faces_look(&mut self) -> Result<(), String> {
        let bench = &mut self.faces;
        if let Some(why) = bench.no_camera() {
            return Err(why.to_owned());
        }
        let Some(From::Camera(camera)) = &bench.from else { return Ok(()) };
        if bench.session.is_none() {
            bench.session = Some(Session::start(Source::Camera(camera.id.clone()))?);
        }
        Ok(())
    }

    fn faces_video(&mut self, file: PathBuf) -> Result<String, String> {
        if !is_video(&file) {
            return Err("That is no video ick reads: an MP4 or a MOV file is".to_owned());
        }
        if !file.is_file() {
            return Err(format!("There is no file {}", file.display()));
        }
        let bench = &mut self.faces;
        if bench.busy() {
            return Err("Stop the recording first".to_owned());
        }
        bench.close();
        let session = Session::start(Source::File(file.clone()))?;
        let from = From::Video(file);
        let name = from.name();
        (bench.session, bench.from, bench.step) = (Some(session), Some(from), Step::Record);
        bench.roll();
        Ok(format!("Reading {name}"))
    }

    /// Once a frame, whatever page is in front.
    pub(crate) fn faces_tick(&mut self, dt: f32) {
        self.faces_collect();
        if self.faces.session.is_none() && !self.faces.playing {
            return;
        }
        if !self.faces_in_front() {
            // The camera is never on behind the person's back.
            if self.faces.session.is_some() {
                self.faces.close();
                self.info("The camera and the microphone are off: My face is not in front");
            }
            if std::mem::take(&mut self.faces.playing) {
                self.sound_stop();
            }
            return;
        }
        crate::perf::keep_drawing("my face");
        self.faces_plays(dt);
        for _ in 0..AT_ONCE {
            let Some(event) = self.faces.session.as_ref().and_then(Session::next) else { break };
            self.faces_event(event);
        }
    }

    /// What the camera, the microphone or the video says.
    pub(crate) fn faces_event(&mut self, event: Event) {
        match event {
            Event::Frame { observation, picture } => self.faces_seen(observation, picture),
            Event::Audio(audio) => {
                let bench = &mut self.faces;
                bench.level = face_desk::loud(&audio.pcm);
                let camera = !bench.video();
                let Some(rolling) = &mut bench.rolling else { return };
                let stops = rolling.hush.hear(&audio, rolling.start.unwrap_or(f64::INFINITY));
                if let Some(start) = rolling.start {
                    let peak = audio.pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
                    rolling.loud.push(((audio.time - start) as f32, f32::from(peak) / 32768.0));
                }
                rolling.audio.push(audio);
                if stops && camera && bench.hush && bench.recorder.recording() {
                    let did = bench.recorder.stop();
                    self.faces_told(did);
                }
            }
            Event::Ended => {
                let did = self.faces.recorder.source_ended();
                let nothing = did == Did::Nothing && self.faces.busy();
                self.faces_told(did);
                if nothing {
                    self.faces.said = Some(Err("That ended before the line started: it needs a second of resting lips and a second of an open mouth first".to_owned()));
                }
                self.faces.close();
            }
            Event::Refused(why) => {
                self.faces.close();
                self.faces.said = Some(Err(why));
            }
        }
    }

    fn faces_seen(&mut self, seen: mocap::face::Observation, picture: Picture) {
        let bench = &mut self.faces;
        bench.now = seen.time;
        if std::mem::take(&mut bench.waits) {
            let count_in = if bench.video() { Calibration::SECONDS } else { COUNT };
            bench.recorder.begin(Rules { count_in, limit: Some(LONGEST), gone: None }, seen.time);
        }
        let did = bench.recorder.tick(seen.time);
        if did == Did::Started
            && let Err(why) = bench.starts(seen.time)
        {
            if bench.video() { bench.close() } else { bench.still() }
            bench.said = Some(Err(why));
            return;
        }
        if !matches!(did, Did::Nothing | Did::Started) {
            // The picture that is past the longest take is not of it.
            return self.faces_told(did);
        }
        let known = bench.rolling.as_ref().and_then(|r| r.calibration.clone()).or_else(|| bench.known());
        // Of no size he is laid nowhere.
        let size = bench.head_size.unwrap_or_default();
        (bench.expression, bench.laid) = match &seen.face {
            Some(face) => bench.follow.update(face, known.as_ref(), size),
            None => (None, None),
        };
        if let Some(rolling) = &mut bench.rolling {
            if let (Some(start), Some(sample)) = (rolling.start, &bench.expression) {
                rolling.trail.push(((seen.time - start) as f32, sample.clone()));
            }
            rolling.pictures.extend(beside(&picture).map(|p| (seen.time, p)));
            rolling.observations.push(seen.clone());
        }
        bench.recorder.frame(seen.time, ());
        bench.live = seen.face;
        bench.picture = Some((bench.picture.as_ref().map_or(1, |(n, _)| n + 1), Arc::new(picture)));
    }

    /// Say what the recorder did by itself.
    fn faces_told(&mut self, did: Did<()>) {
        if !matches!(did, Did::Nothing | Did::Started) {
            let done = self.faces_did(did);
            self.faces.said = Some(done);
        }
    }

    fn faces_did(&mut self, did: Did<()>) -> Result<String, String> {
        let bench = &mut self.faces;
        let video = bench.video();
        let why = match did {
            Did::Started => return Ok(String::new()),
            Did::Nothing | Did::Empty(_) => {
                if video { bench.close() } else { bench.still() }
                return Ok("Stopped before the line started. Nothing was kept".to_owned());
            }
            Did::Kept { why, .. } => why,
        };
        let rolling = bench.rolling.take().ok_or("The recording is gone")?;
        let (Some(start), Some(calibration)) = (rolling.start, rolling.calibration) else { return Err("The recording never started".to_owned()) };
        let source = match &bench.from {
            Some(From::Camera(camera)) => mocap::Source::Camera(camera.name.clone()),
            Some(from) => mocap::Source::File(from.name()),
            None => mocap::Source::File(String::new()),
        };
        let take = FaceTake { source, observations: rolling.observations, audio: rolling.audio };
        let end = take.end_time().unwrap_or(start);
        if video {
            bench.close();
        }
        let id = self.faces_add(take, [start, end], calibration, rolling.pictures)?;
        let ended = match why {
            Ended::Stopped | Ended::WalkedOut => "",
            Ended::LongEnough if video => ": the first minute of the video",
            Ended::LongEnough => ": it stops by itself after a minute",
            Ended::Source if video => ": all of the video",
            Ended::Source => ": the camera stopped",
        };
        let earlier = if rolling.earlier { ". Your lips at rest are from the take before it" } else { "" };
        Ok(format!("Take {id} is kept{ended}{earlier}"))
    }

    /// Put a take on the line's list and in front.
    pub(crate) fn faces_add(&mut self, take: FaceTake, span: [f64; 2], calibration: Calibration, pictures: Vec<(f64, Arc<[u8]>)>) -> Result<u32, String> {
        let doc = self.faces.doc_mut().ok_or("Open a line first")?;
        let id = doc.next.max(1);
        doc.next = id + 1;
        doc.taken.push(Taken { id, take: Arc::new(take), span, calibration, pictures: pictures.into(), heard: None, guesses: Vec::new().into() });
        doc.edits.edit(&format!("Take {id}"), None, |e| {
            e.takes.insert(id, Settings::default());
        });
        doc.go(Some(id));
        self.faces_keep_take(id)?;
        self.faces_keep()?;
        Ok(id)
    }

    /// Read a take that was not, one at a time and beside the page.
    fn faces_collect(&mut self) {
        if let Some((of, id, waits)) = self.faces.reading.take() {
            let heard = match waits.try_recv() {
                Ok(heard) => heard,
                Err(mpsc::TryRecvError::Empty) => {
                    self.faces.reading = Some((of, id, waits));
                    crate::perf::keep_drawing("my face");
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => Err("The take could not be read".to_owned()),
            };
            if let Some(taken) = self.faces.docs.get_mut(&of).and_then(|d| d.taken.iter_mut().find(|t| t.id == id)) {
                taken.guesses = heard.as_ref().map_or_else(|_| Vec::new(), |h| face_desk::guesses(&h.tracks, &taken.take.observations, taken.span[0])).into();
                taken.heard = Some(heard.map(Arc::new));
            }
        }
        let bench = &mut self.faces;
        let Some(of) = bench.of.clone() else { return };
        // The one in front first.
        let front = bench.taken().filter(|t| t.heard.is_none()).map(|t| t.id);
        let Some(id) = front.or_else(|| bench.takes().find(|t| t.heard.is_none()).map(|t| t.id)) else { return };
        let Some(taken) = bench.takes().find(|t| t.id == id) else { return };
        let (take, calibration, [start, end]) = (taken.take.clone(), taken.calibration.clone(), taken.span);
        let (send, waits) = mpsc::sync_channel(1);
        let job = move || {
            let _gone = send.send(Heard::read(&take, &calibration, start, end));
        };
        match std::thread::Builder::new().name("read-face-take".to_owned()).spawn(job) {
            Ok(_) => bench.reading = Some((of, id, waits)),
            Err(why) => bench.said = Some(Err(format!("The take could not be read: {why}"))),
        }
    }

    /// Change what is decided about the takes, as one step called `name`.
    /// Edits with the same `run` are one.
    pub(crate) fn faces_edit(&mut self, name: &str, run: Option<u64>, change: impl FnOnce(&mut Edits)) -> Result<bool, String> {
        let doc = self.faces.doc_mut().ok_or(NO_TAKE)?;
        Ok(doc.edits.edit(name, run, change))
    }

    /// Change what is chosen of the take in front.
    pub fn faces_set(&mut self, name: &str, run: Option<u64>, change: impl FnOnce(&mut Settings)) -> Result<bool, String> {
        let id = self.faces.taken().ok_or(NO_TAKE)?.id;
        self.faces_edit(name, run, |e| {
            if let Some(settings) = e.takes.get_mut(&id) {
                change(settings);
            }
        })
    }

    /// Take a step of the takes' own history. One that gave the line a take
    /// steps the sound too.
    pub(crate) fn faces_history(&mut self, undo: bool) {
        let Ok(line) = self.faces_line() else { return };
        let Some(doc) = self.faces.doc_mut() else { return };
        let was = doc.edits.now().put;
        let Some(name) = doc.edits.step(undo) else { return };
        let now = doc.edits.now().put;
        if was != now {
            let next = if undo { self.sound_mouth_step(line.id) } else { self.sound_mouth_redo_step(line.id) };
            if next.is_none() || next != if undo { was } else { now } {
                if let Some(doc) = self.faces.doc_mut() {
                    doc.edits.step(!undo);
                }
                self.faces.said = Some(Err("The line was changed after the take went in. Take that back on Lips first".to_owned()));
                return;
            }
            self.sound_mouth_step_in(line.id, undo);
        }
        if let Some(doc) = self.faces.doc_mut()
            && doc.taken().is_none()
        {
            let next = doc.takes().last().map(|t| t.id);
            doc.go(next);
        }
        let kept = self.faces_keep();
        self.faces.said = Some(kept.map(|()| format!("{}: {name}", if undo { "Undid" } else { "Redid" })));
    }

    /// The words of the take in front where they are said. Empty when nothing
    /// is said, or it could not be fitted ([`Self::faces_unfit`]).
    pub fn faces_words(&mut self) -> Arc<[Word]> {
        self.faces_make();
        self.faces.made.as_ref().map_or_else(|| Vec::new().into(), |m| m.words.clone())
    }

    /// Why the words are nowhere in the take.
    pub fn faces_unfit(&mut self) -> Option<String> {
        self.faces_make();
        self.faces.made.as_ref()?.unfit.clone()
    }

    /// What is said: as it was typed here, or as the line has it.
    pub fn faces_text(&mut self) -> String {
        let own = self.faces.doc().and_then(|d| d.edits.now().text.clone());
        own.or_else(|| match self.lips_front() {
            Front::Here(line) => Some(line.sheet.text.clone()),
            _ => None,
        })
        .unwrap_or_default()
    }

    /// The take in front as it was cleaned, at its own pace.
    pub fn faces_made(&mut self) -> Result<Arc<mocap::face::Tracks>, String> {
        let taken = self.faces.taken().ok_or(NO_TAKE)?;
        match &taken.heard {
            None => return Err("The take is being read".to_owned()),
            Some(Err(why)) => return Err(why.clone()),
            Some(Ok(_)) => {}
        }
        self.faces_make();
        self.faces.made.as_ref().map_or_else(|| Err(NO_TAKE.to_owned()), |m| m.tracks.clone())
    }

    fn faces_make(&mut self) {
        let text = self.faces_text();
        let bench = &mut self.faces;
        let found = bench.taken().and_then(|t| Some((t.id, t.heard()?.clone()))).zip(bench.settings().cloned());
        let Some(((id, heard), settings)) = found else {
            bench.made = None;
            return;
        };
        let of = (id, settings, text);
        if bench.made.as_ref().is_some_and(|m| m.of == of) {
            return;
        }
        // The words are fitted again only for another take or other words.
        let (words, unfit) = match bench.made.take().filter(|m| (m.of.0, &m.of.2) == (id, &of.2)) {
            Some(made) => (made.words, made.unfit),
            None => match fitted(&heard, &of.2) {
                Ok(words) => (words.into(), None),
                Err(why) => (Vec::new().into(), Some(why)),
            },
        };
        let tracks = face_desk::made(&heard, &words, &of.1).map(Arc::new);
        bench.made = Some(Made { of, words, unfit, tracks });
    }

    /// Put the playhead at `at` seconds of the take.
    pub(crate) fn faces_go(&mut self, at: f32) {
        if let Some(doc) = self.faces.doc_mut() {
            doc.head = at;
        }
        if std::mem::take(&mut self.faces.playing) {
            self.sound_stop();
        }
    }

    /// Play the take from the playhead with the voice that is kept, or stop.
    fn faces_play(&mut self, line: &Arc<Showing>) -> Result<(), String> {
        if std::mem::take(&mut self.faces.playing) {
            self.sound_stop();
            return Ok(());
        }
        let taken = self.faces.taken().ok_or(NO_TAKE)?;
        let long = taken.length();
        let heard = taken.heard().cloned();
        let [from, to] = self.faces.range().unwrap_or([0.0, long]);
        if self.faces.head() >= to - TICK as f32
            && let Some(doc) = self.faces.doc_mut()
        {
            doc.head = from;
        }
        let head = self.faces.head();
        let voice = self.faces.doc().map(|d| d.edits.now().voice).unwrap_or_default();
        self.faces.playing = true;
        // At another speed it is only looked at.
        if self.faces.speed != 1.0 {
            return Ok(());
        }
        match voice {
            Voice::Yours => {
                let Some(wave) = heard.as_ref().and_then(|h| h.voice.as_ref()) else { return Ok(()) };
                let from = ((head * wave.rate as f32) as usize).min(wave.pcm.len());
                let clip = Clip { rate: wave.rate, channels: wave.channels, pcm: Arc::from(&wave.pcm[from..]) };
                self.sound_play_clip(&clip).map(drop).map_err(super::lips::refused)
            }
            Voice::Line => {
                // Where the line is when the take is here.
                let at = self.faces_line_at(line, head);
                self.sound_play_region(line.id, line.take.0, line.take.1, (f64::from(at) * 1000.0) as u64, None).map(drop).map_err(super::lips::refused)
            }
        }
    }

    fn faces_plays(&mut self, dt: f32) {
        let bench = &mut self.faces;
        let Some(long) = bench.taken().map(Taken::length).filter(|_| bench.playing) else { return };
        let (speed, looping) = (bench.speed, bench.looping);
        let Some(doc) = bench.doc_mut() else { return };
        let [from, to] = doc.range.unwrap_or([0.0, long]);
        doc.head += dt * speed;
        if doc.head >= to {
            doc.head = if looping { from } else { to };
            bench.playing = false;
            self.sound_stop();
            if looping && let Ok(line) = self.faces_line() {
                let _said = self.faces_play(&line);
            }
        }
    }

    /// A video let go over the window while the page is in front.
    pub(crate) fn faces_file_drop(&mut self, path: &std::path::Path) -> bool {
        if !is_video(path) || !self.faces_in_front() {
            return false;
        }
        let _said = self.faces_act(&Act::Video { file: path.to_owned() });
        true
    }

    /// The page is in front: the cameras are known. None is turned on.
    pub(crate) fn faces_ready(&mut self) {
        if self.faces.cameras.is_none() {
            let _said = self.faces_act(&Act::Cameras {});
        }
    }

    /// A drag was let go of: keep what it decided.
    pub(crate) fn faces_settled(&mut self) {
        self.faces.run += 1;
        if let Err(why) = self.faces_keep() {
            self.faces.said = Some(Err(why));
        }
    }
}

impl Bench {
    /// Record from the next picture on.
    fn roll(&mut self) {
        self.recorder.throw_away();
        self.waits = true;
        self.follow = Live::default();
        self.rolling = Some(Box::new(Rolling {
            observations: Vec::new(),
            audio: Vec::new(),
            pictures: Vec::new(),
            start: None,
            calibration: None,
            earlier: false,
            hush: Hush::default(),
            trail: Vec::new(),
            loud: Vec::new(),
        }));
    }

    /// The count is over: measure the face by it.
    fn starts(&mut self, at: f64) -> Result<(), String> {
        let (video, known) = (self.video(), self.known());
        let rolling = self.rolling.as_mut().ok_or("The recording is gone")?;
        let first = rolling.observations.first().map_or(at, |o| o.time);
        let (calibration, start) = match (Calibration::from_observations(&rolling.observations, first), known) {
            (Ok(calibration), _) => (calibration, at),
            // A video that does not begin with it is all of the line.
            (Err(_), Some(known)) => {
                rolling.earlier = true;
                (known, if video { first } else { at })
            }
            (Err(why), None) => return Err(why),
        };
        (rolling.calibration, rolling.start) = (Some(calibration), Some(start));
        Ok(())
    }
}

const NO_TAKE: &str = "Record a take first, or open a video file";

fn is_video(file: &std::path::Path) -> bool {
    file.extension().is_some_and(|e| VIDEOS.iter().any(|v| e.eq_ignore_ascii_case(v)))
}

/// `text` where it is said in the take.
fn fitted(heard: &Heard, text: &str) -> Result<Vec<Word>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let voice: &Wave = heard.voice.as_ref().ok_or("The take has no voice to fit the words to")?;
    words::fit(voice, heard.ticks(), text)
}

/// What a control of the face is called.
pub fn channel_words(channel: Channel) -> &'static str {
    match channel {
        Channel::Open => "Mouth open",
        Channel::Wide => "Lips wide",
        Channel::Pucker => "Lips round",
        Channel::Closed => "Lips shut",
        Channel::UpperLip => "Upper lip up",
        Channel::LowerLip => "Lower lip down",
        Channel::Teeth => "Teeth on the lip",
        Channel::LeftBrowUp => "Left brow up",
        Channel::LeftBrowDown => "Left brow down",
        Channel::RightBrowUp => "Right brow up",
        Channel::RightBrowDown => "Right brow down",
        Channel::LeftBlink => "Left eye shut",
        Channel::RightBlink => "Right eye shut",
        Channel::LookX => "Looks to the side",
        Channel::LookY => "Looks up or down",
        Channel::Roll => "Head tilts",
        Channel::Yaw => "Head turns",
        Channel::Pitch => "Head nods",
    }
}
