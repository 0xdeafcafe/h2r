//! A line and the mouth that says it (docs/apps/studio/lips.md): its words
//! where they are said, the shape for each part of them, and the curve the
//! game plays, with what is picked and what can be done to it ([`Act`]). The
//! Lips screen and the agent API (`lips.view`, `lips.do`) both go through
//! here, so a press and a call do the same.
//!
//! The game keeps one number a tick, how far open the mouth is
//! ([`App::sound_mouth`]). The words and their shapes are ours ([`Sheet`]):
//! a change to them is a step of the sound's own document with the curve it
//! makes ([`App::sound_mouth_put`]), and Save writes them into the package
//! beside it, `lips/<sound>-<range>-<take>.yaml`.
//!
//! A take that came without a mouth is a line like any other, with a curve
//! that is shut from end to end ([`By::Missing`]): the first thing that
//! draws it gives it one. One whose mouth is in a shared cache is drawn in
//! the package's copy of it ([`Showing::copied`]). Only a sound the game
//! would move no mouth to is not shown ([`Front::Silent`], with why).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use content::package::Kind;
use map::TagId;
use serde::{Deserialize, Serialize};
use sound_edit::lag;
use sound_edit::lipsync::{self, AutoOptions, Key};
use sound_edit::words::{self, Amounts, Shape, Word};
use tags::localization::{Language, Localization};

use super::anim::{GraphKey, Transport};
use super::art_reads::is_reading;
use super::audition::{Clip, SoundError, SoundRead, wave_of};
use super::lipsync::{AutoSource, TOLERANCE};
use super::lipsync_face::{Actor, ActorSource, FaceView, leaf};

mod face;
pub(crate) mod matching;
pub(crate) use face::FaceTrack;
use super::shell::Page;
use super::{App, frame};
use crate::voice::dataset;

/// Ticks a second.
pub const HZ: f32 = lipsync::HZ as f32;
/// How much softer a curve that is drawn from words or from the sound starts.
pub const SOFTER: f32 = 0.3;
/// The furthest a mouth is opened past what was drawn, and the softest.
pub const MOST: f32 = 4.0;
pub const SOFTEST: f32 = 0.95;
/// Columns of loudness a second.
const COLUMNS: f32 = 120.0;

/// What a line's curve was drawn from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// It is the one the sound came with.
    #[default]
    Sound,
    /// It has none: it is shut all through.
    Missing,
    Loudness,
    Words,
    Hand,
    Face,
}

impl By {
    /// It on the track.
    pub fn words(self) -> &'static str {
        match self {
            By::Sound => "as it came",
            By::Missing => "none yet",
            By::Loudness => "from the sound",
            By::Words => "from the words",
            By::Hand => "by hand",
            By::Face => "from a face take",
        }
    }
}

/// A line's words and what its curve is made of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    /// What is said.
    pub text: String,
    /// Where each word is, in ticks.
    pub words: Vec<Word>,
    pub by: By,
    /// How much further it opens than was drawn, and how much softer.
    pub gain: f32,
    pub softer: f32,
    /// The curve before those two.
    base: Vec<u8>,
    /// The keys it was drawn with, when they are a hand's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    keys: Vec<Key>,
    #[serde(default, skip_serializing_if = "lipsync::Between::is_linear")]
    pub between: lipsync::Between,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    brows: Vec<Key>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blinks: Vec<Key>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performance: Option<Performance>,
}

/// Expression tracks and the speaker's pose frames. The head rotations in
/// the take are separate from the gestalt payload, as is the captured voice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Performance {
    pub tracks: mocap::face::Tracks,
    pub binding: Vec<mocap::face::PoseBinding>,
}

impl Sheet {
    fn of(curve: &[u8], by: By) -> Self {
        Self { text: String::new(), words: Vec::new(), by, gain: 1.0, softer: 0.0, base: curve.to_vec(), keys: Vec::new(), between: lipsync::Between::Linear, brows: Vec::new(), blinks: Vec::new(), performance: None }
    }

    pub(super) fn capture(&mut self, tracks: mocap::face::Tracks, binding: Vec<mocap::face::PoseBinding>) {
        self.draw(tracks.mouth_curve(), By::Face);
        self.performance = Some(Performance { tracks, binding });
    }

    fn curve(&self) -> Result<Vec<u8>, String> {
        words::finish(&self.base, self.gain, self.softer)
    }

    /// Take `base` as what was drawn, by `by`.
    fn draw(&mut self, base: Vec<u8>, by: By) {
        let drawn = |by| matches!(by, By::Loudness | By::Words);
        if !drawn(by) || !drawn(self.by) {
            (self.gain, self.softer) = (1.0, if drawn(by) { SOFTER } else { 0.0 });
        }
        (self.base, self.by, self.keys) = (base, by, Vec::new());
        self.between = lipsync::Between::Linear;
    }

    /// The keys of its curve, which is `curve`.
    fn keys(&self, curve: &[u8]) -> Vec<Key> {
        if self.keys.is_empty() || self.gain != 1.0 || self.softer != 0.0 {
            lipsync::keys_from_curve(curve, TOLERANCE)
        } else {
            self.keys.clone()
        }
    }

    /// Move the curve `by` ticks earlier (later under 0). The words, the
    /// brows and the blinks were put where the sound is: they stay.
    fn earlier(&mut self, by: i32) -> Result<(), String> {
        let ticks = self.base.len();
        if self.keys.is_empty() {
            self.base = lag::earlier(&self.base, by);
        } else {
            self.keys = lag::keys_earlier(&self.keys, by, ticks);
            self.base = lipsync::draw_keys(&self.keys, ticks, self.between)?;
        }
        self.by = By::Hand;
        Ok(())
    }

    /// Draw the curve again when it is the words'.
    fn follow(&mut self) {
        if self.by == By::Words {
            self.base = words::curve(&self.words, self.base.len(), &Amounts::JAW);
        }
    }
}

/// A line of the level.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub id: TagId,
    pub path: String,
    /// The last part of its path.
    pub name: String,
    pub scene: String,
    pub who: String,
    pub ms: u32,
}

/// The scene the line at `path` is of: the first part of a name like
/// `x05_0110_mir`, else the folder it is in.
fn scene_of(path: &str) -> String {
    let name = leaf(path);
    let numbered = |w: &&str| w.len() >= 3 && w.starts_with(|c: char| c.is_ascii_alphabetic()) && w[1..].bytes().all(|b| b.is_ascii_digit());
    let first = name.split('_').next().filter(numbered);
    let folder = || path.rsplit(['\\', '/']).nth(1).unwrap_or_default();
    first.unwrap_or_else(folder).to_owned()
}

/// Who says it, by its path.
fn who_of(path: &str) -> String {
    let named = dataset::character_of(path).map(|c| c.name.to_owned());
    named.or_else(|| dataset::speaker_of(path).map(|(_, who)| who)).unwrap_or_else(|| "Nobody named".to_owned())
}

/// The language as a person writes it.
pub fn language(l: Language) -> &'static str {
    match l {
        Language::English => "English",
        Language::Japanese => "Japanese",
        Language::German => "German",
        Language::French => "French",
        Language::Spanish => "Spanish",
        Language::Italian => "Italian",
        Language::Korean => "Korean",
        Language::Chinese => "Chinese",
        Language::Portuguese => "Portuguese",
    }
}

/// What the level's strings say for each name, by language.
type Texts = HashMap<String, Vec<(Language, String)>>;

/// The tag, its pitch range and its permutation.
pub type Take = (usize, usize);

/// The line in front, as it is now.
#[derive(Clone, Debug)]
pub struct Showing {
    pub id: TagId,
    pub path: String,
    pub take: Take,
    /// Every take that has a mouth or can be given one.
    pub takes: Vec<Take>,
    /// It came without a mouth: what is drawn goes into the package.
    pub given: bool,
    /// It came with one that is in a shared cache: what is drawn goes into
    /// the package, in a copy of the sound's mouths.
    pub copied: bool,
    pub curve: Arc<[u8]>,
    pub sheet: Arc<Sheet>,
    pub keys: Vec<Key>,
    /// Seconds.
    pub length: f32,
    /// Why it cannot be changed.
    pub why: Option<String>,
    /// Its loudness, or why it cannot be heard.
    pub wave: Result<Arc<[f32]>, String>,
}

impl Showing {
    pub fn name(&self) -> &str {
        leaf(&self.path)
    }

    pub fn ticks(&self) -> usize {
        self.curve.len()
    }

    /// How far open the mouth is at `at` seconds, 0 to 1.
    pub fn open(&self, at: f32) -> f32 {
        let tick = tick_at(at).min(self.ticks().saturating_sub(1));
        self.curve.get(tick).map_or(0.0, |b| f32::from(*b) / 255.0)
    }
}

/// The tick `at` seconds falls in.
pub fn tick_at(at: f32) -> usize {
    (f64::from(at.max(0.0)) * f64::from(lipsync::HZ) + 1e-3) as usize
}

/// When tick `tick` is, in seconds.
pub fn secs(tick: f64) -> f32 {
    (tick / f64::from(lipsync::HZ)) as f32
}

/// What there is of the sound in front.
#[derive(Clone, Debug)]
pub enum Front {
    /// The game would move no mouth to it, and why: an effect, most of all.
    Silent(String),
    Unread(String),
    Here(Arc<Showing>),
}

/// The keys in hand: what they were, by the number the timeline has them
/// by, and as they are now.
struct Held {
    was: Vec<Key>,
    now: Vec<(u32, Key)>,
    run: u64,
}

/// What the screen has in hand and what it looks at. None of it is saved.
pub struct Bench {
    of: Option<(String, TagId)>,
    pub take: Take,
    /// The playhead, seconds.
    pub head: f32,
    /// Where it was played from: it goes back there.
    began: Option<f32>,
    pub looping: bool,
    /// The part that repeats, seconds.
    pub range: Option<[f32; 2]>,
    /// The word picked, and the piece of it.
    pub word: Option<usize>,
    pub piece: Option<usize>,
    /// The keys picked, by tick.
    pub keys: BTreeSet<usize>,
    pub(crate) face_keys: BTreeSet<(FaceTrack, usize)>,
    pub view: FaceView,
    pub by_speaker: bool,
    /// The words under the face, and the numbers in its corner.
    pub words_shown: bool,
    pub said_shown: bool,
    pub snap: bool,
    pub frames: bool,
    pub speed: f32,
    pub curves: bool,
    /// What the last act came to.
    pub said: Option<Result<String, String>>,
    held: Option<Held>,
    runs: u64,
    showing: Option<Arc<Showing>>,
    /// Whether the line can be changed, and what that was asked of.
    why: Option<((String, TagId, Take, bool), Option<String>)>,
    /// How long the mouth of a take without one would be, or why it cannot
    /// have one, and what that was asked of: the line, the packages and the
    /// tag's edits.
    room: Option<((String, TagId, Take, u64, u64), Result<usize, String>)>,
    /// The line's words before anything changed them.
    fresh: Option<((String, TagId, Take), Arc<Sheet>)>,
    /// Them, with a curve that was drawn by something that has no words.
    loose: Option<((String, TagId, Take), Arc<Sheet>)>,
    /// What each line's file has.
    kept: BTreeMap<(String, TagId, Take), Arc<Sheet>>,
    lines: Option<(String, Arc<[Line]>)>,
    texts: Option<(String, Arc<Texts>)>,
    actors: Option<(GraphKey, usize, Arc<[Actor]>)>,
    speaker: Option<(GraphKey, Option<(TagId, ActorSource)>)>,
    face_rig: Option<(GraphKey, Arc<super::anim::face::FaceRig>)>,
    /// How far the mouth in front is behind its sound, and which that was
    /// worked out for.
    behind: Option<(TagId, Take, Arc<[u8]>, Result<i32, String>)>,
    /// The lines picked in the list, beside the one in front.
    pub picked: BTreeSet<TagId>,
    /// The picked lines whose mouths are being moved.
    matching: Option<matching::Matching>,
}

impl Default for Bench {
    fn default() -> Self {
        Self {
            of: None,
            take: (0, 0),
            head: 0.0,
            began: None,
            looping: false,
            range: None,
            word: None,
            piece: None,
            keys: BTreeSet::new(),
            face_keys: BTreeSet::new(),
            view: FaceView::default(),
            by_speaker: false,
            words_shown: true,
            said_shown: true,
            snap: true,
            frames: false,
            speed: 1.0,
            curves: false,
            said: None,
            held: None,
            runs: 0,
            showing: None,
            why: None,
            room: None,
            fresh: None,
            loose: None,
            kept: BTreeMap::new(),
            lines: None,
            texts: None,
            actors: None,
            speaker: None,
            face_rig: None,
            behind: None,
            picked: BTreeSet::new(),
            matching: None,
        }
    }
}

impl Bench {
    /// The keys as they are shown, with the number of each: while some are
    /// dragged a key keeps its own.
    pub fn keys_shown(&self, s: &Showing) -> Vec<(u32, Key)> {
        match &self.held {
            Some(held) => held.now.clone(),
            None => s.keys.iter().map(|k| (k.tick as u32, *k)).collect(),
        }
    }

    /// Let go of what is in hand: the next change is a step of its own.
    pub fn let_go(&mut self) {
        self.held = None;
        self.runs += 1;
    }

    /// The step of Undo that what is in hand makes.
    pub fn run(&self) -> u64 {
        self.runs
    }

    /// Look at the take `take`.
    pub fn show(&mut self, take: Take) {
        if self.take != take {
            self.take = take;
            self.rest();
        }
    }

    /// Nothing is picked or in hand and the playhead is at the start.
    fn rest(&mut self) {
        (self.head, self.began, self.range) = (0.0, None, None);
        (self.word, self.piece, self.said) = (None, None, None);
        self.keys.clear();
        self.face_keys.clear();
        self.let_go();
    }
}

/// Something done to the line in front.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Draw the curve from the shapes the words need.
    FromWords {},
    /// Draw it from how loud the sound is, or a WAV or FLAC file, or a row of
    /// the Voices batch that was said.
    FromSound { file: Option<PathBuf>, line: Option<u64> },
    /// Put the words where they are said.
    Fit {},
    /// The curve the sound came with, or the one that was saved for it.
    Revert {},
    /// Move the curve to where the sound is, by as far as it is behind it.
    MatchSound {},
    /// What is said. The words are fitted again.
    Words { text: String },
    /// Move a word, or one end of it. Ticks.
    Word { word: usize, from: Option<f64>, to: Option<f64> },
    /// Change a piece of a word.
    Shape { word: usize, piece: usize, shape: Option<Shape>, much: Option<f64>, from: Option<f64>, to: Option<f64> },
    /// Key how far open it is, 0 to 1, at a tick or at the playhead.
    Open { at: Option<usize>, open: f32 },
    /// All the keys of the curve.
    Keys { keys: Vec<Key> },
    /// The shape of the mouth curve between its keys.
    Between { shape: lipsync::Between },
    /// Key one of the preview's facial tracks, at a tick or the playhead.
    FaceKey { track: FaceTrack, at: Option<usize>, value: f32 },
    /// Replace a facial track's keys. An empty list clears the track.
    FaceKeys { track: FaceTrack, keys: Vec<Key> },
    /// Merge absolute-tick keys into the three tracks in one edit.
    PasteKeys {
        #[serde(default)] mouth: Vec<Key>,
        #[serde(default)] brows: Vec<Key>,
        #[serde(default)] blinks: Vec<Key>,
    },
    /// Take away the keys picked.
    Unkey {},
    /// How much further and how much softer all of it is.
    Finish { gain: Option<f32>, softer: Option<f32> },
    /// Whose face says it: a biped's path, or none for the one the sound
    /// names.
    Speaker { who: Option<String> },
}

pub(super) fn refused(e: SoundError) -> String {
    match e {
        SoundError::Refused(why) | SoundError::Failed(why) => why,
    }
}

/// The level's strings.
fn texts_of(app: &App) -> Result<Texts, String> {
    let mut map = app.open_shown_map()?;
    let loc = Localization::read(&mut map).map_err(|e| e.to_string())?;
    let ids: Vec<TagId> = map.tags().iter().filter(|t| t.group.0 == *b"unic").map(|t| t.id).collect();
    let mut out = Texts::new();
    for id in ids {
        let Ok(unic) = loc.unic(&mut map, id) else { continue };
        for language in Language::ALL {
            let Ok(entries) = loc.entries_for(&unic, language) else { continue };
            for entry in entries {
                let Ok(Some(name)) = entry.id.resolve(map.strings()) else { continue };
                let Ok(Some(text)) = loc.text_in(&unic, entry.id, language) else { continue };
                if let Some(text) = dataset::clean_text(&text) {
                    let said = out.entry(name.to_ascii_lowercase()).or_default();
                    if !said.iter().any(|(l, _)| *l == language) {
                        said.push((language, text));
                    }
                }
            }
        }
    }
    Ok(out)
}

/// How loud `clip` is over `length` seconds, 0 to 1.
fn loudness(clip: &Clip, length: f32) -> Arc<[f32]> {
    let own = clip.duration_ms() as f32 / 1000.0;
    let peaks = clip.peaks((own * COLUMNS).ceil() as usize);
    let columns = (length * COLUMNS).ceil() as usize;
    let one = |i: usize| peaks.get(i).map_or(0.0, |[low, high]| f32::from(low.unsigned_abs().max(high.unsigned_abs())) / 32768.0);
    (0..columns).map(one).collect()
}

/// The path of the sound at `path` as a file's in a package.
pub(super) fn file_stem(path: &str) -> String {
    let safe = |c: char| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') { c.to_ascii_lowercase() } else { '_' };
    let parts: Vec<String> = path.split(['\\', '/']).map(|p| p.chars().map(safe).collect()).collect();
    parts.join("/")
}

/// The file of a line's words in a package.
fn file_of(path: &str, (range, permutation): Take) -> String {
    format!("lips/{}-{range}-{permutation}.yaml", file_stem(path))
}

fn read_sheet(path: &Path) -> Option<Sheet> {
    let sheet: Sheet = serde_yaml_ng::from_slice(&hostfs::read(path).ok()?).ok()?;
    sheet.curve().ok()?;
    for channel in FaceTrack::ALL {
        face::check_keys(sheet.face_keys(channel), sheet.base.len()).ok()?;
    }
    Some(sheet)
}

#[cfg_attr(test, heard_macro::heard(looks(lips_read, lips_front, lips_texts, lips_lines, lips_actors, lips_speaker)))]
impl App {
    #[cfg(feature = "native")]
    pub(super) fn lips_use_face(
        &mut self,
        line: &Showing,
        sheet: Sheet,
        facial: Option<Arc<[u8]>>,
    ) -> Result<(), String> {
        let curve = sheet.curve()?;
        let (range, permutation) = line.take;
        let fresh = self.mouth_sheet(line.id, range, permutation).is_none();
        let previous = line.sheet.clone();
        self.sound_face_put(line.id, range, permutation, &curve, previous.clone(), Arc::new(sheet), facial)
            .map_err(refused)?;
        if fresh {
            let key = (self.sound_key(line.id).0, line.id, line.take);
            self.lips.kept.entry(key).or_insert(previous);
        }
        Ok(())
    }

    /// Whether the page in front is a line's mouth.
    pub(crate) fn lips_in_front(&self) -> bool {
        let sound = self.frame.chain.current().is_some_and(|l| l.lens == "mouth" && matches!(&l.address, super::graph::Address::Tag { key, .. } if key.group.0 == *b"snd!"));
        sound && !matches!(self.front_page(), Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky)
    }

    /// The sound the bench is on.
    pub fn lips_sound(&self) -> Option<TagId> {
        self.lips.of.as_ref().map(|of| of.1)
    }

    /// Sound `id` whole, and the level's words, read before the line is shown:
    /// what is asked of either is kept, so nothing asks while they are on their
    /// way.
    pub fn lips_read(&mut self, id: TagId) -> SoundRead {
        match self.sound_read_all(id) {
            SoundRead::Ready { .. } if !self.lips_texts_here() => SoundRead::Reading { map: self.shown_map_name().unwrap_or_default().to_owned(), ms: 0 },
            read => read,
        }
    }

    /// Put sound `id` of the shown map on the bench.
    pub fn lips_follow(&mut self, id: TagId) {
        let of = Some(self.sound_key(id));
        if self.lips.of != of {
            let bench = &mut self.lips;
            // Another level has other lines.
            if bench.of.as_ref().map(|o| &o.0) != of.as_ref().map(|o| &o.0) {
                bench.picked.clear();
                bench.matching = None;
            }
            (bench.of, bench.take) = (of, (0, 0));
            (bench.view, bench.showing) = (FaceView::default(), None);
            bench.rest();
            // The first take with a mouth, not always the first; else the
            // first that can have one.
            let takes = self.lips_takes(id).unwrap_or_default();
            let voiced = |app: &mut Self, take: &Take| matches!(app.sound_mouth(id, take.0, take.1), Ok(Some(_)));
            let first = takes.iter().find(|take| voiced(self, take)).or(takes.first());
            if let Some(first) = first {
                self.lips.take = *first;
            }
        }
    }

    /// The takes of sound `id` that have a mouth, or can be given one.
    fn lips_takes(&mut self, id: TagId) -> Result<Vec<Take>, String> {
        let info = self.sound_info(id).map_err(refused)?;
        let never = self.sound_mouth_never(id).map_err(refused)?.is_some();
        let mut out = Vec::new();
        for (r, takes) in info.ranges.iter().enumerate() {
            for (p, take) in takes.iter().enumerate() {
                if (!never && take.chunks > 0) || self.sound_mouth(id, r, p).map_err(refused)?.is_some_and(|c| !c.is_empty()) {
                    out.push((r, p));
                }
            }
        }
        Ok(out)
    }

    /// How long the mouth of the take in front would be, or why it cannot
    /// have one.
    fn lips_room(&mut self, id: TagId) -> Result<usize, String> {
        let take = self.lips.take;
        let edits = self.shown_tags().draft_mark(id);
        let asked = (self.sound_key(id).0, id, take, self.package_sets.rev(), edits);
        if let Some((of, room)) = &self.lips.room
            && *of == asked
        {
            return room.clone();
        }
        let room = self.sound_mouth_ticks(id, take.0, take.1).map_err(refused);
        self.lips.room = Some((asked, room.clone()));
        room
    }

    /// What the curve the line in front has is, when nothing here says.
    fn lips_by(&mut self, id: TagId, (range, permutation): Take) -> By {
        if !matches!(self.sound_mouth(id, range, permutation), Ok(Some(_))) {
            return By::Missing;
        }
        // The package may have another in its copy of the sound's mouths.
        let came = self.sound_mouth_stored(id, range, permutation).ok().flatten();
        if came.is_some() && matches!(self.sound_mouth(id, range, permutation), Ok(shown) if shown == came) { By::Sound } else { By::Hand }
    }

    /// The line on the bench, as it is now.
    pub fn lips_front(&mut self) -> Front {
        let Some(id) = self.lips_sound() else { return Front::Unread("No sound is shown".to_owned()) };
        self.lips_look(id).unwrap_or_else(Front::Unread)
    }

    fn lips_look(&mut self, id: TagId) -> Result<Front, String> {
        let (range, permutation) = self.lips.take;
        let curve = match self.sound_mouth(id, range, permutation).map_err(refused)?.filter(|c| !c.is_empty()) {
            Some(curve) => curve,
            None => match self.lips_room(id) {
                Ok(ticks) => vec![0; ticks].into(),
                Err(why) => return Ok(Front::Silent(why)),
            },
        };
        let sheet = self.lips_sheet(id, &curve);
        let why = self.lips_why(id);
        if let Some(s) = &self.lips.showing
            && s.id == id
            && s.take == (range, permutation)
            && *s.curve == *curve
            && Arc::ptr_eq(&s.sheet, &sheet)
            && s.why == why
        {
            return Ok(Front::Here(s.clone()));
        }
        // What is the same as it was is not asked again.
        let was = self.lips.showing.take().filter(|s| s.id == id && s.take == (range, permutation));
        let (length, wave, takes) = match was {
            Some(s) => (s.length, s.wave.clone(), s.takes.clone()),
            None => {
                let own = secs(curve.len() as f64);
                let clip = self.sound_clip(id, range, permutation).map_err(refused);
                let length = clip.as_ref().map_or(own, |c| own.max(c.duration_ms() as f32 / 1000.0));
                (length, clip.map(|c| loudness(&c, length)), self.lips_takes(id)?)
            }
        };
        let path = self.shown_tags().tag(id).map(|t| t.name.clone()).ok_or("the level has no such sound")?;
        let keys = sheet.keys(&curve);
        let came = self.sound_mouth_stored(id, range, permutation).map_err(refused)?.is_some();
        let copied = came && self.sound_mouths_shared(id).map_err(refused)?;
        let s = Arc::new(Showing { id, path, take: (range, permutation), takes, given: !came, copied, keys, curve, sheet, length, why, wave });
        // Undo can take a key that is picked.
        self.lips.face_keys.retain(|(track, tick)| s.sheet.face_keys(*track).iter().any(|key| key.tick == *tick));
        self.lips.showing = Some(s.clone());
        Ok(Front::Here(s))
    }

    /// Why the line cannot be changed.
    fn lips_why(&mut self, id: TagId) -> Option<String> {
        let take = self.lips.take;
        let asked = (self.sound_key(id).0, id, take, self.session.is_open() && self.browsing().is_none());
        if let Some((of, why)) = &self.lips.why
            && *of == asked
        {
            return why.clone();
        }
        let why = self.sound_mouth_open(id, take.0, take.1).err().map(refused);
        self.lips.why = Some((asked, why.clone()));
        why
    }

    /// The line's words, for the curve it has now. One nobody changed has
    /// the words the level shows for it, where they are said.
    fn lips_sheet(&mut self, id: TagId, curve: &[u8]) -> Arc<Sheet> {
        let take = self.lips.take;
        let at = (self.sound_key(id).0, id, take);
        let own = self.mouth_sheet(id, take.0, take.1);
        // The file's, when it was read for this line; else a first one.
        let sheet = match own.or_else(|| self.lips.fresh.as_ref().filter(|f| f.0 == at).map(|f| f.1.clone())) {
            Some(sheet) => sheet,
            None => {
                let sheet = Arc::new(self.lips_first(id, curve));
                self.lips.fresh = Some((at.clone(), sheet.clone()));
                sheet
            }
        };
        if sheet.curve().is_ok_and(|c| c == curve) {
            return sheet;
        }
        // It was drawn by something that has no words: a call, or an undo.
        if let Some((of, last)) = &self.lips.loose
            && *of == at
            && (&last.text, &last.words, &last.brows, &last.blinks) == (&sheet.text, &sheet.words, &sheet.brows, &sheet.blinks)
            && last.curve().is_ok_and(|c| c == curve)
        {
            return last.clone();
        }
        let by = self.lips_by(id, take);
        let sheet = Arc::new(Sheet {
            text: sheet.text.clone(),
            words: sheet.words.clone(),
            brows: sheet.brows.iter().copied().filter(|key| key.tick < curve.len()).collect(),
            blinks: sheet.blinks.iter().copied().filter(|key| key.tick < curve.len()).collect(),
            performance: sheet.performance.clone(),
            ..Sheet::of(curve, by)
        });
        self.lips.loose = Some((at, sheet.clone()));
        sheet
    }

    fn lips_first(&mut self, id: TagId, curve: &[u8]) -> Sheet {
        let take = self.lips.take;
        let path = self.shown_tags().tag(id).map(|t| t.name.clone()).unwrap_or_default();
        let file = self.data_root().join(::workspace::PACKAGES_DIR).join(self.patch_package(None)).join(file_of(&path, take));
        if let Some(sheet) = read_sheet(&file).filter(|s| s.base.len() == curve.len()) {
            let sheet = Arc::new(sheet);
            self.lips.kept.insert((self.sound_key(id).0, id, take), sheet.clone());
            return (*sheet).clone();
        }
        let text = self.lips_texts(leaf(&path)).into_iter().find(|(l, _)| *l == Language::English).map(|t| t.1).unwrap_or_default();
        let mut sheet = Sheet::of(curve, self.lips_by(id, take));
        // A sound that cannot be heard still has its words, to be put
        // where they are by hand once it can.
        sheet.words = self.lips_fit(id, take, curve.len(), &text).unwrap_or_default();
        sheet.text = text;
        sheet
    }

    fn lips_fit(&mut self, id: TagId, take: Take, ticks: usize, text: &str) -> Result<Vec<Word>, String> {
        if words::split(text).next().is_none() {
            return Ok(Vec::new());
        }
        let clip = self.sound_clip(id, take.0, take.1).map_err(refused)?;
        words::fit(&wave_of(&clip), ticks, text)
    }

    /// The level's strings, read once. Whether they are here.
    fn lips_texts_here(&mut self) -> bool {
        let (key, ..) = self.sound_key(TagId(0));
        if self.lips.texts.as_ref().is_some_and(|t| t.0 == key) {
            return true;
        }
        let texts = match self.disc().read(("texts", 0), || texts_of(self)) {
            Err(why) if is_reading(&why) => return false,
            // A level whose strings do not read has none to show.
            read => read.unwrap_or_default(),
        };
        self.lips.texts = Some((key, Arc::new(texts)));
        true
    }

    /// What the level shows for the line called `name`, in each language.
    pub fn lips_texts(&mut self, name: &str) -> Vec<(Language, String)> {
        self.lips_texts_here();
        let texts = self.lips.texts.as_ref().map(|t| t.1.clone()).unwrap_or_default();
        texts.get(&name.to_ascii_lowercase()).cloned().unwrap_or_default()
    }

    /// Every line of the level, in the order of their paths.
    pub fn lips_lines(&mut self) -> Result<Arc<[Line]>, String> {
        let (key, ..) = self.sound_key(TagId(0));
        if let Some((of, lines)) = &self.lips.lines
            && *of == key
        {
            return Ok(lines.clone());
        }
        let sounds = self.sound_tags().map_err(refused)?;
        let mut lines: Vec<Line> = sounds
            .into_iter()
            .filter(|s| dataset::is_dialogue(&s.name))
            .map(|s| Line { id: s.id, name: leaf(&s.name).to_owned(), scene: scene_of(&s.name), who: who_of(&s.name), ms: s.ms, path: s.name })
            .collect();
        lines.sort_by(|a, b| a.path.cmp(&b.path));
        let lines: Arc<[Line]> = lines.into();
        self.lips.lines = Some((key, lines.clone()));
        Ok(lines)
    }

    /// Everybody of the level with a face.
    pub fn lips_actors(&mut self) -> Arc<[Actor]> {
        let (key, count) = (self.anim_graph_key(TagId::NULL), self.shown_tags().tags().len());
        if let Some((of, n, actors)) = &self.lips.actors
            && (of, *n) == (&key, count)
        {
            return actors.clone();
        }
        let actors: Arc<[Actor]> = self.lipsync_actors().into();
        self.lips.actors = Some((key, count, actors.clone()));
        actors
    }

    /// Whose face says the line on the bench, and why it is theirs.
    pub fn lips_speaker(&mut self) -> Option<(TagId, ActorSource)> {
        let sound = self.lips_sound()?;
        if let Some(id) = self.lipsync_chosen_actor(sound) {
            return Some((id, ActorSource::Chosen));
        }
        let key = self.anim_graph_key(sound);
        if self.lips.speaker.as_ref().is_none_or(|s| s.0 != key) {
            self.lips.speaker = Some((key, self.lipsync_implied_actor(sound)));
        }
        self.lips.speaker.as_ref()?.1
    }

    /// Whether the line on the bench plays.
    pub fn lips_playing(&self) -> bool {
        let state = self.sound_state();
        state.playing && state.tag == self.lips_sound() && (state.range, state.permutation) == self.lips.take
    }

    /// Take the playhead where the sound has got to. Called once a frame.
    pub fn lips_tick(&mut self) {
        if self.lips_playing() {
            self.lips.head = self.sound_state().position_ms as f32 / 1000.0;
        } else if let Some(began) = self.lips.began.take() {
            self.lips.head = began;
        }
    }

    /// Play the line from the playhead.
    pub fn lips_play(&mut self) -> Result<(), String> {
        let Front::Here(s) = self.lips_front() else { return Err("There is no line to play".to_owned()) };
        let ms = |at: f32| (f64::from(at) * 1000.0).round() as u64;
        let part = self.lips.range.unwrap_or([0.0, s.length]);
        // From its end it starts again.
        let end = if self.lips.looping { part[1] } else { s.length };
        let from = if self.lips.head >= end - 0.5 / HZ { if self.lips.looping { part[0] } else { 0.0 } } else { self.lips.head };
        let region = self.lips.looping.then(|| (ms(part[0]), ms(part[1])));
        self.sound_play_at_speed(s.id, s.take.0, s.take.1, ms(from), region, self.lips.speed).map_err(refused)?;
        self.lips.began = Some(from);
        Ok(())
    }

    pub(crate) fn lips_speed(&mut self, speed: f32) -> Result<(), String> {
        if !Transport::SPEEDS.contains(&speed) {
            return Err(format!("Speed must be one of {:?}", Transport::SPEEDS));
        }
        if self.lips.speed != speed {
            let playing = self.lips_playing();
            if playing {
                self.lips_tick();
            }
            self.lips.speed = speed;
            if playing {
                self.lips_play()?;
            }
        }
        Ok(())
    }

    /// Stop it, and leave the playhead there or where it began.
    pub fn lips_stop(&mut self, stay: bool) {
        self.lips_tick();
        if self.lips_playing() {
            self.sound_stop();
        }
        let began = self.lips.began.take();
        if let Some(began) = began.filter(|_| !stay) {
            self.lips.head = began;
        }
    }

    /// Put the playhead at `at` seconds. What plays goes on from there.
    pub fn lips_head(&mut self, at: f32, length: f32) {
        let playing = self.lips_playing();
        self.lips.head = at.clamp(0.0, length);
        self.lips.began = None;
        if playing && let Err(why) = self.lips_play() {
            self.lips.said = Some(Err(why));
        }
    }

    /// Do `act` to the line on the bench, as a step of its own.
    pub fn lips_act(&mut self, act: &Act) -> Result<String, String> {
        self.lips_act_in(act, None)
    }

    /// The same, as a part of the drag `run`.
    pub fn lips_act_in(&mut self, act: &Act, run: Option<u64>) -> Result<String, String> {
        let done = self.lips_do(act, run);
        self.lips.said = Some(done.clone());
        done
    }

    fn lips_do(&mut self, act: &Act, run: Option<u64>) -> Result<String, String> {
        let s = match self.lips_front() {
            Front::Here(s) => s,
            Front::Silent(why) | Front::Unread(why) => return Err(why),
        };
        if let Act::Speaker { who } = act {
            return self.lips_speaks(s.id, who.as_deref());
        }
        if let Some(why) = &s.why {
            return Err(why.clone());
        }
        let mut sheet = (*s.sheet).clone();
        let said = self.lips_change(&s, &mut sheet, act)?;
        if sheet != *s.sheet {
            let curve = sheet.curve()?;
            self.sound_mouth_put(s.id, s.take.0, s.take.1, &curve, Some(Arc::new(sheet)), run).map_err(refused)?;
        }
        if let Act::PasteKeys { mouth, brows, blinks } = act {
            self.lips.keys = mouth.iter().map(|key| key.tick).collect();
            self.lips.face_keys = [(FaceTrack::Brows, brows), (FaceTrack::Blinks, blinks)].into_iter()
                .flat_map(|(track, keys)| keys.iter().map(move |key| (track, key.tick))).collect();
        }
        Ok(said)
    }

    fn lips_change(&mut self, s: &Showing, sheet: &mut Sheet, act: &Act) -> Result<String, String> {
        let ticks = s.ticks();
        let end = ticks as f64;
        Ok(match act {
            Act::FromWords {} => {
                if sheet.words.is_empty() {
                    sheet.words = self.lips_fit(s.id, s.take, ticks, &sheet.text)?;
                }
                if sheet.words.is_empty() {
                    return Err("Write what is said under The words first".to_owned());
                }
                sheet.draw(words::curve(&sheet.words, ticks, &Amounts::JAW), By::Words);
                format!("The mouth says {}", frame::plural(sheet.words.len(), "word", "words"))
            }
            Act::FromSound { file, line } => {
                let (source, said) = match (file, line) {
                    (Some(_), Some(_)) => return Err("Draw it from a file or a new line, not both".to_owned()),
                    (Some(file), None) => (AutoSource::File(file.clone()), "The mouth opens as far as the file is loud"),
                    (None, Some(row)) => (AutoSource::Line(*row), "The mouth opens as far as the new line is loud"),
                    (None, None) => (AutoSource::Sound, "The mouth opens as far as the line is loud"),
                };
                let wave = self.lipsync_wave(s.id, s.take.0, s.take.1, &source).map_err(refused)?;
                let how = AutoOptions { gain: 1.0, smoothing: 0.0, phonemes: true };
                sheet.draw(lipsync::auto(&wave, ticks, &how)?.curve, By::Loudness);
                said.to_owned()
            }
            Act::Fit {} => {
                sheet.words = self.lips_fit(s.id, s.take, ticks, &sheet.text)?;
                sheet.follow();
                fitted(sheet)
            }
            Act::Words { text } => {
                let words = self.lips_fit(s.id, s.take, ticks, text)?;
                (sheet.text, sheet.words) = (text.clone(), words);
                sheet.follow();
                (self.lips.word, self.lips.piece) = (None, None);
                fitted(sheet)
            }
            Act::Revert {} => {
                let place = self.sound_mouth_open(s.id, s.take.0, s.take.1).map_err(refused)?;
                let own = match self.sound_mouth_stored(s.id, s.take.0, s.take.1).map_err(refused)? {
                    Some(came) => came.to_vec(),
                    None => self.sound_mouth_own(&place, s.id, s.take.0, s.take.1).map_err(refused)?.to_vec(),
                };
                let (by, said) = match (s.given, own.iter().any(|&open| open != 0)) {
                    (false, _) => (By::Sound, "The mouth the sound came with"),
                    (true, true) => (By::Hand, "The mouth that was saved"),
                    (true, false) => (By::Missing, "The line has no mouth, as it came"),
                };
                sheet.draw(own, by);
                said.to_owned()
            }
            Act::MatchSound {} => {
                let by = self.lips_behind(s)?;
                if by == 0 {
                    return Err(matching::MATCHES.to_owned());
                }
                sheet.earlier(by)?;
                self.lips.keys.clear();
                format!("Moved the mouth {}", matching::moved(by))
            }
            Act::Word { word, from, to } => {
                let was = sheet.words.get(*word).ok_or_else(|| no_word(*word, sheet))?;
                let (from, to) = (from.unwrap_or(was.from), to.unwrap_or(was.to));
                words::place(&mut sheet.words, *word, from, to, end)?;
                let text = sheet.words[*word].text.clone();
                sheet.follow();
                moved(sheet, &text)
            }
            Act::Shape { word, piece, shape, much, from, to } => {
                if much.is_some_and(|m| !(0.0..=1.0).contains(&m)) {
                    return Err("How much of a shape is 0 to 1".to_owned());
                }
                let missing = no_word(*word, sheet);
                let word = sheet.words.get_mut(*word).ok_or(missing)?;
                let count = word.pieces.len();
                let one = word.pieces.get_mut(*piece).ok_or_else(|| format!("{} has {}", word.text, frame::plural(count, "shape", "shapes")))?;
                (one.shape, one.much) = (shape.unwrap_or(one.shape), much.unwrap_or(one.much));
                let text = one.letters.clone();
                if from.is_some() || to.is_some() {
                    let (from, to) = (from.unwrap_or(one.from), to.unwrap_or(one.to));
                    words::place_piece(word, *piece, from, to)?;
                }
                sheet.follow();
                moved(sheet, &text)
            }
            Act::Open { at, open } => {
                let tick = at.unwrap_or_else(|| tick_at(self.lips.head).min(ticks - 1));
                if tick >= ticks {
                    return Err(format!("the line has {ticks} ticks"));
                }
                let mut keys = s.keys.clone();
                lipsync::add_key(&mut keys, Key { tick, value: *open })?;
                hand(sheet, keys, ticks)?;
                self.lips.keys = BTreeSet::from([tick]);
                self.lips.face_keys.clear();
                format!("{:.0}% open at {:.2} s", open * 100.0, secs(tick as f64))
            }
            Act::Keys { keys } => {
                hand(sheet, keys.clone(), ticks)?;
                frame::plural(keys.len(), "key", "keys")
            }
            Act::Between { shape } => {
                if sheet.between != *shape {
                    if s.keys.len() < 2 {
                        return Err("The mouth needs two keys first".to_owned());
                    }
                    sheet.between = *shape;
                    if sheet.keys.is_empty() {
                        hand(sheet, s.keys.clone(), ticks)?;
                    } else {
                        sheet.base = lipsync::draw_keys(&sheet.keys, ticks, *shape)?;
                    }
                }
                shape.label().to_owned()
            }
            Act::FaceKey { track, at, value } => {
                let tick = at.unwrap_or_else(|| tick_at(self.lips.head).min(ticks.saturating_sub(1)));
                if tick >= ticks {
                    return Err(format!("the line has {ticks} ticks"));
                }
                self.lips_face_track(*track)?;
                lipsync::add_key(sheet.face_keys_mut(*track), Key { tick, value: *value })?;
                self.lips.keys.clear();
                self.lips.face_keys = BTreeSet::from([(*track, tick)]);
                format!("{} keyed at {:.2} s", track.label(), secs(tick as f64))
            }
            Act::FaceKeys { track, keys } => {
                face::check_keys(keys, ticks)?;
                if !keys.is_empty() {
                    self.lips_face_track(*track)?;
                }
                sheet.face_keys_mut(*track).clone_from(keys);
                format!("{}: {}", track.label(), frame::plural(keys.len(), "key", "keys"))
            }
            Act::PasteKeys { mouth, brows, blinks } => {
                let count = mouth.len() + brows.len() + blinks.len();
                if count == 0 {
                    return Err("Copy some keys first".into());
                }
                for keys in [mouth, brows, blinks] {
                    face::check_keys(keys, ticks)?;
                }
                if !mouth.is_empty() {
                    let mut keys = s.keys.clone();
                    for &key in mouth {
                        lipsync::add_key(&mut keys, key)?;
                    }
                    hand(sheet, keys, ticks)?;
                }
                for (track, incoming) in [(FaceTrack::Brows, brows), (FaceTrack::Blinks, blinks)] {
                    if !incoming.is_empty() {
                        self.lips_face_track(track)?;
                        for &key in incoming {
                            lipsync::add_key(sheet.face_keys_mut(track), key)?;
                        }
                    }
                }
                format!("Pasted {}", frame::plural(count, "key", "keys"))
            }
            Act::Unkey {} => {
                let left: Vec<Key> = s.keys.iter().filter(|k| !self.lips.keys.contains(&k.tick)).copied().collect();
                let mut gone = s.keys.len() - left.len();
                if gone != 0 {
                    hand(sheet, left, ticks)?;
                }
                for track in FaceTrack::ALL {
                    let keys = sheet.face_keys_mut(track);
                    let before = keys.len();
                    keys.retain(|key| !self.lips.face_keys.contains(&(track, key.tick)));
                    gone += before - keys.len();
                }
                if gone == 0 {
                    return Err("Pick the keys to take away first".to_owned());
                }
                self.lips.keys.clear();
                self.lips.face_keys.clear();
                format!("Took {} away", frame::plural(gone, "key", "keys"))
            }
            Act::Finish { gain, softer } => {
                (sheet.gain, sheet.softer) = (gain.unwrap_or(sheet.gain), softer.unwrap_or(sheet.softer));
                format!("Opens {:.2}\u{d7} as far, {:.2} softer", sheet.gain, sheet.softer)
            }
            Act::Speaker { .. } => String::new(),
        })
    }

    fn lips_speaks(&mut self, sound: TagId, who: Option<&str>) -> Result<String, String> {
        let actor = match who {
            None => None,
            Some(who) => {
                // A tag as every other call writes one is taken too.
                let who = who.strip_prefix("bipd:").unwrap_or(who);
                let actors = self.lips_actors();
                let is = |a: &&Actor| a.character.is_none() && (a.name.eq_ignore_ascii_case(who) || leaf(&a.name).eq_ignore_ascii_case(who));
                Some(actors.iter().find(is).map(|a| a.tag).ok_or_else(|| format!("{who} is nobody in this level"))?)
            }
        };
        self.lipsync_choose_actor(sound, actor)?;
        Ok(match who {
            Some(who) => format!("{} says it", leaf(who)),
            None => "The sound says who it is".to_owned(),
        })
    }

    /// Keys dragged: the number of each, where to (seconds) and how far
    /// open. `done` when they are let go.
    pub fn lips_keys_moved(&mut self, s: &Showing, moved: &[(u32, f32, Option<f32>)], done: bool) -> Result<(), String> {
        let run = self.lips.run();
        let was = match self.lips.held.take() {
            Some(held) if held.run == run => held.was,
            _ => s.keys.clone(),
        };
        let last = s.ticks().saturating_sub(1);
        let now: Vec<(u32, Key)> = was
            .iter()
            .map(|k| {
                let id = k.tick as u32;
                let to = moved.iter().find(|m| m.0 == id);
                let key = to.map_or(*k, |(_, at, value)| Key { tick: ((at * HZ).round().max(0.0) as usize).min(last), value: value.unwrap_or(k.value).clamp(0.0, 1.0) });
                (id, key)
            })
            .collect();
        // One that is dragged onto another stands in its place.
        let mut keys: BTreeMap<usize, Key> = BTreeMap::new();
        let in_hand = |id: u32| moved.iter().any(|m| m.0 == id);
        for (_, key) in now.iter().filter(|(id, _)| !in_hand(*id)).chain(now.iter().filter(|(id, _)| in_hand(*id))) {
            keys.insert(key.tick, *key);
        }
        self.lips.keys = now.iter().filter(|(id, _)| in_hand(*id)).map(|(_, k)| k.tick).collect();
        let act = Act::Keys { keys: keys.into_values().collect() };
        if !done {
            self.lips.held = Some(Held { was, now, run });
        }
        let made = self.lips_act_in(&act, Some(run));
        if done {
            self.lips.let_go();
        }
        made.map(drop)
    }

    /// Whether words of a line of sound `id`, or of any with none, were changed
    /// and no package has them.
    pub(super) fn lips_unsaved(&self, id: Option<TagId>) -> bool {
        let (key, ..) = self.sound_key(TagId(0));
        let mut sheets = self.mouth_sheets().into_iter().filter(|(sound, ..)| id.is_none_or(|id| *sound == id));
        sheets.any(|(sound, range, permutation, sheet)| {
            let at = (key.clone(), sound, (range, permutation));
            self.lips.kept.get(&at).is_none_or(|kept| !Arc::ptr_eq(kept, &sheet))
        })
    }

    /// Write the words that were changed into the package Studio saves to.
    pub(super) fn lips_keep(&mut self) -> Result<usize, String> {
        let (key, ..) = self.sound_key(TagId(0));
        let mut files = Vec::new();
        for (id, range, permutation, sheet) in self.mouth_sheets() {
            let at = (key.clone(), id, (range, permutation));
            if self.lips.kept.get(&at).is_some_and(|k| Arc::ptr_eq(k, &sheet)) {
                continue;
            }
            let Some(path) = self.shown_tags().tag(id).map(|t| t.name.clone()) else { continue };
            files.push((at, file_of(&path, (range, permutation)), sheet));
        }
        if files.is_empty() {
            return Ok(0);
        }
        let package = self.save_package(None)?;
        let data = self.data_root();
        let mut puts = super::into_package::Puts::new(&super::into_package::package_dir_in(&data, &package)?);
        for (_, file, sheet) in &files {
            let text = serde_yaml_ng::to_string(&**sheet).map_err(|e| e.to_string())?;
            puts.file(file, text.as_bytes())?;
        }
        let items: Vec<_> = files.iter().map(|(_, file, _)| (Kind::Data, file.clone(), None)).collect();
        puts.items(&data, &package, &items)?;
        puts.record(&package)?;
        self.packages_changed();
        let count = files.len();
        self.lips.kept.extend(files.into_iter().map(|(at, _, sheet)| (at, sheet)));
        Ok(count)
    }
}

/// The keys a hand gave.
fn hand(sheet: &mut Sheet, keys: Vec<Key>, ticks: usize) -> Result<(), String> {
    let between = sheet.between;
    sheet.draw(lipsync::draw_keys(&keys, ticks, between)?, By::Hand);
    sheet.between = between;
    sheet.keys = keys;
    Ok(())
}

fn no_word(word: usize, sheet: &Sheet) -> String {
    format!("there is no word {word}: the line has {}", sheet.words.len())
}

fn fitted(sheet: &Sheet) -> String {
    let missed = sheet.words.iter().filter(|w| !w.heard).count();
    let count = frame::plural(sheet.words.len(), "word", "words");
    match missed {
        0 => format!("{count}, each where it is said"),
        n => format!("{count}. {n} of them could not be heard"),
    }
}

fn moved(sheet: &Sheet, what: &str) -> String {
    match sheet.by {
        By::Words => format!("Changed {what}, and the mouth with it"),
        _ => format!("Changed {what}. From the words draws the mouth from it"),
    }
}

#[cfg(test)]
#[path = "lips_tests.rs"]
mod tests;
