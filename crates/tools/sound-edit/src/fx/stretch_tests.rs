//! Speed and pitch a piece at a time against both worked out in one go, over
//! made-up noise (no game data).
use audio::resample::resample_sinc;

use super::*;

const RATE: u32 = 24_000;

/// Noise that is the same every time and swells and fades, so that there is
/// a best place to slide to.
fn noise(frames: usize) -> Vec<f32> {
    let mut seed = 11u32;
    (0..frames * BUS)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let swell = (i as f32 / 300.0).sin();
            swell * (seed as f32 / u32::MAX as f32 - 0.5)
        })
        .collect()
}

/// [`Speeding`] written out in one go.
fn speed(input: &[f32], factor: f64, rate: u32) -> Vec<f32> {
    let frames = input.len() / BUS;
    if frames == 0 || factor == 1.0 {
        return input.to_vec();
    }
    let out_frames = stretched(frames as u64, factor) as usize;
    let hop = ((HOP_S * f64::from(rate)) as usize).max(8);
    let reach = (REACH_S * f64::from(rate)) as i64;
    let step = (rate / COARSE_HZ).max(1) as usize;
    let window = hann(2 * hop);
    let mono: Vec<f32> = input.chunks_exact(BUS).map(|f| f[0] + f[1]).collect();
    // The buffer starts a hop early so the first piece fits.
    let mut out = vec![0f32; (out_frames + 3 * hop) * BUS];
    let mut before: Option<i64> = None;
    for to in (0..out_frames + hop).step_by(hop) {
        let ideal = (to as f64 * factor).round() as i64 - hop as i64;
        let from = match before {
            None => ideal,
            Some(b) => slide(&mono, b + hop as i64, ideal, hop, reach, step),
        };
        for (i, w) in window.iter().enumerate() {
            let src = from + i as i64;
            if (0..frames as i64).contains(&src) {
                for side in 0..BUS {
                    let s = f64::from(input[src as usize * BUS + side]);
                    out[(to + i) * BUS + side] += (s * w) as f32;
                }
            }
        }
        before = Some(from);
    }
    out.drain(..hop * BUS);
    out.truncate(out_frames * BUS);
    out
}

/// [`Pitching`] written out in one go.
fn pitch(input: &[f32], semitones: f64, rate: u32) -> Vec<f32> {
    if input.is_empty() || semitones == 0.0 {
        return input.to_vec();
    }
    let up = 2f64.powf(semitones / 12.0);
    let long = speed(input, 1.0 / up, rate);
    let mut out = resample_sinc(&long, BUS, (up * RATIO).round() as u32, RATIO as u32);
    out.resize(input.len(), 0.0);
    out
}

#[test]
fn speed_in_pieces_is_speed_in_one_go() {
    // Shorter than a hop (480), and longer than what is added up at once.
    for frames in [0, 1, 300, 5_000, PIECE + 1000] {
        let input = noise(frames);
        for factor in [0.5, 0.97, 1.0, 1.6, 4.0] {
            let mut speeding = Speeding::new(input.clone(), factor, RATE);
            let mut pieces = 1;
            while !speeding.step() {
                pieces += 1;
            }
            assert!(
                speeding.finish() == speed(&input, factor, RATE),
                "{frames} frames at {factor}"
            );
            // Two for the adding up, then one a hop.
            let most = 4 + (stretched(frames as u64, factor) as usize).div_ceil(480);
            assert!(pieces <= most, "{pieces} pieces, over {most}");
        }
    }
}

#[test]
fn pitch_in_pieces_is_pitch_in_one_go() {
    for frames in [0, 1, 300, 5_000] {
        let input = noise(frames);
        // The last is too little to give the resampler anything to do.
        for semitones in [-12.0, -0.3, 0.0, 7.0, 1e-6] {
            let mut pitching = Pitching::new(input.clone(), semitones, RATE);
            while !pitching.step() {}
            assert!(
                pitching.finish() == pitch(&input, semitones, RATE),
                "{frames} frames by {semitones}"
            );
        }
    }
}
