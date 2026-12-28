//! What a recording is made of, by band: how muffled a take is beside a real
//! line, told in numbers.
use rustfft::{FftPlanner, num_complex::Complex32};

/// The rate everything here is measured at.
pub const RATE: u32 = 32_000;
const LONG: usize = 1_024;
const STEP: usize = 320;

/// Where each band begins, in Hz. The last ends at 16 kHz.
pub const BANDS: [f32; 9] = [
    100., 300., 1_000., 2_000., 4_000., 6_000., 8_000., 10_000., 13_000.,
];
/// The bands the level is told by: 300 Hz to 4 kHz.
const MIDDLE: std::ops::Range<usize> = 1..4;

/// The power at each of the 513 frequencies every 10 ms, for 32 kHz samples.
pub fn powers(samples: &[f32]) -> Vec<Vec<f32>> {
    let fft = FftPlanner::<f32>::new().plan_fft_forward(LONG);
    let window: Vec<f32> = (0..LONG)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / LONG as f32).cos())
        .collect();
    samples
        .windows(LONG)
        .step_by(STEP)
        .map(|part| {
            let mut all: Vec<Complex32> = part
                .iter()
                .zip(&window)
                .map(|(x, w)| Complex32::new(x * w, 0.))
                .collect();
            fft.process(&mut all);
            all[..=LONG / 2].iter().map(|c| c.norm_sqr()).collect()
        })
        .collect()
}

/// The level of each band in dB beside that of the middle ones, over the
/// moments within 30 dB of the loudest.
pub fn bands(samples: &[f32]) -> [f32; BANDS.len()] {
    let all = powers(samples);
    let loud: Vec<f32> = all.iter().map(|p| p.iter().sum()).collect();
    let top = loud.iter().copied().fold(0., f32::max);
    let mut sum = [1e-12_f64; BANDS.len()];
    for (row, l) in all.iter().zip(loud) {
        if l < top * 1e-3 {
            continue;
        }
        for (i, p) in row.iter().enumerate() {
            let hz = i as f32 * RATE as f32 / LONG as f32;
            if let Some(b) = BANDS.iter().rposition(|from| hz >= *from) {
                sum[b] += f64::from(*p);
            }
        }
    }
    let middle: f64 = sum[MIDDLE].iter().sum();
    sum.map(|s| (10. * (s / middle).log10()) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_in_its_own_band() {
        let tone = |hz: f32, by: f32| {
            move |i: usize| by * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin()
        };
        let (low, high) = (tone(500., 0.5), tone(9_000., 0.05));
        let all: Vec<f32> = (0..32_000).map(|i| low(i) + high(i)).collect();
        let got = bands(&all);
        assert!(got[1].abs() < 0.1, "{got:?}");
        assert!((got[6] + 20.).abs() < 0.1, "{got:?}");
        assert!(got[8] < -60., "{got:?}");
    }
}
