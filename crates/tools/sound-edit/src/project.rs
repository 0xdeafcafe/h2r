//! A many-track document: tracks of clips over source sounds. A clip names
//! a range of a source and how it is heard; the source itself is never
//! written. The document is text (`to_yaml`) and holds no samples: those
//! are a [`Pool`](crate::pool::Pool)'s.
//!
//! Times are whole frames at the project's rate, from its start.
mod change;
mod editing;
mod history;
mod levels;
mod ops;
mod snap;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Edit;
use crate::edit::MAX_GAIN_DB;
use crate::envelope::{Envelope, Fade};
use crate::fx::Chain;
use crate::pool::Pool;
use crate::target::Target;

pub use change::{Change, On};
pub use editing::{QuietScan, zero_crossing};
pub use history::History;
pub use ops::{Clipboard, Edge, Ripple, Selection};
pub use snap::{Grid, Snap};

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// A sound the clips play.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// Where the caller finds it.
    pub file: String,
    /// Its length after `edits`, at the project's rate.
    pub frames: u64,
    /// The sound's own edit list, heard by every clip over it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Edit>,
}

/// A range of a source on a track. Heard in this order: the range, its
/// effects, then gain, volume line, fades and pan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub id: u64,
    pub name: String,
    pub source: String,
    /// Where it starts on the track.
    pub at: u64,
    /// The first source frame it plays.
    pub from: u64,
    /// How many source frames it plays.
    pub len: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f64,
    /// -1 left, 1 right.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pan: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub mute: bool,
    /// Recorded as one of several takes ([`Project::choose_take`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub take: bool,
    #[serde(default, skip_serializing_if = "Fade::is_none")]
    pub fade_in: Fade,
    #[serde(default, skip_serializing_if = "Fade::is_none")]
    pub fade_out: Fade,
    /// Its volume line, from its own start.
    #[serde(default, skip_serializing_if = "Envelope::is_empty")]
    pub volume: Envelope,
    #[serde(default, skip_serializing_if = "Chain::is_empty")]
    pub effects: Chain,
}

/// `v * num / den` to the nearest whole.
fn scale(v: u64, num: u64, den: u64) -> u64 {
    if num == den || den == 0 {
        return v;
    }
    let den = u128::from(den);
    ((u128::from(v) * u128::from(num) + den / 2) / den) as u64
}

impl Clip {
    fn new(id: u64, source: &str, at: u64, len: u64) -> Self {
        Clip {
            id,
            name: source.to_owned(),
            source: source.to_owned(),
            at,
            from: 0,
            len,
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            take: false,
            fade_in: Fade::default(),
            fade_out: Fade::default(),
            volume: Envelope::default(),
            effects: Chain::default(),
        }
    }

    /// Its length on the track: `len`, unless an effect changes the speed.
    pub fn frames(&self) -> u64 {
        self.effects.frames(self.len)
    }

    /// The frame after its last.
    pub fn end(&self) -> u64 {
        self.at + self.frames()
    }

    /// The factor of its gain, volume line and fades at each frame from
    /// `from`, counted from its start, written to `gains`. Past its end
    /// (an echo's tail) a fade out stays at silence and the rest holds.
    pub fn gains(&self, from: u64, gains: &mut [f64]) {
        gains.fill(crate::envelope::gain_of(self.gain_db));
        self.volume.apply(from, gains);
        let frames = self.frames();
        if self.fade_in.is_none() && self.fade_out.is_none() {
            return;
        }
        for (i, g) in gains.iter_mut().enumerate() {
            let at = from + i as u64;
            if at < frames {
                *g *= self.fade_in.gain(at, frames) * self.fade_out.gain(frames - 1 - at, frames);
            } else if !self.fade_out.is_none() {
                *g = 0.0;
            }
        }
    }

    /// The clip from `a` up to `b` frames after its start, where it was on
    /// the track. A fade stays with the end it is at.
    fn part(&self, a: u64, b: u64) -> Clip {
        let frames = self.frames();
        let first = scale(a, self.len, frames).min(self.len.saturating_sub(1));
        let last = scale(b, self.len, frames).clamp(first + 1, self.len.max(first + 1));
        let from = if self.effects.reversed() {
            self.from + (self.len - last)
        } else {
            self.from + first
        };
        Clip {
            at: self.at + a,
            from,
            len: last - first,
            fade_in: if a == 0 {
                self.fade_in
            } else {
                Fade::default()
            },
            fade_out: if b == frames {
                self.fade_out
            } else {
                Fade::default()
            },
            volume: self.volume.part(a, b),
            effects: editing::part_effects(&self.effects, self.len, a, b),
            ..self.clone()
        }
    }

    fn check(&self, sources: &BTreeMap<String, Source>) -> Result<(), String> {
        let source = sources
            .get(&self.source)
            .ok_or_else(|| format!("{} is not a source", self.source))?;
        if self.len == 0
            || self
                .from
                .checked_add(self.len)
                .is_none_or(|end| end > source.frames)
        {
            return Err(format!(
                "frames {}+{} are not inside {} ({})",
                self.from, self.len, self.source, source.frames
            ));
        }
        self.at
            .checked_add(self.frames())
            .ok_or("The clip goes past the end of the timeline")?;
        level(self.gain_db, self.pan)?;
        self.volume.check()?;
        self.effects.check()
    }
}

fn level(gain_db: f64, pan: f64) -> Result<(), String> {
    if !(gain_db.is_finite() && gain_db <= MAX_GAIN_DB) {
        return Err(format!("gain_db {gain_db}: at most {MAX_GAIN_DB} dB"));
    }
    if !(-1.0..=1.0).contains(&pan) {
        return Err(format!("pan {pan}: from -1 to 1"));
    }
    Ok(())
}

/// Clips played together. Where two overlap, both are heard. Heard in this
/// order: its clips, its effects, then gain, volume line and pan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pan: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub mute: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub solo: bool,
    #[serde(default, skip_serializing_if = "Envelope::is_empty")]
    pub volume: Envelope,
    #[serde(default, skip_serializing_if = "Chain::is_empty")]
    pub effects: Chain,
    /// In the order they start.
    #[serde(default)]
    pub clips: Vec<Clip>,
}

/// A marker (`from == to`) or a label over a range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub id: u64,
    pub from: u64,
    pub to: u64,
    pub text: String,
}

/// The part a looping sound repeats: from `from` up to `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Loop {
    pub from: u64,
    pub to: u64,
}

/// The document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub rate: u32,
    #[serde(default)]
    pub sources: BTreeMap<String, Source>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// In the order they start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<Mark>,
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub loop_points: Option<Loop>,
    /// How long the end of the loop turns into its start, ms
    /// ([`crate::mixdown::LoopMix::cut`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seam_ms: f64,
    /// Named settings saved with this project.
    #[serde(default, skip_serializing_if = "crate::fx::presets::Named::is_empty")]
    pub presets: crate::fx::presets::Named,
    /// The whole mix's, after every track: effects, then gain and line.
    #[serde(default, skip_serializing_if = "Chain::is_empty")]
    pub effects: Chain,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f64,
    #[serde(default, skip_serializing_if = "Envelope::is_empty")]
    pub volume: Envelope,
    /// The game's sound it is made for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// Where it went until that was taken out of its sound, and which taking
    /// out that was. It goes nowhere since, and its file does not say it.
    #[serde(skip)]
    pub taken: Option<(u64, Target)>,
    /// The next id a track, clip or mark gets.
    next_id: u64,
}

impl Project {
    /// An empty document at `rate` Hz.
    pub fn new(rate: u32) -> Self {
        Project {
            rate,
            sources: BTreeMap::new(),
            tracks: Vec::new(),
            marks: Vec::new(),
            loop_points: None,
            seam_ms: 0.0,
            presets: Default::default(),
            effects: Chain::default(),
            gain_db: 0.0,
            volume: Envelope::default(),
            target: None,
            taken: None,
            next_id: 1,
        }
    }

    /// It with nothing of what its samples do not go by: its loop, its marks
    /// and where it goes. Two that are the same are heard the same.
    pub fn as_heard(&self) -> Self {
        Project {
            marks: Vec::new(),
            loop_points: None,
            seam_ms: 0.0,
            presets: Default::default(),
            target: None,
            taken: None,
            ..self.clone()
        }
    }

    /// A package sound opened as one clip on one track, at its own rate and
    /// with the edits its `<name>.sound.yaml` lists.
    pub fn from_sound(
        file: &str,
        wave: &crate::Wave,
        edits: &[Edit],
    ) -> Result<(Self, Pool), String> {
        let mut project = Project::new(wave.rate);
        let mut pool = Pool::new();
        pool.add(&mut project, file, file, wave, edits)?;
        let track = project.add_track("Track 1");
        project.insert_clip(track, file, 0)?;
        project.check()?;
        Ok((project, pool))
    }

    pub fn from_yaml(text: &str) -> Result<Self, String> {
        let mut project: Project = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        project.tidy();
        project.check()?;
        Ok(project)
    }

    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Clips and marks in the order they start.
    fn tidy(&mut self) {
        for track in &mut self.tracks {
            track.clips.sort_by_key(|c| (c.at, c.id));
        }
        self.marks.sort_by_key(|m| (m.from, m.to, m.id));
    }

    /// Every name resolves and every setting is one that can be played.
    pub fn check(&self) -> Result<(), String> {
        if !(8_000..=192_000).contains(&self.rate) {
            return Err(format!(
                "{} Hz: a project is at 8,000 to 192,000 Hz",
                self.rate
            ));
        }
        let mut ids = BTreeSet::new();
        let mut fresh = |id: u64| {
            if id < self.next_id && ids.insert(id) {
                Ok(())
            } else {
                Err(format!("id {id} is used twice or was never given out"))
            }
        };
        for track in &self.tracks {
            let named = |e: String| format!("track {:?}: {e}", track.name);
            fresh(track.id)?;
            level(track.gain_db, track.pan).map_err(named)?;
            track.volume.check().map_err(named)?;
            track.effects.check().map_err(named)?;
            for clip in &track.clips {
                fresh(clip.id)?;
                clip.check(&self.sources)
                    .map_err(|e| format!("track {:?}, clip {:?}: {e}", track.name, clip.name))?;
            }
        }
        for mark in &self.marks {
            fresh(mark.id)?;
            if mark.from > mark.to {
                return Err(format!("label {:?} ends before it starts", mark.text));
            }
        }
        if self.loop_points.is_some_and(|l| l.from >= l.to) {
            return Err("the loop ends before it starts".into());
        }
        crate::mixdown::check_seam(self.seam_ms)?;
        level(self.gain_db, 0.0)?;
        self.volume.check()?;
        self.effects.check().map_err(|e| format!("the mix: {e}"))?;
        self.presets.check()?;
        self.target.as_ref().map_or(Ok(()), Target::check)?;
        for range in self.noise_samples() {
            let frames = self.sources.get(&range.source).map(|s| s.frames);
            let end = range.from.checked_add(range.len);
            if !matches!((frames, end), (Some(n), Some(end)) if end <= n) {
                return Err(format!("the noise sample is not inside {}", range.source));
            }
        }
        Ok(())
    }

    fn noise_samples(&self) -> impl Iterator<Item = &crate::fx::SourceRange> {
        let clips = self
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| &c.effects);
        self.tracks
            .iter()
            .map(|t| &t.effects)
            .chain(clips)
            .chain(std::iter::once(&self.effects))
            .flat_map(|chain| chain.samples())
    }

    /// The keys of the sources something here plays or learns noise from.
    pub fn used_sources(&self) -> BTreeSet<&str> {
        let clips = self.tracks.iter().flat_map(|t| &t.clips);
        clips
            .map(|c| c.source.as_str())
            .chain(self.noise_samples().map(|r| r.source.as_str()))
            .collect()
    }

    /// Drop the sources nothing uses; how many went.
    pub fn drop_unused_sources(&mut self) -> usize {
        let used: BTreeSet<String> = self.used_sources().into_iter().map(str::to_owned).collect();
        let before = self.sources.len();
        self.sources.retain(|key, _| used.contains(key));
        before - self.sources.len()
    }

    /// The end of the last clip.
    pub fn end(&self) -> u64 {
        let clips = self.tracks.iter().flat_map(|t| &t.clips);
        clips.map(Clip::end).max().unwrap_or(0)
    }

    /// Whether a track is heard: not muted, and soloed if any is.
    pub fn audible(&self, track: &Track) -> bool {
        !track.mute && (track.solo || !self.tracks.iter().any(|t| t.solo))
    }

    pub fn add_track(&mut self, name: &str) -> u64 {
        let id = self.id();
        self.tracks.push(Track {
            id,
            name: name.to_owned(),
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            volume: Envelope::default(),
            effects: Chain::default(),
            clips: Vec::new(),
        });
        id
    }

    fn row(&self, track: u64) -> Result<usize, String> {
        self.tracks
            .iter()
            .position(|t| t.id == track)
            .ok_or_else(|| format!("no track {track}"))
    }

    pub fn track(&self, id: u64) -> Result<&Track, String> {
        self.row(id).map(|t| &self.tracks[t])
    }

    pub fn track_mut(&mut self, id: u64) -> Result<&mut Track, String> {
        let t = self.row(id)?;
        Ok(&mut self.tracks[t])
    }

    pub fn remove_track(&mut self, id: u64) -> Result<Track, String> {
        let t = self.row(id)?;
        Ok(self.tracks.remove(t))
    }

    /// Put track `id` at row `to`.
    pub fn move_track(&mut self, id: u64, to: usize) -> Result<(), String> {
        let from = self.row(id)?;
        crate::edit::reorder(&mut self.tracks, from, to)
    }

    /// The row and place of a clip.
    fn place(&self, clip: u64) -> Result<(usize, usize), String> {
        for (t, track) in self.tracks.iter().enumerate() {
            if let Some(c) = track.clips.iter().position(|c| c.id == clip) {
                return Ok((t, c));
            }
        }
        Err(format!("no clip {clip}"))
    }

    pub fn clip(&self, id: u64) -> Result<&Clip, String> {
        self.place(id).map(|(t, c)| &self.tracks[t].clips[c])
    }

    pub fn clip_mut(&mut self, id: u64) -> Result<&mut Clip, String> {
        let (t, c) = self.place(id)?;
        Ok(&mut self.tracks[t].clips[c])
    }

    pub fn remove_clip(&mut self, id: u64) -> Result<Clip, String> {
        let (t, c) = self.place(id)?;
        Ok(self.tracks[t].clips.remove(c))
    }

    /// The whole of `source` as a clip of `track` at `at`; its id.
    pub fn insert_clip(&mut self, track: u64, source: &str, at: u64) -> Result<u64, String> {
        let row = self.row(track)?;
        let frames = self
            .sources
            .get(source)
            .ok_or_else(|| format!("{source} is not a source"))?
            .frames;
        let id = self.id();
        self.tracks[row]
            .clips
            .push(Clip::new(id, source, at, frames));
        self.tidy();
        Ok(id)
    }

    /// A marker at one moment; its id.
    pub fn add_marker(&mut self, at: u64, text: &str) -> u64 {
        self.add_label(at, at, text)
    }

    /// A label over a range; its id.
    pub fn add_label(&mut self, from: u64, to: u64, text: &str) -> u64 {
        let id = self.id();
        self.marks.push(Mark {
            id,
            from: from.min(to),
            to: from.max(to),
            text: text.to_owned(),
        });
        self.tidy();
        id
    }

    pub fn mark_mut(&mut self, id: u64) -> Result<&mut Mark, String> {
        self.marks
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or_else(|| format!("no marker {id}"))
    }

    pub fn remove_mark(&mut self, id: u64) -> Result<Mark, String> {
        let i = self
            .marks
            .iter()
            .position(|m| m.id == id)
            .ok_or_else(|| format!("no marker {id}"))?;
        Ok(self.marks.remove(i))
    }

    /// Hear this take: the other takes under it on its track are muted.
    pub fn choose_take(&mut self, clip: u64) -> Result<(), String> {
        let (t, c) = self.place(clip)?;
        let (from, to) = (self.tracks[t].clips[c].at, self.tracks[t].clips[c].end());
        for other in &mut self.tracks[t].clips {
            if other.id == clip {
                other.mute = false;
            } else if other.take && other.at < to && other.end() > from {
                other.mute = true;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
