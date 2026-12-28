//! Measurements from a recording's quiet windows and isolated sample peaks.
use std::f64::consts::TAU;
use std::ops::Range;

/// The power measurements are relative to full scale squared.
#[derive(Clone, Debug)]
pub struct NoiseProfile {
    pub quiet: Range<usize>,
    pub floor_power: f64,
    pub high_power: f64,
    pub loud_power: f64,
    pub hum_hz: Option<u32>,
    pub click_threshold: Option<f64>,
}

/// AC power and a high-frequency estimate from the first difference.
/// Compute the power per side so signals with opposite polarity still count.
fn window(read: &impl Fn(usize) -> [f32; 2], from: usize, len: usize) -> (f64, f64) {
    let (mut power, mut highs, mut mean) = (0.0, 0.0, [0.0; 2]);
    let mut before = read(from);
    for at in from..from + len {
        let frame = read(at);
        for side in 0..2 {
            let value = f64::from(frame[side]);
            power += value * value;
            mean[side] += value;
            highs += (value - f64::from(before[side])).powi(2) * 0.25;
        }
        before = frame;
    }
    let frames = len as f64;
    let offset = mean.iter().map(|m| (m / frames).powi(2)).sum::<f64>() * 0.5;
    (
        (power / (2.0 * frames) - offset).max(0.0),
        highs / (2.0 * frames),
    )
}

/// Point projection per side. The quiet window is a whole number of
/// periods of both 50 and 60 Hz where possible.
fn tone_power(read: &impl Fn(usize) -> [f32; 2], rate: u32, at: usize, len: usize, hz: u32) -> f64 {
    let angle = TAU * f64::from(hz) / f64::from(rate);
    let (turn_s, turn_c) = angle.sin_cos();
    let (mut s, mut c) = (0.0, 1.0);
    let mut bins = [[0.0; 2]; 2];
    for at in at..at + len {
        let frame = read(at);
        for side in 0..2 {
            bins[side][0] += f64::from(frame[side]) * s;
            bins[side][1] += f64::from(frame[side]) * c;
        }
        (s, c) = (s * turn_c + c * turn_s, c * turn_c - s * turn_s);
    }
    bins.iter().flatten().map(|v| v * v).sum::<f64>() / (len as f64).powi(2)
}

fn hum(
    read: &impl Fn(usize) -> [f32; 2],
    rate: u32,
    at: usize,
    len: usize,
    power: f64,
) -> Option<u32> {
    if len < rate as usize / 5 || power < 1e-8 {
        return None;
    }
    let score = |hz: u32| {
        let anchor = tone_power(read, rate, at, len, hz) + tone_power(read, rate, at, len, hz * 2);
        let harmonics = (3..=4)
            .map(|k| tone_power(read, rate, at, len, k * hz))
            .sum::<f64>();
        if anchor > 0.1 * power {
            anchor + harmonics
        } else {
            0.0
        }
    };
    let (a, b) = (score(50), score(60));
    let (hz, found, other) = if a >= b { (50, a, b) } else { (60, b, a) };
    (found > 0.35 * power && found > other * 3.0).then_some(hz)
}

/// Estimate the noise floor, mains hum and isolated clicks. Visits at most
/// 64 evenly spread windows; the caller provides raw frames in the range.
pub fn noise_profile(
    rate: u32,
    range: Range<usize>,
    read: impl Fn(usize) -> [f32; 2],
) -> Option<NoiseProfile> {
    if rate < 8_000 || range.len() < 3 {
        return None;
    }
    let size = (rate as usize / 5).min(range.len());
    let count = (range.len() / size).clamp(1, 64);
    let step = (range.len() - size) / (count - 1).max(1);
    let mut windows: Vec<_> = (0..count)
        .map(|i| {
            let at = range.start + step * i;
            let (power, highs) = window(&read, at, size);
            (power, highs, at)
        })
        .collect();
    windows.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Some devices mute their initial samples. Pick a low percentile
    // instead of treating one silent block as the whole room.
    let (floor_power, high_power, at) = windows[windows.len() / 5];
    let loud_power = windows[windows.len() * 4 / 5].0;
    let hum_hz = hum(&read, rate, at, size, floor_power);
    let threshold = (6.0 * floor_power.sqrt()).clamp(0.06, 0.35);
    let clicks = windows.iter().any(|&(_, _, at)| {
        (at + 1..at + size - 1).any(|i| {
            let (before, frame, after) = (read(i - 1), read(i), read(i + 1));
            (0..2).any(|side| {
                let (a, b, c) = (
                    f64::from(before[side]),
                    f64::from(frame[side]),
                    f64::from(after[side]),
                );
                (b - (a + c) * 0.5).abs() > threshold && (a - c).abs() < threshold * 0.5
            })
        })
    });
    Some(NoiseProfile {
        quiet: at..at + size,
        floor_power,
        high_power,
        loud_power,
        hum_hz,
        click_threshold: clicks.then_some(threshold),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hum_survives_opposite_polarity_and_need_not_have_a_fundamental() {
        for hz in [50, 60] {
            let profile = noise_profile(8_000, 0..8_000, |i| {
                let v = (TAU * f64::from(hz * 2) * i as f64 / 8_000.0).sin() as f32 * 0.01;
                [v, -v]
            })
            .unwrap();
            assert_eq!(profile.hum_hz, Some(hz));
            assert_eq!(profile.click_threshold, None);
            assert!((profile.floor_power - 0.00005).abs() < 1e-10);
        }
    }

    #[test]
    fn no_frame_is_requested_outside_the_range() {
        assert!(noise_profile(8_000, 87..89, |_| panic!("no samples needed")).is_none());
        let profile = noise_profile(8_000, 87..90, |i| {
            assert!((87..90).contains(&i));
            [0.0, 0.0]
        })
        .unwrap();
        assert_eq!(profile.quiet, 87..90);
        assert_eq!(profile.floor_power, 0.0);
    }
}
