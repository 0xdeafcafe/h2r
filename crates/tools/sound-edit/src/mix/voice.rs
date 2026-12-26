//! What each clip sounds like after its effects, and what is heard in its
//! place until that has been worked out.
use std::collections::BTreeMap;

use super::learned;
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
    /// What the effects made, tail and all; the source itself with none.
    pub made: Option<Audio>,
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
            part: None,
        })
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
        let made = self.made.as_ref()?;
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
            made.frames() as i64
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
        (self.from, self.len) == (clip.from, clip.len)
            && pool.get(&clip.source).is_some_and(|a| a.same(&self.audio))
            && self.recipe.same(&Recipe::new(&clip.effects, pool))
    }

    /// All of it again, after it has stood in.
    pub fn whole(self) -> Self {
        Voiced { part: None, ..self }
    }

    /// Its length, tail and all.
    pub fn frames(&self) -> u64 {
        match (self.part, &self.made) {
            (Some(part), _) => part.frames,
            (None, Some(made)) => made.frames() as u64,
            (None, None) => self.len,
        }
    }

    pub fn frame(&self, i: u64) -> [f32; 2] {
        match &self.made {
            Some(made) => {
                let at = i as i64 + self.part.map_or(0, |p| p.lead);
                usize::try_from(at).map_or([0.0; 2], |at| made.frame(at))
            }
            None => self.audio.frame((self.from + i) as usize),
        }
    }

    /// What the effects made, when it is of the clip's own range.
    pub fn sound(&self) -> Option<&Audio> {
        self.made.as_ref().filter(|_| self.part.is_none())
    }
}
