//! Test tones, sweeps and noise as an immutable mono sound source.
use serde::{Deserialize, Serialize};
use sound_dsp::generate::{Signal, samples};

use crate::Wave;
use crate::envelope::gain_of;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Generator {
    Tone { hz: f64 },
    Noise { seed: u64 },
    Sweep { start_hz: f64, end_hz: f64 },
}

impl Generator {
    pub fn render(self, frames: u64, rate: u32, peak_dbfs: f64) -> Result<Wave, String> {
        if !(8_000..=192_000).contains(&rate) {
            return Err("Choose a rate from 8,000 to 192,000 Hz".into());
        }
        if !(1..=u64::from((u32::MAX - 44) / 2)).contains(&frames) {
            return Err("Choose a length that fits into one WAV".into());
        }
        if !(-96.0..=0.0).contains(&peak_dbfs) {
            return Err("Choose a level from -96 to 0 dBFS".into());
        }
        let hz = |value| {
            if (1.0..=f64::from(rate) * 0.49).contains(&value) {
                Ok(value)
            } else {
                Err(format!("{value} Hz is outside the range at {rate} Hz"))
            }
        };
        let signal = match self {
            Self::Tone { hz: frequency } => Signal::Sine { hz: hz(frequency)? },
            Self::Noise { seed } => Signal::White { seed },
            Self::Sweep { start_hz, end_hz } => Signal::Sweep {
                start_hz: hz(start_hz)?,
                end_hz: hz(end_hz)?,
            },
        };
        let mut pcm = Vec::new();
        pcm.try_reserve_exact(frames as usize)
            .map_err(|_| "The generated sound is too long")?;
        pcm.extend(
            samples(signal, gain_of(peak_dbfs), frames as usize, rate)
                .map(|s| (f64::from(s) * 32768.0).round().clamp(-32768.0, 32767.0) as i16),
        );
        Ok(Wave {
            channels: 1,
            rate,
            pcm,
        })
    }
}
