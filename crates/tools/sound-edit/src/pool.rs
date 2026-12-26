//! The decoded sources of a [`Project`]: samples at the project's rate,
//! shared by every clip over them and never written again. The caller reads
//! the files; nothing here opens one.
use std::collections::BTreeMap;
use std::sync::Arc;

use audio::resample::resample_sinc;

use crate::project::{Project, Source};
use crate::{Edit, Wave};

/// One frame of the mix: left and right.
pub const BUS: usize = 2;

/// Samples that do not change: interleaved, full scale at 1.0. A clone
/// shares them.
#[derive(Debug, Clone)]
pub struct Audio {
    channels: usize,
    rate: u32,
    samples: Arc<Vec<f32>>,
}

impl Audio {
    /// Interleaved `samples` of 1 or 2 channels; a part frame at the end is
    /// dropped.
    pub fn new(channels: usize, rate: u32, mut samples: Vec<f32>) -> Result<Self, String> {
        if !(1..=BUS).contains(&channels) || rate == 0 {
            return Err(format!("{channels} channels at {rate} Hz: mono or stereo"));
        }
        samples.truncate(samples.len() / channels * channels);
        Ok(Audio {
            channels,
            rate,
            samples: Arc::new(samples),
        })
    }

    pub fn from_wave(wave: &Wave) -> Result<Self, String> {
        let samples = wave.pcm.iter().map(|&s| f32::from(s) / 32768.0).collect();
        Self::new(usize::from(wave.channels), wave.rate, samples)
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// Frame `i` as left and right (a mono sample is both); silence past
    /// the end.
    pub fn frame(&self, i: usize) -> [f32; 2] {
        let at = i.saturating_mul(self.channels);
        match self.samples.get(at) {
            None => [0.0; 2],
            Some(&l) if self.channels == 1 => [l, l],
            Some(&l) => [l, self.samples.get(at + 1).copied().unwrap_or(0.0)],
        }
    }

    /// `len` frames from `from`, interleaved left and right.
    pub fn stereo(&self, from: usize, len: usize) -> Vec<f32> {
        (from..from.saturating_add(len))
            .flat_map(|i| self.frame(i))
            .collect()
    }

    /// Whether these are the very same samples (not merely equal ones).
    pub fn same(&self, other: &Audio) -> bool {
        Arc::ptr_eq(&self.samples, &other.samples)
    }

    /// The same sound at `rate` Hz, band limited. Slow: for a source once,
    /// off the thread that draws.
    pub fn at_rate(&self, rate: u32) -> Result<Audio, String> {
        if rate == self.rate {
            return Ok(self.clone());
        }
        if rate == 0 {
            return Err("0 Hz is not a rate".into());
        }
        let out = resample_sinc(&self.samples, self.channels, self.rate, rate);
        Audio::new(self.channels, rate, out)
    }

    /// The frame nearest `at`, within `reach`, where the sound rises through
    /// zero: a cut there does not click. `at` itself when there is none.
    pub fn zero_crossing(&self, at: usize, reach: usize) -> usize {
        let sum = |i: usize| {
            let [l, r] = self.frame(i);
            l + r
        };
        let rises = |i: usize| i > 0 && i < self.frames() && sum(i - 1) <= 0.0 && sum(i) > 0.0;
        for d in 0..=reach {
            if d <= at && rises(at - d) {
                return at - d;
            }
            if rises(at.saturating_add(d)) {
                return at + d;
            }
        }
        at
    }
}

/// `wave` through `edits` (the sound's own list), at `rate` Hz.
fn conform(wave: &Wave, edits: &[Edit], rate: u32) -> Result<Audio, String> {
    let edited = crate::render(wave, edits).map_err(|e| e.to_string())?;
    let audio = Audio::from_wave(&edited)?.at_rate(rate)?;
    if audio.frames() == 0 {
        return Err("the sound is empty".into());
    }
    Ok(audio)
}

/// The sources that are decoded, by their key in [`Project::sources`]. A
/// clone shares the samples.
#[derive(Debug, Clone, Default)]
pub struct Pool {
    audio: BTreeMap<String, Audio>,
}

impl Pool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, key: &str) -> Option<&Audio> {
        self.audio.get(key)
    }

    /// Give `project` a new source: `file` is where the caller found
    /// `wave`, and `edits` are the sound's own (`<name>.sound.yaml`), heard
    /// by every clip over it.
    pub fn add(
        &mut self,
        project: &mut Project,
        key: &str,
        file: &str,
        wave: &Wave,
        edits: &[Edit],
    ) -> Result<(), String> {
        if key.is_empty() {
            return Err("a source needs a name".into());
        }
        if project.sources.contains_key(key) {
            return Err(format!("{key} is a source already"));
        }
        let audio = conform(wave, edits, project.rate)?;
        project.sources.insert(
            key.to_owned(),
            Source {
                file: file.to_owned(),
                frames: audio.frames() as u64,
                edits: edits.to_vec(),
            },
        );
        self.audio.insert(key.to_owned(), audio);
        Ok(())
    }

    /// Decode a source an opened project names already. A file that is not
    /// as long as it was is refused: its clips would play something else.
    pub fn load(&mut self, project: &Project, key: &str, wave: &Wave) -> Result<(), String> {
        let source = project
            .sources
            .get(key)
            .ok_or_else(|| format!("{key} is not a source of this project"))?;
        let audio = conform(wave, &source.edits, project.rate)?;
        if audio.frames() as u64 != source.frames {
            return Err(format!(
                "{}: {} frames, the project was made over {}",
                source.file,
                audio.frames(),
                source.frames
            ));
        }
        self.audio.insert(key.to_owned(), audio);
        Ok(())
    }

    /// Every source `project` plays or learns noise from is here, at its
    /// rate and length.
    pub fn check(&self, project: &Project) -> Result<(), String> {
        for key in project.used_sources() {
            let audio = self
                .get(key)
                .ok_or_else(|| format!("{key} is not loaded"))?;
            let frames = project.sources.get(key).map_or(0, |s| s.frames);
            if audio.rate() != project.rate || audio.frames() as u64 != frames {
                return Err(format!("{key} is loaded for another project"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "pool_tests.rs"]
mod tests;
