//! The spectra the voice is made and judged by, at 32 kHz: 513 sizes every
//! 10 ms, and 80 mels of them.
use anyhow::Result;
use burn::tensor::{Tensor, TensorData, backend::Backend, module::conv1d, ops::ConvOptions};
use rustfft::{FftPlanner, num_complex::Complex32};

use super::{HOP, RATE, pitch::mirrored};

pub const LONG: usize = 1_024;
pub const SIZES: usize = LONG / 2 + 1;
pub const MELS: usize = 80;

pub(crate) fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos()) as f32)
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Scale {
    Htk,
    Slaney,
}
impl Scale {
    fn mel(self, hz: f64) -> f64 {
        match self {
            Self::Htk => 2_595. * (1. + hz / 700.).log10(),
            Self::Slaney if hz < 1_000. => hz * 3. / 200.,
            Self::Slaney => 15. + (hz / 1_000.).ln() / (6.4_f64.ln() / 27.),
        }
    }
    fn hz(self, mel: f64) -> f64 {
        match self {
            Self::Htk => 700. * (10_f64.powf(mel / 2_595.) - 1.),
            Self::Slaney if mel < 15. => mel * 200. / 3.,
            Self::Slaney => 1_000. * ((mel - 15.) * (6.4_f64.ln() / 27.)).exp(),
        }
    }
}

/// librosa's filters, each of the same area: `count` rows of the sizes.
pub(crate) fn bank(
    rate: f64,
    long: usize,
    count: usize,
    from: f64,
    to: f64,
    scale: Scale,
) -> Vec<f32> {
    let (low, high) = (scale.mel(from), scale.mel(to));
    let edge = |i: usize| scale.hz(low + (high - low) * i as f64 / (count + 1) as f64);
    let mut out = Vec::with_capacity(count * (long / 2 + 1));
    for m in 0..count {
        let (a, b, c) = (edge(m), edge(m + 1), edge(m + 2));
        for i in 0..=long / 2 {
            let hz = rate * i as f64 / long as f64;
            let up = (hz - a) / (b - a);
            let down = (c - hz) / (c - b);
            out.push((up.min(down).max(0.) * 2. / (c - a)) as f32);
        }
    }
    out
}

/// The sizes at each 10 ms, a row for each: `samples.len() / 320` rows.
pub(crate) fn sizes(samples: &[f32]) -> Vec<f32> {
    let window = hann(LONG);
    let fft = FftPlanner::<f32>::new().plan_fft_forward(LONG);
    let side = (LONG - HOP) as isize / 2;
    let mut out = Vec::with_capacity(samples.len() / HOP * SIZES);
    for t in 0..samples.len() / HOP {
        let from = (t * HOP) as isize - side;
        let mut all: Vec<Complex32> = (0..LONG)
            .map(|i| {
                Complex32::new(
                    samples[mirrored(from + i as isize, samples.len())] * window[i],
                    0.,
                )
            })
            .collect();
        fft.process(&mut all);
        out.extend(all[..SIZES].iter().map(|c| (c.norm_sqr() + 1e-6).sqrt()));
    }
    out
}

/// The same on the device, for a sound that is being taught: a convolution
/// with each wave the transform is made of.
pub(crate) struct Judge<B: Backend> {
    waves: Tensor<B, 3>,
    mels: Tensor<B, 3>,
}
impl<B: Backend> Judge<B> {
    pub fn new(device: &B::Device) -> Self {
        let window = hann(LONG);
        let wave = |f: fn(f64) -> f64| {
            let window = &window;
            (0..SIZES).flat_map(move |k| {
                (0..LONG).map(move |i| {
                    let turn = std::f64::consts::TAU * ((k * i) % LONG) as f64 / LONG as f64;
                    f(turn) as f32 * window[i]
                })
            })
        };
        let all: Vec<f32> = wave(f64::cos).chain(wave(f64::sin)).collect();
        let bank = bank(
            f64::from(RATE),
            LONG,
            MELS,
            0.,
            f64::from(RATE) / 2.,
            Scale::Slaney,
        );
        Self {
            waves: Tensor::from_data(TensorData::new(all, [2 * SIZES, 1, LONG]), device),
            mels: Tensor::from_data(TensorData::new(bank, [1, MELS, SIZES]), device),
        }
    }
    /// The logs of 80 mels, `[batch, 80, frames]`, of `[batch, 513, frames]`.
    pub fn mels(&self, sizes: Tensor<B, 3>) -> Tensor<B, 3> {
        let b = sizes.dims()[0];
        let bank = self.mels.clone().repeat_dim(0, b);
        bank.matmul(sizes).clamp_min(1e-5).log()
    }
    /// The sizes of `[batch, 1, samples]`.
    pub fn sizes(&self, x: Tensor<B, 3>) -> Tensor<B, 3> {
        let side = (LONG - HOP) / 2;
        let n = x.dims()[2];
        let before = x.clone().narrow(2, 1, side).flip([2]);
        let after = x.clone().narrow(2, n - 1 - side, side).flip([2]);
        let x = Tensor::cat(vec![before, x, after], 2);
        let y = conv1d(
            x,
            self.waves.clone(),
            None,
            ConvOptions::new([HOP], [0], [1], 1),
        );
        let (re, im) = (y.clone().narrow(1, 0, SIZES), y.narrow(1, SIZES, SIZES));
        (re.clone() * re + im.clone() * im + 1e-6).sqrt()
    }
}

/// `[1, 513, frames]` of rows of sizes.
pub(crate) fn on_device<B: Backend>(rows: &[f32], device: &B::Device) -> Result<Tensor<B, 3>> {
    let n = rows.len() / SIZES;
    let x = Tensor::<B, 3>::from_data(TensorData::new(rows.to_vec(), [1, n, SIZES]), device);
    Ok(x.swap_dims(1, 2))
}

#[cfg(all(test, feature = "cpu"))]
mod tests {
    use super::*;
    type B = burn::backend::NdArray;

    #[test]
    fn both_ways_to_a_spectrum_agree() {
        let x: Vec<f32> = (0..3_200)
            .map(|i| (i as f32 * 0.31).sin() * 0.4 + ((i * i) as f32 * 0.001).cos() * 0.1)
            .collect();
        let device = Default::default();
        let j = Judge::<B>::new(&device);
        let there = j.sizes(Tensor::from_data(
            TensorData::new(x.clone(), [1, 1, 3_200]),
            &device,
        ));
        assert_eq!(there.dims(), [1, SIZES, 10]);
        let there: Vec<f32> = there.swap_dims(1, 2).into_data().into_vec().unwrap();
        for (a, b) in sizes(&x).iter().zip(there) {
            assert!((a - b).abs() < 2e-3, "{a} {b}");
        }
    }

    #[test]
    fn filters_have_one_area_and_meet() {
        let b = bank(32_000., LONG, MELS, 0., 16_000., Scale::Slaney);
        // A triangle's area is one, in Hz, where the sizes are close enough.
        let last: f32 = b[(MELS - 1) * SIZES..].iter().sum::<f32>() * 31.25;
        assert!((last - 1.).abs() < 0.01, "{last}");
        assert!((Scale::Slaney.hz(Scale::Slaney.mel(4_321.)) - 4_321.).abs() < 1e-6);
        assert!((Scale::Htk.hz(Scale::Htk.mel(4_321.)) - 4_321.).abs() < 1e-6);
    }
}
