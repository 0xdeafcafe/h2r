//! The mixer: a [`Project`] played block by block, as it is edited. The
//! caller asks for blocks and hands them to its device; the same document
//! gives the same samples whatever their length.
//!
//! What a clip's effects make is worked out when the document changes and
//! kept until that clip does, as is a track or mix that has an effect which
//! must hear the whole signal first ([`crate::fx`]). The rest runs as it
//! plays. An effect that holds the sound back is fed that much earlier, so
//! nothing is late.
use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

use crate::envelope::{Envelope, gain_of};
use crate::fx::run::{Stream, run, tail};
use crate::fx::{Chain, Effect};
use crate::pool::{Audio, BUS, Pool};
use crate::project::{Clip, Project, Track};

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
    let samples = effects.iter().filter_map(|e| match e {
        Effect::NoiseRemoval { sample, .. } => pool.get(&sample.source),
        _ => None,
    });
    samples.cloned().collect()
}

/// Effects with the very samples they learn from: whether two would sound
/// the same.
#[derive(Clone)]
struct Recipe {
    effects: Vec<Effect>,
    learned: Vec<Audio>,
}

impl Recipe {
    fn new(chain: &Chain, pool: &Pool) -> Self {
        let effects: Vec<Effect> = chain.active().cloned().collect();
        let learned = learned(&effects, pool);
        Recipe { effects, learned }
    }

    fn same(&self, other: &Recipe) -> bool {
        self.effects == other.effects
            && self.learned.len() == other.learned.len()
            && self
                .learned
                .iter()
                .zip(&other.learned)
                .all(|(a, b)| a.same(b))
    }

    /// Where the effects that run as it plays start: after the last that
    /// needs the whole signal.
    fn live(&self) -> usize {
        self.effects
            .iter()
            .rposition(Effect::is_whole)
            .map_or(0, |i| i + 1)
    }
}

/// A clip's sound after its effects.
#[derive(Clone)]
struct Voiced {
    audio: Audio,
    from: u64,
    len: u64,
    recipe: Recipe,
    /// What the effects made, tail and all; the source itself with none.
    made: Option<Audio>,
}

impl Voiced {
    fn new(clip: &Clip, pool: &Pool, rate: u32) -> Result<Self, String> {
        let audio = pool
            .get(&clip.source)
            .ok_or_else(|| format!("{} is not loaded", clip.source))?
            .clone();
        let recipe = Recipe::new(&clip.effects, pool);
        let made = if recipe.effects.is_empty() {
            None
        } else {
            let dry = audio.stereo(clip.from as usize, clip.len as usize);
            let wet = run(&recipe.effects, dry, rate, pool)
                .map_err(|e| format!("clip {:?}: {e}", clip.name))?;
            Some(Audio::new(BUS, rate, wet)?)
        };
        Ok(Voiced {
            audio,
            from: clip.from,
            len: clip.len,
            recipe,
            made,
        })
    }

    /// Whether this is what `clip` sounds like still.
    fn is(&self, clip: &Clip, pool: &Pool) -> bool {
        (self.from, self.len) == (clip.from, clip.len)
            && pool.get(&clip.source).is_some_and(|a| a.same(&self.audio))
            && self.recipe.same(&Recipe::new(&clip.effects, pool))
    }

    /// Its length, tail and all.
    fn frames(&self) -> u64 {
        self.made.as_ref().map_or(self.len, |m| m.frames() as u64)
    }

    fn frame(&self, i: u64) -> [f32; 2] {
        match &self.made {
            Some(made) => made.frame(i as usize),
            None => self.audio.frame((self.from + i) as usize),
        }
    }
}

type Voices = BTreeMap<u64, Voiced>;

/// The end of the last sound of `track`, tails and all.
fn end_of(track: &Track, voices: &Voices) -> u64 {
    let ends = track.clips.iter().filter(|c| !c.mute);
    ends.filter_map(|c| voices.get(&c.id).map(|v| c.at + v.frames()))
        .max()
        .unwrap_or(0)
}

/// The clips of `track` from frame `from`, written to `out`.
fn lay(track: &Track, voices: &Voices, from: u64, out: &mut [f32], gains: &mut Vec<f64>) {
    out.fill(0.0);
    let to = from + (out.len() / BUS) as u64;
    for clip in track.clips.iter().filter(|c| !c.mute) {
        let Some(voice) = voices.get(&clip.id) else {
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
        for (i, (g, o)) in gains.iter().zip(part.as_chunks_mut::<BUS>().0).enumerate() {
            let frame = voice.frame(start + i as u64);
            for side in 0..BUS {
                o[side] += (f64::from(frame[side]) * g * pan[side]) as f32;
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
    made: Option<Audio>,
    stream: Stream,
    /// Frames the stream holds back.
    late: u64,
    /// The next frame it is fed.
    head: u64,
    /// Where its last tail ends.
    end: u64,
}

impl Strip {
    /// `end` is where the input ends; `input` is all of it, asked for only
    /// if an effect needs it.
    fn new(
        recipe: Recipe,
        end: u64,
        input: impl FnOnce(usize) -> Result<Vec<f32>, String>,
        rate: u32,
        pool: &Pool,
    ) -> Result<Self, String> {
        let live = recipe.live();
        let made = if live == 0 {
            None
        } else {
            let all = run(&recipe.effects[..live], input(end as usize)?, rate, pool)?;
            Some(Audio::new(BUS, rate, all)?)
        };
        let stream = Stream::new(&recipe.effects[live..], rate, pool)?;
        let mut strip = Strip {
            late: stream.latency() as u64,
            recipe,
            made,
            stream,
            head: 0,
            end: 0,
        };
        strip.end = strip.ends(end, rate);
        Ok(strip)
    }

    /// Where the last tail ends when the input ends at `end`.
    fn ends(&self, end: u64, rate: u32) -> u64 {
        let end = self.made.as_ref().map_or(end, |m| m.frames() as u64);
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
    fn rewind(&mut self, to: u64, rate: u32, pool: &Pool) -> Result<u64, String> {
        let effects = &self.recipe.effects[self.recipe.live()..];
        if effects.is_empty() {
            self.head = to;
            return Ok(0);
        }
        self.stream = Stream::new(effects, rate, pool)?;
        self.head = to.saturating_sub((WARM_S * f64::from(rate)) as u64) / GRID * GRID;
        Ok(to - self.head + self.late)
    }

    /// The next frames out, `input` filling them from the frame it is told.
    fn pull(&mut self, buf: &mut [f32], input: impl FnOnce(u64, &mut [f32])) {
        match &self.made {
            Some(made) => {
                for (i, frame) in buf.as_chunks_mut::<BUS>().0.iter_mut().enumerate() {
                    *frame = made.frame(self.head as usize + i);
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
    fn pull(&mut self, track: &Track, voices: &Voices, buf: &mut [f32], gains: &mut Vec<f64>) {
        self.strip
            .pull(buf, |from, buf| lay(track, voices, from, buf, gains));
    }

    fn seek(
        &mut self,
        to: u64,
        project: &Project,
        voices: &Voices,
        pool: &Pool,
        scratch: &mut Scratch,
    ) -> Result<(), String> {
        let mut left = self.strip.rewind(to, project.rate, pool)?;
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
    voices: &Voices,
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
}

impl Mixer {
    /// `project` at its start. This is where clip effects are worked out, so
    /// call it off the thread that draws or plays.
    pub fn new(project: &Project, pool: &Pool) -> Result<Self, String> {
        let mut mixer = Mixer {
            project: Project::new(project.rate),
            pool: Pool::new(),
            voices: Voices::new(),
            rows: Vec::new(),
            master: Strip::new(
                Recipe::new(&Chain::default(), pool),
                0,
                |_| Ok(Vec::new()),
                project.rate,
                pool,
            )?,
            at: 0,
            playing: false,
            leaving: Vec::new(),
            left: 0,
            scratch: Scratch::default(),
        };
        mixer.update(project, pool)?;
        Ok(mixer)
    }

    /// Play `project` from here on, from the place it has got to. Only what
    /// changed is worked out again, and what did not keeps ringing. The
    /// sound before the edit fades into the one after it, so nothing
    /// clicks, not even a tail the edit cuts short. A project that cannot be
    /// played leaves the one before playing.
    pub fn update(&mut self, project: &Project, pool: &Pool) -> Result<(), String> {
        project.check()?;
        pool.check(project)?;
        let rate = project.rate;
        if rate != self.project.rate {
            return Err("a playing project keeps its rate".into());
        }

        // Nothing of `self` changes until all of it has worked.
        let heard = |t: &&Track| project.audible(t);
        let mut fresh = Voices::new();
        for clip in project.tracks.iter().filter(heard).flat_map(|t| &t.clips) {
            let kept = self.voices.get(&clip.id).is_some_and(|v| v.is(clip, pool));
            if !clip.mute && !kept {
                fresh.insert(clip.id, Voiced::new(clip, pool, rate)?);
            }
        }
        let mut voices = Voices::new();
        for clip in project.tracks.iter().flat_map(|t| &t.clips) {
            let voice = match fresh.remove(&clip.id) {
                Some(voice) => Some(voice),
                // A copy shares the samples.
                None => self
                    .voices
                    .get(&clip.id)
                    .filter(|v| v.is(clip, pool))
                    .cloned(),
            };
            voices.extend(voice.map(|v| (clip.id, v)));
        }

        // Each track that is heard: its running strip, or a new one.
        let mut strips = Vec::new();
        for (track, t) in project
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| project.audible(t))
        {
            let recipe = Recipe::new(&t.effects, pool);
            let old = self.rows.iter().position(|row| {
                let was = &self.project.tracks[row.track];
                row.id == t.id
                    && row.strip.recipe.same(&recipe)
                    && (recipe.live() == 0 || (was.clips == t.clips && self.same_voices(was, pool)))
            });
            let end = end_of(t, &voices);
            let new = match old {
                Some(_) => None,
                None => {
                    let all = |frames: usize| -> Result<Vec<f32>, String> {
                        let mut buf = vec![0.0; frames * BUS];
                        lay(t, &voices, 0, &mut buf, &mut Vec::new());
                        Ok(buf)
                    };
                    let strip = Strip::new(recipe, end, all, rate, pool);
                    Some(strip.map_err(|e| format!("track {:?}: {e}", t.name))?)
                }
            };
            strips.push((t.id, track, old, new, end));
        }
        let end = |i: usize| {
            let (_, _, old, new, end) = &strips[i];
            match (new, old) {
                (Some(strip), _) => strip.end,
                (None, Some(row)) => self.rows[*row].strip.ends_from_here(*end, rate),
                (None, None) => 0,
            }
        };
        let mix_end = (0..strips.len()).map(end).max().unwrap_or(0);

        let recipe = Recipe::new(&project.effects, pool);
        let same_master = self.master.recipe.same(&recipe)
            && (recipe.live() == 0
                || (self.project.tracks == project.tracks && self.same_rows(project, pool)));
        let master = if same_master {
            None
        } else {
            let all = |frames: usize| -> Result<Vec<f32>, String> {
                let mut dry = project.clone();
                dry.effects = Chain::default();
                dry.gain_db = 0.0;
                dry.volume = Envelope::default();
                let mut buf = vec![0.0; frames * BUS];
                Mixer::new(&dry, pool)?.render(&mut buf);
                Ok(buf)
            };
            Some(
                Strip::new(recipe, mix_end, all, rate, pool)
                    .map_err(|e| format!("the mix: {e}"))?,
            )
        };

        // It all worked. A copy plays on as it was for the length of the fade.
        if self.playing {
            let frames = (OVER_S * f64::from(rate)).ceil() as usize;
            let mut leaving = vec![0.0; frames * BUS];
            self.clone().render(&mut leaving);
            self.leaving = leaving;
            self.left = 0;
        }
        self.project = project.clone();
        self.pool = pool.clone();
        self.voices = voices;
        let mut before: Vec<Option<Row>> = std::mem::take(&mut self.rows)
            .into_iter()
            .map(Some)
            .collect();
        let mut started = Vec::new();
        for (id, track, old, new, end) in strips {
            let kept = old.and_then(|i| before[i].take()).map(|row| row.strip);
            started.push(new.is_some());
            let kept = kept.map(|mut strip| {
                strip.end = strip.ends_from_here(end, rate);
                strip
            });
            if let Some(strip) = new.or(kept) {
                self.rows.push(Row { id, track, strip });
            }
        }
        if let Some(master) = master {
            self.master = master;
            return self.go(self.at);
        }
        self.master.end = self.master.ends_from_here(mix_end, rate);
        // A new track joins where the others have got to.
        let to = self.master.head;
        for (row, new) in self.rows.iter_mut().zip(started) {
            if new {
                row.seek(
                    to,
                    &self.project,
                    &self.voices,
                    &self.pool,
                    &mut self.scratch,
                )?;
            }
        }
        Ok(())
    }

    /// Whether every clip of `track` still sounds as it did, with `pool`.
    fn same_voices(&self, track: &Track, pool: &Pool) -> bool {
        let mut clips = track.clips.iter().filter(|c| !c.mute);
        clips.all(|c| self.voices.get(&c.id).is_some_and(|v| v.is(c, pool)))
    }

    /// Whether every track of `project` that is heard still sounds as it did.
    fn same_rows(&self, project: &Project, pool: &Pool) -> bool {
        let mut heard = project.tracks.iter().filter(|t| project.audible(t));
        heard.all(|t| {
            let recipe = Recipe::new(&t.effects, pool);
            let kept = |r: &Row| r.id == t.id && r.strip.recipe.same(&recipe);
            self.same_voices(t, pool) && self.rows.iter().any(kept)
        })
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
    /// `None` when it has none on, or is not heard.
    pub fn clip_sound(&self, clip: u64) -> Option<&Audio> {
        self.voices.get(&clip)?.made.as_ref()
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
        let mut left = self.master.rewind(at, rate, &self.pool)?;
        for row in &mut self.rows {
            row.seek(
                self.master.head,
                &self.project,
                &self.voices,
                &self.pool,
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
