//! The mixer: a [`Project`] played block by block, as it is edited. The
//! caller asks for blocks and hands them to its device; the same document
//! gives the same samples whatever their length.
//!
//! What a clip's effects make is worked out when they change and kept until
//! they do again, as is a track or mix that has an effect which must hear the
//! whole signal first ([`crate::fx`]). Until it has been, the last version is
//! heard ([`Mixer::work`]). The rest runs as it plays. An effect that holds
//! the sound back is fed that much earlier, so nothing is late.
mod compare;
pub use compare::{Compared, Comparison};
mod voice;
mod work;

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

use crate::envelope::{Envelope, gain_of};
use crate::fx::run::{Stream, playable, tail};
use crate::fx::{Chain, Effect};
use crate::pool::{Audio, BUS, Pool};
use crate::project::{Clip, Project, Track};
use voice::{Recipe, Voiced, Voices};
pub use work::Behind;
use work::{Doing, Found, Job, Key, Made};

/// Frames mixed at once.
const BLOCK: usize = 512;
/// What was playing fades out over this long when the project is edited, as
/// what it is now fades in (s).
const OVER_S: f64 = 0.02;
/// How far before a new place the running effects start, so that filters
/// have settled and what was ringing there rings (s).
const WARM_S: f64 = 0.5;
/// They start on a multiple of this, so noise removal, which works a hop at
/// a time, cuts its hops where it does played from the start. Every hop
/// divides it.
const GRID: u64 = 4096;

/// The factors of left and right at `pan`: the far side turned down and the
/// near one left alone, so a sound in the middle is as it was.
fn sides(pan: f64) -> [f64; 2] {
    let down = ((1.0 - pan.abs()) * FRAC_PI_2).sin();
    if pan > 0.0 { [down, 1.0] } else { [1.0, down] }
}

/// The sources `effects` learn from, in order.
fn learned(effects: &[Effect], pool: &Pool) -> Vec<Audio> {
    effects
        .iter()
        .flat_map(Effect::noise_ranges)
        .filter_map(|sample| pool.get(&sample.source).cloned())
        .collect()
}

/// The end of the last sound of `track`, tails and all.
fn end_of(track: &Track, voices: &Voices) -> u64 {
    let ends = track.clips.iter().filter(|c| !c.mute);
    ends.filter_map(|c| voices.get(&c.id).map(|v| c.at + v.frames()))
        .max()
        .unwrap_or(0)
}

/// The clips of `track` from frame `from`, written to `out`.
fn lay(track: &Track, voices: &mut Voices, from: u64, out: &mut [f32], gains: &mut Vec<f64>) {
    out.fill(0.0);
    let to = from + (out.len() / BUS) as u64;
    let mut heard = [0.0; BLOCK * BUS];
    for clip in track.clips.iter().filter(|c| !c.mute) {
        let Some(voice) = voices.get_mut(&clip.id) else {
            continue;
        };
        let (a, b) = (clip.at.max(from), (clip.at + voice.frames()).min(to));
        if a >= b {
            continue;
        }
        let start = a - clip.at;
        gains.resize((b - a) as usize, 0.0);
        clip.gains(start, gains);
        let pan = sides(clip.pan);
        let part = &mut out[(a - from) as usize * BUS..];
        let frames = part.as_chunks_mut::<BUS>().0;
        for (index, (frames, chunk)) in frames[..gains.len()]
            .chunks_mut(BLOCK)
            .zip(gains.chunks(BLOCK))
            .enumerate()
        {
            let block = &mut heard[..frames.len() * BUS];
            voice.pull(start + (index * BLOCK) as u64, block);
            for ((g, out), frame) in chunk.iter().zip(frames).zip(block.as_chunks::<BUS>().0) {
                for side in 0..BUS {
                    out[side] += (f64::from(frame[side]) * g * pan[side]) as f32;
                }
            }
        }
    }
}

/// Multiply `gains.len()` frames of `buf` by a fader, its volume line and
/// its pan.
fn fade(buf: &mut [f32], from: u64, gain_db: f64, line: &Envelope, pan: f64, gains: &mut Vec<f64>) {
    gains.clear();
    gains.resize(buf.len() / BUS, gain_of(gain_db));
    line.apply(from, gains);
    let pan = sides(pan);
    for (g, frame) in gains.iter().zip(buf.as_chunks_mut::<BUS>().0) {
        for side in 0..BUS {
            frame[side] = (f64::from(frame[side]) * g * pan[side]) as f32;
        }
    }
}

/// The effects of a track or of the mix, running.
#[derive(Clone)]
struct Strip {
    recipe: Recipe,
    /// The input through the effects up to the last that needs all of it.
    made: Option<Made>,
    stream: Stream,
    /// What the stream learns from: it may play on after the project has let
    /// go of that.
    pool: Pool,
    /// Frames the stream holds back.
    late: u64,
    /// The next frame it is fed.
    head: u64,
    /// Where its last tail ends.
    end: u64,
}

impl Strip {
    /// `made` is there if an effect needs the whole signal.
    fn new(recipe: Recipe, made: Option<Made>, rate: u32, pool: &Pool) -> Result<Self, String> {
        let stream = Stream::new(&recipe.effects[recipe.live()..], rate, pool)?;
        Ok(Strip {
            late: stream.latency() as u64,
            recipe,
            made,
            stream,
            pool: pool.clone(),
            head: 0,
            end: 0,
        })
    }

    /// Whether this is what `recipe` makes of the input `key` names.
    fn is(&self, recipe: &Recipe, key: Option<&Key>) -> bool {
        self.recipe.same(recipe)
            && key.is_none_or(|key| self.made.as_ref().is_some_and(|m| m.key.same(key)))
    }

    /// Where the last tail ends when the input ends at `end`.
    fn ends(&self, end: u64, rate: u32) -> u64 {
        let end = self.made.as_ref().map_or(end, |m| m.audio.frames() as u64);
        let ring = tail(&self.recipe.effects[self.recipe.live()..], rate) as u64;
        if end == 0 { 0 } else { end + ring }
    }

    /// As [`Strip::ends`] for a strip that plays on through an edit: what it
    /// has been fed rings out, even when the edit took it away.
    fn ends_from_here(&self, end: u64, rate: u32) -> u64 {
        let at = self.head.saturating_sub(self.late);
        let ring = tail(&self.recipe.effects[self.recipe.live()..], rate) as u64;
        let rung = if at == 0 { 0 } else { self.end.min(at + ring) };
        self.ends(end, rate).max(rung)
    }

    /// Start afresh a little before `to`; how many frames to pull and drop
    /// before the one at `to` comes out.
    fn rewind(&mut self, to: u64, rate: u32) -> Result<u64, String> {
        let effects = &self.recipe.effects[self.recipe.live()..];
        if effects.is_empty() {
            self.head = to;
            return Ok(0);
        }
        self.stream = Stream::new(effects, rate, &self.pool)?;
        self.head = to.saturating_sub((WARM_S * f64::from(rate)) as u64) / GRID * GRID;
        self.stream.position(self.head);
        Ok(to - self.head + self.late)
    }

    /// The next frames out, `input` filling them from the frame it is told.
    fn pull(&mut self, buf: &mut [f32], input: impl FnOnce(u64, &mut [f32])) {
        match &self.made {
            Some(made) => {
                for (i, frame) in buf.as_chunks_mut::<BUS>().0.iter_mut().enumerate() {
                    *frame = made.audio.frame(self.head as usize + i);
                }
            }
            None => input(self.head, buf),
        }
        self.stream.process(buf);
        // An echo never quite dies. It stops where its tail is said to end,
        // as it does on a clip.
        let heard = (self.end + self.late).saturating_sub(self.head) as usize;
        let from = heard.saturating_mul(BUS).min(buf.len());
        buf[from..].fill(0.0);
        self.head += (buf.len() / BUS) as u64;
    }
}

/// A track that is heard.
#[derive(Clone)]
struct Row {
    id: u64,
    /// Its place in the project.
    track: usize,
    strip: Strip,
}

/// Room to work in, kept from block to block.
#[derive(Clone, Default)]
struct Scratch {
    lane: Vec<f32>,
    gains: Vec<f64>,
}

impl Row {
    /// The next frames out, before the track's fader.
    fn pull(&mut self, track: &Track, voices: &mut Voices, buf: &mut [f32], gains: &mut Vec<f64>) {
        self.strip
            .pull(buf, |from, buf| lay(track, voices, from, buf, gains));
    }

    fn seek(
        &mut self,
        to: u64,
        project: &Project,
        voices: &mut Voices,
        scratch: &mut Scratch,
    ) -> Result<(), String> {
        let mut left = self.strip.rewind(to, project.rate)?;
        while left > 0 {
            let n = left.min(BLOCK as u64);
            scratch.lane.resize(n as usize * BUS, 0.0);
            self.pull(
                &project.tracks[self.track],
                voices,
                &mut scratch.lane,
                &mut scratch.gains,
            );
            left -= n;
        }
        Ok(())
    }
}

/// The next frames of every row through its fader, added up in `out`.
fn sum(
    rows: &mut [Row],
    project: &Project,
    voices: &mut Voices,
    scratch: &mut Scratch,
    out: &mut [f32],
) {
    out.fill(0.0);
    let Scratch { lane, gains } = scratch;
    lane.resize(out.len(), 0.0);
    for row in rows {
        let track = &project.tracks[row.track];
        let at = row.strip.head - row.strip.late;
        row.pull(track, voices, lane, gains);
        fade(lane, at, track.gain_db, &track.volume, track.pan, gains);
        out.iter_mut().zip(lane.iter()).for_each(|(o, s)| *o += s);
    }
}

/// A project being played. A clone plays on by itself from the same place.
#[derive(Clone)]
pub struct Mixer {
    project: Project,
    pool: Pool,
    voices: Voices,
    rows: Vec<Row>,
    master: Strip,
    /// The next frame out.
    at: u64,
    /// Whether a frame has been given since it was made or sent somewhere:
    /// there is a sound to go on from.
    playing: bool,
    /// What would have come next before the last edit, still to be faded
    /// out, and how many frames of it have been.
    leaving: Vec<f32>,
    left: usize,
    scratch: Scratch,
    /// The work [`Mixer::work`] is in the middle of.
    doing: Doing,
}

/// A project to play in place of the last.
struct Change<'a> {
    project: &'a Project,
    pool: &'a Pool,
    /// Work it all out before it is heard. If not, what is not worked out is
    /// heard as it was.
    now: bool,
    /// What has been worked out since the last.
    found: Option<Made>,
}

impl Change<'_> {
    /// The voice of `clip`, `was` being those before; `None` for one that is
    /// not `heard` and has none.
    fn voice(&self, clip: &Clip, heard: bool, was: &Voices) -> Result<Option<Voiced>, String> {
        let (pool, rate) = (self.pool, self.project.rate);
        let right = |v: &&Voiced| v.is(clip, pool);
        let kept = was.get(&clip.id).filter(right);
        // A copy shares the samples.
        if let Some(kept) = kept.or_else(|| was.values().find(right)) {
            return Ok(Some(kept.clone().whole()));
        }
        if !heard {
            return Ok(None);
        }
        let recipe = Recipe::new(&clip.effects, pool);
        if recipe.live() == 0 {
            return Voiced::plain(clip, pool)?
                .running(recipe, rate, pool)
                .map(Some);
        }
        let can_keep = |v: &&Voiced| v.keeps_prefix(clip, &recipe, pool);
        if let Some(known) = was
            .get(&clip.id)
            .filter(can_keep)
            .or_else(|| was.values().find(can_keep))
        {
            return known.clone().running(recipe, rate, pool).map(Some);
        }
        if !self.now {
            return Voiced::stand_in(clip, pool, was).map(Some);
        }
        match Job::clip(clip, rate, pool)?.run()? {
            Found::Voice(_, voice) => Ok(Some(voice)),
            Found::Made(_) => Ok(None),
        }
    }

    /// What `recipe` runs on as over the input `key` names, `old` being what
    /// did before; and whether it is a new one.
    fn strip(
        &self,
        old: Option<Strip>,
        recipe: Recipe,
        key: Option<Key>,
        job: impl FnOnce(Key) -> Result<Job, String>,
    ) -> Result<(Strip, bool), String> {
        let (pool, rate) = (self.pool, self.project.rate);
        if let Some(old) = &old
            && old.is(&recipe, key.as_ref())
        {
            return Ok((old.clone(), false));
        }
        let mut made = None;
        if let Some(key) = key {
            let had = old.as_ref().and_then(|s| s.made.as_ref());
            let mut had = had.into_iter().chain(&self.found);
            made = had.find(|m| m.key.same(&key)).cloned();
            if made.is_some() {
                // The input and the effects up to there are as they were.
            } else if !self.now {
                return match old {
                    Some(old) => Ok((old, false)),
                    None => Ok((Strip::new(Recipe::default(), None, rate, pool)?, true)),
                };
            } else if let Found::Made(found) = job(key)?.run()? {
                made = Some(found);
            }
        }
        Ok((Strip::new(recipe, made, rate, pool)?, true))
    }
}

impl Mixer {
    /// `project` at its start, all of it worked out: its clips' effects, and
    /// those that need the whole signal. A long sound takes a while, so an
    /// editor uses [`Mixer::begin`].
    pub fn new(project: &Project, pool: &Pool) -> Result<Self, String> {
        let mut mixer = Self::empty(project.rate)?;
        mixer.update(project, pool)?;
        Ok(mixer)
    }

    /// `project` at its start, to be played at once: a clip with effects is
    /// heard plain until [`Mixer::work`] has worked them out.
    pub fn begin(project: &Project, pool: &Pool) -> Result<Self, String> {
        let mut mixer = Self::empty(project.rate)?;
        mixer.change(project, pool)?;
        Ok(mixer)
    }

    fn empty(rate: u32) -> Result<Self, String> {
        let pool = Pool::new();
        Ok(Mixer {
            project: Project::new(rate),
            master: Strip::new(Recipe::default(), None, rate, &pool)?,
            pool,
            voices: Voices::new(),
            rows: Vec::new(),
            at: 0,
            playing: false,
            leaving: Vec::new(),
            left: 0,
            scratch: Scratch::default(),
            doing: Doing::default(),
        })
    }

    /// Play `project` from here on, from the place it has got to. Only what
    /// changed is worked out again, before this returns, and what did not
    /// keeps ringing. The sound before the edit fades into the one after it,
    /// so nothing clicks, not even a tail the edit cuts short. A project that
    /// cannot be played leaves the one before playing.
    pub fn update(&mut self, project: &Project, pool: &Pool) -> Result<(), String> {
        self.check(project, pool)?;
        self.switch(project, pool, true, None)
    }

    /// As [`Mixer::update`], without the wait. A clip whose effects have to
    /// be worked out is heard as it last was, or plain the first time, and so
    /// is a track or mix with an effect that must hear all of it.
    /// [`Mixer::work`] brings them up to date.
    pub fn change(&mut self, project: &Project, pool: &Pool) -> Result<(), String> {
        self.check(project, pool)?;
        self.switch(project, pool, false, None)
    }

    /// Whether `project` can be played, so that no later work can fail.
    fn check(&self, project: &Project, pool: &Pool) -> Result<(), String> {
        project.check()?;
        pool.check(project)?;
        if project.rate != self.project.rate {
            return Err("a playing project keeps its rate".into());
        }
        let can = |chain: &Chain| playable(chain.active(), project.rate);
        for track in project.tracks.iter().filter(|t| project.audible(t)) {
            for clip in track.clips.iter().filter(|c| !c.mute) {
                can(&clip.effects).map_err(|e| format!("clip {:?}: {e}", clip.name))?;
            }
            can(&track.effects).map_err(|e| format!("track {:?}: {e}", track.name))?;
        }
        can(&project.effects).map_err(|e| format!("the mix: {e}"))
    }

    /// Nothing changes unless all of it works.
    fn switch(
        &mut self,
        project: &Project,
        pool: &Pool,
        now: bool,
        found: Option<Found>,
    ) -> Result<(), String> {
        let mut next = self.clone();
        let found = match found {
            Some(Found::Voice(id, voice)) => {
                next.voices.insert(id, voice);
                None
            }
            Some(Found::Made(made)) => Some(made),
            None => None,
        };
        next.take_on(&Change {
            project,
            pool,
            now,
            found,
        })?;
        // What was playing plays on for the length of the fade.
        if self.playing {
            let frames = (OVER_S * f64::from(project.rate)).ceil() as usize;
            next.leaving = vec![0.0; frames * BUS];
            next.left = 0;
            self.render(&mut next.leaving);
        }
        let doing = std::mem::take(&mut self.doing);
        next.doing = doing.kept_for(&next);
        *self = next;
        Ok(())
    }

    fn take_on(&mut self, change: &Change) -> Result<(), String> {
        let Change { project, pool, .. } = *change;
        let rate = project.rate;
        self.project = project.clone();
        self.pool = pool.clone();
        let was = std::mem::take(&mut self.voices);
        for track in &project.tracks {
            let heard = project.audible(track);
            for clip in &track.clips {
                let voice = change.voice(clip, heard && !clip.mute, &was)?;
                self.voices.extend(voice.map(|v| (clip.id, v)));
            }
        }

        // Each track that is heard: its running strip, or a new one.
        let before = std::mem::take(&mut self.rows).into_iter();
        let mut before: BTreeMap<u64, Strip> = before.map(|row| (row.id, row.strip)).collect();
        let mut started = Vec::new();
        for (track, t) in project.tracks.iter().enumerate() {
            if !project.audible(t) {
                continue;
            }
            let job = |key: Key| -> Result<Job, String> {
                Ok(Job::track(key, t, &self.voices, rate, pool))
            };
            let recipe = Recipe::new(&t.effects, pool);
            let (mut strip, new) =
                change.strip(before.remove(&t.id), recipe, Key::track(t, pool), job)?;
            let end = end_of(t, &self.voices);
            strip.end = if new {
                strip.ends(end, rate)
            } else {
                strip.ends_from_here(end, rate)
            };
            started.push(new);
            self.rows.push(Row {
                id: t.id,
                track,
                strip,
            });
        }

        let recipe = Recipe::new(&project.effects, pool);
        let old = Some(self.master.clone());
        let job = |key: Key| -> Result<Job, String> { Ok(Job::mix(key, self.dry()?)) };
        let (strip, new) = change.strip(old, recipe, Key::mix(project, pool), job)?;
        self.master = strip;
        if new || !self.playing {
            // Nothing is ringing that has been heard, so all starts afresh.
            return self.go(self.at);
        }
        let end = self.rows.iter().map(|r| r.strip.end).max().unwrap_or(0);
        self.master.end = self.master.ends_from_here(end, rate);
        // A new track joins where the others have got to.
        let to = self.master.head;
        for (row, new) in self.rows.iter_mut().zip(started) {
            if new {
                row.seek(to, &self.project, &mut self.voices, &mut self.scratch)?;
            }
        }
        Ok(())
    }

    /// A copy at its start that plays the tracks alone, without what the
    /// whole mix goes through.
    fn dry(&self) -> Result<Mixer, String> {
        let mut dry = self.clone();
        dry.project.effects = Chain::default();
        dry.project.gain_db = 0.0;
        dry.project.volume = Envelope::default();
        dry.master = Strip::new(Recipe::default(), None, self.project.rate, &self.pool)?;
        dry.seek(0)?;
        Ok(dry)
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    /// The next frame [`Mixer::render`] gives.
    pub fn position(&self) -> u64 {
        self.at
    }

    /// Frames until the last tail has died away.
    pub fn frames(&self) -> u64 {
        self.master.end
    }

    /// What a clip sounds like after its effects, tail and all, to be drawn;
    /// `None` when it has none on, or is not heard. While they are worked out
    /// it is the last version, or `None` if that is not over the same range.
    pub fn clip_sound(&self, clip: u64) -> Option<&Audio> {
        self.voices.get(&clip)?.sound()
    }

    /// A bounded sample window before the clip fader, using the same voice
    /// as playback. It leaves the playback position and state untouched.
    pub fn clip_samples(&self, clip: u64, from: u64, frames: usize) -> Option<Vec<f32>> {
        let mut voice = self.voices.get(&clip)?.clone();
        if frames > self.project.rate as usize * 2 + 2
            || from.checked_add(frames as u64)? > voice.frames()
        {
            return None;
        }
        let mut samples = vec![0.0; frames * BUS];
        voice.pull(from, &mut samples);
        Some(samples)
    }

    /// Go to frame `at`. The effects run up to it from a little before.
    pub fn seek(&mut self, at: u64) -> Result<(), String> {
        self.go(at)?;
        self.playing = false;
        self.leaving.clear();
        Ok(())
    }

    fn go(&mut self, at: u64) -> Result<(), String> {
        let rate = self.project.rate;
        // What was ringing is left behind.
        let mut end = 0;
        for row in &mut self.rows {
            let track = &self.project.tracks[row.track];
            row.strip.end = row.strip.ends(end_of(track, &self.voices), rate);
            end = end.max(row.strip.end);
        }
        self.master.end = self.master.ends(end, rate);
        let mut left = self.master.rewind(at, rate)?;
        for row in &mut self.rows {
            row.seek(
                self.master.head,
                &self.project,
                &mut self.voices,
                &mut self.scratch,
            )?;
        }
        let mut dropped = vec![0.0; BLOCK * BUS];
        while left > 0 {
            let n = left.min(BLOCK as u64);
            self.pull(&mut dropped[..n as usize * BUS]);
            left -= n;
        }
        self.at = at;
        Ok(())
    }

    /// The next frames of the mix, before its fader.
    fn pull(&mut self, buf: &mut [f32]) {
        let Mixer {
            project,
            voices,
            rows,
            master,
            scratch,
            ..
        } = self;
        if master.made.is_some() {
            master.pull(buf, |_, _| {});
        } else {
            master.pull(buf, |_, buf| sum(rows, project, voices, scratch, buf));
        }
    }

    /// Fade what was playing before the last edit into `block`.
    fn cross(&mut self, block: &mut [f32]) {
        if self.leaving.is_empty() {
            return;
        }
        let (old, _) = self.leaving.as_chunks::<BUS>();
        let old = old.get(self.left..).unwrap_or_default();
        let frames = (self.leaving.len() / BUS) as f64;
        for (i, (frame, was)) in block
            .as_chunks_mut::<BUS>()
            .0
            .iter_mut()
            .zip(old)
            .enumerate()
        {
            let t = ((self.left + i) as f64 + 0.5) / frames;
            for side in 0..BUS {
                let (new, was) = (f64::from(frame[side]), f64::from(was[side]));
                frame[side] = (was + (new - was) * t) as f32;
            }
        }
        self.left += block.len() / BUS;
        if self.left >= self.leaving.len() / BUS {
            self.leaving.clear();
        }
    }

    /// The next frames, interleaved left and right; silence once it has
    /// ended. A part frame at the end of `out` is left silent.
    pub fn render(&mut self, out: &mut [f32]) {
        for block in out.chunks_mut(BLOCK * BUS) {
            let whole = block.len() / BUS * BUS;
            let (block, rest) = block.split_at_mut(whole);
            rest.fill(0.0);
            self.pull(block);
            let (gain_db, volume) = (self.project.gain_db, &self.project.volume);
            fade(
                block,
                self.at,
                gain_db,
                volume,
                0.0,
                &mut self.scratch.gains,
            );
            self.cross(block);
            self.at += (whole / BUS) as u64;
            self.playing |= whole > 0;
        }
    }
}

#[cfg(test)]
#[path = "mix_tests.rs"]
mod tests;
