//! Speed without pitch, and pitch without speed. Speed lays pieces of the
//! sound over each other at a new spacing, each slid a little to where it
//! carries on best from the one before (WSOLA). Pitch is that, then a
//! resample back to the length it had.
use audio::resample::resample_sinc;

use super::stretched;
use crate::fft::hann;
use crate::pool::BUS;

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

/// Interleaved left and right `input`, `factor` times as fast at the same
/// pitch.
pub(crate) fn speed(input: &[f32], factor: f64, rate: u32) -> Vec<f32> {
    let frames = input.len() / BUS;
    if frames == 0 || factor == 1.0 {
        return input.to_vec();
    }
    let out_frames = stretched(frames as u64, factor) as usize;
    let hop = ((HOP_S * f64::from(rate)) as usize).max(8);
    let reach = (REACH_S * f64::from(rate)) as i64;
    let step = (rate / COARSE_HZ).max(1) as usize;
    let window = hann(2 * hop);
    let mono: Vec<f32> = input
        .as_chunks::<BUS>()
        .0
        .iter()
        .map(|[l, r]| l + r)
        .collect();

    // Piece `k` is centred on output frame `k * hop`; the buffer starts a
    // hop early so the first one fits.
    let mut out = vec![0f32; (out_frames + 3 * hop) * BUS];
    let mut before: Option<i64> = None;
    for k in 0.. {
        let to = k * hop;
        if to >= out_frames + hop {
            break;
        }
        let ideal = (to as f64 * factor).round() as i64 - hop as i64;
        let from = match before {
            None => ideal,
            Some(b) => slide(&mono, b + hop as i64, ideal, hop, reach, step),
        };
        for (i, w) in window.iter().enumerate() {
            let Ok(src) = usize::try_from(from + i as i64) else {
                continue;
            };
            if src >= frames {
                break;
            }
            for side in 0..BUS {
                out[(to + i) * BUS + side] += (f64::from(input[src * BUS + side]) * w) as f32;
            }
        }
        before = Some(from);
    }
    out.drain(..hop * BUS);
    out.truncate(out_frames * BUS);
    out
}

/// Interleaved left and right `input`, `semitones` higher and no shorter.
pub(crate) fn pitch(input: &[f32], semitones: f64, rate: u32) -> Vec<f32> {
    if input.is_empty() || semitones == 0.0 {
        return input.to_vec();
    }
    let up = 2f64.powf(semitones / 12.0);
    let long = speed(input, 1.0 / up, rate);
    let mut out = resample_sinc(&long, BUS, (up * RATIO).round() as u32, RATIO as u32);
    out.resize(input.len(), 0.0);
    out
}
