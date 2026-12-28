//! The quick way to 32 kHz. kNN-VC's voice ends at 8 kHz and is duller than
//! the recordings it was made from. What is missing is in those recordings:
//! each moment of a take was matched to moments of her lines, so the balance
//! of the bands is taken from the same moments, and what is above 7.5 kHz is
//! their own sound.
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::sync::Arc;

pub const RATE: u32 = 32_000;
const LONG: usize = 1_024;
const HOP: usize = 160;
/// Samples from one row to the next, and from a line's start to the middle of
/// what its first row hears.
const ROW: usize = 640;
const MIDDLE: usize = 400;
/// Where the take's own sound hands over to hers, in Hz.
const OVER: (f32, f32) = (6_800., 7_600.);
/// The most a band is raised or lowered, in dB.
const MOST: f32 = 12.;
const BANDS: usize = 40;

/// The band each of the 513 frequencies is in, by the mel scale.
fn band_of() -> Vec<usize> {
    let mel = |hz: f32| (1. + hz / 700.).ln();
    let top = mel(RATE as f32 / 2.) * 1.0001;
    (0..=LONG / 2)
        .map(|i| (mel(i as f32 * RATE as f32 / LONG as f32) / top * BANDS as f32) as usize)
        .collect()
}

struct Spectra {
    there: Arc<dyn Fft<f32>>,
    back: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    band: Vec<usize>,
}

impl Spectra {
    fn new() -> Self {
        let mut plan = FftPlanner::new();
        Self {
            there: plan.plan_fft_forward(LONG),
            back: plan.plan_fft_inverse(LONG),
            window: (0..LONG)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / LONG as f32).cos())
                .collect(),
            band: band_of(),
        }
    }

    /// The spectrum round the sample `at`.
    fn at(&self, x: &[f32], at: usize) -> Vec<Complex32> {
        let mut all: Vec<Complex32> = (0..LONG)
            .map(|i| {
                let v = (at + i).checked_sub(LONG / 2).and_then(|i| x.get(i));
                Complex32::new(v.copied().unwrap_or(0.) * self.window[i], 0.)
            })
            .collect();
        self.there.process(&mut all);
        all.truncate(LONG / 2 + 1);
        all
    }

    /// The level of each band, in natural logs of power.
    fn levels(&self, all: &[Complex32]) -> [f32; BANDS] {
        let mut sum = [0.0_f32; BANDS];
        let mut count = [0.0_f32; BANDS];
        for (c, b) in all.iter().zip(&self.band) {
            sum[*b] += c.norm_sqr();
            count[*b] += 1.;
        }
        std::array::from_fn(|b| (sum[b] / count[b].max(1.) + 1e-9).ln())
    }
}

/// One recording of the voice at 32 kHz and how many rows were heard in it.
pub struct Line {
    pub samples: Vec<f32>,
    pub rows: usize,
}

/// `take` is what [`crate::Voice::speak`] made, brought to 32 kHz. `lists` are
/// the rows it was made from, counted through `lines` in their order.
pub fn clear(take: &[f32], lists: &[Vec<usize>], lines: &[Line]) -> Vec<f32> {
    let s = Spectra::new();
    let place = |mut row: usize| {
        for line in lines {
            if row < line.rows {
                return (line, row * ROW + MIDDLE);
            }
            row -= line.rows;
        }
        unreachable!("a row of no line")
    };
    // Bands whose level tells how loud a moment is.
    let speech = 6..26;
    let mean = |l: &[f32; BANDS]| l[speech.clone()].iter().sum::<f32>() / speech.len() as f32;
    // How each moment should be balanced: as her matched ones are.
    let mut wanted: Vec<[f32; BANDS]> = Vec::with_capacity(lists.len());
    let mut hers = vec![0.0_f32; take.len() + 2 * LONG];
    for (i, list) in lists.iter().enumerate() {
        let mut sum = [0.0_f32; BANDS];
        for row in list {
            let (line, at) = place(*row);
            let l = s.levels(&s.at(&line.samples, at));
            let m = mean(&l);
            (0..BANDS).for_each(|b| sum[b] += (l[b] - m) / list.len() as f32);
        }
        wanted.push(sum);
        // Her nearest moment itself, faded into the ones beside it.
        let (line, at) = place(list[0]);
        let middle = i * ROW + MIDDLE;
        for k in 0..2 * ROW {
            let fade = 0.5 - 0.5 * (std::f32::consts::PI * k as f32 / ROW as f32).cos();
            let from = (at + k).checked_sub(ROW).and_then(|i| line.samples.get(i));
            if let (Some(v), Some(to)) = (from, (middle + k).checked_sub(ROW))
                && let Some(out) = hers.get_mut(to)
            {
                *out += fade * v;
            }
        }
    }
    let mut out = vec![0.0_f32; take.len() + LONG];
    let mut held = [0.0_f32; BANDS];
    for at in (0..take.len()).step_by(HOP) {
        let mut own = s.at(take, at);
        let top = s.at(&hers, at);
        let (l, t) = (s.levels(&own), s.levels(&top));
        let m = mean(&l);
        // Between two rows, the balance is between theirs.
        let along = (at.saturating_sub(MIDDLE) as f32 / ROW as f32).min(wanted.len() as f32 - 1.);
        let (one, part) = (along as usize, along.fract());
        let two = (one + 1).min(wanted.len() - 1);
        let goal: [f32; BANDS] =
            std::array::from_fn(|b| m + wanted[one][b] * (1. - part) + wanted[two][b] * part);
        let limit = MOST * std::f32::consts::LN_10 / 10.;
        for b in 0..BANDS {
            let ask = (goal[b] - l[b]).clamp(-limit, limit);
            held[b] += 0.35 * (ask - held[b]);
        }
        for (i, c) in own.iter_mut().enumerate() {
            let hz = i as f32 * RATE as f32 / LONG as f32;
            let b = s.band[i];
            let to_hers = ((hz - OVER.0) / (OVER.1 - OVER.0)).clamp(0., 1.);
            let lift = ((goal[b] - t[b]) / 2.).clamp(-4., 4.).exp();
            *c = *c * (held[b] / 2.).exp() * (1. - to_hers).sqrt() + top[i] * lift * to_hers.sqrt();
        }
        let mut all = own.clone();
        all.extend((1..LONG / 2).rev().map(|i| own[i].conj()));
        all[0].im = 0.;
        all[LONG / 2].im = 0.;
        s.back.process(&mut all);
        // Hann twice, 6.4 windows deep, sums to 0.375 of that.
        let scale = HOP as f32 / LONG as f32 / 0.375 / LONG as f32;
        for (i, c) in all.iter().enumerate() {
            if let Some(o) = (at + i).checked_sub(LONG / 2).and_then(|i| out.get_mut(i)) {
                *o += c.re * s.window[i] * scale;
            }
        }
    }
    out.truncate(take.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hiss(n: usize, seed: u32) -> Vec<f32> {
        let mut x = seed;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 16) as f32 / 65_536. * 0.4 - 0.2
            })
            .collect()
    }

    #[test]
    fn a_dull_take_gets_the_top_of_what_it_was_matched_to() {
        let real = hiss(64_000, 1);
        // The same kind of sound with nothing above 8 kHz.
        let low = ::audio::resample::resample_clean(&hiss(64_000, 2), 32_000, 16_000);
        let take = ::audio::resample::resample_clean(&low, 16_000, 32_000);
        let rows = (64_000 - 2 * MIDDLE) / ROW;
        let lists: Vec<Vec<usize>> = (0..rows).map(|i| vec![i, (i + 7) % rows]).collect();
        let lines = [Line {
            samples: real.clone(),
            rows,
        }];
        let out = clear(&take, &lists, &lines);
        assert_eq!(out.len(), take.len());
        let part = |x: &[f32]| crate::measure::bands(&x[4_000..60_000]);
        let (was, is, want) = (part(&take), part(&out), part(&real));
        for b in [6, 7, 8] {
            assert!(was[b] < want[b] - 25., "{was:?}");
            assert!((is[b] - want[b]).abs() < 2.5, "{is:?} for {want:?}");
        }
    }
}
