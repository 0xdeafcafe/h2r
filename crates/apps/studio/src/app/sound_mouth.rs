//! Mouth curves, write (docs/apps/studio/rich-editors.md, "Sounds and facial
//! animation", slice A4): redrawing a permutation's curve on the Lips
//! screen or with the API, and `sound.mouth`'s `from_sound`, which fills it
//! from the sound's loudness.
//!
//! **What is written.** A curve is as long as its sound, and is drawn at that
//! length. It goes into the package Studio saves to ([`Place::Package`]):
//! Save writes `sources/mouths/<sound>.mouth.yaml` and a `raw` patch of the
//! sound ([`App::mouths_keep`]), and the level's build puts it beside the
//! sound's audio (`workspace::import::give_mouths`). A curve that is in a
//! shared cache is one a build has not got: the package has a copy of every
//! mouth of that sound, facial sequences and all ([`Mouths::whole`]), with
//! what is drawn in it. Drawn back to what the sound came with, what the
//! package has goes.
//!
//! A map with a file or a map package of its own ([`App::kept_in_package`])
//! has a curve of its own drawn over in that file ([`Place::Map`]): a
//! fixed-size patch of the extra-info resource in the map's raw data
//! ([`scenario_edit::RawPatch`], `map::MapEditor::patch_raw`, handed to the
//! save by [`App::push_sound_changes`]). Nothing else in the file changes
//! but the checksum. Export map and Save as write the package's over the
//! map's own the same way ([`App::mouths_exported`],
//! [`App::mouths_into_map`]). A page writes no map, so there every curve goes
//! into the package.
//!
//! The edits live here until the map is saved; each is
//! one step of its sound's document beside the sound's own writes, numbered
//! with them ([`super::TagDoc::next_step`]), so the sound's tab undoes them
//! in the order they were made (docs/apps/studio/studio-flow.md, "Shared
//! patterns"). `sound.mouth`'s `undo` takes the last redraw of the shown
//! map, any sound ([`App::sound_mouth_undo`]).
//!
//! **What is refused, by name.** For a curve that goes into the package
//! ([`App::sound_mouth_room`]): a sound of a class the game moves no mouth
//! for, one that is set to use none, one with more takes than the game has
//! mouths for, a take that is too long, has no sound or does not decode, and
//! one whose audio the package replaces (that brings its own mouth). For
//! any: a curve of another length, one the file has in a shared cache, and a
//! map that is browsed, not open.
//!
//! `from_sound` ([`envelope`]) is our own generator and claims
//! nothing about how the retail curves were made: the RMS of each 30 Hz
//! tick of the decoded audio, scaled so the loudest tick is `gain`, then
//! smoothed forward by `smoothing`.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ::workspace::import;
use ::workspace::patches::{Patch, RawOp};
use map::{FourCC, ResourceFile, TagId};
use scenario_edit::{GeometryChanges, RawPatch};
use sound_edit::Mouths;
use sound_edit::lipsync;
use sound_edit::mouths::{EXTENSION, MOST_TICKS, TakeMouth};
use tag_writers::sounds::mouth::MOST_PERMUTATIONS;
use tags::sound::{MOUTH_HZ, MouthSpan};

use super::audition::{Clip, SoundError};
use super::into_package::{Puts, package_dir_in};
use super::lips::{Sheet, file_stem, refused};
use super::patch_store::patches_replace;
use super::tag_doc::TagDoc;
use super::{App, edit_lines, package_doc};

/// `snd!` flags: `dont_use_lipsync_data`.
const NO_MOUTH: u16 = 1 << 9;
/// The length of a row of the level's sound classes (`sncl`), and of its
/// flags the one of a class that moves a mouth.
const CLASS_ROW: u32 = 0x5c;
const SPEECH: u8 = 1 << 1;

/// A permutation, in the map and sound the edit belongs to.
type Slot = (String, TagId, usize, usize);

/// Where a curve goes when the map is saved.
#[derive(Clone)]
pub(super) enum Place {
    /// Over the one the sound came with, where that is stored.
    Map(MouthSpan),
    /// Into the package Studio saves to: the sound came without one, and
    /// a curve that never opens is no mouth; or it `came` with this one.
    Package { ticks: usize, came: Option<Arc<[u8]>> },
}

/// What writes `curve` over the one stored at `span`.
fn raw_patch(span: &MouthSpan, curve: &[u8]) -> RawPatch {
    RawPatch {
        block: span.resource,
        block_size: span.resource_size,
        offset: span.offset,
        bytes: curve.to_vec(),
    }
}

impl Place {
    fn ticks(&self) -> usize {
        match self {
            Self::Map(span) => span.curve.len(),
            Self::Package { ticks, .. } => *ticks,
        }
    }

    /// Whether a curve drawn at `other` is at this one too: takes that share
    /// a descriptor share its bytes.
    fn shares(&self, other: &Self) -> bool {
        matches!((self, other), (Self::Map(a), Self::Map(b)) if a.offset == b.offset)
    }

    fn check(&self, curve: &[u8]) -> Result<(), String> {
        match self {
            Self::Map(span) => check_writable(span, curve),
            Self::Package { ticks, .. } => check_length(*ticks, curve),
        }
    }
}

/// One redrawn curve: where it goes, and as drawn.
struct Edit {
    place: Place,
    drawn: Arc<[u8]>,
    facial: Option<Arc<[u8]>>,
}

/// What a package has of a sound.
#[derive(Clone, Default)]
struct Kept {
    /// The file of the mouths it gives the sound, and them.
    source: Option<String>,
    mouths: Arc<Mouths>,
    /// The file the sound's audio is replaced from.
    replaced: Option<String>,
}

/// The sounds of the package Studio saves to, as it was read.
struct InPackage {
    /// The write of a package it is after (`package_set::Cache::rev`).
    rev: u64,
    name: String,
    dir: std::path::PathBuf,
    /// The path of each sound's tag, and its source.
    sounds: Vec<(String, String)>,
    /// The files of mouths read so far, by source.
    read: BTreeMap<String, Result<Arc<Mouths>, String>>,
}

impl InPackage {
    /// What it has of the sound at `path`.
    fn of(&mut self, path: &str) -> Result<Kept, String> {
        let mut kept = Kept::default();
        let Self { dir, sounds, read, .. } = self;
        for (_, source) in sounds.iter().filter(|(tag, _)| tag.eq_ignore_ascii_case(path)) {
            if !source.ends_with(EXTENSION) {
                kept.replaced = Some(source.clone());
                continue;
            }
            let read = read.entry(source.clone()).or_insert_with(|| {
                let text = hostfs::read_to_string(dir.join(source)).map_err(|e| e.to_string());
                let mouths = text.and_then(|text| Mouths::from_yaml(&text));
                mouths.map(Arc::new).map_err(|e| format!("{source}: {e}"))
            });
            kept.mouths = read.clone()?;
            kept.source = Some(source.clone());
        }
        Ok(kept)
    }

    /// A file no other sound's mouths are in.
    fn free(&self, path: &str) -> String {
        let stem = file_stem(path);
        let named = |n: usize| match n {
            1 => format!("sources/mouths/{stem}{EXTENSION}"),
            n => format!("sources/mouths/{stem}-{n}{EXTENSION}"),
        };
        let mut n = 1;
        while self.sounds.iter().any(|(_, source)| *source == named(n)) {
            n += 1;
        }
        named(n)
    }
}

/// Whether `patch` gives the sound `tag` its mouths.
fn gives(patch: &Patch, tag: &str) -> bool {
    patch.tag.eq_ignore_ascii_case(tag) && patch.raw.as_ref().is_some_and(|raw| raw.source.ends_with(EXTENSION))
}

/// Whether a curve opens the mouth at all.
fn opens(curve: &[u8]) -> bool {
    curve.iter().any(|&open| open != 0)
}

/// The sound classes the level moves a mouth for: what its own (`sncl`)
/// say, else the game's.
fn spoken(doc: &TagDoc) -> Vec<u8> {
    let own = || {
        let tag = doc.tags().iter().find(|t| t.group == FourCC(*b"sncl"))?;
        let word = |at: u32| Some(u32::from_le_bytes(doc.read(tag.id, at, 4)?.try_into().ok()?));
        let (count, rows) = (word(tag.address)?.min(256), word(tag.address + 4)?);
        let speaks = |n: u32| Some(doc.read(tag.id, rows + n * CLASS_ROW + 8, 1)?.first()? & SPEECH != 0);
        let all: Vec<bool> = (0..count).map(speaks).collect::<Option<_>>()?;
        Some((0..=u8::MAX).zip(all).filter(|(_, speaks)| *speaks).map(|(n, _)| n).collect::<Vec<u8>>())
    };
    own().filter(|classes| !classes.is_empty()).unwrap_or_else(|| import::SPOKEN_CLASSES.to_vec())
}

/// One redraw of one permutation's curve, a step of its sound's document:
/// the curve as drawn before it and after it (`None`: as the file stores
/// it; one that goes into the package is always said, since a save moves
/// what is there), and its number among the document's steps.
struct Step {
    slot: Slot,
    place: Place,
    before: Option<Arc<[u8]>>,
    after: Option<Arc<[u8]>>,
    /// The line's words before and after, for a step that has them.
    sheets: Option<[Option<Arc<Sheet>>; 2]>,
    facial: Option<[Arc<[u8]>; 2]>,
    /// The drag it is of: while it goes on it is one step.
    run: Option<u64>,
    serial: u64,
}

/// What a step undone or redone shows.
struct Shown {
    slot: Slot,
    place: Place,
    /// `None`: as the file stores it.
    drawn: Option<Arc<[u8]>>,
    /// The words to show, for a step that has them.
    sheet: Option<Option<Arc<Sheet>>>,
    facial: Option<Arc<[u8]>>,
}

/// The redrawn curves of the shown map and their steps, not undone and
/// undone.
#[derive(Default)]
pub struct Edits {
    edits: BTreeMap<Slot, Edit>,
    /// The words of the lines that were changed (`super::lips`).
    sheets: BTreeMap<Slot, Arc<Sheet>>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    package: Option<InPackage>,
    /// Every mouth of a sound that has them in a shared cache, once read.
    copied: BTreeMap<(String, TagId), Arc<[TakeMouth]>>,
}

impl Edits {
    /// Forget what was given to sound `id` of `key`: its audio is another
    /// one now, with a mouth of its own.
    fn forget_given(&mut self, key: &str, id: TagId) {
        let given = |slot: &Slot, place: &Place| slot.0 == key && slot.1 == id && matches!(place, Place::Package { .. });
        self.edits.retain(|slot, e| !given(slot, &e.place));
        self.undo.retain(|s| !given(&s.slot, &s.place));
        self.redo.retain(|s| !given(&s.slot, &s.place));
    }

    /// Take the last step `of` accepts from the undo list (`undo`) or the
    /// redo list, and put it on the other: what is shown now.
    fn step_back(&mut self, undo: bool, of: impl Fn(&Step) -> bool) -> Option<Shown> {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let i = from.iter().rposition(of)?;
        let step = from.remove(i);
        let shown = Shown {
            slot: step.slot.clone(),
            place: step.place.clone(),
            drawn: if undo {
                step.before.clone()
            } else {
                step.after.clone()
            },
            sheet: step
                .sheets
                .as_ref()
                .map(|s| s[usize::from(!undo)].clone()),
            facial: step.facial.as_ref().map(|f| f[usize::from(!undo)].clone()),
        };
        to.push(step);
        Some(shown)
    }

    /// Record `step` as made: the curve at its slot was `before` and is
    /// `after`. A new step leaves nothing of the same sound's to redo. One
    /// of the drag the last step is of goes on from there.
    fn note(&mut self, step: Step) {
        let (key, sound, ..) = &step.slot;
        self.redo.retain(|s| s.slot.0 != *key || s.slot.1 != *sound);
        let last = self.undo.last_mut();
        if let Some(last) = last.filter(|l| step.run.is_some() && l.run == step.run && l.slot == step.slot) {
            last.after = step.after;
            last.sheets = match (last.sheets.take(), step.sheets) {
                (Some([before, _]), Some([_, after])) => Some([before, after]),
                (was, now) => was.or(now),
            };
            return;
        }
        self.undo.push(step);
    }
}

/// What a write did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MouthWrite {
    /// Ticks written.
    pub ticks: usize,
    /// Ticks whose byte changed from what the permutation showed.
    pub changed: usize,
    /// Whether the permutation now differs from the file.
    pub edited: bool,
}

/// Why `new` cannot be written over the curve stored at `span`, if it
/// cannot (the refusals above).
pub fn check_writable(span: &MouthSpan, new: &[u8]) -> Result<(), String> {
    if span.resource.file != ResourceFile::Local {
        return Err(format!(
            "this sound's mouth data is in the shared cache {:?}, which the editor never writes",
            span.resource.file
        ));
    }
    check_length(span.curve.len(), new)
}

fn check_length(ticks: usize, new: &[u8]) -> Result<(), String> {
    if new.len() != ticks {
        return Err(format!(
            "the curve has {ticks} ticks and {} were given; a curve keeps the sound's length",
            new.len()
        ));
    }
    Ok(())
}

/// The mouth curve of `clip` for `ticks` 30 Hz ticks: per tick, the RMS of
/// the channel-averaged samples, divided by the loudest tick's, times
/// `gain` (0 to 4), clamped to one; then each tick is `smoothing` (0 to
/// 0.95) of the one before plus the rest of itself. A silent clip is all
/// zero.
pub fn envelope(clip: &Clip, ticks: usize, gain: f32, smoothing: f32) -> Vec<u8> {
    let (frames, ch) = (clip.frames(), usize::from(clip.channels.max(1)));
    let rate = u64::from(clip.rate.max(1));
    let level = |t: usize| -> f32 {
        let lo = (t as u64 * rate / u64::from(MOUTH_HZ)) as usize;
        let hi = (((t as u64 + 1) * rate / u64::from(MOUTH_HZ)) as usize).min(frames);
        if lo >= hi {
            return 0.0;
        }
        let sum: f64 = (lo..hi)
            .map(|f| {
                let m = clip.pcm[f * ch..(f + 1) * ch]
                    .iter()
                    .map(|&s| f64::from(s))
                    .sum::<f64>()
                    / ch as f64
                    / 32768.0;
                m * m
            })
            .sum();
        (sum / (hi - lo) as f64).sqrt() as f32
    };
    let levels: Vec<f32> = (0..ticks).map(level).collect();
    let loudest = levels.iter().copied().fold(0.0f32, f32::max);
    if loudest <= 0.0 {
        return vec![0; ticks];
    }
    let (gain, a) = (gain.clamp(0.0, 4.0), smoothing.clamp(0.0, 0.95));
    let mut y = 0.0f32;
    levels
        .iter()
        .map(|&l| {
            y = a * y + (1.0 - a) * (l / loudest * gain).min(1.0);
            (y.clamp(0.0, 1.0) * 255.0).round() as u8
        })
        .collect()
}

/// Why the mouth of a sound whose audio is `file` of `package` is not drawn
/// over the level's own audio.
fn replaced(package: &str, file: &str) -> String {
    format!("The package {package} puts other audio in this sound's place ({file}), which has a mouth of its own")
}

impl App {
    /// The redrawn curve of this permutation, if it has one: one that never
    /// opens takes a given mouth away.
    pub(super) fn mouth_edited(
        &self,
        id: TagId,
        range: usize,
        permutation: usize,
    ) -> Option<Arc<[u8]>> {
        let slot = (self.sound_key(id).0, id, range, permutation);
        self.audition
            .mouth
            .edits
            .get(&slot)
            .map(|e| e.drawn.clone())
    }

    /// Whether the permutation's curve is redrawn and not yet saved.
    pub fn sound_mouth_is_edited(&self, id: TagId, range: usize, permutation: usize) -> bool {
        self.mouth_edited(id, range, permutation).is_some()
    }

    /// Show what an undone or a redone step leaves.
    fn mouth_show(&mut self, shown: Shown) {
        let Shown {
            slot,
            place,
            drawn,
            sheet,
            facial,
        } = shown;
        // As the package has it is no edit. One that does not read has none.
        let own = matches!(place, Place::Package { .. })
            .then(|| self.sound_mouth_own(&place, slot.1, slot.2, slot.3).ok())
            .flatten();
        let facial = match facial {
            Some(facial) => {
                let saved = self.sound_facial_own(slot.1, slot.2, slot.3).ok();
                (saved.as_deref() != Some(&*facial)).then_some(facial)
            }
            None => self.audition.mouth.edits.get(&slot).and_then(|edit| edit.facial.clone()),
        };
        let drawn = if facial.is_some() {
            drawn.or(own)
        } else {
            drawn.filter(|drawn| own.as_ref() != Some(drawn))
        };
        let mouth = &mut self.audition.mouth;
        match sheet {
            Some(Some(sheet)) => {
                mouth.sheets.insert(slot.clone(), sheet);
            }
            Some(None) => {
                mouth.sheets.remove(&slot);
            }
            None => {}
        }
        match drawn {
            Some(drawn) => {
                mouth.edits.insert(slot, Edit { place, drawn, facial });
            }
            None => {
                mouth.edits.remove(&slot);
            }
        }
        self.push_sound_changes();
    }

    /// The words of a line that were changed and not undone.
    pub(super) fn mouth_sheet(&self, id: TagId, range: usize, permutation: usize) -> Option<Arc<Sheet>> {
        let slot = (self.sound_key(id).0, id, range, permutation);
        self.audition.mouth.sheets.get(&slot).cloned()
    }

    /// Every line of the shown map whose words were changed: its sound, its
    /// range and its permutation.
    pub(super) fn mouth_sheets(&self) -> Vec<(TagId, usize, usize, Arc<Sheet>)> {
        let (key, ..) = self.sound_key(TagId(0));
        let sheets = self.audition.mouth.sheets.iter();
        sheets
            .filter(|(slot, _)| slot.0 == key)
            .map(|(slot, sheet)| (slot.1, slot.2, slot.3, sheet.clone()))
            .collect()
    }

    /// The number of sound `id`'s newest step not undone, in the map shown.
    pub(super) fn sound_mouth_step(&self, id: TagId) -> Option<u64> {
        let (key, ..) = self.sound_key(id);
        self.audition
            .mouth
            .undo
            .iter()
            .rev()
            .find(|s| s.slot.0 == key && s.slot.1 == id)
            .map(|s| s.serial)
    }

    /// The number of sound `id`'s oldest undone step in the map shown, the
    /// next a redo takes.
    pub(super) fn sound_mouth_redo_step(&self, id: TagId) -> Option<u64> {
        let (key, ..) = self.sound_key(id);
        self.audition
            .mouth
            .redo
            .iter()
            .rev()
            .find(|s| s.slot.0 == key && s.slot.1 == id)
            .map(|s| s.serial)
    }

    /// Drops the undone steps of sound `id`'s curve older than step `before`,
    /// which was made in its fields after they were undone.
    pub(super) fn sound_mouth_forget_undone(&mut self, id: TagId, before: u64) {
        let (key, ..) = self.sound_key(id);
        self.audition.mouth.redo.retain(|s| s.slot.0 != key || s.slot.1 != id || s.serial >= before);
    }

    /// The number of each of those steps, the next one first.
    pub(super) fn sound_mouth_steps(&self, id: TagId, undo: bool) -> impl Iterator<Item = u64> {
        let (key, ..) = self.sound_key(id);
        let mouth = &self.audition.mouth;
        let stack = if undo { &mouth.undo } else { &mouth.redo };
        stack.iter().rev().filter(move |s| s.slot.0 == key && s.slot.1 == id).map(|s| s.serial)
    }

    /// Whether step `serial` is made and not undone.
    pub(super) fn sound_mouth_made(&self, serial: u64) -> bool {
        self.audition.mouth.undo.iter().any(|s| s.serial == serial)
    }

    /// Undo (or redo) a step of sound `id`'s curve: the newest not undone,
    /// or the oldest undone. Those of other sounds that were made together
    /// with it ([`super::together`]) go along. Whether one moved.
    pub(super) fn sound_mouth_step_in(&mut self, id: TagId, undo: bool) -> bool {
        let step = if undo { self.sound_mouth_step(id) } else { self.sound_mouth_redo_step(id) };
        let done = self.mouth_step_alone(id, undo);
        if let Some(group) = step.filter(|_| done).and_then(|step| self.together.of(step)).cloned() {
            self.mouths_go_along(id, &group.steps, undo);
        }
        done
    }

    /// The steps `steps` of sounds beside `id`, each while it is the next of
    /// its own sound: one that was changed since keeps what it has.
    fn mouths_go_along(&mut self, id: TagId, steps: &[u64], undo: bool) {
        let mouth = &self.audition.mouth;
        let from = if undo { &mouth.undo } else { &mouth.redo };
        let beside: BTreeSet<TagId> = from.iter().filter(|s| s.slot.1 != id && steps.contains(&s.serial)).map(|s| s.slot.1).collect();
        for id in beside {
            loop {
                let tag = self.tags.step_serial(id).unwrap_or(0);
                let made = self.sound_mouth_step(id).unwrap_or(0);
                let (next, floor) = if undo { (self.sound_mouth_step(id), tag) } else { (self.sound_mouth_redo_step(id), tag.max(made)) };
                if !next.is_some_and(|next| steps.contains(&next) && next > floor) || !self.mouth_step_alone(id, undo) {
                    break;
                }
            }
        }
    }

    fn mouth_step_alone(&mut self, id: TagId, undo: bool) -> bool {
        let (key, ..) = self.sound_key(id);
        let Some(shown) = self
            .audition
            .mouth
            .step_back(undo, |s| s.slot.0 == key && s.slot.1 == id)
        else {
            return false;
        };
        self.mouth_show(shown);
        true
    }

    /// Redraw the curve of permutation `permutation` of pitch range `range`
    /// of sound `id` as `curve` (one byte per tick, the stored length).
    /// One undo step; saved with the map. Refused by name where
    /// [`check_writable`] says.
    pub fn sound_mouth_write(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        curve: &[u8],
    ) -> Result<MouthWrite, SoundError> {
        self.sound_mouth_put(id, range, permutation, curve, None, None)
    }

    /// Whether the permutation's curve can be drawn: where it goes, or why
    /// it cannot (the module doc).
    pub(super) fn sound_mouth_open(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
    ) -> Result<Place, SoundError> {
        // One that goes into the package needs no level beside the tags.
        let open = if cfg!(feature = "native") { self.session.is_open() } else { self.tags.is_open() };
        if self.browsing().is_some() || !open {
            return Err(SoundError::Refused(
                "open the map in the Scenario tool first: a mouth curve is saved with the open map".into(),
            ));
        }
        let place = self.sound_mouth_room(id, range, permutation)?;
        if let Place::Map(span) = &place {
            check_writable(span, &span.curve).map_err(SoundError::Refused)?;
        }
        Ok(place)
    }

    /// Where the permutation's curve goes: into the package, or over the one
    /// it came with where the map has a file of its own. Refused with the
    /// reason when the game would move no mouth to it.
    pub(super) fn sound_mouth_room(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
    ) -> Result<Place, SoundError> {
        let mut came = None;
        if self.sound_mouth_stored(id, range, permutation)?.is_some()
            && let Some((span, _)) = self.sound_mouth_place(id, range, permutation)?
        {
            if span.resource.file == ResourceFile::Local && !self.kept_in_package() {
                return Ok(Place::Map(span));
            }
            came = Some(Arc::from(span.curve));
        }
        if let Some(why) = self.sound_mouth_never(id)? {
            return Err(SoundError::Refused(why));
        }
        if let Some(given) = self.sound_mouth_given(id, range, permutation)? {
            return Ok(Place::Package { ticks: given.len(), came });
        }
        if let Some(came) = came {
            return Ok(Place::Package { ticks: came.len(), came: Some(came) });
        }
        let clip = self.sound_clip(id, range, permutation)?;
        let ticks = lipsync::ticks(clip.frames(), clip.rate);
        match ticks {
            0 => Err(SoundError::Refused("This take has no sound for a mouth to move to".into())),
            1..=MOST_TICKS => Ok(Place::Package { ticks, came: None }),
            _ => Err(SoundError::Refused(format!(
                "This take is {} seconds long: the game counts a mouth of {} at the most",
                ticks / lipsync::HZ as usize,
                MOST_TICKS / lipsync::HZ as usize
            ))),
        }
    }

    /// The ticks of the permutation's curve, or of the one it would be
    /// given.
    pub fn sound_mouth_ticks(&mut self, id: TagId, range: usize, permutation: usize) -> Result<usize, SoundError> {
        match self.sound_mouth(id, range, permutation)? {
            Some(curve) => Ok(curve.len()),
            None => Ok(self.sound_mouth_room(id, range, permutation)?.ticks()),
        }
    }

    /// Whether sound `id` is one the level moves a mouth for, by its class.
    pub(super) fn sound_speaks(&self, id: TagId) -> bool {
        let doc = self.shown_tags();
        let class = doc.tag(id).and_then(|t| doc.read(id, t.address + 2, 1));
        class.is_some_and(|class| spoken(doc).contains(&class[0]))
    }

    /// Whether the level moves a mouth for the sounds of `class`.
    pub(super) fn sound_class_speaks(&self, class: u8) -> bool {
        spoken(self.shown_tags()).contains(&class)
    }

    /// Why the package can give no take of sound `id` a mouth.
    pub(super) fn sound_mouth_never(&mut self, id: TagId) -> Result<Option<String>, SoundError> {
        let doc = self.shown_tags();
        let tag = doc.tag(id).ok_or_else(|| SoundError::Failed("no such tag".into()))?;
        if edit_lines::tag_ref(doc, id).is_none() {
            return Ok(Some("The level does not say what this sound is called, so a package cannot give it a mouth".into()));
        }
        // As they are now, with what is changed and not saved.
        let head = doc.read(id, tag.address, 3).ok_or_else(|| SoundError::Failed("the sound does not read".into()))?;
        let (flags, class) = (u16::from_le_bytes([head[0], head[1]]), head[2]);
        let spoken = spoken(doc);
        if !spoken.contains(&class) {
            let name = |n: u8| import::class_name(n).map_or_else(|| format!("class {n}"), str::to_owned);
            let kinds: Vec<&str> = spoken.iter().filter_map(|&n| import::class_name(n)).collect();
            return Ok(Some(format!(
                "The game moves no mouth to a sound of the class {}, only to {}. Give the sound one of those first",
                name(class),
                kinds.join(", ")
            )));
        }
        if flags & NO_MOUTH != 0 {
            return Ok(Some("The sound is set to use no mouth: turn dont_use_lipsync_data off among its flags first".into()));
        }
        let info = self.sound_info(id)?;
        let takes: usize = info.ranges.iter().map(Vec::len).sum();
        if takes > MOST_PERMUTATIONS {
            return Ok(Some(format!(
                "The sound has {takes} takes, and the game has mouths for {MOST_PERMUTATIONS} of one sound"
            )));
        }
        let package = self.write_target_name();
        let kept = self.sound_kept(id, &package).map_err(SoundError::Failed)?;
        Ok(kept.replaced.map(|file| replaced(&package, &file)))
    }

    /// Whether sound `id` has its mouths in a shared cache.
    pub(super) fn sound_mouths_shared(&mut self, id: TagId) -> Result<bool, SoundError> {
        Ok(self.sound_mouths_file(id)?.is_some_and(|file| file != ResourceFile::Local))
    }

    /// The curve the package Studio saves to gives the permutation.
    pub(super) fn sound_mouth_given(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
    ) -> Result<Option<Arc<[u8]>>, SoundError> {
        let package = self.write_target_name();
        let kept = self.sound_kept(id, &package).map_err(SoundError::Failed)?;
        let given = kept.mouths.get(range, permutation).filter(|c| !c.is_empty());
        let Some(given) = given else { return Ok(None) };
        // A shut one is no mouth, but for a line that would have its own.
        let with_face = kept.mouths.takes.iter().any(|take| {
            (take.range, take.permutation) == (range, permutation) && !take.facial.is_empty()
        });
        let said = opens(given) || with_face || kept.mouths.whole || self.sound_mouth_stored(id, range, permutation)?.is_some();
        Ok(said.then(|| given.into()))
    }

    /// The curve at `place` with nothing drawn: as the map stores it, or as
    /// the package gives it, shut when it gives none.
    pub(super) fn sound_mouth_own(
        &mut self,
        place: &Place,
        id: TagId,
        range: usize,
        permutation: usize,
    ) -> Result<Arc<[u8]>, SoundError> {
        match place {
            Place::Map(span) => Ok(span.curve.as_slice().into()),
            Place::Package { ticks, came } => {
                let given = self.sound_mouth_given(id, range, permutation)?;
                Ok(given.or_else(|| came.clone()).unwrap_or_else(|| vec![0; *ticks].into()))
            }
        }
    }

    /// What package `package` has of sound `id`, read again when a package
    /// was written.
    fn sound_kept(&mut self, id: TagId, package: &str) -> Result<Kept, String> {
        let Some(path) = self.shown_tags().tag(id).map(|t| t.name.clone()) else { return Ok(Kept::default()) };
        self.sounds_kept(package)?.of(&path)
    }

    fn sound_facial_own(&mut self, id: TagId, range: usize, permutation: usize) -> Result<Arc<[u8]>, SoundError> {
        let package = self.write_target_name();
        let kept = self.sound_kept(id, &package).map_err(SoundError::Failed)?;
        let stored = kept.mouths.takes.iter().find(|t| (t.range, t.permutation) == (range, permutation));
        if let Some(take) = stored && (kept.mouths.whole || !take.facial.is_empty()) {
            return Ok(take.facial.as_slice().into());
        }
        self.sound_mouth_held(id, range, permutation).map(|(_, facial)| facial.into())
    }

    fn sounds_kept(&mut self, package: &str) -> Result<&mut InPackage, String> {
        let rev = self.package_sets.rev();
        let held = self.audition.mouth.package.take().filter(|p| p.rev == rev && p.name == package);
        let held = match held {
            Some(held) => held,
            None => {
                let (dir, sounds) = package_doc::sound_sources(&self.data_root(), package).map_err(|e| e.to_string())?;
                InPackage { rev, name: package.to_owned(), dir, sounds, read: BTreeMap::new() }
            }
        };
        Ok(self.audition.mouth.package.insert(held))
    }

    /// Whether a mouth given to sound `id`, or to any with none, is not in
    /// the package yet.
    pub(crate) fn mouths_unsaved(&self, id: Option<TagId>) -> bool {
        // Asked every frame, of a map with none nearly always.
        if self.audition.mouth.edits.is_empty() {
            return false;
        }
        let (key, ..) = self.sound_key(TagId(0));
        let of = |slot: &Slot| slot.0 == key && id.is_none_or(|id| slot.1 == id);
        self.audition.mouth.edits.iter().any(|(slot, e)| of(slot) && matches!(e.place, Place::Package { .. }))
    }

    /// Whether a curve of sound `id` is drawn over in the map's own file,
    /// whose save writes it. No byte of the tag says so.
    pub(super) fn mouth_drawn_over(&self, id: TagId) -> bool {
        self.mouths_over(false).iter().any(|slot| slot.1 == id)
    }

    /// Whether the package, or what is drawn and not saved, has a mouth for a
    /// sound of the open map: a patched copy keeps the ones they came with.
    #[cfg(not(feature = "native"))]
    pub(super) fn mouths_beside(&mut self) -> bool {
        let package = self.write_target_name();
        self.mouths_unsaved(None) || self.sounds_kept(&package).is_ok_and(|kept| kept.sounds.iter().any(|(_, source)| source.ends_with(EXTENSION)))
    }

    /// Write the mouths that were drawn into the package Studio saves to.
    /// How many takes, and the package.
    pub(super) fn mouths_keep(&mut self) -> Result<(usize, String), String> {
        let (key, ..) = self.sound_key(TagId(0));
        let mut sounds: BTreeMap<TagId, Vec<Slot>> = BTreeMap::new();
        for (slot, e) in &self.audition.mouth.edits {
            if slot.0 == key && matches!(e.place, Place::Package { .. }) {
                sounds.entry(slot.1).or_default().push(slot.clone());
            }
        }
        if sounds.is_empty() {
            return Ok((0, String::new()));
        }
        let package = self.save_package(None)?;
        let (mut count, mut not) = (0, Vec::new());
        // One that cannot be written keeps none of the others back.
        for (id, slots) in sounds {
            match self.mouths_put(id, &package, &slots) {
                Ok(()) => {
                    count += slots.len();
                    self.audition.mouth.edits.retain(|slot, _| !slots.contains(slot));
                }
                Err(why) => not.push(why),
            }
        }
        if not.is_empty() { Ok((count, package)) } else { Err(not.join("; ")) }
    }

    /// Write what is drawn at `slots`, all of sound `id`, beside the other
    /// mouths `package` gives it.
    fn mouths_put(&mut self, id: TagId, package: &str, slots: &[Slot]) -> Result<(), String> {
        let tag = edit_lines::tag_ref(self.shown_tags(), id).ok_or("the sound has no path in this map")?;
        let path = tag.split_once(':').map_or(tag.as_str(), |(_, path)| path).to_owned();
        let own = self.sound_mouths_copied(id).map_err(refused)?;
        let sounds = self.sounds_kept(package)?;
        let kept = sounds.of(&path)?;
        if let Some(file) = &kept.replaced {
            return Err(format!("{path}: {}", replaced(package, file)));
        }
        let source = kept.source.unwrap_or_else(|| sounds.free(&path));
        let mut mouths = (*kept.mouths).clone();
        let there = |mouths: &Mouths, t: &TakeMouth| mouths.takes.iter().any(|m| (m.range, m.permutation) == (t.range, t.permutation));
        if let Some(own) = &own {
            mouths.whole = true;
            let more: Vec<_> = own.iter().filter(|t| !there(&mouths, t)).cloned().collect();
            mouths.takes.extend(more);
            mouths.takes.sort_by_key(|t| (t.range, t.permutation));
        }
        for slot in slots {
            let Some(e) = self.audition.mouth.edits.get(slot) else { continue };
            // Over one it came with, a shut mouth is said. The one the map
            // has itself is not.
            let said = match &e.place {
                Place::Package { came: Some(came), .. } => own.is_some() || *came != e.drawn,
                _ => opens(&e.drawn),
            };
            let existing = mouths.takes.iter().find(|t| (t.range, t.permutation) == (slot.2, slot.3));
            let facial = e.facial.as_deref().or_else(|| existing.map(|t| t.facial.as_slice()));
            let keep = said || facial.is_some_and(|facial| !facial.is_empty());
            mouths.put(slot.2, slot.3, keep.then_some(&*e.drawn));
            if let Some(facial) = &e.facial
                && let Some(take) = mouths.takes.iter_mut().find(|t| (t.range, t.permutation) == (slot.2, slot.3))
            {
                take.facial = facial.to_vec();
            }
        }
        if own.is_some_and(|own| *own == mouths.takes[..]) {
            mouths.takes.clear();
        }
        let some = !mouths.takes.is_empty();
        let mut puts = Puts::new(&package_dir_in(&self.data_root(), package)?);
        if some {
            mouths.check()?;
            puts.file(&source, mouths.to_yaml().as_bytes())?;
        }
        let maps = self.default_maps(&tag);
        self.patches_edit_with(package, puts, |list| {
            let maps = list.iter().find(|p| gives(p, &tag)).map_or(maps, |p| p.maps.clone());
            let new = some.then(|| Patch {
                id: String::new(),
                label: Some(format!("mouth {tag}")),
                tag: tag.clone(),
                maps,
                on: true,
                block: Vec::new(),
                set: Vec::new(),
                raw: Some(RawOp { image: None, source, inputs: Vec::new(), was: None }),
                new: None,
                take: None,
            });
            patches_replace(list, |p| gives(p, &tag), new.into_iter().collect());
            Ok(())
        })?;
        Ok(())
    }

    /// Every mouth sound `id` has in a shared cache, with the facial
    /// sequences; none when they are in the map, or it has none.
    pub(super) fn sound_mouths_copied(&mut self, id: TagId) -> Result<Option<Arc<[TakeMouth]>>, SoundError> {
        if !self.sound_mouths_shared(id)? {
            return Ok(None);
        }
        let key = self.sound_key(id);
        if let Some(all) = self.audition.mouth.copied.get(&key) {
            return Ok(Some(all.clone()));
        }
        let mut all = Vec::new();
        let ranges: Vec<usize> = self.sound_info(id)?.ranges.iter().map(Vec::len).collect();
        for (range, takes) in ranges.into_iter().enumerate() {
            for permutation in 0..takes {
                let (curve, facial) = self.sound_mouth_held(id, range, permutation)?;
                if !curve.is_empty() || !facial.is_empty() {
                    all.push(TakeMouth { range, permutation, curve, facial });
                }
            }
        }
        let all: Arc<[TakeMouth]> = all.into();
        self.audition.mouth.copied.insert(key, all.clone());
        Ok(Some(all))
    }

    /// The audio of the sound at `path` is about to be another in `package`,
    /// with a mouth of its own: what the package gave the old one goes.
    pub(super) fn mouths_leave(&mut self, package: &str, path: &str) -> Result<(), String> {
        let tag = format!("snd!:{}", path.replace('/', "\\"));
        if self.patches_read(package)?.iter().any(|p| gives(p, &tag)) {
            self.patches_edit(package, |list| {
                list.retain(|p| !gives(p, &tag));
                Ok(())
            })?;
        }
        if package == self.write_target_name()
            && let Some(id) = super::audition::sound_named(self.shown_tags(), &tag)
        {
            let (key, ..) = self.sound_key(id);
            self.audition.mouth.forget_given(&key, id);
        }
        Ok(())
    }

    /// The mouths that a package gives sound `id` of map `map` were put back,
    /// or taken away again: they are read again.
    pub(super) fn mouths_changed(&mut self, (map, id): &(String, TagId)) {
        self.audition.mouth.forget_given(map, *id);
    }

    /// The file of the mouths `package` gives the sound at `path`, once take
    /// `permutation` of pitch range `range` is out of the sound: those after
    /// it are one less. None when it gives none.
    pub(super) fn mouths_without(&mut self, package: &str, path: &str, range: usize, permutation: usize) -> Result<Option<package_doc::Moved>, String> {
        let tag = format!("snd!:{}", path.replace('/', "\\"));
        let source = self.patches_read(package)?.iter().find(|p| gives(p, &tag)).and_then(|p| Some(p.raw.as_ref()?.source.clone()));
        let Some(source) = source else { return Ok(None) };
        let file = self.data_root().join(::workspace::PACKAGES_DIR).join(package).join(&source);
        let said = |e: String| format!("{}: {e}", file.display());
        let mut mouths = Mouths::from_yaml(&hostfs::read_to_string(&file).map_err(|e| said(e.to_string()))?).map_err(said)?;
        mouths.takes.retain(|t| (t.range, t.permutation) != (range, permutation));
        for take in mouths.takes.iter_mut().filter(|t| t.range == range && t.permutation > permutation) {
            take.permutation -= 1;
        }
        if mouths.takes.is_empty() {
            self.mouths_leave(package, path)?;
            return Ok(None);
        }
        if let Some(id) = super::audition::sound_named(self.shown_tags(), &tag) {
            let (key, ..) = self.sound_key(id);
            self.audition.mouth.forget_given(&key, id);
        }
        Ok(Some(package_doc::Moved::written(source, mouths.to_yaml())))
    }

    /// [`Self::sound_mouth_write`], with the line's words when the change is
    /// theirs too. The changes of one `run` are one step.
    pub(super) fn sound_mouth_put(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        curve: &[u8],
        sheet: Option<Arc<Sheet>>,
        run: Option<u64>,
    ) -> Result<MouthWrite, SoundError> {
        self.sound_performance_put(id, range, permutation, curve, sheet.map(|sheet| (None, sheet)), run, None)
    }

    /// Apply the facial payload, jaw curve and Lips sheet together.
    #[cfg(feature = "native")]
    pub(super) fn sound_face_put(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        curve: &[u8],
        previous: Arc<Sheet>,
        sheet: Arc<Sheet>,
        facial: Option<Arc<[u8]>>,
    ) -> Result<MouthWrite, SoundError> {
        self.sound_performance_put(id, range, permutation, curve, Some((Some(previous), sheet)), None, facial)
    }

    fn sound_performance_put(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        curve: &[u8],
        sheets: Option<(Option<Arc<Sheet>>, Arc<Sheet>)>,
        run: Option<u64>,
        facial: Option<Arc<[u8]>>,
    ) -> Result<MouthWrite, SoundError> {
        let place = self.sound_mouth_open(id, range, permutation)?;
        place.check(curve).map_err(SoundError::Refused)?;
        let own = self.sound_mouth_own(&place, id, range, permutation)?;
        let given = matches!(place, Place::Package { .. });
        if facial.is_some() && !given {
            return Err(SoundError::Refused("Open the level as a package to give the sound a facial sequence.".into()));
        }
        let key = self.sound_key(id).0;
        let slot = (key.clone(), id, range, permutation);
        let shown = self.audition.mouth.edits.get(&slot).map_or_else(|| own.clone(), |e| e.drawn.clone());
        let changed = shown.iter().zip(curve).filter(|(a, b)| a != b).count();
        if given && (changed != 0 || facial.is_some()) {
            // So that a save has nothing left to read of the disc.
            self.sound_mouths_copied(id)?;
        }
        let stored_facial = facial.as_ref().map(|_| self.sound_facial_own(id, range, permutation)).transpose()?;
        // Other maps' edits are gone with their map.
        self.audition.mouth.edits.retain(|s, _| s.0 == key);
        self.audition.mouth.undo.retain(|s| s.slot.0 == key);
        self.audition.mouth.redo.retain(|s| s.slot.0 == key);
        self.audition.mouth.sheets.retain(|s, _| s.0 == key);
        self.audition.mouth.copied.retain(|s, _| s.0 == key);
        let pending_facial = self.audition.mouth.edits.get(&slot).and_then(|e| e.facial.clone());
        let facial_step = facial.as_ref().zip(stored_facial.as_ref()).map(|(new, saved)| {
            [pending_facial.clone().unwrap_or_else(|| saved.clone()), new.clone()]
        });
        let facial = match (facial, stored_facial) {
            (Some(new), Some(saved)) => (new != saved).then_some(new),
            _ => pending_facial,
        };
        let before = if given { Some(shown) } else { self.mouth_edited(id, range, permutation) };
        let edited = curve != &*own || facial.is_some();
        let sheets = sheets.map(|(previous, sheet)| {
            let before = self.audition.mouth.sheets.get(&slot).cloned().or(previous);
            [before, Some(sheet)]
        });
        self.audition.mouth.note(Step {
            serial: self.tags.next_step(),
            slot: slot.clone(),
            place: place.clone(),
            after: if changed == 0 { before.clone() } else { (given || edited).then_some(curve.into()) },
            before,
            sheets: sheets.clone(),
            facial: facial_step,
            run,
        });
        if let Some([_, Some(sheet)]) = sheets {
            self.audition.mouth.sheets.insert(slot.clone(), sheet);
        }
        if changed == 0 && facial.is_none() {
            self.push_sound_changes();
            return Ok(MouthWrite { ticks: curve.len(), changed, edited });
        }
        // Permutations that share a descriptor share the bytes: the last
        // drawing wins for all of them.
        self.audition
            .mouth
            .edits
            .retain(|s, e| *s == slot || !(s.1 == id && e.place.shares(&place)));
        if edited {
            self.audition.mouth.edits.insert(
                slot,
                Edit {
                    place,
                    drawn: curve.into(),
                    facial,
                },
            );
        } else {
            self.audition.mouth.edits.remove(&slot);
        }
        self.push_sound_changes();
        Ok(MouthWrite {
            ticks: curve.len(),
            changed,
            edited,
        })
    }

    /// Give the permutation the curve of its own loudness
    /// ([`envelope`]) at `gain` and `smoothing`, as one redraw.
    pub fn sound_mouth_from_sound(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        gain: f32,
        smoothing: f32,
    ) -> Result<MouthWrite, SoundError> {
        let ticks = self.sound_mouth_ticks(id, range, permutation)?;
        let clip = self.sound_clip(id, range, permutation)?;
        let curve = envelope(&clip, ticks, gain, smoothing);
        self.sound_mouth_write(id, range, permutation, &curve)
    }

    /// Put the permutation's curve back as the file has it, or as the
    /// package gives it, as one undo step. Whether it was redrawn.
    pub fn sound_mouth_revert(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
    ) -> Result<bool, SoundError> {
        let slot = (self.sound_key(id).0, id, range, permutation);
        let Some(place) = self.audition.mouth.edits.get(&slot).map(|edit| edit.place.clone()) else {
            return Ok(false);
        };
        let after = match &place {
            Place::Map(_) => None,
            place => Some(self.sound_mouth_own(place, id, range, permutation)?),
        };
        let old = self.audition.mouth.edits.remove(&slot).expect("checked above");
        if let (Some(facial), Some(drawn)) = (old.facial, &after) {
            self.audition.mouth.edits.insert(slot.clone(), Edit {
                place: old.place.clone(),
                drawn: drawn.clone(),
                facial: Some(facial),
            });
        }
        self.audition.mouth.note(Step {
            serial: self.tags.next_step(),
            slot,
            place: old.place,
            before: Some(old.drawn),
            after,
            sheets: None,
            facial: None,
            run: None,
        });
        self.push_sound_changes();
        Ok(true)
    }

    /// Undo the last redraw of the shown map. Which permutation it was, or
    /// `None` when there is nothing to undo.
    pub fn sound_mouth_undo(&mut self) -> Option<(TagId, usize, usize)> {
        let key = self.sound_key(TagId(0)).0;
        let shown = self
            .audition
            .mouth
            .step_back(true, |s| s.slot.0 == key)?;
        let slot = (shown.slot.1, shown.slot.2, shown.slot.3);
        self.mouth_show(shown);
        Some(slot)
    }

    /// The curves of the map's own that are not as it came: those drawn and
    /// not saved, and those the package gives. One for each place, where
    /// takes share it. A mouth the map's file has no place for is said to be
    /// left out.
    fn mouths_laid(&mut self) -> Result<Vec<(Slot, MouthSpan, Arc<[u8]>)>, String> {
        if !self.session.is_open() || !self.kept_in_package() {
            return Ok(Vec::new());
        }
        let package = self.write_target_name();
        let given = self.sounds_kept(&package)?.sounds.iter().filter(|(_, source)| source.ends_with(EXTENSION));
        let given: Vec<String> = given.map(|(path, _)| path.clone()).collect();
        let drawn: Vec<(String, TagId)> = {
            let edits = self.audition.mouth.edits.iter();
            let edits = edits.filter(|(_, e)| matches!(e.place, Place::Package { .. }));
            edits.map(|(slot, _)| (slot.0.clone(), slot.1)).collect()
        };
        if given.is_empty() && drawn.is_empty() {
            return Ok(Vec::new());
        }
        if self.browsing().is_some() {
            return Err("another map's tags are shown. Go back to the level, then write it again".into());
        }
        let (key, ..) = self.sound_key(TagId(0));
        let mut sounds: BTreeSet<TagId> = drawn.into_iter().filter(|(of, _)| *of == key).map(|(_, id)| id).collect();
        let named = given.iter().filter_map(|path| super::audition::sound_named(self.shown_tags(), path));
        sounds.extend(named);
        let mut out: Vec<(Slot, MouthSpan, Arc<[u8]>)> = Vec::new();
        let mut left = 0;
        for id in sounds {
            let ranges: Vec<usize> = self.sound_info(id).map_err(refused)?.ranges.iter().map(Vec::len).collect();
            for (range, takes) in ranges.into_iter().enumerate() {
                for permutation in 0..takes {
                    let Some(curve) = self.sound_mouth(id, range, permutation).map_err(refused)? else { continue };
                    let place = self.sound_mouth_place(id, range, permutation).map_err(refused)?;
                    if place.as_ref().is_some_and(|(span, _)| *curve == *span.curve) {
                        continue;
                    }
                    let Some((span, _)) = place.filter(|(span, _)| span.resource.file == ResourceFile::Local) else {
                        left += 1;
                        continue;
                    };
                    if out.iter().any(|(_, s, _)| (s.resource.offset, s.offset) == (span.resource.offset, span.offset)) {
                        continue;
                    }
                    check_writable(&span, &curve)?;
                    out.push(((key.clone(), id, range, permutation), span, curve));
                }
            }
        }
        if left > 0 {
            let mouths = super::frame::plural(left, "mouth", "mouths");
            self.notice(format!(
                "The map is written without {mouths} drawn here, for a line that came with none or shares its mouth with other levels. Only a level built with the package has those"
            ));
        }
        Ok(out)
    }

    /// Says that a whole map is written with the mouths it came with.
    fn mouths_not_laid(&mut self, why: &str) {
        self.notice(format!("The map is written with the mouths its own sounds came with, not the ones drawn here: {why}"));
    }

    /// What Export map writes for the mouths a package keeps: over the map's
    /// own. They stay the package's, so the session is not handed them.
    pub(super) fn mouths_exported(&mut self) -> Vec<RawPatch> {
        match self.mouths_laid() {
            Ok(laid) => laid.iter().map(|(_, span, curve)| raw_patch(span, curve)).collect(),
            Err(why) => {
                self.mouths_not_laid(&why);
                Vec::new()
            }
        }
    }

    /// Make the mouths a package keeps the map's, which is about to have a
    /// file of its own. Should that not be written, they go back at the next
    /// save ([`Self::mouths_settle`]).
    pub(super) fn mouths_into_map(&mut self) {
        let laid = match self.mouths_laid() {
            Ok(laid) => laid,
            Err(why) => return self.mouths_not_laid(&why),
        };
        for slot in self.mouths_over(true) {
            if self.sound_mouths_shared(slot.1).is_ok_and(|shared| !shared) {
                self.audition.mouth.edits.remove(&slot);
            }
        }
        for (slot, span, drawn) in laid {
            self.audition.mouth.edits.insert(slot, Edit { place: Place::Map(span), drawn, facial: None });
        }
        self.hand_sound_changes();
    }

    /// The redraws of a curve the sound came with that go into the package,
    /// or those that go into the map.
    fn mouths_over(&self, package: bool) -> Vec<Slot> {
        // Asked at every change, of a map with none nearly always.
        if self.audition.mouth.edits.is_empty() {
            return Vec::new();
        }
        let (key, ..) = self.sound_key(TagId(0));
        let over = |place: &Place| match place {
            Place::Map(_) => !package,
            Place::Package { came, .. } => package && came.is_some(),
        };
        let edits = self.audition.mouth.edits.iter();
        edits.filter(|(slot, e)| slot.0 == key && e.facial.is_none() && over(&e.place)).map(|(slot, _)| slot.clone()).collect()
    }

    /// Have each redraw go where saves go, which a map saved under a name of
    /// its own changes. One the package cannot have stays the map's.
    fn mouths_settle(&mut self) {
        for slot in self.mouths_over(!self.kept_in_package()) {
            let Ok(place) = self.sound_mouth_room(slot.1, slot.2, slot.3) else { continue };
            if let Some(e) = self.audition.mouth.edits.get_mut(&slot) {
                e.place = place;
            }
        }
    }

    /// What the save writes over the map's own curves: each redrawn one a raw
    /// patch of its bytes in the extra-info resource, handed to the session
    /// (replacing what it held). Nothing redrawn hands an empty set.
    pub(crate) fn push_sound_changes(&mut self) {
        if self.session.is_open() {
            self.mouths_settle();
            self.hand_sound_changes();
        }
    }

    fn hand_sound_changes(&mut self) {
        let key = self.sound_key(TagId(0)).0;
        let mut c = GeometryChanges::default();
        for (slot, e) in &self.audition.mouth.edits {
            if slot.0 != key {
                continue;
            }
            // The package's go with it (`Self::mouths_keep`).
            let Place::Map(span) = &e.place else { continue };
            match check_writable(span, &e.drawn) {
                Ok(()) => c.raw_patches.push(raw_patch(span, &e.drawn)),
                Err(why) => {
                    c.refusal = Some(why);
                    break;
                }
            }
        }
        let r = self.session.set_sound_changes(c);
        self.ok_or_log(r);
    }
}
