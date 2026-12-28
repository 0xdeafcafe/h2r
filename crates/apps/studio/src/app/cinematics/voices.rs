//! What is heard while Studio itself plays a package cinematic
//! (docs/apps/studio/cinematics.md, "Playing here"): its lines and the
//! sounds of the map on its tracks, each where the timeline has it, with its
//! trim, speed, fades and volume. The first permutation of each is played.
//!
//! The playhead then goes by what is heard, so the mouths move with the
//! voices. With nothing to hear it goes by the clock, as it does once
//! something else plays.

use std::collections::HashMap;
use std::sync::Arc;

use ::timeline::host_clock::Instant;
use ::workspace::cinematic::Player;
use ::workspace::cinematic::play::Audible;
use hs::cinematic::TICKS_PER_SECOND;
use map::TagId;

use super::timeline;
use crate::app::App;
use crate::app::art_reads::is_reading;
use crate::app::audition::Clip;
use crate::app::audition::stream::Source;

/// Frames a second, at its own speed.
const RATE: u32 = 48_000;
/// Frames for a tick of the timeline.
const TICK: u64 = (RATE / TICKS_PER_SECOND) as u64;

/// What is to be heard, and how it plays. Another one starts it over.
#[derive(Clone, PartialEq)]
struct Plan {
    parts: Vec<Audible>,
    /// The ticks it keeps to.
    from: u32,
    to: u32,
    looping: bool,
    speed: f32,
}

impl Plan {
    /// The parts that sound in the ticks it keeps to.
    fn heard(&self) -> impl Iterator<Item = &Audible> {
        let (from, to) = (f64::from(self.from), f64::from(self.to));
        self.parts.iter().filter(move |p| p.to > from && p.from < to)
    }
}

#[derive(Default)]
pub(crate) struct Voices {
    /// The map the sounds are of.
    of: Option<(String, u64)>,
    /// By path. Why not, for one that can't be heard.
    sounds: HashMap<String, Result<Arc<Clip>, String>>,
    plan: Option<Plan>,
    /// While its sound is what plays.
    turn: Option<u64>,
}

/// The sounds of a plan as they play. Its places are frames of the
/// timeline: a faster one has more of them a second.
struct Cue {
    parts: Vec<(Audible, Arc<Clip>)>,
    /// The next frame.
    at: u64,
    end: u64,
    /// Where it goes on from at the end.
    back: Option<u64>,
    rate: u32,
}

impl Cue {
    fn new(plan: &Plan, parts: Vec<(Audible, Arc<Clip>)>, at: u32) -> Self {
        let frame = |tick: u32| u64::from(tick) * TICK;
        Self {
            parts,
            at: frame(at),
            end: frame(plan.to),
            back: plan.looping.then(|| frame(plan.from)).filter(|_| plan.from < plan.to),
            rate: ((RATE as f32 * plan.speed) as u32).max(1),
        }
    }
}

impl Source for Cue {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn at(&self) -> u64 {
        if self.at < self.end { self.at } else { self.back.unwrap_or(self.at) }
    }

    fn pull(&mut self, out: &mut [f32]) -> usize {
        self.at = self.at();
        let frames = (out.len() / 2).min(self.end.saturating_sub(self.at) as usize);
        let out = &mut out[..frames * 2];
        out.fill(0.0);
        for (part, clip) in &self.parts {
            lay(part, clip, self.at, out);
        }
        self.at += frames as u64;
        frames
    }
}

/// Adds what is heard of `part` from frame `at` to `out`.
fn lay(part: &Audible, clip: &Clip, at: u64, out: &mut [f32]) {
    let ticks = |frame: u64| frame as f64 / TICK as f64;
    if ticks(at) >= part.to || ticks(at + (out.len() / 2) as u64) <= part.from {
        return;
    }
    let sides = usize::from(clip.channels.max(1));
    let a_tick = f64::from(clip.rate) / f64::from(TICKS_PER_SECOND);
    let sample = |frame: usize, side: usize| clip.pcm.get(frame * sides + side.min(sides - 1)).map_or(0.0, |s| f32::from(*s) / 32768.0);
    for (i, frame) in out.chunks_exact_mut(2).enumerate() {
        let t = ticks(at + i as u64);
        let place = (part.begins + (t - part.from) * part.speed) * a_tick;
        if t < part.from || t >= part.to || place < 0.0 {
            continue;
        }
        let (n, past, gain) = (place as usize, place.fract() as f32, part.gain_at(t));
        for (side, out) in frame.iter_mut().enumerate() {
            let (a, b) = (sample(n, side), sample(n + 1, side));
            *out += (a + (b - a) * past) * gain;
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The first permutation of the `snd!` `path`, decoded once a map. What
    /// is still read from the disc is not kept.
    pub(super) fn cinematic_sound(&mut self, path: &str) -> Result<Arc<Clip>, String> {
        self.sync_tags();
        let of = (self.sound_key(TagId::NULL).0, self.session.world_rev());
        let voices = &mut self.cinematics.voices;
        if voices.of.as_ref() != Some(&of) {
            voices.of = Some(of);
            voices.sounds.clear();
        }
        if let Some(had) = voices.sounds.get(path) {
            return had.clone();
        }
        let clip = match crate::app::audition::sound_named(self.shown_tags(), path) {
            Some(id) => self.sound_clip(id, 0, 0).map_err(|e| e.to_string()),
            None => Err("the level hasn't got it".into()),
        };
        if clip.as_ref().is_err_and(|why| is_reading(why)) {
            return clip;
        }
        self.cinematics.voices.sounds.insert(path.to_owned(), clip.clone());
        clip
    }

    /// What there is to hear of the shown cinematic. Nothing of one of the
    /// level's own, nor while the game itself shows it.
    fn cinematic_plan(&self) -> Option<Plan> {
        let tool = &self.cinematics;
        if tool.game_shows() {
            return None;
        }
        let doc = tool.authored.docs.get(tool.shown_authored()?)?;
        let parts = Player::new(doc).ok()?.audible();
        let (from, to) = timeline::bounds(tool.view.range, tool.length().max(1));
        let looping = tool.loop_play || tool.row()?.kind == "continuous";
        Some(Plan { parts, from, to, looping, speed: tool.view.speed }).filter(|p| !p.parts.is_empty())
    }

    /// Where the sound of a cinematic that plays here has got to, ticks.
    /// Starts it, over again when what is to be heard has changed. None
    /// with nothing to hear: then the clock says.
    pub(super) fn cinematic_heard_at(&mut self, now: Instant) -> Option<f64> {
        let plan = self.cinematic_plan();
        if plan != self.cinematics.voices.plan {
            self.cinematic_hush();
            if let Some(plan) = plan
                && self.cinematic_sounds_here(&plan)
            {
                self.cinematics.voices.turn = self.cinematic_speak(&plan);
                self.cinematics.voices.plan = Some(plan);
            }
            // The clock goes on from here, should it come to that.
            self.cinematics.preview = Some((now, self.cinematics.playhead));
        }
        let turn = self.cinematics.voices.turn?;
        let at = self.audition.heard(turn);
        if at.is_none() {
            self.cinematics.voices.turn = None;
            self.cinematics.preview = Some((now, self.cinematics.playhead));
        }
        Some(at? as f64 / TICK as f64)
    }

    /// Whether none of what `plan` plays is still read from the disc. Its
    /// play holds until then: the clock starts over each time it is asked.
    fn cinematic_sounds_here(&mut self, plan: &Plan) -> bool {
        let sounds: Vec<&str> = plan.heard().map(|p| p.sound.as_str()).collect();
        // Every one is asked for, so that they come together.
        let lacking = sounds.into_iter().filter(|path| self.cinematic_sound(path).is_err_and(|why| is_reading(&why))).count();
        lacking == 0
    }

    /// Plays `plan` from the playhead. What can't be heard is said once.
    fn cinematic_speak(&mut self, plan: &Plan) -> Option<u64> {
        let mut why = None;
        let mut parts = Vec::new();
        for part in plan.heard() {
            match self.cinematic_sound(&part.sound) {
                Ok(clip) => parts.push((part.clone(), clip)),
                Err(e) => why = why.or(Some(format!("{} isn't heard: {e}", part.sound))),
            }
        }
        let turn = if parts.is_empty() {
            None
        } else {
            let cue = Cue::new(plan, parts, self.cinematics.playhead);
            self.sound_stream(Box::new(cue)).map_err(|e| why = Some(format!("The voices aren't heard: {e}"))).ok()
        };
        if let Some(why) = why {
            self.cinematic_note_once(&why);
        }
        turn
    }

    /// Stops what [`Self::cinematic_heard_at`] plays, but nothing else.
    pub(crate) fn cinematic_hush(&mut self) {
        let voices = &mut self.cinematics.voices;
        voices.plan = None;
        if let Some(turn) = voices.turn.take()
            && self.audition.heard(turn).is_some()
        {
            self.sound_stop();
        }
    }
}

#[cfg(test)]
#[path = "voices_tests.rs"]
mod tests;
