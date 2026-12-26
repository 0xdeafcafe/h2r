//! Running effects: most take a signal block by block and give the same
//! samples whatever the blocks; the few that must hear all of it first
//! (normalise, reverse, speed, pitch) take it whole.
use super::denoise::Denoise;
use super::dynamics::{Compressor, Drive, Limiter};
use super::filters::{Biquads, Gain};
use super::space::{Echo, Room};
use super::stretch;
use super::{Chain, Effect};
use crate::envelope::gain_of;
use crate::pool::{BUS, Pool};

/// An effect that runs as the sound plays, over interleaved left and right.
pub(crate) trait Processor: Send + Copied {
    /// Blocks are whole frames, of any number.
    fn process(&mut self, buf: &mut [f32]);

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
        matches!(self, Effect::Speed { .. } | Effect::Reverse)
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
            | Effect::Reverse => return Err(format!("{} takes the whole sound", self.name())),
        };
        Ok(stage)
    }

    /// The whole of a signal through one of the effects that need it.
    fn whole(&self, mut buf: Vec<f32>, rate: u32) -> Vec<f32> {
        match self {
            Effect::NormalisePeak { dbfs } => {
                let peak = buf.iter().fold(0f32, |m, s| m.max(s.abs()));
                if peak > 0.0 {
                    let k = gain_of(*dbfs) / f64::from(peak);
                    buf.iter_mut().for_each(|s| *s = (f64::from(*s) * k) as f32);
                }
                buf
            }
            Effect::NormaliseLoudness { lufs, ceiling_dbfs } => {
                let silent = audio::meter::SILENCE_DB + 1.0;
                let l = levels(&buf, rate);
                if l.lufs > silent && l.peak_dbfs > silent {
                    let db = (lufs - l.lufs).min(ceiling_dbfs - l.peak_dbfs);
                    let k = 10f64.powf(db / 20.0);
                    buf.iter_mut().for_each(|s| *s = (f64::from(*s) * k) as f32);
                }
                buf
            }
            Effect::Pitch { semitones } => stretch::pitch(&buf, *semitones, rate),
            Effect::Speed { factor } => stretch::speed(&buf, *factor, rate),
            Effect::Reverse => {
                let (frames, _) = buf.as_chunks_mut::<BUS>();
                frames.reverse();
                buf
            }
            _ => buf,
        }
    }
}

/// The meter's levels of a stereo signal. One that is the same on both sides
/// reads as the mono sound it is, as its own file would.
pub(crate) fn levels(buf: &[f32], rate: u32) -> audio::meter::Levels {
    let (frames, _) = buf.as_chunks::<BUS>();
    if frames.iter().all(|[l, r]| l == r) {
        let mono: Vec<f32> = frames.iter().map(|f| f[0]).collect();
        audio::meter::measure_f32(&mono, 1, rate)
    } else {
        audio::meter::measure_f32(buf, BUS as u16, rate)
    }
}

/// Effects running one after another as the sound plays.
#[derive(Clone, Default)]
pub(crate) struct Stream {
    stages: Vec<Box<dyn Processor>>,
}

impl Stream {
    /// None of `effects` needs the whole signal.
    pub fn new(effects: &[Effect], rate: u32, pool: &Pool) -> Result<Self, String> {
        let stages = effects
            .iter()
            .map(|e| {
                e.stream(rate, pool)
                    .map_err(|m| format!("{}: {m}", e.name()))
            })
            .collect::<Result<_, _>>()?;
        Ok(Stream { stages })
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for stage in &mut self.stages {
            stage.process(buf);
        }
    }

    pub fn latency(&self) -> usize {
        self.stages.iter().map(|s| s.latency()).sum()
    }
}

/// Frames the chain rings on for after its input ends.
pub(crate) fn tail(effects: &[Effect], rate: u32) -> usize {
    let after = effects
        .iter()
        .rposition(Effect::reshapes)
        .map_or(0, |i| i + 1);
    let longest = (LONGEST_TAIL_S * f64::from(rate)) as usize;
    let ring: usize = effects[after..].iter().map(|e| e.tail(rate)).sum();
    ring.min(longest)
}

/// A whole signal through `effects`, one after another, with the tail they
/// leave after it. An effect that holds frames back is run on so that
/// nothing moves.
pub(crate) fn run(
    effects: &[Effect],
    mut buf: Vec<f32>,
    rate: u32,
    pool: &Pool,
) -> Result<Vec<f32>, String> {
    let ring = tail(effects, rate);
    let after = effects
        .iter()
        .rposition(Effect::reshapes)
        .map_or(0, |i| i + 1);
    for (i, effect) in effects.iter().enumerate() {
        if i == after {
            buf.resize(buf.len() + ring * BUS, 0.0);
        }
        if effect.is_whole() {
            buf = effect.whole(buf, rate);
        } else {
            let mut stream = Stream::new(std::slice::from_ref(effect), rate, pool)?;
            let late = stream.latency() * BUS;
            buf.resize(buf.len() + late, 0.0);
            stream.process(&mut buf);
            buf.drain(..late);
        }
    }
    Ok(buf)
}

impl Chain {
    /// Interleaved left and right `samples` at `rate` Hz through the
    /// effects that are on, with the tail they leave.
    pub fn render(&self, samples: Vec<f32>, rate: u32, pool: &Pool) -> Result<Vec<f32>, String> {
        let effects: Vec<Effect> = self.active().cloned().collect();
        run(&effects, samples, rate, pool)
    }
}
