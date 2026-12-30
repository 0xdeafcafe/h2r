//! Sounds on the Sound screen: each a many-track document of `sound-edit`
//! with its samples, the mixer that plays it and what is picked in it
//! (docs/apps/studio/design/sound.md). The screen and `mix.*` both change
//! one through [`App::mix_edit`], so a call is a step the person can undo.
//!
//! Times are whole frames at the document's own rate.
#[cfg(feature = "native")]
mod ears;
#[cfg(not(feature = "native"))]
#[path = "browser/mix_ears.rs"]
mod ears;
mod edit;
mod editing;
mod game;
mod rich;
mod files;
mod look;
mod looping;
mod loop_save;
mod open;
#[cfg(not(feature = "native"))]
#[path = "browser/mix_files.rs"]
mod page;
mod play;
mod record;
mod save;
#[cfg(feature = "native")]
mod saving;
mod take_out;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use map::TagId;
use sound_edit::mixdown::GAME_RATES;
use sound_edit::project::{Clip, Clipboard, On, Selection};
use sound_edit::spectrogram::View;
use sound_edit::{Audio, History, Loading, Looping, Mixer, Pool, Project, Wave, When};
use timeline::host_clock::Instant;

use super::shell::Doc;
use super::App;
use super::map_pack::Picture;

pub(super) use files::is_made;
pub use edit::{ClipSet, Edit, EffectOp, LineOp, TrackSet, Whose};
pub use editing::Editing;
pub use game::{KindDefaults, TakeMeasure};
pub use rich::CompareSide;
pub use look::{Lines, Look, Pitches, PlaySpeed, SoundPage};
pub use looping::{Round, rounds};
use looping::{Around, PARTS};
#[cfg(not(feature = "native"))]
pub use ears::NOT_HERE;
pub use play::{Own, heard_at};
pub use record::{ByHand, Input, OFF, Recorder, TakeOptions};
pub(super) use record::Ear;
pub(super) use ears::open as open_ear;
#[cfg(all(test, feature = "native"))]
pub(crate) use record::tests as record_tests;
pub use save::Saved;

/// The rate of a sound that begins empty.
const RATE: u32 = 44_100;
/// How long a frame of the window works on sounds.
const BUDGET: Duration = Duration::from_millis(4);

/// A command of the Sound screen, or of what opens it.
#[derive(Clone, Debug, PartialEq)]
pub enum MixAction {
    /// An empty one, in front.
    New,
    /// A WAV, a FLAC or a saved `.mix.yaml`, in front.
    Open(PathBuf),
    /// A take of a sound of the level, in front.
    Sound { tag: TagId, range: usize, permutation: usize },
    /// A track of a looping sound of the level, in front, its start, its loop
    /// and its end one after the other.
    Loop { tag: TagId, into: Looping, take: usize },
    /// A sound of a package, in front.
    Item { package: String, source: String },
    Save(u64),
    /// Gives the visitor the finished sound as a file.
    #[cfg(not(feature = "native"))]
    Download(u64),
    /// Takes the part that the sound goes into out of its looping sound.
    LoopOut(u64),
    /// Takes the take that the sound goes into out of it.
    TakeOut(u64),
    /// A change of the document. `run` names a drag, which is one step.
    Edit { mix: u64, edit: Box<Edit>, run: Option<u64> },
    /// The drag is let go of with Escape.
    PutBack { mix: u64, run: u64 },
    /// Puts a file, or a take of a sound of the level, on a track.
    Import { mix: u64, file: PathBuf, track: Option<u64>, at: u64 },
    Take { mix: u64, sound: String, track: Option<u64>, at: u64 },
    Play(u64),
    /// Plays where the end of the loop meets its start, over and over.
    Join(u64),
    /// Begins a take at the playhead, on the picked track.
    TakeBegin(u64),
    /// Ends the take and keeps it.
    TakeEnd,
    /// `stay` leaves the playhead where the sound stopped.
    Stop { stay: bool },
    /// Puts the playhead there; `heard` plays a moment of it.
    Seek { mix: u64, at: u64, heard: bool },
}

/// What a clipboard holds: clips, and the sound they play.
#[derive(Debug)]
pub struct Copied {
    clips: Clipboard,
    sounds: Vec<(String, Audio, Arc<Wave>)>,
}

/// The sounds that are open.
#[derive(Default)]
pub struct Mixes {
    open: Vec<Mix>,
    last: u64,
    playing: Option<play::Playing>,
    recorder: Option<Recorder>,
    kept: record::Kept,
    /// How many times something was taken out of a sound.
    outs: u64,
    /// What waits for a take to come from the disc, which only the browser
    /// waits for ([`super::art_reads::READING`]).
    waiting: Vec<MixAction>,
    /// Saves that wait for the game's tags to be read.
    #[cfg(feature = "native")]
    later: Vec<saving::Later>,
    /// The parts of a looping sound that are read, until all of them are, by
    /// their map, sound and take.
    pieces: Vec<((Option<String>, TagId, usize), Arc<Wave>)>,
    /// Where the file goes that the page's picker was asked for: a sound, its
    /// track and the time. A sound of its own with none.
    #[cfg(not(feature = "native"))]
    pub(super) into: Option<(u64, Option<u64>, u64)>,
}

/// The takes of the sound a document goes into, once the package is built that
/// a save of it goes to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Takes {
    /// How many there are, in the pitch range it goes into, or of the loop of
    /// a looping sound.
    pub count: usize,
    /// How many of them are the sound's own: the ones after were added to it,
    /// and can be taken out.
    pub own: usize,
    /// Whether a save can add one.
    pub adds: bool,
    /// The document the take it goes into was last saved with.
    pub saved: Option<PathBuf>,
    /// What a looping sound has and what it has a place for, in words: its
    /// tracks, their alternates and the ways out of them, its details, and
    /// one more of each.
    pub places: Vec<(Looping, String)>,
    /// Whether the part of one it goes into can be taken out.
    pub part: bool,
    /// How often a detail of one is heard, seconds, and when.
    pub every: [f64; 2],
    pub when: When,
}

/// Where a file that is being read goes.
enum Goes {
    /// It is one of the document's own.
    Source,
    Track { key: String, track: Option<u64>, at: u64, name: String },
}

/// The finished sound's loudest point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    /// 1 is as loud as a file can be.
    pub peak: f32,
    /// Samples that are louder.
    pub over: usize,
}

/// A run through the sound for its [`Level`].
struct Check {
    mixer: Mixer,
    level: Level,
    /// What it has run through, when a loop is to be cut out of it.
    samples: Vec<f32>,
}

/// A sound source that can be read again after a restart.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MixInput {
    File(PathBuf),
    Package { id: String, path: String },
}

/// One open sound.
pub struct Mix {
    pub id: u64,
    name: String,
    history: History,
    pool: Pool,
    /// The sounds as they came, by the document's key for each: what Save
    /// writes beside it.
    waves: BTreeMap<String, Arc<Wave>>,
    /// It plays once every sound of it is read.
    mixer: Option<Arc<Mutex<Mixer>>>,
    arriving: Vec<(Loading, Goes)>,
    pub overviews: sound_edit::overview::Overviews,
    spectra: look::Spectra,
    saved: Project,
    /// Its `.mix.yaml`, once there is one.
    pub path: Option<PathBuf>,
    pub(crate) opened_from: Option<MixInput>,
    /// The package a save goes to; `None` is where Studio saves.
    package: Option<String>,
    /// Counts the changes.
    pub revision: u64,
    /// The drag the last step is, when one is.
    run: Option<u64>,
    check: Option<Check>,
    level: Option<Level>,
    whole: Option<looping::Whole>,
    /// Every waveform and spectrogram on show is worked out.
    drawn: bool,
    /// The game's sound it goes into, by the map and path it was read for.
    own: Option<(String, Option<play::Own>)>,
    /// The takes of the sound it goes into, by what they were read for.
    takes: Option<(String, Takes)>,
    /// What was taken out of its sound from here, each a step of its history.
    outs: Vec<take_out::Out>,

    /// The stretch of time that is picked, on its tracks.
    pub stretch: Option<Selection>,
    pub picked: Vec<u64>,
    /// The track a paste goes to.
    pub lane: Option<u64>,
    /// Where it plays from. [`App::mix_head`] is where it has got to.
    pub head: u64,
    pub repeat: bool,
    pub look: Look,
    /// Heard as far away as this, world units.
    pub away: Option<f64>,
}

/// How loud `clip` is in the middle of each of `width` columns, from `from`
/// to `to` of its own frames.
fn gains(clip: &Clip, from: f64, to: f64, width: usize) -> impl Iterator<Item = f64> {
    let step = (to - from) / width.max(1) as f64;
    (0..width).map(move |i| {
        let mut gain = [0.0];
        clip.gains((from + (i as f64 + 0.5) * step).max(0.0) as u64, &mut gain);
        gain[0]
    })
}

impl Mix {
    fn new(id: u64, name: &str, project: Project, pool: Pool) -> Self {
        Mix {
            id,
            name: name.to_owned(),
            saved: project.clone(),
            history: History::new(project),
            pool,
            waves: BTreeMap::new(),
            mixer: None,
            arriving: Vec::new(),
            overviews: Default::default(),
            spectra: Default::default(),
            path: None,
            opened_from: None,
            package: None,
            revision: 0,
            run: None,
            check: None,
            level: None,
            whole: None,
            drawn: true,
            own: None,
            takes: None,
            outs: Vec::new(),
            stretch: None,
            picked: Vec::new(),
            lane: None,
            head: 0,
            repeat: false,
            look: Look::default(),
            away: None,
        }
    }

    pub fn project(&self) -> &Project {
        self.history.project()
    }

    pub fn rate(&self) -> u32 {
        self.project().rate
    }

    /// The document's name: the sound it goes into, else what it was opened
    /// from.
    pub fn title(&self) -> String {
        match &self.project().target {
            Some(t) => {
                let mut name = t.tag.rsplit('\\').next().unwrap_or(&t.tag).to_owned();
                if let Some(into) = t.looping {
                    if into.track > 0 {
                        name.push_str(&format!(" track {}", into.track + 1));
                    }
                    match into.detail {
                        Some(n) => name.push_str(&format!(" now and then {}", n + 1)),
                        None if into.way_out => name.push_str(" out of the alternate"),
                        None if into.alternate => name.push_str(" alternate"),
                        None => {}
                    }
                }
                if t.permutation == 0 { name } else { format!("{name} {}", t.permutation + 1) }
            }
            None => self.name.clone(),
        }
    }

    /// The path it is saved at as a new sound when it is given none: what its
    /// tab is called.
    pub fn new_path(&self) -> String {
        format!("sounds\\{}", super::slug::slug_of(&self.title()))
    }

    pub fn is_changed(&self) -> bool {
        *self.project() != self.saved
    }

    pub fn can(&self) -> (bool, bool) {
        self.history.can()
    }

    /// The name of each step Undo (`undo`), or Redo, takes, the next one
    /// first.
    pub fn step_names(&self, undo: bool) -> impl Iterator<Item = &str> {
        self.history.names(undo)
    }

    /// The steps that can be undone, the last one last.
    pub fn steps(&self) -> impl Iterator<Item = &str> {
        self.history.steps()
    }

    /// Files still being read.
    pub fn reading(&self) -> usize {
        self.arriving.len()
    }

    /// Parts that are heard as they were until a change is worked out.
    pub fn behind(&self) -> usize {
        self.mixer().map_or(0, |m| m.behind().len())
    }

    /// The finished sound's loudest point, once it has been played through.
    pub fn level(&self) -> Option<Level> {
        self.level
    }

    fn mixer(&self) -> Option<MutexGuard<'_, Mixer>> {
        // The audio thread holds it for a block at a time. One it left in a
        // panic still plays.
        self.mixer.as_ref().map(|m| m.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The package it is saved in, once it is.
    pub fn package(&self) -> Option<&str> {
        self.package.as_deref()
    }

    /// The last frame of the last clip.
    pub fn end(&self) -> u64 {
        self.project().end()
    }

    /// What a change is on: the stretch, else the picked clips, else all.
    pub fn on(&self) -> On {
        match &self.stretch {
            Some(sel) => On::Range(sel.clone()),
            None if !self.picked.is_empty() => On::Clips(self.picked.clone()),
            None => On::Clips(self.project().tracks.iter().flat_map(|t| &t.clips).map(|c| c.id).collect()),
        }
    }

    /// The part that repeats: the marked one, else the stretch, else all.
    pub fn repeats(&self) -> (u64, u64) {
        let marked = self.project().loop_points.map(|l| (l.from, l.to));
        marked.or(self.stretch.as_ref().map(|s| (s.from, s.to))).unwrap_or((0, self.end()))
    }

    /// Clip `clip`, the sound it plays before its volume and its fades, and
    /// the frame of that it starts at.
    fn plays(&self, clip: u64) -> Option<(Clip, Audio, f64)> {
        let made = self.mixer().and_then(|m| m.clip_sound(clip).cloned());
        let clip = self.history.project().clip(clip).ok()?.clone();
        // What its effects make starts with the clip. Its file does not.
        let (audio, start) = match made {
            Some(audio) => (audio, 0.0),
            None => (self.pool.get(&clip.source)?.clone(), clip.from as f64),
        };
        Some((clip, audio, start))
    }

    /// The frequencies of clip `clip` from `from` to `to` of its own frames,
    /// as loud as they are heard and spread as [`Look::scale`] says, as a
    /// picture of so many pixels. What is not worked out yet is dark.
    pub fn spectrogram(&mut self, clip: u64, from: f64, to: f64, [width, height]: [usize; 2]) -> Option<Arc<Picture>> {
        let (clip, audio, start) = self.plays(clip)?;
        let [low_hz, high_hz] = self.look.ends(audio.rate());
        let view = View { from: start + from, to: start + to, width, height, low_hz, high_hz, scale: self.look.scale };
        let gains = gains(&clip, from, to, width).map(|g| g as f32).collect();
        let (picture, whole) = self.spectra.picture(clip.id, &audio, view, gains).ok()?;
        self.drawn &= whole;
        Some(picture)
    }

    /// The lowest and highest of clip `clip` over each of `width` columns,
    /// from `from` to `to` of its own frames, as loud as it is heard. A
    /// column that is not worked out yet is flat.
    pub fn columns(&mut self, clip: u64, from: f64, to: f64, width: usize) -> Vec<[f32; 2]> {
        let Some((clip, audio, start)) = self.plays(clip) else { return Vec::new() };
        let overview = self.overviews.get(&audio);
        self.drawn &= overview.frames() >= audio.frames();
        let mut out = vec![[0.0f32; 2]; width];
        for side in 0..audio.channels() {
            let columns = overview.columns(audio.samples(), side, start + from, start + to, width);
            for (o, c) in out.iter_mut().zip(columns) {
                let c = c.unwrap_or_default();
                *o = [o[0].min(c.min), o[1].max(c.max)];
            }
        }
        for (o, gain) in out.iter_mut().zip(gains(&clip, from, to, width)) {
            *o = o.map(|v| v * gain as f32);
        }
        out
    }

    /// Bring the mixer to the document, and what is picked to what is there.
    fn settle(&mut self) -> Result<(), String> {
        let project = self.history.project();
        match &self.mixer {
            Some(mixer) => {
                let mut mixer = mixer.lock().unwrap_or_else(PoisonError::into_inner);
                if mixer.project() != project {
                    mixer.change(project, &self.pool)?;
                }
            }
            None if self.pool.check(project).is_ok() => {
                self.mixer = Some(Arc::new(Mutex::new(Mixer::begin(project, &self.pool)?)));
            }
            // Its sounds are still being read.
            None => {}
        }
        self.picked.retain(|&c| project.clip(c).is_ok());
        let there = |t: &u64| project.track(*t).is_ok();
        if let Some(sel) = &mut self.stretch {
            sel.tracks.retain(there);
        }
        self.stretch = self.stretch.take().filter(|s| !s.tracks.is_empty() && s.from < s.to);
        self.lane = self.lane.filter(there);
        // Where it loops is no change to how it sounds.
        if !self.still_whole() {
            self.check = None;
            self.level = None;
        }
        self.revision += 1;
        Ok(())
    }

    /// One change, as one step; with a `run` it had before, instead of that
    /// step.
    /// The sound that a save puts it in is at `target`, as the step that
    /// chose it, or the document it is from, now has it.
    fn place_target(&mut self, target: sound_edit::Target) {
        self.history.place_target(target);
    }

    fn step<T>(
        &mut self,
        name: &str,
        run: Option<u64>,
        f: impl FnOnce(&mut Project) -> Result<T, String>,
    ) -> Result<T, String> {
        let dragged = run.is_some() && self.run == run;
        let was = self.history.project().clone();
        let out = if dragged { self.history.instead(name, f)? } else { self.history.edit(name, f)? };
        if !dragged {
            // A drag that has not moved anything yet is no step.
            self.run = run.filter(|_| *self.history.project() != was);
        }
        if *self.history.project() == was {
            return Ok(out);
        }
        if let Err(why) = self.settle() {
            // Nothing that can't be played stays.
            self.history.forget();
            self.run = None;
            let _ = self.settle();
            return Err(why);
        }
        Ok(out)
    }

    /// The last step undone, or made again: its name. What a step did outside
    /// the document is [`App::mix_undo_redo`]'s.
    pub fn undo_redo(&mut self, undo: bool) -> Option<String> {
        self.run = None;
        let name = if undo { self.history.undo() } else { self.history.redo() }?.to_owned();
        let _ = self.settle();
        Some(name)
    }

    /// Back to what was saved.
    pub fn discard(&mut self) {
        self.history = History::new(self.saved.clone());
        self.run = None;
        let _ = self.settle();
    }

    /// Whether there is more to do before it is as its document says.
    pub fn is_busy(&self) -> bool {
        !self.arriving.is_empty() || !self.drawn || self.level.is_none() && self.mixer.is_some()
    }

    /// Reads, works out and measures for as long as `more` says to. What
    /// went wrong with a file, in a sentence each.
    fn work(&mut self, more: &mut dyn FnMut() -> bool) -> Vec<String> {
        let mut wrong = Vec::new();
        while !self.arriving.is_empty() {
            let done = self.arriving[0].0.work(&mut *more);
            match done {
                Ok(false) => return wrong,
                Ok(true) => {
                    let (loading, to) = self.arriving.remove(0);
                    if let Err(why) = self.land(loading, to) {
                        wrong.push(why);
                    }
                }
                Err(why) => {
                    self.arriving.remove(0);
                    wrong.push(why);
                }
            }
            if !more() {
                return wrong;
            }
        }
        self.drawn = self.overviews.work(&mut *more);
        self.overviews.tidy();
        self.drawn &= self.spectra.work(&mut *more);
        self.spectra.tidy();
        let Some(mixer) = self.mixer.clone().filter(|_| self.level.is_none()) else { return wrong };
        if self.check.is_none() {
            let mut mixer = mixer.lock().unwrap_or_else(PoisonError::into_inner);
            let ready = match mixer.work(&mut *more) {
                Ok(false) => return wrong,
                Ok(true) => {
                    let mut own = mixer.clone();
                    own.seek(0).map(|()| own)
                }
                Err(why) => Err(why),
            };
            match ready {
                Ok(own) => self.check = Some(Check { mixer: own, level: Level::default(), samples: Vec::new() }),
                Err(why) => {
                    self.level = Some(Level::default());
                    wrong.push(why);
                    return wrong;
                }
            }
        }
        self.measure(more);
        wrong
    }

    fn measure(&mut self, more: &mut dyn FnMut() -> bool) {
        let looped = self.project().loop_points.is_some();
        let Some(check) = &mut self.check else { return };
        let mut block = [0.0f32; 4096];
        while check.mixer.position() < check.mixer.frames() {
            check.mixer.render(&mut block);
            if looped {
                check.samples.extend_from_slice(&block);
            }
            for s in block.iter().map(|s| s.abs()) {
                check.level.peak = check.level.peak.max(s);
                check.level.over += usize::from(s > 1.0);
            }
            if !more() {
                return;
            }
        }
        self.level = Some(check.level);
        if let Some(mut check) = self.check.take().filter(|_| looped) {
            // The last block runs on past the end.
            check.samples.truncate(check.mixer.frames() as usize * 2);
            self.keep_whole(check.samples);
        }
    }

    /// The rate and channels its finished sound has: the game's nearest rate
    /// that loses nothing, and one channel unless something is to a side.
    pub fn output(&self) -> sound_edit::mixdown::Output {
        let project = self.project();
        if let Some(format) = project.target.as_ref().and_then(|target| target.format) {
            return format.output();
        }
        let rate = GAME_RATES.into_iter().find(|&r| r >= project.rate).unwrap_or(GAME_RATES[2]);
        let clips = || project.tracks.iter().flat_map(|t| &t.clips);
        let sided = project.tracks.iter().any(|t| t.pan != 0.0)
            || clips().any(|c| c.pan != 0.0 || self.pool.get(&c.source).is_some_and(|a| a.channels() > 1));
        sound_edit::mixdown::Output { rate, channels: if sided { 2 } else { 1 }, dither: true }
    }
}

impl Mixes {
    pub fn all(&self) -> &[Mix] {
        &self.open
    }

    pub fn get(&self, id: u64) -> Result<&Mix, String> {
        self.open.iter().find(|m| m.id == id).ok_or_else(|| format!("no sound {id} is open"))
    }

    pub fn get_mut(&mut self, id: u64) -> Result<&mut Mix, String> {
        self.open.iter_mut().find(|m| m.id == id).ok_or_else(|| format!("no sound {id} is open"))
    }

    fn add(&mut self, name: &str, project: Project, pool: Pool) -> &mut Mix {
        self.last += 1;
        self.open.push(Mix::new(self.last, name, project, pool));
        self.open.last_mut().expect("just added")
    }

    pub fn close(&mut self, id: u64) {
        self.open.retain(|m| m.id != id);
    }

    /// The map a take was asked of is closed.
    #[cfg(not(feature = "native"))]
    pub(super) fn wait_for_none(&mut self) {
        self.waiting.clear();
        self.pieces.clear();
    }
}

impl App {
    /// Runs one of the Sound screen's commands. A refusal is an error in the
    /// log, in a sentence.
    pub(super) fn run_mix(&mut self, action: MixAction) {
        let reads = matches!(
            action,
            MixAction::Sound { .. } | MixAction::Loop { .. } | MixAction::Take { .. } | MixAction::Save(_) | MixAction::LoopOut(_) | MixAction::TakeOut(_)
        );
        let again = reads.then(|| action.clone());
        let done = match action {
            MixAction::New => {
                let id = self.mix_new();
                self.show_mix(id);
                Ok(())
            }
            MixAction::Open(path) => self.mix_open(&path).map(drop),
            MixAction::Sound { tag, range, permutation } => self.mix_open_sound(tag, range, permutation).map(drop),
            MixAction::Loop { tag, into, take } => self.mix_open_loop(tag, into, take).map(drop),
            MixAction::Item { package, source } => self.mix_open_item(&package, &source).map(drop),
            #[cfg(feature = "native")]
            MixAction::Save(id) => self.mix_save_when_read(id, None, false).map(|saved| match saved {
                Some(saved) => self.info(saved.line()),
                None => self.info("The game's tags are still being read. The sound is saved once they are"),
            }),
            #[cfg(not(feature = "native"))]
            MixAction::Save(id) => self.mix_save(id, None).map(|saved| self.info(saved.line())),
            #[cfg(not(feature = "native"))]
            MixAction::Download(id) => self.mix_download(id).map(|said| self.info(said)),
            MixAction::LoopOut(id) => self.mix_loop_out(id),
            MixAction::TakeOut(id) => self.mix_take_out(id),
            MixAction::Edit { mix, edit, run } => self.mix_edit(mix, *edit, run).map(drop),
            MixAction::PutBack { mix, run } => self.mixes.get_mut(mix).map(|m| m.put_back(run)),
            MixAction::Import { mix, file, track, at } => self.mix_import(mix, &file, track, at),
            MixAction::Take { mix, sound, track, at } => self.mix_take(mix, &sound, track, at),
            MixAction::Play(id) => self.mix_play(id),
            MixAction::Join(id) => self.mix_join(id),
            MixAction::TakeBegin(id) => self.mix_take_begin(id, None, None),
            MixAction::TakeEnd => self.mix_take_end().map(drop),
            MixAction::Stop { stay } => {
                self.mix_stop(stay);
                Ok(())
            }
            MixAction::Seek { mix, at, heard } => self.mix_seek(mix, at, heard),
        };
        match (done, again) {
            (Ok(()), _) => {}
            (Err(why), Some(again)) if super::art_reads::is_reading(&why) => self.mixes.waiting.push(again),
            (Err(why), _) => self.error(why),
        }
    }

    /// Bring sound `id`'s tab to the front.
    fn show_mix(&mut self, id: u64) {
        self.sync_tabs();
        self.open_tab(Doc::Sound(id));
    }

    /// The sound in front, or the one that is open when there is one.
    pub fn front_mix(&self) -> Option<u64> {
        match self.front_doc() {
            Some(Doc::Sound(id)) => Some(id),
            _ => match self.mixes.all() {
                [one] => Some(one.id),
                _ => None,
            },
        }
    }

    /// Changes sound `id`: the clips that are new or were changed.
    pub fn mix_edit(&mut self, id: u64, edit: Edit, run: Option<u64>) -> Result<Vec<u64>, String> {
        use super::interact::{Clip, PasteTo, Source};
        let edit = match edit {
            Edit::Copy(on) => {
                self.clip_copy(&Source::Sound { id, on })?;
                return Ok(Vec::new());
            }
            Edit::Cut(on) => {
                self.clip_cut(&Source::Sound { id, on })?;
                return Ok(Vec::new());
            }
            Edit::Paste { at, track, ripple } => {
                let to = PasteTo::Sound { id, at, track, ripple };
                let Clip::Sound(held) = self.checked_clip(&to, None)? else { unreachable!() };
                return self.paste_sound(id, at, track, ripple, &held.0);
            }
            other => other,
        };
        let clips = self.mixes.get_mut(id)?.edit(edit, run)?;
        self.mix_follow(id);
        Ok(clips)
    }

    pub(super) fn copy_sound(&self, id: u64, on: Option<On>) -> Result<Copied, String> {
        let mix = self.mixes.get(id)?;
        mix.copy(&on.unwrap_or_else(|| mix.on()))
    }

    pub(super) fn cut_sound(&mut self, id: u64, on: Option<On>) -> Result<(), String> {
        self.mixes.get_mut(id)?.cut(on)?;
        self.mix_follow(id);
        Ok(())
    }

    pub(super) fn paste_sound(&mut self, id: u64, at: Option<u64>, track: Option<u64>, ripple: sound_edit::project::Ripple, held: &Copied) -> Result<Vec<u64>, String> {
        let clips = self.mixes.get_mut(id)?.paste(at, track, ripple, held)?;
        self.mix_follow(id);
        Ok(clips)
    }

    /// Goes on with what the open sounds are in the middle of, for a few
    /// milliseconds: each frame of the window, and each poll without one.
    pub fn poll_mixes(&mut self) {
        self.mix_hear();
        self.mix_follow_head();
        for action in std::mem::take(&mut self.mixes.waiting) {
            self.run_mix(action);
        }
        let began = Instant::now();
        let mut more = || began.elapsed() < BUDGET;
        let mut wrong = Vec::new();
        for mix in &mut self.mixes.open {
            wrong.extend(mix.work(&mut more));
            if mix.is_busy() {
                crate::perf::keep_drawing("mix");
            }
        }
        self.mix_follow_join();
        for why in wrong {
            self.error(why);
        }
    }

    /// Finishes what sound `id` is in the middle of, however long it takes:
    /// for a save and a call that waits.
    pub fn mix_finish(&mut self, id: u64) -> Result<(), String> {
        let mix = self.mixes.get_mut(id)?;
        while mix.is_busy() {
            let wrong = mix.work(&mut || true);
            if let Some(why) = wrong.into_iter().next() {
                return Err(why);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "mixes_tests.rs"]
mod tests;
