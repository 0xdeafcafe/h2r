//! Recording: a take grows as the caller hands over what its device heard,
//! and becomes a source with a clip over it when it ends. Nothing here opens
//! a device.
use crate::Wave;
use crate::pool::{BUS, Pool};
use crate::project::Project;

/// A take being recorded.
#[derive(Debug, Clone)]
pub struct Take {
    track: u64,
    at: u64,
    channels: usize,
    rate: u32,
    /// Samples at the head that were on their way in before it began.
    late: usize,
    samples: Vec<f32>,
}

/// A take that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub clip: u64,
    /// What the caller writes to the take's file.
    pub wave: Wave,
}

impl Take {
    /// Begin at frame `at` of `track`, from a device of `channels` (1 or 2)
    /// at `rate` Hz that hears `latency_ms` late.
    pub fn start(
        project: &Project,
        track: u64,
        at: u64,
        channels: usize,
        rate: u32,
        latency_ms: f64,
    ) -> Result<Take, String> {
        project.track(track)?;
        if !(1..=BUS).contains(&channels) || rate == 0 {
            return Err(format!("{channels} channels at {rate} Hz: mono or stereo"));
        }
        if !(0.0..=1000.0).contains(&latency_ms) {
            return Err(format!("latency_ms: {latency_ms} is not from 0 to 1000"));
        }
        let frames = (latency_ms * f64::from(rate) / 1000.0).round() as usize;
        Ok(Take {
            track,
            at,
            channels,
            rate,
            late: frames * channels,
            samples: Vec::new(),
        })
    }

    /// Add interleaved samples, in blocks of any length. The largest of
    /// them, for a meter. One that is not a number is silence.
    pub fn append(&mut self, samples: &[f32]) -> f32 {
        let mut peak = 0f32;
        self.samples.extend(samples.iter().map(|&s| {
            let s = if s.is_finite() { s } else { 0.0 };
            peak = peak.max(s.abs());
            s
        }));
        peak
    }

    pub fn append_i16(&mut self, samples: &[i16]) -> f32 {
        let mut peak = 0f32;
        self.samples.extend(samples.iter().map(|&s| {
            let s = f32::from(s) / 32768.0;
            peak = peak.max(s.abs());
            s
        }));
        peak
    }

    /// What is recorded so far, whole frames without the late ones.
    pub fn samples(&self) -> &[f32] {
        let whole = self.samples.len() / self.channels * self.channels;
        self.samples[..whole].get(self.late..).unwrap_or_default()
    }

    pub fn frames(&self) -> usize {
        self.samples().len() / self.channels
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// End the take: the source `key`, kept in `file`, and a clip over it.
    /// The other takes it lies over are muted. It is held as the 16-bit
    /// file will be, so the project sounds the same opened again.
    pub fn finish(
        &self,
        project: &mut Project,
        pool: &mut Pool,
        key: &str,
        file: &str,
    ) -> Result<Recorded, String> {
        if self.frames() == 0 {
            return Err("nothing was recorded".into());
        }
        project.track(self.track)?;
        let wave = Wave {
            channels: self.channels as u16,
            rate: self.rate,
            pcm: self
                .samples()
                .iter()
                .map(|s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
                .collect(),
        };
        pool.add(project, key, file, &wave, &[])?;
        let clip = project.insert_clip(self.track, key, self.at)?;
        project.clip_mut(clip)?.take = true;
        project.choose_take(clip)?;
        Ok(Recorded { clip, wave })
    }
}

#[cfg(test)]
#[path = "take_tests.rs"]
mod tests;
