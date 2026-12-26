//! Speed without pitch, and pitch without speed. Speed lays pieces of the
//! sound over each other at a new spacing, each slid a little to where it
//! carries on best from the one before (WSOLA). Pitch is that, then a
//! resample back to the length it had.
use audio::resample::{resample_sinc_part, sinc_frames};

use super::stretched;
use crate::fft::hann;
use crate::pool::{BUS, CONVERTED};

/// Half a piece (s): long enough to hold a low voice's period.
const HOP_S: f64 = 0.02;
/// How far a piece may slide either way (s).
const REACH_S: f64 = 0.012;
/// The first look for the best slide steps at about this rate (Hz).
const COARSE_HZ: u32 = 12_000;
/// The parts a pitch ratio is given to the resampler in.
const RATIO: f64 = 100_000.0;

/// How alike `hop` samples from `a` and from `b` are, every `step`.
fn alike(mono: &[f32], a: i64, b: i64, hop: usize, step: usize) -> f64 {
    let at = |i: i64| {
        let i = usize::try_from(i).unwrap_or(usize::MAX);
        f64::from(mono.get(i).copied().unwrap_or(0.0))
    };
    let (mut product, mut power) = (0.0, 0.0);
    for i in (0..hop as i64).step_by(step) {
        let y = at(b + i);
        product += at(a + i) * y;
        power += y * y;
    }
    product / (power + 1e-9).sqrt()
}

/// The place within `reach` of `ideal` that carries on best from `next`.
fn slide(mono: &[f32], next: i64, ideal: i64, hop: usize, reach: i64, step: usize) -> i64 {
    let best = |places: &mut dyn Iterator<Item = i64>, step: usize, from: i64| {
        let mut best = (from, alike(mono, next, from, hop, step));
        for place in places {
            let score = alike(mono, next, place, hop, step);
            if score > best.1 {
                best = (place, score);
            }
        }
        best.0
    };
    let rough = best(
        &mut (ideal - reach..=ideal + reach).step_by(step),
        step,
        ideal,
    );
    if step == 1 {
        return rough;
    }
    let near = step as i64 - 1;
    best(&mut (rough - near..=rough + near), 1, rough)
}

/// Frames added up at once.
const PIECE: usize = 16_384;

/// A sound being made `factor` times as fast at the same pitch, a piece at a
/// time.
pub(crate) struct Speeding {
    /// Interleaved left and right, as `out` is.
    input: Vec<f32>,
    factor: f64,
    /// Both sides added up, as far as that has got.
    mono: Vec<f32>,
    hop: usize,
    reach: i64,
    step: usize,
    window: Vec<f64>,
    out: Vec<f32>,
    /// Pieces laid down, and where the last came from.
    laid: usize,
    before: Option<i64>,
}

impl Speeding {
    pub fn new(input: Vec<f32>, factor: f64, rate: u32) -> Self {
        let frames = input.len() / BUS;
        let hop = ((HOP_S * f64::from(rate)) as usize).max(8);
        let same = frames == 0 || factor == 1.0;
        let out = if same {
            0
        } else {
            stretched(frames as u64, factor) as usize
        };
        Speeding {
            input,
            factor,
            mono: Vec::with_capacity(if same { 0 } else { frames }),
            hop,
            reach: (REACH_S * f64::from(rate)) as i64,
            step: (rate / COARSE_HZ).max(1) as usize,
            window: hann(2 * hop),
            out: vec![0.0; out * BUS],
            laid: 0,
            before: None,
        }
    }

    /// Do one more piece; whether that was the last.
    pub fn step(&mut self) -> bool {
        if self.out.is_empty() {
            return true;
        }
        let (input, _) = self.input.as_chunks::<BUS>();
        let added = self.mono.len();
        if added < input.len() {
            let part = &input[added..(added + PIECE).min(input.len())];
            self.mono.extend(part.iter().map(|[l, r]| l + r));
            return false;
        }

        // Piece `k` is centred on output frame `k * hop`: it starts a hop
        // before that.
        let (hop, frames) = (self.hop, self.out.len() / BUS);
        let to = self.laid * hop;
        if to >= frames + hop {
            return true;
        }
        let ideal = (to as f64 * self.factor).round() as i64 - hop as i64;
        let from = match self.before {
            None => ideal,
            Some(b) => slide(
                &self.mono,
                b + hop as i64,
                ideal,
                hop,
                self.reach,
                self.step,
            ),
        };
        for (i, w) in self.window.iter().enumerate() {
            let (Ok(src), Some(at)) = (usize::try_from(from + i as i64), (to + i).checked_sub(hop))
            else {
                continue;
            };
            if src >= input.len() || at >= frames {
                break;
            }
            for side in 0..BUS {
                self.out[at * BUS + side] += (f64::from(input[src][side]) * w) as f32;
            }
        }
        self.before = Some(from);
        self.laid += 1;
        false
    }

    /// What it made, once [`Speeding::step`] has said it is done.
    pub fn finish(self) -> Vec<f32> {
        if self.out.is_empty() {
            self.input
        } else {
            self.out
        }
    }
}

/// A sound being made `semitones` higher and no shorter, a piece at a time.
pub(crate) struct Pitching {
    speeding: Option<Speeding>,
    /// As long as it takes to be the right length at the new pitch.
    long: Vec<f32>,
    from: u32,
    out: Vec<f32>,
    /// Frames of `out` done.
    done: usize,
}

impl Pitching {
    pub fn new(input: Vec<f32>, semitones: f64, rate: u32) -> Self {
        let up = 2f64.powf(semitones / 12.0);
        let out = vec![0.0; input.len()];
        if input.is_empty() || semitones == 0.0 {
            return Pitching {
                speeding: None,
                long: input,
                from: RATIO as u32,
                out,
                done: 0,
            };
        }
        Pitching {
            speeding: Some(Speeding::new(input, 1.0 / up, rate)),
            long: Vec::new(),
            from: (up * RATIO).round() as u32,
            out,
            done: 0,
        }
    }

    /// Do one more piece; whether that was the last.
    pub fn step(&mut self) -> bool {
        if let Some(speeding) = &mut self.speeding {
            if speeding.step() {
                self.long = self
                    .speeding
                    .take()
                    .map(Speeding::finish)
                    .unwrap_or_default();
            }
            return false;
        }
        let made = sinc_frames(self.long.len() / BUS, self.from, RATIO as u32);
        let frames = made.min(self.out.len() / BUS);
        let to = (self.done + CONVERTED).min(frames);
        let out = &mut self.out[self.done * BUS..to * BUS];
        resample_sinc_part(&self.long, BUS, self.from, RATIO as u32, self.done, out);
        self.done = to;
        to == frames
    }

    /// What it made, once [`Pitching::step`] has said it is done.
    pub fn finish(self) -> Vec<f32> {
        self.out
    }
}

#[cfg(test)]
#[path = "stretch_tests.rs"]
mod tests;
