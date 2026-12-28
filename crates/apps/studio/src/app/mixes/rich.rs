//! Shared commands for the Generate and Before/After controls.
use sound_edit::generate::Generator;
use sound_edit::mix::Comparison;

use super::super::App;
use super::{Mix, Whose};

impl Mix {
    /// Interleaved clip samples after the stack and before the fader.
    pub fn sample_frames(&self, clip: u64, from: u64, to: u64) -> Result<Vec<f32>, String> {
        let length = self.project().clip(clip)?.frames();
        if from >= to || to > length || to - from > 4096 {
            return Err("Choose up to 4096 frames inside the clip".into());
        }
        let mixer = self.mixer().ok_or("The sources are still being read")?;
        mixer.clip_samples(clip, from, (to - from) as usize).ok_or_else(|| "The clip is not playing".into())
    }
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareSide {
    Before,
    After,
}

impl App {
    pub fn mix_generate(
        &mut self,
        id: u64,
        name: &str,
        generator: Generator,
        frames: u64,
        peak_dbfs: f64,
        track: Option<u64>,
        at: Option<u64>,
    ) -> Result<u64, String> {
        if name.trim().is_empty() {
            return Err("Give the sound a name".into());
        }
        let mix = self.mixes.get_mut(id)?;
        let at = at.unwrap_or(mix.head);
        at.checked_add(frames).ok_or("The generated sound goes past the end of the timeline")?;
        let wave = generator.render(frames, mix.rate(), peak_dbfs)?;
        let clip = mix.put_generated(name, wave, track, at)?;
        self.mix_follow(id);
        Ok(clip)
    }

    /// The chosen stack is bypassed before. Both versions use the same
    /// timeline and retain all the other stacks, automation and faders.
    pub fn mix_compare(
        &mut self,
        id: u64,
        scope: Whose,
        range: Option<(u64, u64)>,
        play: Option<CompareSide>,
    ) -> Result<Comparison, String> {
        if self.mix_recorder(id).is_some_and(|r| r.is_taking()) {
            return Err("Finish the take before comparing effects".into());
        }
        let mix = self.mixes.get(id)?;
        let after = mix.mixer().ok_or("The sources are still being read")?.clone();
        if after.catching_up() {
            return Err("The effects are still being worked out".into());
        }
        let mut dry = mix.project().clone();
        let chain = super::edit::chain(&mut dry, scope)?;
        if chain.active().next().is_none() {
            return Err("Turn on an effect before comparing".into());
        }
        for slot in &mut chain.slots {
            slot.on = false;
        }
        let mut before = after.clone();
        before.update(&dry, &mix.pool)?;
        let end = before.frames().max(after.frames());
        let (from, to) = range.or_else(|| mix.stretch.as_ref().map(|s| (s.from, s.to))).unwrap_or((0, end));
        let compared = Comparison::measure(&before, &after, from, to)?;
        if let Some(side) = play {
            let (mixer, gain) = match side {
                CompareSide::Before => (before, compared.before.gain_db),
                CompareSide::After => (after, compared.after.gain_db),
            };
            self.mix_play_compared(id, mixer, from, to, gain)?;
        }
        Ok(compared)
    }
}
