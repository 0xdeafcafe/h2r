//! The levels of a sound that is handed over a part at a time.
use std::collections::VecDeque;

use super::{BLOCK_MS, Biquad, CLIP_RUN, Levels, SILENCE_DB, STEP_MS, db, gate, k_weighting};

/// [`measure`](super::measure) and [`measure_f32`](super::measure_f32) in
/// parts: however a sound is cut up, its levels are theirs to the bit. It
/// holds nothing of the sound but one number each 100 ms.
#[derive(Clone)]
pub struct Meter {
    channels: u16,
    rate: u32,
    block: usize,
    step: usize,
    filters: Vec<[Biquad; 2]>,
    /// Samples at full scale in a row, of each channel.
    railed: Vec<usize>,
    frames: usize,
    peak: f64,
    sum_sq: f64,
    clipped: usize,
    clip_runs: usize,
    /// The K-weighted power of every frame so far, and what it was at the
    /// start of each block that has not ended.
    total: f64,
    starts: VecDeque<f64>,
    /// The mean power of each block.
    blocks: Vec<f64>,
}

impl Meter {
    pub fn new(channels: u16, rate: u32) -> Self {
        let ch = usize::from(channels.max(1));
        let frames = |ms: u64| ((u64::from(rate) * ms / 1000) as usize).max(1);
        Meter {
            channels,
            rate,
            block: frames(BLOCK_MS),
            step: frames(STEP_MS),
            filters: (0..ch).map(|_| k_weighting(rate)).collect(),
            railed: vec![0; ch],
            frames: 0,
            peak: 0.0,
            sum_sq: 0.0,
            clipped: 0,
            clip_runs: 0,
            total: 0.0,
            starts: VecDeque::from([0.0]),
            blocks: Vec::new(),
        }
    }

    /// The next of a sound's 16-bit samples, whole frames: a part frame at
    /// the end is left out.
    pub fn add(&mut self, pcm: &[i16]) {
        self.take(pcm, |s| {
            let rail = s == i16::MAX || s == i16::MIN;
            (f64::from(s) / 32768.0, rail)
        });
    }

    /// As [`Meter::add`], for floats with full scale at 1.0.
    pub fn add_f32(&mut self, samples: &[f32]) {
        self.take(samples, |s| (f64::from(s), s.abs() >= 1.0));
    }

    /// `read` gives a sample's value and whether it is at full scale.
    fn take<T: Copy>(&mut self, samples: &[T], read: impl Fn(T) -> (f64, bool)) {
        for frame in samples.chunks_exact(self.filters.len()) {
            let mut power = 0.0;
            for ((&s, [shelf, pass]), run) in
                frame.iter().zip(&mut self.filters).zip(&mut self.railed)
            {
                let (v, rail) = read(s);
                self.peak = self.peak.max(v.abs());
                self.sum_sq += v * v;
                let y = pass.run(shelf.run(v));
                power += y * y;
                *run = if rail { *run + 1 } else { 0 };
                self.clipped += usize::from(rail);
                self.clip_runs += usize::from(*run == CLIP_RUN);
            }
            self.total += power;
            self.frames += 1;
            if self.frames.is_multiple_of(self.step) {
                self.starts.push_back(self.total);
            }
            if self.frames >= self.block && (self.frames - self.block).is_multiple_of(self.step) {
                let start = self.starts.pop_front().unwrap_or(0.0);
                self.blocks.push((self.total - start) / self.block as f64);
            }
        }
    }

    /// The levels of all of it so far.
    pub fn levels(&self) -> Levels {
        let (lufs, max_momentary_lufs) = if self.frames == 0 {
            (SILENCE_DB, SILENCE_DB)
        } else if self.blocks.is_empty() {
            // Shorter than a block, it is one.
            gate(&[self.total / self.frames as f64])
        } else {
            gate(&self.blocks)
        };
        let samples = self.frames * self.filters.len();
        Levels {
            peak_dbfs: db(self.peak * self.peak),
            rms_dbfs: if samples == 0 {
                SILENCE_DB
            } else {
                db(self.sum_sq / samples as f64)
            },
            lufs,
            max_momentary_lufs,
            frames: self.frames,
            rate: self.rate,
            channels: self.channels,
            duration_ms: self.frames as u64 * 1000 / u64::from(self.rate.max(1)),
            clipped: self.clipped,
            clip_runs: self.clip_runs,
        }
    }
}

#[cfg(test)]
#[path = "running_tests.rs"]
mod tests;
