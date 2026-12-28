//! What a mix needs worked out before it is all as its project says: each
//! clip's effects, then those of a track or the mix that must hear all of it
//! first. Done a piece at a time, or at once.
use super::voice::{Recipe, Voiced, Voices, same_audio};
use super::{Mixer, lay, learned};
use crate::fx::whole::{Whole, silence};
use crate::fx::{Chain, Effect};
use crate::pool::{Audio, BUS, Pool};
use crate::project::{Clip, Project, Track};

/// Frames of what goes into the effects gathered at once.
const GATHERED: usize = 4096;

/// A part of a project that is heard as it was, or without its effects,
/// until the work on it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behind {
    Clip(u64),
    /// Normalise, pitch, speed or reverse on a track must hear all of it.
    Track(u64),
    /// As a track.
    Mix,
}

/// All that decides what the effects of a track or the mix make when they
/// must hear the whole of it.
#[derive(Clone)]
pub(super) struct Key {
    /// The effects up to the last that must.
    recipe: Recipe,
    /// What they hear, less what makes no sound.
    tracks: Vec<Track>,
    audio: Vec<Audio>,
}

impl Key {
    /// `None` when no effect of `recipe` needs the whole signal.
    fn new(recipe: &Recipe, tracks: impl Iterator<Item = Track>, pool: &Pool) -> Option<Self> {
        let live = recipe.live();
        if live == 0 {
            return None;
        }
        let active = |chain: &Chain| learned(&chain.active().cloned().collect::<Vec<_>>(), pool);
        let (mut heard, mut audio) = (Vec::new(), Vec::new());
        for mut track in tracks {
            track.name.clear();
            (track.mute, track.solo) = (false, false);
            track.clips.retain(|c| !c.mute);
            for clip in &mut track.clips {
                clip.name.clear();
                clip.take = false;
                audio.extend(pool.get(&clip.source).cloned());
                audio.extend(active(&clip.effects));
            }
            audio.extend(active(&track.effects));
            heard.push(track);
        }
        Some(Key {
            recipe: Recipe::of(recipe.effects[..live].to_vec(), pool),
            tracks: heard,
            audio,
        })
    }

    /// For the effects of `track`, which hear its clips alone.
    pub fn track(track: &Track, pool: &Pool) -> Option<Self> {
        let clips = Track {
            gain_db: 0.0,
            pan: 0.0,
            volume: Default::default(),
            effects: Chain::default(),
            ..track.clone()
        };
        Self::new(
            &Recipe::new(&track.effects, pool),
            std::iter::once(clips),
            pool,
        )
    }

    /// For the effects of the whole mix.
    pub fn mix(project: &Project, pool: &Pool) -> Option<Self> {
        let heard = project.tracks.iter().filter(|t| project.audible(t));
        Self::new(&Recipe::new(&project.effects, pool), heard.cloned(), pool)
    }

    pub fn same(&self, other: &Key) -> bool {
        self.recipe.same(&other.recipe)
            && self.tracks == other.tracks
            && same_audio(&self.audio, &other.audio)
    }
}

/// A track or the mix through its effects up to the last that needs all of
/// it.
#[derive(Clone)]
pub(super) struct Made {
    pub key: Key,
    pub audio: Audio,
}

/// Work that has been done.
pub(super) enum Found {
    Voice(u64, Voiced),
    Made(Made),
}

/// What goes into the effects.
enum Input {
    /// The clip of this id, `made` still to come.
    Clip(u64, Voiced),
    Track(Key, Track, Voices),
    Mix(Key, Box<Mixer>),
}

/// One clip, track or mix going through its effects.
pub(super) struct Job {
    /// What an error is said to be of.
    name: String,
    input: Input,
    /// What goes in, and how many frames of it are there.
    dry: Vec<f32>,
    gathered: usize,
    gains: Vec<f64>,
    /// What it goes through, once all of it is there.
    whole: Option<Whole>,
    effects: Vec<Effect>,
    rate: u32,
    pool: Pool,
}

impl Job {
    fn new(
        name: String,
        input: Input,
        frames: u64,
        effects: &[Effect],
        rate: u32,
        pool: &Pool,
    ) -> Self {
        Job {
            name,
            input,
            dry: silence(frames as usize, effects, rate),
            gathered: 0,
            gains: Vec::new(),
            whole: None,
            effects: effects.to_vec(),
            rate,
            pool: pool.clone(),
        }
    }

    pub fn clip(clip: &Clip, rate: u32, pool: &Pool) -> Result<Self, String> {
        let mut voice = Voiced::plain(clip, pool)?;
        voice.recipe = Recipe::new(&clip.effects, pool);
        let effects = voice.recipe.effects[..voice.recipe.live()].to_vec();
        Ok(Self::new(
            format!("clip {:?}", clip.name),
            Input::Clip(clip.id, voice),
            clip.len,
            &effects,
            rate,
            pool,
        ))
    }

    /// Every clip of `track` that is heard is among `voices`, finished.
    pub fn track(key: Key, track: &Track, voices: &Voices, rate: u32, pool: &Pool) -> Self {
        let effects = key.recipe.effects.clone();
        let own = |c: &Clip| voices.get(&c.id).map(|v| (c.id, v.clone()));
        let voices: Voices = track.clips.iter().filter_map(own).collect();
        let frames = super::end_of(track, &voices);
        Self::new(
            format!("track {:?}", track.name),
            Input::Track(key, track.clone(), voices),
            frames,
            &effects,
            rate,
            pool,
        )
    }

    /// `mixer` plays the tracks alone, all of them finished.
    pub fn mix(key: Key, mixer: Mixer) -> Self {
        let effects = key.recipe.effects.clone();
        let (rate, pool) = (mixer.project.rate, mixer.pool.clone());
        let frames = mixer.frames();
        Self::new(
            "the mix".to_owned(),
            Input::Mix(key, Box::new(mixer)),
            frames,
            &effects,
            rate,
            &pool,
        )
    }

    /// Do one more piece; whether that was the last.
    pub fn step(&mut self) -> Result<bool, String> {
        if let Some(whole) = &mut self.whole {
            return whole.step().map_err(|e| format!("{}: {e}", self.name));
        }
        let frames = self.dry.len() / BUS;
        let to = (self.gathered + GATHERED).min(frames);
        let part = &mut self.dry[self.gathered * BUS..to * BUS];
        match &mut self.input {
            Input::Clip(_, voice) => {
                let from = voice.from as usize + self.gathered;
                for (i, frame) in part.as_chunks_mut::<BUS>().0.iter_mut().enumerate() {
                    *frame = voice.audio.frame(from + i);
                }
            }
            Input::Track(_, track, voices) => {
                lay(track, voices, self.gathered as u64, part, &mut self.gains);
            }
            Input::Mix(_, mixer) => mixer.render(part),
        }
        self.gathered = to;
        if to == frames {
            self.whole = Some(Whole::new(
                self.effects.clone(),
                std::mem::take(&mut self.dry),
                self.rate,
                self.pool.clone(),
            ));
        }
        Ok(false)
    }

    /// What it made, once [`Job::step`] has said it is done.
    pub fn finish(self) -> Result<Found, String> {
        let wet = self.whole.map(Whole::finish).unwrap_or_default();
        let audio = Audio::new(BUS, self.rate, wet)?;
        Ok(match self.input {
            Input::Clip(id, voice) => {
                let recipe = voice.recipe.clone();
                let voice = voice
                    .with_audio(audio)
                    .running(recipe, self.rate, &self.pool)?;
                Found::Voice(id, voice)
            }
            Input::Track(key, ..) | Input::Mix(key, _) => Found::Made(Made { key, audio }),
        })
    }

    /// All of it at once.
    pub fn run(mut self) -> Result<Found, String> {
        while !self.step()? {}
        self.finish()
    }

    /// Whether `mixer` is waiting for what this makes.
    fn wanted(&self, mixer: &Mixer) -> bool {
        let same = |key: &Key, other: Option<Key>| other.is_some_and(|k| k.same(key));
        let project = &mixer.project;
        mixer
            .behind()
            .into_iter()
            .any(|behind| match (&self.input, behind) {
                (Input::Clip(_, voice), Behind::Clip(id)) => project.clip(id).is_ok_and(|c| {
                    voice.is(c, &mixer.pool)
                        || (voice.from == c.from
                            && voice.len == c.len
                            && mixer
                                .pool
                                .get(&c.source)
                                .is_some_and(|a| a.same(&voice.audio))
                            && voice
                                .recipe
                                .same_prefix(&Recipe::new(&c.effects, &mixer.pool)))
                }),
                (Input::Track(key, ..), Behind::Track(id)) => project
                    .track(id)
                    .is_ok_and(|t| same(key, Key::track(t, &mixer.pool))),
                (Input::Mix(key, _), Behind::Mix) => same(key, Key::mix(project, &mixer.pool)),
                _ => false,
            })
    }
}

/// The work a mixer is in the middle of. A copy of a mixer starts its own.
#[derive(Default)]
pub(super) struct Doing(Option<Box<Job>>);

impl Clone for Doing {
    fn clone(&self) -> Self {
        Doing(None)
    }
}

impl Doing {
    /// Let go of work that `mixer` no longer waits for.
    pub fn kept_for(self, mixer: &Mixer) -> Self {
        Doing(self.0.filter(|job| job.wanted(mixer)))
    }
}

impl Mixer {
    /// What is not as the project says yet, in the order it is worked on: the
    /// clips the playing comes to first.
    pub fn behind(&self) -> Vec<Behind> {
        let (project, pool) = (&self.project, &self.pool);
        let heard = project.tracks.iter().filter(|t| project.audible(t));
        let mut clips: Vec<&Clip> = heard
            .flat_map(|t| &t.clips)
            .filter(|c| !c.mute && !self.voices.get(&c.id).is_some_and(|v| v.is(c, pool)))
            .collect();
        clips.sort_by_key(|c| (c.end() <= self.at, c.at));

        let mut behind: Vec<Behind> = clips.into_iter().map(|c| Behind::Clip(c.id)).collect();
        for row in &self.rows {
            let track = &project.tracks[row.track];
            let recipe = Recipe::new(&track.effects, pool);
            if !row.strip.is(&recipe, Key::track(track, pool).as_ref()) {
                behind.push(Behind::Track(track.id));
            }
        }
        let recipe = Recipe::new(&project.effects, pool);
        if !self.master.is(&recipe, Key::mix(project, pool).as_ref()) {
            behind.push(Behind::Mix);
        }
        behind
    }

    /// Whether some of what is heard is not as the project says yet:
    /// [`Mixer::work`] has more to do.
    pub fn catching_up(&self) -> bool {
        !self.behind().is_empty()
    }

    /// Work on what is behind, for as long as `more` says to; at least one
    /// piece. Whether all of it is done. Each part is heard as soon as it is
    /// finished, faded in like any edit.
    pub fn work(&mut self, mut more: impl FnMut() -> bool) -> Result<bool, String> {
        loop {
            let mut job = match self.doing.0.take() {
                Some(job) => job,
                None => match self.next_job()? {
                    Some(job) => Box::new(job),
                    None => return Ok(true),
                },
            };
            if job.step()? {
                let found = job.finish()?;
                let (project, pool) = (self.project.clone(), self.pool.clone());
                self.switch(&project, &pool, false, Some(found))?;
            } else {
                self.doing = Doing(Some(job));
            }
            if !more() {
                return Ok(!self.catching_up());
            }
        }
    }

    fn next_job(&self) -> Result<Option<Job>, String> {
        let (project, pool) = (&self.project, &self.pool);
        let job = match self.behind().first() {
            None => None,
            Some(Behind::Clip(id)) => Some(Job::clip(project.clip(*id)?, project.rate, pool)?),
            Some(Behind::Track(id)) => {
                let track = project.track(*id)?;
                Key::track(track, pool)
                    .map(|key| Job::track(key, track, &self.voices, project.rate, pool))
            }
            Some(Behind::Mix) => match Key::mix(project, pool) {
                Some(key) => Some(Job::mix(key, self.dry()?)),
                None => None,
            },
        };
        Ok(job)
    }
}

#[cfg(test)]
#[path = "work_tests.rs"]
mod tests;
