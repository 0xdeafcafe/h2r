//! The level of a clip that is cut up. "Even out" brings a clip to a level by
//! what is in it, so each piece would be brought there by itself and a quiet
//! end would come out as loud as the shot before it. The pieces keep the gain
//! they had together instead.
use super::ops::Clipboard;
use super::{Clip, On, Project};
use crate::edit::MAX_GAIN_DB;
use crate::fx::{Chain, Effect, Slot};
use crate::pool::Pool;

fn is_level(slot: &Slot) -> bool {
    slot.on && matches!(slot.effect, Effect::NormalisePeak { .. } | Effect::NormaliseLoudness { .. })
}

/// Whether `piece` is of `whole`, and less than all of it.
fn is_piece(piece: &Clip, whole: &Clip) -> bool {
    piece.source == whole.source
        && piece.len < whole.len
        && piece.from >= whole.from
        && piece.from + piece.len <= whole.from + whole.len
}

fn loudest(samples: &[f32]) -> f64 {
    f64::from(samples.iter().fold(0.0f32, |most, s| most.max(s.abs())))
}

/// How much the effect at `slot` turns `clip` up, dB. `None` for silence, or
/// a sound that is not there yet.
fn gain_at(clip: &Clip, slot: usize, rate: u32, pool: &Pool) -> Result<Option<f64>, String> {
    let Some(audio) = pool.get(&clip.source) else {
        return Ok(None);
    };
    let run = |slots: &[Slot], samples| Chain { slots: slots.to_vec() }.render(samples, rate, pool);
    let before = run(&clip.effects.slots[..slot], audio.stereo(clip.from as usize, clip.len as usize))?;
    let was = loudest(&before);
    let now = loudest(&run(&clip.effects.slots[slot..=slot], before)?);
    let db = 20.0 * (now / was).log10();
    Ok((was > 0.0 && db.abs() <= MAX_GAIN_DB).then_some(db))
}

impl Project {
    /// Gives each piece cut from a clip of `was` the gain "Even out" had on
    /// all of it, in place of that effect. The clips of `but` are left to be
    /// brought to a level by themselves.
    pub fn keep_levels(&mut self, was: &Project, pool: &Pool, but: &[u64]) -> Result<(), String> {
        let wholes = || was.tracks.iter().flat_map(|t| &t.clips);
        for clip in self.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            if but.contains(&clip.id) || !clip.effects.slots.iter().any(is_level) {
                continue;
            }
            // One that was there, or a copy of one, is no piece.
            if wholes().any(|w| (&w.source, w.from, w.len, &w.effects) == (&clip.source, clip.from, clip.len, &clip.effects)) {
                continue;
            }
            let own = wholes().find(|w| w.id == clip.id && is_piece(clip, w));
            let Some(whole) = own.or_else(|| wholes().filter(|w| is_piece(clip, w)).min_by_key(|w| w.len)) else {
                continue;
            };
            let levels: Vec<usize> = (0..whole.effects.slots.len()).filter(|&i| is_level(&whole.effects.slots[i])).collect();
            for (slot, at) in clip.effects.slots.iter_mut().filter(|s| is_level(s)).zip(levels) {
                if *slot == whole.effects.slots[at]
                    && let Some(db) = gain_at(whole, at, was.rate, pool)?
                {
                    slot.effect = Effect::Gain { db };
                }
            }
        }
        Ok(())
    }

    /// [`Project::copy_on`], as loud as it is where it was.
    pub fn copy_level(&self, on: &On, pool: &Pool) -> Result<Clipboard, String> {
        let On::Range(sel) = on else {
            return self.copy_on(on);
        };
        let mut cut = self.clone();
        cut.split_tracks(&sel.tracks, sel.from)?;
        cut.split_tracks(&sel.tracks, sel.to)?;
        cut.keep_levels(self, pool, &[])?;
        cut.copy_on(on)
    }
}

#[cfg(test)]
#[path = "levels_tests.rs"]
mod tests;
