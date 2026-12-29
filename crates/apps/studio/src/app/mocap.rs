//! Acting something out in front of a camera, and a character that does it
//! (docs/apps/studio/mocap.md): the camera or the video it is read from, the
//! recording, the takes, what is cleaned of each and the clip it becomes.
//! The Motion capture page and the agent API (`mocap.view`, `mocap.do`) both
//! go through [`App::mocap_act`], so a press and a call do the same.
//!
//! The camera is opened by a press and by nothing else, and let go when the
//! page is left. Its pictures stay in memory: they are beside a take while
//! ick is open, and are sent nowhere. What is kept is where the joints were
//! ([`kept`]); the pictures are written beside it only while the person has
//! asked for that ([`Act::Pictures`]).
//!
//! `body-camera` finds the person and `mocap` puts them on the skeleton.
//! `mocap-desk` says when a recording starts and ends. The character is the
//! Pose page's ([`App::pose_character`]), so both pages show the same one.

pub(crate) mod kept;
pub(crate) mod hold;
mod motion;
pub(crate) mod names;
pub(crate) mod put;
#[cfg(all(test, feature = "native"))]
mod tests;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use body_camera::{CameraInfo, Event, From as Source, Picture, Session};
use mocap::{Clean, Fix, Frame, Joint, Take};
use mocap_desk::{Did, Ended, History, Recorder, Rules, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use timeline::host_clock::Instant;

use super::App;
use super::shell::{LinkPage, Page};
use crate::ui::kit::two_up::{Stand, TwoUp};

pub(crate) use motion::{LINES, Places};
pub use put::{Joined, Put};

/// A joint counts as seen from here on.
pub const SEEN: f32 = 0.5;
/// The longest video, in seconds.
pub const VIDEO: f64 = 300.0;
/// The video files it reads.
pub const VIDEOS: [&str; 3] = ["mp4", "mov", "m4v"];
/// How wide the pictures beside a take are, and how good.
const BESIDE: u32 = 640;
const QUALITY: u8 = 72;
/// How many frames of a video are read before the page draws again.
const AT_ONCE: usize = 8;
/// As tall as the camera takes a person to be until it has measured them.
const TALL: f32 = 1.8;

/// What the page says of where it runs.
pub(crate) struct Words {
    /// Where the pictures are, and what is done to them.
    pub private: &'static str,
    pub off: &'static str,
    /// While the camera has shown nothing yet.
    pub first: &'static str,
    pub keep: &'static str,
    /// Why the pictures cannot be kept.
    pub keep_off: Option<&'static str>,
}

#[cfg(feature = "native")]
pub(crate) const WORDS: Words = Words {
    private: "Pictures stay on this Mac",
    off: "Stand where it sees all of you, or let a video go here. The pictures stay on this Mac",
    first: "The first time, macOS asks whether ick may use the camera",
    keep: "Files of what the camera saw, beside the takes on this Mac. Without it only where your joints were is kept",
    keep_off: None,
};

/// A page sends no picture anywhere and writes none
/// (docs/apps/studio-web/web-editor.md, "A person in front of the camera").
#[cfg(not(feature = "native"))]
pub(crate) const WORDS: Words = Words {
    private: "Pictures stay in this tab",
    off: "Stand where it sees all of you, or let a video go here. The pictures stay in this tab and are gone when it closes",
    first: "The first time, your browser asks whether this site may use the camera, and what finds a person comes from this site: 24 MB",
    keep: "Files of what the camera saw",
    keep_off: Some("The page keeps no picture of you: only where your joints were"),
};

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
            Self::SetUp => ("Set up", "Choose the camera and who you become, and stand where all of you is seen"),
            Self::Record => ("Record", "Act it out. Every recording is a take, and all of them are kept"),
            Self::CleanUp => ("Clean up", "Smooth it, put the feet on the floor and trim it"),
            Self::PutIn => ("Put it in the game", "Give the character the clip, in place of one or as a new one"),
        }
    }
}

/// Where the person is read from.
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

/// Something to do on the page. `do` is its name in a call.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// A capture that is kept, by its name, or a new one.
    Open { name: Option<String> },
    Rename { name: String },
    Step { step: Step },
    /// Look for cameras again.
    Cameras {},
    /// Choose a camera, by its id.
    Camera { id: String },
    /// Turn the chosen camera on, or off.
    Look { on: bool },
    /// Make a take of a video file.
    Video { file: PathBuf },
    /// Count in and record.
    Record {},
    /// Stop and keep the take.
    Stop {},
    /// Stop and keep nothing.
    Discard {},
    Take { take: u32 },
    Best { take: u32 },
    /// Take a take off the list.
    Remove { take: u32 },
    /// Change what is cleaned: any of a take's settings, by name.
    Clean { set: serde_json::Map<String, Value> },
    /// The person's height, in metres.
    Height { height: f32 },
    /// A guess of the clip looks right: its number in the list.
    LooksRight { guess: usize },
    /// Put a joint somewhere at a time of the take, or where the playhead
    /// is: metres from the hips, as a frame has it.
    Fix { part: Joint, at: Option<f64>, to: [f32; 3] },
    /// Forget where a joint was put near a time.
    Unfix { part: Joint, at: Option<f64> },
    /// Keep the part that something happens in.
    TrimToAction {},
    /// What is looked at of the movement.
    Show { show: Show },
    /// Put the playhead at a time of the take, in seconds.
    Seek { at: f32 },
    Play { on: bool },
    /// Keep the pictures in files beside the takes, or take the files away.
    Pictures { keep: bool },
    /// Where the clip goes: over the one of that number, or beside them all.
    Over { clip: Option<usize> },
    /// How the clip joins the game's: any of [`Joined`], by name.
    Join { set: serde_json::Map<String, Value> },
    /// Look at yours in the game, or at the one it takes the place of.
    Yours { yours: bool },
    /// Write the clip into the package.
    Put {},
    /// Write it, then play the open level with it.
    Try {},
    /// Take what was written out of the package again.
    PutBack {},
    /// How the two pictures stand.
    View { view: View },
}

/// What Clean up shows of the movement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    /// The character as the clip has him, and both lines of each curve.
    #[default]
    Both,
    After,
    Before,
}

impl Show {
    pub const ALL: [Self; 3] = [Self::Both, Self::After, Self::Before];

    /// Its name, and what it is.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Both => ("Before and after", "Each curve as the camera saw it, faint, and as it is cleaned up"),
            Self::After => ("After", "Only what the clip has"),
            Self::Before => ("Before", "Only what the camera saw, on the curves and on him"),
        }
    }
}

/// [`Stand`] as a call names it.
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

/// What Undo takes back: everything a person decides about the takes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Edits {
    /// What is cleaned of each take that is on the list.
    pub takes: BTreeMap<u32, Clean>,
    pub best: Option<u32>,
    /// The pictures are kept in files with the takes.
    pub pictures: bool,
    pub joined: Joined,
}

/// A take with its pictures, one for each frame, while ick is open.
#[derive(Clone, Debug)]
pub struct Taken {
    pub id: u32,
    pub take: Arc<Take>,
    /// JPEG files in memory. Empty for a take of another day.
    pub pictures: Arc<[Arc<[u8]>]>,
}

impl Taken {
    /// Seconds.
    pub fn length(&self) -> f32 {
        self.take.frames.last().map_or(0.0, |f| f.time as f32)
    }

    /// The frame at `at` seconds.
    pub fn at(&self, at: f32) -> usize {
        self.take.frames.partition_point(|f| f.time as f32 <= at + 1e-4).saturating_sub(1)
    }
}

/// A frame while it is recorded.
#[derive(Clone, Debug)]
struct Shot {
    frame: Frame,
    picture: Option<Arc<[u8]>>,
}

/// The page's state.
pub struct Bench {
    /// What the capture is called, and its folder.
    pub name: String,
    pub step: Step,
    pub two: TwoUp,
    /// The bones over both pictures.
    pub bones: bool,
    /// Left is right, as in a mirror.
    pub mirror: bool,
    /// None before they were looked for.
    pub cameras: Option<Vec<CameraInfo>>,
    pub from: Option<From>,
    session: Option<Session>,
    /// Record was pressed, and counts in once the camera shows something.
    begins: bool,
    recorder: Recorder<Shot>,
    /// The newest picture and its number.
    pub picture: Option<(u64, Arc<Picture>)>,
    /// The person as the camera has them now. None while nobody is there.
    pub live: Option<Frame>,
    /// Somebody was looked for and is not in the picture.
    pub nobody: bool,
    /// Their height in metres, by hand or as the camera measured it.
    pub height: Option<f32>,
    pub measured: bool,
    taken: Vec<Taken>,
    next: u32,
    pub edits: History<Edits>,
    /// The take in front.
    pub take: Option<u32>,
    /// Seconds from the start of the take.
    pub head: f32,
    pub playing: bool,
    pub looping: bool,
    pub speed: f32,
    pub range: Option<[f32; 2]>,
    pub snap: bool,
    pub show: Show,
    pub put: Put,
    pub(crate) motion: motion::Motion,
    /// What the last thing did, or why it did not.
    pub said: Option<Result<String, String>>,
    /// The number of a drag: its edits are one step.
    run: u64,
    clock: Instant,
    /// The captures kept, once they were looked for.
    pub kept: Option<Vec<String>>,
}

impl Default for Bench {
    fn default() -> Self {
        Self {
            name: String::new(),
            step: Step::SetUp,
            two: TwoUp::default(),
            bones: true,
            mirror: false,
            cameras: None,
            from: None,
            session: None,
            begins: false,
            recorder: Recorder::default(),
            picture: None,
            live: None,
            nobody: false,
            height: None,
            measured: false,
            taken: Vec::new(),
            next: 1,
            edits: History::default(),
            take: None,
            head: 0.0,
            playing: false,
            looping: true,
            speed: 1.0,
            range: None,
            snap: true,
            show: Show::Both,
            put: Put::default(),
            motion: motion::Motion::default(),
            said: None,
            run: 0,
            clock: Instant::now(),
            kept: None,
        }
    }
}

impl Bench {
    pub fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    /// A camera or a video is open.
    pub fn looking(&self) -> bool {
        self.session.is_some()
    }

    pub fn state(&self) -> State {
        self.recorder.state()
    }

    pub fn busy(&self) -> bool {
        self.recorder.busy()
    }

    /// 5, 4, 3, 2, 1.
    pub fn count(&self) -> Option<u32> {
        self.recorder.count(self.now())
    }

    /// Seconds and frames of the recording so far.
    pub fn so_far(&self) -> (f64, usize) {
        let frames = self.recorder.frames();
        let long = match (&self.from, frames.first(), frames.last()) {
            (Some(From::Video(_)), Some(a), Some(b)) => b.frame.time - a.frame.time,
            _ => self.recorder.long(self.now()),
        };
        (long, frames.len())
    }

    /// The frames of the recording so far.
    pub fn recorded(&self) -> impl Iterator<Item = &Frame> {
        self.recorder.frames().iter().map(|s| &s.frame)
    }

    /// The takes on the list, the oldest first.
    pub fn takes(&self) -> impl Iterator<Item = &Taken> {
        let listed = &self.edits.now().takes;
        self.taken.iter().filter(|t| listed.contains_key(&t.id))
    }

    pub fn taken(&self) -> Option<&Taken> {
        let id = self.take?;
        self.takes().find(|t| t.id == id)
    }

    /// What is cleaned of the take in front.
    pub fn clean(&self) -> Option<&Clean> {
        self.edits.now().takes.get(&self.take?)
    }

    /// How the clip joins the game's.
    pub fn joined(&self) -> &Joined {
        &self.edits.now().joined
    }

    /// The number of the drag in hand.
    pub fn run(&self) -> u64 {
        self.run
    }

    /// The number the take being recorded gets.
    pub fn next_take(&self) -> u32 {
        self.next
    }

    /// Nothing is held any more: the next edit is a step of its own.
    pub fn settle(&mut self) {
        self.run += 1;
    }

    /// Why the camera cannot be turned on.
    pub fn no_camera(&self) -> Option<&'static str> {
        match &self.from {
            Some(From::Camera(_)) => None,
            _ if self.cameras.as_ref().is_some_and(Vec::is_empty) => Some("No camera was found. Connect one and press Refresh, or open a video file"),
            _ => Some("Choose a camera first"),
        }
    }

    /// Let the camera go.
    fn close(&mut self) {
        if let Some(session) = self.session.take() {
            session.stop();
        }
        self.recorder.throw_away();
        (self.live, self.nobody, self.picture, self.begins) = (None, false, None, false);
        self.motion.still();
    }

    /// These are the cameras there are.
    fn know(&mut self, found: Vec<CameraInfo>) {
        // A browser names none before one was allowed: the first is that one.
        let unnamed = match &self.from {
            None => true,
            Some(From::Camera(camera)) => camera.id.is_empty(),
            Some(From::Video(_)) => false,
        };
        if unnamed {
            self.from = found.first().cloned().map(From::Camera);
        }
        self.cameras = Some(found);
    }

    fn go(&mut self, take: Option<u32>) {
        if self.take != take {
            (self.take, self.head, self.playing, self.range) = (take, 0.0, false, None);
        }
    }

    /// Put a take on the list and in front. [`App::mocap_take_in`] keeps it.
    fn add(&mut self, take: Take, pictures: Vec<Arc<[u8]>>) -> u32 {
        let id = self.next;
        self.next += 1;
        self.taken.push(Taken { id, take: Arc::new(take), pictures: pictures.into() });
        self.edits.edit(&format!("Take {id}"), None, |e| {
            e.takes.insert(id, Clean::default());
        });
        self.go(Some(id));
        id
    }
}

/// `picture` for the page beside a take: smaller, and a JPEG.
fn beside(picture: &Picture) -> Option<Arc<[u8]>> {
    let (w, h) = (picture.width, picture.height);
    if w == 0 || h == 0 || picture.rgba.len() < (w * h * 4) as usize {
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

/// `of` with the settings `set` names, or why one of them is none of `whose`.
fn with<T: Serialize + serde::de::DeserializeOwned>(of: &T, set: &serde_json::Map<String, Value>, whose: &str) -> Result<T, String> {
    let mut value = serde_json::to_value(of).map_err(|e| e.to_string())?;
    let all = value.as_object_mut().ok_or("The settings did not read")?;
    for (name, to) in set {
        *all.get_mut(name).ok_or_else(|| format!("{name:?} is no setting of {whose}"))? = to.clone();
    }
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// The parts of a person the page speaks of.
pub const PARTS: [(&str, &[Joint]); 3] = [
    ("Body", &[Joint::Root, Joint::Spine, Joint::CenterShoulder, Joint::CenterHead]),
    ("Arms", &[Joint::LeftElbow, Joint::LeftWrist, Joint::RightElbow, Joint::RightWrist]),
    ("Legs and feet", &[Joint::LeftKnee, Joint::LeftAnkle, Joint::RightKnee, Joint::RightAnkle]),
];

/// Whether every one of `joints` is seen in `frame`.
pub fn seen(frame: &Frame, joints: &[Joint]) -> bool {
    joints.iter().all(|j| frame.seen[*j as usize] >= SEEN)
}

/// What a joint is called.
pub fn part_words(joint: Joint) -> &'static str {
    match joint {
        Joint::Root => "Hips",
        Joint::Spine => "Back",
        Joint::CenterShoulder => "Neck",
        Joint::CenterHead | Joint::TopHead => "Head",
        Joint::LeftShoulder => "Left shoulder",
        Joint::LeftElbow => "Left elbow",
        Joint::LeftWrist => "Left hand",
        Joint::RightShoulder => "Right shoulder",
        Joint::RightElbow => "Right elbow",
        Joint::RightWrist => "Right hand",
        Joint::LeftHip => "Left hip",
        Joint::LeftKnee => "Left knee",
        Joint::LeftAnkle => "Left foot",
        Joint::RightHip => "Right hip",
        Joint::RightKnee => "Right knee",
        Joint::RightAnkle => "Right foot",
    }
}

/// What of the person is out of the picture, and what to do.
pub fn unseen(frame: &Frame) -> Option<&'static str> {
    let feet = seen(frame, &[Joint::LeftAnkle, Joint::RightAnkle]);
    let hands = seen(frame, &[Joint::LeftWrist, Joint::RightWrist]);
    let head = seen(frame, &[Joint::CenterHead]);
    match (feet, head, hands) {
        (false, ..) => Some("Step back. Your feet are out of view."),
        (_, false, _) => Some("Step back. Your head is out of view."),
        (.., false) => Some("Your hands are not seen."),
        _ => None,
    }
}

/// What the list says of a take the camera lost nothing of.
pub const WHOLE: &str = "Seen all through";

/// What the list says of a take: how much of the person was seen.
pub fn take_words(take: &Take) -> String {
    let all = take.frames.len().max(1);
    let missed = PARTS.iter().map(|(name, joints)| (*name, take.frames.iter().filter(|f| !seen(f, joints)).count()));
    match missed.max_by_key(|(_, n)| *n).filter(|(_, n)| *n > 0) {
        None => WHOLE.to_owned(),
        Some((name, n)) => format!("{name} not seen for {}%", (n * 100).div_ceil(all)),
    }
}

#[cfg_attr(test, heard_macro::heard(looks(mocap_long)))]
impl App {
    pub(crate) fn mocap_in_front(&self) -> bool {
        self.front_page() == Page::Link(LinkPage::Mocap)
    }

    /// Do `act`. What it did is said in the status bar, and answered.
    pub fn mocap_act(&mut self, act: &Act) -> Result<String, String> {
        if self.mocap.name.is_empty() && !matches!(act, Act::Open { .. }) {
            self.mocap_open(None)?;
        }
        let done = self.mocap_do(act);
        self.mocap.said = Some(done.clone()).filter(|d| !matches!(d, Ok(words) if words.is_empty()));
        done
    }

    fn mocap_do(&mut self, act: &Act) -> Result<String, String> {
        let bench = &mut self.mocap;
        let quiet = Ok(String::new());
        match act {
            Act::Open { name } => return self.mocap_open(name.as_deref()),
            Act::Rename { name } => return self.mocap_rename(name),
            Act::Step { step } => return self.mocap_step(*step),
            Act::Cameras {} => {
                #[cfg(feature = "native")]
                bench.know(body_camera::cameras());
                // They come a little later (`mocap_news`).
                #[cfg(not(feature = "native"))]
                body_camera::page::look();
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
                    self.mocap_look()?;
                }
            }
            Act::Look { on: true } => self.mocap_look()?,
            Act::Look { on: false } => bench.close(),
            Act::Video { file } => return self.mocap_video(file.clone()),
            Act::Record {} => {
                if bench.busy() {
                    return Err("It is recording already".to_owned());
                }
                if !matches!(bench.from, Some(From::Camera(_))) {
                    // A video that was read is done: the camera is next.
                    bench.from = bench.cameras.iter().flatten().next().cloned().map(From::Camera);
                }
                self.mocap_look()?;
                let bench = &mut self.mocap;
                bench.step = Step::Record;
                // The first time, the page asks for the camera and fetches
                // what finds a person: it counts once both are there.
                if !cfg!(feature = "native") && bench.picture.is_none() {
                    bench.begins = true;
                    return Ok("The camera is starting. It counts in when there is a picture".to_owned());
                }
                let now = bench.now();
                bench.recorder.begin(Rules::CAMERA, now);
            }
            Act::Stop {} => {
                if !bench.busy() {
                    return Err("Nothing is being recorded".to_owned());
                }
                let did = bench.recorder.stop();
                return self.mocap_did(did);
            }
            Act::Discard {} => {
                let video = matches!(bench.from, Some(From::Video(_)));
                if !bench.recorder.throw_away() {
                    return Err("Nothing is being recorded".to_owned());
                }
                if video {
                    bench.close();
                }
                return Ok("Thrown away. Nothing was kept of it".to_owned());
            }
            Act::Take { take } => {
                if !bench.takes().any(|t| t.id == *take) {
                    return Err(format!("There is no take {take}"));
                }
                bench.go(Some(*take));
            }
            Act::Best { take } => {
                if !bench.takes().any(|t| t.id == *take) {
                    return Err(format!("There is no take {take}"));
                }
                let best = (bench.edits.now().best != Some(*take)).then_some(*take);
                bench.edits.edit("The best take", None, |e| e.best = best);
                return self.mocap_keep().and(quiet);
            }
            Act::Remove { take } => {
                if !bench.takes().any(|t| t.id == *take) {
                    return Err(format!("There is no take {take}"));
                }
                bench.edits.edit(&format!("Remove take {take}"), None, |e| {
                    e.takes.remove(take);
                    e.best = e.best.filter(|b| b != take);
                });
                if bench.take == Some(*take) {
                    let next = bench.takes().last().map(|t| t.id);
                    bench.go(next);
                }
                self.mocap_keep()?;
                return Ok(format!("Take {take} is off the list. Undo brings it back"));
            }
            Act::Clean { set } => {
                let clean = bench.clean().ok_or("Record a take first")?;
                let clean = with(clean, set, "a take")?;
                self.mocap_clean("Clean up", None, |c| *c = clean)?;
                return self.mocap_keep().and(quiet);
            }
            Act::Height { height } => {
                if !(0.5..=2.5).contains(height) {
                    return Err("A height is between 0.50 and 2.50 m".to_owned());
                }
                (bench.height, bench.measured) = (Some(*height), false);
            }
            Act::LooksRight { guess } => return self.mocap_looks_right(*guess),
            Act::Fix { part, at, to } => return self.mocap_fix(*part, *at, Some(*to), None),
            Act::Unfix { part, at } => return self.mocap_fix(*part, *at, None, None),
            Act::TrimToAction {} => return self.mocap_trim_to_action(),
            Act::Show { show } => bench.show = *show,
            Act::Seek { at } => {
                bench.taken().ok_or("Record a take first")?;
                if !at.is_finite() {
                    return Err("The time is no number".to_owned());
                }
                self.mocap_go(*at);
            }
            Act::Play { on } => {
                bench.taken().ok_or("Record a take first")?;
                bench.playing = *on;
            }
            Act::Pictures { keep } => return self.mocap_pictures(*keep),
            Act::Over { clip } => return self.mocap_over(*clip),
            Act::Join { set } => return self.mocap_join(set),
            Act::Yours { yours } => {
                if !*yours && let Some(why) = self.mocap_his_off() {
                    return Err(why.to_owned());
                }
                (self.mocap.put.his, self.mocap.put.head) = (!*yours, 0.0);
            }
            Act::Put {} => return self.mocap_put(),
            Act::Try {} => return self.mocap_try(),
            Act::PutBack {} => return self.mocap_put_back(),
            Act::View { view } => {
                bench.two.turn(view.stand());
            }
        }
        quiet
    }

    fn mocap_step(&mut self, step: Step) -> Result<String, String> {
        let bench = &mut self.mocap;
        if bench.busy() && step != Step::Record {
            return Err("Stop the recording first".to_owned());
        }
        if matches!(step, Step::CleanUp | Step::PutIn) {
            if bench.taken().is_none() {
                let best = bench.edits.now().best.or_else(|| bench.takes().last().map(|t| t.id));
                bench.go(Some(best.ok_or("Record a take first, or open a video file")?));
            }
            // Nobody looks at the camera there.
            bench.close();
        }
        bench.step = step;
        Ok(String::new())
    }

    /// Turn the chosen camera on.
    fn mocap_look(&mut self) -> Result<(), String> {
        let bench = &mut self.mocap;
        if let Some(why) = bench.no_camera() {
            return Err(why.to_owned());
        }
        let Some(From::Camera(camera)) = &bench.from else { return Ok(()) };
        if bench.session.is_none() {
            bench.session = Some(Session::start(Source::Camera(camera.id.clone()))?);
        }
        Ok(())
    }

    fn mocap_video(&mut self, file: PathBuf) -> Result<String, String> {
        let known = file.extension().is_some_and(|e| VIDEOS.iter().any(|v| e.eq_ignore_ascii_case(v)));
        if !known {
            return Err("That is no video ick reads: an MP4 or a MOV file is".to_owned());
        }
        let bench = &mut self.mocap;
        if bench.busy() {
            return Err("Stop the recording first".to_owned());
        }
        bench.close();
        let session = Session::start(Source::File(file.clone()))?;
        let from = From::Video(file);
        let name = from.name();
        (bench.session, bench.from, bench.step) = (Some(session), Some(from), Step::Record);
        bench.recorder.begin(Rules { limit: Some(VIDEO), ..Rules::FILE }, 0.0);
        Ok(format!("Reading {name}"))
    }

    /// Once a frame, whatever page is in front.
    pub(crate) fn mocap_tick(&mut self, dt: f32) {
        self.mocap.motion.collect();
        #[cfg(not(feature = "native"))]
        self.mocap_news();
        if self.mocap.session.is_none() && !self.mocap.playing {
            return;
        }
        if !self.mocap_in_front() {
            // The camera is never on behind the person's back.
            if self.mocap.session.is_some() {
                self.mocap.close();
                self.info("The camera is off: Motion capture is not in front");
            }
            self.mocap.playing = false;
            return;
        }
        crate::perf::keep_drawing("motion capture");
        self.mocap_plays(dt);
        for _ in 0..AT_ONCE {
            let Some(event) = self.mocap.session.as_ref().and_then(Session::next) else { break };
            self.mocap_event(event);
        }
        let bench = &mut self.mocap;
        if !matches!(bench.from, Some(From::Video(_))) {
            let now = bench.now();
            let did = bench.recorder.tick(now);
            self.mocap_told(did);
        }
    }

    /// What the camera or the video says.
    pub(crate) fn mocap_event(&mut self, event: Event) {
        let bench = &mut self.mocap;
        let video = matches!(bench.from, Some(From::Video(_)));
        if matches!(event, Event::Frame { .. } | Event::NobodyThere) && std::mem::take(&mut bench.begins) {
            let now = bench.now();
            bench.recorder.begin(Rules::CAMERA, now);
        }
        match event {
            Event::Frame { frame, picture } => {
                if (bench.height.is_none() || bench.measured)
                    && let Some(tall) = bench.session.as_ref().and_then(Session::body_height).filter(|t| t.is_finite() && *t > 0.0)
                {
                    (bench.height, bench.measured) = (Some(tall), true);
                }
                let now = if video { frame.time } else { bench.now() };
                if bench.recorder.recording() {
                    let picture = beside(&picture);
                    bench.recorder.frame(now, Shot { frame: frame.clone(), picture });
                }
                bench.show(picture);
                bench.nobody = false;
                bench.live = Some(frame);
                let (live, height) = (bench.live.clone(), bench.height);
                if let (Some(frame), Ok(rig)) = (live, self.mocap_rig()) {
                    self.mocap.motion.follow(&rig, &frame, height);
                }
                if video {
                    let did = self.mocap.recorder.tick(now);
                    self.mocap_told(did);
                }
            }
            Event::NobodyThere => {
                bench.nobody = true;
                bench.live = None;
                if let Some(untracked) = bench.session.as_ref().and_then(Session::take_untracked) {
                    bench.show(untracked.picture);
                }
            }
            Event::Ended => {
                let did = bench.recorder.source_ended();
                self.mocap_told(did);
                self.mocap.close();
            }
            Event::Refused(why) => {
                bench.close();
                self.mocap.said = Some(Err(why));
            }
        }
    }

    /// What the browser said that no session has: its cameras, and the video
    /// that was picked.
    #[cfg(not(feature = "native"))]
    fn mocap_news(&mut self) {
        use body_camera::page::News;
        for news in body_camera::page::news() {
            match news {
                News::Cameras(found) => self.mocap.know(found),
                News::Picked(_) if !self.mocap_in_front() => {
                    self.info("A video becomes a take on Animate > New motion capture. Let it go there");
                }
                News::Picked(name) => {
                    let _said = self.mocap_act(&Act::Video { file: name.into() });
                }
            }
        }
    }

    /// Say what the recorder did by itself.
    fn mocap_told(&mut self, did: Did<Shot>) {
        match did {
            Did::Nothing | Did::Started => {}
            did => {
                let done = self.mocap_did(did);
                self.mocap.said = Some(done);
            }
        }
    }

    fn mocap_did(&mut self, did: Did<Shot>) -> Result<String, String> {
        let bench = &mut self.mocap;
        let video = matches!(bench.from, Some(From::Video(_)));
        let (frames, why) = match did {
            Did::Nothing | Did::Started => return Ok(String::new()),
            Did::Empty(_) => {
                if video {
                    bench.close();
                }
                return Err(if video { "Nobody is in that video, so there is no take of it" } else { "Nobody was in view, so there is no take" }.to_owned());
            }
            Did::Kept { frames, why } => (frames, why),
        };
        let first = frames.first().map_or(0.0, |s| s.frame.time);
        // All of them have a picture, or none is of the frame beside it.
        let pictures: Option<Vec<_>> = frames.iter().map(|s| s.picture.clone()).collect();
        let source = match &bench.from {
            Some(From::Video(_)) => mocap::Source::File(bench.from.as_ref().map(From::name).unwrap_or_default()),
            Some(From::Camera(camera)) => mocap::Source::Camera(camera.name.clone()),
            None => mocap::Source::Camera(String::new()),
        };
        let take = Take {
            format: mocap::TAKE_FORMAT,
            name: format!("Take {}", bench.next),
            source,
            height: bench.height.unwrap_or(TALL),
            frames: frames.into_iter().map(|s| Frame { time: s.frame.time - first, ..s.frame }).collect(),
            shape: bench.picture.as_ref().map(|(_, p)| [p.width, p.height]).filter(|[w, h]| w * h > 0),
        };
        if video {
            bench.close();
        }
        let id = self.mocap_take_in(take, pictures.unwrap_or_default())?;
        let ended = match why {
            Ended::Stopped => "",
            Ended::WalkedOut => ": you walked out of view",
            Ended::LongEnough if video => ": the first five minutes of the video",
            Ended::LongEnough => ": it stops by itself after 30 s",
            Ended::Source if video => ": all of the video",
            Ended::Source => ": the camera stopped",
        };
        Ok(format!("Take {id} is kept{ended}"))
    }

    /// Put a take on the list and in front, and keep it.
    pub(crate) fn mocap_take_in(&mut self, take: Take, pictures: Vec<Arc<[u8]>>) -> Result<u32, String> {
        let id = self.mocap.add(take, pictures);
        // Its file is there before the list that names it.
        self.mocap_keep_take(id)?;
        self.mocap_keep()?;
        Ok(id)
    }

    /// Change what is cleaned of the take in front, as one step called
    /// `name`. Edits with the same `run` are one.
    pub fn mocap_clean(&mut self, name: &str, run: Option<u64>, change: impl FnOnce(&mut Clean)) -> Result<bool, String> {
        let bench = &mut self.mocap;
        let id = bench.taken().map(|t| t.id).ok_or("Record a take first")?;
        let changed = bench.edits.edit(name, run, |e| {
            if let Some(clean) = e.takes.get_mut(&id) {
                change(clean);
            }
        });
        Ok(changed)
    }

    /// The guess numbered `n` is right as it is: it is on the list no more.
    fn mocap_looks_right(&mut self, n: usize) -> Result<String, String> {
        let solved = self.mocap_solved_now()?;
        let guess = solved.guesses.get(n).cloned().ok_or("The camera guessed no such part")?;
        let words = format!("{} looks right", part_words(guess.part));
        self.mocap_clean(&words, None, |c| c.settled.push(guess))?;
        self.mocap_keep()?;
        Ok(words)
    }

    /// Put `part` at `to` at one time of the take, or leave it to the camera
    /// again near there. Edits with the same `run` are one step.
    pub(crate) fn mocap_fix(&mut self, part: Joint, at: Option<f64>, to: Option<[f32; 3]>, run: Option<u64>) -> Result<String, String> {
        let bench = &self.mocap;
        let long = f64::from(bench.taken().ok_or("Record a take first")?.length());
        let at = at.unwrap_or(f64::from(bench.head));
        if !(0.0..=long).contains(&at) {
            return Err(format!("The take goes from 0 to {long:.2} s"));
        }
        if part == Joint::Root {
            return Err("The hips are what the rest is measured from. Put another joint right".to_owned());
        }
        if to.is_some_and(|to| to.iter().any(|v| !v.is_finite() || v.abs() > 3.0)) {
            return Err("A joint is within 3 m of the hips".to_owned());
        }
        let near = |f: &Fix| f.part == part && (f.at - at).abs() < Fix::NEAR;
        if to.is_none() && !bench.clean().is_some_and(|c| c.fixes.iter().any(near)) {
            return Err(format!("{} was not put anywhere by hand here", part_words(part)));
        }
        let name = if to.is_some() { "Fix by hand" } else { "Leave it to the camera" };
        self.mocap_clean(name, run, |c| {
            c.fixes.retain(|f| !near(f));
            c.fixes.extend(to.map(|to| Fix { part, at, to }));
        })?;
        if run.is_none() {
            self.mocap_keep()?;
        }
        Ok(String::new())
    }

    /// Keep the part of the take that something happens in: the part that is
    /// marked on the ruler, or from the first movement to the last.
    fn mocap_trim_to_action(&mut self) -> Result<String, String> {
        let bench = &self.mocap;
        let taken = bench.taken().ok_or("Record a take first")?;
        let marked = bench.range.map(|r| r.map(f64::from));
        let [from, to] = marked.or_else(|| mocap::action(&taken.take)).ok_or("Nothing moves in this take, so there is no action to trim to")?;
        self.mocap_clean("Trim to the action", None, |c| (c.trim_start, c.trim_end) = (Some(from), Some(to)))?;
        self.mocap.range = None;
        self.mocap_keep()?;
        Ok(format!("The clip goes from {from:.1} to {to:.1} s. The rest stays in the take"))
    }

    /// Keep the pictures of the takes in files, or have no file of them.
    fn mocap_pictures(&mut self, keep: bool) -> Result<String, String> {
        if let Some(why) = WORDS.keep_off.filter(|_| keep) {
            return Err(why.to_owned());
        }
        let name = if keep { "Keep the pictures" } else { "Do not keep the pictures" };
        self.mocap.edits.edit(name, None, |e| e.pictures = keep);
        self.mocap_keep()?;
        Ok(if keep { "The pictures are kept with the takes, on this Mac only" } else { "No picture is kept in a file" }.to_owned())
    }

    /// Take a step of the page's own history.
    pub(crate) fn mocap_history(&mut self, undo: bool) {
        let bench = &mut self.mocap;
        let Some(name) = bench.edits.step(undo) else { return };
        if bench.taken().is_none() {
            let next = bench.takes().last().map(|t| t.id);
            bench.go(next);
        }
        let kept = self.mocap_keep();
        self.mocap.said = Some(kept.map(|_| format!("{}: {name}", if undo { "Undid" } else { "Redid" })));
    }

    /// How long what is played is: the take, or in the game the clip with the
    /// ones either side.
    pub(crate) fn mocap_long(&mut self) -> f32 {
        if self.mocap.step == Step::PutIn { self.mocap_game_long() } else { self.mocap.taken().map_or(0.0, Taken::length) }
    }

    /// Where the playhead of the part in front is.
    pub(crate) fn mocap_head(&self) -> f32 {
        if self.mocap.step == Step::PutIn { self.mocap.put.head } else { self.mocap.head }
    }

    /// Put the playhead at `at` seconds.
    pub(crate) fn mocap_go(&mut self, at: f32) {
        let at = at.clamp(0.0, self.mocap_long());
        if self.mocap.step == Step::PutIn {
            self.mocap.put.head = at;
        } else {
            self.mocap.head = at;
        }
    }

    fn mocap_plays(&mut self, dt: f32) {
        let game = self.mocap.step == Step::PutIn;
        let long = if !self.mocap.playing { None } else if game { Some(self.mocap_game_long()) } else { self.mocap.taken().map(Taken::length) };
        let Some(long) = long.filter(|l| *l > 0.0) else { return };
        let bench = &mut self.mocap;
        let [from, to] = bench.range.filter(|_| !game).unwrap_or([0.0, long]);
        let head = if game { &mut bench.put.head } else { &mut bench.head };
        *head += dt * bench.speed;
        if *head >= to {
            (*head, bench.playing) = if bench.looping { (from, true) } else { (to, false) };
        }
    }

    /// A video let go over the window while the page is in front.
    #[cfg(feature = "native")]
    pub(crate) fn mocap_file_drop(&mut self, path: &std::path::Path) -> bool {
        let video = path.extension().is_some_and(|e| VIDEOS.iter().any(|v| e.eq_ignore_ascii_case(v)));
        if !video || !self.mocap_in_front() {
            return false;
        }
        let _said = self.mocap_act(&Act::Video { file: path.to_owned() });
        true
    }

    /// Bring the page in front as it is.
    pub(crate) fn mocap_show(&mut self) {
        if !self.mocap_in_front() {
            self.open_link_page(LinkPage::Mocap);
        }
    }

    /// The page with nothing recorded yet. The character is who is on the Rig
    /// screen. A recording that runs is not disturbed.
    pub(crate) fn mocap_new(&mut self) {
        if !self.mocap.busy() && self.mocap.takes().next().is_some() {
            let _said = self.mocap_act(&Act::Open { name: None });
        }
        self.open_link_page(LinkPage::Mocap);
    }
}

impl Bench {
    fn show(&mut self, picture: Picture) {
        let next = self.picture.as_ref().map_or(1, |(n, _)| n + 1);
        self.picture = Some((next, Arc::new(picture)));
    }
}
