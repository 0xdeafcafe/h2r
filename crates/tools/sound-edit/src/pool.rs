//! The decoded sources of a [`Project`]: samples at the project's rate,
//! shared by every clip over them and never written again. The caller reads
//! the files; nothing here opens one.
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use audio::resample::{resample_sinc, resample_sinc_part, sinc_frames};

use crate::edit::Editing;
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

    /// Convert part of this source to a new WAV. Round its duration up to a
    /// whole output frame so it can play the original length on the timeline.
    pub fn converted_wave(
        &self, from: usize, len: usize, rate: u32, channels: u16,
    ) -> Result<Wave, String> {
        if !(8_000..=192_000).contains(&rate) || !(1..=2).contains(&channels) {
            return Err("choose a sample rate from 8,000 to 192,000 Hz and mono or stereo".into());
        }
        let to = from.checked_add(len).filter(|&to| len > 0 && to <= self.frames())
            .ok_or("the source range is empty or outside its file")?;
        let ch = usize::from(channels);
        let samples = if ch == self.channels {
            Cow::Borrowed(&self.samples[from * ch..to * ch])
        } else if ch == 1 {
            Cow::Owned((from..to).map(|i| {
                let [l, r] = self.frame(i);
                0.5 * (l + r)
            }).collect())
        } else {
            Cow::Owned((from..to).flat_map(|i| self.frame(i)).collect())
        };
        let frames = (len as u128 * u128::from(rate)).div_ceil(u128::from(self.rate));
        let size = usize::try_from(frames).ok().and_then(|n| n.checked_mul(ch))
            .ok_or("the converted sound is too long")?;
        let mut pcm = Vec::new();
        pcm.try_reserve_exact(size).map_err(|_| "there is not enough memory to convert this sound")?;
        let mut block = [0.0f32; READ];
        for start in (0..size).step_by(READ) {
            let buf = &mut block[..(size - start).min(READ)];
            resample_sinc_part(&samples, ch, self.rate, rate, start / ch, buf);
            pcm.extend(buf.iter().map(|&s| (s * 32768.0).round() as i16));
        }
        Ok(Wave { channels, rate, pcm })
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

/// Samples turned into floats at once.
const READ: usize = 32_768;
/// Frames brought to another rate at once: each is dozens of samples.
pub(crate) const CONVERTED: usize = 256;

/// Where a source being decoded has got to.
enum Stage {
    Editing(Box<Editing>),
    /// Turning the edited samples into floats.
    Reading {
        wave: Wave,
        read: Vec<f32>,
    },
    /// Bringing them to the project's rate.
    Converting {
        channels: usize,
        from: u32,
        read: Vec<f32>,
        /// All of the source, with the first `done` frames right.
        out: Vec<f32>,
        done: usize,
    },
    Done(Audio),
    /// It failed: why has been said.
    Failed,
}

/// A source on its way into a [`Pool`], a piece of work at a time: its own
/// edits, then the project's rate. What comes out is the same however the
/// work was cut up.
pub struct Loading {
    key: String,
    /// What the project will say of it; `None` for one it names already.
    fresh: Option<(String, Vec<Edit>)>,
    rate: u32,
    stage: Stage,
}

impl Loading {
    /// As [`Pool::add`].
    pub fn add(
        project: &Project,
        key: &str,
        file: &str,
        wave: Wave,
        edits: &[Edit],
    ) -> Result<Self, String> {
        if key.is_empty() {
            return Err("a source needs a name".into());
        }
        if project.sources.contains_key(key) {
            return Err(format!("{key} is a source already"));
        }
        Ok(Self::new(
            project,
            key,
            Some((file.to_owned(), edits.to_vec())),
            wave,
            edits,
        ))
    }

    /// As [`Pool::load`].
    pub fn load(project: &Project, key: &str, wave: Wave) -> Result<Self, String> {
        let source = project
            .sources
            .get(key)
            .ok_or_else(|| format!("{key} is not a source of this project"))?;
        Ok(Self::new(project, key, None, wave, &source.edits))
    }

    fn new(
        project: &Project,
        key: &str,
        fresh: Option<(String, Vec<Edit>)>,
        wave: Wave,
        edits: &[Edit],
    ) -> Self {
        Loading {
            key: key.to_owned(),
            fresh,
            rate: project.rate,
            stage: Stage::Editing(Box::new(Editing::new(wave, edits.to_vec()))),
        }
    }

    /// Do more, for as long as `more` says to; at least one piece. Whether it
    /// is all done.
    pub fn work(&mut self, mut more: impl FnMut() -> bool) -> Result<bool, String> {
        while !matches!(self.stage, Stage::Done(_)) {
            self.step()?;
            if !more() {
                break;
            }
        }
        Ok(matches!(self.stage, Stage::Done(_)))
    }

    fn step(&mut self) -> Result<(), String> {
        self.stage = match std::mem::replace(&mut self.stage, Stage::Failed) {
            Stage::Editing(mut editing) => {
                if !editing.step().map_err(|e| e.to_string())? {
                    Stage::Editing(editing)
                } else {
                    let wave = editing.finish();
                    // Refuse now what the end would.
                    Audio::new(usize::from(wave.channels), wave.rate, Vec::new())?;
                    let read = Vec::with_capacity(wave.pcm.len());
                    Stage::Reading { wave, read }
                }
            }
            Stage::Reading { wave, mut read } => {
                let to = (read.len() + READ).min(wave.pcm.len());
                let part = &wave.pcm[read.len()..to];
                read.extend(part.iter().map(|&s| f32::from(s) / 32768.0));
                if to < wave.pcm.len() {
                    Stage::Reading { wave, read }
                } else if wave.rate == self.rate {
                    self.done(usize::from(wave.channels), read)?
                } else if self.rate == 0 {
                    return Err("0 Hz is not a rate".into());
                } else {
                    let channels = usize::from(wave.channels);
                    let frames = sinc_frames(read.len() / channels, wave.rate, self.rate);
                    Stage::Converting {
                        channels,
                        from: wave.rate,
                        read,
                        out: vec![0.0; frames * channels],
                        done: 0,
                    }
                }
            }
            Stage::Converting {
                channels,
                from,
                read,
                mut out,
                done,
            } => {
                let to = (done + CONVERTED).min(out.len() / channels);
                let part = &mut out[done * channels..to * channels];
                resample_sinc_part(&read, channels, from, self.rate, done, part);
                if to == out.len() / channels {
                    self.done(channels, out)?
                } else {
                    Stage::Converting {
                        channels,
                        from,
                        read,
                        out,
                        done: to,
                    }
                }
            }
            Stage::Done(audio) => Stage::Done(audio),
            Stage::Failed => return Err(format!("{} could not be loaded", self.key)),
        };
        Ok(())
    }

    fn done(&self, channels: usize, samples: Vec<f32>) -> Result<Stage, String> {
        let audio = Audio::new(channels, self.rate, samples)?;
        if audio.frames() == 0 {
            return Err("the sound is empty".into());
        }
        Ok(Stage::Done(audio))
    }

    /// What it made, for a `project` that is still as it was when this began,
    /// and what a new source is known by.
    fn made(self, project: &Project) -> Result<(String, Option<Source>, Audio), String> {
        let key = self.key;
        let Stage::Done(audio) = self.stage else {
            return Err(format!("{key} is not worked out yet"));
        };
        if project.rate != self.rate {
            return Err(format!("{key} was worked out for another project"));
        }
        let frames = audio.frames() as u64;
        let known = project.sources.get(&key);
        let source = match (self.fresh, known) {
            (Some(_), Some(_)) => return Err(format!("{key} is a source already")),
            (Some((file, edits)), None) => Some(Source {
                file,
                frames,
                edits,
            }),
            (None, None) => return Err(format!("{key} is not a source of this project")),
            (None, Some(known)) if known.frames != frames => {
                return Err(format!(
                    "{}: {frames} frames, the project was made over {}",
                    known.file, known.frames
                ));
            }
            (None, Some(_)) => None,
        };
        Ok((key, source, audio))
    }

    /// Put it in `pool`, and in `project` if it is new there, once
    /// [`Loading::work`] has said it is done. Nothing changes if it cannot
    /// be.
    pub fn finish(self, project: &mut Project, pool: &mut Pool) -> Result<(), String> {
        let (key, source, audio) = self.made(project)?;
        project.sources.extend(source.map(|s| (key.clone(), s)));
        pool.audio.insert(key, audio);
        Ok(())
    }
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

    /// Hold samples another pool has decoded: what a clipboard's clips play
    /// ([`Clipboard::sources`](crate::project::Clipboard::sources)).
    pub fn share(&mut self, key: &str, audio: Audio) {
        self.audio.insert(key.to_owned(), audio);
    }

    /// Give `project` a new source: `file` is where the caller found
    /// `wave`, and `edits` are the sound's own (`<name>.sound.yaml`), heard
    /// by every clip over it. All at once: [`Loading`] is the same in pieces.
    pub fn add(
        &mut self,
        project: &mut Project,
        key: &str,
        file: &str,
        wave: &Wave,
        edits: &[Edit],
    ) -> Result<(), String> {
        let mut loading = Loading::add(project, key, file, wave.clone(), edits)?;
        loading.work(|| true)?;
        loading.finish(project, self)
    }

    /// Decode a source an opened project names already. A file that is not
    /// as long as it was is refused: its clips would play something else.
    /// All at once, as [`Pool::add`] is.
    pub fn load(&mut self, project: &Project, key: &str, wave: &Wave) -> Result<(), String> {
        let mut loading = Loading::load(project, key, wave.clone())?;
        loading.work(|| true)?;
        let (key, _, audio) = loading.made(project)?;
        self.audio.insert(key, audio);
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
