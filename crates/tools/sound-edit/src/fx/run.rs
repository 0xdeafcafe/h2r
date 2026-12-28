//! Effects that run as the sound plays: they take a signal block by block and
//! give the same samples whatever the blocks. The few that must hear all of it
//! first (normalise, reverse, speed, pitch) are [`super::whole`]'s.
use super::Effect;
use super::denoise::Denoise;
use super::dynamics::{Compressor, Drive, Limiter};
use super::filters::{Biquads, Gain};
use super::space::{Echo, Room};
use crate::envelope::gain_of;
use crate::pool::{BUS, Pool};

/// An effect that runs as the sound plays, over interleaved left and right.
pub(crate) trait Processor: Send + Sync + Copied {
    /// Blocks are whole frames, of any number.
    fn process(&mut self, buf: &mut [f32]);

    /// Absolute input frame when starting a fresh stream after a seek.
    fn position(&mut self, _at: u64) {}

    /// Frames it holds back: what goes in comes out this much later.
    fn latency(&self) -> usize {
        0
    }
}

/// A copy of an effect with all it holds, so that one can play on beside the
/// other.
pub(crate) trait Copied {
    fn copied(&self) -> Box<dyn Processor>;
}

impl<T: Processor + Clone + 'static> Copied for T {
    fn copied(&self) -> Box<dyn Processor> {
        Box::new(self.clone())
    }
}

impl Clone for Box<dyn Processor> {
    fn clone(&self) -> Self {
        (**self).copied()
    }
}

/// The longest tail kept after a sound ends (seconds).
const LONGEST_TAIL_S: f64 = 30.0;
/// A tail ends when it is this far down (0.001 is 60 dB).
const TAIL_END: f64 = 0.001;

impl Effect {
    /// Whether it must hear the whole signal first.
    pub(crate) fn is_whole(&self) -> bool {
        self.reshapes()
            || matches!(
                self,
                Effect::NormalisePeak { .. }
                    | Effect::NormaliseLoudness { .. }
                    | Effect::Pitch { .. }
            )
    }

    /// Whether it moves sounds in time, so that a tail before it has no
    /// place after it.
    fn reshapes(&self) -> bool {
        matches!(
            self,
            Effect::Speed { .. }
                | Effect::Reverse
                | Effect::Paulstretch { .. }
                | Effect::SlidingStretch { .. }
        )
    }

    /// Frames it rings on for after its input ends.
    fn tail(&self, rate: u32) -> usize {
        let seconds = match self {
            Effect::Echo {
                delay_ms, feedback, ..
            } => {
                let repeats = if *feedback <= TAIL_END {
                    1.0
                } else {
                    (TAIL_END.ln() / feedback.ln()).ceil().max(1.0)
                };
                repeats * delay_ms / 1000.0
            }
            Effect::Reverb {
                decay_s,
                pre_delay_ms,
                ..
            } => decay_s + pre_delay_ms / 1000.0 + 0.06,
            Effect::Automation { points, .. } => {
                points
                    .iter()
                    .map(|p| p.effect.tail(rate))
                    .max()
                    .unwrap_or(0) as f64
                    / f64::from(rate)
            }
            Effect::Room { space, .. } => {
                let (decay, pre, _) = space.settings();
                decay + pre / 1000.0 + 0.06
            }
            Effect::Chorus { mix, .. } if *mix != 0.0 => 0.034,
            Effect::Flanger { feedback, mix, .. } if *mix != 0.0 => {
                let repeats = if feedback.abs() <= TAIL_END {
                    1.0
                } else {
                    (TAIL_END.ln() / feedback.abs().ln()).ceil()
                };
                0.008 * repeats
            }
            _ => 0.0,
        };
        (seconds.min(LONGEST_TAIL_S) * f64::from(rate)).ceil() as usize
    }

    fn stream(&self, rate: u32, pool: &Pool) -> Result<Box<dyn Processor>, String> {
        let stage: Box<dyn Processor> = match self {
            Effect::Gain { db } => Box::new(Gain(gain_of(*db))),
            Effect::Eq { bands } => Box::new(Biquads::eq(bands, rate)),
            Effect::HighPass { hz, slope } => Box::new(Biquads::high_pass(*hz, *slope, rate)),
            Effect::LowPass { hz, slope } => Box::new(Biquads::low_pass(*hz, *slope, rate)),
            Effect::Compressor {
                threshold_db,
                ratio,
                attack_ms,
                release_ms,
                knee_db,
                makeup_db,
            } => Box::new(Compressor::new(
                *threshold_db,
                *ratio,
                *attack_ms,
                *release_ms,
                *knee_db,
                *makeup_db,
                rate,
            )),
            Effect::Limiter {
                ceiling_dbfs,
                release_ms,
            } => Box::new(Limiter::new(*ceiling_dbfs, *release_ms, rate)),
            Effect::Echo {
                delay_ms,
                feedback,
                mix,
            } => Box::new(Echo::new(*delay_ms, *feedback, *mix, rate)),
            Effect::Reverb {
                decay_s,
                pre_delay_ms,
                damping,
                mix,
            } => Box::new(Room::new(*decay_s, *pre_delay_ms, *damping, *mix, rate)),
            Effect::Room { space, mix } => {
                let (decay, pre, damping) = space.settings();
                Box::new(Room::new(decay, pre, damping, *mix, rate))
            }
            Effect::Automation { points, offset } => {
                Box::new(super::automation::Automation::new(points, *offset, rate, pool)?)
            }
            Effect::SampleEdit { edit } => Box::new(edit.processor(rate)?),
            Effect::Drive { db, mix } => Box::new(Drive::new(*db, *mix)),
            Effect::NoiseRemoval {
                sample,
                reduce_db,
                sensitivity_db,
                smooth_bins,
            } => {
                let audio = pool
                    .get(&sample.source)
                    .ok_or_else(|| format!("{} is not loaded", sample.source))?;
                let noise = audio.stereo(sample.from as usize, sample.len as usize);
                Box::new(Denoise::new(
                    &noise,
                    *reduce_db,
                    *sensitivity_db,
                    *smooth_bins as usize,
                    rate,
                )?)
            }
            Effect::NormalisePeak { .. }
            | Effect::NormaliseLoudness { .. }
            | Effect::Pitch { .. }
            | Effect::Speed { .. }
            | Effect::Paulstretch { .. }
            | Effect::SlidingStretch { .. }
            | Effect::Reverse => return Err(format!("{} takes the whole sound", self.name())),
            _ => super::rich::processor(self, rate)
                .ok_or_else(|| format!("{} cannot play", self.name()))?,
        };
        Ok(stage)
    }
}

/// Effects running one after another as the sound plays.
#[derive(Clone, Default)]
pub(crate) struct Stream {
    stages: Vec<Box<dyn Processor>>,
    // Frames before the first valid input of each stage after a seek.
    prefix: Vec<usize>,
}

impl Stream {
    /// None of `effects` needs the whole signal.
    pub fn new(effects: &[Effect], rate: u32, pool: &Pool) -> Result<Self, String> {
        let stages: Vec<_> = effects
            .iter()
            .map(|e| {
                e.stream(rate, pool)
                    .map_err(|m| format!("{}: {m}", e.name()))
            })
            .collect::<Result<_, _>>()?;
        let mut stream = Stream { prefix: vec![0; stages.len()], stages };
        stream.position(0);
        Ok(stream)
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for (stage, prefix) in self.stages.iter_mut().zip(&mut self.prefix) {
            let silent = (*prefix).min(buf.len() / BUS);
            *prefix -= silent;
            let valid = &mut buf[silent * BUS..];
            if !valid.is_empty() {
                stage.process(valid);
            }
        }
    }

    pub fn position(&mut self, at: u64) {
        let mut late = 0;
        for (stage, prefix) in self.stages.iter_mut().zip(&mut self.prefix) {
            stage.position(at);
            *prefix = late;
            late += stage.latency();
        }
    }

    pub fn latency(&self) -> usize {
        self.stages.iter().map(|s| s.latency()).sum()
    }
}

/// Where the effects start that move nothing in time: only their tails have a
/// place after the sound.
pub(super) fn settled(effects: &[Effect]) -> usize {
    effects
        .iter()
        .rposition(Effect::reshapes)
        .map_or(0, |i| i + 1)
}

/// Whether each of `effects` can start: the one that learns has enough to
/// learn from.
pub(crate) fn playable<'a>(
    effects: impl Iterator<Item = &'a Effect>,
    rate: u32,
) -> Result<(), String> {
    for effect in effects {
        for sample in effect.noise_ranges() {
            Denoise::enough(sample.len, rate).map_err(|m| format!("{}: {m}", effect.name()))?;
        }
        if let Effect::SampleEdit { edit } = effect {
            edit.check_at_rate(rate)?;
        }
    }
    Ok(())
}

/// Frames the chain rings on for after its input ends.
pub(crate) fn tail(effects: &[Effect], rate: u32) -> usize {
    let longest = (LONGEST_TAIL_S * f64::from(rate)) as usize;
    let ring: usize = effects[settled(effects)..]
        .iter()
        .map(|e| e.tail(rate))
        .sum();
    ring.min(longest)
}
