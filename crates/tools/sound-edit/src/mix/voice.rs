//! What each clip sounds like after its effects, and what is heard in its
//! place until that has been worked out.
use std::collections::BTreeMap;
use std::sync::Arc;

use super::{BLOCK, GRID, WARM_S, learned};
use crate::fx::run::{Stream, tail};
use crate::fx::{Chain, Effect};
use crate::pool::{Audio, Pool};
use crate::project::Clip;

/// Effects with the very samples they learn from: whether two would sound
/// the same.
#[derive(Clone, Default)]
pub(super) struct Recipe {
    pub effects: Vec<Effect>,
    learned: Vec<Audio>,
}

impl Recipe {
    pub fn new(chain: &Chain, pool: &Pool) -> Self {
        Self::of(chain.active().cloned().collect(), pool)
    }

    pub fn of(effects: Vec<Effect>, pool: &Pool) -> Self {
        let learned = learned(&effects, pool);
        Recipe { effects, learned }
    }

    pub fn same(&self, other: &Recipe) -> bool {
        self.effects == other.effects && same_audio(&self.learned, &other.learned)
    }

    pub fn same_prefix(&self, other: &Recipe) -> bool {
        let own = &self.effects[..self.live()];
        let theirs = &other.effects[..other.live()];
        if own != theirs {
            return false;
        }
        let count = own.iter().flat_map(Effect::noise_ranges).count();
        same_audio(
            &self.learned[..count.min(self.learned.len())],
            &other.learned[..count.min(other.learned.len())],
        )
    }

    /// Where the effects that run as it plays start: after the last that
    /// needs the whole signal.
    pub fn live(&self) -> usize {
        self.effects
            .iter()
            .rposition(Effect::is_whole)
            .map_or(0, |i| i + 1)
    }
}

/// Whether two lists are of the very same samples.
pub(super) fn same_audio(a: &[Audio], b: &[Audio]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b))
}

/// The part of an older version that a clip is over now.
#[derive(Clone, Copy)]
pub(super) struct Part {
    /// How far into it the clip starts; before it, there is silence.
    lead: i64,
    frames: u64,
}

/// A clip's sound after its effects.
#[derive(Clone)]
pub(super) struct Voiced {
    pub audio: Audio,
    pub from: u64,
    pub len: u64,
    pub recipe: Recipe,
    /// The clip through the effects that need the whole signal.
    made: Option<Audio>,
    live: Option<Live>,
    /// Set when it stands in for a clip over another range.
    pub(super) part: Option<Part>,
}

pub(super) type Voices = BTreeMap<u64, Voiced>;

impl Voiced {
    /// `clip` without its effects.
    pub fn plain(clip: &Clip, pool: &Pool) -> Result<Self, String> {
        let audio = pool
            .get(&clip.source)
            .ok_or_else(|| format!("{} is not loaded", clip.source))?;
        Ok(Voiced {
            audio: audio.clone(),
            from: clip.from,
            len: clip.len,
            recipe: Recipe::default(),
            made: None,
            live: None,
            part: None,
        })
    }

    /// Apply the effects that take blocks to the source or a prepared clip.
    pub fn running(mut self, recipe: Recipe, rate: u32, pool: &Pool) -> Result<Self, String> {
        let effects = &recipe.effects[recipe.live()..];
        self.live = if effects.is_empty() {
            None
        } else {
            let stream = Stream::new(effects, rate, pool)?;
            Some(Live {
                initial: Arc::new(stream.clone()),
                stream,
                next: None,
                rate,
                ring: tail(effects, rate) as u64,
            })
        };
        self.recipe = recipe;
        self.part = None;
        Ok(self)
    }

    /// What is heard of `clip` until its effects have been worked out: its
    /// last finished version, or that of the clip it was cut from, or the
    /// plain clip.
    pub fn stand_in(clip: &Clip, pool: &Pool, voices: &Voices) -> Result<Self, String> {
        let plain = Self::plain(clip, pool)?;
        let recipe = Recipe::new(&clip.effects, pool);
        let covers = |v: &&Voiced| {
            v.audio.same(&plain.audio)
                && v.recipe.same(&recipe)
                && v.from <= clip.from
                && v.from + v.len >= clip.from + clip.len
        };
        let last = voices.get(&clip.id).filter(|v| v.audio.same(&plain.audio));
        let last = last.or_else(|| voices.values().find(covers));
        Ok(last.and_then(|v| v.over(clip)).unwrap_or(plain))
    }

    /// This older version with each sound where `clip` has it.
    fn over(&self, clip: &Clip) -> Option<Self> {
        if (self.from, self.len) == (clip.from, clip.len) {
            return Some(self.clone().whole());
        }
        if self.made.is_none() && self.live.is_none() {
            return None;
        }
        let chain = Chain::from(self.recipe.effects.clone());
        let lead = if chain.reversed() {
            (self.from + self.len) as i64 - (clip.from + clip.len) as i64
        } else {
            clip.from as i64 - self.from as i64
        };
        let frames = i128::from(chain.frames(self.len));
        let place = |source: i64| (i128::from(source) * frames / i128::from(self.len)) as i64;
        let end = lead + clip.len as i64;
        // Its tail rings on only after its own end.
        let end = if end >= self.len as i64 {
            self.whole_frames() as i64
        } else {
            place(end)
        };
        let part = Part {
            lead: place(lead),
            frames: (end - place(lead)).max(0) as u64,
        };
        let moved = lead != 0 || clip.len != self.len;
        Some(Voiced {
            part: moved.then_some(part),
            ..self.clone()
        })
    }

    /// Whether this is what `clip` sounds like still.
    pub fn is(&self, clip: &Clip, pool: &Pool) -> bool {
        self.same_source(clip, pool) && self.recipe.same(&Recipe::new(&clip.effects, pool))
    }

    fn same_source(&self, clip: &Clip, pool: &Pool) -> bool {
        (self.from, self.len) == (clip.from, clip.len)
            && pool.get(&clip.source).is_some_and(|a| a.same(&self.audio))
    }

    /// Whether a suffix can change without redoing the whole-signal work.
    pub fn keeps_prefix(&self, clip: &Clip, recipe: &Recipe, pool: &Pool) -> bool {
        self.made.is_some() && self.same_source(clip, pool) && self.recipe.same_prefix(recipe)
    }

    pub fn with_audio(self, made: Audio) -> Self {
        Self {
            made: Some(made),
            ..self
        }
    }

    /// All of it again, after it has stood in.
    pub fn whole(self) -> Self {
        Voiced { part: None, ..self }
    }

    /// Its length, tail and all.
    pub fn frames(&self) -> u64 {
        self.part.map_or_else(|| self.whole_frames(), |p| p.frames)
    }

    fn whole_frames(&self) -> u64 {
        self.made.as_ref().map_or(self.len, |a| a.frames() as u64)
            + self.live.as_ref().map_or(0, |live| live.ring)
    }

    pub fn pull(&mut self, from: u64, buf: &mut [f32]) {
        let Self {
            audio,
            from: first,
            len,
            made,
            live,
            part,
            ..
        } = self;
        // A stand-in can begin before the old clip. Keep the extra part
        // silent and start its processors at their original first frame.
        let lead = part.map_or(0, |p| p.lead);
        let start = i128::from(from) + i128::from(lead);
        let blank = start.saturating_neg().clamp(0, (buf.len() / 2) as i128) as usize;
        let (silent, buf) = buf.split_at_mut(blank * 2);
        silent.fill(0.0);
        if buf.is_empty() {
            return;
        }
        let from = (start + blank as i128) as u64;
        let fill = |from: u64, buf: &mut [f32]| {
            for (i, frame) in buf.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let frame_at = from + i as u64;
                *frame = match made.as_ref() {
                    Some(made) => made.frame(frame_at as usize),
                    None if frame_at < *len => audio.frame((*first + frame_at) as usize),
                    None => [0.0; 2],
                };
            }
        };
        let Some(live) = live else {
            fill(from, buf);
            return;
        };
        let late = live.stream.latency() as u64;
        if live.next != Some(from) {
            live.stream = (*live.initial).clone();
            let warm = (WARM_S * f64::from(live.rate)) as u64;
            let mut at = from.saturating_sub(warm.max(live.ring)) / GRID * GRID;
            live.stream.position(at);
            let mut scratch = [0.0; BLOCK * 2];
            while at < from + late {
                let count = (from + late - at).min(BLOCK as u64);
                let out = &mut scratch[..count as usize * 2];
                fill(at, out);
                live.stream.process(out);
                at += count;
            }
        }
        fill(from + late, buf);
        live.stream.process(buf);
        live.next = Some(from + (buf.len() / 2) as u64);
    }

    /// What the effects made, when it is of the clip's own range.
    pub fn sound(&self) -> Option<&Audio> {
        self.made.as_ref().filter(|_| self.part.is_none())
    }
}

#[derive(Clone)]
struct Live {
    initial: Arc<Stream>,
    stream: Stream,
    next: Option<u64>,
    rate: u32,
    ring: u64,
}
