//! A looping sound (`lsnd`) on the Sound screen. A track of one plays a
//! start, a loop round and round and an end, each a sound of its own
//! (`sim_sound::looping`), and another three when a script asks for the
//! alternate. Here the three are one document: laid end to end, with the loop
//! marked. Saving cuts it there again ([`sound_edit::mixdown::LoopMix`]).
use std::sync::Arc;

use map::TagId;
#[cfg(feature = "native")]
use sound_edit::mixdown::BLOCK;
use sound_edit::mixdown::{LoopMix, LoopParts};
use sound_edit::project::Loop;
use sound_edit::{Looping, Pool, Project, Target, Wave};

use super::super::App;
use super::super::art_reads::is_reading;
use super::super::audition::wave_of;
use super::super::tag_doc::TagDoc;
use super::Mix;
use super::open::{key_of, leaf};

/// What is before a document's loop, the loop and what is after it, each as
/// long as it is saved.
#[cfg(feature = "native")]
pub(super) struct Around {
    /// [`PARTS`]' sounds.
    pub parts: [Option<Wave>; 3],
    /// The sound of a part that was taken out: as short as one can be.
    pub none: Wave,
}

/// What the parts are called, in the order they play.
pub const PARTS: [&str; 3] = ["Start", "Loop", "End"];
/// Where the tracks of a looping sound are in it, and how long one is
/// (`defs/lsnd.txt`).
const TRACKS: u32 = 0x1c;
const TRACK_LEN: u32 = 0x58;
const MOST_TRACKS: u32 = 64;
/// Where the start, the loop and the end are in a track: as it usually goes,
/// and the alternate.
const PIECES: [[u32; 3]; 2] = [[0x14, 0x1c, 0x24], [0x40, 0x2c, 0x34]];
/// What of a sound's end is only its loop brought to whole blocks of the
/// game's codec, frames of the output.
#[cfg(feature = "native")]
const ROUNDED: usize = BLOCK / 2;

/// One thing a looping sound plays round and round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Round {
    pub into: Looping,
    /// It in a word or two: which track, and whether it is the alternate.
    pub name: String,
    /// [`PARTS`]' sounds. A track need not have a start or an end.
    pub pieces: [Option<TagId>; 3],
}

fn word(doc: &TagDoc, tag: TagId, at: u32) -> Option<u32> {
    doc.read(tag, at, 4).and_then(|b| <[u8; 4]>::try_from(&b[..]).ok()).map(u32::from_le_bytes)
}

/// What the looping sound `tag` can be opened as, in the order of its tracks.
pub fn rounds(doc: &TagDoc, tag: TagId) -> Vec<Round> {
    let Some(lsnd) = doc.tag(tag).filter(|t| t.group.0 == *b"lsnd") else { return Vec::new() };
    let head = |at: u32| word(doc, tag, lsnd.address + at).unwrap_or(0);
    let (count, tracks) = (head(TRACKS).min(MOST_TRACKS), head(TRACKS + 4));
    let mut out = Vec::new();
    for n in 0..count {
        let track = tracks + n * TRACK_LEN;
        for (alternate, pieces) in [false, true].into_iter().zip(PIECES) {
            let sound = |at: u32| word(doc, tag, track + at + 4).map(TagId).filter(|&s| doc.tag(s).is_some_and(|t| t.group.0 == *b"snd!"));
            let pieces = pieces.map(sound);
            if pieces[1].is_none() {
                continue;
            }
            let name = word(doc, tag, track).filter(|&id| id != 0).and_then(|id| doc.string(id).map(str::to_owned));
            let mut words = match name {
                Some(name) => format!("{}, {name}", n + 1),
                None => format!("{}", n + 1),
            };
            if alternate {
                words.push_str(", alternate");
            }
            out.push(Round { into: Looping { track: n as usize, alternate }, name: words, pieces });
        }
    }
    out
}

/// All of a document's sound, and what of the document that is of: where it
/// loops and goes is not heard in it.
pub(super) struct Whole {
    of: Project,
    mix: LoopMix,
    parts: Option<(Loop, f64, Arc<LoopParts>)>,
}

impl Mix {
    /// Whether the sound that was worked out is still that of the document.
    /// Keeps it only while there is a loop to cut out of it.
    pub(super) fn still_whole(&mut self) -> bool {
        let project = self.history.project();
        let same = self.whole.as_ref().is_some_and(|w| w.of == project.as_heard());
        if !same || project.loop_points.is_none() {
            self.whole = None;
        }
        same
    }

    /// Keeps `samples`, all of the finished sound.
    pub(super) fn keep_whole(&mut self, samples: Vec<f32>) {
        let mix = LoopMix::new(samples, self.rate(), &self.output());
        self.whole = mix.ok().map(|mix| Whole { of: self.project().as_heard(), mix, parts: None });
    }

    /// The start, the loop and the end as they are saved; none with no loop
    /// marked, and until the sound is worked out.
    pub fn parts(&mut self) -> Option<Arc<LoopParts>> {
        let project = self.history.project();
        let (points, seam) = (project.loop_points?, project.seam_ms);
        let whole = self.whole.as_mut()?;
        if let Some((p, s, parts)) = &whole.parts
            && (*p, *s) == (points, seam)
        {
            return Some(parts.clone());
        }
        let parts = Arc::new(whole.mix.cut(points, seam).ok()?);
        whole.parts = Some((points, seam, parts.clone()));
        Some(parts)
    }
}

impl App {
    /// The open level's looping sound called `path`.
    fn loop_tag(&self, path: &str) -> Option<TagId> {
        self.shown_tags().tags().iter().find(|t| t.group.0 == *b"lsnd" && t.name.eq_ignore_ascii_case(path)).map(|t| t.id)
    }

    /// Whether the open level has a looping sound called `path`.
    pub fn has_loop(&self, path: &str) -> bool {
        self.loop_tag(path).is_some()
    }

    /// The track of a looping sound `target` says, as the open level has it.
    pub fn loop_round(&self, target: &Target) -> Result<Round, String> {
        let into = target.looping.ok_or("it does not go into a looping sound")?;
        let tag = self.loop_tag(&target.tag).ok_or_else(|| format!("the open level has no looping sound {}", target.tag))?;
        rounds(self.shown_tags(), tag).into_iter().find(|r| r.into == into).ok_or_else(|| {
            let other = if into.alternate { "alternate loop" } else { "loop" };
            format!("track {} of {} has no {other}", into.track + 1, target.tag)
        })
    }

    /// Which take of a part's sound goes with take `take` of the loop: the
    /// same one, or for a start or an end that has no such take its first.
    pub(super) fn loop_take(&mut self, part: &str, sound: TagId, take: usize) -> Result<usize, String> {
        let takes = self.sound_info(sound).map_err(|e| e.to_string())?.ranges.first().map_or(0, Vec::len);
        match take < takes {
            true => Ok(take),
            false if part == PARTS[1] => Err(format!("the loop has no take {}: it has {takes}", take + 1)),
            false => Ok(0),
        }
    }

    /// Opens a track of the open level's looping sound `tag`, in front: its
    /// start, its loop and its end, one after the other, or the document they
    /// were last made with, when the package has one.
    pub fn mix_open_loop(&mut self, tag: TagId, into: Looping, take: usize) -> Result<u64, String> {
        let whole = super::super::edit_lines::tag_ref(self.shown_tags(), tag).ok_or("the looping sound has no path in this level")?;
        let path = whole.split_once(':').map_or(whole.as_str(), |(_, p)| p).to_owned();
        let target = Target { looping: Some(into), permutation: take, ..Target::new(&path) };
        let same = |t: &Target| t.tag.eq_ignore_ascii_case(&path) && (t.looping, t.permutation) == (Some(into), take);
        let open = self.mixes.all().iter().find(|m| m.project().target.as_ref().is_some_and(same));
        if let Some(open) = open.map(|m| m.id) {
            self.show_mix(open);
            return Ok(open);
        }
        let round = self.loop_round(&target)?;
        if let Some(saved) = self.loop_saved(&target) {
            return self.mix_open(&saved);
        }
        let mut parts = Vec::new();
        for (name, sound) in PARTS.into_iter().zip(round.pieces) {
            let Some(sound) = sound else { continue };
            match self.loop_wave(name, sound, take) {
                Ok(wave) => parts.push((name, wave)),
                Err(why) => {
                    if !is_reading(&why) {
                        self.mixes.pieces.clear();
                    }
                    return Err(why);
                }
            }
        }
        self.mixes.pieces.clear();
        let id = self.mix_of_loop(leaf(&path), &parts, target)?;
        self.show_mix(id);
        Ok(id)
    }

    /// A take of a part, held until the others are read too: in the browser
    /// each comes from the disc by itself, and only the last one stays.
    fn loop_wave(&mut self, part: &str, sound: TagId, take: usize) -> Result<Arc<Wave>, String> {
        let key = (self.shown_map_name().map(str::to_owned), sound, take);
        if let Some((_, wave)) = self.mixes.pieces.iter().find(|(k, _)| *k == key) {
            return Ok(wave.clone());
        }
        let there = self.loop_take(part, sound, take)?;
        let clip = self.sound_clip(sound, 0, there).map_err(|e| e.to_string())?;
        let wave = Arc::new(wave_of(&clip));
        self.mixes.pieces.push((key, wave.clone()));
        Ok(wave)
    }

    /// `parts` one after the other on one track, with the loop marked.
    fn mix_of_loop(&mut self, name: &str, parts: &[(&str, Arc<Wave>)], target: Target) -> Result<u64, String> {
        let round = parts.iter().find(|p| p.0 == PARTS[1]).ok_or("it has no loop")?;
        let mut project = Project::new(round.1.rate);
        let mut pool = Pool::new();
        let track = project.add_track("Track 1");
        let mut waves = Vec::new();
        for (part, wave) in parts {
            let key = key_of(part, wave);
            if !project.sources.contains_key(&key) {
                pool.add(&mut project, &key, &format!("{key}.wav"), wave, &[])?;
            }
            let at = project.end();
            let clip = project.insert_clip(track, &key, at)?;
            project.clip_mut(clip)?.name = (*part).to_owned();
            if *part == PARTS[1] {
                project.loop_points = Some(Loop { from: at, to: project.end() });
            }
            waves.push((key, wave.clone()));
        }
        project.target = Some(target);
        project.check()?;
        let mix = self.mixes.add(name, project, pool);
        mix.waves.extend(waves);
        mix.settle()?;
        mix.revision = 0;
        Ok(mix.id)
    }

    /// Sound `id` cut where its loop is marked.
    #[cfg(feature = "native")]
    pub(super) fn loop_around(&mut self, id: u64) -> Result<Around, String> {
        let mix = self.mixes.get_mut(id)?;
        let points = mix.project().loop_points.ok_or("no part of it is marked to go round: Shift and a drag on the ruler marks it")?;
        let parts = mix.parts().ok_or("the loop could not be made")?;
        // A tail that rings on after the last clip is no end of the sound's.
        let after = mix.end().saturating_sub(points.to) * u64::from(parts.body.rate) / u64::from(mix.rate());
        let end = parts.end.clone().filter(|_| after as usize > ROUNDED);
        let none = Wave { channels: parts.body.channels, rate: parts.body.rate, pcm: vec![0; BLOCK * usize::from(parts.body.channels)] };
        Ok(Around { parts: [parts.start.clone(), Some(parts.body.clone()), end], none })
    }

    /// The parts of sound `id` with the sound each goes into. Refused, before
    /// anything is written, when one of them has nowhere to go.
    #[cfg(feature = "native")]
    pub(super) fn loop_goes(&mut self, id: u64, target: &Target) -> Result<Vec<(&'static str, TagId, Wave)>, String> {
        let round = self.loop_round(target)?;
        let Around { parts, none } = self.loop_around(id)?;
        let mut goes: Vec<(&str, TagId, Wave)> = Vec::new();
        for ((name, sound), part) in PARTS.into_iter().zip(round.pieces).zip(parts) {
            let Some(sound) = sound else {
                if part.is_some() {
                    let (what, fix) = if name == PARTS[0] { ("before", "Mark the loop from the very start") } else { ("after", "Mark the loop up to the end") };
                    return Err(format!("there is sound {what} the loop, and track {} of {} has no {} for it. {fix}, or give the track one on its tag first", round.into.track + 1, target.tag, name.to_lowercase()));
                }
                continue;
            };
            if let Some(at) = goes.iter().position(|g| g.1 == sound) {
                if part.as_ref().is_some_and(|p| *p == goes[at].2) {
                    continue;
                }
                let path = self.shown_tags().tag(sound).map(|t| t.name.clone()).unwrap_or_default();
                return Err(format!("the {} and another part are both {path}, so one would be written over the other. Give the track a sound of its own for it on its tag first", name.to_lowercase()));
            }
            goes.push((name, sound, part.unwrap_or_else(|| none.clone())));
        }
        Ok(goes)
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "looping_tests.rs"]
mod tests;
